//! 系统托盘（只在 Windows / macOS 编译）。设计见 `docs-dev/web-tray-design-2026-12.md`。
//!
//! `tray-icon` 要求：macOS 在**主线程**跑事件循环、且循环启动后才能建图标；Windows 要求事件循环
//! 跑在建图标的线程上。所以开托盘时主线程跑 tao 事件循环（不建任何窗口），HTTP 服务放到另起的
//! 线程里的 tokio 运行时上，两边经 `EventLoopProxy` 与进程内的关闭请求通信。
//!
//! 分层（照上游 `tray.rs`）：
//! - [`model`]：纯数据的菜单模型与文案（不依赖 muda / tao，单测覆盖）；
//! - [`collect`]：tokio 侧取快照（服务层 / DAO）；
//! - [`worker`]：tokio 侧订阅事件、合并抖动后重建模型，执行点击动作（[`actions`]）；
//! - 本文件：主线程把模型挂到 muda 原生菜单上，收点击、发回 tokio 侧。
//!
//! Windows 左键单击图标打开浏览器、右键弹菜单；macOS 点击弹菜单。

mod actions;
mod collect;
mod model;
mod worker;

use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::WebServerOptions;

#[cfg(windows)]
mod compat;

use model::{TrayAction, TrayEntry, TrayTexts};
pub(crate) use worker::{notify_changed, server_ready};

pub(crate) enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    /// tokio 侧重建好的菜单模型
    Model(Vec<TrayEntry>),
    /// 服务线程结束（正常关闭或启动失败）
    ServerExited(Result<(), String>),
}

/// 托盘图标：Windows 用应用图标；macOS 菜单栏用模板图（跟系统深浅色走）。
#[cfg(windows)]
const ICON_PNG: &[u8] = include_bytes!("../../assets/tray/32x32.png");
#[cfg(target_os = "macos")]
const ICON_PNG: &[u8] = include_bytes!("../../assets/tray/statusbar_template_3x.png");

fn load_icon() -> Result<Icon, String> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("读取托盘图标失败: {e}"))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| "托盘图标尺寸异常".to_string())?;
    let mut buf = vec![0; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("解码托盘图标失败: {e}"))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err("托盘图标须为 8 位 RGBA PNG".to_string());
    }
    buf.truncate(info.buffer_size());
    Icon::from_rgba(buf, info.width, info.height).map_err(|e| format!("创建托盘图标失败: {e}"))
}

fn build_tray(menu: &Menu, labels: &TrayTexts) -> Result<TrayIcon, String> {
    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu.clone()))
        .with_icon(load_icon()?);
    // Windows：左键打开浏览器、右键弹菜单；macOS：点击弹菜单，模板图标，不设 tooltip（上游：提示框会卡住）
    #[cfg(windows)]
    let builder = builder
        .with_menu_on_left_click(false)
        .with_tooltip(labels.tooltip);
    #[cfg(target_os = "macos")]
    let builder = {
        let _ = labels.tooltip;
        builder.with_icon_as_template(true)
    };
    builder.build().map_err(|e| e.to_string())
}

// ─── 模型 → muda ──────────────────────────────────────────────────────────────

/// muda 把 `&` 当助记符前缀（Windows 下划线、macOS 去掉）；供应商名里的 `&` 要原样显示。
fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
}

/// 挂好的原生菜单。`quit` 留着句柄，点了「退出」后改成「正在退出…」。
struct NativeMenu {
    menu: Menu,
    quit: Option<MenuItem>,
}

fn native_item(
    entry: &TrayEntry,
    quit: &mut Option<MenuItem>,
) -> Result<Box<dyn IsMenuItem>, tray_icon::menu::Error> {
    Ok(match entry {
        TrayEntry::Item { id, text, enabled } => {
            let item = MenuItem::with_id(id.as_str(), menu_text(text), *enabled, None);
            if id == model::QUIT_ID {
                *quit = Some(item.clone());
            }
            Box::new(item)
        }
        TrayEntry::Check {
            id,
            text,
            enabled,
            checked,
        } => Box::new(CheckMenuItem::with_id(
            id.as_str(),
            menu_text(text),
            *enabled,
            *checked,
            None,
        )),
        TrayEntry::Submenu {
            id, text, children, ..
        } => {
            let submenu = Submenu::with_id(id.as_str(), menu_text(text), true);
            for child in children {
                submenu.append(native_item(child, quit)?.as_ref())?;
            }
            Box::new(submenu)
        }
        TrayEntry::Separator => Box::new(PredefinedMenuItem::separator()),
    })
}

/// 按模型建一份新的原生菜单（只能在主线程调用）。某一项挂不上只记日志，其余照常。
fn attach_model(entries: &[TrayEntry]) -> NativeMenu {
    let menu = Menu::new();
    let mut quit = None;
    for entry in entries {
        let appended = native_item(entry, &mut quit).and_then(|item| menu.append(item.as_ref()));
        if let Err(error) = appended {
            log::warn!("[Tray] 构建托盘菜单失败: {error}");
        }
    }
    NativeMenu { menu, quit }
}

/// 带托盘运行服务：阻塞到服务结束。服务正常关闭时退出进程（退出码 0），启动失败时退出码 1。
pub fn run(options: WebServerOptions) -> ! {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    // 只要菜单栏图标，不要 Dock 图标
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    let requests = worker::channel();
    let proxy = event_loop.create_proxy();
    let spawned = std::thread::Builder::new()
        .name("cc-switch-web-server".into())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("tokio runtime init failed: {e}"))
                .and_then(|runtime| {
                    // 托盘工作者和服务跑在同一个运行时：服务就绪（`server_ready`）后开始建菜单
                    runtime.spawn(worker::run(proxy.clone(), requests));
                    runtime.block_on(crate::run_web_server_with_options(options))
                });
            let _ = proxy.send_event(UserEvent::ServerExited(result));
        });
    if let Err(error) = spawned {
        log::error!("[Tray] 启动服务线程失败: {error}");
        eprintln!("failed to start server thread: {error}");
        std::process::exit(1);
    }

    let proxy = event_loop.create_proxy();
    TrayIconEvent::set_event_handler(Some(move |event| {
        let _ = proxy.send_event(UserEvent::Tray(event));
    }));
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event| {
        let _ = proxy.send_event(UserEvent::Menu(event));
    })));

    // 服务就绪前先挂最小菜单（在浏览器中打开 / 退出），之后由 tokio 侧按模型整建
    let mut labels = TrayTexts::current();
    let mut native = attach_model(&model::build_menu_model(
        &labels,
        &model::MenuStatus::default(),
        &[],
    ));
    let mut quitting = false;

    #[cfg(windows)]
    let compat_proxy = event_loop.create_proxy();
    let mut tray: Option<TrayIcon> = None;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                // 事件循环跑起来以后再建图标（tray-icon#90）；没有交互桌面（例如作为服务运行）时
                // 会失败：只记日志，服务照常运行
                match build_tray(&native.menu, &labels) {
                    Ok(icon) => tray = Some(icon),
                    Err(error) => log::warn!("[Tray] 创建托盘图标失败，服务照常运行: {error}"),
                }
                // 第三方托盘宿主（如 MyDockFinder）取不到图标矩形时补发点击、自己弹菜单
                #[cfg(windows)]
                if let Some(icon) = &tray {
                    compat::install(icon, &native.menu, compat_proxy.clone());
                }
                // 建完图标唤醒主线程 RunLoop，菜单栏图标才会显示（tray-icon 的 tao 示例同款）
                #[cfg(target_os = "macos")]
                {
                    use objc2_core_foundation::CFRunLoop;
                    if let Some(run_loop) = CFRunLoop::main() {
                        run_loop.wake_up();
                    }
                }
            }
            #[cfg(windows)]
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            })) => actions::open_in_browser(&model::TrayNavigation::default()),
            // 鼠标移到图标上：趁弹菜单之前按最新状态重建（设置、供应商增删等没有单独事件的变化
            // 也靠写接口的通知刷新；模型没变不会动菜单）
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Enter { .. })) => {
                worker::send(worker::Request::Refresh)
            }
            Event::UserEvent(UserEvent::Tray(_)) => {}
            Event::UserEvent(UserEvent::Model(entries)) => {
                labels = TrayTexts::current();
                native = attach_model(&entries);
                if quitting {
                    if let Some(quit) = &native.quit {
                        quit.set_text(labels.quitting);
                    }
                }
                if let Some(icon) = &tray {
                    icon.set_menu(Some(Box::new(native.menu.clone())));
                }
                // 换了新的 Menu 对象：第三方托盘宿主下右键也要弹新菜单
                #[cfg(windows)]
                compat::remember_menu(&native.menu);
            }
            Event::UserEvent(UserEvent::Menu(event)) => match model::parse_action(&event.id.0) {
                Some(TrayAction::Open(navigation)) => actions::open_in_browser(&navigation),
                Some(TrayAction::Quit) => {
                    // 与 Ctrl+C 同一条优雅关闭路径（撤回客户端、停代理）。撤回失败时服务会重新
                    // 监听继续运行，这时可以再点一次退出。
                    quitting = true;
                    if let Some(quit) = &native.quit {
                        quit.set_text(labels.quitting);
                    }
                    crate::request_shutdown();
                }
                Some(action) => worker::send(worker::Request::Action(action)),
                // 说明行等不可点的项；打勾项点了会自己翻转勾选，按实际状态重建
                None => worker::send(worker::Request::ForceRefresh),
            },
            Event::UserEvent(UserEvent::ServerExited(result)) => {
                // 先移除图标，免得 Windows 通知区残留一个点了没反应的图标
                tray.take();
                match result {
                    Ok(()) => *control_flow = ControlFlow::Exit,
                    Err(error) => {
                        log::error!("[Tray] 服务退出: {error}");
                        eprintln!("{error}");
                        std::process::exit(1);
                    }
                }
            }
            _ => {}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_icon_decodes_to_rgba() {
        load_icon().expect("bundled tray icon decodes");
    }

    #[test]
    fn ampersands_in_names_are_shown_literally() {
        assert_eq!(menu_text("R&D Gateway"), "R&&D Gateway");
        assert_eq!(menu_text("plain"), "plain");
    }
}
