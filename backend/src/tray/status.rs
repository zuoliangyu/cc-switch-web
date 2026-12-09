//! 问题区与反馈行里托盘自己记的那部分（照上游 `tray.rs` 的 `SWITCH_FAILURES` / `ATTACH_FAILURES`
//! / `FEEDBACK`）：托盘里的切换失败、点「退出」后撤回客户端失败、最近一次要重启客户端才生效
//! 的操作。启动时没接上路由的应用读 Web 自己的记录（`AppState::mode_startup_errors`，进入 / 退出
//! 路由时清掉），这里只记托盘这边「已经处理过」的应用。
//!
//! 都是 `std::sync::Mutex`：tokio 侧（切换结果）和主线程（点了问题行、弹出菜单）都会改。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::app_config::AppType;

use super::model::{TrayFeedback, TrayProblem};

/// 反馈行显示多久。
pub(crate) const FEEDBACK_TTL: Duration = Duration::from_secs(2 * 60);

/// 托盘里切换失败的应用：处理掉才消失（同一应用之后切换成功、或点问题行打开过它的页面），
/// 不按时间过期。
struct SwitchFailure {
    app: AppType,
    reason: String,
}

struct FeedbackRecord {
    feedback: TrayFeedback,
    at: Instant,
    /// 已经在弹出的菜单里显示过一次。
    seen: bool,
}

static SWITCH_FAILURES: Mutex<Vec<SwitchFailure>> = Mutex::new(Vec::new());
/// 启动时没接上路由、但托盘这边已经处理过（切换成功过 / 点问题行打开过页面）的应用。
static ATTACH_HANDLED: Mutex<Vec<AppType>> = Mutex::new(Vec::new());
/// 点了「退出」、撤回客户端失败的原因；再点一次「退出」时清掉。
static QUIT_FAILURE: Mutex<Option<String>> = Mutex::new(None);
/// 正在优雅关闭（点了「退出」，还没失败）。
static QUITTING: AtomicBool = AtomicBool::new(false);
static FEEDBACK: Mutex<Option<FeedbackRecord>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn record_switch_failure(app: &AppType, reason: String) {
    let mut failures = lock(&SWITCH_FAILURES);
    failures.retain(|failure| failure.app != *app);
    failures.push(SwitchFailure {
        app: app.clone(),
        reason,
    });
}

/// 某个应用的问题处理过了（切换成功、打开过它的页面）：清掉它的问题行，返回有没有清掉东西。
pub(crate) fn clear_app_problems(app: &AppType) -> bool {
    let mut switch = lock(&SWITCH_FAILURES);
    let before = switch.len();
    switch.retain(|failure| failure.app != *app);
    let mut handled = lock(&ATTACH_HANDLED);
    let newly_handled = !handled.contains(app);
    if newly_handled {
        handled.push(app.clone());
    }
    switch.len() != before || newly_handled
}

pub(crate) fn record_quit_failure(reason: String) {
    QUITTING.store(false, Ordering::Release);
    *lock(&QUIT_FAILURE) = Some(reason);
}

/// 点了「退出」：清掉上次的退出失败；关闭途中路由服务停了不报「没在运行」。
pub(crate) fn begin_quit() {
    QUITTING.store(true, Ordering::Release);
    clear_quit_failure();
}

pub(crate) fn quitting() -> bool {
    QUITTING.load(Ordering::Acquire)
}

pub(crate) fn clear_quit_failure() {
    *lock(&QUIT_FAILURE) = None;
}

/// 问题列表：退出失败 → 路由服务没在跑 → 启动时没接上路由 → 托盘里切换失败。
///
/// - `service_down_port`：有应用在用路由、路由服务却没在跑时的端口；
/// - `visible`：托盘里列出的应用和它现在是不是直连（重新进入路由的应用不再报「退回直连」）；
/// - `startup_failures`：Web 记下的启动时没接上的应用和当时是不是聚合。
pub(crate) fn collect_problems(
    service_down_port: Option<u16>,
    visible: &[(AppType, bool)],
    startup_failures: &[(AppType, bool)],
) -> Vec<TrayProblem> {
    let mut problems = Vec::new();
    if let Some(reason) = lock(&QUIT_FAILURE).clone() {
        problems.push(TrayProblem::QuitFailed { reason });
    }
    if let Some(port) = service_down_port {
        problems.push(TrayProblem::ServiceDown { port });
    }
    {
        let handled = lock(&ATTACH_HANDLED);
        for (app, stack) in startup_failures {
            let still_direct = visible
                .iter()
                .any(|(visible_app, direct)| visible_app == app && *direct);
            if still_direct && !handled.contains(app) {
                problems.push(TrayProblem::AttachFailed {
                    app: app.clone(),
                    stack: *stack,
                });
            }
        }
    }
    for failure in lock(&SWITCH_FAILURES).iter() {
        if visible.iter().any(|(app, _)| *app == failure.app) {
            problems.push(TrayProblem::SwitchFailed {
                app: failure.app.clone(),
                reason: failure.reason.clone(),
            });
        }
    }
    problems
}

/// 记下最近一次托盘操作的结果（覆盖上一条）。调用方随后会重建菜单。
pub(crate) fn record_feedback(feedback: TrayFeedback) {
    *lock(&FEEDBACK) = Some(FeedbackRecord {
        feedback,
        at: Instant::now(),
        seen: false,
    });
}

/// 现在该显示的反馈：没过期、也还没在弹出的菜单里显示过。
pub(crate) fn current_feedback() -> Option<TrayFeedback> {
    let mut record = lock(&FEEDBACK);
    if record
        .as_ref()
        .is_some_and(|r| r.seen || r.at.elapsed() >= FEEDBACK_TTL)
    {
        *record = None;
    }
    record.as_ref().map(|r| r.feedback.clone())
}

/// 菜单弹出来了：里面已经有反馈行，下次重建时拿掉。
pub(crate) fn mark_feedback_seen() {
    if let Some(record) = lock(&FEEDBACK).as_mut() {
        record.seen = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reset() {
        lock(&SWITCH_FAILURES).clear();
        lock(&ATTACH_HANDLED).clear();
        clear_quit_failure();
        *lock(&FEEDBACK) = None;
    }

    #[test]
    #[serial_test::serial]
    fn problems_drop_attach_failures_once_the_app_routes_again() {
        reset();
        record_switch_failure(&AppType::Codex, "boom".to_string());
        let startup = [(AppType::Claude, false)];
        let visible = [(AppType::Claude, true), (AppType::Codex, true)];
        assert_eq!(collect_problems(None, &visible, &startup).len(), 2);
        // Claude Code 重新进入路由：「退回直连」的问题行消失。
        let rerouted = [(AppType::Claude, false), (AppType::Codex, true)];
        assert_eq!(
            collect_problems(Some(15721), &rerouted, &startup),
            [
                TrayProblem::ServiceDown { port: 15721 },
                TrayProblem::SwitchFailed {
                    app: AppType::Codex,
                    reason: "boom".to_string()
                }
            ]
        );
        assert!(clear_app_problems(&AppType::Codex));
        assert!(!clear_app_problems(&AppType::Codex));
        assert!(collect_problems(None, &rerouted, &startup).is_empty());
        // 隐藏的应用不报
        record_switch_failure(&AppType::Gemini, "x".to_string());
        assert!(collect_problems(None, &visible, &[]).is_empty());
        reset();
    }

    #[test]
    #[serial_test::serial]
    fn handled_attach_failures_stay_hidden_and_quit_failures_come_first() {
        reset();
        let startup = [(AppType::Claude, true)];
        let visible = [(AppType::Claude, true)];
        assert_eq!(
            collect_problems(None, &visible, &startup),
            [TrayProblem::AttachFailed {
                app: AppType::Claude,
                stack: true
            }]
        );
        // 点问题行打开过页面 / 托盘里切换成功过
        assert!(clear_app_problems(&AppType::Claude));
        assert!(collect_problems(None, &visible, &startup).is_empty());

        record_quit_failure("claude: 写不进配置".to_string());
        assert_eq!(
            collect_problems(Some(15721), &visible, &[]),
            [
                TrayProblem::QuitFailed {
                    reason: "claude: 写不进配置".to_string()
                },
                TrayProblem::ServiceDown { port: 15721 },
            ]
        );
        clear_quit_failure();
        assert!(collect_problems(None, &visible, &[]).is_empty());
        reset();
    }

    #[test]
    #[serial_test::serial]
    fn feedback_goes_away_after_the_menu_showed_it_or_two_minutes() {
        reset();
        let record = |at: Instant| {
            *lock(&FEEDBACK) = Some(FeedbackRecord {
                feedback: TrayFeedback::Switched {
                    app: AppType::Codex,
                    name: "DeepSeek".to_string(),
                },
                at,
                seen: false,
            });
        };
        record(Instant::now());
        assert!(current_feedback().is_some());
        // 菜单弹出过 = 这次已经显示过。
        mark_feedback_seen();
        assert!(current_feedback().is_none());
        assert!(lock(&FEEDBACK).is_none());

        if let Some(at) = Instant::now().checked_sub(FEEDBACK_TTL) {
            record(at);
            assert!(current_feedback().is_none());
        }
        reset();
    }
}
