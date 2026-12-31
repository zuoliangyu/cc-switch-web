#[cfg(any(target_os = "macos", all(target_os = "windows", test)))]
use super::tool_management::decode_command_output;
#[cfg(target_os = "windows")]
use super::tool_management::effective_path_string;
use crate::app_config::AppType;
use crate::services::provider::ProviderService;
use crate::store::AppState;
use crate::sync_utils::MutexExt;
use semver::Version;
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestReleaseInfo {
    current_version: Option<String>,
    latest_version: String,
    tag_name: String,
    html_url: String,
    notes: Option<String>,
    published_at: Option<String>,
    has_update: bool,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct GithubLatestReleaseResponse {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
}

const WEB_GITHUB_REPO: &str = "zuoliangyu/cc-switch-web";

pub async fn get_latest_release_info(
    current_version: Option<String>,
) -> Result<LatestReleaseInfo, ReleaseCheckError> {
    let release = latest_release_cached(std::time::Instant::now()).await?;
    Ok(release_info(release, current_version))
}

/// 检查更新失败的原因：被 GitHub 限流（附还要等多少秒）或其他上游错误
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseCheckError {
    RateLimited { retry_after_secs: u64 },
    Upstream(String),
}

impl std::fmt::Display for ReleaseCheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RateLimited { retry_after_secs } => write!(
                f,
                "GitHub 接口访问次数已达上限，约 {} 分钟后可再检查",
                retry_after_secs.div_ceil(60).max(1)
            ),
            Self::Upstream(message) => f.write_str(message),
        }
    }
}

/// 拿到的版本信息缓存多久：页面每次打开都会自动检查一次，未登录的 GitHub 接口每小时只给 60 次
const RELEASE_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(15 * 60);
/// 限流时最多等多久再去问（GitHub 给的重置时间异常时兜底）
const RELEASE_RATE_LIMIT_MAX_WAIT_SECS: u64 = 60 * 60;

#[derive(Clone)]
enum CachedRelease {
    Release {
        release: GithubLatestReleaseResponse,
        expires_at: std::time::Instant,
    },
    RateLimited {
        until: std::time::Instant,
    },
}

static RELEASE_CACHE: std::sync::Mutex<Option<CachedRelease>> = std::sync::Mutex::new(None);

fn cached_release(
    cache: &std::sync::Mutex<Option<CachedRelease>>,
    now: std::time::Instant,
) -> Option<Result<GithubLatestReleaseResponse, ReleaseCheckError>> {
    let guard = cache.lock_recover();
    match guard.as_ref()? {
        CachedRelease::Release {
            release,
            expires_at,
        } if now < *expires_at => Some(Ok(release.clone())),
        CachedRelease::RateLimited { until } if now < *until => {
            Some(Err(ReleaseCheckError::RateLimited {
                retry_after_secs: until.duration_since(now).as_secs().max(1),
            }))
        }
        _ => None,
    }
}

/// 记下这次结果：成功缓存 [`RELEASE_CACHE_TTL`]，限流缓存到 GitHub 说的重置时间，其他错误不缓存
fn remember_release(
    cache: &std::sync::Mutex<Option<CachedRelease>>,
    now: std::time::Instant,
    result: &Result<GithubLatestReleaseResponse, ReleaseCheckError>,
) {
    let entry = match result {
        Ok(release) => Some(CachedRelease::Release {
            release: release.clone(),
            expires_at: now + RELEASE_CACHE_TTL,
        }),
        Err(ReleaseCheckError::RateLimited { retry_after_secs }) => {
            Some(CachedRelease::RateLimited {
                until: now + std::time::Duration::from_secs(*retry_after_secs),
            })
        }
        Err(ReleaseCheckError::Upstream(_)) => return,
    };
    *cache.lock_recover() = entry;
}

async fn latest_release_cached(
    now: std::time::Instant,
) -> Result<GithubLatestReleaseResponse, ReleaseCheckError> {
    if let Some(cached) = cached_release(&RELEASE_CACHE, now) {
        return cached;
    }
    let result = fetch_latest_release().await;
    remember_release(&RELEASE_CACHE, now, &result);
    result
}

/// GitHub 的限流响应：429，或 403 且带 `retry-after` / `x-ratelimit-remaining: 0`。
/// 返回要等的秒数（优先 `retry-after`，其次 `x-ratelimit-reset`），不是限流时返回 None。
fn rate_limit_wait_secs(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
    now_unix: i64,
) -> Option<u64> {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
    };
    let retry_after = header("retry-after").and_then(|value| value.parse::<u64>().ok());
    let exhausted = header("x-ratelimit-remaining") == Some("0");
    let limited = status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || (status == reqwest::StatusCode::FORBIDDEN && (exhausted || retry_after.is_some()));
    if !limited {
        return None;
    }
    let wait = retry_after.or_else(|| {
        header("x-ratelimit-reset")
            .and_then(|value| value.parse::<i64>().ok())
            .map(|reset| reset.saturating_sub(now_unix).max(0) as u64)
    });
    Some(
        wait.unwrap_or(60)
            .clamp(1, RELEASE_RATE_LIMIT_MAX_WAIT_SECS),
    )
}

async fn fetch_latest_release() -> Result<GithubLatestReleaseResponse, ReleaseCheckError> {
    let client = crate::proxy::http_client::get();
    let url = format!("https://api.github.com/repos/{WEB_GITHUB_REPO}/releases/latest");

    let response = client
        .get(&url)
        .header("User-Agent", "cc-switch-web")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| ReleaseCheckError::Upstream(format!("请求 GitHub Releases 失败: {e}")))?;

    let status = response.status();
    if !status.is_success() {
        let now_unix = chrono::Utc::now().timestamp();
        if let Some(retry_after_secs) = rate_limit_wait_secs(status, response.headers(), now_unix) {
            return Err(ReleaseCheckError::RateLimited { retry_after_secs });
        }
        return Err(ReleaseCheckError::Upstream(format!(
            "请求 GitHub Releases 失败: HTTP {status}"
        )));
    }

    response
        .json::<GithubLatestReleaseResponse>()
        .await
        .map_err(|e| ReleaseCheckError::Upstream(format!("解析 GitHub Releases 响应失败: {e}")))
}

fn release_info(
    release: GithubLatestReleaseResponse,
    current_version: Option<String>,
) -> LatestReleaseInfo {
    let latest_version = normalize_version_value(&release.tag_name);
    let normalized_current_version = current_version
        .as_deref()
        .map(normalize_version_value)
        .filter(|value| !value.is_empty());
    let has_update = normalized_current_version
        .as_deref()
        .map(|current| is_newer_version(current, &latest_version))
        .unwrap_or(false);

    LatestReleaseInfo {
        current_version: normalized_current_version,
        latest_version,
        tag_name: release.tag_name,
        html_url: release.html_url,
        notes: release
            .body
            .map(|body| body.trim().to_string())
            .filter(|body| !body.is_empty()),
        published_at: release
            .published_at
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        has_update,
    }
}

fn normalize_version_value(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .trim()
        .to_string()
}

fn is_newer_version(current: &str, latest: &str) -> bool {
    match (Version::parse(current), Version::parse(latest)) {
        (Ok(current_version), Ok(latest_version)) => latest_version > current_version,
        _ => normalize_version_value(current) != normalize_version_value(latest),
    }
}

/// Windows 环境变量白名单：仅这些 `%NAME%` 占位符会被前端读取展开。
/// 与上游同名常量保持一致，覆盖 Claude Code 配置 JSON 里常见的路径变量。
const WINDOWS_ENV_WHITELIST: &[&str] = &[
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "HOMEDRIVE",
    "HOMEPATH",
    "TEMP",
    "TMP",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMDATA",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "PUBLIC",
    "ALLUSERSPROFILE",
];

/// 把当前后端进程能读到的、白名单内的 Windows 环境变量返回给前端。
/// 前端 `lib/windowsEnvPaths.ts` 会按此映射展开 `%USERPROFILE%` 这类占位符。
pub fn get_windows_env_paths_internal() -> HashMap<String, String> {
    let mut map = HashMap::new();
    for name in WINDOWS_ENV_WHITELIST {
        if let Ok(val) = std::env::var(name) {
            map.insert((*name).to_string(), val);
        }
    }
    map
}

/// 用绑了账号的 Antigravity 官方卡打开终端、换过登录之后：直连指针对齐到这张卡。终端已经开了，
/// 对齐失败只记日志。
fn align_agy_current_after_launch(state: &AppState, provider: &crate::provider::Provider) {
    use crate::services::provider::official_account_cards as cards;
    let Some(account_id) = cards::bound_official_account_id(&AppType::Agy, provider) else {
        return;
    };
    match cards::sync_agy_official_current_for_account(state, &account_id, Some(&provider.id)) {
        Ok(true) => crate::commands::emit_official_cards_updated(&AppType::Agy),
        Ok(false) => {}
        Err(error) => log::warn!("[AgyAccount] 打开终端后对齐当前卡失败: {error}"),
    }
}

pub(crate) fn open_provider_terminal_internal(
    state: &AppState,
    app: String,
    provider_id: String,
    cwd: Option<String>,
    skip_permissions: bool,
    extra_args: Option<String>,
    agy_use_current_login: bool,
) -> Result<bool, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    let launch_cwd = resolve_launch_cwd(cwd)?;
    // 先拆参数：填错了直接报错，不必等到切完 agy 登录、写完临时文件。
    let extra_args = split_launch_args(extra_args.as_deref().unwrap_or_default())?;
    let program = match app_type {
        AppType::Agy => "agy",
        AppType::Codex => "codex",
        AppType::GrokBuild => "grok",
        AppType::Copilot => "copilot",
        _ => "claude",
    };
    let user_args = terminal_user_args(program, skip_permissions, extra_args)?;

    let providers = ProviderService::list(state, app_type.clone())
        .map_err(|e| format!("获取提供商列表失败: {e}"))?;
    let provider = providers
        .get(&provider_id)
        .ok_or_else(|| format!("提供商 {provider_id} 不存在"))?;
    // 设置里的全局代理只给这一次启动的客户端（上游 7c3d3f81 / 54d0faae）
    let proxy_env = terminal_proxy_env(
        &app_type,
        card_env_keys(provider),
        crate::proxy::http_client::get_current_proxy_url().as_deref(),
    );

    if app_type == AppType::Agy {
        // 绑了账号的官方卡：把 agy 的全局登录切过去（不能切号的平台忽略绑定）；
        // 用户勾了「本次使用 agy 当前登录」时不切
        let (args, env) = futures::executor::block_on(agy_args_with_login(
            &crate::commands::agy_account_manager(),
            provider,
            &user_args,
            agy_use_current_login,
        ))?;
        run_agy_terminal(provider, &args, &env, launch_cwd.as_deref(), &proxy_env)?;
        // 上面把 agy 的登录切到了这张卡的账号：当前卡跟着对齐（只改指针）
        if !agy_use_current_login && crate::commands::agy_account_manager().switchable() {
            align_agy_current_after_launch(state, provider);
        }
        return Ok(true);
    }

    if app_type == AppType::Codex {
        open_codex_terminal(
            state,
            provider,
            &user_args,
            launch_cwd.as_deref(),
            &proxy_env,
        )?;
        return Ok(true);
    }

    if app_type == AppType::GrokBuild {
        open_grok_terminal(
            state,
            provider,
            &user_args,
            launch_cwd.as_deref(),
            &proxy_env,
        )?;
        return Ok(true);
    }

    if app_type == AppType::Copilot {
        let account = futures::executor::block_on(copilot_bound_account(state, provider))?;
        let command = copilot_launch_command(provider, account, &user_args)?;
        launch_terminal_command(&command, launch_cwd.as_deref(), None, &proxy_env)
            .map_err(|e| format!("启动终端失败: {e}"))?;
        return Ok(true);
    }

    if app_type == AppType::Claude {
        use crate::services::provider::claude_official::{terminal_account, AccountTerminal};
        let config_dir = match terminal_account(provider).map_err(|e| e.to_string())? {
            Some(AccountTerminal::Dir(config_dir)) => {
                crate::services::claude_account::sync_shared(&config_dir);
                Some(Some(config_dir))
            }
            Some(AccountTerminal::Default) => {
                crate::services::provider::claude_official::ensure_default_terminal_is_official(
                    &state.db,
                )
                .map_err(|e| e.to_string())?;
                Some(None)
            }
            None => None,
        };
        if let Some(config_dir) = config_dir {
            let command = claude_account_launch_command(&provider.id, config_dir, &user_args)?;
            launch_terminal_command(&command, launch_cwd.as_deref(), None, &proxy_env)
                .map_err(|e| format!("启动终端失败: {e}"))?;
            return Ok(true);
        }
    }

    let mut env_vars = extract_env_vars_from_config(&provider.settings_config, &app_type);
    // Claude Code 从临时 settings 的 `env` 读代理（卡片 `env` 也写在这里，`card_env_keys` 已按它
    // 判断过卡片自带的代理）：写进同一个文件，不另经启动脚本。
    env_vars.extend(
        proxy_env
            .iter()
            .map(|(key, value)| ((*key).to_string(), value.clone())),
    );
    // Claude Code 的临时 settings 叠在用户级 settings.json 上：切到这张卡会清掉、卡上又没有的
    // 键要挡住，路由 / 聚合模式的占位凭据和别家的模型名才不会漏进这个终端。
    let drops = if app_type == AppType::Claude {
        crate::services::provider::claude_switch_drops(state, &provider.settings_config)
            .unwrap_or_else(|e| {
                log::warn!("计算终端要挡住的 live 键失败，按原样启动: {e}");
                Default::default()
            })
    } else {
        Default::default()
    };
    launch_terminal_with_env(
        env_vars,
        &provider_id,
        &provider.name,
        &drops,
        &user_args,
        launch_cwd.as_deref(),
    )
    .map_err(|e| format!("启动终端失败: {e}"))?;

    Ok(true)
}

/// 跳过权限确认的参数：Claude Code 和 agy 同名，Codex 跳过确认的同时也关掉沙箱；Grok Build 用自己的；
/// Copilot CLI 的 `--allow-all` 放开工具、路径和 URL 三类确认。
fn skip_permissions_flag(program: &str) -> &'static str {
    match program {
        "codex" => "--dangerously-bypass-approvals-and-sandbox",
        "grok" => "--always-approve",
        "copilot" => "--allow-all",
        _ => "--dangerously-skip-permissions",
    }
}

/// 附加参数的个数上限（各平台一样）。
const MAX_USER_ARGS: usize = 16;

/// 「打开终端」里勾的跳过权限确认和填的附加参数，接在 CC Switch 生成的参数后面，只给这一次
/// 启动，不写进任何配置。Windows 上每个参数用引号包住写进 .bat，cmd 的 `&`、`|` 之类不会接出
/// 别的命令；`"`、`%`、`^` 在引号里也会被 cmd 改写（Codex 的启动行还带 `call`），直接拒绝。
fn terminal_user_args(
    program: &str,
    skip_permissions: bool,
    extra_args: Vec<String>,
) -> Result<Vec<String>, String> {
    if cfg!(target_os = "windows") && extra_args.iter().any(|arg| arg.contains(['"', '%', '^'])) {
        return Err("附加参数里有 Windows 终端传不过去的字符（\" % ^）".to_string());
    }
    let mut args = Vec::with_capacity(extra_args.len() + 1);
    if skip_permissions {
        args.push(skip_permissions_flag(program).to_string());
    }
    for arg in extra_args {
        if cfg!(target_os = "windows") {
            // 程序按 Windows 的规则拆命令行：收尾引号前的反斜杠要成对，否则 `C:\work\` 会把
            // 引号当成内容吞掉。
            let trailing = arg.len() - arg.trim_end_matches('\\').len();
            args.push(format!("{arg}{}", "\\".repeat(trailing)));
        } else {
            args.push(arg);
        }
    }
    Ok(args)
}

/// 把附加参数按空白拆开：单引号或双引号括起来的部分算同一个参数（引号本身去掉），没有
/// 反斜杠转义（Windows 路径里全是反斜杠）。只拆成参数，不经 shell，`;`、`&`、`|` 原样交给 CLI。
fn split_launch_args(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    for c in input.chars() {
        if c.is_control() && !(quote.is_none() && c.is_whitespace()) {
            return Err("附加参数里不能有换行等控制字符".to_string());
        }
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_word = true;
            }
            None if c.is_whitespace() => {
                if in_word {
                    args.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            None => {
                current.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err("附加参数里的引号没有配对".to_string());
    }
    if in_word {
        args.push(current);
    }
    if args.len() > MAX_USER_ARGS {
        return Err(format!("附加参数最多 {MAX_USER_ARGS} 个"));
    }
    Ok(args)
}

/// Codex 的「打开终端」（上游 codex_terminal_launch 的 Web 版）：卡就是当前直连的那家时直接跑
/// `codex`；否则用 `-c` 只对这个进程换成它，Key 经环境变量传（见 `codex_terminal`），不改
/// `config.toml`。这次生成的模型目录写进临时文件，Codex 退出后删掉。
fn open_codex_terminal(
    state: &AppState,
    provider: &crate::provider::Provider,
    user_args: &[String],
    cwd: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    use crate::services::provider::codex_terminal;
    let plan =
        codex_terminal::terminal_launch(state.db.as_ref(), provider).map_err(|e| e.to_string())?;
    // cmd 不认 `\"`，值里有双引号就会把后面的 `&` 等字符露在引号外面；`call` 会把 `%` 再展开
    // 一遍、把引号里的 `^` 加倍。
    if cfg!(target_os = "windows")
        && plan
            .overrides
            .iter()
            .any(|value| value.contains(['"', '%', '^']))
    {
        return Err(format!(
            "「{}」的 Codex 配置里有 Windows 终端传不过去的字符（\" % ^），请先切换到这张卡再打开终端",
            provider.name
        ));
    }
    let catalog = match plan.catalog {
        Some(bytes) => {
            let path = std::env::temp_dir().join(format!(
                "cc_switch_codex_catalog_{}_{}.json",
                std::process::id(),
                chrono::Utc::now().timestamp_millis()
            ));
            std::fs::write(&path, bytes).map_err(|e| format!("写入临时模型目录失败: {e}"))?;
            Some(path)
        }
        None => None,
    };
    let result = codex_launch_command(
        &provider.id,
        &plan.overrides,
        catalog.as_deref(),
        user_args,
        &plan.env,
    )
    .and_then(|command| {
        launch_terminal_command(&command, cwd, None, proxy_env)
            .map_err(|e| format!("启动终端失败: {e}"))
    });
    if result.is_err() {
        if let Some(path) = &catalog {
            let _ = std::fs::remove_file(path);
        }
    }
    result
}

/// Grok Build 的「打开终端」（上游 89409412 的 grok_terminal_launch）：直接跑 `grok`，读的就是
/// live 的 `config.toml`，所以只能打开当前供应商。
///
/// Grok CLI 没有只对一个进程换配置的办法：没有 `-c` 之类的覆盖参数，`GROK_CONFIG_PATH`
/// 不生效（1.0.70 实测），`GROK_HOME` 会把会话、登录、技能一起换到别的目录。
/// `GROK_HOME` 定到 CC Switch 管的目录（设置里可以改），Grok 读的就是这里写的那份。
fn open_grok_terminal(
    state: &AppState,
    provider: &crate::provider::Provider,
    user_args: &[String],
    cwd: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    use crate::mode::current::{self, Purpose};
    let in_use = current::provider_for(state.db.as_ref(), &AppType::GrokBuild, Purpose::InUse)
        .map_err(|e| e.to_string())?;
    if in_use.as_deref() != Some(provider.id.as_str()) {
        return Err(crate::error::AppError::localized(
            "grokbuild.terminal.not_current",
            format!(
                "Grok Build 不能只对一个终端换供应商：请先切换到「{}」，再打开终端",
                provider.name
            ),
            format!(
                "Grok Build can't use a different provider in a single terminal. Switch to \"{}\" first, then open the terminal",
                provider.name
            ),
        )
        .to_string());
    }
    let grok_home = crate::grok_config::get_grok_config_dir()
        .to_string_lossy()
        .into_owned();
    let command = grok_launch_command(&provider.id, grok_home, user_args)?;
    launch_terminal_command(&command, cwd, None, proxy_env)
        .map_err(|e| format!("启动终端失败: {e}"))
}

/// `GROK_HOME` 经启动环境传入，再接用户参数。Windows 上 npm 装的是 grok.cmd：不加 `call`
/// 跑完不回到启动 .bat，后面的清理就不执行了。
fn grok_launch_command(
    provider_id: &str,
    grok_home: String,
    user_args: &[String],
) -> Result<String, String> {
    let program = if cfg!(target_os = "windows") {
        "call grok"
    } else {
        "grok"
    };
    env_launch_command(
        program,
        provider_id,
        user_args,
        &[("GROK_HOME", Some(grok_home))],
    )
}

/// 官方卡绑定的授权中心 GitHub 账号的 Token 和域名；没绑时为 `None`，跟着 Copilot CLI 自己的
/// 登录走。卡片从库里按应用与 ID 读出（不信任浏览器传来的配置），绑定的账号必须还在授权中心里。
async fn copilot_bound_account(
    state: &AppState,
    provider: &crate::provider::Provider,
) -> Result<Option<(String, String)>, String> {
    let Some(account_id) = crate::services::provider::copilot_direct::bound_account_id(provider)
    else {
        return Ok(None);
    };
    let credentials = state
        .copilot_auth_state
        .read()
        .await
        .github_credentials_for_account(&account_id)
        .await;
    match credentials {
        Some(credentials) => Ok(Some(credentials)),
        None => Err(crate::error::AppError::localized(
            "copilot.account.bound_missing",
            format!(
                "「{}」绑定的 GitHub 账号不在授权中心里：请先在授权中心添加它，或切换到其他账号的卡",
                provider.name
            ),
            format!(
                "The GitHub account bound to \"{}\" is not in the Auth Center. Add it there, or switch to another account's card.",
                provider.name
            ),
        )
        .to_string()),
    }
}

/// GitHub Copilot CLI 的「打开终端」（上游 copilot_terminal_launch 的 Web 版）：官方卡跑
/// `copilot`，卡上设了模型就加 `--model`；绑了授权中心账号时经 `COPILOT_GITHUB_TOKEN` 只给这
/// 一个进程（`env_launch_command` 写进 0600 的临时文件、读完即删，Windows 写进自删的启动
/// .bat），不进命令行参数、不写常驻文件。自带模型卡要先添加进 providers.json，启动时
/// `--model=<卡片 id>/<第一个模型>`；两种卡都清掉全部 `COPILOT_PROVIDER_*`（有它们 Copilot
/// 就不读 providers.json），自带模型卡另清 `COPILOT_MODEL`。
fn copilot_launch_command(
    provider: &crate::provider::Provider,
    account: Option<(String, String)>,
    user_args: &[String],
) -> Result<String, String> {
    let launch = crate::services::provider::copilot_direct::terminal_launch(provider)
        .map_err(|e| e.to_string())?;
    let mut env = launch.env;
    if !launch.byok {
        if let Some((token, domain)) = account {
            env.push(("COPILOT_GITHUB_TOKEN", Some(token)));
            env.push(("COPILOT_GH_HOST", Some(domain)));
        }
    }
    // npm 装的是 copilot.cmd，要 `call`；`call` 会把 `%` 再展开一遍、把引号里的 `^` 加倍，cmd
    // 也不认 `\"`，所以模型名里有这些字符时不在 Windows 上启动。
    // 模型名会拼进启动命令：控制字符（换行）在任何平台都拒绝，保存时已经校验过，这里兜底。
    if launch
        .model
        .as_deref()
        .is_some_and(|model| model.chars().any(char::is_control))
    {
        return Err(format!(
            "「{}」的模型名里有换行等控制字符，不能用来启动",
            provider.name
        ));
    }
    if cfg!(target_os = "windows")
        && launch
            .model
            .as_deref()
            .is_some_and(|model| model.contains(['"', '%', '^']))
    {
        return Err(format!(
            "「{}」的模型名里有 Windows 终端传不过去的字符（\" % ^）",
            provider.name
        ));
    }
    let mut args = Vec::new();
    if let Some(model) = launch.model {
        args.push(format!("--model={model}"));
    }
    // 只会是 copilot_config::REASONING_EFFORTS 里的小写单词（已校验）。
    if let Some(effort) = launch.reasoning_effort {
        args.push(format!("--reasoning-effort={effort}"));
    }
    args.extend(user_args.iter().cloned());
    let program = if cfg!(target_os = "windows") {
        "call copilot"
    } else {
        "copilot"
    };
    env_launch_command(program, &provider.id, &args, &env)
}

/// `-c` 参数：卡要覆盖的配置项，再接用户参数。
fn codex_args(overrides: &[String], user_args: &[String]) -> Vec<String> {
    let mut args = Vec::with_capacity(overrides.len() * 2 + user_args.len());
    for value in overrides {
        args.push("-c".to_string());
        args.push(value.clone());
    }
    args.extend(user_args.iter().cloned());
    args
}

/// macOS / Linux：`-c` 的值逐个加引号交给 shell，Codex 退出后删掉临时模型目录。
#[cfg(not(target_os = "windows"))]
fn codex_launch_command(
    provider_id: &str,
    overrides: &[String],
    catalog: Option<&Path>,
    user_args: &[String],
    env: &[(&'static str, Option<String>)],
) -> Result<String, String> {
    let mut overrides = overrides.to_vec();
    if let Some(path) = catalog {
        overrides.push(crate::services::provider::codex_terminal::catalog_override(
            &path.to_string_lossy(),
        ));
    }
    let mut command = env_launch_command(
        "codex",
        provider_id,
        &codex_args(&overrides, user_args),
        env,
    )?;
    if let Some(path) = catalog {
        command.push_str(&format!(
            "; rm -f {}",
            shell_single_quote(&path.to_string_lossy())
        ));
    }
    Ok(command)
}

/// Windows：npm 装的是 codex.cmd，不加 `call` 跑完不回到启动 .bat，后面删临时文件（含 Key 的
/// .bat 本身）的几行就不执行了。临时模型目录和启动 .bat 同在 %TEMP%，经 `%~dp0` 引用：目录由
/// cmd 运行时展开，不进 .bat 字节，非 ASCII 用户名下也不会乱码。
#[cfg(target_os = "windows")]
fn codex_launch_command(
    provider_id: &str,
    overrides: &[String],
    catalog: Option<&Path>,
    user_args: &[String],
    env: &[(&'static str, Option<String>)],
) -> Result<String, String> {
    const CATALOG_VAR: &str = "CC_SWITCH_CODEX_CATALOG";
    let mut command = env_launch_command(
        "call codex",
        provider_id,
        &codex_args(overrides, user_args),
        env,
    )?;
    if let Some(path) = catalog {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // 指针不经 env_launch_command 的转义：`%CC_SWITCH_CODEX_CATALOG%` 要留给 cmd 展开。
        let pointer = crate::services::provider::codex_terminal::catalog_override(&format!(
            "%{CATALOG_VAR}%"
        ));
        command = command.replacen(
            "call codex",
            &format!(
                "set \"{CATALOG_VAR}=%~dp0{}\"\r\ncall codex \"-c\" \"{pointer}\"",
                escape_windows_batch_value(&name)
            ),
            1,
        );
        command.push_str(&format!("\r\ndel \"%{CATALOG_VAR}%\" >nul 2>&1"));
    }
    Ok(command)
}

/// agy 的命令行参数与只给这个 agy 进程的环境变量。
type AgyTerminalArgs = (Vec<String>, Vec<(&'static str, Option<String>)>);

/// Antigravity CLI 的「打开终端」（上游 agy_terminal_launch 的 Web 版）：官方登录卡跑 `agy`，
/// 卡上设了模型就加 `--model`（只对这次会话生效），设置里覆盖了 agy 配置根目录时再加
/// `--gemini_dir=<覆盖根目录>`；Key 卡用它的私有 `--gemini_dir`，Key 和地址只经这一个 agy
/// 进程的环境传入，不进命令行。参数由 [`agy_terminal_args`] 生成。
fn run_agy_terminal(
    provider: &crate::provider::Provider,
    args: &[String],
    env: &[(&'static str, Option<String>)],
    cwd: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    let command = env_launch_command("agy", &provider.id, args, env)?;
    launch_terminal_command(&command, cwd, None, proxy_env)
        .map_err(|e| format!("启动终端失败: {e}"))
}

/// 「打开终端」用：先生成启动参数，再把 agy 的全局登录换成卡上绑定的账号。网关在用时
/// 前一步就报错，登录保持原样（上游 ac7425070）。`keep_login` 为真时不换登录。
async fn agy_args_with_login(
    accounts: &crate::services::agy_account::AgyAccountManager,
    provider: &crate::provider::Provider,
    user_args: &[String],
    keep_login: bool,
) -> Result<AgyTerminalArgs, String> {
    let launch = agy_terminal_args(provider, None, user_args)?;
    if !keep_login {
        crate::services::provider::agy_direct::switch_to_bound_account(accounts, provider)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(launch)
}

/// [`run_agy_terminal`] 的参数与环境变量。`conversation` 用来恢复 Key 卡的会话。
fn agy_terminal_args(
    provider: &crate::provider::Provider,
    conversation: Option<&str>,
    user_args: &[String],
) -> Result<AgyTerminalArgs, String> {
    let launch = crate::services::provider::agy_direct::terminal_launch(provider)
        .map_err(|e| e.to_string())?;
    // 只有 Key 卡有私有目录（官方卡的 `--gemini_dir` 可能是覆盖根目录）；卡上已经没有 Key
    // 时私有目录对不上，不退回官方登录。
    if conversation.is_some() && !launch.key_mode {
        return Err(format!(
            "「{}」已不再带 API Key，无法恢复它在私有目录里的会话",
            provider.name
        ));
    }
    let mut args = Vec::new();
    if let Some(dir) = &launch.gemini_dir {
        args.push(format!("--gemini_dir={}", dir.to_string_lossy()));
    }
    if let Some(model) = &launch.model {
        args.push(format!("--model={model}"));
    }
    if let Some(conversation) = conversation {
        args.push(format!("--conversation={conversation}"));
    }
    args.extend(user_args.iter().cloned());
    Ok((args, launch.env))
}

/// 恢复 Antigravity 第三方 Key 模式的会话：和「打开终端」同样带私有目录、Key 和全局代理，
/// 再接上 `--conversation`。
pub(crate) fn open_agy_resume_terminal(
    provider: &crate::provider::Provider,
    conversation: &str,
    cwd: Option<String>,
) -> Result<(), String> {
    let cwd = resolve_launch_cwd(cwd)?;
    let proxy_env = terminal_proxy_env(
        &AppType::Agy,
        card_env_keys(provider),
        crate::proxy::http_client::get_current_proxy_url().as_deref(),
    );
    let (args, env) = agy_terminal_args(provider, Some(conversation), &[])?;
    run_agy_terminal(provider, &args, &env, cwd.as_deref(), &proxy_env)
}

/// 把设置里的全局代理交给终端里启动的这一个客户端（上游 7c3d3f81 的 `add_global_proxy_env`，
/// #10119）。
///
/// 全局代理只作用于 CC Switch 进程内的请求；终端里的 CLI 只认 `HTTPS_PROXY` 这类变量、
/// 不读系统代理，服务端的环境里没设时会直连出去。
/// - 卡片自己配了代理（任一代理变量，不分大小写；在卡片 `env` 里）就整组不加，免得大小写
///   两套变量指向不同代理；卡片设了 NO_PROXY 也以卡片为准。
/// - agy（Go）也传 SOCKS5，不补 NO_PROXY：Go 本来就不代理 localhost 和回环地址。
/// - 其余客户端只传 http(s)：Node 写的 CLI 不支持 SOCKS，传了反而整个连不上；
///   NO_PROXY 设成本机地址，连本地路由的请求不绕进代理。
fn terminal_proxy_env<'a>(
    app_type: &AppType,
    card_env: impl IntoIterator<Item = &'a str>,
    proxy_url: Option<&str>,
) -> Vec<(&'static str, String)> {
    let Some(url) = proxy_url else {
        return Vec::new();
    };
    let card_keys: Vec<&str> = card_env.into_iter().collect();
    let card_has = |key: &str| card_keys.iter().any(|name| name.eq_ignore_ascii_case(key));
    if ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"]
        .iter()
        .any(|key| card_has(key))
    {
        return Vec::new();
    }
    let go_client = *app_type == AppType::Agy;
    crate::services::claude_account::login::global_proxy_env(url, go_client, |_| go_client)
        .into_iter()
        .filter(|(key, _)| !card_has(key))
        .collect()
}

/// 卡片配置里 `env` 的变量名（Claude 等应用的环境变量写在这里）。
fn card_env_keys(provider: &crate::provider::Provider) -> impl Iterator<Item = &str> {
    provider
        .settings_config
        .get("env")
        .and_then(|env| env.as_object())
        .into_iter()
        .flat_map(|env| env.keys().map(String::as_str))
}

/// 会话恢复、CodeBuddy / Hermes 登录这类经 [`launch_terminal_command_internal`] 跑的命令也带上
/// 全局代理（上游 54d0faae 的 `with_resume_proxy` / `launch_terminal_running`）：agy（Go）也传
/// SOCKS5，其余只传 http(s) 并让本机地址直连。Web 的命令写在只有本人可读的启动脚本里、
/// 不回显到终端，带账号密码的代理也照样传（上游是拼在显示出来的命令前面，所以跳过）。
fn command_proxy_env(command: &str, proxy_url: Option<&str>) -> Vec<(&'static str, String)> {
    let Some(url) = proxy_url else {
        return Vec::new();
    };
    let go_client = command.trim_start().starts_with("agy ");
    crate::services::claude_account::login::global_proxy_env(url, go_client, |_| go_client)
}

/// macOS / Linux：经用户自己的 shell 跑（读到用户的 PATH，也能展开 alias，见 `user_shell`）。
/// 环境变量的值写进只有本人可读的临时文件，命令里先读入再删掉，不出现在命令行里。
#[cfg(not(target_os = "windows"))]
fn env_launch_command(
    program: &str,
    provider_id: &str,
    args: &[String],
    env: &[(&'static str, Option<String>)],
) -> Result<String, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let content = super::user_shell::launch_env_file(env);
    let mut env_path = None;
    if !content.is_empty() {
        let safe_id: String = provider_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(32)
            .collect();
        // 同一毫秒里的两次启动（同一张卡连点、并行的用例）靠进程内序号区分，否则
        // `create_new` 会因文件已存在而失败。
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let env_file = std::env::temp_dir().join(format!(
            "cc_switch_{program}_env_{safe_id}_{}_{}_{}.sh",
            std::process::id(),
            chrono::Utc::now().timestamp_millis(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&env_file)
            .map_err(|e| format!("写入 {program} 环境文件失败: {e}"))?;
        file.write_all(content.as_bytes())
            .map_err(|e| format!("写入 {program} 环境文件失败: {e}"))?;
        env_path = Some(env_file);
    }
    Ok(super::user_shell::launcher_line(
        program,
        args,
        env,
        env_path.as_deref(),
    ))
}

/// Windows：环境变量用 `set` 写进 %TEMP% 下的启动批处理（运行后自删），只作用于这个终端。
#[cfg(target_os = "windows")]
fn env_launch_command(
    program: &str,
    _provider_id: &str,
    args: &[String],
    env: &[(&'static str, Option<String>)],
) -> Result<String, String> {
    let batch_value = |value: &str| -> Result<String, String> {
        if value.contains('"') || value.contains('\r') || value.contains('\n') {
            return Err(format!("{program} 启动参数不能包含引号或换行"));
        }
        Ok(value.replace('%', "%%"))
    };
    let mut lines = Vec::new();
    for (key, value) in env {
        match value {
            Some(value) => lines.push(format!("set \"{key}={}\"", batch_value(value)?)),
            None => lines.push(format!("set \"{key}=\"")),
        }
    }
    let mut command = String::from(program);
    for arg in args {
        command.push_str(&format!(" \"{}\"", batch_value(arg)?));
    }
    lines.push(command);
    Ok(lines.join("\r\n"))
}

/// Claude 官方卡绑了账号：`CLAUDE_CONFIG_DIR` 放在启动环境里（不用 `--settings`）。
/// 变量在进程启动前就设好，Claude Code 一开始预取钥匙串读的就是这个账号的条目
/// （写在 settings 里的话 macOS 上前 30 秒会用默认登录的令牌）。会把它指向别处的变量一并清掉；
/// `None` 是账号正在默认槽位里，去掉 `CLAUDE_CONFIG_DIR` 用默认目录。
fn claude_account_launch_command(
    provider_id: &str,
    config_dir: Option<std::path::PathBuf>,
    user_args: &[String],
) -> Result<String, String> {
    let mut env: Vec<(&'static str, Option<String>)> =
        crate::services::claude_account::login::CLAUDE_ACCOUNT_UNSET
            .iter()
            .map(|name| (*name, None))
            .collect();
    env.push((
        "CLAUDE_CONFIG_DIR",
        config_dir.map(|dir| dir.to_string_lossy().into_owned()),
    ));
    env_launch_command("claude", provider_id, user_args, &env)
}

pub(crate) fn launch_terminal_command_internal(
    command: String,
    cwd: Option<String>,
    custom_config: Option<String>,
) -> Result<bool, String> {
    let launch_command = sanitize_terminal_command(command)?;
    let launch_cwd = resolve_launch_cwd(cwd)?;
    let proxy_env = command_proxy_env(
        &launch_command,
        crate::proxy::http_client::get_current_proxy_url().as_deref(),
    );

    launch_terminal_command(
        &launch_command,
        launch_cwd.as_deref(),
        custom_config.as_deref(),
        &proxy_env,
    )
    .map_err(|e| format!("启动终端失败: {e}"))?;

    Ok(true)
}

/// 在服务端首选终端里跑一条可信命令（agy 登录），命令退出后把退出码写进 `exit_file`，
/// 「添加账号」的轮询看到就立刻结束，不用干等超时（上游 9d6692b1 的
/// `launch_terminal_running_with_exit_file`）。只有 agy 登录在用，Windows 下 agy 不经脚本启动
/// （见 `terminal_program::launch_terminal_command_with_exit_file`），所以只在非 Windows 编译
/// （上游 3261fecd）。
///
/// **Security**：`command` 会被原样拼进 shell 脚本，调用方必须保证它是可信字符串。
#[cfg(not(target_os = "windows"))]
pub(crate) fn launch_terminal_running_with_exit_file(
    command: String,
    exit_file: Option<&Path>,
) -> Result<(), String> {
    let launch_command = sanitize_terminal_command(command)?;

    #[cfg(target_os = "macos")]
    let result = launch_macos_command_terminal(&launch_command, None, exit_file, &[]);

    #[cfg(target_os = "linux")]
    let result = launch_linux_command_terminal(&launch_command, None, exit_file, &[]);

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let result = {
        let _ = (&launch_command, exit_file);
        Err("不支持的操作系统".to_string())
    };

    result.map_err(|e| format!("启动终端失败: {e}"))
}

fn extract_env_vars_from_config(
    config: &serde_json::Value,
    app_type: &AppType,
) -> Vec<(String, String)> {
    let mut env_vars = Vec::new();

    let Some(obj) = config.as_object() else {
        return env_vars;
    };

    if let Some(env) = obj.get("env").and_then(|value| value.as_object()) {
        for (key, value) in env {
            if let Some(str_val) = value.as_str() {
                env_vars.push((key.clone(), str_val.to_string()));
            }
        }

        let base_url_key = match app_type {
            AppType::Claude => Some("ANTHROPIC_BASE_URL"),
            AppType::Gemini => Some("GOOGLE_GEMINI_BASE_URL"),
            _ => None,
        };

        if let Some(key) = base_url_key {
            if let Some(url_str) = env.get(key).and_then(|value| value.as_str()) {
                env_vars.push((key.to_string(), url_str.to_string()));
            }
        }
    }

    if *app_type == AppType::Codex {
        if let Some(auth) = obj.get("auth").and_then(|value| value.as_str()) {
            env_vars.push(("OPENAI_API_KEY".to_string(), auth.to_string()));
        }
    }

    if *app_type == AppType::Gemini {
        if let Some(api_key) = obj.get("api_key").and_then(|value| value.as_str()) {
            env_vars.push(("GEMINI_API_KEY".to_string(), api_key.to_string()));
        }
    }

    env_vars
}

fn resolve_launch_cwd(cwd: Option<String>) -> Result<Option<PathBuf>, String> {
    let Some(raw_path) = cwd.filter(|value| !value.trim().is_empty()) else {
        return Ok(None);
    };

    if raw_path.contains('\n') || raw_path.contains('\r') {
        return Err("目录路径包含非法换行符".to_string());
    }

    let path = Path::new(&raw_path);
    if !path.exists() {
        return Err(format!("目录不存在: {raw_path}"));
    }

    let resolved = std::fs::canonicalize(path).map_err(|e| format!("解析目录失败: {e}"))?;
    if !resolved.is_dir() {
        return Err(format!("选择的路径不是文件夹: {}", resolved.display()));
    }

    #[cfg(target_os = "windows")]
    let resolved = {
        let raw = resolved.to_string_lossy();
        if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{unc}"))
        } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            PathBuf::from(stripped)
        } else {
            resolved
        }
    };

    Ok(Some(resolved))
}

fn sanitize_terminal_command(command: String) -> Result<String, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("命令不能为空".to_string());
    }

    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err("命令包含非法换行符".to_string());
    }

    Ok(trimmed.to_string())
}

/// `proxy_env`：设置里的全局代理，只给这一次启动（Unix 在启动脚本里 export、换成交互 shell
/// 前 unset；Windows 在启动 .bat 里 `set`）。agy 登录自己把代理拼进命令，不经这里。
fn launch_terminal_command(
    command: &str,
    cwd: Option<&Path>,
    _custom_config: Option<&str>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        launch_macos_command_terminal(command, cwd, None, proxy_env)?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        launch_linux_command_terminal(command, cwd, None, proxy_env)?;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        launch_windows_command_terminal(command, cwd, proxy_env)?;
        return Ok(());
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (command, cwd, proxy_env);
        Err("不支持的操作系统".to_string())
    }
}

fn launch_terminal_with_env(
    env_vars: Vec<(String, String)>,
    provider_id: &str,
    provider_name: &str,
    drops: &crate::services::provider::SwitchDrops,
    user_args: &[String],
    cwd: Option<&Path>,
) -> Result<(), String> {
    let config_file = unique_temp_path(&format!("claude_{}", ascii_file_stem(provider_id)), "json");

    write_claude_config(&config_file, &env_vars, provider_name, drops)?;

    #[cfg(target_os = "macos")]
    {
        launch_macos_terminal(&config_file, user_args, cwd)?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        launch_linux_terminal(&config_file, user_args, cwd)?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        // .bat 用 %~dp0 引用配置文件，两者须在同一目录（`unique_temp_path` 也用 temp_dir）
        launch_windows_terminal(&std::env::temp_dir(), &config_file, user_args, cwd)?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    Err("不支持的操作系统".to_string())
}

/// 写入 claude 配置文件。
///
/// 这个文件叠在用户级 `settings.json` 上：`env` 按键合并、顶层按键覆盖。所以：
/// - `modelPicker` 一定要写：它按层级整个胜出，不写的话路由 / 聚合模式的菜单会漏进这个
///   终端，选了就把别家的模型发给这张卡；
/// - 切换会清掉、卡上又没有的键（`drops`）写成空值挡住：Claude Code 把空串当没设（代理的
///   占位凭据不再随请求发出，没配的档位回到内置模型）。
fn write_claude_config(
    config_file: &Path,
    env_vars: &[(String, String)],
    provider_name: &str,
    drops: &crate::services::provider::SwitchDrops,
) -> Result<(), String> {
    use serde_json::Value;
    let mut config_obj = serde_json::Map::new();
    let mut env_obj = serde_json::Map::new();

    for (key, value) in env_vars {
        env_obj.insert(key.clone(), Value::String(value.clone()));
    }

    let model_picker = crate::live::project::claude::terminal_model_picker(&env_obj, provider_name);
    for key in drops.env.keys() {
        env_obj
            .entry(key.clone())
            .or_insert_with(|| Value::String(String::new()));
    }
    for (key, value) in &drops.top {
        let empty = match value {
            Value::String(_) => Value::String(String::new()),
            Value::Object(_) => Value::Object(serde_json::Map::new()),
            Value::Array(_) => Value::Array(Vec::new()),
            _ => continue,
        };
        config_obj.insert(key.clone(), empty);
    }
    config_obj.insert("env".to_string(), Value::Object(env_obj));
    config_obj.insert("modelPicker".to_string(), model_picker);

    let config_json =
        serde_json::to_string_pretty(&config_obj).map_err(|e| format!("序列化配置失败: {e}"))?;

    std::fs::write(config_file, config_json).map_err(|e| format!("写入配置文件失败: {e}"))
}

/// 临时文件名里只留 ASCII 字母、数字、`-`、`_`：Windows 上文件名写进 .bat，cmd 按控制台
/// 代码页解码，供应商 id 含中文时会乱码，`claude --settings` 报找不到文件（#10156）。
/// 名字只为好认，唯一性由 [`unique_temp_path`] 的进程号、时间和序号保证。
fn ascii_file_stem(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(48)
        .collect()
}

/// 同一进程里连开几个终端也不会撞名（上游 `unique_temp_path`）。
fn unique_temp_path(stem: &str, ext: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!(
        "{stem}_{}_{nanos:x}{}.{ext}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ))
}

/// 启动脚本内容：切到目录、跑命令；`exit_file` 给了时把命令的退出码原子地写进去（先写
/// `.tmp` 再 `mv`，轮询方不会读到半截），再换成一个干净的 bash 留住窗口。`exec` 不触发 EXIT
/// trap，所以 `exec` 前先删掉脚本自己。`proxy_env`（全局代理）在命令前 export、换成交互
/// shell 前 unset：只给这一次启动（上游 54d0faae 的 `proxy_env`）。
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn build_shell_launcher_script(
    script_file: &Path,
    command: &str,
    cwd: Option<&Path>,
    exit_file: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> String {
    let script_q = shell_single_quote(&script_file.to_string_lossy());
    let cd_command = build_shell_cd_command(cwd);
    let proxy_exports: String = proxy_env
        .iter()
        .map(|(name, value)| format!("export {name}={}\n", shell_single_quote(value)))
        .collect();
    let proxy_unset = if proxy_env.is_empty() {
        String::new()
    } else {
        let names: Vec<&str> = proxy_env.iter().map(|(name, _)| *name).collect();
        format!("unset {}\n", names.join(" "))
    };
    let exit_record = exit_file
        .map(|path| {
            let exit_q = shell_single_quote(&path.to_string_lossy());
            let tmp_q = shell_single_quote(&format!("{}.tmp", path.to_string_lossy()));
            format!(
                "_cc_switch_rc=$?\nprintf '%s\\n' \"$_cc_switch_rc\" > {tmp_q} && mv -f {tmp_q} {exit_q} || rm -f -- {tmp_q}\n"
            )
        })
        .unwrap_or_default();
    format!(
        "#!/bin/bash\ntrap {cleanup} EXIT\n{cd_command}{proxy_exports}{command}\n{exit_record}rm -f -- {script_q}\n{proxy_unset}exec bash --norc --noprofile\n",
        cleanup = shell_single_quote(&format!("rm -f -- {script_q}")),
    )
}

/// 写只有本人能读、写、执行的启动脚本（0700，上游 9d6692b1）：agy 登录命令、全局代理里可能
/// 带代理的账号密码，Linux 的 `/tmp` 别的用户也能列出和读取。路径由 [`unique_temp_path`] 生成，
/// `create_new` 不会跟随别人预先放好的文件。
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn write_shell_launcher_script(
    script_file: &Path,
    command: &str,
    cwd: Option<&Path>,
    exit_file: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let script_content =
        build_shell_launcher_script(script_file, command, cwd, exit_file, proxy_env);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(script_file)
        .map_err(|e| format!("写入启动脚本失败: {e}"))?;
    file.write_all(script_content.as_bytes())
        .map_err(|e| format!("写入启动脚本失败: {e}"))
}

#[cfg(target_os = "macos")]
fn launch_macos_command_terminal(
    command: &str,
    cwd: Option<&Path>,
    exit_file: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    let preferred = crate::settings::get_preferred_terminal();
    let terminal = preferred.as_deref().unwrap_or("terminal");

    let script_file = unique_temp_path("cc_switch_session_launcher", "sh");
    write_shell_launcher_script(&script_file, command, cwd, exit_file, proxy_env)?;

    let result = match terminal {
        "iterm2" => launch_macos_iterm2(&script_file),
        "alacritty" => launch_macos_open_app("Alacritty", &script_file, true),
        "kitty" => launch_macos_open_app("kitty", &script_file, false),
        "ghostty" => launch_macos_open_app("Ghostty", &script_file, true),
        "otty" => launch_macos_otty(&script_file),
        "oxideterm" => launch_macos_oxideterm(&script_file),
        "wezterm" => launch_macos_open_app("WezTerm", &script_file, true),
        "kaku" => launch_macos_open_app("Kaku", &script_file, true),
        _ => launch_macos_terminal_app(&script_file),
    };

    let final_result = if result.is_err() && terminal != "terminal" {
        log::warn!(
            "首选终端 {} 启动失败，回退到 Terminal.app: {:?}",
            terminal,
            result.as_ref().err()
        );
        launch_macos_terminal_app(&script_file)
    } else {
        result
    };
    if final_result.is_err() {
        let _ = std::fs::remove_file(&script_file);
    }
    final_result
}

/// Linux 终端候选：首选终端在前（未知终端用 `-e`），其余按默认顺序兜底；
/// 末尾是发行版的系统终端启动器 `x-terminal-emulator` 与 `xdg-terminal-exec`。
///
/// 每项后面跟的是“其余参数整段当 argv 执行”的标志：调用方在后面接 `bash <脚本>`。
/// xfce4-terminal 的 `-e` 只吃一个字符串，`-e bash <脚本>` 会丢掉脚本路径，要用 `-x`（#3907）。
#[cfg(target_os = "linux")]
fn linux_terminal_candidates(preferred: Option<&str>) -> Vec<(String, Vec<&'static str>)> {
    let default_terminals = [
        ("gnome-terminal", vec!["--"]),
        ("konsole", vec!["-e"]),
        ("xfce4-terminal", vec!["-x"]),
        ("mate-terminal", vec!["--"]),
        ("lxterminal", vec!["-e"]),
        ("alacritty", vec!["-e"]),
        ("kitty", vec!["-e"]),
        ("ghostty", vec!["-e"]),
        // Fedora 41+ / Ubuntu 25.10+ 的默认终端（#2589）
        ("ptyxis", vec!["--"]),
        // GNOME Console
        ("kgx", vec!["--"]),
        ("terminator", vec!["-x"]),
        ("wezterm", vec!["start", "--"]),
        // foot 把位置参数直接当命令
        ("foot", vec![]),
        ("x-terminal-emulator", vec!["-e"]),
        ("xdg-terminal-exec", vec!["--"]),
    ];

    if let Some(preferred) = preferred {
        let pref_args = default_terminals
            .iter()
            .find(|(name, _)| *name == preferred)
            .map(|(_, args)| args.to_vec())
            .unwrap_or_else(|| vec!["-e"]);

        let mut list = vec![(preferred.to_string(), pref_args)];
        for (name, args) in &default_terminals {
            if *name != preferred {
                list.push(((*name).to_string(), args.to_vec()));
            }
        }
        list
    } else {
        default_terminals
            .iter()
            .map(|(name, args)| ((*name).to_string(), args.to_vec()))
            .collect()
    }
}

#[cfg(target_os = "linux")]
fn launch_linux_command_terminal(
    command: &str,
    cwd: Option<&Path>,
    exit_file: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    use std::process::Command;

    let preferred = crate::settings::get_preferred_terminal();

    let script_file = unique_temp_path("cc_switch_session_launcher", "sh");
    write_shell_launcher_script(&script_file, command, cwd, exit_file, proxy_env)?;

    let terminals_to_try = linux_terminal_candidates(preferred.as_deref());

    let mut last_error = String::from("未找到可用的终端");

    for (terminal, args) in terminals_to_try {
        let terminal_exists = Path::new(&format!("/usr/bin/{terminal}")).exists()
            || Path::new(&format!("/bin/{terminal}")).exists()
            || Path::new(&format!("/usr/local/bin/{terminal}")).exists()
            || which_command(&terminal);

        if !terminal_exists {
            continue;
        }

        match Command::new(&terminal)
            .args(args)
            .arg("bash")
            .arg(script_file.to_string_lossy().as_ref())
            .spawn()
        {
            Ok(_) => return Ok(()),
            Err(error) => {
                last_error = format!("执行 {terminal} 失败: {error}");
            }
        }
    }

    let _ = std::fs::remove_file(&script_file);
    Err(last_error)
}

/// PowerShell 里执行一个脚本文件。单引号字符串里的 `'` 要写成 `''`：用户目录带撇号
/// （如 `C:\Users\O'Neil`）时 %TEMP% 路径也带。
#[cfg(any(target_os = "windows", test))]
fn powershell_call_command(script: &str) -> String {
    format!("& '{}'", script.replace('\'', "''"))
}

/// 会话恢复命令按 PowerShell 语法生成。工作目录和非 ASCII 参数不经过批处理转义。
#[cfg(target_os = "windows")]
fn windows_session_powershell_command(
    program: &str,
    command_line: &str,
    cwd: Option<&Path>,
) -> Vec<String> {
    use base64::Engine;
    let prefix = cwd
        .map(|path| {
            format!(
                "Set-Location -LiteralPath {}; if (-not $?) {{ exit 1 }}; ",
                crate::session_manager::providers::utils::shell_escape(&path.to_string_lossy())
            )
        })
        .unwrap_or_default();
    let script = format!("{prefix}{command_line}");
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    [
        program,
        "-NoExit",
        "-ExecutionPolicy",
        "RemoteSigned",
        "-EncodedCommand",
        &encoded,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Launch a session through PowerShell so Unicode paths and provider assignments share one syntax.
#[cfg(target_os = "windows")]
pub(super) fn launch_windows_session_command(
    command: String,
    cwd: Option<String>,
) -> Result<(), String> {
    let command_line = sanitize_terminal_command(command)?;
    let cwd = resolve_launch_cwd(cwd)?;
    let preferred = crate::settings::get_preferred_terminal();
    let terminal = preferred.as_deref().unwrap_or("cmd");
    // 代理（可能含凭证）只通过环境变量交给终端，不能放在进程参数或命令历史里。
    let proxy = command_proxy_env(
        &command_line,
        crate::proxy::http_client::get_current_proxy_url().as_deref(),
    );
    let env: Vec<_> = proxy.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let program = windows_powershell_program(&effective_path_string());
    let command = windows_session_powershell_command(program, &command_line, cwd.as_deref());
    let args: Vec<&str> = command.iter().map(String::as_str).collect();
    launch_preferred_windows_terminal(terminal, |target| match target {
        "wt" => run_windows_start_command_with_env(
            &[&["wt"], args.as_slice()].concat(),
            "Windows Terminal",
            &env,
        ),
        "powershell" => run_windows_start_command_with_env(&args, "PowerShell", &env),
        _ => run_windows_start_command_with_env(&["cmd", "/K", &args.join(" ")], "cmd", &env),
    })
}

#[cfg(target_os = "windows")]
fn launch_preferred_windows_terminal(
    terminal: &str,
    mut launch: impl FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let terminal = match terminal {
        "wt" | "powershell" => terminal,
        _ => "cmd",
    };
    match launch(terminal) {
        Err(error) if terminal != "cmd" => {
            log::warn!("首选终端 {terminal} 启动失败，回退到 cmd: {error}");
            launch("cmd")
        }
        result => result,
    }
}

#[cfg(target_os = "windows")]
fn launch_windows_command_terminal(
    command: &str,
    cwd: Option<&Path>,
    proxy_env: &[(&'static str, String)],
) -> Result<(), String> {
    let preferred = crate::settings::get_preferred_terminal();
    let terminal = preferred.as_deref().unwrap_or("cmd");

    let temp_dir = std::env::temp_dir();
    let bat_file = temp_dir.join(format!(
        "cc_switch_session_launcher_{}.bat",
        std::process::id()
    ));
    let (cwd_command, cwd_env) = build_windows_cwd_command(cwd);
    let launch_env: Vec<(&str, &str)> = cwd_env
        .as_deref()
        .map(|value| (WINDOWS_CWD_ENV, value))
        .into_iter()
        .collect();
    let content = format!(
        "@echo off\r\n{cwd_command}{proxy}{command}\r\ndel \"%~f0\" >nul 2>&1\r\n",
        cwd_command = cwd_command,
        proxy = windows_proxy_set_lines(proxy_env),
        command = command,
    );

    std::fs::write(&bat_file, &content).map_err(|e| format!("写入批处理文件失败: {e}"))?;

    let bat_path = bat_file.to_string_lossy();
    let ps_cmd = powershell_call_command(&bat_path);

    let result = match terminal {
        "powershell" => run_windows_start_command_with_env(
            &[
                windows_powershell_program(&effective_path_string()),
                "-NoExit",
                "-Command",
                &ps_cmd,
            ],
            "PowerShell",
            &launch_env,
        ),
        "wt" => run_windows_start_command_with_env(
            &["wt", "cmd", "/K", &bat_path],
            "Windows Terminal",
            &launch_env,
        ),
        _ => run_windows_start_command_with_env(&["cmd", "/K", &bat_path], "cmd", &launch_env),
    };

    if result.is_err() && terminal != "cmd" {
        log::warn!(
            "首选终端 {} 启动失败，回退到 cmd: {:?}",
            terminal,
            result.as_ref().err()
        );
        return run_windows_start_command_with_env(&["cmd", "/K", &bat_path], "cmd", &launch_env);
    }

    result
}

#[cfg(target_os = "macos")]
fn launch_macos_terminal(
    config_file: &Path,
    user_args: &[String],
    cwd: Option<&Path>,
) -> Result<(), String> {
    let preferred = crate::settings::get_preferred_terminal();
    let terminal = preferred.as_deref().unwrap_or("terminal");

    let temp_dir = std::env::temp_dir();
    let script_file = temp_dir.join(format!("cc_switch_launcher_{}.sh", std::process::id()));
    write_claude_launcher_script(&script_file, config_file, user_args, cwd)?;

    let result = match terminal {
        "iterm2" => launch_macos_iterm2(&script_file),
        "alacritty" => launch_macos_open_app("Alacritty", &script_file, true),
        "kitty" => launch_macos_open_app("kitty", &script_file, false),
        "ghostty" => launch_macos_open_app("Ghostty", &script_file, true),
        "otty" => launch_macos_otty(&script_file),
        "oxideterm" => launch_macos_oxideterm(&script_file),
        "wezterm" => launch_macos_open_app("WezTerm", &script_file, true),
        "kaku" => launch_macos_open_app("Kaku", &script_file, true),
        _ => launch_macos_terminal_app(&script_file),
    };

    if result.is_err() && terminal != "terminal" {
        log::warn!(
            "首选终端 {} 启动失败，回退到 Terminal.app: {:?}",
            terminal,
            result.as_ref().err()
        );
        return launch_macos_terminal_app(&script_file);
    }

    result
}

#[cfg(target_os = "macos")]
fn launch_macos_terminal_app(script_file: &Path) -> Result<(), String> {
    use std::process::Command;

    let applescript = format!(
        r#"tell application "Terminal"
    activate
    do script "bash '{}'"
end tell"#,
        script_file.display()
    );

    let output = Command::new("osascript")
        .arg("-e")
        .arg(&applescript)
        .output()
        .map_err(|e| format!("执行 osascript 失败: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Terminal.app 执行失败 (exit code: {:?}): {}",
            output.status.code(),
            stderr
        ));
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn launch_linux_terminal(
    config_file: &Path,
    user_args: &[String],
    cwd: Option<&Path>,
) -> Result<(), String> {
    use std::process::Command;

    let preferred = crate::settings::get_preferred_terminal();

    let temp_dir = std::env::temp_dir();
    let script_file = temp_dir.join(format!("cc_switch_launcher_{}.sh", std::process::id()));
    write_claude_launcher_script(&script_file, config_file, user_args, cwd)?;

    let terminals_to_try = linux_terminal_candidates(preferred.as_deref());

    let mut last_error = String::from("未找到可用的终端");

    for (terminal, args) in terminals_to_try {
        let terminal_exists = Path::new(&format!("/usr/bin/{terminal}")).exists()
            || Path::new(&format!("/bin/{terminal}")).exists()
            || Path::new(&format!("/usr/local/bin/{terminal}")).exists()
            || which_command(&terminal);

        if !terminal_exists {
            continue;
        }

        match Command::new(&terminal)
            .args(args)
            .arg("bash")
            .arg(script_file.to_string_lossy().as_ref())
            .spawn()
        {
            Ok(_) => return Ok(()),
            Err(error) => {
                last_error = format!("执行 {terminal} 失败: {error}");
            }
        }
    }

    let _ = std::fs::remove_file(&script_file);
    let _ = std::fs::remove_file(config_file);
    Err(last_error)
}

/// 在 PATH 里查命令，不调用外部 `which`（Arch 的 base 默认不带）
#[cfg(target_os = "linux")]
fn which_command(cmd: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| command_in_path(cmd, &path))
}

#[cfg(target_os = "linux")]
fn command_in_path(cmd: &str, path: &std::ffi::OsStr) -> bool {
    std::env::split_paths(path).any(|dir| is_executable_file(&dir.join(cmd)))
}

#[cfg(target_os = "windows")]
fn launch_windows_terminal(
    temp_dir: &Path,
    config_file: &Path,
    user_args: &[String],
    cwd: Option<&Path>,
) -> Result<(), String> {
    let preferred = crate::settings::get_preferred_terminal();
    let terminal = preferred.as_deref().unwrap_or("cmd");

    let bat_file = temp_dir.join(format!("cc_switch_claude_{}.bat", std::process::id()));
    // 配置文件和 .bat 同在 temp_dir（%TEMP% 含用户名），用 %~dp0 引用：目录由 cmd
    // 运行时展开，不进 .bat 字节，非 ASCII 用户名下也不会乱码（#8034）。
    let config_name = config_file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let config_path_for_batch = format!("%~dp0{}", escape_windows_batch_value(&config_name));
    let (cwd_command, cwd_env) = build_windows_cwd_command(cwd);
    let launch_env: Vec<(&str, &str)> = cwd_env
        .as_deref()
        .map(|value| (WINDOWS_CWD_ENV, value))
        .into_iter()
        .collect();

    let content = format!(
        "@echo off\r\n{cwd_command}echo Using provider-specific claude config:\r\necho \"{config_path}\"\r\nclaude --settings \"{config_path}\"{user_args}\r\ndel \"{config_path}\" >nul 2>&1\r\ndel \"%~f0\" >nul 2>&1\r\n",
        cwd_command = cwd_command,
        config_path = config_path_for_batch,
        user_args = user_args
            .iter()
            .map(|arg| format!(" \"{arg}\""))
            .collect::<String>(),
    );

    std::fs::write(&bat_file, &content).map_err(|e| format!("写入批处理文件失败: {e}"))?;

    let bat_path = bat_file.to_string_lossy();
    let ps_cmd = powershell_call_command(&bat_path);

    let result = match terminal {
        "powershell" => run_windows_start_command_with_env(
            &[
                windows_powershell_program(&effective_path_string()),
                "-NoExit",
                "-Command",
                &ps_cmd,
            ],
            "PowerShell",
            &launch_env,
        ),
        "wt" => run_windows_start_command_with_env(
            &["wt", "cmd", "/K", &bat_path],
            "Windows Terminal",
            &launch_env,
        ),
        _ => run_windows_start_command_with_env(&["cmd", "/K", &bat_path], "cmd", &launch_env),
    };

    if result.is_err() && terminal != "cmd" {
        log::warn!(
            "首选终端 {} 启动失败，回退到 cmd: {:?}",
            terminal,
            result.as_ref().err()
        );
        return run_windows_start_command_with_env(&["cmd", "/K", &bat_path], "cmd", &launch_env);
    }

    result
}

#[cfg(target_os = "macos")]
fn launch_macos_iterm2(script_file: &Path) -> Result<(), String> {
    use std::process::Command;

    let applescript = format!(
        r#"tell application "iTerm"
    activate
    tell current window
        create tab with default profile
        tell current session
            write text "bash '{}'"
        end tell
    end tell
end tell"#,
        script_file.display()
    );

    let output = Command::new("osascript")
        .arg("-e")
        .arg(&applescript)
        .output()
        .map_err(|e| format!("执行 osascript 失败: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "iTerm2 执行失败 (exit code: {:?}): {}",
            output.status.code(),
            stderr
        ));
    }

    Ok(())
}

/// macOS: Otty。优先在现有窗口新建 Tab，失败再新建窗口（上游 bd15ea11）。
#[cfg(target_os = "macos")]
fn launch_macos_otty(script_file: &Path) -> Result<(), String> {
    use std::process::Command;

    let otty_cli = find_macos_otty_cli().ok_or_else(|| {
        "未找到 Otty CLI。请将 Otty 安装到 /Applications 或 ~/Applications。".to_string()
    })?;

    let command = build_macos_dash_c_command(script_file);
    let tab_result = Command::new(&otty_cli)
        .args(["tab", "new", "--window", "0", "--command", &command])
        .output()
        .map_err(|e| format!("启动 Otty CLI 失败: {e}"))?;

    if tab_result.status.success() {
        return Ok(());
    }

    log::debug!(
        "Otty 新建 Tab 失败，改为新建窗口: {}",
        decode_command_output(&tab_result.stderr)
    );

    let window_result = Command::new(&otty_cli)
        .args(["open", "--command", &command])
        .output()
        .map_err(|e| format!("启动 Otty CLI 失败: {e}"))?;

    if window_result.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Otty 新建窗口失败 (exit code: {:?}): {}",
            window_result.status.code(),
            decode_command_output(&window_result.stderr)
        ))
    }
}

/// macOS: OxideTerm。用它自带的命令行工具新建标签：`oxideterm terminal --cwd <目录> --
/// <程序> [参数…]`，2.3.2 起才有 `terminal` 子命令，更早的版本以非零状态退出。应用没在运行时
/// 由它启动；工作目录由启动脚本自己切换。
#[cfg(target_os = "macos")]
fn launch_macos_oxideterm(script_file: &Path) -> Result<(), String> {
    let home = crate::config::get_home_dir();
    let cli = oxideterm_cli_candidates(&home)
        .into_iter()
        .find(|path| is_executable_file(path))
        .ok_or_else(|| {
            "未找到 OxideTerm CLI。请将 OxideTerm 2.3.2 或更高版本安装到 /Applications 或 ~/Applications。"
                .to_string()
        })?;
    run_oxideterm_cli(&cli, &build_oxideterm_args(script_file, &home))
}

/// 程序和参数原样传递，不经 shell。不给目录时它用调用方的当前目录，所以明确传主目录。
#[cfg(any(target_os = "macos", test))]
fn build_oxideterm_args(script_file: &Path, home: &Path) -> Vec<String> {
    vec![
        "terminal".to_string(),
        "--cwd".to_string(),
        home.to_string_lossy().into_owned(),
        "--".to_string(),
        "/bin/bash".to_string(),
        script_file.to_string_lossy().into_owned(),
    ]
}

/// 应用没在运行时，CLI 直接拉起 GUI 进程，GUI 会继承它的输出管道：用 `output()` 会一直等到
/// 用户退出 OxideTerm，所以输出必须丢弃，只看退出码。
#[cfg(any(target_os = "macos", all(unix, test)))]
fn run_oxideterm_cli(cli: &Path, args: &[String]) -> Result<(), String> {
    use std::process::Stdio;

    let status = std::process::Command::new(cli)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("启动 OxideTerm CLI 失败: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "OxideTerm 启动失败 (exit code: {:?})，需要 2.3.2 或更高版本",
            status.code()
        ))
    }
}

/// CLI 随应用分发在 `Contents/Resources/cli-bin/<架构>/` 下，不要求用户先在设置里安装；
/// 装在别处的应用，靠用户安装的 `~/.local/bin/oxideterm` 链接找到。
#[cfg(any(target_os = "macos", test))]
fn oxideterm_cli_candidates(home: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for applications in [PathBuf::from("/Applications"), home.join("Applications")] {
        for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
            candidates.push(applications.join(format!(
                "OxideTerm.app/Contents/Resources/cli-bin/{target}/oxideterm"
            )));
        }
    }
    candidates.push(home.join(".local/bin/oxideterm"));
    candidates
}

/// Web 端启动脚本统一由 bash 执行（与其它 macOS 终端一致）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn build_macos_dash_c_command(script_file: &Path) -> String {
    format!(
        "exec bash {}",
        shell_single_quote(&script_file.to_string_lossy())
    )
}

#[cfg(target_os = "macos")]
fn find_macos_otty_cli() -> Option<std::path::PathBuf> {
    macos_otty_cli_candidates()
        .into_iter()
        .find(|path| path.is_file() && is_executable_file(path))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_otty_cli_candidates() -> Vec<std::path::PathBuf> {
    let mut candidates = vec![std::path::PathBuf::from(
        "/Applications/Otty.app/Contents/MacOS/otty-cli",
    )];

    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(
            std::path::PathBuf::from(home).join("Applications/Otty.app/Contents/MacOS/otty-cli"),
        );
    }

    candidates.push(std::path::PathBuf::from("/usr/local/bin/otty"));
    candidates.push(std::path::PathBuf::from("/opt/homebrew/bin/otty"));

    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            candidates.push(directory.join("otty"));
            candidates.push(directory.join("otty-cli"));
        }
    }

    candidates
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(target_os = "macos")]
fn launch_macos_open_app(
    app_name: &str,
    script_file: &Path,
    use_e_flag: bool,
) -> Result<(), String> {
    use std::process::Command;

    let mut cmd = Command::new("open");
    cmd.arg("-a").arg(app_name).arg("--args");

    if use_e_flag {
        cmd.arg("-e");
    }
    cmd.arg("bash").arg(script_file);

    let output = cmd
        .output()
        .map_err(|e| format!("启动 {app_name} 失败: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{} 启动失败 (exit code: {:?}): {}",
            app_name,
            output.status.code(),
            stderr
        ));
    }

    Ok(())
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn build_shell_cd_command(cwd: Option<&Path>) -> String {
    cwd.map(|dir| {
        format!(
            "cd {} || exit 1\n",
            shell_single_quote(&dir.to_string_lossy())
        )
    })
    .unwrap_or_default()
}

/// `claude --settings <临时配置>` 的启动脚本。临时配置里有 Key：窗口中途关掉由 EXIT trap 删，
/// 正常退出时在换成交互 shell 前删（`exec` 不触发 trap）。
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn build_claude_launcher_script(
    script_file: &Path,
    config_file: &Path,
    claude_line: &str,
    cwd: Option<&Path>,
) -> String {
    let config_q = shell_single_quote(&config_file.to_string_lossy());
    let remove_temp_files = format!(
        "rm -f -- {config_q} {}",
        shell_single_quote(&script_file.to_string_lossy())
    );
    format!(
        "#!/bin/bash\ntrap {trap} EXIT\n{cd_command}echo 'Using provider-specific claude config:'\necho {config_q}\n{claude_line}\n{remove_temp_files}\nexec bash --norc --noprofile\n",
        trap = shell_single_quote(&remove_temp_files),
        cd_command = build_shell_cd_command(cwd),
    )
}

/// 写好 [`build_claude_launcher_script`] 的脚本；`claude` 经用户自己的 shell 跑。
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn write_claude_launcher_script(
    script_file: &Path,
    config_file: &Path,
    user_args: &[String],
    cwd: Option<&Path>,
) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let mut args = vec![
        "--settings".to_string(),
        config_file.to_string_lossy().into_owned(),
    ];
    args.extend(user_args.iter().cloned());
    let claude_line = super::user_shell::launcher_line("claude", &args, &[], None);
    let script = build_claude_launcher_script(script_file, config_file, &claude_line, cwd);
    std::fs::write(script_file, script).map_err(|e| format!("写入启动脚本失败: {e}"))?;
    std::fs::set_permissions(script_file, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("设置脚本权限失败: {e}"))
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_windows_unc_path(path: &str) -> bool {
    path.starts_with(r"\\")
}

/// 非 ASCII 的项目目录经这个环境变量传给 Claude 启动 .bat。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const WINDOWS_CWD_ENV: &str = "CC_SWITCH_INTERNAL_CWD";

/// 生成切到项目目录的 .bat 行，第二项是需要给启动进程设置的 `WINDOWS_CWD_ENV` 值。
///
/// cmd 按控制台代码页解码 .bat 字节，非 ASCII 路径以 UTF-8 写进文件会乱码（#8034）；
/// 环境变量在 Windows 内部保持 Unicode，所以这类路径改由环境变量传入。纯 ASCII
/// 路径照旧写进文件，不依赖终端继承环境变量（旧版 Windows Terminal 不继承）。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn build_windows_cwd_command_str(path: &str) -> (String, Option<String>) {
    let (target, env_value, cleanup) = if path.is_ascii() {
        (escape_windows_batch_value(path), None, String::new())
    } else {
        (
            format!("%{WINDOWS_CWD_ENV}%"),
            Some(path.to_string()),
            format!("set \"{WINDOWS_CWD_ENV}=\"\r\n"),
        )
    };

    let command = if is_windows_unc_path(path) {
        // `cmd.exe` cannot make a UNC path current via `cd`; `pushd` maps it first.
        format!("pushd \"{target}\" || exit /b 1\r\n{cleanup}")
    } else {
        format!("cd /d \"{target}\" || exit /b 1\r\n{cleanup}")
    };
    (command, env_value)
}

#[cfg(target_os = "windows")]
fn build_windows_cwd_command(cwd: Option<&Path>) -> (String, Option<String>) {
    cwd.map(|dir| build_windows_cwd_command_str(&dir.to_string_lossy()))
        .unwrap_or_default()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn escape_windows_batch_value(value: &str) -> String {
    value
        .replace('^', "^^")
        .replace('%', "%%")
        .replace('&', "^&")
        .replace('|', "^|")
        .replace('<', "^<")
        .replace('>', "^>")
        .replace('(', "^(")
        .replace(')', "^)")
}

/// 全局代理写进启动 .bat 的 `set "名=值"` 行（上游 54d0faae 写进 `setlocal` 段）。引号里
/// 只有 `%` 还会被 cmd 展开，要写成 `%%`；值里有引号或换行时写不进去，整组不带，按没配代理启动。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_proxy_set_lines(proxy_env: &[(&'static str, String)]) -> String {
    if proxy_env
        .iter()
        .any(|(_, value)| value.contains('"') || value.chars().any(char::is_control))
    {
        log::warn!("全局代理地址含引号或控制字符，终端里不带代理");
        return String::new();
    }
    proxy_env
        .iter()
        .map(|(name, value)| format!("set \"{name}={}\"\r\n", value.replace('%', "%%")))
        .collect()
}

/// 组装 `cmd /C start ...`。终端里跑的 `claude` 等命令按这里的 PATH 查找：CC Switch
/// 被 MSI 自动重启后只剩机器级 PATH（#6061），或是在装 CLI 之前就已启动，进程 PATH
/// 都会缺用户级条目（#3877、#8446）。和检测、生命周期命令（#8173）一样用补全后的 PATH，
/// 只影响启动的终端，不改 CC Switch 自身的环境；Windows Terminal 从命令行开新标签时
/// 也沿用调用方的环境。
#[cfg(target_os = "windows")]
pub(super) fn windows_start_command(
    args: &[&str],
    envs: &[(&str, &str)],
    effective_path: &str,
) -> std::process::Command {
    let mut command = std::process::Command::new(
        crate::commands::tool_management::windows_system_executable("cmd.exe"),
    );
    command
        .arg("/C")
        .arg("start")
        .args(args)
        .env("PATH", effective_path)
        .envs(envs.iter().copied())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// 首选终端为 PowerShell 时启动哪个程序。`powershell` 永远是系统自带的 Windows
/// PowerShell 5.1；装了 PowerShell 7+ 的用户默认用的是 `pwsh`，所以补全后的 PATH 里
/// 有 `pwsh.exe` 就用它，没有才退回 `powershell`。Microsoft Store 版的 `pwsh.exe` 是
/// App Execution Alias（跟随不了的重解析点），`Path::exists` 会判成不存在，这里用
/// `symlink_metadata`。
#[cfg(target_os = "windows")]
pub(super) fn windows_powershell_program(path: &str) -> &'static str {
    let has_pwsh = std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .any(|dir| std::fs::symlink_metadata(dir.join("pwsh.exe")).is_ok());
    if has_pwsh {
        "pwsh"
    } else {
        "powershell"
    }
}

/// 同 `run_windows_start_command`，额外给启动的终端设置环境变量（`start` 会继承）。
/// stdio 的处理见 [`super::terminal_program::run_terminal_command`]（#6712）。
#[cfg(target_os = "windows")]
fn run_windows_start_command_with_env(
    args: &[&str],
    terminal_name: &str,
    envs: &[(&str, &str)],
) -> Result<(), String> {
    let command = windows_start_command(args, envs, &effective_path_string());
    super::terminal_program::run_terminal_command(command, terminal_name, &[])
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "windows")]
    #[test]
    fn falls_back_to_cmd_when_the_preferred_terminal_fails() {
        for terminal in ["wt", "powershell"] {
            let mut attempted = Vec::new();
            let result = launch_preferred_windows_terminal(terminal, |target| {
                attempted.push(target.to_owned());
                if target == "cmd" {
                    Ok(())
                } else {
                    Err("terminal launch failed".to_string())
                }
            });
            assert_eq!(result, Ok(()));
            assert_eq!(attempted, [terminal, "cmd"]);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resumes_an_npm_cli_when_powershell_blocks_scripts_by_default() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        let project = root.path().join("Taylor’s $(project) 项目");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            bin.join("cc-switch-fake-cli.ps1"),
            "New-Item -ItemType File -Name $args[0] | Out-Null\r\n",
        )
        .unwrap();
        let path = format!(
            "{};{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let run = |marker: &str, skipped: &[&str]| {
            let command = windows_session_powershell_command(
                "powershell",
                &format!("cc-switch-fake-cli {marker}"),
                Some(&project),
            );
            std::process::Command::new(&command[0])
                .args(
                    command[1..]
                        .iter()
                        .filter(|arg| !skipped.contains(&arg.as_str())),
                )
                .env("PATH", &path)
                // What a machine with the default policy resolves to
                .env("PSExecutionPolicyPreference", "Restricted")
                // Modules of the PowerShell 7 that CI runs cargo from do not load in 5.1
                .env_remove("PSModulePath")
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();
            project.join(marker).exists()
        };

        assert!(!run(
            "blocked",
            &["-NoExit", "-ExecutionPolicy", "RemoteSigned"]
        ));
        assert!(run("resumed", &["-NoExit"]));
    }

    #[test]
    fn shell_launcher_script_quotes_cleanup_and_records_exit_status() {
        let script = std::path::Path::new("/tmp/it's dir/cc_switch_session_launcher_1.sh");
        let exit_file = std::path::Path::new("/tmp/it's dir/exit.status");
        let unix = super::build_shell_launcher_script(script, "agy", None, Some(exit_file), &[]);
        assert!(unix.starts_with("#!/bin/bash\ntrap "));
        let cmd_pos = unix.find("\nagy\n").unwrap();
        let rc_pos = unix.find("_cc_switch_rc=$?").unwrap();
        let exec_pos = unix.find("exec bash --norc --noprofile").unwrap();
        // 先跑命令、再记退出码、最后才换成留窗口的 bash
        assert!(cmd_pos < rc_pos && rc_pos < exec_pos);
        assert!(unix.contains("mv -f"));
        // `exec` 不触发 EXIT trap：exec 之前显式删掉脚本，路径里的单引号要转义
        assert!(
            unix.contains("rm -f -- '/tmp/it'\"'\"'s dir/cc_switch_session_launcher_1.sh'\nexec")
        );

        // 没给退出码文件（普通「打开终端」）时不写记录
        let plain = super::build_shell_launcher_script(script, "claude", None, None, &[]);
        assert!(!plain.contains("_cc_switch_rc"));
        assert!(plain.contains("\nclaude\n"));
        assert!(!plain.contains("unset "));
    }

    /// 全局代理在命令前 export、换成留窗口的 bash 前 unset，只给这一次启动；值按单引号转义
    /// （上游 54d0faae）。
    #[test]
    fn shell_launcher_script_exports_the_global_proxy_for_this_launch_only() {
        let script = std::path::Path::new("/tmp/cc_switch_session_launcher_1.sh");
        let proxy = vec![
            (
                "HTTPS_PROXY",
                "http://user:pa'ss@127.0.0.1:7890".to_string(),
            ),
            ("NO_PROXY", "localhost,127.0.0.1,::1".to_string()),
        ];
        let unix = super::build_shell_launcher_script(script, "codex", None, None, &proxy);
        let export = unix
            .find("export HTTPS_PROXY='http://user:pa'\"'\"'ss@127.0.0.1:7890'\n")
            .unwrap();
        let no_proxy = unix
            .find("export NO_PROXY='localhost,127.0.0.1,::1'\n")
            .unwrap();
        let run = unix.find("\ncodex\n").unwrap();
        let unset = unix.find("unset HTTPS_PROXY NO_PROXY\n").unwrap();
        let exec = unix.find("exec bash --norc --noprofile").unwrap();
        assert!(export < no_proxy && no_proxy < run && run < unset && unset < exec);
    }

    #[test]
    fn windows_proxy_lines_escape_percent_and_skip_unsafe_values() {
        let lines = super::windows_proxy_set_lines(&[
            ("HTTPS_PROXY", "http://u:p%41@127.0.0.1:7890".to_string()),
            ("no_proxy", "localhost,127.0.0.1,::1".to_string()),
        ]);
        assert_eq!(
            lines,
            "set \"HTTPS_PROXY=http://u:p%%41@127.0.0.1:7890\"\r\nset \"no_proxy=localhost,127.0.0.1,::1\"\r\n"
        );
        assert!(super::windows_proxy_set_lines(&[]).is_empty());
        assert!(
            super::windows_proxy_set_lines(&[("HTTPS_PROXY", "http://a\"b@h:1".to_string())])
                .is_empty()
        );
    }

    /// 「打开终端」带全局代理的规则（上游 7c3d3f81 的 `global_proxy_reaches_terminal_clients`）。
    #[test]
    fn global_proxy_reaches_terminal_clients() {
        use crate::app_config::AppType;
        let proxy_keys = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"];
        let with_proxy = |app: AppType, url: Option<&str>| {
            super::terminal_proxy_env(&app, std::iter::empty(), url)
        };

        // agy (Go): SOCKS5 too, socks5h becomes socks5, NO_PROXY left to the user (#10119)
        assert_eq!(
            with_proxy(AppType::Agy, Some("socks5h://127.0.0.1:1080")),
            proxy_keys
                .map(|key| (key, "socks5://127.0.0.1:1080".to_string()))
                .to_vec()
        );

        // Other clients: http(s) only, and the local router stays off the proxy
        let mut expected: Vec<_> = proxy_keys
            .map(|key| (key, "http://127.0.0.1:7890".to_string()))
            .to_vec();
        expected.extend(
            ["NO_PROXY", "no_proxy"].map(|key| (key, "localhost,127.0.0.1,::1".to_string())),
        );
        for app in [
            AppType::Claude,
            AppType::Codex,
            AppType::Gemini,
            AppType::Copilot,
        ] {
            assert_eq!(with_proxy(app, Some("http://127.0.0.1:7890")), expected);
        }
        assert!(with_proxy(AppType::Claude, Some("socks5://127.0.0.1:1080")).is_empty());

        // No proxy configured, or an unusable one: nothing added
        assert!(with_proxy(AppType::Agy, None).is_empty());
        assert!(with_proxy(AppType::Codex, Some("not a url")).is_empty());

        // A card that configures any proxy keeps it whole: no mixed-case pair pointing elsewhere
        assert!(super::terminal_proxy_env(
            &AppType::Claude,
            ["ANTHROPIC_BASE_URL", "https_proxy"],
            Some("http://127.0.0.1:7890"),
        )
        .is_empty());

        // A card NO_PROXY (either case) wins; the proxy itself still applies
        assert_eq!(
            super::terminal_proxy_env(
                &AppType::Claude,
                ["no_proxy"],
                Some("http://127.0.0.1:7890"),
            ),
            proxy_keys
                .map(|key| (key, "http://127.0.0.1:7890".to_string()))
                .to_vec()
        );

        // card_env_keys reads the card's `env` object
        let card = crate::provider::Provider::with_id(
            "p".to_string(),
            "P".to_string(),
            serde_json::json!({ "env": { "HTTP_PROXY": "http://card:1" } }),
            None,
        );
        assert_eq!(
            super::card_env_keys(&card).collect::<Vec<_>>(),
            vec!["HTTP_PROXY"]
        );
    }

    /// 会话恢复 / 登录这类命令：agy 也传 SOCKS5、不补 NO_PROXY，其余只传 http(s)（上游 54d0faae）。
    #[test]
    fn resume_and_login_commands_carry_the_global_proxy() {
        let http = Some("http://user:secret@127.0.0.1:7890");
        let vars = super::command_proxy_env("claude --resume abc", http);
        assert_eq!(vars.len(), 6);
        assert!(vars.contains(&("NO_PROXY", "localhost,127.0.0.1,::1".to_string())));
        assert_eq!(
            super::command_proxy_env("agy --conversation=x", Some("socks5h://127.0.0.1:1080")),
            ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
                .map(|key| (key, "socks5://127.0.0.1:1080".to_string()))
                .to_vec()
        );
        assert!(
            super::command_proxy_env("codex resume x", Some("socks5://127.0.0.1:1080")).is_empty()
        );
        assert!(super::command_proxy_env("codex resume x", None).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn shell_launcher_script_executes_cleanup_and_exit_file_recording() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let tricky = dir.path().join("it's dir");
        std::fs::create_dir_all(&tricky).unwrap();
        let script = tricky.join("run.sh");
        let exit_file = tricky.join("exit.status");
        let content =
            super::build_shell_launcher_script(&script, "(exit 42)", None, Some(&exit_file), &[]);
        std::fs::write(&script, content).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();

        // 末尾 `exec bash` 读到 stdin 的 EOF 就退出
        let status = std::process::Command::new("bash")
            .arg(&script)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(std::fs::read_to_string(&exit_file).unwrap().trim(), "42");
        assert!(!script.exists(), "script should remove itself before exec");
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn shell_launcher_script_is_private_and_never_follows_existing_files() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("launcher.sh");
        super::write_shell_launcher_script(&script, "true", None, None, &[]).unwrap();
        let mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        // 已存在的同名文件（可能是别人预先放好的）不覆盖
        assert!(super::write_shell_launcher_script(&script, "true", None, None, &[]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_terminal_candidates_include_system_launchers() {
        let candidates = super::linux_terminal_candidates(None);

        assert!(candidates
            .iter()
            .any(|(name, args)| { name == "x-terminal-emulator" && args == &["-e"] }));
        // xfce4-terminal 的 -e 只接一个字符串，`-e bash <脚本>` 会丢掉脚本路径（#3907）
        assert!(candidates
            .iter()
            .any(|(name, args)| { name == "xfce4-terminal" && args == &["-x"] }));
        // Fedora / Ubuntu 新版默认终端（#2589）
        assert!(candidates
            .iter()
            .any(|(name, args)| { name == "ptyxis" && args == &["--"] }));
        assert!(candidates
            .iter()
            .any(|(name, args)| { name == "wezterm" && args == &["start", "--"] }));
        assert!(candidates
            .iter()
            .any(|(name, args)| { name == "foot" && args.is_empty() }));
        assert!(candidates
            .iter()
            .any(|(name, args)| { name == "xdg-terminal-exec" && args == &["--"] }));

        let preferred = super::linux_terminal_candidates(Some("konsole"));
        assert_eq!(preferred[0], ("konsole".to_string(), vec!["-e"]));
        assert!(preferred
            .iter()
            .any(|(name, _)| name == "x-terminal-emulator"));
        assert!(preferred
            .iter()
            .any(|(name, _)| name == "xdg-terminal-exec"));
    }

    #[test]
    fn split_launch_args_keeps_quoted_words_together() {
        assert_eq!(
            super::split_launch_args(r#"--model opus "a b" 'c d' x;y"#).unwrap(),
            vec!["--model", "opus", "a b", "c d", "x;y"]
        );
        assert!(super::split_launch_args("").unwrap().is_empty());
        assert!(super::split_launch_args("\"open").is_err());
        assert!(super::split_launch_args("a\u{1b}b").is_err());
        let many = vec!["x"; super::MAX_USER_ARGS + 1].join(" ");
        assert!(super::split_launch_args(&many).is_err());
    }

    #[test]
    fn skip_permissions_flag_comes_before_user_args() {
        let args = super::terminal_user_args("claude", true, vec!["--model".into(), "opus".into()])
            .unwrap();
        assert_eq!(
            args,
            vec!["--dangerously-skip-permissions", "--model", "opus"]
        );
        let codex = super::terminal_user_args("codex", true, Vec::new()).unwrap();
        assert_eq!(codex, vec!["--dangerously-bypass-approvals-and-sandbox"]);
        assert!(super::terminal_user_args("agy", false, Vec::new())
            .unwrap()
            .is_empty());
        let grok = super::terminal_user_args("grok", true, Vec::new()).unwrap();
        assert_eq!(grok, vec!["--always-approve"]);
        let copilot = super::terminal_user_args("copilot", true, Vec::new()).unwrap();
        assert_eq!(copilot, vec!["--allow-all"]);
    }

    fn copilot_card(settings: serde_json::Value, official: bool) -> crate::provider::Provider {
        let mut row =
            crate::provider::Provider::with_id("relay".into(), "Relay".into(), settings, None);
        if official {
            row.category = Some("official".into());
        }
        row
    }

    fn copilot_byok_card() -> crate::provider::Provider {
        copilot_card(
            serde_json::json!({
                "provider": {"baseUrl":"https://relay.test/v1","apiKey":"fixture-key","wireApi":"responses"},
                "models": [{"id":"gpt-5.4"}],
                "reasoningEffort":"none"
            }),
            false,
        )
    }

    /// 自带模型卡要先添加进 providers.json 才能打开终端：临时 COPILOT_HOME 里放好 `relay`。
    fn copilot_home_with_relay() -> (
        tempfile::TempDir,
        crate::copilot_config::test_support::CopilotHomeGuard,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let guard = crate::copilot_config::test_support::CopilotHomeGuard::new(dir.path());
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[{"name":"relay","baseUrl":"https://relay.test/v1"}],"models":[{"id":"gpt-5.4","provider":"relay"}]}"#,
        )
        .unwrap();
        (dir, guard)
    }

    #[test]
    #[serial_test::serial]
    fn copilot_byok_launch_requires_the_card_to_be_added() {
        let dir = tempfile::tempdir().unwrap();
        let _home = crate::copilot_config::test_support::CopilotHomeGuard::new(dir.path());
        let error = super::copilot_launch_command(&copilot_byok_card(), None, &[]).unwrap_err();
        assert!(error.contains("Relay"), "{error}");
    }

    /// macOS / Linux：命令里只有 0600 临时文件的路径，取出它的内容后删掉。
    #[cfg(not(target_os = "windows"))]
    fn take_env_file(command: &str) -> String {
        let env_file = command
            .strip_prefix("(set -a; . '")
            .and_then(|rest| rest.split('\'').next())
            .expect("env file path");
        let content = std::fs::read_to_string(env_file).unwrap();
        let _ = std::fs::remove_file(env_file);
        content
    }

    /// 命令里清掉了这个变量：后面跟着下一个名字或语句结尾。
    #[cfg(not(target_os = "windows"))]
    fn clears_variable(command: &str, name: &str) -> bool {
        command.contains(&format!("{name} ")) || command.contains(&format!("{name};"))
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    #[serial_test::serial]
    fn copilot_byok_launch_selects_the_card_model_and_clears_byok_variables() {
        let _home = copilot_home_with_relay();
        let args =
            super::terminal_user_args("copilot", true, vec!["--add-dir".into(), "/tmp/a b".into()])
                .unwrap();
        // 自带模型卡不带授权中心账号的令牌。
        let command = super::copilot_launch_command(
            &copilot_byok_card(),
            Some(("gho_fixture".into(), "github.com".into())),
            &args,
        )
        .unwrap();
        // 整条命令又作为一个参数交给用户 shell，里面的单引号写成 `'"'"'`
        assert!(
            command.contains(
                " copilot --model=relay/gpt-5.4 --reasoning-effort=none --allow-all --add-dir '\"'\"'/tmp/a b'\"'\"'"
            ),
            "{command}"
        );
        assert!(!command.contains("fixture-key"), "{command}");
        assert!(!command.contains("gho_fixture"), "{command}");
        // 有任何 COPILOT_PROVIDER_* Copilot 就不读 providers.json：全部清掉，Key 不进环境。
        for key in crate::copilot_config::BYOK_ENV_KEYS {
            assert!(clears_variable(&command, key), "{key}: {command}");
        }
        assert!(clears_variable(&command, "COPILOT_MODEL"), "{command}");
        if command.starts_with("(set -a; . '") {
            let env = take_env_file(&command);
            assert!(!env.contains("fixture-key"));
            assert!(!env.contains("gho_fixture"));
        }
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    #[serial_test::serial]
    fn copilot_official_launch_uses_the_model_flag_and_bound_account() {
        let card = copilot_card(
            serde_json::json!({"env":{"COPILOT_MODEL":"claude-sonnet-4.6"}}),
            true,
        );
        let command = super::copilot_launch_command(&card, None, &[]).unwrap();
        assert!(
            command.contains(" copilot --model=claude-sonnet-4.6"),
            "{command}"
        );
        assert!(clears_variable(&command, "COPILOT_PROVIDER_BASE_URL"));
        assert!(!command.contains("COPILOT_GITHUB_TOKEN"));
        if command.starts_with("(set -a; . '") {
            take_env_file(&command);
        }

        let command = super::copilot_launch_command(
            &card,
            Some(("gho_fixture".into(), "github.com".into())),
            &[],
        )
        .unwrap();
        assert!(!command.contains("gho_fixture"), "{command}");
        assert!(command.contains("COPILOT_GITHUB_TOKEN="), "{command}");
        assert!(command.contains("COPILOT_GH_HOST="), "{command}");
        let env = take_env_file(&command);
        assert!(env.contains("='gho_fixture'\n"), "{env}");
        assert!(env.contains("='github.com'\n"), "{env}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[serial_test::serial]
    fn copilot_byok_launch_selects_the_card_model_and_clears_byok_variables() {
        let _home = copilot_home_with_relay();
        let args = super::terminal_user_args("copilot", true, Vec::new()).unwrap();
        let command = super::copilot_launch_command(
            &copilot_byok_card(),
            Some(("gho_fixture".into(), "github.com".into())),
            &args,
        )
        .unwrap();
        let (env, launch) = command.rsplit_once("\r\n").unwrap();
        assert_eq!(
            launch,
            "call copilot \"--model=relay/gpt-5.4\" \"--reasoning-effort=none\" \"--allow-all\""
        );
        for key in crate::copilot_config::BYOK_ENV_KEYS {
            assert!(env.contains(&format!("set \"{key}=\"")), "{key}: {env}");
        }
        assert!(env.contains("set \"COPILOT_MODEL=\""), "{env}");
        assert!(!command.contains("fixture-key"), "{command}");
        assert!(!command.contains("gho_fixture"), "{command}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[serial_test::serial]
    fn copilot_official_launch_uses_the_model_flag_and_bound_account() {
        let card = copilot_card(
            serde_json::json!({"env":{"COPILOT_MODEL":"claude-sonnet-4.6"}}),
            true,
        );
        let command = super::copilot_launch_command(
            &card,
            Some(("gho_fixture".into(), "github.com".into())),
            &[],
        )
        .unwrap();
        let (env, launch) = command.rsplit_once("\r\n").unwrap();
        assert_eq!(launch, "call copilot \"--model=claude-sonnet-4.6\"");
        assert!(env.contains("set \"COPILOT_PROVIDER_BASE_URL=\""));
        assert!(env.contains("set \"COPILOT_GITHUB_TOKEN=gho_fixture\""));
        assert!(!launch.contains("gho_fixture"));

        let unsafe_model = copilot_card(serde_json::json!({"env":{"COPILOT_MODEL":"a%b"}}), true);
        assert!(super::copilot_launch_command(&unsafe_model, None, &[]).is_err());
    }

    /// 设置里给 Copilot 指定了配置目录：两种卡的终端都经环境变量带上 `COPILOT_HOME`
    /// （上游 #10319 `copilot_terminal_launch_passes_custom_copilot_home_without_env`）。
    #[test]
    #[serial_test::serial]
    fn copilot_terminal_launch_passes_the_custom_copilot_home() {
        let dir = tempfile::tempdir().unwrap();
        let _env = crate::test_support::EnvVars::new()
            .set("CC_SWITCH_TEST_HOME", dir.path())
            .remove("COPILOT_HOME")
            .remove(crate::copilot_config::PROVIDERS_CONFIG_ENV);
        let custom_dir = dir.path().join("custom-copilot");
        let prev = crate::settings::get_settings();
        let mut next = prev.clone();
        next.copilot_config_dir = Some(custom_dir.to_string_lossy().into_owned());
        crate::settings::update_settings(next).unwrap();

        let state = crate::store::AppState::new(std::sync::Arc::new(
            crate::database::Database::memory().unwrap(),
        ));
        let byok = copilot_card(
            serde_json::json!({
                "provider": {"type":"openai","wireApi":"responses","baseUrl":"https://relay.test/v1","apiKey":"fixture-key"},
                "models": [{"id":"gpt-5.4"}],
                "reasoningEffort": "medium"
            }),
            false,
        );
        crate::services::provider::ProviderService::add(
            &state,
            crate::app_config::AppType::Copilot,
            byok.clone(),
            false,
        )
        .unwrap();
        crate::services::provider::ProviderService::add_to_live_config(
            &state,
            crate::app_config::AppType::Copilot,
            &byok.id,
        )
        .unwrap();
        assert!(custom_dir.join("providers.json").is_file());

        let official = copilot_card(
            serde_json::json!({"env":{"COPILOT_MODEL":"claude-sonnet-4.6"}}),
            true,
        );
        let custom = custom_dir.to_string_lossy().into_owned();
        for card in [&byok, &official] {
            let command = super::copilot_launch_command(card, None, &[]).unwrap();
            #[cfg(target_os = "windows")]
            assert!(
                command.contains(&format!("set \"COPILOT_HOME={custom}\"")),
                "{command}"
            );
            #[cfg(not(target_os = "windows"))]
            {
                assert!(command.contains("COPILOT_HOME="), "{command}");
                let env = take_env_file(&command);
                assert!(env.contains(&custom), "{env}");
            }
        }

        crate::settings::update_settings(prev).unwrap();
    }

    /// 设置里覆盖了 agy 配置根目录：官方卡也带 `--gemini_dir=<覆盖根目录>`，但仍不能恢复
    /// 私有目录里的会话；覆盖根目录下开着网关时官方卡照样拦下，Key 卡照常用私有目录（上游
    /// #10319 `agy_terminal_launch_uses_override_root_and_preserves_gateway_guard` 的 Web 版）。
    #[test]
    #[serial_test::serial]
    fn agy_terminal_launch_uses_override_root_and_preserves_gateway_guard() {
        let dir = tempfile::tempdir().unwrap();
        let _env = crate::test_support::EnvVars::new().set("CC_SWITCH_TEST_HOME", dir.path());
        let custom_root = dir.path().join("custom-agy-root");
        let prev = crate::settings::get_settings();
        let mut next = prev.clone();
        next.agy_config_dir = Some(
            custom_root
                .join("antigravity-cli")
                .to_string_lossy()
                .into_owned(),
        );
        crate::settings::update_settings(next).unwrap();

        let root_arg = format!("--gemini_dir={}", custom_root.to_string_lossy());
        let mut official = crate::provider::Provider::with_id(
            "login".into(),
            "Google".into(),
            serde_json::json!({"env":{},"config":{"model":{"name":"Gemini 3.1 Pro (High)"}}}),
            None,
        );
        official.category = Some("official".into());
        let (args, _) = super::agy_terminal_args(&official, None, &[]).unwrap();
        assert_eq!(
            args,
            vec![
                root_arg.clone(),
                "--model=Gemini 3.1 Pro (High)".to_string()
            ]
        );
        assert!(super::agy_terminal_args(&official, Some("abc"), &[]).is_err());

        official.settings_config = serde_json::json!({"env":{},"config":{}});
        let (args, _) = super::agy_terminal_args(&official, None, &[]).unwrap();
        assert_eq!(args, vec![root_arg.clone()]);

        // 覆盖根目录下的共享配置开着网关：官方卡仍被拦下。
        let shared_config_dir = custom_root.join("config");
        std::fs::create_dir_all(&shared_config_dir).unwrap();
        std::fs::write(
            shared_config_dir.join("config.json"),
            r#"{"gateway":{"enabled":true}}"#,
        )
        .unwrap();
        let err = crate::services::provider::agy_direct::terminal_launch(&official).unwrap_err();
        assert!(matches!(
            err,
            crate::error::AppError::Localized {
                key: "agy.terminal.gateway_active",
                ..
            }
        ));

        // Key 卡在网关开着时照常用自己的私有目录，也能恢复会话。
        let key_card = crate::provider::Provider::with_id(
            "relay".into(),
            "Relay".into(),
            serde_json::json!({"env":{"GEMINI_API_KEY":"fixture","GOOGLE_GEMINI_BASE_URL":"https://r.test"}}),
            None,
        );
        let (args, _) = super::agy_terminal_args(&key_card, Some("abc"), &[]).unwrap();
        assert!(args[0].starts_with("--gemini_dir="), "{args:?}");
        assert_ne!(args[0], root_arg);
        assert_eq!(args.last().unwrap(), "--conversation=abc");

        crate::settings::update_settings(prev).unwrap();
    }

    /// 网关在用时官方卡开终端被拦下，agy 的全局登录不能已经换掉（上游 ac7425070）。
    #[tokio::test]
    #[serial_test::serial]
    async fn agy_terminal_keeps_the_login_when_the_gateway_is_active() {
        use crate::error::AppError;
        use crate::provider::{AuthBinding, AuthBindingSource, ProviderMeta};
        use crate::services::agy_account::{
            keychain::{encode, AgyLoginStore},
            AgyAccountManager,
        };
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
        use std::sync::{Arc, Mutex};

        struct StubLogin(Mutex<Option<String>>);
        impl AgyLoginStore for StubLogin {
            fn available(&self) -> bool {
                true
            }
            fn read(&self) -> Result<Option<String>, AppError> {
                Ok(self.0.lock().unwrap().clone())
            }
            fn write(&self, value: &str) -> Result<(), AppError> {
                *self.0.lock().unwrap() = Some(value.to_string());
                Ok(())
            }
            fn delete(&self) -> Result<(), AppError> {
                *self.0.lock().unwrap() = None;
                Ok(())
            }
        }
        let credential = |sub: &str| {
            let claims = serde_json::json!({"sub": sub, "email": format!("{sub}@example.com")});
            let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
            encode(&serde_json::json!({
                "token": {
                    "access_token": format!("access-{sub}"),
                    "token_type": "Bearer",
                    "refresh_token": format!("refresh-{sub}"),
                    "expiry": "2099-01-01T00:00:00Z",
                    "expires_in": 3599
                },
                "auth_method": "consumer",
                "id_token": format!("e30.{payload}.sig")
            }))
            .unwrap()
        };

        let _home = crate::test_support::TestHome::new();
        let store_dir = tempfile::tempdir().unwrap();
        let login = Arc::new(StubLogin(Mutex::new(Some(credential("bob")))));
        let accounts =
            AgyAccountManager::with_login_store(store_dir.path().to_path_buf(), login.clone());
        let bob = accounts.import_current().await.unwrap().id;
        login.write(&credential("alice")).unwrap();
        let alice = accounts.import_current().await.unwrap().id;
        let before = login.read().unwrap();

        let mut card = crate::provider::Provider::with_id(
            "login".into(),
            "Google".into(),
            serde_json::json!({"env":{},"config":{}}),
            None,
        );
        card.category = Some("official".into());
        card.meta = Some(ProviderMeta {
            auth_binding: Some(AuthBinding {
                source: AuthBindingSource::ManagedAccount,
                auth_provider: Some("agy_oauth".into()),
                account_id: Some(bob.clone()),
            }),
            ..Default::default()
        });

        let gateway = crate::agy_config::gateway_config_path();
        std::fs::create_dir_all(gateway.parent().unwrap()).unwrap();
        std::fs::write(&gateway, r#"{"gateway":{"enabled":true}}"#).unwrap();
        let expected = crate::services::provider::agy_direct::terminal_launch(&card)
            .unwrap_err()
            .to_string();
        let error = super::agy_args_with_login(&accounts, &card, &[], false)
            .await
            .expect_err("an active gateway must block the official card");
        assert_eq!(error, expected);
        assert_eq!(login.read().unwrap(), before);
        assert_eq!(accounts.current_account_id().await, Some(alice.clone()));

        // 网关关掉后照常换登录；选了沿用当前登录则不换。
        std::fs::write(&gateway, r#"{"gateway":{"enabled":false}}"#).unwrap();
        super::agy_args_with_login(&accounts, &card, &[], true)
            .await
            .unwrap();
        assert_eq!(accounts.current_account_id().await, Some(alice));
        super::agy_args_with_login(&accounts, &card, &[], false)
            .await
            .unwrap();
        assert_eq!(accounts.current_account_id().await, Some(bob));
    }

    /// 绑定的账号已不在授权中心：报错，不退回 Copilot CLI 自己的登录。
    #[test]
    #[serial_test::serial]
    fn copilot_bound_account_must_still_be_in_the_auth_center() {
        let home = tempfile::tempdir().unwrap();
        let previous = std::env::var_os("CC_SWITCH_TEST_HOME");
        std::env::set_var("CC_SWITCH_TEST_HOME", home.path());
        let state = crate::store::AppState::new(std::sync::Arc::new(
            crate::database::Database::memory().unwrap(),
        ));
        match previous {
            Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
            None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
        }
        let mut card = copilot_card(serde_json::json!({"env":{}}), true);
        assert_eq!(
            futures::executor::block_on(super::copilot_bound_account(&state, &card)).unwrap(),
            None
        );
        card.meta = Some(
            serde_json::from_value(serde_json::json!({"authBinding":{
                "source":"managed_account","authProvider":"github_copilot","accountId":"missing"
            }}))
            .unwrap(),
        );
        assert!(futures::executor::block_on(super::copilot_bound_account(&state, &card)).is_err());
        // 自带模型卡不看绑定。
        let mut byok = copilot_byok_card();
        byok.meta = card.meta.clone();
        assert_eq!(
            futures::executor::block_on(super::copilot_bound_account(&state, &byok)).unwrap(),
            None
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn grok_launch_runs_plain_grok_against_the_managed_home() {
        let args = super::terminal_user_args(
            "grok",
            true,
            vec!["--model".to_string(), "grok-4.6".to_string()],
        )
        .unwrap();
        let command =
            super::grok_launch_command("grok-1", r"C:\Users\me\.grok".to_string(), &args).unwrap();
        assert_eq!(
            command,
            "set \"GROK_HOME=C:\\Users\\me\\.grok\"\r\ncall grok \"--always-approve\" \"--model\" \"grok-4.6\""
        );
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn grok_launch_runs_plain_grok_against_the_managed_home() {
        let args = super::terminal_user_args(
            "grok",
            true,
            vec!["--model".to_string(), "grok-4.6".to_string()],
        )
        .unwrap();
        let command =
            super::grok_launch_command("grok-1", "/home/me/.grok".to_string(), &args).unwrap();
        assert!(
            command.contains(" grok --always-approve --model grok-4.6"),
            "{command}"
        );
        // GROK_HOME 的值写进只有本人可读的临时文件，命令里读入后删掉
        assert!(command.contains("GROK_HOME="), "{command}");
        assert!(!command.contains("/home/me/.grok"), "{command}");
        assert_eq!(
            take_env_file(&command),
            "CC_SWITCH_LAUNCH_ENV_0='/home/me/.grok'\n"
        );
    }

    /// 临时配置和脚本路径里的空格、引号都按字面处理，正常退出前两个文件都删掉。
    #[test]
    fn claude_launcher_script_quotes_paths_and_removes_both_files() {
        let script = super::build_claude_launcher_script(
            std::path::Path::new("/tmp/it's dir/run.sh"),
            std::path::Path::new("/tmp/it's dir/claude $(id).json"),
            "claude-line",
            Some(std::path::Path::new("/tmp/project O'Brien")),
        );
        let remove =
            "rm -f -- '/tmp/it'\"'\"'s dir/claude $(id).json' '/tmp/it'\"'\"'s dir/run.sh'";
        assert!(
            script.contains(&format!(
                "\nclaude-line\n{remove}\nexec bash --norc --noprofile\n"
            )),
            "{script}"
        );
        assert!(script.contains("\ncd '/tmp/project O'\"'\"'Brien' || exit 1\necho "));
        assert!(script.contains("\necho '/tmp/it'\"'\"'s dir/claude $(id).json'\n"));
    }

    /// 上游 253a49e7e：用户目录带撇号时，PowerShell 的单引号字符串不能断开。
    #[test]
    fn powershell_call_command_escapes_apostrophes() {
        assert_eq!(
            super::powershell_call_command(r"C:\Users\O'Neil/AppData/Local/Temp/a b.bat"),
            r"& 'C:\Users\O''Neil/AppData/Local/Temp/a b.bat'"
        );
        assert_eq!(
            super::powershell_call_command(r"C:/Temp/a.bat"),
            r"& 'C:/Temp/a.bat'"
        );
    }

    /// 上游 993c1c85a：目录和脚本作为独立参数传给 OxideTerm，不经 shell。
    #[test]
    fn oxideterm_passes_the_script_as_a_separate_argument() {
        let home = std::path::Path::new("/Users/me Doe");
        assert_eq!(
            super::build_oxideterm_args(std::path::Path::new("/tmp/it's $(id).sh"), home),
            [
                "terminal",
                "--cwd",
                "/Users/me Doe",
                "--",
                "/bin/bash",
                "/tmp/it's $(id).sh",
            ]
        );
        let candidates = super::oxideterm_cli_candidates(std::path::Path::new("/Users/me"));
        for expected in [
            "/Applications/OxideTerm.app/Contents/Resources/cli-bin/aarch64-apple-darwin/oxideterm",
            "/Users/me/Applications/OxideTerm.app/Contents/Resources/cli-bin/x86_64-apple-darwin/oxideterm",
            "/Users/me/.local/bin/oxideterm",
        ] {
            assert!(candidates.contains(&std::path::PathBuf::from(expected)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn oxideterm_cli_run_does_not_wait_for_the_app_it_starts() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("oxideterm");
        // 假 CLI：后台进程继承输出并继续运行，就像冷启动时被拉起的 GUI。
        std::fs::write(&cli, "#!/bin/sh\nsleep 20 &\nexit \"$1\"\n").unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();

        let started = std::time::Instant::now();
        assert!(super::run_oxideterm_cli(&cli, &["0".to_string()]).is_ok());
        // 旧版没有 `terminal` 子命令，以非零状态退出，要报错让调用方回退。
        assert!(super::run_oxideterm_cli(&cli, &["2".to_string()]).is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(15));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn command_in_path_finds_only_executable_files() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("my-term");
        std::fs::write(&exe, "").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.path().join("not-exe"), "").unwrap();
        std::fs::create_dir(dir.path().join("a-dir")).unwrap();

        let path = std::env::join_paths(["/nonexistent", dir.path().to_str().unwrap()]).unwrap();
        assert!(super::command_in_path("my-term", &path));
        assert!(!super::command_in_path("not-exe", &path));
        assert!(!super::command_in_path("a-dir", &path));
        assert!(!super::command_in_path("missing", &path));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_user_args_refuse_cmd_specials_and_pair_trailing_backslashes() {
        assert!(super::terminal_user_args("claude", false, vec!["50%".into()]).is_err());
        let args = super::terminal_user_args("claude", false, vec![r"C:\work\".into()]).unwrap();
        assert_eq!(args, vec![r"C:\work\\"]);
    }

    /// 写出临时 settings 并读回（上游 3071cae9 的终端配置用例，Web 直接测写文件这一步）。
    fn written_claude_config(
        env: &[(&str, &str)],
        drops: &crate::services::provider::SwitchDrops,
    ) -> serde_json::Value {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("claude.json");
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        super::write_claude_config(&file, &env, "DeepSeek", drops).unwrap();
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    }

    #[test]
    fn claude_terminal_config_writes_the_cards_own_model_picker() {
        // 卡上显式配了档位：只列这几档，`model` 写档位别名。
        let value = written_claude_config(
            &[
                ("ANTHROPIC_MODEL", "deepseek-v4-pro"),
                ("ANTHROPIC_DEFAULT_OPUS_MODEL", "deepseek-v4-pro[1M]"),
                ("ANTHROPIC_DEFAULT_HAIKU_MODEL", "deepseek-v4-flash"),
                ("ANTHROPIC_DEFAULT_HAIKU_MODEL_NAME", "Flash"),
            ],
            &Default::default(),
        );
        assert_eq!(
            value["modelPicker"],
            serde_json::json!({
                "replaceBuiltInOptions": true,
                "options": [
                    {
                        "model": "opus",
                        "label": "Opus · deepseek-v4-pro",
                        "description": "DeepSeek · deepseek-v4-pro · 1M",
                    },
                    {
                        "model": "haiku",
                        "label": "Haiku · Flash",
                        "description": "DeepSeek · deepseek-v4-flash",
                    },
                ],
            })
        );

        // 一档都没配：空菜单，挡住用户级菜单，显示内置的；没有要挡的键时只写卡上的。
        let value = written_claude_config(
            &[("ANTHROPIC_MODEL", "deepseek-v4-pro")],
            &Default::default(),
        );
        let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["env", "modelPicker"]);
        assert_eq!(
            value["modelPicker"],
            serde_json::json!({ "replaceBuiltInOptions": false, "options": [] })
        );
    }

    #[test]
    fn claude_terminal_config_shadows_what_the_switch_clears() {
        let drops = crate::services::provider::SwitchDrops {
            env: serde_json::json!({
                "ANTHROPIC_AUTH_TOKEN": "PROXY_MANAGED",
                "ANTHROPIC_DEFAULT_OPUS_MODEL": "ccs-claude-kimi--k3[1M]",
            })
            .as_object()
            .unwrap()
            .clone(),
            top: serde_json::json!({
                "model": "ccs-claude-kimi--k3[1M]",
                "modelOverrides": { "a": "b" },
                "modelPicker": { "replaceBuiltInOptions": true, "options": [] },
            })
            .as_object()
            .unwrap()
            .clone(),
        };
        let value = written_claude_config(
            &[
                ("ANTHROPIC_API_KEY", "sk"),
                ("ANTHROPIC_DEFAULT_OPUS_MODEL", "deepseek-v4-pro"),
            ],
            &drops,
        );
        // 卡上有的照写，没有的写空值挡住用户级的。
        assert_eq!(value["env"]["ANTHROPIC_API_KEY"], "sk");
        assert_eq!(
            value["env"]["ANTHROPIC_DEFAULT_OPUS_MODEL"],
            "deepseek-v4-pro"
        );
        assert_eq!(value["env"]["ANTHROPIC_AUTH_TOKEN"], "");
        assert_eq!(value["model"], "");
        assert_eq!(value["modelOverrides"], serde_json::json!({}));
        // 菜单写卡自己的，不是空对象。
        assert_eq!(value["modelPicker"]["options"][0]["model"], "opus");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_powershell_program_prefers_pwsh_on_path() {
        let root = tempfile::tempdir().unwrap();
        let empty = root.path().join("empty");
        let pwsh_dir = root.path().join("PowerShell 7");
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(&pwsh_dir).unwrap();
        std::fs::write(pwsh_dir.join("pwsh.exe"), "").unwrap();

        let without = empty.to_str().unwrap();
        assert_eq!(windows_powershell_program(without), "powershell");
        assert_eq!(windows_powershell_program(""), "powershell");

        let with = format!("{};{}", empty.display(), pwsh_dir.display());
        assert_eq!(windows_powershell_program(&with), "pwsh");
    }

    use super::*;

    fn github_headers(pairs: &[(&'static str, &str)]) -> reqwest::header::HeaderMap {
        let mut headers = reqwest::header::HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(*name, value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn github_rate_limits_are_recognised_with_the_time_to_wait() {
        use reqwest::StatusCode;
        let now = 1_800_000_000;
        // 未登录额度用完：403 + remaining 0，按 reset 算还要等多久
        let exhausted = github_headers(&[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "1800000600"),
        ]);
        assert_eq!(
            rate_limit_wait_secs(StatusCode::FORBIDDEN, &exhausted, now),
            Some(600)
        );
        // 次级限流：retry-after 优先
        let secondary = github_headers(&[("retry-after", "90"), ("x-ratelimit-remaining", "0")]);
        assert_eq!(
            rate_limit_wait_secs(StatusCode::FORBIDDEN, &secondary, now),
            Some(90)
        );
        // 429 没给时间：等一分钟；reset 已过或离谱时夹在 1 秒到 1 小时之间
        assert_eq!(
            rate_limit_wait_secs(StatusCode::TOO_MANY_REQUESTS, &github_headers(&[]), now),
            Some(60)
        );
        let past = github_headers(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1")]);
        assert_eq!(
            rate_limit_wait_secs(StatusCode::FORBIDDEN, &past, now),
            Some(1)
        );
        let far = github_headers(&[("retry-after", "999999")]);
        assert_eq!(
            rate_limit_wait_secs(StatusCode::FORBIDDEN, &far, now),
            Some(RELEASE_RATE_LIMIT_MAX_WAIT_SECS)
        );
        // 普通的 403 / 404 / 5xx 不是限流
        let plain = github_headers(&[("x-ratelimit-remaining", "42")]);
        assert_eq!(
            rate_limit_wait_secs(StatusCode::FORBIDDEN, &plain, now),
            None
        );
        assert_eq!(
            rate_limit_wait_secs(StatusCode::NOT_FOUND, &exhausted, now),
            None
        );
        assert_eq!(
            rate_limit_wait_secs(StatusCode::BAD_GATEWAY, &github_headers(&[]), now),
            None
        );
    }

    #[test]
    fn release_cache_keeps_successes_and_rate_limits_but_not_other_errors() {
        use std::time::{Duration, Instant};
        let cache = std::sync::Mutex::new(None);
        let start = Instant::now();
        let release = GithubLatestReleaseResponse {
            tag_name: "v3.2.0".to_string(),
            html_url: "https://example.invalid/r".to_string(),
            body: None,
            published_at: None,
        };

        // 其他错误不缓存：下次照常去问
        remember_release(
            &cache,
            start,
            &Err(ReleaseCheckError::Upstream("HTTP 502".to_string())),
        );
        assert!(cached_release(&cache, start).is_none());

        // 成功结果在有效期内复用，过期后重新去问
        remember_release(&cache, start, &Ok(release.clone()));
        let hit = cached_release(&cache, start + Duration::from_secs(60));
        assert_eq!(hit.unwrap().unwrap().tag_name, "v3.2.0");
        assert!(cached_release(&cache, start + RELEASE_CACHE_TTL).is_none());

        // 限流一直记到重置时间，期间直接回剩余秒数，不再打 GitHub
        remember_release(
            &cache,
            start,
            &Err(ReleaseCheckError::RateLimited {
                retry_after_secs: 300,
            }),
        );
        assert_eq!(
            cached_release(&cache, start + Duration::from_secs(100))
                .unwrap()
                .unwrap_err(),
            ReleaseCheckError::RateLimited {
                retry_after_secs: 200
            }
        );
        assert!(cached_release(&cache, start + Duration::from_secs(300)).is_none());
    }

    #[test]
    fn rate_limit_message_rounds_up_to_whole_minutes() {
        let message = |secs| {
            ReleaseCheckError::RateLimited {
                retry_after_secs: secs,
            }
            .to_string()
        };
        assert!(message(1).contains("约 1 分钟"));
        assert!(message(61).contains("约 2 分钟"));
        assert!(message(3600).contains("约 60 分钟"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_start_command_passes_restored_path_to_the_terminal() {
        let root = tempfile::tempdir().unwrap();
        let tool_dir = root.path().join("claude 用户 & bin");
        std::fs::create_dir_all(&tool_dir).unwrap();
        std::fs::write(
            tool_dir.join("cc_switch_start_test_tool.cmd"),
            "@echo restored-terminal-path\r\n@exit /b 0\r\n",
        )
        .unwrap();

        // `start /B /WAIT` runs the child in the same hidden console, so the
        // test observes what the launched terminal would resolve.
        let args = [
            "/B",
            "/WAIT",
            "cmd",
            "/D",
            "/C",
            "cc_switch_start_test_tool",
        ];
        let system_path = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let inherited = system_path.to_str().unwrap();
        let effective = crate::commands::tool_management::merge_path_segments_win(&[
            inherited,
            tool_dir.to_str().unwrap(),
        ]);
        let parent_path = std::env::var_os("PATH");

        let missing = windows_start_command(&args, &[], inherited)
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(
            !decode_command_output(&missing.stdout).contains("restored-terminal-path"),
            "the tool must be absent on the narrow PATH: {missing:?}"
        );

        let restored = windows_start_command(&args, &[], &effective)
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(
            decode_command_output(&restored.stdout).contains("restored-terminal-path"),
            "{restored:?}"
        );
        assert_eq!(std::env::var_os("PATH"), parent_path);
    }

    use std::path::PathBuf;

    // 上游 bd15ea11：Otty 启动命令与 CLI 查找路径。
    #[test]
    fn otty_launcher_command_executes_the_temporary_script() {
        assert_eq!(
            build_macos_dash_c_command(Path::new("/tmp/cc_switch_launcher.sh")),
            "exec bash '/tmp/cc_switch_launcher.sh'"
        );
        assert_eq!(
            build_macos_dash_c_command(Path::new("/tmp/it's.sh")),
            "exec bash '/tmp/it'\"'\"'s.sh'"
        );
    }

    #[test]
    fn otty_cli_candidates_include_bundle_and_installed_cli_locations() {
        let candidates = macos_otty_cli_candidates();

        assert!(candidates.contains(&PathBuf::from(
            "/Applications/Otty.app/Contents/MacOS/otty-cli"
        )));
        assert!(candidates.contains(&PathBuf::from("/usr/local/bin/otty")));
        assert!(candidates.contains(&PathBuf::from("/opt/homebrew/bin/otty")));
    }

    #[test]
    fn sanitize_terminal_command_rejects_empty_command() {
        let error = sanitize_terminal_command("   ".to_string()).expect_err("empty should fail");

        assert!(error.contains("命令不能为空"));
    }

    #[test]
    fn sanitize_terminal_command_rejects_newlines() {
        let error = sanitize_terminal_command("claude --resume abc\npwd".to_string())
            .expect_err("newlines should fail");

        assert!(error.contains("非法换行符"));
    }

    #[test]
    fn sanitize_terminal_command_trims_surrounding_whitespace() {
        let command = sanitize_terminal_command("  claude --resume abc  ".to_string())
            .expect("trimmed command should pass");

        assert_eq!(command, "claude --resume abc");
    }

    #[test]
    fn build_shell_cd_command_quotes_spaces_and_single_quotes() {
        let command = build_shell_cd_command(Some(Path::new("/tmp/project O'Brien")));

        assert_eq!(command, "cd '/tmp/project O'\"'\"'Brien' || exit 1\n");
    }

    #[test]
    fn build_windows_cwd_command_str_handles_drive_unc_escaping_and_non_ascii() {
        assert_eq!(
            build_windows_cwd_command_str(r"C:\work\repo"),
            (
                "cd /d \"C:\\work\\repo\" || exit /b 1\r\n".to_string(),
                None
            )
        );
        assert_eq!(
            build_windows_cwd_command_str(r"\\wsl$\Ubuntu\home\coder\repo").0,
            "pushd \"\\\\wsl$\\Ubuntu\\home\\coder\\repo\" || exit /b 1\r\n"
        );
        assert_eq!(
            build_windows_cwd_command_str(r"\\server\share\100%&(test)").0,
            "pushd \"\\\\server\\share\\100%%^&^(test^)\" || exit /b 1\r\n"
        );

        // cmd 按控制台代码页解码 .bat，非 ASCII 路径经环境变量中转（#8034）。
        let path = r"C:\Users\林增文\项目";
        let (command, env) = build_windows_cwd_command_str(path);
        assert!(command.is_ascii());
        assert_eq!(
            command,
            "cd /d \"%CC_SWITCH_INTERNAL_CWD%\" || exit /b 1\r\nset \"CC_SWITCH_INTERNAL_CWD=\"\r\n"
        );
        assert_eq!(env.as_deref(), Some(path));

        let (unc_cmd, unc_env) = build_windows_cwd_command_str(r"\\server\共享\repo");
        assert!(unc_cmd.starts_with("pushd \"%CC_SWITCH_INTERNAL_CWD%\" || exit /b 1\r\n"));
        assert_eq!(unc_env.as_deref(), Some(r"\\server\共享\repo"));
    }

    #[test]
    fn normalize_version_value_strips_v_prefix_and_whitespace() {
        assert_eq!(normalize_version_value(" v1.2.3 "), "1.2.3");
        assert_eq!(normalize_version_value("V0.1.3"), "0.1.3");
    }

    #[test]
    fn is_newer_version_recognizes_semver_order() {
        assert!(is_newer_version("0.1.3", "0.2.0"));
        assert!(!is_newer_version("0.1.3", "0.1.3"));
        assert!(!is_newer_version("0.2.0", "0.1.3"));
    }

    /// 供应商 id 含中文 / 空格时，Claude 临时配置文件名只留 ASCII（#10156）：Windows
    /// 的 .bat 按控制台代码页解码文件名，非 ASCII 会乱码找不到文件。
    #[test]
    fn claude_terminal_config_file_name_is_ascii() {
        assert_eq!(super::ascii_file_stem("随时跑路-relay 1"), "-relay1");
        assert_eq!(super::ascii_file_stem(&"a".repeat(80)).len(), 48);

        let file = super::unique_temp_path(
            &format!("claude_{}", super::ascii_file_stem("随时跑路-relay 1")),
            "json",
        );
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.is_ascii(), "{name}");
        assert!(name.starts_with("claude_-relay1_"), "{name}");
        assert_eq!(file.parent(), Some(std::env::temp_dir().as_path()));
    }
}
