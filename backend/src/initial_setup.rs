//! 全新安装的初次选择：先让用户在教程里选好管哪些应用、开哪些功能，再做启动导入。
//!
//! 上游是单窗口桌面应用，等多久都有人在看；Web 服务可能同时开着几个页面，也可能一直没人打开
//! 页面（Docker、开机自启的服务器）。所以这里比上游多管三件事：
//!
//! - 选择只生效一次：先提交的算数，后提交的不改设置、不重做导入（[`complete`]）。
//! - 等待期间重启服务，下次启动接着等：数据目录里留一个标记文件。
//! - 没人来选就不一直等：连续 [`IDLE_RELEASE_AFTER`] 没有页面连着，或者有脚本直接调用写接口，
//!   按「跳过教程」处理，全部启用并补做导入（[`release`]）。之后再打开页面仍会弹教程，那时
//!   选的按差异逐项保存。
//!
//! 只有全新安装才会等。升级前已有数据库或设置、本机有桌面版的数据库，或者拿不准的，都当老
//! 用户：不弹教程、照常导入。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::app_config::AppType;
use crate::error::AppError;
use crate::scope::{self, Feature};
use crate::store::AppState;
use crate::sync_utils::MutexExt;

/// 这么久没有页面连着就不再等。留出「装好服务、再去别的电脑打开网页」的时间。
const IDLE_RELEASE_AFTER: Duration = Duration::from_secs(10 * 60);
const IDLE_CHECK_EVERY: Duration = Duration::from_secs(30);

/// 别的页面据此刷新设置、收起教程。
const EVENT_INITIAL_SETUP_FINISHED: &str = "initial-setup-finished";

/// 等待标记：选完、放行后删掉。只属于这台机器，不进数据库（数据库会导出、云同步）。
const MARKER_FILE: &str = "initial-setup-pending";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// 老用户，或者这次启动时已经选过。
    NotOffered,
    /// 等用户选：一个应用都不管（[`scope::initial_setup_pending`]）。
    Waiting,
    /// 没人来选，已经按全部启用放行；教程还没走过。
    Released,
    /// 这次运行里选过了。
    Done,
}

static STAGE: Mutex<Stage> = Mutex::new(Stage::NotOffered);
/// 完成、放行和随后的补做导入一次只跑一个；后来的等前一个导入完再返回。
static FINISHING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// 连着事件推送的页面数。
static OPEN_PAGES: AtomicUsize = AtomicUsize::new(0);

fn stage() -> Stage {
    *STAGE.lock_recover()
}

fn set_stage(next: Stage) {
    *STAGE.lock_recover() = next;
}

/// 界面要不要自动打开教程。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TourOffer {
    /// 等着用户选，选完才导入
    Waiting,
    /// 已经按全部启用工作了，选的按差异保存
    Released,
}

/// 没有值＝不自动弹教程（老用户、已经选过）。
pub(crate) fn tour_offer() -> Option<TourOffer> {
    match stage() {
        Stage::Waiting => Some(TourOffer::Waiting),
        Stage::Released => Some(TourOffer::Released),
        Stage::NotOffered | Stage::Done => None,
    }
}

/// 打开数据库之前看到的情况。打开时会建库，之后就分不出来了。
#[derive(Debug, Clone, Copy)]
pub(crate) struct BeforeOpen {
    /// 数据库、设置文件都没有，本机也没有桌面版的数据库
    untouched: bool,
    /// 上次启动就在等用户选，还没选
    was_waiting: bool,
}

impl BeforeOpen {
    pub(crate) fn observe() -> Self {
        let dir = crate::config::get_app_config_dir();
        let desktop_db = crate::config::get_cc_switch_source_dir().join("cc-switch.db");
        Self::of(&dir, &desktop_db)
    }

    fn of(dir: &Path, desktop_db: &Path) -> Self {
        // 读不到（没有权限之类）按「有」算：拿不准就当老用户
        let missing = |path: &Path| matches!(path.try_exists(), Ok(false));
        Self {
            untouched: missing(&dir.join("cc-switch.db"))
                && missing(&dir.join("settings.json"))
                && missing(desktop_db),
            was_waiting: dir.join(MARKER_FILE).is_file(),
        }
    }
}

fn marker_path() -> PathBuf {
    crate::config::get_app_config_dir().join(MARKER_FILE)
}

fn remove_marker() {
    let path = marker_path();
    if let Err(error) = std::fs::remove_file(&path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            log::warn!("删除初次选择标记 {} 失败: {error}", path.display());
        }
    }
}

/// 启动时判断是不是全新安装；是就先什么应用都不管，等用户选。要在任何读写客户端文件的启动
/// 任务之前调用。
pub(crate) fn begin_if_fresh(state: &AppState, before: BeforeOpen) -> Result<bool, AppError> {
    let fresh = (before.untouched || before.was_waiting)
        && crate::settings::get_settings().awaits_initial_setup()
        && !state.db.has_any_provider()?;
    if !fresh {
        if before.was_waiting {
            remove_marker();
        }
        return Ok(false);
    }
    // 标记写不进去也照样等：只是等待期间重启的话，下次会当成老用户
    if let Err(error) = crate::config::write_text_file(&marker_path(), "") {
        log::warn!("写入初次选择标记失败: {error}");
    }
    scope::begin_initial_setup();
    set_stage(Stage::Waiting);
    log::info!("全新安装：等用户在教程里选好应用和功能后再导入");
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SetupOutcome {
    /// 这次提交生效了，导入也做完了
    Completed,
    /// 不在等待：选的要用应用、功能各自的开关逐项保存
    UseSwitches,
    /// 别的页面已经选过，这次的没有生效
    AlreadyCompleted,
}

/// 提交初次选择。`apps` 为 `None` 是跳过教程＝全部启用。可以重复调用：只有第一次生效。
///
/// 上游先写设置再抢「完成」标志，并发的第二次会盖掉第一次的名单；这里整个过程拿着同一把锁。
/// 写设置失败时仍停在等待，可以再提交一次。`language` 见 [`crate::settings::apply_initial_setup`]。
pub(crate) async fn complete(
    state: &AppState,
    apps: Option<Vec<AppType>>,
    disabled: Vec<Feature>,
    language: Option<&str>,
) -> Result<SetupOutcome, AppError> {
    let _finishing = FINISHING.lock().await;
    match stage() {
        Stage::NotOffered => return Ok(SetupOutcome::UseSwitches),
        Stage::Done => return Ok(SetupOutcome::AlreadyCompleted),
        Stage::Released => {
            set_stage(Stage::Done);
            notify_finished();
            return Ok(SetupOutcome::UseSwitches);
        }
        Stage::Waiting => {}
    }
    crate::settings::apply_initial_setup(apps.as_deref(), &disabled, language)?;
    set_stage(Stage::Done);
    finish_waiting(state).await;
    Ok(SetupOutcome::Completed)
}

/// 不再等：全部启用，补做推迟的启动任务。不在等待时什么都不做。
pub(crate) async fn release(state: &AppState, reason: &str) {
    if stage() != Stage::Waiting {
        return;
    }
    let _finishing = FINISHING.lock().await;
    if stage() != Stage::Waiting {
        return;
    }
    log::info!("初次选择：{reason}，按全部启用继续");
    set_stage(Stage::Released);
    finish_waiting(state).await;
}

async fn finish_waiting(state: &AppState) {
    scope::finish_initial_setup();
    remove_marker();
    crate::web_server::run_deferred_startup(state).await;
    notify_finished();
}

fn notify_finished() {
    crate::events::emit(EVENT_INITIAL_SETUP_FINISHED, serde_json::Value::Null);
    #[cfg(any(windows, target_os = "macos"))]
    crate::tray::notify_changed();
}

/// 一个页面连着事件推送期间持有。
pub(crate) struct OpenPage(());

impl OpenPage {
    pub(crate) fn new() -> Self {
        OPEN_PAGES.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for OpenPage {
    fn drop(&mut self) {
        OPEN_PAGES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 记着从什么时候起没有页面连着。
struct IdleClock {
    since: Option<Instant>,
}

impl IdleClock {
    /// 返回是不是已经连续 [`IDLE_RELEASE_AFTER`] 没有页面。
    fn expired(&mut self, open_pages: usize, now: Instant) -> bool {
        if open_pages > 0 {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        now.duration_since(since) >= IDLE_RELEASE_AFTER
    }
}

/// 后台看着有没有人来选，没人就放行。
pub(crate) fn watch_for_idle(state: AppState) {
    tokio::spawn(async move {
        let mut clock = IdleClock { since: None };
        while stage() == Stage::Waiting {
            if clock.expired(OPEN_PAGES.load(Ordering::SeqCst), Instant::now()) {
                release(&state, "一直没有页面打开").await;
                return;
            }
            tokio::time::sleep(IDLE_CHECK_EVERY).await;
        }
    });
}

/// 脚本（不是浏览器）直接调用写接口：没人会去点教程，先放行再处理这个请求。浏览器发的写请求
/// 一定带 `Origin`，见 [`crate::web_origin`]。
pub(crate) fn is_script_write(
    method: &axum::http::Method,
    headers: &axum::http::HeaderMap,
) -> bool {
    !method.is_safe()
        && !headers.contains_key(axum::http::header::ORIGIN)
        && !headers.contains_key("sec-fetch-site")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestHome;
    use serial_test::serial;
    use std::sync::Arc;

    /// 进程级状态用完还原。用例都是 `#[serial]`。
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            scope::finish_initial_setup();
            set_stage(Stage::NotOffered);
        }
    }

    fn state() -> AppState {
        AppState::new(Arc::new(crate::database::Database::memory().unwrap()))
    }

    fn fresh() -> BeforeOpen {
        BeforeOpen {
            untouched: true,
            was_waiting: false,
        }
    }

    fn write_opencode_provider(home: &TestHome) {
        let path = home.path().join(".config/opencode/opencode.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            r#"{"provider":{"mine":{"npm":"@ai-sdk/openai-compatible","name":"Mine","options":{"baseURL":"https://a.example/v1","apiKey":"k"},"models":{"m":{"name":"M"}}}}}"#,
        )
        .unwrap();
    }

    #[test]
    fn anything_left_by_an_earlier_version_counts_as_an_existing_user() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let desktop_db = dir.path().join("desktop.db");
        std::fs::create_dir_all(&data).unwrap();
        assert!(BeforeOpen::of(&data, &desktop_db).untouched);

        for path in [
            data.join("cc-switch.db"),
            data.join("settings.json"),
            desktop_db.clone(),
        ] {
            std::fs::write(&path, "").unwrap();
            assert!(
                !BeforeOpen::of(&data, &desktop_db).untouched,
                "{}",
                path.display()
            );
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    #[serial]
    fn existing_users_are_never_asked() {
        let _home = TestHome::new();
        let _reset = Reset;
        // 升级前就有数据库：就算没看过教程、一个供应商都没有，也不弹、照常工作
        let existing = BeforeOpen {
            untouched: false,
            was_waiting: false,
        };
        assert!(!begin_if_fresh(&state(), existing).unwrap());
        assert_eq!(tour_offer(), None);
        assert!(scope::app_enabled(&AppType::Claude));

        // 库是新的，但已经有供应商（从桌面版迁过来的）
        let state = state();
        let card =
            crate::provider::Provider::with_id("a".into(), "A".into(), serde_json::json!({}), None);
        state.db.save_provider(&AppType::Claude, &card).unwrap();
        assert!(!begin_if_fresh(&state, fresh()).unwrap());
        assert_eq!(tour_offer(), None);
    }

    #[test]
    #[serial]
    fn a_restart_before_choosing_asks_again() {
        let _home = TestHome::new();
        let _reset = Reset;
        assert!(begin_if_fresh(&state(), fresh()).unwrap());
        assert!(!scope::app_enabled(&AppType::Claude));

        // 重启：库和设置都已经建好，靠标记认出来
        scope::finish_initial_setup();
        set_stage(Stage::NotOffered);
        crate::settings::set_proxy_client_host("").unwrap();
        let before = BeforeOpen::observe();
        assert!(!before.untouched && before.was_waiting);
        assert!(begin_if_fresh(&state(), before).unwrap());
        assert_eq!(tour_offer(), Some(TourOffer::Waiting));
    }

    #[tokio::test]
    #[serial]
    async fn only_the_first_choice_counts_and_imports_follow_it() {
        let home = TestHome::new();
        let _reset = Reset;
        write_opencode_provider(&home);
        let state = state();
        assert!(begin_if_fresh(&state, fresh()).unwrap());

        // 一个都没选：报错，继续等
        assert!(complete(&state, Some(vec![]), vec![], None).await.is_err());
        assert_eq!(tour_offer(), Some(TourOffer::Waiting));

        let first = complete(
            &state,
            Some(vec![AppType::Claude]),
            vec![Feature::Mcp],
            Some("zh"),
        )
        .await;
        assert_eq!(first.unwrap(), SetupOutcome::Completed);
        assert_eq!(tour_offer(), None);
        assert!(scope::app_enabled(&AppType::Claude));
        // 没选 OpenCode：不导入它的供应商
        let opencode = |state: &AppState| state.db.get_all_providers(&AppType::OpenCode).unwrap();
        assert!(opencode(&state).is_empty());

        // 另一个页面晚一步提交：不覆盖
        let second = complete(&state, Some(vec![AppType::OpenCode]), vec![], Some("en")).await;
        assert_eq!(second.unwrap(), SetupOutcome::AlreadyCompleted);
        let settings = crate::settings::get_settings();
        assert_eq!(settings.managed_apps, Some(vec!["claude".to_string()]));
        assert_eq!(settings.disabled_features, Some(vec!["mcp".to_string()]));
        assert_eq!(settings.language.as_deref(), Some("zh"));
        assert!(opencode(&state).is_empty());
        assert!(!marker_path().exists());
    }

    /// 默认版本跟提交选择的页面走，不看服务进程的区域。
    #[tokio::test]
    #[serial]
    async fn editions_follow_the_language_of_the_page_that_chose() {
        use crate::settings::{QoderEdition, WorkBuddyEdition};
        for (locale, language, qoder, workbuddy) in [
            ("en_US.UTF-8", "zh", QoderEdition::Cn, WorkBuddyEdition::Cn),
            (
                "zh_CN.UTF-8",
                "ja",
                QoderEdition::Global,
                WorkBuddyEdition::Global,
            ),
            // 不认识的语言不存，照旧按服务进程的区域
            ("zh_CN.UTF-8", "xx", QoderEdition::Cn, WorkBuddyEdition::Cn),
        ] {
            let _home = TestHome::new();
            let _env = crate::test_support::EnvVars::new().set("LC_ALL", locale);
            let _reset = Reset;
            let state = state();
            assert!(begin_if_fresh(&state, fresh()).unwrap());
            let apps = Some(vec![AppType::Qoder, AppType::WorkBuddy]);
            let outcome = complete(&state, apps, vec![], Some(language)).await;
            assert_eq!(outcome.unwrap(), SetupOutcome::Completed);
            assert_eq!(crate::qoder_config::current_edition(), qoder, "{language}");
            assert_eq!(
                crate::workbuddy_config::current_edition(),
                workbuddy,
                "{language}"
            );
        }
    }

    /// 已经存过的语言（比如等待期间在设置里选的）不被盖掉。
    #[test]
    #[serial]
    fn a_stored_language_is_kept() {
        let _home = TestHome::new();
        let mut settings = crate::settings::get_settings();
        settings.language = Some("en".into());
        crate::settings::update_settings(settings).unwrap();
        crate::settings::apply_initial_setup(None, &[], Some("zh")).unwrap();
        let settings = crate::settings::get_settings();
        assert_eq!(settings.language.as_deref(), Some("en"));
    }

    #[tokio::test]
    #[serial]
    async fn with_nobody_around_everything_is_enabled_and_imported() {
        let home = TestHome::new();
        let _reset = Reset;
        write_opencode_provider(&home);
        let state = state();
        assert!(begin_if_fresh(&state, fresh()).unwrap());

        release(&state, "用例").await;
        assert!(AppType::ALL.iter().all(scope::app_enabled));
        assert!(state
            .db
            .get_all_providers(&AppType::OpenCode)
            .unwrap()
            .contains_key("mine"));
        assert!(!marker_path().exists());

        // 之后打开页面仍弹教程，选的走各自的开关
        assert_eq!(tour_offer(), Some(TourOffer::Released));
        let outcome = complete(&state, Some(vec![AppType::Claude]), vec![], None).await;
        assert_eq!(outcome.unwrap(), SetupOutcome::UseSwitches);
        assert_eq!(tour_offer(), None);
        assert_eq!(crate::settings::get_settings().managed_apps, None);
    }

    #[test]
    fn waits_as_long_as_a_page_is_open() {
        let mut clock = IdleClock { since: None };
        let start = Instant::now();
        assert!(!clock.expired(0, start));
        assert!(!clock.expired(1, start + IDLE_RELEASE_AFTER));
        // 关掉页面后重新计时
        let closed = start + IDLE_RELEASE_AFTER * 2;
        assert!(!clock.expired(0, closed));
        assert!(!clock.expired(0, closed + IDLE_RELEASE_AFTER / 2));
        assert!(clock.expired(0, closed + IDLE_RELEASE_AFTER));
    }

    #[test]
    fn only_writes_from_scripts_end_the_wait() {
        use axum::http::{HeaderMap, HeaderValue, Method};
        let none = HeaderMap::new();
        assert!(is_script_write(&Method::POST, &none));
        assert!(!is_script_write(&Method::GET, &none), "健康检查");
        let mut browser = HeaderMap::new();
        browser.insert("origin", HeaderValue::from_static("http://127.0.0.1:8890"));
        assert!(!is_script_write(&Method::PUT, &browser));
    }
}
