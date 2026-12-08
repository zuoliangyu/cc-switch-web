//! 系统托盘（只在 Windows / macOS 编译）。设计见 `docs-dev/web-tray-design-2026-12.md`。
//!
//! `tray-icon` 要求：macOS 在**主线程**跑事件循环、且循环启动后才能建图标；Windows 要求事件循环
//! 跑在建图标的线程上。所以开托盘时主线程跑 tao 事件循环（不建任何窗口），HTTP 服务放到另起的
//! 线程里的 tokio 运行时上，两边经 `EventLoopProxy` 与进程内的关闭请求通信。
//!
//! T1：菜单只有「在浏览器中打开」「退出」；Windows 左键单击图标也打开浏览器。

use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::WebServerOptions;

#[cfg(windows)]
mod compat;

enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    /// 服务线程结束（正常关闭或启动失败）
    ServerExited(Result<(), String>),
}

/// 菜单文字（跟设置里的界面语言走；没设时用中文，与 Web 界面的默认语言一致）。
struct Labels {
    open: &'static str,
    quit: &'static str,
    quitting: &'static str,
    tooltip: &'static str,
}

fn labels_for(language: Option<&str>) -> Labels {
    match language.unwrap_or("zh") {
        lang if lang.starts_with("en") => Labels {
            open: "Open CC Switch in Browser",
            quit: "Quit",
            quitting: "Quitting…",
            tooltip: "CC Switch",
        },
        lang if lang.starts_with("ja") => Labels {
            open: "ブラウザーで CC Switch を開く",
            quit: "終了",
            quitting: "終了しています…",
            tooltip: "CC Switch",
        },
        _ => Labels {
            open: "在浏览器中打开 CC Switch",
            quit: "退出",
            quitting: "正在退出…",
            tooltip: "CC Switch",
        },
    }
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

fn build_tray(menu: &Menu, labels: &Labels) -> Result<TrayIcon, String> {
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
        let _ = labels;
        builder.with_icon_as_template(true)
    };
    builder.build().map_err(|e| e.to_string())
}

fn open_in_browser() {
    match crate::local_browser_url() {
        Some(url) => {
            if let Err(error) = open::that_detached(&url) {
                log::warn!("[Tray] 打开浏览器失败: {url}: {error}");
            }
        }
        None => log::info!("[Tray] 服务还没启动好，稍后再试"),
    }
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

    let proxy = event_loop.create_proxy();
    let spawned = std::thread::Builder::new()
        .name("cc-switch-web-server".into())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("tokio runtime init failed: {e}"))
                .and_then(|runtime| runtime.block_on(crate::run_web_server_with_options(options)));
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

    let labels = labels_for(crate::settings::get_settings().language.as_deref());
    let menu = Menu::new();
    let open_item = MenuItem::new(labels.open, true, None);
    let quit_item = MenuItem::new(labels.quit, true, None);
    if let Err(error) =
        menu.append_items(&[&open_item, &PredefinedMenuItem::separator(), &quit_item])
    {
        log::warn!("[Tray] 构建托盘菜单失败: {error}");
    }

    #[cfg(windows)]
    let compat_proxy = event_loop.create_proxy();
    let mut tray: Option<TrayIcon> = None;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                // 事件循环跑起来以后再建图标（tray-icon#90）；没有交互桌面（例如作为服务运行）时
                // 会失败：只记日志，服务照常运行
                match build_tray(&menu, &labels) {
                    Ok(icon) => tray = Some(icon),
                    Err(error) => log::warn!("[Tray] 创建托盘图标失败，服务照常运行: {error}"),
                }
                // 第三方托盘宿主（如 MyDockFinder）取不到图标矩形时补发点击、自己弹菜单
                #[cfg(windows)]
                if let Some(icon) = &tray {
                    compat::install(icon, &menu, compat_proxy.clone());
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
            })) => open_in_browser(),
            Event::UserEvent(UserEvent::Tray(_)) => {}
            Event::UserEvent(UserEvent::Menu(event)) => {
                if event.id == *open_item.id() {
                    open_in_browser();
                } else if event.id == *quit_item.id() {
                    // 与 Ctrl+C 同一条优雅关闭路径（撤回客户端、停代理）。撤回失败时服务会重新监听
                    // 继续运行，这时可以再点一次退出。
                    quit_item.set_text(labels.quitting);
                    crate::request_shutdown();
                }
            }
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
    fn labels_follow_interface_language_and_default_to_chinese() {
        assert_eq!(labels_for(None).quit, "退出");
        assert_eq!(labels_for(Some("zh")).quit, "退出");
        assert_eq!(labels_for(Some("en")).quit, "Quit");
        assert_eq!(labels_for(Some("en-US")).quit, "Quit");
        assert_eq!(labels_for(Some("ja")).quit, "終了");
        // 不认识的语言退回中文
        assert_eq!(labels_for(Some("de")).quit, "退出");
    }

    #[test]
    fn bundled_icon_decodes_to_rgba() {
        load_icon().expect("bundled tray icon decodes");
    }
}
