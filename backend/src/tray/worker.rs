//! tokio 侧的托盘工作者：等服务就绪后取快照建菜单模型，订阅 `events::subscribe()`（浏览器
//! SSE 用的同一条广播）和写接口的完成通知，合并抖动后重建，模型变了才经 `EventLoopProxy`
//! 发给主线程；菜单点击的动作、额度刷新也在这里执行。
//!
//! macOS 上 muda 菜单只能在主线程建和改，所以这里只产出纯数据的 [`TrayModel`]。额度查回来后
//! 只把各应用行的新标题发给主线程就地改（不整建菜单，免得把 macOS 上开着的菜单关掉）。

use std::sync::OnceLock;
use std::time::Duration;

use tao::event_loop::EventLoopProxy;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::app_config::AppType;
use crate::store::AppState;

use super::collect::CollectInputs;
use super::model::{app_titles, same_except_titles, TrayAction, TrayModel};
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
    /// 鼠标移到图标上 / 点了图标：后台刷新各应用在用那家的额度（10 秒节流）。
    RefreshQuota,
    /// 额度查回来了：把各应用行的新标题发给主线程就地改。
    QuotaUpdated,
    /// 点了「退出」后撤回客户端失败，服务继续运行。
    QuitFailed,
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

/// 点「退出」后撤回客户端失败、服务重新监听继续运行时调用：托盘问题区写出原因，「退出」恢复可点。
pub fn quit_failed(reason: &str) {
    super::status::record_quit_failure(reason.to_string());
    send(Request::QuitFailed);
}

async fn rebuild(state: &AppState) -> Option<TrayModel> {
    let inputs = CollectInputs {
        service_running: state.proxy_service.is_running().await,
        startup_failures: state
            .mode_startup_errors
            .read()
            .await
            .keys()
            .cloned()
            .collect(),
        agy_labels: crate::commands::agy_account_manager().known_labels().await,
    };
    let state = state.clone();
    tokio::task::spawn_blocking(move || super::collect::collect_model(&state, inputs))
        .await
        .map_err(|error| log::warn!("[Tray] 重建菜单任务失败: {error}"))
        .ok()
}

/// `provider-switched`（托盘或浏览器里切换成功）：这个应用的问题行算处理过了。
fn switched_app(event: &crate::events::ServerEvent) -> Option<AppType> {
    if event.name != "provider-switched" {
        return None;
    }
    event.payload.get("appType")?.as_str()?.parse().ok()
}

pub(crate) async fn run(
    proxy: EventLoopProxy<UserEvent>,
    mut requests: mpsc::UnboundedReceiver<Request>,
) {
    let mut events = crate::events::subscribe();
    let mut last: Option<TrayModel> = None;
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
                Some(Request::RefreshQuota) => {
                    if let Some(state) = STATE.get() {
                        let state = state.clone();
                        tokio::spawn(async move {
                            if super::usage::refresh_all(state).await {
                                send(Request::QuotaUpdated);
                            }
                        });
                    }
                }
                Some(Request::QuotaUpdated) => {
                    let Some(state) = STATE.get() else {
                        continue;
                    };
                    // 只改标题。其余也变了（如额度说明行）就留到下次重建（悬停时，菜单还没打开）
                    if let Some(model) = rebuild(state).await {
                        let titles = app_titles(&model.entries);
                        if proxy.send_event(UserEvent::Titles(titles)).is_err() {
                            return;
                        }
                        if last.as_ref().is_some_and(|prev| same_except_titles(prev, &model)) {
                            last = Some(model);
                        }
                    }
                }
                Some(Request::QuitFailed) => {
                    if proxy.send_event(UserEvent::QuitFailed).is_err() {
                        return;
                    }
                    force = true;
                    schedule(&mut due);
                }
            },
            event = events.recv() => match event {
                Ok(event) if IGNORED_EVENTS.contains(&event.name.as_str()) => {}
                Ok(event) => {
                    if let Some(app) = switched_app(&event) {
                        super::status::clear_app_problems(&app);
                    }
                    schedule(&mut due);
                }
                Err(RecvError::Lagged(_)) => schedule(&mut due),
                // 广播的发送端是全局的，不会关；真关了就重新订阅
                Err(RecvError::Closed) => events = crate::events::subscribe(),
            },
            () = wait => {
                due = None;
                let Some(state) = STATE.get() else {
                    continue;
                };
                let Some(model) = rebuild(state).await else {
                    continue;
                };
                // 模型没变就不动菜单：macOS 上换菜单会把正开着的菜单关掉
                if force || last.as_ref() != Some(&model) {
                    if proxy.send_event(UserEvent::Model(model.clone())).is_err() {
                        // 事件循环已经退出
                        return;
                    }
                    last = Some(model);
                }
                force = false;
            }
        }
    }
}
