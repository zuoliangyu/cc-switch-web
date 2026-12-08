//! tokio 侧的托盘工作者：等服务就绪后取快照建菜单模型，订阅 `events::subscribe()`（浏览器
//! SSE 用的同一条广播）和写接口的完成通知，合并抖动后重建，模型变了才经 `EventLoopProxy`
//! 发给主线程；菜单点击的动作也在这里执行。
//!
//! macOS 上 muda 菜单只能在主线程建和改，所以这里只产出纯数据的 [`TrayEntry`]。

use std::sync::OnceLock;
use std::time::Duration;

use tao::event_loop::EventLoopProxy;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::store::AppState;

use super::model::{TrayAction, TrayEntry};
use super::UserEvent;

/// 合并抖动：这段时间内的多次变化只重建一次。
const DEBOUNCE: Duration = Duration::from_millis(200);

/// 这些事件和托盘菜单无关（用量明细、会话索引、工具安装进度、WebDAV 同步状态），不重建。
const IGNORED_EVENTS: &[&str] = &[
    crate::events::EVENT_USAGE_LOG_RECORDED,
    "session-index-status",
    "tool-lifecycle-progress",
    "webdav-sync-status-updated",
];

pub(crate) enum Request {
    /// 状态可能变了：合并抖动后重建，模型没变就不动菜单。
    Refresh,
    /// 一定要把菜单换成最新的（点了打勾项，原生菜单会自己翻转勾选）。
    ForceRefresh,
    Action(TrayAction),
}

static REQUESTS: OnceLock<mpsc::UnboundedSender<Request>> = OnceLock::new();
static STATE: OnceLock<AppState> = OnceLock::new();

/// 建请求通道（`tray::run` 调一次）。没有托盘时通道不存在，[`send`] 什么都不做。
pub(crate) fn channel() -> mpsc::UnboundedReceiver<Request> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let _ = REQUESTS.set(sender);
    receiver
}

pub(crate) fn send(request: Request) {
    if let Some(sender) = REQUESTS.get() {
        let _ = sender.send(request);
    }
}

/// 服务启动完（数据库、模式接管、累加式导入都做完）后调用：托盘开始取快照。
pub fn server_ready(state: &AppState) {
    let _ = STATE.set(state.clone());
    send(Request::Refresh);
}

/// 一个写接口（非 GET）成功返回后调用：设置、供应商增删改、模式、账号等没有单独的事件，
/// 靠这条通知刷新托盘。
pub fn notify_changed() {
    send(Request::Refresh);
}

async fn rebuild(state: &AppState) -> Option<Vec<TrayEntry>> {
    let running = state.proxy_service.is_running().await;
    let state = state.clone();
    tokio::task::spawn_blocking(move || super::collect::collect_model(&state, running))
        .await
        .map_err(|error| log::warn!("[Tray] 重建菜单任务失败: {error}"))
        .ok()
}

pub(crate) async fn run(
    proxy: EventLoopProxy<UserEvent>,
    mut requests: mpsc::UnboundedReceiver<Request>,
) {
    let mut events = crate::events::subscribe();
    let mut last: Option<Vec<TrayEntry>> = None;
    let mut due: Option<Instant> = None;
    let mut force = false;
    let schedule = |due: &mut Option<Instant>| {
        if due.is_none() {
            *due = Some(Instant::now() + DEBOUNCE);
        }
    };
    loop {
        let deadline = due;
        let wait = async move {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            request = requests.recv() => match request {
                None => return,
                Some(Request::Refresh) => schedule(&mut due),
                Some(Request::ForceRefresh) => {
                    force = true;
                    schedule(&mut due);
                }
                Some(Request::Action(action)) => match STATE.get() {
                    // 不占住这个循环：切换可能要几秒，期间照样响应别的变化
                    Some(state) => {
                        let state = state.clone();
                        tokio::spawn(async move {
                            super::actions::run(state, action).await;
                            send(Request::ForceRefresh);
                        });
                    }
                    None => {
                        log::info!("[Tray] 服务还没启动好，稍后再试");
                        force = true;
                        schedule(&mut due);
                    }
                },
            },
            event = events.recv() => match event {
                Ok(event) if IGNORED_EVENTS.contains(&event.name.as_str()) => {}
                Ok(_) | Err(RecvError::Lagged(_)) => schedule(&mut due),
                // 广播的发送端是全局的，不会关；真关了就重新订阅
                Err(RecvError::Closed) => events = crate::events::subscribe(),
            },
            () = wait => {
                due = None;
                let Some(state) = STATE.get() else {
                    continue;
                };
                let Some(entries) = rebuild(state).await else {
                    continue;
                };
                // 模型没变就不动菜单：macOS 上换菜单会把正开着的菜单关掉
                if force || last.as_ref() != Some(&entries) {
                    if proxy.send_event(UserEvent::Model(entries.clone())).is_err() {
                        // 事件循环已经退出
                        return;
                    }
                    last = Some(entries);
                }
                force = false;
            }
        }
    }
}
