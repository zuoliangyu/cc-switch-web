//! Antigravity 官方账号的专用操作（加号、切号走授权中心的通用 `auth_*` 接口）。
//! Web 版不经 Tauri State：管理器是进程级单例（[`agy_account_manager`]），由 web_server 路由调用。
//!
//! CC Switch 不用 agy 的身份发任何请求（上游 9f387c2e）：加号是在服务端这台机器上开终端跑
//! `agy`（没装 agy 但装了桌面端时交给服务端上的 Antigravity 桌面端），让用户在 agy 里登录；
//! 额度只问 agy 自己的 `agy -p /usage`。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::Mutex;

use crate::commands::auth::map_agy_account;
use crate::error::AppError;
use crate::services::agy_account::{AgyAccountManager, LoginSnapshot};
use crate::services::subscription::SubscriptionQuota;

const TOOL: &str = "agy";

/// `login_surface` 的取值：ACP 应用内登录 / 终端里跑 agy / Antigravity 桌面端登录。
pub(crate) const LOGIN_SURFACE_ACP: &str = "acp";
pub(crate) const LOGIN_SURFACE_TERMINAL: &str = "terminal";
pub(crate) const LOGIN_SURFACE_DESKTOP: &str = "desktop";

/// 「添加账号」的登录入口：服务端找到 agy 就在终端里跑（现有方式）；没找到但装了 Antigravity
/// 桌面端就交给桌面端登录（桌面端 Sign in 与 CLI 共用同一把系统钥匙串，CC Switch 只观察
/// 收录，不用 agy 的 OAuth 客户端）。都没有时返回 `Missing`。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LoginSurface {
    /// agy 可执行文件的路径
    Terminal(PathBuf),
    /// 已安装 Antigravity 桌面端；`Some` 是能直接启动的入口（exe / `.app` / 二进制），
    /// `None` 表示只检测到安装痕迹（如用户数据目录），启动交给用户手动。
    Desktop(Option<PathBuf>),
    /// 既没有 agy 也没有桌面端
    Missing,
    /// 装了 agy 但不能用（在应用页被停用、跑不起来等），也没有桌面端；带着原因
    Unavailable(String),
}

/// 探测「添加账号」的登录入口（文件系统探测，放阻塞线程里跑）。
/// 若登录 shell 缓存此前记录的是未命中（`None`），绕过 miss TTL 现场重探一次；
/// 已缓存的真实可执行文件仍直接复用，不额外起 shell。
pub(crate) async fn resolve_login_surface() -> LoginSurface {
    tokio::task::spawn_blocking(|| {
        resolve_login_surface_with(
            || {
                crate::agy_config::agy_bin_for_cc_switch_with(
                    crate::agy_config::real_agy_bin_reprobe_miss,
                )
            },
            || crate::agy_config::desktop_status().installed,
            crate::agy_config::desktop_launch_target,
        )
    })
    .await
    .unwrap_or(LoginSurface::Missing)
}

fn resolve_login_surface_with<F, D, L>(
    find_bin: F,
    desktop_installed: D,
    desktop_target: L,
) -> LoginSurface
where
    F: FnOnce() -> Result<Option<PathBuf>, String>,
    D: FnOnce() -> bool,
    L: FnOnce() -> Option<PathBuf>,
{
    let cli_error = match find_bin() {
        Ok(Some(bin)) => return LoginSurface::Terminal(bin),
        Ok(None) => None,
        Err(error) => Some(error),
    };
    if !desktop_installed() {
        return cli_error
            .map(LoginSurface::Unavailable)
            .unwrap_or(LoginSurface::Missing);
    }
    LoginSurface::Desktop(desktop_target())
}

/// 界面上的额度查询在这么短的时间里重复时，直接复用缓存或本地快照，免得频繁冷启动 agy。
/// 与 WorkBuddy、CodeBuddy、托盘及前端 5 分钟自动刷新周期保持一致；点 ↻ 强刷（`force = true`）会跳过它。
pub(crate) const QUOTA_REUSE_INTERACTIVE: Duration = Duration::from_secs(5 * 60);
/// 失败或未检测到 agy 的结果仅做短时复用，避免并发或托盘反复拉起 agy，又不至于把失败卡太久。
const QUOTA_FAILURE_REUSE: Duration = Duration::from_secs(20);
/// 复用窗口留一点余量，免得请求往返和轮询计时的抖动让界面整拍错过。
const INTERACTIVE_REUSE_SKEW_MARGIN: Duration = Duration::from_secs(2);

/// 界面查询的复用窗口：跟着卡片自己的刷新间隔走，最长 [`QUOTA_REUSE_INTERACTIVE`]。
pub(crate) fn effective_interactive_reuse(max_age_secs: Option<u64>) -> Duration {
    Duration::from_secs(max_age_secs.unwrap_or(QUOTA_REUSE_INTERACTIVE.as_secs()))
        .min(QUOTA_REUSE_INTERACTIVE)
        .saturating_sub(INTERACTIVE_REUSE_SKEW_MARGIN)
}

static AGY_ACCOUNT_MANAGER: LazyLock<Arc<AgyAccountManager>> =
    LazyLock::new(|| Arc::new(AgyAccountManager::new(crate::config::get_app_config_dir())));

/// 上一次 `/usage` 的结果：查的时候 agy 登着哪个号、什么时候查的。查询期间持锁，
/// 同时来的请求排队等这一次的结果，不另起 agy。
struct LiveQuery {
    login: LoginSnapshot,
    at: Instant,
    result: Result<SubscriptionQuota, String>,
}

static LAST_LIVE_QUERY: LazyLock<Mutex<Option<LiveQuery>>> = LazyLock::new(|| Mutex::new(None));

/// Antigravity 官方账号管理器（与桌面端一样全进程一份）。
pub(crate) fn agy_account_manager() -> Arc<AgyAccountManager> {
    AGY_ACCOUNT_MANAGER.clone()
}

/// 授权中心 / 绑号卡的 Antigravity 账号额度：Enterprise Gateway 在用时附带 `gatewayInUse: true`，
/// 供界面区分「未检测到 agy」与「网关在用且无快照」，避免对网关在用状态给出无效重试提示。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyAccountQuota {
    #[serde(flatten)]
    pub quota: SubscriptionQuota,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gateway_in_use: bool,
}

/// 授权中心逐个账号、以及绑了账号的官方卡显示的剩余额度。agy 正登着这个号时问 agy 的
/// `/usage`；别的号返回切走前最后一次查到的（没查到过时为「没有凭据」，界面不显示）。
/// `force` 为 true（行内 ↻、「全部刷新」、not_found 重试）时跳过短时缓存（上游 d1ccdfc4）；
/// `max_age_secs` 是卡片自己的刷新间隔，决定复用窗口（见 [`effective_interactive_reuse`]）。
pub(crate) async fn agy_account_quota_internal(
    account_id: &str,
    force: bool,
    max_age_secs: Option<u64>,
) -> Result<AgyAccountQuota, String> {
    agy_quota_with_gateway(
        &agy_account_manager(),
        Some(account_id),
        effective_interactive_reuse(max_age_secs),
        force,
    )
    .await
}

/// 只读本地保存的上次额度快照，不读钥匙串、不启动 `agy`。
/// 授权中心展示非当前登录账号的历史额度时用。
pub(crate) async fn agy_account_last_quota_internal(account_id: &str) -> Option<SubscriptionQuota> {
    agy_account_manager().last_quota(account_id).await
}

/// 收录 Antigravity 当前登录的账号（已收录的号就更新副本）。状态读取不自动收录没见过
/// 的号，在 agy 或桌面端登录后由用户在授权中心显式收录（上游 30f54adc）。
pub(crate) async fn agy_account_import_current_internal(
) -> Result<crate::commands::auth::ManagedAuthAccount, String> {
    let account = agy_account_manager()
        .import_current()
        .await
        .map_err(|e| e.to_string())?;
    Ok(map_agy_account(account.clone(), Some(&account.id)))
}

/// 「添加账号」等待中「重新打开终端」：只再开一个终端，不重置这次登录。新终端换一个退出码文件，
/// 旧终端之后退出不会把这次登录判成失败。
pub(crate) async fn agy_account_open_login_terminal_internal() -> Result<(), String> {
    let exit_file = agy_account_manager().renew_login_exit_file().await;
    open_agy_login_terminal(exit_file).await
}

/// 「添加账号」等待中「打开 Antigravity」：在服务端这台机器上启动桌面端，不重置这次登录。
pub(crate) async fn agy_account_open_desktop_internal() -> Result<(), String> {
    open_agy_desktop().await
}

/// 服务端能不能管理 Antigravity 官方账号（macOS / Windows 钥匙串；Linux 要有 D-Bus 会话总线）。
/// 前端据此决定显示授权中心里的 Antigravity 组。
pub(crate) fn agy_account_supported() -> bool {
    crate::services::agy_account::keychain::supported()
}

/// ACP 登录（`agy acp --login`）：把用户在浏览器里粘贴的授权码或回调地址写进服务端正在
/// 等待的 agy 子进程。
pub(crate) async fn agy_account_submit_paste_internal(
    flow_id: &str,
    value: &str,
) -> Result<(), String> {
    agy_account_manager()
        .submit_paste(flow_id, value)
        .await
        .map_err(|error| error.to_string())
}

/// 要不要只给快照、不起 agy：指定的号不是 agy 当前登录的，或者网关在用（钥匙串里的登录
/// 没在用）。只有 agy 正在用的那个登录才实时查。
fn snapshot_only(gateway_in_use: bool, requested: Option<&str>, current: Option<&str>) -> bool {
    gateway_in_use || requested.is_some_and(|requested| current != Some(requested))
}

/// Antigravity 官方登录的额度，只问 agy 自己的 `/usage`（不用 agy 的身份发请求）。
/// 不指定账号就是 agy 现在登着的号；指定的号不是 agy 当前登录、或者网关在用时，返回它最后
/// 一次查到的。`force` 为 `false` 且 `reuse` 内查过同一个号就不再起 agy；`force` 为 `true` 时
/// 跳过短时缓存但仍持锁排队。查成功的结果按账号记下。
pub(crate) async fn agy_quota(
    manager: &AgyAccountManager,
    account_id: Option<&str>,
    reuse: Duration,
    force: bool,
) -> Result<SubscriptionQuota, String> {
    agy_quota_with_gateway(manager, account_id, reuse, force)
        .await
        .map(|result| result.quota)
}

async fn snapshot_quota(
    manager: &AgyAccountManager,
    account_id: Option<&str>,
    current: Option<&str>,
    gateway_in_use: bool,
) -> AgyAccountQuota {
    let last = match account_id.or(current) {
        Some(id) => manager.last_quota(id).await,
        None => None,
    };
    AgyAccountQuota {
        quota: last.unwrap_or_else(|| SubscriptionQuota::not_found(TOOL)),
        gateway_in_use,
    }
}

async fn agy_quota_with_gateway(
    manager: &AgyAccountManager,
    account_id: Option<&str>,
    reuse: Duration,
    force: bool,
) -> Result<AgyAccountQuota, String> {
    // 不能切号的机器（如没有 D-Bus 会话的 Linux / Docker）查的是 agy 自己的 `/usage`，不分账号；
    // 也走同一份缓存（登录快照为 Unreadable）。
    let account_id = account_id.filter(|_| manager.switchable());
    agy_quota_with_cache(
        &LAST_LIVE_QUERY,
        manager,
        account_id,
        reuse,
        force,
        crate::services::subscription_agy::gateway_in_use,
        crate::services::subscription_agy::get_agy_subscription_quota_with_login,
    )
    .await
}

async fn agy_quota_with_cache<G, GFut, F, Fut>(
    cache: &Mutex<Option<LiveQuery>>,
    manager: &AgyAccountManager,
    account_id: Option<&str>,
    reuse: Duration,
    force: bool,
    is_gateway_in_use: G,
    fetch: F,
) -> Result<AgyAccountQuota, String>
where
    G: Fn() -> GFut,
    GFut: Future<Output = bool>,
    F: FnOnce(bool) -> Fut,
    Fut: Future<Output = Result<SubscriptionQuota, String>>,
{
    match query_live_with_cache_and_stored(
        cache,
        account_id,
        reuse,
        force,
        is_gateway_in_use,
        || manager.current_login_snapshot(),
        |id: String| async move { manager.last_quota(&id).await },
        fetch,
    )
    .await?
    {
        LiveQueryResult::Snapshot {
            current,
            gateway_in_use,
        } => Ok(snapshot_quota(manager, account_id, current.as_deref(), gateway_in_use).await),
        LiveQueryResult::Live {
            quota,
            account_id: live_account_id,
            should_record,
        } => {
            let quota = *quota;
            if should_record {
                if let Some(id) = live_account_id.as_deref() {
                    manager.record_quota(id, &quota).await;
                }
            }
            Ok(AgyAccountQuota {
                quota,
                gateway_in_use: false,
            })
        }
    }
}

#[derive(Debug)]
enum LiveQueryResult {
    Live {
        quota: Box<SubscriptionQuota>,
        account_id: Option<String>,
        should_record: bool,
    },
    Snapshot {
        current: Option<String>,
        gateway_in_use: bool,
    },
}

/// 磁盘上的成功快照还在复用窗口内时，返回它已经过去的时长。
fn fresh_stored_age(quota: &SubscriptionQuota, reuse: Duration) -> Option<Duration> {
    if !quota.success {
        return None;
    }
    let queried_at = quota.queried_at?;
    let now = chrono::Utc::now().timestamp_millis();
    let age_ms = u64::try_from(now.checked_sub(queried_at)?).ok()?;
    let age = Duration::from_millis(age_ms);
    (age < reuse).then_some(age)
}

/// `load_stored` 只在内存里没有当前登录的记录时调用，读这个号落盘的上次额度；
/// 还在复用窗口内就直接用（重启后不必冷启动 agy）。`fetch` 的参数表示已经认出当前账号，
/// 不必再读一次钥匙串做登录预检。
#[allow(clippy::too_many_arguments)]
async fn query_live_with_cache_and_stored<G, GFut, L, LFut, S, SFut, F, Fut>(
    cache: &Mutex<Option<LiveQuery>>,
    requested: Option<&str>,
    reuse: Duration,
    force: bool,
    is_gateway_in_use: G,
    read_login: L,
    load_stored: S,
    fetch: F,
) -> Result<LiveQueryResult, String>
where
    G: Fn() -> GFut,
    GFut: Future<Output = bool>,
    L: Fn() -> LFut,
    LFut: Future<Output = LoginSnapshot>,
    S: FnOnce(String) -> SFut,
    SFut: Future<Output = Option<SubscriptionQuota>>,
    F: FnOnce(bool) -> Fut,
    Fut: Future<Output = Result<SubscriptionQuota, String>>,
{
    // 无竞争时直接拿锁只读一次钥匙串；有 `agy /usage` 正在跑时先在锁外做快路径判断，
    // 让非当前号或网关模式立即回落快照，不阻塞在 7–30 秒的子进程上。
    let mut last = match cache.try_lock() {
        Ok(guard) => guard,
        Err(_) => {
            let gateway = is_gateway_in_use().await;
            let current = read_login().await;
            if snapshot_only(gateway, requested, current.account_id.as_deref()) {
                return Ok(LiveQueryResult::Snapshot {
                    current: current.account_id,
                    gateway_in_use: gateway,
                });
            }
            cache.lock().await
        }
    };
    // 拿锁后重读网关与当前登录：排队期间可能已切号或启用网关，不能拿过期的锁外状态起 `agy`。
    let gateway = is_gateway_in_use().await;
    let before = read_login().await;
    if snapshot_only(gateway, requested, before.account_id.as_deref()) {
        return Ok(LiveQueryResult::Snapshot {
            current: before.account_id,
            gateway_in_use: gateway,
        });
    }
    if !force {
        if let Some(query) = last
            .as_ref()
            .filter(|query| query.login.same_login(&before))
        {
            let succeeded = query.result.as_ref().is_ok_and(|quota| quota.success);
            let effective_reuse = if succeeded {
                reuse
            } else {
                reuse.min(QUOTA_FAILURE_REUSE)
            };
            // 成功结果在同凭据下可跨切号复用；失败结果只在未发生切号时短时复用，避免切回后卡在旧错误。
            let matches_login = succeeded || query.login == before;
            if matches_login && query.at.elapsed() < effective_reuse {
                return Ok(LiveQueryResult::Live {
                    quota: Box::new(query.result.clone()?),
                    account_id: before.account_id,
                    should_record: false,
                });
            }
        } else if let Some(id) = before.account_id.clone() {
            // 内存里没有这份登录的记录（如刚重启）：这个号落盘的成功快照还新鲜就直接用并回填缓存。
            // 已有记录（含过期的失败）时直接重查，不读回旧快照。
            if let Some(stored) = load_stored(id).await {
                if let Some(at) =
                    fresh_stored_age(&stored, reuse).and_then(|age| Instant::now().checked_sub(age))
                {
                    *last = Some(LiveQuery {
                        login: before.clone(),
                        at,
                        result: Ok(stored.clone()),
                    });
                    return Ok(LiveQueryResult::Live {
                        quota: Box::new(stored),
                        account_id: before.account_id,
                        should_record: false,
                    });
                }
            }
        }
    }
    // 超时也走失败缓存，避免排队中的请求立即再次拉起 agy。
    let started_at = Instant::now();
    let result = fetch(before.account_id.is_some()).await;
    // 查询要七八秒：期间切过号（含切走又切回的 ABA）或启用了网关，这份结果就不知道是谁的，
    // 不写缓存、不记到任何账号上。
    let after_gateway = is_gateway_in_use().await;
    let after = read_login().await;
    let still_current = !after_gateway && after == before;
    if still_current {
        let should_record = result.as_ref().is_ok_and(|quota| quota.success);
        // 成功结果从开始查询时计时，复用窗口与前端自动刷新间隔对齐，不会因查询耗时整拍错过。
        let at = if should_record {
            started_at
        } else {
            Instant::now()
        };
        *last = Some(LiveQuery {
            login: before.clone(),
            at,
            result: result.clone(),
        });
        return Ok(LiveQueryResult::Live {
            quota: Box::new(result?),
            account_id: before.account_id,
            should_record,
        });
    }
    let _ = result?;
    Ok(LiveQueryResult::Snapshot {
        current: after.account_id,
        gateway_in_use: after_gateway,
    })
}

/// Unix 终端里跑的登录命令：完整路径直呼刚探测到的 `agy`（`None` 时退回裸 `agy`，只给用例与
/// 上游同形；Web 没探测到 agy 时直接报错，不开必死终端）。`env -u` 去掉服务进程环境里可能残留的
/// Key，免得 agy 改走 Key 模式。`proxy_vars` 是要带进终端的全局代理环境变量（见 [`login_proxy_vars`]）。
#[cfg_attr(windows, allow(dead_code))]
fn format_unix_login_command(bin: Option<&Path>, proxy_vars: &[(&str, String)]) -> String {
    let invocation = match bin {
        Some(path) => {
            let escaped = path.to_string_lossy().replace('\'', "'\\''");
            format!("'{escaped}'")
        }
        None => TOOL.to_string(),
    };
    let mut parts = vec!["env -u GEMINI_API_KEY -u GOOGLE_GEMINI_BASE_URL".to_string()];
    for (key, value) in proxy_vars {
        let escaped = value.replace('\'', "'\\''");
        parts.push(format!("{key}='{escaped}'"));
    }
    parts.push(invocation);
    parts.join(" ")
}

/// Go 版 agy 不读系统代理：CC Switch 设了全局代理时，登录终端里也带上（含 SOCKS5）。
/// 服务进程环境里已经设了的变量不覆盖。
fn login_proxy_vars() -> Vec<(&'static str, String)> {
    crate::proxy::http_client::get_current_proxy_url()
        .map(|url| {
            crate::services::claude_account::login::global_proxy_env(&url, true, |key| {
                std::env::var_os(key).is_some()
            })
        })
        .unwrap_or_default()
}

/// 服务端没装 agy（例如 Docker 镜像里不带）时的提示：直接说清楚，而不是打开一个报
/// 「找不到命令」的终端。Windows 上只认 `agy.exe`，卸载后残留的启动器脚本也算没找到
/// （跑它会把客户端文件重新下载回来，上游 700ff619）。
fn agy_not_installed() -> String {
    AppError::localized(
        "agy.account.agy_not_found",
        "服务端没有找到 Antigravity CLI（agy）：请先在运行 CC Switch 的这台机器上安装 agy 再添加账号（Docker 镜像里不带 agy）。",
        "Antigravity CLI (agy) was not found on the server. Install agy on the machine running CC Switch before adding an account (the Docker image does not include agy).",
    )
    .to_string()
}

/// 在服务端这台机器上打开首选终端运行 `agy`，让用户在 agy 自己的界面里登录要添加的账号。
/// 「重新打开终端」也走这里：现场重新定位 agy（等待期间用户可能刚装好）。
pub(crate) async fn open_agy_login_terminal(exit_file: Option<PathBuf>) -> Result<(), String> {
    let bin = tokio::task::spawn_blocking(|| {
        crate::agy_config::agy_bin_for_cc_switch_with(crate::agy_config::real_agy_bin_fresh)
    })
    .await
    .map_err(|e| format!("launch task join error: {e}"))??;
    // 没找到时由 `open_terminal_with_bin` 报「服务端没有找到 agy」；装了但被停用的上面已报错。
    open_terminal_with_bin(bin, exit_file).await
}

/// 用已知路径在服务端打开终端运行 `agy`（`start_login` 已先收好原登录并暂时清掉钥匙串，新开的
/// `agy` 会直接进登录界面）。没定位到 agy 时直接报错，不开必死终端。
///
/// Windows 直接把 `agy.exe` 完整路径交给终端，不写临时 .bat：.bat 里的命令要交给 cmd 按 PATH
/// 解析，残留的启动器脚本（如被卸载 CLI 留下的 `agy.cmd`）会把客户端文件重新下载回来。路径经
/// 环境变量交给终端并做 `^` 转义，用户名带 `&`、`(`、`)`、`%` 等字符（agy 安装目录随之带上）也能跑；
/// 同时经本地命名管道把 `agy.exe` 退出码或用户直接关窗写回 `exit_file`。
/// macOS/Linux 走启动脚本——探测只认真正的可执行文件，脚本只负责跑它；`exit_file` 给了时脚本在
/// agy 退出后把退出码写进去，轮询看到就结束等待。两边都带上全局代理。
pub(crate) async fn open_terminal_with_bin(
    bin: Option<PathBuf>,
    exit_file: Option<PathBuf>,
) -> Result<(), String> {
    let Some(bin) = bin else {
        return Err(agy_not_installed());
    };
    let proxy_vars = tokio::task::spawn_blocking(login_proxy_vars)
        .await
        .map_err(|e| format!("launch task join error: {e}"))?;
    if let Some(path) = exit_file.as_deref() {
        let _ = std::fs::remove_file(path);
    }
    #[cfg(target_os = "windows")]
    {
        // 清掉旧凭据环境变量，保证 agy 走自己的登录流程（等价于原 .bat 里的 `set "VAR="`）
        crate::commands::terminal_program::launch_terminal_command_with_exit_file(
            bin,
            Vec::new(),
            proxy_vars,
            &["GEMINI_API_KEY", "GOOGLE_GEMINI_BASE_URL"],
            exit_file,
        )
        .await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let command = format_unix_login_command(Some(bin.as_path()), &proxy_vars);
        tokio::task::spawn_blocking(move || {
            crate::commands::launch_terminal_running_with_exit_file(command, exit_file.as_deref())
        })
        .await
        .map_err(|e| format!("launch task join error: {e}"))?
    }
}

/// 在服务端这台机器上打开 Antigravity 桌面端，让用户在里面登录要添加的账号（桌面端 Sign in
/// 与 CLI 共用钥匙串）。
pub(crate) async fn open_agy_desktop() -> Result<(), String> {
    let target = tokio::task::spawn_blocking(crate::agy_config::desktop_launch_target)
        .await
        .map_err(|e| format!("launch task join error: {e}"))?;
    open_desktop_with_target(target).await
}

/// 用已知的启动入口打开桌面端；`None` 表示没探测到能直接启动的路径（macOS 试按名字打开，
/// 其它平台交给用户手动打开）。
pub(crate) async fn open_desktop_with_target(target: Option<PathBuf>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || launch_desktop_app(target.as_deref()))
        .await
        .map_err(|e| format!("launch task join error: {e}"))?
}

fn launch_desktop_app(target: Option<&Path>) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let spawn_detached = |mut command: Command| -> Result<(), String> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command.spawn().map(|_| ()).map_err(|error| {
            AppError::localized(
                "agy.account.desktop_launch_failed",
                format!("在服务端启动 Antigravity 桌面端失败: {error}"),
                format!("Failed to launch the Antigravity desktop app on the server: {error}"),
            )
            .to_string()
        })
    };
    if let Some(target) = target {
        if cfg!(target_os = "macos") {
            let mut command = Command::new("open");
            command.arg(target);
            return spawn_detached(command);
        }
        return spawn_detached(Command::new(target));
    }
    // 只检测到用户数据目录（装在非标准位置）：macOS 还能按名字交给 LaunchServices，
    // 其它平台请用户手动打开（界面提示里有说明，登录流程继续）。
    if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.args(["-a", "Antigravity"]);
        return spawn_detached(command);
    }
    Err(AppError::localized(
        "agy.account.desktop_launch_unavailable",
        "未能在服务端自动启动 Antigravity 桌面端，请在运行 CC Switch 的这台机器上手动打开它并登录要添加的账号。",
        "Could not launch the Antigravity desktop app automatically. Open it manually on the machine running CC Switch and sign in there with the account to add.",
    )
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::agy_account::keychain::{encode, AgyLoginStore};
    use crate::services::subscription::{CredentialStatus, QuotaTier};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ok_quota(utilization: f64) -> SubscriptionQuota {
        SubscriptionQuota {
            tool: TOOL.to_string(),
            credential_status: CredentialStatus::Valid,
            credential_message: None,
            success: true,
            tiers: vec![QuotaTier {
                name: "agy_gemini_five_hour".to_string(),
                utilization,
                resets_at: None,
                pace_window: Default::default(),
            }],
            extra_usage: None,
            reset_credits: None,
            credits_balance: None,
            plan_name: None,
            error: None,
            queried_at: Some(1),
        }
    }

    fn failed_quota() -> SubscriptionQuota {
        SubscriptionQuota::error(TOOL, CredentialStatus::Valid, "failed".to_string())
    }

    fn stored_quota(utilization: f64, age_secs: i64) -> SubscriptionQuota {
        SubscriptionQuota {
            queried_at: Some(chrono::Utc::now().timestamp_millis() - age_secs * 1000),
            ..ok_quota(utilization)
        }
    }

    /// 内存登录存储：不碰系统钥匙串，记下读了几次供用例等排队的查询就位。
    struct StubLogin {
        value: std::sync::Mutex<Option<String>>,
        reads: AtomicUsize,
        on_read: tokio::sync::Notify,
    }

    impl StubLogin {
        async fn wait_for_reads(&self, expected: usize) {
            while self.reads.load(Ordering::SeqCst) < expected {
                let notified = self.on_read.notified();
                if self.reads.load(Ordering::SeqCst) >= expected {
                    break;
                }
                notified.await;
            }
            // spawn_blocking 返回后让排队任务跑进 cache.lock().await
            for _ in 0..4 {
                tokio::task::yield_now().await;
            }
        }
    }

    impl AgyLoginStore for StubLogin {
        // 内存实现恒为可用（Web 版：没有 D-Bus 的 Linux 上也走切号分支）
        fn available(&self) -> bool {
            true
        }
        fn read(&self) -> Result<Option<String>, AppError> {
            let value = self.value.lock().unwrap().clone();
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.on_read.notify_waiters();
            Ok(value)
        }
        fn write(&self, value: &str) -> Result<(), AppError> {
            *self.value.lock().unwrap() = Some(value.to_string());
            Ok(())
        }
        fn delete(&self) -> Result<(), AppError> {
            *self.value.lock().unwrap() = None;
            Ok(())
        }
    }

    fn test_raw_credential(sub: &str, refresh_token: &str) -> String {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
        let payload = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({
                "sub": sub,
                "email": format!("{sub}@example.com"),
            }))
            .unwrap(),
        );
        encode(&serde_json::json!({
            "token": {
                "access_token": format!("access-{sub}"),
                "token_type": "Bearer",
                "refresh_token": refresh_token,
                "expiry": "2099-01-01T00:00:00Z",
                "expires_in": 3599
            },
            "auth_method": "consumer",
            "id_token": format!("e30.{payload}.sig")
        }))
        .unwrap()
    }

    /// 依次收录 `accounts`，最后让 `active` 登着。
    async fn seed_manager(
        store_dir: &Path,
        accounts: &[(&str, &str)],
        active: &str,
    ) -> (Arc<AgyAccountManager>, Arc<StubLogin>) {
        let login = Arc::new(StubLogin {
            value: std::sync::Mutex::new(None),
            reads: AtomicUsize::new(0),
            on_read: tokio::sync::Notify::new(),
        });
        let manager = Arc::new(AgyAccountManager::with_login_store(
            store_dir.to_path_buf(),
            Arc::clone(&login) as Arc<dyn AgyLoginStore>,
        ));
        for (sub, refresh_token) in accounts {
            *login.value.lock().unwrap() = Some(test_raw_credential(sub, refresh_token));
            manager.import_current().await.unwrap();
        }
        if let Some((_, refresh_token)) = accounts.iter().find(|(sub, _)| *sub == active) {
            *login.value.lock().unwrap() = Some(test_raw_credential(active, refresh_token));
        }
        (manager, login)
    }

    async fn last_utilization(manager: &AgyAccountManager, id: &str) -> Option<f64> {
        manager
            .last_quota(id)
            .await
            .map(|quota| quota.tiers[0].utilization)
    }

    /// 只测 [`query_live_with_cache_and_stored`]：登录、落盘快照和查询结果都由用例给。
    #[derive(Default)]
    struct QuotaProbe {
        cache: Mutex<Option<LiveQuery>>,
        calls: AtomicUsize,
        stored_reads: AtomicUsize,
    }

    impl QuotaProbe {
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn stored_reads(&self) -> usize {
            self.stored_reads.load(Ordering::SeqCst)
        }

        /// 把缓存里的结果改成 `secs` 秒前查的。
        async fn age(&self, secs: u64) {
            self.cache.lock().await.as_mut().unwrap().at =
                Instant::now() - Duration::from_secs(secs);
        }

        /// 第 n 次读登录得到 `logins[n]`（不够时一直用最后一个），查的是第一个登录的账号。
        async fn ask(
            &self,
            logins: &[&LoginSnapshot],
            force: bool,
            stored: Option<&SubscriptionQuota>,
            outcome: Result<SubscriptionQuota, String>,
        ) -> Result<LiveQueryResult, String> {
            let requested = logins[0].account_id.clone();
            let reads = AtomicUsize::new(0);
            query_live_with_cache_and_stored(
                &self.cache,
                requested.as_deref(),
                Duration::from_secs(300),
                force,
                || async { false },
                || {
                    let index = reads.fetch_add(1, Ordering::SeqCst).min(logins.len() - 1);
                    let login = logins[index].clone();
                    async move { login }
                },
                |id| {
                    assert_eq!(Some(id), requested);
                    self.stored_reads.fetch_add(1, Ordering::SeqCst);
                    let stored = stored.cloned();
                    async move { stored }
                },
                |known_login| {
                    // 认出了账号才跳过登录预检
                    assert_eq!(known_login, requested.is_some());
                    self.calls.fetch_add(1, Ordering::SeqCst);
                    async move { outcome }
                },
            )
            .await
        }

        async fn live(
            &self,
            logins: &[&LoginSnapshot],
            force: bool,
            stored: Option<&SubscriptionQuota>,
            outcome: SubscriptionQuota,
        ) -> (SubscriptionQuota, Option<String>, bool) {
            match self.ask(logins, force, stored, Ok(outcome)).await.unwrap() {
                LiveQueryResult::Live {
                    quota,
                    account_id,
                    should_record,
                } => (*quota, account_id, should_record),
                LiveQueryResult::Snapshot { .. } => panic!("expected live result, got snapshot"),
            }
        }
    }

    /// 后台跑一次额度查询，真正的 `/usage` 停在 `release` 上，模拟要七八秒的 agy。
    struct HeldQuery {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        task: tokio::task::JoinHandle<Result<AgyAccountQuota, String>>,
    }

    impl HeldQuery {
        fn spawn(
            cache: &Arc<Mutex<Option<LiveQuery>>>,
            manager: &Arc<AgyAccountManager>,
            account_id: Option<&'static str>,
            calls: &Arc<AtomicUsize>,
            utilization: f64,
        ) -> Self {
            let started = Arc::new(tokio::sync::Notify::new());
            let release = Arc::new(tokio::sync::Notify::new());
            let (cache, manager, calls) =
                (Arc::clone(cache), Arc::clone(manager), Arc::clone(calls));
            let (on_start, held) = (Arc::clone(&started), Arc::clone(&release));
            let task = tokio::spawn(async move {
                agy_quota_with_cache(
                    &cache,
                    &manager,
                    account_id,
                    QUOTA_REUSE_INTERACTIVE,
                    false,
                    || async { false },
                    |_| async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        on_start.notify_one();
                        held.notified().await;
                        Ok(ok_quota(utilization))
                    },
                )
                .await
            });
            Self {
                started,
                release,
                task,
            }
        }

        async fn utilization(self) -> f64 {
            self.task.await.unwrap().unwrap().quota.tiers[0].utilization
        }
    }

    #[tokio::test]
    async fn live_cache_uses_short_ttl_for_failures_and_skips_switched_results() {
        let probe = QuotaProbe::default();
        let alice = LoginSnapshot::for_test(Some("alice"), 0);
        let bob = LoginSnapshot::for_test(Some("bob"), 1);
        let timeout = "Antigravity quota query timed out";

        // 1. 失败在短 TTL（20s）内复用，防止并发/托盘反复拉起 agy
        let first = probe
            .ask(&[&alice], false, None, Err(timeout.to_string()))
            .await;
        assert_eq!(first.err().as_deref(), Some(timeout));
        assert_eq!(probe.calls(), 1);

        let cached_fail = probe.ask(&[&alice], false, None, Ok(ok_quota(50.0))).await;
        assert_eq!(cached_fail.err().as_deref(), Some(timeout));
        assert_eq!(probe.calls(), 1);

        // 2. 超过 20s 后失败过期（即使复用窗口是 300s），重新触发查询
        probe.age(25).await;
        let (retried, _, recorded) = probe.live(&[&alice], false, None, failed_quota()).await;
        assert!(!retried.success);
        assert!(!recorded);
        assert_eq!(probe.calls(), 2);

        // 3. 查询期间切号：不覆盖缓存、不记录，返回 Snapshot 供调用方回退 last_quota
        probe.age(25).await;
        let switched = probe
            .ask(&[&alice, &bob], false, None, Ok(ok_quota(12.0)))
            .await
            .unwrap();
        assert!(matches!(
            switched,
            LiveQueryResult::Snapshot {
                current: Some(ref id),
                gateway_in_use: false
            } if id == "bob"
        ));
        assert_eq!(probe.calls(), 3);
        let kept = probe.cache.lock().await.as_ref().unwrap().result.clone();
        assert!(!kept.unwrap().success);

        // 4. 同一账号查询成功写入缓存，25s 后在 300s 复用窗口内仍命中
        probe.age(25).await;
        let (ok, _, recorded) = probe.live(&[&alice], false, None, ok_quota(35.0)).await;
        assert!(ok.success);
        assert!(recorded);
        assert_eq!(probe.calls(), 4);

        probe.age(25).await;
        let (cached, _, recorded) = probe.live(&[&alice], false, None, ok_quota(99.0)).await;
        assert_eq!(cached.tiers[0].utilization, 35.0);
        assert!(!recorded);
        assert_eq!(probe.calls(), 4);
    }

    #[tokio::test]
    async fn live_cache_force_bypasses_cached_failure_and_success_while_false_reuses() {
        let probe = QuotaProbe::default();
        let alice = LoginSnapshot::for_test(Some("alice"), 0);

        // 1. 写入失败缓存
        let missing = SubscriptionQuota::not_found(TOOL);
        let (fail, _, _) = probe.live(&[&alice], false, None, missing).await;
        assert!(!fail.success);
        assert_eq!(probe.calls(), 1);

        // force = false 在 20s 内仍复用失败
        let (reused_fail, _, _) = probe.live(&[&alice], false, None, ok_quota(10.0)).await;
        assert!(!reused_fail.success);
        assert_eq!(probe.calls(), 1);

        // force = true 跳过失败缓存并写回最新成功结果
        let (forced_ok, _, recorded) = probe.live(&[&alice], true, None, ok_quota(20.0)).await;
        assert!(forced_ok.success);
        assert!(recorded);
        assert_eq!(forced_ok.tiers[0].utilization, 20.0);
        assert_eq!(probe.calls(), 2);

        // force = false 复用刚刚写回的成功缓存
        let (reused_ok, _, recorded) = probe.live(&[&alice], false, None, ok_quota(80.0)).await;
        assert_eq!(reused_ok.tiers[0].utilization, 20.0);
        assert!(!recorded);
        assert_eq!(probe.calls(), 2);

        // force = true 同样跳过成功缓存
        let (forced, _, recorded) = probe.live(&[&alice], true, None, ok_quota(45.0)).await;
        assert_eq!(forced.tiers[0].utilization, 45.0);
        assert!(recorded);
        assert_eq!(probe.calls(), 3);
    }

    #[tokio::test]
    async fn live_cache_separates_uncollected_logins_unreadable_state_and_generation() {
        // 1. 两个未收录账号（account_id 均为 None，但 fingerprint 不同）不互相命中缓存
        let probe = QuotaProbe::default();
        let login_x = LoginSnapshot::uncollected_for_test(Some("rt-x"), 0);
        let login_y = LoginSnapshot::uncollected_for_test(Some("rt-y"), 0);
        let (first, _, _) = probe.live(&[&login_x], false, None, ok_quota(11.0)).await;
        assert_eq!(first.tiers[0].utilization, 11.0);
        let (second, _, _) = probe.live(&[&login_y], false, None, ok_quota(22.0)).await;
        assert_eq!(second.tiers[0].utilization, 22.0);
        assert_eq!(probe.calls(), 2);

        // 2. 失败缓存不跨切号 generation 复用；成功缓存同凭据下仍可跨 generation 复用
        let probe = QuotaProbe::default();
        let alice_at = |generation| LoginSnapshot::for_test(Some("alice"), generation);
        let missing = SubscriptionQuota::not_found(TOOL);
        let (failed, _, _) = probe.live(&[&alice_at(1)], false, None, missing).await;
        assert!(!failed.success);
        let (recovered, _, recorded) = probe
            .live(&[&alice_at(3)], false, None, ok_quota(33.0))
            .await;
        assert_eq!(recovered.tiers[0].utilization, 33.0);
        assert!(recorded);
        let (reused, _, recorded) = probe
            .live(&[&alice_at(5)], false, None, ok_quota(88.0))
            .await;
        assert_eq!(reused.tiers[0].utilization, 33.0);
        assert!(!recorded);

        // 3. 查询前后均不可读（如无头 Linux SSH 文件凭据模式）保持放行；可读→不可读判为不可信
        let probe = QuotaProbe::default();
        let unreadable = LoginSnapshot::unreadable_for_test(0);
        let login_z = LoginSnapshot::uncollected_for_test(Some("rt-z"), 0);
        let (ssh_ok, _, _) = probe
            .live(&[&unreadable], false, None, ok_quota(44.0))
            .await;
        assert_eq!(ssh_ok.tiers[0].utilization, 44.0);
        let became_unreadable = probe
            .ask(&[&login_z, &unreadable], true, None, Ok(ok_quota(55.0)))
            .await
            .unwrap();
        assert!(matches!(
            became_unreadable,
            LiveQueryResult::Snapshot {
                current: None,
                gateway_in_use: false
            }
        ));
    }

    #[test]
    fn login_snapshot_debug_hides_the_refresh_token() {
        let snapshot = LoginSnapshot::uncollected_for_test(Some("rt-secret"), 7);
        let shown = format!("{snapshot:?}");
        assert!(!shown.contains("rt-secret"));
        assert!(shown.contains("Readable(Some)"));
    }

    #[tokio::test]
    async fn rapid_switch_neither_runs_stale_queued_fetch_nor_records_aba_quota() {
        let store_dir = tempfile::tempdir().unwrap();
        let (manager, login) = seed_manager(
            store_dir.path(),
            &[("alice", "rt-a"), ("bob", "rt-b"), ("charlie", "rt-c")],
            "charlie",
        )
        .await;
        manager.record_quota("bob", &ok_quota(12.0)).await;
        manager.record_quota("charlie", &ok_quota(25.0)).await;

        let cache = Arc::new(Mutex::new(None));
        let calls = Arc::new(AtomicUsize::new(0));

        // 1. 停在 charlie，启动 R1 并在 fetch 中挂起（模拟 7–10s 的 `agy /usage`）
        let r1 = HeldQuery::spawn(&cache, &manager, Some("charlie"), &calls, 60.7);
        r1.started.notified().await;

        // 2. 查询期间切到 bob，发起 R2（通过锁外快路径后在 cache.lock() 上排队）
        //    同时验证非当前号 alice 不被锁阻塞，直接返回快照
        manager.switch_to("bob").await.unwrap();
        let alice_fast = tokio::time::timeout(
            Duration::from_secs(1),
            agy_quota_with_cache(
                &cache,
                &manager,
                Some("alice"),
                QUOTA_REUSE_INTERACTIVE,
                false,
                || async { false },
                |_| async { panic!("non-current account must not run fetch") },
            ),
        )
        .await
        .expect("non-current snapshot must not wait on in-flight query")
        .unwrap();
        assert!(matches!(
            alice_fast.quota.credential_status,
            CredentialStatus::NotFound
        ));

        let reads_before_r2 = login.reads.load(Ordering::SeqCst);
        let r2 = HeldQuery::spawn(&cache, &manager, Some("bob"), &calls, 60.7);
        r2.release.notify_one();
        // 确保 R2 已在 bob 激活时完成锁外快路径并进入 cache.lock() 队列
        login.wait_for_reads(reads_before_r2 + 1).await;

        // 3. 在 R1 结束前连续切到 alice 再切回 charlie（触发 ABA）
        manager.switch_to("alice").await.unwrap();
        manager.switch_to("charlie").await.unwrap();
        r1.release.notify_one();

        // R1 期间经历 charlie → bob → alice → charlie，因 generation 变化丢弃 60.7 并保留旧快照 25.0
        assert_eq!(r1.utilization().await, 25.0);
        // R2 拿锁后复查发现当前已是 charlie != bob，不启动 fetch，直接回落 bob 自己的旧快照 12.0
        assert_eq!(r2.utilization().await, 12.0);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(last_utilization(&manager, "bob").await, Some(12.0));
        assert_eq!(last_utilization(&manager, "charlie").await, Some(25.0));
        assert!(cache.lock().await.is_none());
    }

    #[tokio::test]
    async fn unbound_quota_records_post_lock_account_and_hides_stale_switch_result() {
        let store_dir = tempfile::tempdir().unwrap();
        let (manager, login) = seed_manager(
            store_dir.path(),
            &[("alice", "rt-a"), ("bob", "rt-b")],
            "alice",
        )
        .await;
        manager.record_quota("bob", &ok_quota(18.0)).await;

        let cache = Arc::new(Mutex::new(None));
        let calls = Arc::new(AtomicUsize::new(0));

        // 1. 未绑号查询在 alice 上开始，运行期间切到 bob
        let r1 = HeldQuery::spawn(&cache, &manager, None, &calls, 77.0);
        r1.started.notified().await;

        // 2. 第二个未绑号查询在切号前进入队列，切到 bob 后才拿到锁
        let reads_before_r2 = login.reads.load(Ordering::SeqCst);
        let r2 = HeldQuery::spawn(&cache, &manager, None, &calls, 42.0);
        login.wait_for_reads(reads_before_r2 + 1).await;

        manager.switch_to("bob").await.unwrap();
        r1.release.notify_one();
        r2.release.notify_one();

        // R1 绝不能把 alice 的 77.0 当成 bob 的结果返回，而是回落 bob 自己的旧快照 18.0
        assert_eq!(r1.utilization().await, 18.0);
        // R2 拿锁后重读当前号为 bob，应把 42.0 记到 bob 而不是锁外旧的 alice
        assert_eq!(r2.utilization().await, 42.0);
        assert_eq!(last_utilization(&manager, "alice").await, None);
        assert_eq!(last_utilization(&manager, "bob").await, Some(42.0));
    }

    #[tokio::test]
    async fn terminal_login_clear_and_cancel_restore_bumps_generation() {
        let store_dir = tempfile::tempdir().unwrap();
        let (manager, _login) = seed_manager(store_dir.path(), &[("alice", "rt-a")], "alice").await;
        let cache = Arc::new(Mutex::new(None));
        let calls = Arc::new(AtomicUsize::new(0));

        let query = HeldQuery::spawn(&cache, &manager, Some("alice"), &calls, 66.0);
        query.started.notified().await;
        let flow = manager.start_login().await.unwrap();
        assert!(manager.cancel_login(&flow.flow_id).await);
        query.release.notify_one();

        let quota = query.task.await.unwrap().unwrap().quota;
        assert!(matches!(
            quota.credential_status,
            CredentialStatus::NotFound
        ));
        assert!(manager.last_quota("alice").await.is_none());
    }

    #[tokio::test]
    async fn gateway_enabled_mid_query_discards_result_and_flags_gateway_in_use() {
        use std::sync::atomic::AtomicBool;

        let store_dir = tempfile::tempdir().unwrap();
        let (manager, _login) = seed_manager(store_dir.path(), &[("alice", "rt-a")], "alice").await;
        let cache = Mutex::new(None);
        let gateway = AtomicBool::new(false);

        let result = agy_quota_with_cache(
            &cache,
            &manager,
            Some("alice"),
            QUOTA_REUSE_INTERACTIVE,
            false,
            || async { gateway.load(Ordering::SeqCst) },
            |_| async {
                gateway.store(true, Ordering::SeqCst);
                Ok(ok_quota(55.0))
            },
        )
        .await
        .unwrap();

        assert!(result.gateway_in_use);
        assert!(matches!(
            result.quota.credential_status,
            CredentialStatus::NotFound
        ));
        assert!(manager.last_quota("alice").await.is_none());
    }

    #[tokio::test]
    async fn live_cache_reuses_fresh_stored_last_quota_and_skips_when_forced_or_stale() {
        let probe = QuotaProbe::default();
        let alice = LoginSnapshot::for_test(Some("alice"), 0);
        let fresh = stored_quota(42.0, 60);

        // 1. 磁盘已有 1 分钟前的成功快照 -> 不拉起 fetch，直接返回并回填内存缓存
        let (quota, account, recorded) = probe
            .live(&[&alice], false, Some(&fresh), ok_quota(99.0))
            .await;
        assert_eq!(quota.tiers[0].utilization, 42.0);
        assert_eq!(account.as_deref(), Some("alice"));
        assert!(!recorded);
        assert_eq!((probe.stored_reads(), probe.calls()), (1, 0));

        // 2. 紧接着再查一次 -> 直接命中内存缓存，连 load_stored 都不再调用
        let (quota, _, _) = probe.live(&[&alice], false, None, ok_quota(99.0)).await;
        assert_eq!(quota.tiers[0].utilization, 42.0);
        assert_eq!((probe.stored_reads(), probe.calls()), (1, 0));

        // 3. force = true -> 跳过内存缓存和磁盘快照，执行实时查询
        let (quota, _, recorded) = probe
            .live(&[&alice], true, Some(&fresh), ok_quota(15.0))
            .await;
        assert_eq!(quota.tiers[0].utilization, 15.0);
        assert!(recorded);
        assert_eq!((probe.stored_reads(), probe.calls()), (1, 1));

        // 4. 清空内存缓存，磁盘快照已超过 5 分钟 -> 触发实时查询
        *probe.cache.lock().await = None;
        let stale = stored_quota(42.0, 6 * 60);
        let (quota, _, _) = probe
            .live(&[&alice], false, Some(&stale), ok_quota(25.0))
            .await;
        assert_eq!(quota.tiers[0].utilization, 25.0);
        assert_eq!(probe.calls(), 2);
    }

    /// 没收录的登录不读落盘快照，也不跳过登录预检（`QuotaProbe` 核对了 `fetch` 收到的参数）。
    #[tokio::test]
    async fn live_cache_skips_stored_snapshot_for_uncollected_login_and_runs_login_precheck() {
        let probe = QuotaProbe::default();
        let uncollected = LoginSnapshot::uncollected_for_test(Some("fp"), 0);
        let stored = stored_quota(42.0, 60);
        let (quota, account, _) = probe
            .live(&[&uncollected], false, Some(&stored), ok_quota(70.0))
            .await;
        assert_eq!(quota.tiers[0].utilization, 70.0);
        assert_eq!(account, None);
        assert_eq!(probe.stored_reads(), 0);
    }

    #[tokio::test]
    async fn live_cache_retries_fetch_after_failure_expires_instead_of_reloading_disk_snapshot() {
        let probe = QuotaProbe::default();
        let alice = LoginSnapshot::for_test(Some("alice"), 0);
        let fresh = stored_quota(42.0, 60);
        let timeout = "Antigravity quota query timed out";

        // 1. 强刷触发 Err 失败（如超时），在 20s 失败窗口内复用该失败且不回退磁盘快照
        let first = probe
            .ask(&[&alice], true, Some(&fresh), Err(timeout.to_string()))
            .await;
        assert_eq!(first.err().as_deref(), Some(timeout));
        let within_window = probe
            .ask(&[&alice], false, Some(&fresh), Ok(ok_quota(99.0)))
            .await;
        assert_eq!(within_window.err().as_deref(), Some(timeout));
        assert_eq!(probe.calls(), 1);

        // 2. 超过 20s 后失败过期：即使磁盘快照仍在 5 分钟内，也应直接重查而不是读回旧成功快照
        probe.age(25).await;
        let (quota, _, _) = probe
            .live(&[&alice], false, Some(&fresh), ok_quota(55.0))
            .await;
        assert_eq!(quota.tiers[0].utilization, 55.0);
        assert_eq!(probe.calls(), 2);

        // 3. 强刷返回 Ok(success: false) 同样在 20s 过期后直接重查，不回退磁盘快照
        let (second_fail, _, _) = probe
            .live(&[&alice], true, Some(&fresh), failed_quota())
            .await;
        assert!(!second_fail.success);
        assert_eq!(probe.calls(), 3);

        probe.age(25).await;
        let (quota, _, _) = probe
            .live(&[&alice], false, Some(&fresh), ok_quota(65.0))
            .await;
        assert_eq!(quota.tiers[0].utilization, 65.0);
        assert_eq!((probe.stored_reads(), probe.calls()), (0, 4));
    }

    #[test]
    fn effective_interactive_reuse_follows_card_interval_up_to_default_cap() {
        for (max_age, expected) in [
            (None, 298),
            (Some(60), 58),
            (Some(180), 178),
            (Some(600), 298),
            (Some(0), 0),
        ] {
            assert_eq!(
                effective_interactive_reuse(max_age),
                Duration::from_secs(expected)
            );
        }
    }

    #[test]
    fn login_command_escapes_special_chars() {
        assert_eq!(
            format_unix_login_command(None, &[]),
            "env -u GEMINI_API_KEY -u GOOGLE_GEMINI_BASE_URL agy"
        );
        assert_eq!(
            format_unix_login_command(Some(Path::new("/Users/o'neil/.local/bin/agy")), &[]),
            "env -u GEMINI_API_KEY -u GOOGLE_GEMINI_BASE_URL '/Users/o'\\''neil/.local/bin/agy'"
        );

        // 全局代理带进登录终端（Go 版 agy 不读系统代理），值按单引号转义
        let proxy = vec![
            ("HTTPS_PROXY", "socks5://u:p'w@127.0.0.1:1080".to_string()),
            ("NO_PROXY", "localhost,127.0.0.1".to_string()),
        ];
        assert_eq!(
            format_unix_login_command(None, &proxy),
            "env -u GEMINI_API_KEY -u GOOGLE_GEMINI_BASE_URL HTTPS_PROXY='socks5://u:p'\\''w@127.0.0.1:1080' NO_PROXY='localhost,127.0.0.1' agy"
        );
    }

    #[tokio::test]
    async fn login_without_agy_fails_instead_of_a_dead_terminal() {
        // 没定位到 agy（Windows 上卸载后只剩残留启动器脚本也算没定位）：不开终端跑裸 `agy`，
        // 避免 PATH 里的启动器脚本把客户端文件重新下载回来；Docker 里没装 agy 时也说清楚
        let error = open_terminal_with_bin(None, None).await.unwrap_err();
        assert!(error.contains("agy"));
        assert!(error.contains("Docker"));
    }

    #[test]
    fn only_the_login_agy_is_using_is_queried_live() {
        // 没开网关：当前登录（不指定或指定的就是它）实时查，别的号给快照
        assert!(!snapshot_only(false, None, Some("a")));
        assert!(!snapshot_only(false, Some("a"), Some("a")));
        assert!(snapshot_only(false, Some("b"), Some("a")));
        // 网关在用：钥匙串里的登录没在用，谁都只给快照
        assert!(snapshot_only(true, None, Some("a")));
        assert!(snapshot_only(true, Some("a"), Some("a")));
        assert!(snapshot_only(true, None, None));
    }

    #[test]
    fn disabled_cli_preserves_desktop_login_fallback() {
        let error = "CLI disabled".to_string();
        assert_eq!(
            resolve_login_surface_with(|| Err(error.clone()), || false, || None),
            LoginSurface::Unavailable(error.clone())
        );
        assert_eq!(
            resolve_login_surface_with(|| Err(error), || true, || None),
            LoginSurface::Desktop(None)
        );
    }

    #[test]
    fn resolve_login_surface_bypasses_cached_miss_while_reusing_valid_hit() {
        use std::sync::Mutex as StdMutex;

        let tmp = tempfile::tempdir().unwrap();
        let agy = tmp.path().join("agy");
        std::fs::write(&agy, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let desktop = tmp.path().join("Antigravity.app");
        let cache: StdMutex<Option<crate::agy_config::LoginShellCacheEntry>> = StdMutex::new(None);
        let probes = AtomicUsize::new(0);
        let t0 = Instant::now();

        // 1. 后台查询未找到 agy，在 60s 内缓存 None miss；期间回退到桌面端或 Missing
        let bg_miss =
            crate::agy_config::cached_login_shell_agy_with(&cache, "/bin/zsh", t0, false, |_| {
                probes.fetch_add(1, Ordering::SeqCst);
                None
            });
        assert_eq!(bg_miss, None);
        assert_eq!(probes.load(Ordering::SeqCst), 1);

        let desktop_fallback = resolve_login_surface_with(
            || {
                Ok(crate::agy_config::cached_login_shell_agy_with(
                    &cache,
                    "/bin/zsh",
                    t0 + Duration::from_secs(5),
                    true,
                    |_| {
                        probes.fetch_add(1, Ordering::SeqCst);
                        None
                    },
                ))
            },
            || true,
            || Some(desktop.clone()),
        );
        assert_eq!(desktop_fallback, LoginSurface::Desktop(Some(desktop)));
        assert_eq!(probes.load(Ordering::SeqCst), 2);

        let missing_fallback = resolve_login_surface_with(
            || {
                Ok(crate::agy_config::cached_login_shell_agy_with(
                    &cache,
                    "/bin/zsh",
                    t0 + Duration::from_secs(6),
                    true,
                    |_| {
                        probes.fetch_add(1, Ordering::SeqCst);
                        None
                    },
                ))
            },
            || false,
            || None,
        );
        assert_eq!(missing_fallback, LoginSurface::Missing);
        assert_eq!(probes.load(Ordering::SeqCst), 3);

        // 2. 用户随后安装好 agy 并点击「添加账号」：即使仍在 60s miss TTL 内，仍绕过 miss 缓存重探并命中
        let added = resolve_login_surface_with(
            || {
                Ok(crate::agy_config::cached_login_shell_agy_with(
                    &cache,
                    "/bin/zsh",
                    t0 + Duration::from_secs(10),
                    true,
                    |_| {
                        probes.fetch_add(1, Ordering::SeqCst);
                        Some(agy.clone())
                    },
                ))
            },
            || panic!("desktop status should not be checked once agy is found"),
            || panic!("desktop target should not be checked once agy is found"),
        );
        assert_eq!(added, LoginSurface::Terminal(agy.clone()));
        assert_eq!(probes.load(Ordering::SeqCst), 4);

        // 3. 已缓存有效路径时，再次点击「添加账号」直接零成本复用，不再触发 shell 探测
        let reused = resolve_login_surface_with(
            || {
                Ok(crate::agy_config::cached_login_shell_agy_with(
                    &cache,
                    "/bin/zsh",
                    t0 + Duration::from_secs(15),
                    true,
                    |_| {
                        probes.fetch_add(1, Ordering::SeqCst);
                        None
                    },
                ))
            },
            || false,
            || None,
        );
        assert_eq!(reused, LoginSurface::Terminal(agy));
        assert_eq!(probes.load(Ordering::SeqCst), 4);
    }

    /// 写下 `started`，五秒后写 `clobbered`：假装在跑的 `/usage` 续期后把旧号写回来。
    fn slow_usage_command(dir: &Path) -> tokio::process::Command {
        #[cfg(windows)]
        let mut cmd = {
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.args([
                "/C",
                "echo started>started & ping -n 6 127.0.0.1 >nul & echo clobbered>clobbered",
            ]);
            cmd
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut cmd = tokio::process::Command::new("sh");
            cmd.args([
                "-c",
                "echo started > started; sleep 5; echo clobbered > clobbered",
            ]);
            cmd
        };
        cmd.current_dir(dir);
        cmd
    }

    async fn wait_for_marker(path: &Path) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !path.exists() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for marker {}",
                path.display()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn switch_to_cancels_inflight_usage_so_it_cannot_clobber_keychain_or_cache() {
        let store_dir = tempfile::tempdir().unwrap();
        let marker_dir = tempfile::tempdir().unwrap();
        let clobbered = marker_dir.path().join("clobbered");
        let (manager, _login) = seed_manager(
            store_dir.path(),
            &[("alice", "rt-a"), ("bob", "rt-b")],
            "alice",
        )
        .await;
        manager.record_quota("alice", &ok_quota(25.0)).await;
        manager.record_quota("bob", &ok_quota(15.0)).await;

        let cache = Arc::new(Mutex::new(None));
        let command = slow_usage_command(marker_dir.path());
        let inflight = tokio::spawn({
            let cache = Arc::clone(&cache);
            let manager = Arc::clone(&manager);
            async move {
                let gate = manager.usage_gate();
                agy_quota_with_cache(
                    &cache,
                    &manager,
                    Some("alice"),
                    QUOTA_REUSE_INTERACTIVE,
                    true,
                    || async { false },
                    move |_| async move {
                        let epoch = gate.cancel_epoch();
                        crate::services::subscription_agy::quota_from_command_with_gate(
                            command,
                            Duration::from_secs(10),
                            &gate,
                            epoch,
                        )
                        .await
                    },
                )
                .await
            }
        });
        wait_for_marker(&marker_dir.path().join("started")).await;

        let switch_started = Instant::now();
        manager.switch_to("bob").await.unwrap();
        assert!(
            switch_started.elapsed() < Duration::from_secs(2),
            "elapsed={:?}",
            switch_started.elapsed()
        );
        assert!(!clobbered.exists());
        assert_eq!(manager.current_account_id().await.as_deref(), Some("bob"));

        // 被停的查询不报错，给出 alice 上次的额度，不写缓存也不记账
        let stopped = tokio::time::timeout(Duration::from_secs(2), inflight)
            .await
            .expect("cancelled usage query should finish promptly")
            .unwrap()
            .unwrap();
        assert_eq!(stopped.quota.tiers[0].utilization, 25.0);
        assert!(cache.lock().await.is_none());
        assert_eq!(last_utilization(&manager, "alice").await, Some(25.0));
        assert_eq!(last_utilization(&manager, "bob").await, Some(15.0));

        // 切完就能查新号
        let live = agy_quota_with_cache(
            &cache,
            &manager,
            Some("bob"),
            QUOTA_REUSE_INTERACTIVE,
            true,
            || async { false },
            |_| async { Ok(ok_quota(40.0)) },
        )
        .await
        .unwrap();
        assert_eq!(live.quota.tiers[0].utilization, 40.0);
        assert_eq!(last_utilization(&manager, "bob").await, Some(40.0));
    }

    #[tokio::test]
    async fn start_login_clear_keychain_cancels_inflight_usage() {
        let store_dir = tempfile::tempdir().unwrap();
        let marker_dir = tempfile::tempdir().unwrap();
        let (manager, login) = seed_manager(store_dir.path(), &[("alice", "rt-a")], "alice").await;
        let gate = manager.usage_gate();
        let epoch = gate.cancel_epoch();
        let command = slow_usage_command(marker_dir.path());
        let inflight = tokio::spawn(async move {
            crate::services::subscription_agy::quota_from_command_with_gate(
                command,
                Duration::from_secs(10),
                &gate,
                epoch,
            )
            .await
        });
        wait_for_marker(&marker_dir.path().join("started")).await;

        let started = Instant::now();
        let flow = manager.start_login().await.unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "elapsed={:?}",
            started.elapsed()
        );
        assert!(login.value.lock().unwrap().is_none());
        assert!(!marker_dir.path().join("clobbered").exists());
        let quota = inflight.await.unwrap().unwrap();
        assert!(!quota.success);
        assert!(matches!(
            quota.credential_status,
            CredentialStatus::NotFound
        ));

        assert!(manager.cancel_login(&flow.flow_id).await);
        assert_eq!(manager.current_account_id().await.as_deref(), Some("alice"));
    }

    /// 查询停不下来：切号和加号到时限就报错，钥匙串、账号表都没动；停下之后照常能切。
    #[tokio::test]
    async fn a_stuck_usage_query_blocks_keychain_changes_without_touching_them() {
        let store_dir = tempfile::tempdir().unwrap();
        let (_, login) = seed_manager(
            store_dir.path(),
            &[("alice", "rt-a"), ("bob", "rt-b")],
            "alice",
        )
        .await;
        let gate = Arc::new(
            crate::services::subscription_agy::UsageQueryGate::with_pause_timeout(
                Duration::from_millis(50),
            ),
        );
        let manager = AgyAccountManager::with_usage_gate(
            store_dir.path().to_path_buf(),
            Arc::clone(&login) as Arc<dyn AgyLoginStore>,
            Arc::clone(&gate),
        );
        let store_file = store_dir
            .path()
            .join(crate::services::agy_account::STORE_FILENAME);
        let keychain_before = login.value.lock().unwrap().clone();
        let store_before = std::fs::read(&store_file).unwrap();

        let stuck = gate
            .begin_usage_execution(gate.cancel_epoch())
            .await
            .unwrap();
        for error in [
            manager.switch_to("bob").await.unwrap_err(),
            manager.start_login().await.unwrap_err(),
        ] {
            assert!(matches!(
                error,
                AppError::Localized { key, .. } if key == "agy.account.quota_query_busy"
            ));
        }
        assert_eq!(*login.value.lock().unwrap(), keychain_before);
        assert_eq!(std::fs::read(&store_file).unwrap(), store_before);
        assert!(!manager.has_pending_login().await);

        drop(stuck);
        manager.switch_to("bob").await.unwrap();
        assert_eq!(manager.current_account_id().await.as_deref(), Some("bob"));
    }

    /// 旧版 agy 不认 Unified 会话、会去读旧槽位里的另一个号：不查，也不盖掉当前号上次的额度。
    #[tokio::test]
    #[serial_test::serial]
    async fn unified_switch_with_outdated_agy_does_not_overwrite_last_quota_from_legacy_slot() {
        use crate::services::agy_account::keychain::{
            has_unified_session_flag_in, AgyLogin, STANDALONE_TOKEN_FILENAME,
            UNIFIED_SESSION_FLAG_FILENAME,
        };
        use crate::services::subscription_agy::{query_usage_quota_checked, tests::write_mock_agy};

        let _home = crate::test_support::TestHome::new();
        let dir = tempfile::tempdir().unwrap();
        let flag_file = dir.path().join(UNIFIED_SESSION_FLAG_FILENAME);
        let slot = || {
            Arc::new(StubLogin {
                value: std::sync::Mutex::new(None),
                reads: AtomicUsize::new(0),
                on_read: tokio::sync::Notify::new(),
            })
        };
        let (legacy, unified) = (slot(), slot());
        let manager = AgyAccountManager::with_login_store(
            dir.path().to_path_buf(),
            Arc::new(AgyLogin::with_keychains(
                dir.path().join(STANDALONE_TOKEN_FILENAME),
                Arc::clone(&legacy) as Arc<dyn AgyLoginStore>,
                Arc::clone(&unified) as Arc<dyn AgyLoginStore>,
            )),
        );
        *legacy.value.lock().unwrap() = Some(
            encode(&serde_json::json!({
                "token": {"access_token": "a1", "refresh_token": "rt-legacy-alice"},
                "auth_method": "consumer",
                "id_token_email": "legacy@example.com"
            }))
            .unwrap(),
        );
        let alice = manager.import_current().await.unwrap();
        std::fs::write(&flag_file, b"").unwrap();
        *unified.value.lock().unwrap() = Some(
            encode(&serde_json::json!({
                "token": {"access_token": "b1", "refresh_token": "rt-unified-bob"},
                "auth_method": "consumer",
                "unified": true,
                "id_token_email": "unified@example.com"
            }))
            .unwrap(),
        );
        let bob = manager.import_current().await.unwrap();
        manager.record_quota(&bob.id, &ok_quota(15.0)).await;
        // 切走再切回：旧槽位里留着 alice
        manager.switch_to(&alice.id).await.unwrap();
        manager.switch_to(&bob.id).await.unwrap();
        assert!(flag_file.exists());
        assert!(legacy.value.lock().unwrap().is_some());

        // 误查的话会拿到 alice 已用完的额度
        let exhausted = dir.path().join("exhausted.json");
        std::fs::write(
            &exhausted,
            r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","remaining_fraction":0}]}]}}}"#,
        )
        .unwrap();
        let bin = write_mock_agy(dir.path(), "agy-old", false, &exhausted);
        let gate = manager.usage_gate();
        let result = agy_quota_with_cache(
            &Mutex::new(None),
            &manager,
            Some(&bob.id),
            QUOTA_REUSE_INTERACTIVE,
            true,
            || async { false },
            |_| async {
                query_usage_quota_checked(
                    &bin,
                    dir.path(),
                    Duration::from_secs(10),
                    has_unified_session_flag_in(dir.path()),
                    &gate,
                    gate.cancel_epoch(),
                )
                .await
            },
        )
        .await
        .unwrap();
        assert!(!result.quota.success);
        assert!(result.quota.error.unwrap().contains("agy update"));
        assert!(!dir.path().join("agy-old-usage").exists());
        assert_eq!(last_utilization(&manager, &bob.id).await, Some(15.0));
    }

    #[test]
    fn agy_account_quota_serializes_gateway_in_use_only_when_true() {
        let without_gateway = serde_json::to_value(AgyAccountQuota {
            quota: SubscriptionQuota::not_found(TOOL),
            gateway_in_use: false,
        })
        .unwrap();
        assert_eq!(without_gateway["credentialStatus"], "not_found");
        assert!(without_gateway.get("gatewayInUse").is_none());

        let with_gateway = serde_json::to_value(AgyAccountQuota {
            quota: SubscriptionQuota::not_found(TOOL),
            gateway_in_use: true,
        })
        .unwrap();
        assert_eq!(with_gateway["credentialStatus"], "not_found");
        assert_eq!(with_gateway["gatewayInUse"], true);
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn agy_quota_with_gateway_flags_gateway_in_use_when_enterprise_gateway_is_active() {
        let _home = crate::test_support::TestHome::new();
        let store_dir = tempfile::tempdir().unwrap();
        let (manager, _login) = seed_manager(store_dir.path(), &[("alice", "r1")], "alice").await;

        let gateway_path = crate::agy_config::gateway_config_path();
        std::fs::create_dir_all(gateway_path.parent().unwrap()).unwrap();
        std::fs::write(
            &gateway_path,
            r#"{"gateway":{"enabled":true,"url":"https://relay.example","apiKey":"k"}}"#,
        )
        .unwrap();

        // 1. 网关在用且无本地快照：返回 not_found + gateway_in_use = true
        let no_snapshot =
            agy_quota_with_gateway(&manager, Some("alice"), QUOTA_REUSE_INTERACTIVE, false)
                .await
                .unwrap();
        assert!(matches!(
            no_snapshot.quota.credential_status,
            CredentialStatus::NotFound
        ));
        assert!(no_snapshot.gateway_in_use);

        // 2. 网关在用但有历史快照：照常返回快照且保留 gateway_in_use = true
        manager.record_quota("alice", &ok_quota(35.0)).await;
        let with_snapshot =
            agy_quota_with_gateway(&manager, Some("alice"), QUOTA_REUSE_INTERACTIVE, false)
                .await
                .unwrap();
        assert!(with_snapshot.quota.success);
        assert_eq!(with_snapshot.quota.tiers[0].utilization, 35.0);
        assert!(with_snapshot.gateway_in_use);

        // 3. 关闭网关后，非当前号缺快照不带 gateway_in_use
        std::fs::write(&gateway_path, r#"{"gateway":{"enabled":false}}"#).unwrap();
        let without_gateway =
            agy_quota_with_gateway(&manager, Some("bob"), QUOTA_REUSE_INTERACTIVE, false)
                .await
                .unwrap();
        assert!(matches!(
            without_gateway.quota.credential_status,
            CredentialStatus::NotFound
        ));
        assert!(!without_gateway.gateway_in_use);
    }
}
