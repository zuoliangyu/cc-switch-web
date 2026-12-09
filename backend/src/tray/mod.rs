//! 系统托盘（只在 Windows / macOS 编译）。设计见 `docs-dev/web-tray-design-2026-12.md`。
//!
//! `tray-icon` 要求：macOS 在**主线程**跑事件循环、且循环启动后才能建图标；Windows 要求事件循环
//! 跑在建图标的线程上。所以开托盘时主线程跑 tao 事件循环（不建任何窗口），HTTP 服务放到另起的
//! 线程里的 tokio 运行时上，两边经 `EventLoopProxy` 与进程内的关闭请求通信。
//!
//! 分层（照上游 `tray.rs`）：
//! - [`model`]：纯数据的菜单模型、问题区、反馈行、悬停提示与文案（不依赖 muda / tao，单测覆盖）；
//! - [`quota`]：额度文字（纯逻辑）；
//! - [`collect`]：tokio 侧取快照（服务层 / DAO）；
//! - [`usage`]：托盘自己的额度缓存与刷新；
//! - [`status`]：问题区 / 反馈行里托盘自己记的那部分；
//! - [`worker`]：tokio 侧订阅事件、合并抖动后重建模型，执行点击动作（[`actions`]）；
//! - 本文件：主线程把模型挂到 muda 原生菜单上、改图标圆点与悬停提示，收点击、发回 tokio 侧。
//!
//! Windows 左键单击图标打开浏览器、右键弹菜单；macOS 点击弹菜单。

mod actions;
mod collect;
mod model;
mod quota;
mod status;
mod usage;
mod worker;

use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::app_config::AppType;
use crate::WebServerOptions;

#[cfg(windows)]
mod compat;

use model::{TrayAction, TrayEntry, TrayIndicator, TrayModel, TrayTexts};
pub(crate) use worker::{notify_changed, quit_failed, server_ready};

pub(crate) enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    /// tokio 侧重建好的菜单模型与图标状态
    Model(TrayModel),
    /// 额度查回来了：各应用行的新标题（就地改，不换菜单）
    Titles(Vec<(AppType, String)>),
    /// 点了「退出」后撤回客户端失败，服务继续运行：「退出」恢复可点
    QuitFailed,
    /// 服务线程结束（正常关闭或启动失败）
    ServerExited(Result<(), String>),
}

// ─── 图标 ────────────────────────────────────────────────────────────────────

/// 托盘图标：Windows 用应用图标；macOS 菜单栏用模板图（跟系统深浅色走）。
#[cfg(windows)]
const ICON_PNG: &[u8] = include_bytes!("../../assets/tray/32x32.png");
#[cfg(target_os = "macos")]
const ICON_PNG: &[u8] = include_bytes!("../../assets/tray/statusbar_template_3x.png");

/// macOS 的图标是模板图：只看不透明度，由系统按菜单栏深浅色着色。
const ICON_IS_TEMPLATE: bool = cfg!(target_os = "macos");
/// 托盘图标要不要设悬停提示。macOS 不设（上游：提示框有时会卡在屏幕上不收起）。
const TOOLTIP_ENABLED: bool = cfg!(not(target_os = "macos"));

/// 圆点颜色（彩色图标用，同上游画板 `--sys-dot`）。
const PROBLEM_DOT_RGB: [u8; 3] = [0xF7, 0x63, 0x0C];
/// 圆点半径、连同外圈透明边的半径（占图标边长的比例）。
const DOT_RADIUS: f32 = 0.15;
const DOT_RING_RADIUS: f32 = 0.21;

/// 解码好的图标像素（8 位 RGBA）。
struct IconImage {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

fn decode_icon() -> Result<IconImage, String> {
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
    Ok(IconImage {
        rgba: buf,
        width: info.width,
        height: info.height,
    })
}

fn to_icon(rgba: Vec<u8>, width: u32, height: u32) -> Result<Icon, String> {
    Icon::from_rgba(rgba, width, height).map_err(|e| format!("创建托盘图标失败: {e}"))
}

/// 出问题时的图标：右下角一个实心圆点，圆点外挖一圈透明边和图形隔开（照上游
/// `icon_with_problem_dot`）。模板图画黑点（单色，由系统着色）；彩色图画橙点。尺寸对不上的
/// 数据原样返回。
fn icon_with_problem_dot(rgba: &[u8], width: u32, height: u32, template: bool) -> Vec<u8> {
    let mut rgba = rgba.to_vec();
    if width == 0 || height == 0 || rgba.len() != (width as usize) * (height as usize) * 4 {
        return rgba;
    }
    let size = width.min(height) as f32;
    let dot_radius = size * DOT_RADIUS;
    let ring_radius = size * DOT_RING_RADIUS;
    let (cx, cy) = (width as f32 - ring_radius, height as f32 - ring_radius);
    let color = if template { [0, 0, 0] } else { PROBLEM_DOT_RGB };
    let x0 = (cx - ring_radius - 1.0).max(0.0) as u32;
    let y0 = (cy - ring_radius - 1.0).max(0.0) as u32;
    for y in y0..height {
        for x in x0..width {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let distance = (dx * dx + dy * dy).sqrt();
            // 边缘各留半个像素做抗锯齿。
            let cut = (ring_radius + 0.5 - distance).clamp(0.0, 1.0);
            if cut <= 0.0 {
                continue;
            }
            let i = ((y * width + x) * 4) as usize;
            let fill = (dot_radius + 0.5 - distance).clamp(0.0, 1.0);
            if fill > 0.0 {
                // 圆点（含边缘）整个落在透明圈里，底下原本的像素已经挖掉了。
                rgba[i..i + 3].copy_from_slice(&color);
                rgba[i + 3] = (255.0 * fill).round() as u8;
            } else {
                rgba[i + 3] = (f32::from(rgba[i + 3]) * (1.0 - cut)).round() as u8;
            }
        }
    }
    rgba
}

fn build_tray(menu: &Menu, base: &IconImage) -> Result<TrayIcon, String> {
    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu.clone()))
        .with_icon(to_icon(base.rgba.clone(), base.width, base.height)?);
    // Windows：左键打开浏览器、右键弹菜单；macOS：点击弹菜单，模板图标，不设 tooltip（上游：提示框会卡住）
    #[cfg(windows)]
    let builder = builder
        .with_menu_on_left_click(false)
        .with_tooltip(model::DEFAULT_TRAY_TOOLTIP);
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_as_template(true);
    builder.build().map_err(|e| e.to_string())
}

/// 问题区有内容时托盘图标加圆点、悬停提示写第一条问题；问题都消失后换回原图标和提示。只在
/// 变了时才动。`applied` 是托盘上现在的状态。
fn apply_indicator(
    tray: &TrayIcon,
    base: &IconImage,
    applied: &mut Option<(bool, String)>,
    indicator: &TrayIndicator,
) {
    let tooltip = if TOOLTIP_ENABLED {
        indicator.tooltip.clone()
    } else {
        String::new()
    };
    let (icon_changed, tooltip_changed) =
        model::plan_indicator_update(applied, indicator.has_dot, tooltip.clone(), TOOLTIP_ENABLED);
    if icon_changed {
        let rgba = if indicator.has_dot {
            icon_with_problem_dot(&base.rgba, base.width, base.height, ICON_IS_TEMPLATE)
        } else {
            base.rgba.clone()
        };
        match to_icon(rgba, base.width, base.height) {
            // macOS 上换图标会清掉模板标记，要用模板方式设，否则深色菜单栏里是黑图标。
            #[cfg(target_os = "macos")]
            Ok(icon) => {
                if let Err(error) = tray.set_icon_templated(Some(icon)) {
                    log::warn!("[Tray] 更新托盘图标失败: {error}");
                }
            }
            #[cfg(not(target_os = "macos"))]
            Ok(icon) => {
                if let Err(error) = tray.set_icon(Some(icon)) {
                    log::warn!("[Tray] 更新托盘图标失败: {error}");
                }
            }
            Err(error) => log::warn!("[Tray] {error}"),
        }
    }
    if tooltip_changed {
        if let Err(error) = tray.set_tooltip(Some(&tooltip)) {
            log::warn!("[Tray] 更新托盘悬停提示失败: {error}");
        }
    }
}

// ─── 模型 → muda ──────────────────────────────────────────────────────────────

/// muda 把 `&` 当助记符前缀（Windows 下划线、macOS 去掉）；供应商名里的 `&` 要原样显示。
fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
}

/// 挂好的原生菜单。`quit` 留着句柄，点了「退出」后改成「正在退出…」；`sections` 是各应用行的
/// 子菜单，额度更新时就地改标题。
struct NativeMenu {
    menu: Menu,
    quit: Option<MenuItem>,
    sections: Vec<(AppType, Submenu)>,
}

impl NativeMenu {
    fn show_quitting(&self, texts: &TrayTexts) {
        if let Some(quit) = &self.quit {
            quit.set_text(texts.quitting);
            quit.set_enabled(false);
        }
    }

    fn set_titles(&self, titles: &[(AppType, String)]) {
        for (app, title) in titles {
            if let Some((_, submenu)) = self.sections.iter().find(|(a, _)| a == app) {
                submenu.set_text(menu_text(title));
            }
        }
    }
}

fn native_item(
    entry: &TrayEntry,
    native: &mut NativeMenu,
) -> Result<Box<dyn IsMenuItem>, tray_icon::menu::Error> {
    Ok(match entry {
        TrayEntry::Item { id, text, enabled } => {
            let item = MenuItem::with_id(id.as_str(), menu_text(text), *enabled, None);
            if id == model::QUIT_ID {
                native.quit = Some(item.clone());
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
            id,
            text,
            app,
            children,
        } => {
            let submenu = Submenu::with_id(id.as_str(), menu_text(text), true);
            for child in children {
                submenu.append(native_item(child, native)?.as_ref())?;
            }
            if let Some(app) = app {
                native.sections.push((app.clone(), submenu.clone()));
            }
            Box::new(submenu)
        }
        TrayEntry::Separator => Box::new(PredefinedMenuItem::separator()),
    })
}

/// 按模型建一份新的原生菜单（只能在主线程调用）。某一项挂不上只记日志，其余照常。
fn attach_model(entries: &[TrayEntry]) -> NativeMenu {
    let mut native = NativeMenu {
        menu: Menu::new(),
        quit: None,
        sections: Vec::new(),
    };
    for entry in entries {
        let appended =
            native_item(entry, &mut native).and_then(|item| native.menu.append(item.as_ref()));
        if let Err(error) = appended {
            log::warn!("[Tray] 构建托盘菜单失败: {error}");
        }
    }
    native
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
        chrono::Local::now(),
    ));
    let mut quitting = false;
    let base_icon = decode_icon();
    // 托盘上现在的（有没有圆点，悬停提示）；`None` = 还是建图标时的样子
    let mut applied_indicator: Option<(bool, String)> = None;

    #[cfg(windows)]
    let compat_proxy = event_loop.create_proxy();
    let mut tray: Option<TrayIcon> = None;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                // 事件循环跑起来以后再建图标（tray-icon#90）；没有交互桌面（例如作为服务运行）时
                // 会失败：只记日志，服务照常运行
                let built = base_icon
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|base| build_tray(&native.menu, base));
                match built {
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
            // 点图标：后台刷新额度（10 秒节流）。Windows 左键打开浏览器；弹出菜单的那次点击
            // （Windows 右键、macOS 任意键）里已经有反馈行了，算显示过，下次重建时拿掉。
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                ..
            })) => {
                worker::send(worker::Request::RefreshQuota);
                if cfg!(windows) && button == tray_icon::MouseButton::Left {
                    actions::open_in_browser(&model::TrayNavigation::default());
                } else {
                    status::mark_feedback_seen();
                }
            }
            // 鼠标移到图标上：趁弹菜单之前按最新状态重建（设置、供应商增删等没有单独事件的变化
            // 也靠写接口的通知刷新；模型没变不会动菜单），并在后台刷新额度
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Enter { .. })) => {
                worker::send(worker::Request::Refresh);
                worker::send(worker::Request::RefreshQuota);
            }
            Event::UserEvent(UserEvent::Tray(_)) => {}
            Event::UserEvent(UserEvent::Model(model)) => {
                labels = TrayTexts::current();
                native = attach_model(&model.entries);
                if quitting {
                    native.show_quitting(&labels);
                }
                if let Some(icon) = &tray {
                    icon.set_menu(Some(Box::new(native.menu.clone())));
                    if let Ok(base) = &base_icon {
                        apply_indicator(icon, base, &mut applied_indicator, &model.indicator);
                    }
                }
                // 换了新的 Menu 对象：第三方托盘宿主下右键也要弹新菜单
                #[cfg(windows)]
                compat::remember_menu(&native.menu);
            }
            // 额度更新：就地改各应用行标题，不换菜单（换菜单会把 macOS 上开着的菜单关掉）
            Event::UserEvent(UserEvent::Titles(titles)) => native.set_titles(&titles),
            Event::UserEvent(UserEvent::QuitFailed) => {
                // 服务重新监听、继续运行：「退出」恢复可点（tokio 侧随后整建菜单，问题区写原因）
                quitting = false;
                if let Some(quit) = &native.quit {
                    quit.set_enabled(true);
                }
            }
            Event::UserEvent(UserEvent::Menu(event)) => {
                let id = event.id.0.as_str();
                // 点问题行打开应用页：这个应用的问题算处理过了
                if let Some(app) = model::problem_row_app(id) {
                    if status::clear_app_problems(&app) {
                        worker::send(worker::Request::Refresh);
                    }
                }
                match model::parse_action(id) {
                    Some(TrayAction::Open(navigation)) => actions::open_in_browser(&navigation),
                    Some(TrayAction::Quit) => {
                        // 与 Ctrl+C 同一条优雅关闭路径（撤回客户端、停代理）。撤回失败时服务会重新
                        // 监听继续运行，问题区写原因，「退出」恢复可点（`QuitFailed`）。
                        quitting = true;
                        status::begin_quit();
                        native.show_quitting(&labels);
                        crate::request_shutdown();
                    }
                    Some(action) => worker::send(worker::Request::Action(action)),
                    // 说明行等不可点的项；打勾项点了会自己翻转勾选，按实际状态重建
                    None => worker::send(worker::Request::ForceRefresh),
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
    fn bundled_icon_decodes_to_rgba() {
        let image = decode_icon().expect("bundled tray icon decodes");
        to_icon(image.rgba, image.width, image.height).expect("tray icon builds");
    }

    #[test]
    fn ampersands_in_names_are_shown_literally() {
        assert_eq!(menu_text("R&D Gateway"), "R&&D Gateway");
        assert_eq!(menu_text("plain"), "plain");
    }

    #[test]
    fn problem_dot_sits_bottom_right_with_a_clear_ring() {
        let size = 72u32;
        let pixel = |rgba: &[u8], x: u32, y: u32| {
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].to_vec()
        };
        // 整张图都是不透明白色，方便看哪里被挖掉、哪里画了点。
        let base = vec![255; (size * size * 4) as usize];

        let colored = icon_with_problem_dot(&base, size, size, false);
        let dot_center = size - (size as f32 * DOT_RING_RADIUS) as u32;
        assert_eq!(
            pixel(&colored, dot_center, dot_center),
            vec![0xF7, 0x63, 0x0C, 255]
        );
        // 圆点和圈之间是透明的。
        let ring = dot_center - (size as f32 * (DOT_RADIUS + DOT_RING_RADIUS) / 2.0) as u32;
        assert_eq!(pixel(&colored, ring, dot_center)[3], 0);
        // 左上角不动。
        assert_eq!(pixel(&colored, 2, 2), vec![255, 255, 255, 255]);

        let template = icon_with_problem_dot(&base, size, size, true);
        assert_eq!(pixel(&template, dot_center, dot_center), vec![0, 0, 0, 255]);
        assert_eq!(pixel(&template, 2, 2), vec![255, 255, 255, 255]);

        // 尺寸对不上的数据原样返回，不越界。
        assert_eq!(
            icon_with_problem_dot(&[1, 2, 3], 4, 4, false),
            vec![1, 2, 3]
        );
    }
}
