//! Windows：兼容 MyDockFinder 这类接管了系统托盘的第三方宿主（照上游 `tray_compat.rs`）。
//!
//! tray-icon 收到托盘回调后要先用 `Shell_NotifyIconGetRect` 取图标矩形，取不到就把这次
//! 消息整个丢掉。第三方宿主转发了点击，却不支持这个查询，于是左右键都没有点击事件，
//! 浏览器打不开、菜单也弹不出；有的宿主右键还直接发 `WM_CONTEXTMENU`。
//!
//! 这里给托盘的隐藏窗口加一层子类：取不到矩形时，把光标位置当作图标补发一次点击，经事件循环
//! 交给 `tray::run` 里同一套托盘事件处理（左键 = 在浏览器中打开）；右键再自己弹出当前菜单。
//! Explorer 下矩形取得到，消息原样交给 tray-icon。
//!
//! 子类过程、补发的点击和弹菜单都在建图标的主线程上，状态放线程局部变量。

use std::cell::RefCell;
use std::time::{Duration, Instant};

use tao::event_loop::EventLoopProxy;
use tray_icon::dpi::{PhysicalPosition, PhysicalSize};
use tray_icon::menu::{ContextMenu, Menu};
use tray_icon::{MouseButton, MouseButtonState, Rect, TrayIcon, TrayIconEvent, TrayIconId};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, S_OK, WPARAM};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconGetRect,
    NOTIFYICONIDENTIFIER,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, PostMessageW, SetForegroundWindow, TrackPopupMenu, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP,
};

use super::UserEvent;

/// tray-icon 注册图标时用的回调消息（它内部的 `WM_USER_TRAYICON`，0.28 仍是 6002）。
const TRAY_CALLBACK_MSG: u32 = 6002;
/// 这层子类的 id，和 muda 挂在同一窗口上的菜单子类（200 / 202）错开。
const SUBCLASS_ID: usize = 0x4343_5357;
/// 补发右键后弹菜单：投递给自己，等当前窗口过程返回后再弹（`TrackPopupMenu` 会跑嵌套消息循环）。
const SHOW_MENU_MSG: u32 = WM_APP + 0x0353;
/// 一次右键可能既有回调又有 `WM_CONTEXTMENU`：这段时间内的第二条不再处理。
const RIGHT_CLICK_DEDUP: Duration = Duration::from_millis(300);

struct State {
    id: TrayIconId,
    proxy: EventLoopProxy<UserEvent>,
    /// 当前挂在托盘上的菜单（换了菜单对象时用 `remember_menu` 更新）。
    menu: Option<Menu>,
    right_click: RightClickDedup,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 托盘建好后调用一次（主线程）。
pub(super) fn install(icon: &TrayIcon, menu: &Menu, proxy: EventLoopProxy<UserEvent>) {
    STATE.with_borrow_mut(|state| {
        *state = Some(State {
            id: icon.id().clone(),
            proxy,
            menu: None,
            right_click: RightClickDedup::default(),
        })
    });
    remember_menu(menu);
    let hwnd = icon.window_handle();
    if unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0) } == 0 {
        log::warn!(
            "[TrayCompat] 挂托盘窗口子类失败: {}",
            std::io::Error::last_os_error()
        );
        STATE.with_borrow_mut(|state| *state = None);
    }
}

/// 托盘换成另一个菜单对象（`TrayIcon::set_menu`）时调用；原地增删菜单项不用。
pub(super) fn remember_menu(menu: &Menu) {
    STATE.with_borrow_mut(|state| {
        if let Some(state) = state {
            state.menu = Some(menu.clone());
        }
    });
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        SHOW_MENU_MSG => {
            show_menu(hwnd, wparam as isize as i32, lparam as i32);
            return 0;
        }
        WM_NCDESTROY => {
            // 窗口销毁前摘掉子类（托盘图标随服务退出被移除时）
            RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
            STATE.with_borrow_mut(|state| *state = None);
        }
        _ => {}
    }
    match decide(
        msg,
        lparam,
        || icon_rect_available(hwnd, wparam as u32),
        claim_right_click,
    ) {
        Action::PassThrough => DefSubclassProc(hwnd, msg, wparam, lparam),
        Action::Swallow => 0,
        Action::Post(button) => {
            post_click(hwnd, button);
            0
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    /// 原样交给 tray-icon
    PassThrough,
    /// 吞掉（重复的右键）
    Swallow,
    /// 吞掉并补发这个键的点击
    Post(MouseButton),
}

/// 子类过程对一条消息怎么处理。`rect_available` 只在托盘回调的抬键消息上才查；
/// `claim_right` 记下一次右键，和上一次隔得太近（同一次右键的第二条消息）时返回 false。
fn decide(
    msg: u32,
    lparam: LPARAM,
    rect_available: impl FnOnce() -> bool,
    claim_right: impl FnOnce() -> bool,
) -> Action {
    match msg {
        // tray-icon 没调 NIM_SETVERSION，走旧协议：wParam 是图标 id，lParam 是鼠标消息。
        TRAY_CALLBACK_MSG if matches!(lparam as u32, WM_LBUTTONUP | WM_RBUTTONUP) => {
            let button = if lparam as u32 == WM_LBUTTONUP {
                MouseButton::Left
            } else {
                MouseButton::Right
            };
            if rect_available() {
                // 正常托盘：交给 tray-icon；右键记一下，紧跟着的 WM_CONTEXTMENU 不再补发
                if button == MouseButton::Right {
                    claim_right();
                }
                Action::PassThrough
            } else if button == MouseButton::Left || claim_right() {
                Action::Post(button)
            } else {
                Action::Swallow
            }
        }
        WM_CONTEXTMENU => {
            if claim_right() {
                Action::Post(MouseButton::Right)
            } else {
                Action::Swallow
            }
        }
        _ => Action::PassThrough,
    }
}

fn icon_rect_available(hwnd: HWND, id: u32) -> bool {
    let nid = NOTIFYICONIDENTIFIER {
        cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: id,
        ..unsafe { std::mem::zeroed() }
    };
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    unsafe { Shell_NotifyIconGetRect(&nid, &mut rect) == S_OK }
}

#[derive(Default)]
struct RightClickDedup {
    last: Option<Instant>,
}

impl RightClickDedup {
    /// 记下这次右键；离上次不到 `RIGHT_CLICK_DEDUP` 就算同一次，返回 false。
    fn claim(&mut self, now: Instant) -> bool {
        let duplicate = self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < RIGHT_CLICK_DEDUP);
        self.last = Some(now);
        !duplicate
    }
}

fn claim_right_click() -> bool {
    let now = Instant::now();
    STATE.with_borrow_mut(|state| {
        state
            .as_mut()
            .is_some_and(|state| state.right_click.claim(now))
    })
}

/// 拿不到图标矩形：把光标处当成图标（1×1 的矩形）。
fn synthesized_click(id: TrayIconId, button: MouseButton, x: i32, y: i32) -> TrayIconEvent {
    let position = PhysicalPosition::new(f64::from(x), f64::from(y));
    TrayIconEvent::Click {
        id,
        position,
        rect: Rect {
            position,
            size: PhysicalSize::new(1, 1),
        },
        button,
        button_state: MouseButtonState::Up,
    }
}

/// 点击经事件循环交给托盘事件处理（和 tray-icon 的点击一样走代理）；右键另外投递弹菜单。
fn post_click(hwnd: HWND, button: MouseButton) {
    let mut cursor = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut cursor) } == 0 {
        return;
    }
    STATE.with_borrow(|state| {
        if let Some(state) = state {
            let event = synthesized_click(state.id.clone(), button, cursor.x, cursor.y);
            let _ = state.proxy.send_event(UserEvent::Tray(event));
        }
    });
    if button == MouseButton::Right {
        unsafe {
            PostMessageW(
                hwnd,
                SHOW_MENU_MSG,
                cursor.x as isize as WPARAM,
                cursor.y as LPARAM,
            )
        };
    }
}

/// 和 tray-icon 弹托盘菜单一样：托盘窗口上挂着 muda 的子类，菜单项点击照常派发。
fn show_menu(hwnd: HWND, x: i32, y: i32) {
    // 取一份菜单引用（不持有 RefCell 借用）：弹菜单期间的嵌套消息循环可能重入子类过程，
    // 也可能换掉菜单，手里这份保证句柄在弹出期间有效
    let Some(menu) = STATE.with_borrow(|state| state.as_ref().and_then(|s| s.menu.clone())) else {
        return;
    };
    unsafe {
        // 先把隐藏窗口提到前台，点菜单外面时菜单才会收起
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu.hpopupmenu() as _,
            TPM_BOTTOMALIGN | TPM_LEFTALIGN,
            x,
            y,
            0,
            hwnd,
            std::ptr::null(),
        );
        // Shell 文档建议托盘菜单收起后投递一条无害消息，让任务切换收尾
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decide_with(msg: u32, lparam: u32, rect: bool, claim: bool) -> (Action, bool, bool) {
        let mut rect_queried = false;
        let mut claimed = false;
        let action = decide(
            msg,
            lparam as LPARAM,
            || {
                rect_queried = true;
                rect
            },
            || {
                claimed = true;
                claim
            },
        );
        (action, rect_queried, claimed)
    }

    #[test]
    fn explorer_clicks_pass_through_to_tray_icon() {
        // 取得到矩形：左键原样交出，不记右键
        assert_eq!(
            decide_with(TRAY_CALLBACK_MSG, WM_LBUTTONUP, true, true),
            (Action::PassThrough, true, false)
        );
        // 右键也原样交出，但要记一次，免得紧跟的 WM_CONTEXTMENU 再弹一次菜单
        assert_eq!(
            decide_with(TRAY_CALLBACK_MSG, WM_RBUTTONUP, true, true),
            (Action::PassThrough, true, true)
        );
    }

    #[test]
    fn third_party_host_clicks_are_reposted() {
        assert_eq!(
            decide_with(TRAY_CALLBACK_MSG, WM_LBUTTONUP, false, true),
            (Action::Post(MouseButton::Left), true, false)
        );
        assert_eq!(
            decide_with(TRAY_CALLBACK_MSG, WM_RBUTTONUP, false, true),
            (Action::Post(MouseButton::Right), true, true)
        );
        // 同一次右键的第二条消息吞掉
        assert_eq!(
            decide_with(TRAY_CALLBACK_MSG, WM_RBUTTONUP, false, false),
            (Action::Swallow, true, true)
        );
    }

    #[test]
    fn context_menu_message_opens_menu_once() {
        assert_eq!(
            decide_with(WM_CONTEXTMENU, 0, true, true),
            (Action::Post(MouseButton::Right), false, true)
        );
        assert_eq!(
            decide_with(WM_CONTEXTMENU, 0, true, false),
            (Action::Swallow, false, true)
        );
    }

    #[test]
    fn other_messages_are_untouched_without_querying_the_shell() {
        // 按下、移动等回调和别的窗口消息都不查矩形、不记右键
        for (msg, lparam) in [
            (TRAY_CALLBACK_MSG, 0x0201), // WM_LBUTTONDOWN
            (TRAY_CALLBACK_MSG, 0x0200), // WM_MOUSEMOVE
            (WM_NULL, WM_RBUTTONUP),
        ] {
            assert_eq!(
                decide_with(msg, lparam, false, true),
                (Action::PassThrough, false, false)
            );
        }
    }

    #[test]
    fn right_clicks_within_dedup_window_count_once() {
        let start = Instant::now();
        let mut dedup = RightClickDedup::default();
        assert!(dedup.claim(start));
        assert!(!dedup.claim(start + Duration::from_millis(100)));
        // 窗口从最近一次算起
        assert!(!dedup.claim(start + Duration::from_millis(350)));
        assert!(dedup.claim(start + Duration::from_millis(700)));
    }

    #[test]
    fn synthesized_click_uses_cursor_as_icon() {
        let event = synthesized_click(TrayIconId::new("t"), MouseButton::Left, -20, 1040);
        let TrayIconEvent::Click {
            id,
            position,
            rect,
            button,
            button_state,
        } = event
        else {
            panic!("expected click");
        };
        assert_eq!(id, TrayIconId::new("t"));
        assert_eq!((position.x, position.y), (-20.0, 1040.0));
        assert_eq!((rect.position.x, rect.position.y), (-20.0, 1040.0));
        assert_eq!((rect.size.width, rect.size.height), (1, 1));
        assert_eq!(button, MouseButton::Left);
        assert_eq!(button_state, MouseButtonState::Up);
    }
}
