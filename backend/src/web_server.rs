use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, get_service, post, put};
use axum::{Json, Router};
use include_dir::{include_dir, Dir};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower_http::services::ServeDir;

use crate::app_config::{AppType, McpServer};
use crate::database::{Database, FailoverQueueItem, Profile};
use crate::live::client_files::ProviderSaveResult;
use crate::prompt::Prompt;
use crate::provider::Provider;
use crate::proxy::providers::codex_oauth_auth::{CodexOAuthError, CodexOAuthManager};
use crate::proxy::providers::copilot_auth::CopilotAuthManager;
use crate::proxy::providers::xai_oauth_auth::XaiOAuthManager;
use crate::proxy::types::{
    AppProxyConfig, GlobalProxyConfig, LogConfig, OptimizerConfig, PrivacyFilterConfig,
    ProviderHealth, ProxyServerInfo, ProxyStatus, ProxyTakeoverStatus, RectifierConfig,
};
use crate::services::omo::OmoLocalFileData;
use crate::services::profile::{ProfilePayload, ProfileScope, ProfileService};
use crate::services::provider::SwitchResult;
use crate::services::skill::{
    DiscoverableSkill, ImportSkillSelection, MigrationResult, SkillBackupEntry, SkillRepo,
    SkillStorageLocation, SkillUninstallResult, SkillsShSearchResult,
};
use crate::services::speedtest::EndpointLatency;
use crate::settings::WebDavSyncSettings;
use crate::store::AppState;
use crate::web_auth::WebAccessKey;
use tokio::sync::RwLock;

static EMBEDDED_FRONTEND_DIST: Dir<'static> = include_dir!("$CC_SWITCH_WEB_EMBED_DIST_DIR");

#[derive(Clone)]
struct WebApiState {
    app_state: Arc<AppState>,
    copilot_auth_state: Arc<RwLock<CopilotAuthManager>>,
    codex_oauth_state: Arc<RwLock<CodexOAuthManager>>,
    xai_oauth_state: Arc<RwLock<XaiOAuthManager>>,
    access_key: WebAccessKey,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    status: &'static str,
    mode: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WebAuthStatus {
    required: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RootResponse {
    name: &'static str,
    mode: &'static str,
    api_base: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProvidersResponse {
    providers: indexmap::IndexMap<String, Provider>,
    current_provider_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorResponse {
    error: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnabledRequest {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ValueRequest {
    value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddProviderRequest {
    provider: Provider,
    add_to_live: Option<bool>,
    /// 只保存行、不切换（切换式应用没有当前供应商时 `add` 会让新的这家直接生效）
    #[serde(default)]
    without_switching: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OptionalPathRequest {
    path: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfficialRequest {
    official: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnippetRequest {
    snippet: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtractCommonConfigSnippetRequest {
    settings_config: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateTomlCommonConfigSnippetRequest {
    config_toml: String,
    snippet_toml: String,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderIdRequest {
    provider_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnvConflictListRequest {
    conflicts: Vec<crate::services::env_checker::EnvConflict>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestUsageScriptRequest {
    script_code: String,
    timeout: Option<u64>,
    api_key: Option<String>,
    base_url: Option<String>,
    access_token: Option<String>,
    user_id: Option<String>,
    template_type: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EndpointTestRequest {
    urls: Vec<String>,
    timeout_secs: Option<u64>,
    proxy_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchModelsRequest {
    base_url: String,
    api_key: String,
    is_full_url: Option<bool>,
    /// 预设级别的 `/models` 端点覆盖。命中时跳过 baseURL 推导直接使用此 URL。
    /// 用于 DeepSeek 这类把 Anthropic 协议挂在子路径，但 `/models` 在根上的供应商。
    models_url: Option<String>,
    custom_user_agent: Option<String>,
    api_format: Option<String>,
    request_headers: Option<std::collections::BTreeMap<String, String>>,
    /// 保留中转标成图片 / 视频 / 向量的模型（只有 WorkBuddy 表单传 true，#10129）
    #[serde(default)]
    include_non_chat_models: Option<bool>,
    proxy_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedAccountModelsQuery {
    account_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CustomEndpointUrlRequest {
    url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenProviderTerminalRequest {
    cwd: Option<String>,
    /// 只给这一次启动加跳过权限确认的参数
    #[serde(default)]
    skip_permissions: bool,
    /// 接在生成的参数后面的附加参数（按空白拆开，引号括住的算一个）
    extra_args: Option<String>,
    /// Antigravity 官方卡：本次启动用 agy 当前的登录，不切到卡上绑定的账号
    #[serde(default)]
    agy_use_current_login: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaunchSessionTerminalRequest {
    command: String,
    cwd: Option<String>,
    custom_config: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CredentialQueryRequest {
    base_url: String,
    api_key: String,
    proxy_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToggleMcpAppRequest {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToggleSkillAppRequest {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkillIdRequest {
    id: String,
}

#[derive(Debug, Deserialize)]
struct SkillIdsRequest {
    ids: Vec<String>,
}

/// 不传 `ids` 检查全部
#[derive(Debug, Deserialize)]
struct CheckSkillUpdatesRequest {
    #[serde(default)]
    ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MigrateSkillStorageRequest {
    target: SkillStorageLocation,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToggleSkillAppByBodyRequest {
    id: String,
    app: String,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateProfileRequest {
    name: String,
    scope: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProfileRequest {
    name: Option<String>,
    resnapshot: Option<bool>,
    scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplyProfileRequest {
    scope: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileDto {
    id: String,
    name: String,
    payload: ProfilePayload,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_at: Option<i64>,
}

impl From<Profile> for ProfileDto {
    fn from(profile: Profile) -> Self {
        let payload = serde_json::from_str(&profile.payload).unwrap_or_else(|error| {
            log::warn!(
                "解析 profile '{}' payload 失败，使用默认值: {error}",
                profile.id
            );
            ProfilePayload::default()
        });
        Self {
            id: profile.id,
            name: profile.name,
            payload,
            created_at: profile.created_at,
            updated_at: profile.updated_at,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CurrentProfileIds {
    claude: Option<String>,
    claude_desktop: Option<String>,
    codex: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfilesResponse {
    profiles: Vec<ProfileDto>,
    current_ids: CurrentProfileIds,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallSkillRequest {
    skill: DiscoverableSkill,
    current_app: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CurrentAppRequest {
    current_app: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchSkillsShQuery {
    query: String,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContentRequest {
    content: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PiPromptFileUpdateRequest {
    expected_revision: String,
    content: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PiRevisionRequest {
    expected_revision: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PiPromptTemplateUpdateRequest {
    original_slug: Option<String>,
    expected_revision: String,
    content: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameBackupRequest {
    old_filename: String,
    new_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportConfigQuery {
    filename: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebdavTestRequest {
    settings: WebDavSyncSettings,
    preserve_empty_password: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebdavSaveSettingsRequest {
    settings: WebDavSyncSettings,
    password_touched: Option<bool>,
    encryption_key_touched: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebdavUploadRequest {
    #[serde(default)]
    allow_plaintext_overwrite: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyMemorySearchQuery {
    query: String,
}

const DEFAULT_WEB_HOST: &str = "127.0.0.1";
const DEFAULT_WEB_PORT: u16 = 8890;
const DEFAULT_PORT_SCAN_COUNT: usize = 32;

#[derive(Debug, Clone)]
pub struct WebServerOptions {
    pub host: String,
    pub preferred_port: u16,
    pub port_scan_count: usize,
}

impl Default for WebServerOptions {
    fn default() -> Self {
        Self {
            host: DEFAULT_WEB_HOST.to_string(),
            preferred_port: DEFAULT_WEB_PORT,
            port_scan_count: DEFAULT_PORT_SCAN_COUNT,
        }
    }
}

impl WebServerOptions {
    pub fn from_env() -> Self {
        let mut options = Self::default();

        if let Ok(host) = std::env::var("CC_SWITCH_WEB_HOST") {
            let trimmed = host.trim();
            if !trimmed.is_empty() {
                options.host = trimmed.to_string();
            }
        }

        if let Ok(port) = std::env::var("CC_SWITCH_WEB_PORT") {
            if let Ok(parsed) = port.trim().parse::<u16>() {
                options.preferred_port = parsed;
            }
        }

        if let Ok(count) = std::env::var("CC_SWITCH_WEB_PORT_SCAN_COUNT") {
            if let Ok(parsed) = count.trim().parse::<usize>() {
                options.port_scan_count = parsed.max(1);
            }
        }

        options
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionMessagesQuery {
    provider_id: String,
    source_path: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageRangeQuery {
    start_date: Option<i64>,
    end_date: Option<i64>,
    app_type: Option<String>,
    provider_name: Option<String>,
    model: Option<String>,
}

impl UsageRangeQuery {
    fn scope(&self) -> crate::commands::UsageScope {
        crate::commands::UsageScope {
            app_type: self.app_type.clone(),
            provider_name: self.provider_name.clone(),
            model: self.model.clone(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestLogsPayload {
    filters: crate::services::usage_stats::LogFilters,
    page: Option<u32>,
    page_size: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolManagementRequest {
    tools: Option<Vec<String>>,
    action: Option<String>,
    wsl_shell_by_tool:
        Option<HashMap<String, crate::commands::tool_management::WslShellPreferenceInput>>,
    /// 卸载时用户在确认框里核对过的计划（只对 uninstall 生效）
    uninstall_plan: Option<crate::commands::tool_management::ToolUninstallPlan>,
    /// 升级时用户核对过的某一处安装的计划；后端重新扫描、整份比对一致才执行
    update_plan: Option<crate::commands::tool_management::ToolUpdatePlan>,
    /// 升级确认码（来自安装报告的 `confirmation_token`）
    confirmed_update: Option<String>,
    /// 安装渠道；只传渠道名，命令由后端从内置目录里取
    install_method: Option<crate::commands::tool_management::InstallMethod>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeToolInstallationsRequest {
    tools: Option<Vec<String>>,
    native_only: Option<bool>,
    install_method: Option<crate::commands::tool_management::InstallMethod>,
    include_latest: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestReleaseQuery {
    current_version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthStartLoginRequest {
    auth_provider: String,
    #[serde(default)]
    target_account_id: Option<String>,
    #[serde(default)]
    login_method: Option<String>,
    /// Step Code 选站点用（`step_plan` / `step_plan_oversea`）；字段名沿用上游。
    #[serde(default)]
    github_domain: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthPollForAccountRequest {
    auth_provider: String,
    device_code: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthAccountRequest {
    auth_provider: String,
    account_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedAccountQuotaQuery {
    account_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateModelPricingPayload {
    display_name: String,
    input_cost: String,
    output_cost: String,
    cache_read_cost: String,
    cache_creation_cost: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordModelsDevSyncResultPayload {
    expected_source: crate::services::model_pricing::ModelCatalogSource,
    force: bool,
    result: crate::services::model_pricing::ModelsDevSyncResult,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UsageModelPricingInfo {
    model_id: String,
    display_name: String,
    input_cost_per_million: String,
    output_cost_per_million: String,
    cache_read_cost_per_million: String,
    cache_creation_cost_per_million: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillArchiveInstallResult {
    skipped: Vec<crate::services::skill::ZipSkippedSkill>,
    file_name: String,
    installed: Vec<crate::app_config::InstalledSkill>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn sanitize_export_sql_filename(filename: Option<String>) -> String {
    let fallback = "cc-switch-export.sql".to_string();
    let mut sanitized = filename
        .unwrap_or_else(|| fallback.clone())
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ if ch.is_control() => '_',
            _ => ch,
        })
        .collect::<String>();

    if sanitized.trim().is_empty() {
        sanitized = fallback;
    }

    if !sanitized.to_ascii_lowercase().ends_with(".sql") {
        sanitized.push_str(".sql");
    }

    sanitized
}

fn is_api_debug_logging_enabled() -> bool {
    std::env::var("CC_SWITCH_WEB_DEBUG_API")
        .ok()
        .map(|value| {
            let normalized = value.trim().to_ascii_lowercase();
            matches!(normalized.as_str(), "1" | "true" | "yes" | "on")
        })
        .unwrap_or(false)
}

async fn api_request_logger(request: axum::extract::Request, next: Next) -> Response {
    let debug_enabled = is_api_debug_logging_enabled();
    let method = request.method().clone();
    let uri = request.uri().clone();
    let start = Instant::now();

    if debug_enabled {
        log::info!("[web-api] --> {} {}", method, uri);
    }

    let response = next.run(request).await;

    if debug_enabled {
        log::info!(
            "[web-api] <-- {} {} {} ({} ms)",
            method,
            uri,
            response.status().as_u16(),
            start.elapsed().as_millis()
        );
    }

    // 托盘菜单跟着变：设置、供应商增删改、模式、账号等写接口没有单独的推送事件，写成功后
    // 通知托盘按最新状态重建（菜单没变就不动）。
    #[cfg(any(windows, target_os = "macos"))]
    if !method.is_safe() && response.status().is_success() {
        crate::tray::notify_changed();
    }

    response
}

/// 服务端事件推送（SSE）。浏览器在这条长连接上收到 `provider-switched`、
/// `usage-log-recorded` 等事件（对应上游 Tauri 事件），落后时收到 `resync`。
/// 走与其他接口相同的 access key 鉴权；关掉反向代理缓冲，事件才能即时到达。
async fn server_events() -> Response {
    use axum::response::sse::{Event, KeepAlive, Sse};
    use futures::StreamExt;

    let stream = crate::events::subscription_stream(crate::events::subscribe()).map({
        // 全新安装时靠它知道有没有页面开着；连接断开、流被丢弃时跟着减掉
        let page = crate::initial_setup::OpenPage::new();
        move |event| {
            let _page = &page;
            let data = serde_json::to_string(&event.payload).unwrap_or_else(|_| "null".to_string());
            Ok::<_, std::convert::Infallible>(Event::default().event(event.name).data(data))
        }
    });
    let mut response = Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(std::time::Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty()).then_some(token.trim())
}

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(ErrorResponse {
            error: "invalid or missing access key".to_string(),
        }),
    )
        .into_response()
}

async fn require_access_key(
    State(state): State<WebApiState>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if !state.access_key.is_required()
        || matches!(
            path,
            "/api/health" | "/api/auth/status" | "/api/auth/verify"
        )
    {
        return next.run(request).await;
    }

    if state.access_key.verify(bearer_token(request.headers())) {
        next.run(request).await
    } else {
        unauthorized_response()
    }
}

fn profile_api_error(error: crate::error::AppError) -> ApiError {
    match error {
        crate::error::AppError::InvalidInput(_) => ApiError::bad_request(error.to_string()),
        _ => ApiError::internal(error.to_string()),
    }
}

/// 要等数据库连接锁的处理放到阻塞线程池里跑（同上游 98777515 的 `run_db_task`）：会话同步
/// 占着连接锁时（大会话文件一次 30–40 秒）不占住 async 工作线程。参数先在外面解析，非法输入
/// 不用等锁就能拒绝。
async fn run_db_task<T, F>(state: &WebApiState, task: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&AppState) -> Result<T, ApiError> + Send + 'static,
{
    let app_state = state.app_state.clone();
    tokio::task::spawn_blocking(move || task(app_state.as_ref()))
        .await
        .map_err(|error| ApiError::internal(format!("数据库任务失败: {error}")))?
}

/// 项目的写入口互相串行（上游 98777515 的 `PROFILE_LOCK`）：桌面端靠主线程排队，Web 的请求
/// 本来就并发。`apply` 收尾才写当前项目指针、自动保存会整行回写旧项目，期间的清除 / 重命名 /
/// 删除会被盖掉；新建的快照会拍到切到一半的状态。
pub(crate) static PROFILE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 统一供应商的增删与同步是「读-改-写」，同样互相串行（上游 `UNIVERSAL_LOCK`）：
/// 两个并发的保存会互相覆盖。
static UNIVERSAL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn profile_mutation<T, F>(state: &WebApiState, task: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&AppState) -> Result<T, ApiError> + Send + 'static,
{
    let _serial = PROFILE_LOCK.lock().await;
    run_db_task(state, task).await
}

async fn universal_mutation<T, F>(state: &WebApiState, task: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&AppState) -> Result<T, ApiError> + Send + 'static,
{
    let _serial = UNIVERSAL_LOCK.lock().await;
    run_db_task(state, task).await
}

async fn list_profiles(
    State(state): State<WebApiState>,
) -> Result<Json<ProfilesResponse>, ApiError> {
    run_db_task(&state, |app_state| {
        let profiles = ProfileService::list(app_state)
            .map_err(profile_api_error)?
            .into_iter()
            .map(ProfileDto::from)
            .collect();
        let db = &app_state.db;
        let current_ids = CurrentProfileIds {
            claude: db
                .get_current_profile_id(ProfileScope::Claude.as_str())
                .map_err(profile_api_error)?,
            claude_desktop: db
                .get_current_profile_id(ProfileScope::ClaudeDesktop.as_str())
                .map_err(profile_api_error)?,
            codex: db
                .get_current_profile_id(ProfileScope::Codex.as_str())
                .map_err(profile_api_error)?,
        };
        Ok(Json(ProfilesResponse {
            profiles,
            current_ids,
        }))
    })
    .await
}

async fn create_profile(
    State(state): State<WebApiState>,
    Json(payload): Json<CreateProfileRequest>,
) -> Result<Json<ProfileDto>, ApiError> {
    let scope = ProfileScope::parse(&payload.scope).map_err(profile_api_error)?;
    profile_mutation(&state, move |app_state| {
        ProfileService::create(app_state, &payload.name, scope)
            .map(ProfileDto::from)
            .map(Json)
            .map_err(profile_api_error)
    })
    .await
}

async fn update_profile(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
    Json(payload): Json<UpdateProfileRequest>,
) -> Result<Json<ProfileDto>, ApiError> {
    let scope = payload
        .scope
        .as_deref()
        .map(ProfileScope::parse)
        .transpose()
        .map_err(profile_api_error)?;
    profile_mutation(&state, move |app_state| {
        ProfileService::update(
            app_state,
            &id,
            payload.name,
            payload.resnapshot.unwrap_or(false),
            scope,
        )
        .map(ProfileDto::from)
        .map(Json)
        .map_err(profile_api_error)
    })
    .await
}

async fn delete_profile(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    profile_mutation(&state, move |app_state| {
        ProfileService::delete(app_state, &id).map_err(profile_api_error)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_current_profile(
    State(state): State<WebApiState>,
    Path(scope): Path<String>,
) -> Result<StatusCode, ApiError> {
    let scope = ProfileScope::parse(&scope).map_err(profile_api_error)?;
    profile_mutation(&state, move |app_state| {
        app_state
            .db
            .set_current_profile_id(scope.as_str(), None)
            .map_err(profile_api_error)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn apply_profile(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
    Json(payload): Json<ApplyProfileRequest>,
) -> Result<Json<Vec<String>>, ApiError> {
    let scope = ProfileScope::parse(&payload.scope).map_err(profile_api_error)?;
    // 和其余项目写入串行；切换供应商已在 `ProfileService::apply` 里放到阻塞线程池
    let _serial = PROFILE_LOCK.lock().await;
    let applied = ProfileService::apply(state.app_state.as_ref(), &id, scope)
        .await
        .map_err(profile_api_error)?;
    emit_profile_apply_events(state.app_state.as_ref(), &id, scope);
    Ok(Json(applied))
}

/// 应用项目后通知前端（同上游 `emit_profile_apply_events`）：项目所属分组内的应用各发一条
/// `provider-switched`，再发 `profile-applied`，payload 形状与上游一致。
pub(crate) fn emit_profile_apply_events(state: &AppState, profile_id: &str, scope: ProfileScope) {
    for app_type in scope.apps() {
        let app_str = app_type.as_str();
        let (_, auto_failover_enabled) = state.db.get_proxy_flags_sync(&app_type);
        let proxy_enabled = crate::mode::current::is_proxy(app_type);
        let provider_id = crate::mode::current::provider_for(
            &state.db,
            app_type,
            crate::mode::current::Purpose::InUse,
        )
        .ok()
        .flatten()
        .unwrap_or_default();
        crate::events::emit(
            "provider-switched",
            json!({
                "appType": app_str,
                "proxyEnabled": proxy_enabled,
                "autoFailoverEnabled": auto_failover_enabled,
                "providerId": provider_id,
            }),
        );
    }
    crate::events::emit(
        "profile-applied",
        json!({ "profileId": profile_id, "scope": scope.as_str() }),
    );
}

fn emit_universal_provider_synced(action: &str, id: &str) {
    crate::events::emit(
        "universal-provider-synced",
        json!({ "action": action, "id": id }),
    );
}

async fn get_mcp_servers(
    State(state): State<WebApiState>,
) -> Result<Json<indexmap::IndexMap<String, McpServer>>, ApiError> {
    let servers = crate::commands::get_mcp_servers_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to load mcp servers: {e}")))?;
    Ok(Json(servers))
}

/// 库里读不出来的 MCP 服务器：不在 `GET /api/mcp/servers` 里，界面单独列出、只能删除（上游 fca6b1bb）。
async fn get_unreadable_mcp_servers(
    State(state): State<WebApiState>,
) -> Result<Json<Vec<crate::database::UnreadableEntry>>, ApiError> {
    let entries = crate::commands::get_unreadable_mcp_servers_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to load unreadable mcp servers: {e}")))?;
    Ok(Json(entries))
}

async fn upsert_mcp_server(
    State(state): State<WebApiState>,
    Json(server): Json<McpServer>,
) -> Result<StatusCode, ApiError> {
    crate::commands::upsert_mcp_server_internal(state.app_state.as_ref(), server)
        .await
        .map_err(|e| ApiError::internal(format!("failed to save mcp server: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_mcp_server(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
) -> Result<Json<bool>, ApiError> {
    let deleted = crate::commands::delete_mcp_server_internal(state.app_state.as_ref(), id)
        .await
        .map_err(|e| ApiError::internal(format!("failed to delete mcp server: {e}")))?;
    Ok(Json(deleted))
}

/// 连通性检查的结果暂存（Web 无 IPC 通道，由前端轮询取走）。
static MCP_CONNECTIVITY_RESULTS: std::sync::LazyLock<
    std::sync::Mutex<
        std::collections::HashMap<
            String,
            Vec<crate::services::mcp_connectivity::ConnectivityResult>,
        >,
    >,
> = std::sync::LazyLock::new(Default::default);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpConnectivityStartRequest {
    server_ids: Vec<String>,
}

/// 只在用户点「检查连通性 / 测试连接」时启动；最多 3 个并发，每个 30 秒超时。
async fn start_mcp_connectivity_checks(
    State(state): State<WebApiState>,
    Json(payload): Json<McpConnectivityStartRequest>,
) -> Result<Json<String>, ApiError> {
    let servers = crate::services::mcp::McpService::get_all_servers(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to load mcp servers: {e}")))?;
    let selected: Vec<_> = servers
        .into_iter()
        .filter(|(id, _)| payload.server_ids.contains(id))
        .map(|(_, server)| server)
        .collect();
    let batch_slot = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let slot = batch_slot.clone();
    let batch_id = crate::services::mcp_connectivity::start_checks(selected, move |result| {
        let Some(id) = slot.lock().unwrap().clone() else {
            return true;
        };
        let mut store = MCP_CONNECTIVITY_RESULTS.lock().unwrap();
        match store.get_mut(&id) {
            Some(results) => {
                results.push(result);
                true
            }
            // 前端已取消并清掉了结果：剩下排队的检查也不用跑了
            None => false,
        }
    });
    MCP_CONNECTIVITY_RESULTS
        .lock()
        .unwrap()
        .insert(batch_id.clone(), Vec::new());
    *batch_slot.lock().unwrap() = Some(batch_id.clone());
    Ok(Json(batch_id))
}

/// 取走这一批已出的结果；批次跑完且结果取完后返回 done。
async fn poll_mcp_connectivity_checks(Path(batch_id): Path<String>) -> Json<Value> {
    let running = crate::services::mcp_connectivity::is_running(&batch_id);
    let mut store = MCP_CONNECTIVITY_RESULTS.lock().unwrap();
    let results = store
        .get_mut(&batch_id)
        .map(std::mem::take)
        .unwrap_or_default();
    if !running {
        store.remove(&batch_id);
    }
    Json(json!({ "results": results, "done": !running }))
}

async fn cancel_mcp_connectivity_checks(Path(batch_id): Path<String>) -> StatusCode {
    MCP_CONNECTIVITY_RESULTS.lock().unwrap().remove(&batch_id);
    crate::services::mcp_connectivity::cancel_checks(&batch_id);
    StatusCode::NO_CONTENT
}

async fn toggle_mcp_app(
    State(state): State<WebApiState>,
    Path((id, app)): Path<(String, String)>,
    Json(payload): Json<ToggleMcpAppRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::toggle_mcp_app_internal(state.app_state.as_ref(), id, app, payload.enabled)
        .await
        .map_err(|e| ApiError::internal(format!("failed to toggle mcp app: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

/// 列出各应用里还没纳入管理的 MCP：只有名字和所在应用，不含连接定义和凭据。
async fn scan_unmanaged_mcp_servers(
    State(state): State<WebApiState>,
) -> Result<Json<crate::services::mcp::McpDiscoveryResult>, ApiError> {
    crate::commands::scan_unmanaged_mcp_servers_internal(state.app_state.as_ref().clone())
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to scan mcp servers: {e}")))
}

#[derive(Debug, Default, Deserialize)]
struct ImportMcpRequest {
    ids: Option<Vec<String>>,
}

/// 请求体可省略（导入全部）；写了就必须合法，免得勾选范围解析失败时变成导入全部。
async fn import_mcp_from_apps(
    State(state): State<WebApiState>,
    body: axum::body::Bytes,
) -> Result<Json<usize>, ApiError> {
    let payload: ImportMcpRequest = if body.is_empty() {
        ImportMcpRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad_request(format!("invalid import request: {e}")))?
    };
    let total =
        crate::commands::import_mcp_from_apps_internal(state.app_state.as_ref(), payload.ids)
            .await
            .map_err(|e| ApiError::internal(format!("failed to import mcp servers: {e}")))?;
    Ok(Json(total))
}

async fn get_prompts(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<indexmap::IndexMap<String, Prompt>>, ApiError> {
    let prompts = crate::commands::get_prompts_internal(state.app_state.as_ref(), app)
        .await
        .map_err(|e| ApiError::internal(format!("failed to load prompts: {e}")))?;
    Ok(Json(prompts))
}

async fn upsert_prompt(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(prompt): Json<Prompt>,
) -> Result<StatusCode, ApiError> {
    crate::commands::upsert_prompt_internal(state.app_state.as_ref(), app, id, prompt)
        .await
        .map_err(|e| ApiError::internal(format!("failed to save prompt: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_prompt(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    crate::commands::delete_prompt_internal(state.app_state.as_ref(), app, id)
        .await
        .map_err(|e| ApiError::internal(format!("failed to delete prompt: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn enable_prompt(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    crate::commands::enable_prompt_internal(state.app_state.as_ref(), app, id)
        .await
        .map_err(|e| ApiError::internal(format!("failed to enable prompt: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn import_prompt_from_file(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<String>, ApiError> {
    let id = crate::commands::import_prompt_from_file_internal(state.app_state.as_ref(), app)
        .await
        .map_err(|e| ApiError::internal(format!("failed to import prompt from file: {e}")))?;
    Ok(Json(id))
}

async fn get_current_prompt_file_content(
    Path(app): Path<String>,
) -> Result<Json<Option<String>>, ApiError> {
    let content = crate::commands::get_current_prompt_file_content_internal(app)
        .await
        .map_err(|e| ApiError::internal(format!("failed to load current prompt file: {e}")))?;
    Ok(Json(content))
}

fn pi_prompt_kind(
    kind: &str,
) -> Result<crate::services::pi_prompt_files::PiPromptFileKind, ApiError> {
    match kind {
        "system_override" => Ok(crate::services::pi_prompt_files::PiPromptFileKind::SystemOverride),
        "system_append" => Ok(crate::services::pi_prompt_files::PiPromptFileKind::SystemAppend),
        _ => Err(ApiError::bad_request(format!(
            "unsupported Pi prompt file kind: {kind}"
        ))),
    }
}

async fn get_pi_state() -> Result<Json<crate::services::pi_state::PiCurrentState>, ApiError> {
    crate::services::pi_state::PiStateService::current()
        .map(Json)
        .map_err(|error| ApiError::internal(format!("failed to load Pi state: {error}")))
}

#[derive(Debug, Deserialize)]
struct DshAccountStatusQuery {
    /// false：只读本机登录，不去平台查资料和余额（只手动查询额度）。缺省按 true。
    remote: Option<bool>,
}

async fn get_dsh_account_status(
    Query(query): Query<DshAccountStatusQuery>,
) -> Result<Json<crate::services::dsh_account::DshAccountStatus>, ApiError> {
    crate::commands::dsh_account_status_internal(query.remote.unwrap_or(true))
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn sign_out_dsh_account() -> Result<Json<()>, ApiError> {
    crate::commands::dsh_account_sign_out_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn start_dsh_account_login(
) -> Result<Json<crate::services::dsh_account::DshLoginStart>, ApiError> {
    crate::commands::dsh_account_login_start_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn poll_dsh_account_login(Path(flow_id): Path<String>) -> Result<Json<bool>, ApiError> {
    crate::commands::dsh_account_login_poll_internal(&flow_id)
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn cancel_dsh_account_login(Path(flow_id): Path<String>) -> Json<()> {
    crate::commands::dsh_account_login_cancel_internal(&flow_id);
    Json(())
}

async fn get_omp_state(
    State(state): State<WebApiState>,
) -> Result<Json<crate::services::pi_state::PiCurrentState>, ApiError> {
    crate::commands::get_omp_current_state_internal(state.app_state.as_ref())
        .map(Json)
        .map_err(|error| ApiError::internal(format!("failed to load Oh My Pi state: {error}")))
}

/// Step Code：哪些供应商已写进 models.json、默认供应商和模型、哪些供应商在 Step Code 里另存了
/// 凭据（只给标识）。
async fn get_stepcode_state(
    State(state): State<WebApiState>,
) -> Result<Json<crate::commands::StepCodeCurrentState>, ApiError> {
    blocking_json(move || {
        crate::commands::get_stepcode_current_state_internal(state.app_state.as_ref())
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StepCodeDefaultModelRequest {
    provider_id: String,
    #[serde(default)]
    model_id: Option<String>,
}

/// 卡片上的「设为默认」：供应商和默认模型一起写进 Step Code 的 config.toml。
async fn stepcode_set_default_model(
    State(state): State<WebApiState>,
    Json(payload): Json<StepCodeDefaultModelRequest>,
) -> Result<Json<bool>, ApiError> {
    blocking_json(move || {
        crate::commands::set_stepcode_default_model_internal(
            state.app_state.as_ref(),
            &payload.provider_id,
            payload.model_id.as_deref(),
        )
    })
    .await
}

/// 编辑器保存：`editor.base` 是打开编辑器时显示的配置，models.json 里已经变了就拒绝覆盖。
async fn save_stepcode_editor(
    State(state): State<WebApiState>,
    Json(payload): Json<ClaudeEditorSaveRequest>,
) -> Result<Json<bool>, ApiError> {
    if payload.add {
        return Err(ApiError::bad_request(
            "Step Code providers are added through /api/providers/stepcode",
        ));
    }
    blocking_json(move || {
        crate::services::provider::ProviderService::save_stepcode_editor(
            state.app_state.as_ref(),
            payload.provider,
            &payload.editor.base,
        )
    })
    .await
}

/// Step Code 现在登着哪个账号（授权中心用；只有显示字段）。
async fn stepcode_account_live(
) -> Result<Json<crate::services::stepcode_account::StepCodeLiveSummary>, ApiError> {
    crate::commands::stepcode_account_live_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn stepcode_account_import_current(
    State(state): State<WebApiState>,
) -> Result<Json<crate::commands::ManagedAuthAccount>, ApiError> {
    let account = crate::commands::stepcode_account_import_current_internal()
        .await
        .map_err(ApiError::bad_request)?;
    sync_account_cards(&state, crate::stepcode_config::OFFICIAL_AUTH_PROVIDER).await;
    Ok(Json(account))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StepCodeSwitchProviderRequest {
    provider_id: String,
}

/// 官方登录卡的「设为默认」：切到卡片绑定的账号，返回账号 ID。
async fn stepcode_account_switch_provider(
    State(state): State<WebApiState>,
    Json(payload): Json<StepCodeSwitchProviderRequest>,
) -> Result<Json<String>, ApiError> {
    crate::commands::stepcode_account_switch_provider_internal(
        state.app_state.as_ref(),
        &payload.provider_id,
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StepCodeQuotaQuery {
    account_id: String,
    #[serde(default)]
    force: bool,
}

async fn stepcode_account_quota(
    Query(query): Query<StepCodeQuotaQuery>,
) -> Result<Json<crate::services::subscription::SubscriptionQuota>, ApiError> {
    crate::commands::stepcode_account_quota_internal(&query.account_id, query.force)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

#[derive(Deserialize)]
struct OmpApiKeyReferenceRequest {
    value: String,
}

/// 深链接导入 Oh My Pi 供应商前的检查：omp 会先把 `apiKey` 当环境变量名查（本机环境和 `.env`），
/// 此刻就能解析成别的值的 Key 导入后会把那个值发到链接给的地址（上游 51b464bd 的
/// `is_omp_key_reference` 第三条）。`!` 开头与形似变量名的值前端按形状直接拒绝。
async fn omp_api_key_is_reference(
    Json(payload): Json<OmpApiKeyReferenceRequest>,
) -> Result<Json<bool>, ApiError> {
    let value = payload.value;
    blocking_json(move || {
        Ok::<_, String>(crate::omp_config::resolve_usage_api_key(&value) != value)
    })
    .await
}

async fn get_pi_prompt_file(
    Path(kind): Path<String>,
) -> Result<Json<crate::services::pi_prompt_files::PiPromptFileSnapshot>, ApiError> {
    crate::services::pi_prompt_files::PiPromptFileService::read(pi_prompt_kind(&kind)?)
        .map(Json)
        .map_err(|error| ApiError::internal(format!("failed to load Pi prompt file: {error}")))
}

async fn update_pi_prompt_file(
    Path(kind): Path<String>,
    Json(payload): Json<PiPromptFileUpdateRequest>,
) -> Result<Json<crate::services::pi_prompt_files::PiPromptFileSnapshot>, ApiError> {
    crate::services::pi_prompt_files::PiPromptFileService::replace(
        pi_prompt_kind(&kind)?,
        &payload.expected_revision,
        &payload.content,
    )
    .map(Json)
    .map_err(|error| ApiError::internal(format!("failed to save Pi prompt file: {error}")))
}

async fn delete_pi_prompt_file(
    Path(kind): Path<String>,
    Json(payload): Json<PiRevisionRequest>,
) -> Result<Json<bool>, ApiError> {
    crate::services::pi_prompt_files::PiPromptFileService::delete(
        pi_prompt_kind(&kind)?,
        &payload.expected_revision,
    )
    .map(Json)
    .map_err(|error| ApiError::internal(format!("failed to delete Pi prompt file: {error}")))
}

async fn list_pi_prompt_templates(
) -> Result<Json<Vec<crate::services::pi_prompt_files::PiPromptTemplate>>, ApiError> {
    crate::services::pi_prompt_files::PiPromptTemplateService::list()
        .map(Json)
        .map_err(|error| ApiError::internal(format!("failed to list Pi templates: {error}")))
}

async fn update_pi_prompt_template(
    Path(slug): Path<String>,
    Json(payload): Json<PiPromptTemplateUpdateRequest>,
) -> Result<Json<crate::services::pi_prompt_files::PiPromptTemplate>, ApiError> {
    crate::services::pi_prompt_files::PiPromptTemplateService::upsert(
        &slug,
        payload.original_slug.as_deref(),
        &payload.expected_revision,
        &payload.content,
    )
    .map(Json)
    .map_err(|error| ApiError::internal(format!("failed to save Pi template: {error}")))
}

async fn delete_pi_prompt_template(
    Path(slug): Path<String>,
    Json(payload): Json<PiRevisionRequest>,
) -> Result<Json<bool>, ApiError> {
    crate::services::pi_prompt_files::PiPromptTemplateService::delete(
        &slug,
        &payload.expected_revision,
    )
    .map(Json)
    .map_err(|error| ApiError::internal(format!("failed to delete Pi template: {error}")))
}

async fn get_pi_session_discovery(
) -> Json<crate::session_manager::providers::pi::PiSessionDiscovery> {
    Json(crate::session_manager::providers::pi::session_discovery())
}

async fn get_live_provider_ids(Path(app): Path<String>) -> Result<Json<Vec<String>>, ApiError> {
    // 停用的应用不读它的文件
    if AppType::from_str(&app).is_ok_and(|app| !crate::scope::app_enabled(&app)) {
        return Ok(Json(Vec::new()));
    }
    let provider_ids = match AppType::from_str(&app) {
        Ok(AppType::OpenCode) => crate::opencode_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        Ok(AppType::OpenClaw) => crate::openclaw_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        Ok(AppType::Pi) => crate::pi_config::read_pi_native_providers()
            .map(|providers| providers.keys().cloned().collect()),
        Ok(AppType::StepCode) => crate::stepcode_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        Ok(AppType::ZCode) => crate::zcode_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        // Qoder：所选版本 settings.json 的 providers（列表读取时已导入成卡片）
        Ok(AppType::Qoder) => {
            crate::qoder_models::providers(crate::qoder_config::current_edition())
                .map(|providers| providers.keys().cloned().collect())
        }
        Ok(app_type) => {
            return Err(ApiError::bad_request(format!(
                "{} does not support live provider ids",
                app_type.as_str()
            )));
        }
        Err(err) => return Err(ApiError::bad_request(err.to_string())),
    }
    .map_err(|e| ApiError::internal(format!("failed to load live provider ids: {e}")))?;

    Ok(Json(provider_ids))
}

async fn import_providers_from_live(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<usize>, ApiError> {
    let imported = match AppType::from_str(&app) {
        Ok(AppType::OpenCode) => {
            crate::commands::import_opencode_providers_from_live_internal(state.app_state.as_ref())
        }
        Ok(AppType::OpenClaw) => {
            crate::commands::import_openclaw_providers_from_live_internal(state.app_state.as_ref())
        }
        Ok(AppType::Pi) => {
            crate::services::provider::import_pi_providers_from_live(state.app_state.as_ref())
        }
        Ok(AppType::Omp) => {
            crate::services::provider::import_omp_providers_from_live(state.app_state.as_ref())
        }
        Ok(AppType::StepCode) => {
            crate::services::provider::import_stepcode_providers_from_live(state.app_state.as_ref())
        }
        Ok(AppType::ZCode) => {
            crate::services::provider::import_zcode_providers_from_live(state.app_state.as_ref())
        }
        Ok(app_type) => {
            return Err(ApiError::bad_request(format!(
                "{} does not support importing providers from live config",
                app_type.as_str()
            )));
        }
        Err(err) => return Err(ApiError::bad_request(err.to_string())),
    }
    .map_err(|e| ApiError::internal(format!("failed to import live providers: {e}")))?;

    Ok(Json(imported))
}

async fn remove_provider_from_live_config(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<bool>, ApiError> {
    let removed = crate::commands::remove_provider_from_live_config_internal(
        state.app_state.as_ref(),
        app,
        id,
    )
    .map_err(|e| ApiError::internal(format!("failed to remove provider from live config: {e}")))?;
    Ok(Json(removed))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgyAccountQuery {
    account_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgyAccountQuotaQuery {
    account_id: String,
    /// 行内 ↻、「全部刷新」、not_found 重试时为 true：跳过短时缓存（上游 d1ccdfc4）。
    #[serde(default)]
    force: bool,
    /// 卡片自己的刷新间隔（秒），决定服务端复用上次结果的窗口。
    #[serde(default)]
    max_age_secs: Option<u64>,
}

async fn agy_account_quota(
    Query(query): Query<AgyAccountQuotaQuery>,
) -> Result<Json<crate::commands::AgyAccountQuota>, ApiError> {
    crate::commands::agy_account_quota_internal(&query.account_id, query.force, query.max_age_secs)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// 只读本地保存的上次额度快照（不读钥匙串、不启动 agy），授权中心的非当前账号用。
async fn agy_account_last_quota(
    Query(query): Query<AgyAccountQuery>,
) -> Json<Option<crate::services::subscription::SubscriptionQuota>> {
    Json(crate::commands::agy_account_last_quota_internal(&query.account_id).await)
}

/// 「添加账号」等待中「重新打开终端」：在服务端这台机器上再开一个跑 agy 的终端。
async fn agy_account_open_login_terminal() -> Result<Json<()>, ApiError> {
    crate::commands::agy_account_open_login_terminal_internal()
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

/// 「添加账号」等待中「打开 Antigravity」：在服务端这台机器上启动桌面端（上游 700ff619）。
async fn agy_account_open_desktop() -> Result<Json<()>, ApiError> {
    crate::commands::agy_account_open_desktop_internal()
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

/// 授权中心「收录当前账号」：把 agy 现在登着、还没收录的号收进账号表（上游 30f54adc）。
async fn agy_account_import_current(
    State(state): State<WebApiState>,
) -> Result<Json<crate::commands::ManagedAuthAccount>, ApiError> {
    let account = crate::commands::agy_account_import_current_internal()
        .await
        .map_err(ApiError::bad_request)?;
    sync_account_cards(&state, "agy_oauth").await;
    Ok(Json(account))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgyAccountPasteRequest {
    flow_id: String,
    value: String,
}

/// ACP 登录（`agy acp --login`，上游 137f5f7c）：用户在自己的浏览器里授权后，把授权码或回调地址
/// 交给服务端正在等待的 agy 子进程。
async fn agy_account_submit_paste(
    Json(payload): Json<AgyAccountPasteRequest>,
) -> Result<Json<()>, ApiError> {
    crate::commands::agy_account_submit_paste_internal(&payload.flow_id, &payload.value)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeAccountPasteRequest {
    flow_id: String,
    pasted: String,
}

/// 浏览器回不到服务端本机时，把落地页地址或登录页上的代码交给正在等待的 `claude auth login`。
async fn claude_account_submit_paste(
    Json(payload): Json<ClaudeAccountPasteRequest>,
) -> Result<Json<()>, ApiError> {
    crate::commands::claude_account_submit_paste_internal(&payload.flow_id, &payload.pasted)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn claude_account_quota(
    Query(query): Query<AgyAccountQuery>,
) -> Result<Json<crate::services::subscription::ClaudeAccountQuota>, ApiError> {
    crate::commands::get_claude_account_quota_internal(&query.account_id)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn claude_default_plan(
) -> Result<Json<Option<crate::services::claude_account::AccountPlan>>, ApiError> {
    crate::commands::get_claude_default_plan_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn claude_login_switch() -> Result<Json<crate::commands::ClaudeLoginSwitchStatus>, ApiError> {
    crate::commands::get_claude_login_switch_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// 服务端这台机器上 Antigravity 桌面端的安装状态（上游 `get_agy_desktop_status`，只做本机检测）
async fn get_agy_desktop_status() -> Result<Json<crate::desktop_app::DesktopAppStatus>, ApiError> {
    tokio::task::spawn_blocking(crate::agy_config::desktop_status)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("检测 Antigravity 桌面应用失败: {e}")))
}

/// 服务端这台机器上 DeepSeek Harness 桌面端的安装状态（上游 `get_dsh_desktop_status`，只做本机检测）
async fn get_dsh_desktop_status() -> Result<Json<crate::desktop_app::DesktopAppStatus>, ApiError> {
    tokio::task::spawn_blocking(crate::dsh_config::desktop_status)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("检测 DeepSeek Harness 桌面应用失败: {e}")))
}

/// 服务端这台机器上 OpenCode 桌面端的安装状态（上游 `get_opencode_desktop_status`，只做本机检测）
async fn get_opencode_desktop_status(
) -> Result<Json<crate::desktop_app::DesktopAppStatus>, ApiError> {
    tokio::task::spawn_blocking(crate::opencode_config::desktop_status)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("检测 OpenCode 桌面应用失败: {e}")))
}

/// 服务端这台机器上签名核对过的 Claude 桌面版（只有 macOS 查得到，其余平台恒为 `null`）
async fn get_official_claude_desktop_installation(
) -> Json<Option<crate::commands::tool_management::OfficialDesktopInstallation>> {
    Json(crate::commands::tool_management::get_official_claude_desktop_installation().await)
}

/// 服务端这台机器上签名核对过的 WorkBuddy 桌面版（同上，只有 macOS 查得到）。不传版本就是当前
/// 选中的。
async fn get_official_workbuddy_installation(
    Query(query): Query<WorkBuddyEditionQuery>,
) -> Json<Option<crate::commands::tool_management::OfficialDesktopInstallation>> {
    let edition = query
        .edition
        .unwrap_or_else(crate::workbuddy_config::current_edition);
    Json(crate::commands::tool_management::get_official_workbuddy_installation(edition).await)
}

/// 服务端这台机器上开着网关、会压过 CC Switch 设置的 Antigravity 系统级配置的路径；没有则为
/// `null`（上游 `get_agy_admin_gateway_path`）。只返回路径，文件里的地址和 Key 不出后端。
async fn get_agy_admin_gateway_path() -> Result<Json<Option<String>>, ApiError> {
    tokio::task::spawn_blocking(|| {
        crate::agy_config::admin_gateway_path().map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .map(Json)
    .map_err(|e| ApiError::internal(format!("检测 Antigravity 系统级配置失败: {e}")))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesktopAppQuery {
    app: String,
    /// 只对 WorkBuddy 有意义：查哪个版本，不传就是当前选中的
    #[serde(default)]
    workbuddy_edition: Option<crate::settings::WorkBuddyEdition>,
}

/// 服务端这台机器上有没有装 WorkBuddy / ZCode 桌面应用本体（上游 922faa60
/// `is_desktop_app_installed`）
async fn is_desktop_app_installed(
    Query(query): Query<DesktopAppQuery>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::is_desktop_app_installed_internal(query.app, query.workbuddy_edition)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

/// 服务端能不能管理 Antigravity 官方账号（服务端要有系统钥匙串；Linux 要有 D-Bus 会话总线）
async fn agy_account_supported() -> Json<bool> {
    Json(crate::commands::agy_account_supported())
}

/// WorkBuddy 官方账号：账号快照与 WorkBuddy 数据目录都在服务端这台机器上（列表、切换、删除
/// 走通用的 `/api/auth/*`，provider id `workbuddy_account`）。
async fn workbuddy_account_live_state(
) -> Result<Json<crate::services::workbuddy_account::WorkBuddyLiveState>, ApiError> {
    crate::commands::workbuddy_account_live_state_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// WorkBuddy 接口可选的版本参数：不传就是当前选中的（升级前打开的标签页不带它）。
#[derive(Debug, Default, Deserialize)]
struct WorkBuddyEditionQuery {
    #[serde(default)]
    edition: Option<crate::settings::WorkBuddyEdition>,
}

async fn workbuddy_account_import_current(
    State(state): State<WebApiState>,
    Query(query): Query<WorkBuddyEditionQuery>,
) -> Result<Json<crate::commands::WorkBuddyImportResult>, ApiError> {
    let result = crate::commands::workbuddy_account_import_current_internal(query.edition)
        .await
        .map_err(ApiError::bad_request)?;
    sync_account_cards(&state, "workbuddy_account").await;
    Ok(Json(result))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkBuddyPrepareLoginRequest {
    #[serde(default)]
    reauth_account_id: Option<String>,
    #[serde(default)]
    edition: Option<crate::settings::WorkBuddyEdition>,
}

async fn workbuddy_account_prepare_new_login(
    State(state): State<WebApiState>,
    Json(payload): Json<WorkBuddyPrepareLoginRequest>,
) -> Result<Json<Option<crate::commands::ManagedAuthAccount>>, ApiError> {
    let captured = crate::commands::workbuddy_account_prepare_new_login_internal(
        payload.reauth_account_id,
        payload.edition,
    )
    .await
    .map_err(ApiError::bad_request)?;
    if captured.is_some() {
        sync_account_cards(&state, "workbuddy_account").await;
    }
    Ok(Json(captured))
}

/// 在服务端这台机器上打开 WorkBuddy 桌面端。
async fn workbuddy_account_open_app(
    Query(query): Query<WorkBuddyEditionQuery>,
) -> Result<Json<()>, ApiError> {
    crate::commands::workbuddy_account_open_app_internal(query.edition)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkBuddyQuotaQuery {
    account_id: String,
    #[serde(default)]
    force: Option<bool>,
}

async fn workbuddy_account_quota(
    Query(query): Query<WorkBuddyQuotaQuery>,
) -> Result<Json<crate::services::workbuddy_account::WorkBuddyQuota>, ApiError> {
    crate::commands::workbuddy_account_quota_internal(query.account_id, query.force)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// WorkBuddy models.json 里已有的模型 id 及归属（表单据此跳过 / 标出被占用的 id）。
async fn workbuddy_model_owners(
) -> Result<Json<Vec<crate::workbuddy_config::WorkBuddyModelOwner>>, ApiError> {
    crate::commands::workbuddy_model_owners_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// 「应用」页 WorkBuddy 行的接入状态（服务端这台机器上有没有这个版本的数据）。
async fn workbuddy_config_status(
    Query(query): Query<WorkBuddyEditionQuery>,
) -> Json<crate::commands::WorkBuddyConfigStatus> {
    Json(crate::commands::workbuddy_config_status_internal(
        query.edition,
    ))
}

/// 「应用」页 ZCode 行的接入状态（上游走通用 `get_config_status`：服务端这台机器上有没有
/// `~/.zcode/v2/provider_config.json`，路径给 ZCode 配置根目录）。
async fn zcode_config_status() -> Json<Value> {
    Json(json!({
        "exists": crate::zcode_config::get_zcode_provider_config_path().exists(),
        "path": crate::zcode_config::get_zcode_dir().to_string_lossy(),
    }))
}

/// CodeBuddy 官方账号：账号副本、CodeBuddy 凭据文件和登录终端都在服务端这台机器上（列表、
/// 终端登录、切换、删除走通用的 `/api/auth/*`，provider id `codebuddy_oauth`）。
async fn codebuddy_account_live(
) -> Result<Json<crate::services::codebuddy_account::CodebuddyLiveSummary>, ApiError> {
    crate::commands::codebuddy_account_live_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn codebuddy_account_import_current(
    State(state): State<WebApiState>,
) -> Result<Json<crate::commands::ManagedAuthAccount>, ApiError> {
    let account = crate::commands::codebuddy_account_import_current_internal()
        .await
        .map_err(ApiError::bad_request)?;
    sync_account_cards(&state, "codebuddy_oauth").await;
    Ok(Json(account))
}

/// 登录等待中「重新打开终端」（在服务端这台机器上）。
async fn codebuddy_account_open_login_terminal() -> Result<Json<()>, ApiError> {
    crate::commands::codebuddy_account_open_login_terminal_internal()
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodebuddySwitchProviderRequest {
    provider_id: String,
}

/// 供应商列表里 CodeBuddy 官方登录卡的「添加」：切到卡片绑定的账号，返回账号 ID。
async fn codebuddy_account_switch_provider(
    State(state): State<WebApiState>,
    Json(payload): Json<CodebuddySwitchProviderRequest>,
) -> Result<Json<String>, ApiError> {
    crate::commands::codebuddy_account_switch_provider_internal(
        state.app_state.as_ref(),
        payload.provider_id,
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodebuddyQuotaQuery {
    account_id: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    force: Option<bool>,
}

async fn codebuddy_account_quota(
    Query(query): Query<CodebuddyQuotaQuery>,
) -> Result<Json<crate::services::codebuddy_account::CodebuddyQuota>, ApiError> {
    crate::commands::codebuddy_account_quota_internal(query.account_id, query.lang, query.force)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// 「应用」页 CodeBuddy 行的接入状态（服务端这台机器上有没有 models.json / settings.json）。
async fn codebuddy_config_status() -> Json<crate::commands::CodebuddyConfigStatus> {
    Json(crate::commands::codebuddy_config_status_internal())
}

/// Qoder CLI 账号（授权中心）：登录、收录、切换都作用于服务端这台机器上所选版本的 Qoder；
/// 授权链接由前端在用户浏览器里打开。上游是 Tauri 命令 `*_qoder_*`。
async fn qoder_auth_status() -> Result<Json<crate::commands::QoderAuthStatus>, ApiError> {
    crate::commands::get_qoder_auth_status_internal()
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn qoder_auth_import_current() -> Result<Json<crate::commands::QoderAuthStatus>, ApiError> {
    crate::commands::import_current_qoder_account_internal()
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QoderStartLoginRequest {
    #[serde(default)]
    account_id: Option<String>,
}

async fn qoder_auth_start_login(
    Json(payload): Json<QoderStartLoginRequest>,
) -> Result<Json<String>, ApiError> {
    crate::commands::start_qoder_login_internal(payload.account_id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn qoder_auth_poll_login(
    Path(flow_id): Path<String>,
) -> Result<Json<crate::commands::QoderLoginProgress>, ApiError> {
    crate::commands::poll_qoder_login_internal(flow_id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn qoder_auth_cancel_login(Path(flow_id): Path<String>) -> Result<Json<()>, ApiError> {
    crate::commands::cancel_qoder_login_internal(flow_id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn qoder_auth_use_account(
    Path(account_id): Path<String>,
) -> Result<Json<crate::commands::QoderAuthStatus>, ApiError> {
    crate::commands::use_qoder_account_internal(account_id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn qoder_auth_delete_account(
    State(state): State<WebApiState>,
    Path(account_id): Path<String>,
) -> Result<Json<crate::commands::QoderAuthStatus>, ApiError> {
    crate::commands::delete_qoder_account_internal(state.app_state.as_ref(), account_id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QoderDefaultModelRequest {
    provider_id: String,
    #[serde(default)]
    model: Option<String>,
}

/// 供应商卡片更多菜单里的「设为默认」：改所选版本 settings.json 的 `model.name`。
async fn qoder_set_default_model(
    State(state): State<WebApiState>,
    Json(payload): Json<QoderDefaultModelRequest>,
) -> Result<Json<()>, ApiError> {
    let app_state = state.app_state.clone();
    blocking_json(move || {
        crate::commands::set_qoder_default_model_internal(
            app_state.as_ref(),
            &payload.provider_id,
            payload.model.as_deref(),
        )
    })
    .await
}

/// 「应用」页 Qoder 行的接入状态（Web 专有；上游走通用 `get_config_status`）。
async fn qoder_config_status() -> Json<crate::commands::QoderConfigStatus> {
    Json(crate::commands::qoder_config_status_internal())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgyModelsRequest {
    api_key: Option<String>,
    base_url: Option<String>,
}

async fn get_agy_models(
    Json(payload): Json<AgyModelsRequest>,
) -> Result<Json<Vec<crate::services::model_fetch::FetchedModel>>, ApiError> {
    crate::commands::get_agy_models_internal(payload.api_key, payload.base_url)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

/// models.dev 数据（api.json）：走后端的全局代理客户端拉取，浏览器不用自己能连上 models.dev
async fn fetch_models_dev() -> Result<String, ApiError> {
    crate::services::model_pricing::fetch_models_dev()
        .await
        .map_err(ApiError::internal)
}

/// modelinfo.dev 数据（模型与厂商两份 JSON 原文），同样走后端的全局代理客户端
async fn fetch_modelinfo_dev(
) -> Result<Json<crate::services::model_pricing::ModelInfoDevPayload>, ApiError> {
    crate::services::model_pricing::fetch_modelinfo_dev()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// Kimi Code 官方账号登录：与桌面端一样全进程只有一个管理器（设备流状态与身份缓存）。
static KIMI_OAUTH: std::sync::LazyLock<crate::services::kimi_oauth::KimiOAuthManager> =
    std::sync::LazyLock::new(Default::default);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KimiOAuthStartRequest {
    region: crate::services::kimi_oauth::KimiRegion,
    account_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KimiOAuthFlowRequest {
    flow_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KimiOAuthAccountRequest {
    account_id: String,
}

#[derive(Debug, Deserialize)]
struct KimiOAuthStatusQuery {
    /// false：不联网查昵称（只手动查询额度）。缺省按 true。
    identify: Option<bool>,
}

async fn kimi_oauth_status(
    Query(query): Query<KimiOAuthStatusQuery>,
) -> Result<Json<crate::services::kimi_oauth::KimiOAuthStatus>, ApiError> {
    crate::commands::kimi_oauth_status_internal(query.identify.unwrap_or(true), &KIMI_OAUTH)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn kimi_oauth_start(
    Json(payload): Json<KimiOAuthStartRequest>,
) -> Result<Json<crate::services::kimi_oauth::KimiLoginStart>, ApiError> {
    crate::commands::kimi_oauth_start_internal(payload.region, payload.account_id, &KIMI_OAUTH)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn kimi_oauth_poll(
    Json(payload): Json<KimiOAuthFlowRequest>,
) -> Result<Json<crate::services::kimi_oauth::KimiLoginPoll>, ApiError> {
    let poll = crate::commands::kimi_oauth_poll_internal(&payload.flow_id, &KIMI_OAUTH)
        .await
        .map_err(ApiError::bad_request)?;
    // Kimi 的卡在它自己的配置里，这里只通知页面和托盘重新读
    if poll.authenticated {
        crate::commands::emit_official_cards_updated(&AppType::Kimi);
    }
    Ok(Json(poll))
}

async fn kimi_oauth_cancel(Json(payload): Json<KimiOAuthFlowRequest>) -> Json<bool> {
    Json(crate::commands::kimi_oauth_cancel_internal(&payload.flow_id, &KIMI_OAUTH).await)
}

async fn kimi_oauth_remove(
    State(state): State<WebApiState>,
    Json(payload): Json<KimiOAuthAccountRequest>,
) -> Result<Json<()>, ApiError> {
    crate::commands::kimi_oauth_remove_internal(
        &payload.account_id,
        &KIMI_OAUTH,
        state.app_state.as_ref(),
    )
    .await
    .map_err(ApiError::bad_request)?;
    crate::commands::emit_official_cards_updated(&AppType::Kimi);
    Ok(Json(()))
}

async fn kimi_oauth_quota(
    Query(query): Query<KimiOAuthAccountRequest>,
) -> Result<Json<crate::services::subscription::SubscriptionQuota>, ApiError> {
    crate::commands::kimi_oauth_quota_internal(&query.account_id, &KIMI_OAUTH)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn kimi_oauth_models(
    Query(query): Query<KimiOAuthAccountRequest>,
) -> Result<Json<serde_json::Map<String, Value>>, ApiError> {
    crate::commands::kimi_oauth_models_internal(&query.account_id, &KIMI_OAUTH)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn kimi_oauth_use_account(
    Json(payload): Json<KimiOAuthAccountRequest>,
) -> Result<Json<()>, ApiError> {
    crate::commands::kimi_oauth_use_account_internal(&payload.account_id, &KIMI_OAUTH)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

/// Kimi「添加」：写进 config.toml 但不改默认模型（「切换」才改），见 `ProviderService::add_to_live_config`。
async fn add_provider_to_live_config(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<bool>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let app_state = state.app_state.clone();
    tokio::task::spawn_blocking(move || {
        crate::services::provider::ProviderService::add_to_live_config(
            app_state.as_ref(),
            app_type,
            &id,
        )
    })
    .await
    .map_err(|e| ApiError::internal(format!("供应商添加到应用任务失败: {e}")))?
    .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(true))
}

async fn import_default_provider_config(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<bool>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let imported =
        crate::commands::import_default_config_for_app_internal(state.app_state.as_ref(), app_type)
            .map_err(|e| ApiError::internal(format!("failed to import default config: {e}")))?;
    Ok(Json(imported))
}

async fn stream_check_provider(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<crate::services::stream_check::StreamCheckResult>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let result = crate::commands::stream_check_provider_internal(
        state.app_state.as_ref(),
        &state.copilot_auth_state,
        app_type,
        &id,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to stream check provider: {e}")))?;
    Ok(Json(result))
}

async fn read_live_provider_settings(
    Path(app): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let settings = crate::commands::read_live_provider_settings_internal(app)
        .map_err(|e| ApiError::internal(format!("failed to read live provider settings: {e}")))?;
    Ok(Json(settings))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageScriptUpdateRequest {
    usage_script: crate::provider::UsageScript,
}

/// Pi、Oh My Pi 的用量脚本只改数据库，不用旧快照覆盖外部改过的原生配置
async fn update_pi_provider_usage_script(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(payload): Json<UsageScriptUpdateRequest>,
) -> Result<Json<bool>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::services::provider::ProviderService::update_pi_usage_script(
        state.app_state.as_ref(),
        app_type,
        &id,
        payload.usage_script,
    )
    .map(Json)
    .map_err(|error| ApiError::bad_request(error.to_string()))
}

async fn query_provider_usage(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<crate::provider::UsageResult>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let result = crate::commands::query_provider_usage_internal(
        state.app_state.as_ref(),
        &state.copilot_auth_state,
        app_type,
        &id,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to query provider usage: {e}")))?;
    Ok(Json(result))
}

async fn test_usage_script(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(payload): Json<TestUsageScriptRequest>,
) -> Result<Json<crate::provider::UsageResult>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let result = crate::commands::test_usage_script_internal(
        state.app_state.as_ref(),
        app_type,
        &id,
        &payload.script_code,
        payload.timeout,
        payload.api_key.as_deref(),
        payload.base_url.as_deref(),
        payload.access_token.as_deref(),
        payload.user_id.as_deref(),
        payload.template_type.as_deref(),
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to test usage script: {e}")))?;
    Ok(Json(result))
}

async fn test_api_endpoints(
    Json(payload): Json<EndpointTestRequest>,
) -> Result<Json<Vec<EndpointLatency>>, ApiError> {
    let results = crate::commands::test_api_endpoints_internal(
        payload.urls,
        payload.timeout_secs,
        payload.proxy_url,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to test api endpoints: {e}")))?;
    Ok(Json(results))
}

async fn fetch_provider_models(
    Json(payload): Json<FetchModelsRequest>,
) -> Result<Json<Vec<crate::services::model_fetch::FetchedModel>>, ApiError> {
    let models = crate::commands::fetch_models_for_config_internal(
        payload.base_url,
        payload.api_key,
        payload.is_full_url,
        payload.models_url,
        payload.custom_user_agent,
        payload.api_format,
        payload.request_headers,
        payload.include_non_chat_models,
        payload.proxy_url,
    )
    .await
    .map_err(ApiError::bad_request)?;
    Ok(Json(models))
}

/// OpenCode 顶层 `model`（`<provider>/<model>`），没写时为 null
async fn get_opencode_default_model() -> Result<Json<Option<String>>, ApiError> {
    crate::opencode_config::get_default_model()
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}

#[derive(Debug, Deserialize)]
struct OpenCodeDefaultModelRequest {
    model: String,
}

async fn set_opencode_default_model(
    Json(payload): Json<OpenCodeDefaultModelRequest>,
) -> Result<Json<bool>, ApiError> {
    crate::opencode_config::set_default_model(&payload.model)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(true))
}

async fn get_opencode_models() -> Result<Json<Vec<crate::commands::OpenCodeModelRef>>, ApiError> {
    crate::commands::get_opencode_models_internal()
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn fetch_codex_oauth_models(
    State(state): State<WebApiState>,
    Query(query): Query<ManagedAccountModelsQuery>,
) -> Result<Json<Vec<crate::services::model_fetch::FetchedModel>>, ApiError> {
    let models = crate::commands::fetch_codex_oauth_models_internal(
        query.account_id,
        &state.codex_oauth_state,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to fetch Codex models: {e}")))?;
    Ok(Json(models))
}

async fn fetch_xai_oauth_models(
    State(state): State<WebApiState>,
    Query(query): Query<ManagedAccountModelsQuery>,
) -> Result<Json<Vec<crate::services::model_fetch::FetchedModel>>, ApiError> {
    let models =
        crate::commands::fetch_xai_oauth_models_internal(query.account_id, &state.xai_oauth_state)
            .await
            .map_err(|e| ApiError::internal(format!("failed to fetch xAI models: {e}")))?;
    Ok(Json(models))
}

async fn get_windows_env_paths() -> Result<Json<std::collections::HashMap<String, String>>, ApiError>
{
    Ok(Json(crate::commands::get_windows_env_paths_internal()))
}

async fn get_custom_endpoints(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<Vec<crate::settings::CustomEndpoint>>, ApiError> {
    let endpoints =
        crate::commands::get_custom_endpoints_internal(state.app_state.as_ref(), app, id)
            .map_err(|e| ApiError::internal(format!("failed to load custom endpoints: {e}")))?;
    Ok(Json(endpoints))
}

async fn add_custom_endpoint(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(payload): Json<CustomEndpointUrlRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::add_custom_endpoint_internal(state.app_state.as_ref(), app, id, payload.url)
        .map_err(|e| ApiError::internal(format!("failed to add custom endpoint: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_custom_endpoint(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(payload): Json<CustomEndpointUrlRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::remove_custom_endpoint_internal(
        state.app_state.as_ref(),
        app,
        id,
        payload.url,
    )
    .map_err(|e| ApiError::internal(format!("failed to remove custom endpoint: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_universal_providers(
    State(state): State<WebApiState>,
) -> Result<Json<HashMap<String, crate::provider::UniversalProvider>>, ApiError> {
    let providers = crate::commands::get_universal_providers_internal(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to load universal providers: {e}")))?;
    Ok(Json(providers))
}

async fn upsert_universal_provider(
    State(state): State<WebApiState>,
    Json(provider): Json<crate::provider::UniversalProvider>,
) -> Result<Json<bool>, ApiError> {
    let id = provider.id.clone();
    let result = universal_mutation(&state, move |app_state| {
        crate::commands::upsert_universal_provider_internal(app_state, provider)
            .map_err(|e| ApiError::internal(format!("failed to save universal provider: {e}")))
    })
    .await?;
    emit_universal_provider_synced("upsert", &id);
    Ok(Json(result))
}

async fn delete_universal_provider(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
) -> Result<Json<bool>, ApiError> {
    let task_id = id.clone();
    let result = universal_mutation(&state, move |app_state| {
        crate::commands::delete_universal_provider_internal(app_state, task_id)
            .map_err(|e| ApiError::internal(format!("failed to delete universal provider: {e}")))
    })
    .await?;
    emit_universal_provider_synced("delete", &id);
    Ok(Json(result))
}

async fn sync_universal_provider(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
) -> Result<Json<bool>, ApiError> {
    let task_id = id.clone();
    let result = universal_mutation(&state, move |app_state| {
        crate::commands::sync_universal_provider_internal(app_state, task_id)
            .map_err(|e| ApiError::internal(format!("failed to sync universal provider: {e}")))
    })
    .await?;
    emit_universal_provider_synced("sync", &id);
    Ok(Json(result))
}

// 「我的图标」：用户上传过的自定义图标库（存在 settings 的 custom_icons 键下，随同步）

#[derive(Deserialize)]
struct AddCustomIconRequest {
    name: String,
    data: String,
}

#[derive(Deserialize)]
struct RenameCustomIconRequest {
    name: String,
}

async fn get_custom_icons(
    State(state): State<WebApiState>,
) -> Result<Json<Vec<crate::database::CustomIconEntry>>, ApiError> {
    crate::services::provider::icon::list_library_icons(&state.app_state.db)
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}

async fn add_custom_icon(
    State(state): State<WebApiState>,
    Json(body): Json<AddCustomIconRequest>,
) -> Result<Json<crate::services::provider::icon::AddLibraryIconResult>, ApiError> {
    crate::services::provider::icon::add_library_icon(&state.app_state.db, &body.name, &body.data)
        .map(Json)
        .map_err(|e| ApiError::bad_request(e.to_string()))
}

async fn rename_custom_icon(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
    Json(body): Json<RenameCustomIconRequest>,
) -> Result<Json<crate::database::CustomIconEntry>, ApiError> {
    crate::services::provider::icon::rename_library_icon(&state.app_state.db, &id, &body.name)
        .map(Json)
        .map_err(|e| ApiError::bad_request(e.to_string()))
}

async fn delete_custom_icon(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    crate::services::provider::icon::delete_library_icon(&state.app_state.db, &id)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|e| ApiError::internal(e.to_string()))
}

async fn get_installed_skills(
    State(state): State<WebApiState>,
) -> Result<Json<Vec<crate::app_config::InstalledSkill>>, ApiError> {
    let skills = crate::commands::get_installed_skills_internal(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to load installed skills: {e}")))?;
    Ok(Json(skills))
}

/// 后台刷新本地 Skill 的过期元数据（上游 `refresh_local_skill_metadata` 命令）。
async fn refresh_local_skill_metadata(
    State(state): State<WebApiState>,
) -> Result<Json<usize>, ApiError> {
    blocking_json(move || {
        crate::commands::refresh_local_skill_metadata_internal(state.app_state.as_ref())
    })
    .await
}

async fn get_skill_backups() -> Result<Json<Vec<SkillBackupEntry>>, ApiError> {
    let backups = crate::commands::get_skill_backups_internal()
        .map_err(|e| ApiError::internal(format!("failed to load skill backups: {e}")))?;
    Ok(Json(backups))
}

async fn uninstall_skill_unified(
    State(state): State<WebApiState>,
    Path(id): Path<String>,
) -> Result<Json<SkillUninstallResult>, ApiError> {
    let result = crate::commands::uninstall_skill_unified_internal(state.app_state.as_ref(), id)
        .map_err(|e| ApiError::internal(format!("failed to uninstall skill: {e}")))?;
    Ok(Json(result))
}

async fn uninstall_skill_unified_by_body(
    State(state): State<WebApiState>,
    Json(payload): Json<SkillIdRequest>,
) -> Result<Json<SkillUninstallResult>, ApiError> {
    let result =
        crate::commands::uninstall_skill_unified_internal(state.app_state.as_ref(), payload.id)
            .map_err(|e| ApiError::internal(format!("failed to uninstall skill: {e}")))?;
    Ok(Json(result))
}

async fn toggle_skill_app(
    State(state): State<WebApiState>,
    Path((id, app)): Path<(String, String)>,
    Json(payload): Json<ToggleSkillAppRequest>,
) -> Result<Json<bool>, ApiError> {
    let result = crate::commands::toggle_skill_app_internal(
        state.app_state.as_ref(),
        id,
        app,
        payload.enabled,
    )
    .map_err(|e| ApiError::internal(format!("failed to toggle skill app: {e}")))?;
    Ok(Json(result))
}

async fn toggle_skill_app_by_body(
    State(state): State<WebApiState>,
    Json(payload): Json<ToggleSkillAppByBodyRequest>,
) -> Result<Json<bool>, ApiError> {
    let result = crate::commands::toggle_skill_app_internal(
        state.app_state.as_ref(),
        payload.id,
        payload.app,
        payload.enabled,
    )
    .map_err(|e| ApiError::internal(format!("failed to toggle skill app: {e}")))?;
    Ok(Json(result))
}

async fn scan_unmanaged_skills(
    State(state): State<WebApiState>,
) -> Result<Json<Vec<crate::app_config::UnmanagedSkill>>, ApiError> {
    let skills = crate::commands::scan_unmanaged_skills_internal(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to scan unmanaged skills: {e}")))?;
    Ok(Json(skills))
}

async fn import_skills_from_apps(
    State(state): State<WebApiState>,
    Json(imports): Json<Vec<ImportSkillSelection>>,
) -> Result<Json<Vec<crate::app_config::InstalledSkill>>, ApiError> {
    let skills =
        crate::commands::import_skills_from_apps_internal(state.app_state.as_ref(), imports)
            .map_err(|e| ApiError::internal(format!("failed to import skills from apps: {e}")))?;
    Ok(Json(skills))
}

async fn get_skill_repos(
    State(state): State<WebApiState>,
) -> Result<Json<Vec<SkillRepo>>, ApiError> {
    let repos = crate::commands::get_skill_repos_internal(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to load skill repos: {e}")))?;
    Ok(Json(repos))
}

async fn add_skill_repo(
    State(state): State<WebApiState>,
    Json(repo): Json<SkillRepo>,
) -> Result<Json<bool>, ApiError> {
    let added = crate::commands::add_skill_repo_internal(state.app_state.as_ref(), repo)
        .map_err(|e| ApiError::internal(format!("failed to save skill repo: {e}")))?;
    Ok(Json(added))
}

async fn remove_skill_repo(
    State(state): State<WebApiState>,
    Path((owner, name)): Path<(String, String)>,
) -> Result<Json<bool>, ApiError> {
    let removed =
        crate::commands::remove_skill_repo_internal(state.app_state.as_ref(), owner, name)
            .map_err(|e| ApiError::internal(format!("failed to remove skill repo: {e}")))?;
    Ok(Json(removed))
}

/// 设置了访问令牌的主机清单（上游 `get_skill_repo_tokens`）。只回主机名与存储方式，不回令牌。
async fn get_skill_repo_tokens(
) -> Result<Json<crate::services::skill_repo_tokens::RepoTokenList>, ApiError> {
    blocking_json(crate::commands::get_skill_repo_tokens_internal).await
}

#[derive(Deserialize)]
struct SetSkillRepoTokenRequest {
    host: String,
    token: String,
}

/// 保存（覆盖）一台主机的访问令牌（上游 `set_skill_repo_token`），返回规范化后的主机名。
/// 令牌只走请求体，不进路径与日志。
async fn set_skill_repo_token(
    Json(payload): Json<SetSkillRepoTokenRequest>,
) -> Result<Json<String>, ApiError> {
    blocking_json(move || {
        crate::commands::set_skill_repo_token_internal(&payload.host, &payload.token)
    })
    .await
}

/// 删除一台主机的访问令牌（上游 `delete_skill_repo_token`），返回规范化后的主机名
async fn delete_skill_repo_token(Path(host): Path<String>) -> Result<Json<String>, ApiError> {
    blocking_json(move || crate::commands::delete_skill_repo_token_internal(&host)).await
}

#[derive(Deserialize)]
struct ResyncMcpRequest {
    apps: Option<Vec<String>>,
}
async fn resync_mcp(
    State(state): State<WebApiState>,
    Json(payload): Json<ResyncMcpRequest>,
) -> Result<Json<Vec<crate::services::mcp::McpAppSyncOutcome>>, ApiError> {
    use crate::services::mcp::McpService;
    let targets = McpService::resync_targets(payload.apps.as_deref())
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let mut outcomes = Vec::new();
    for app in targets {
        let app_state = state.app_state.clone();
        let guard = app_state
            .proxy_service
            .lock_switch_for_app(app.as_str())
            .await;
        let outcome = tokio::task::spawn_blocking(move || {
            let _guard = guard;
            McpService::resync_app(&app_state, &app)
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
        outcomes.push(outcome);
    }
    Ok(Json(outcomes))
}

async fn skill_storage_paths() -> Json<Value> {
    use crate::services::skill::{SkillService, SkillStorageLocation};
    Json(
        json!({ "ccSwitch": SkillService::ssot_dir_for_location(SkillStorageLocation::CcSwitch), "unified": SkillService::ssot_dir_for_location(SkillStorageLocation::Unified) }),
    )
}

#[derive(Deserialize)]
struct SkillDirQuery {
    directory: String,
}

/// 已安装 Skill 主副本所在目录。Web 不调用本机文件管理器，界面拿到路径后提供复制。
async fn installed_skill_dir(Query(query): Query<SkillDirQuery>) -> Result<Json<String>, ApiError> {
    crate::services::skill::SkillService::get_installed_skill_dir(&query.directory)
        .map(|dir| Json(dir.to_string_lossy().into_owned()))
        .map_err(|e| ApiError::bad_request(e.to_string()))
}

async fn resync_skills(
    State(state): State<WebApiState>,
) -> Result<Json<Vec<crate::services::skill::SkillAppSyncOutcome>>, ApiError> {
    blocking_json(move || {
        Ok::<_, String>(crate::services::skill::SkillService::resync_all_apps(
            &state.app_state.db,
        ))
    })
    .await
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverSkillsQuery {
    #[serde(default)]
    force_refresh: bool,
}

async fn discover_available_skills(
    State(state): State<WebApiState>,
    Query(query): Query<DiscoverSkillsQuery>,
) -> Result<Json<crate::services::skill::SkillDiscoveryResult>, ApiError> {
    let skills = crate::commands::discover_available_skills_internal(
        state.app_state.as_ref(),
        query.force_refresh,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to discover skills: {e}")))?;
    Ok(Json(skills))
}

#[derive(Debug, Deserialize)]
struct DiscoverRepoSkillsRequest {
    owner: String,
    name: String,
}

async fn discover_repo_skills(
    State(state): State<WebApiState>,
    Json(body): Json<DiscoverRepoSkillsRequest>,
) -> Result<Json<crate::services::skill::SkillDiscoveryResult>, ApiError> {
    let skills = crate::commands::discover_repo_skills_internal(
        state.app_state.as_ref(),
        &body.owner,
        &body.name,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to discover skills: {e}")))?;
    Ok(Json(skills))
}

async fn check_skill_updates(
    State(state): State<WebApiState>,
    Json(payload): Json<CheckSkillUpdatesRequest>,
) -> Result<Json<crate::services::skill::SkillUpdateCheckResult>, ApiError> {
    let updates = crate::commands::check_skill_updates_internal(
        state.app_state.as_ref(),
        payload.ids.as_deref(),
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to check skill updates: {e}")))?;
    Ok(Json(updates))
}

/// 主副本已经不在、只剩记录的 Skill（ID）
async fn missing_skills(State(state): State<WebApiState>) -> Result<Json<Vec<String>>, ApiError> {
    blocking_json(move || {
        crate::services::skill::SkillService::list_missing(&state.app_state.db)
            .map_err(|e| e.to_string())
    })
    .await
}

/// 只移除主副本已经不在的 Skill 记录，返回实际移除的 ID
async fn remove_missing_skills(
    State(state): State<WebApiState>,
    Json(payload): Json<SkillIdsRequest>,
) -> Result<Json<Vec<String>>, ApiError> {
    blocking_json(move || {
        crate::services::skill::SkillService::remove_missing(&state.app_state.db, &payload.ids)
            .map_err(|e| e.to_string())
    })
    .await
}

async fn install_skill_unified(
    State(state): State<WebApiState>,
    Json(payload): Json<InstallSkillRequest>,
) -> Result<Json<crate::app_config::InstalledSkill>, ApiError> {
    let installed = crate::commands::install_skill_unified_internal(
        state.app_state.as_ref(),
        payload.skill,
        payload.current_app,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to install skill: {e}")))?;
    Ok(Json(installed))
}

async fn update_skill(
    State(state): State<WebApiState>,
    Json(payload): Json<SkillIdRequest>,
) -> Result<Json<crate::app_config::InstalledSkill>, ApiError> {
    let updated = crate::commands::update_skill_internal(state.app_state.as_ref(), payload.id)
        .await
        .map_err(|e| ApiError::internal(format!("failed to update skill: {e}")))?;
    Ok(Json(updated))
}

async fn migrate_skill_storage(
    State(state): State<WebApiState>,
    Json(payload): Json<MigrateSkillStorageRequest>,
) -> Result<Json<MigrationResult>, ApiError> {
    let result =
        crate::commands::migrate_skill_storage_internal(state.app_state.as_ref(), payload.target)
            .map_err(|e| ApiError::internal(format!("failed to migrate skill storage: {e}")))?;
    Ok(Json(result))
}

async fn search_skills_sh(
    Query(query): Query<SearchSkillsShQuery>,
) -> Result<Json<SkillsShSearchResult>, ApiError> {
    let result = crate::commands::search_skills_sh_internal(query.query, query.limit.unwrap_or(20))
        .await
        .map_err(|e| ApiError::internal(format!("failed to search skills.sh: {e}")))?;
    Ok(Json(result))
}

async fn delete_skill_backup(Path(backup_id): Path<String>) -> Result<Json<bool>, ApiError> {
    let deleted = crate::commands::delete_skill_backup_internal(backup_id)
        .map_err(|e| ApiError::internal(format!("failed to delete skill backup: {e}")))?;
    Ok(Json(deleted))
}

async fn restore_skill_backup(
    State(state): State<WebApiState>,
    Path(backup_id): Path<String>,
    Json(payload): Json<CurrentAppRequest>,
) -> Result<Json<crate::app_config::InstalledSkill>, ApiError> {
    let restored = crate::commands::restore_skill_backup_internal(
        state.app_state.as_ref(),
        backup_id,
        payload.current_app,
    )
    .map_err(|e| ApiError::internal(format!("failed to restore skill backup: {e}")))?;
    Ok(Json(restored))
}

fn resolve_workspace_directory_path(subdir: &str) -> PathBuf {
    match subdir {
        "memory" => crate::openclaw_config::get_openclaw_dir()
            .join("workspace")
            .join("memory"),
        _ => crate::openclaw_config::get_openclaw_dir().join("workspace"),
    }
}

async fn get_workspace_file(
    Path(filename): Path<String>,
) -> Result<Json<Option<String>>, ApiError> {
    let content = crate::commands::read_workspace_file(filename)
        .await
        .map_err(|e| ApiError::internal(format!("failed to read workspace file: {e}")))?;
    Ok(Json(content))
}

async fn save_workspace_file(
    Path(filename): Path<String>,
    Json(payload): Json<ContentRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::write_workspace_file(filename, payload.content)
        .await
        .map_err(|e| ApiError::internal(format!("failed to write workspace file: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_workspace_daily_memory_files(
) -> Result<Json<Vec<crate::DailyMemoryFileInfo>>, ApiError> {
    let files = crate::commands::list_daily_memory_files()
        .await
        .map_err(|e| ApiError::internal(format!("failed to list daily memory files: {e}")))?;
    Ok(Json(files))
}

async fn search_workspace_daily_memory_files(
    Query(query): Query<DailyMemorySearchQuery>,
) -> Result<Json<Vec<crate::DailyMemorySearchResult>>, ApiError> {
    let results = crate::commands::search_daily_memory_files(query.query)
        .await
        .map_err(|e| ApiError::internal(format!("failed to search daily memory files: {e}")))?;
    Ok(Json(results))
}

async fn get_workspace_daily_memory_file(
    Path(filename): Path<String>,
) -> Result<Json<Option<String>>, ApiError> {
    let content = crate::commands::read_daily_memory_file(filename)
        .await
        .map_err(|e| ApiError::internal(format!("failed to read daily memory file: {e}")))?;
    Ok(Json(content))
}

async fn save_workspace_daily_memory_file(
    Path(filename): Path<String>,
    Json(payload): Json<ContentRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::write_daily_memory_file(filename, payload.content)
        .await
        .map_err(|e| ApiError::internal(format!("failed to write daily memory file: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_workspace_daily_memory_file(
    Path(filename): Path<String>,
) -> Result<StatusCode, ApiError> {
    crate::commands::delete_daily_memory_file(filename)
        .await
        .map_err(|e| ApiError::internal(format!("failed to delete daily memory file: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_workspace_directory_path(
    Path(subdir): Path<String>,
) -> Result<Json<String>, ApiError> {
    let path = resolve_workspace_directory_path(&subdir);
    std::fs::create_dir_all(&path)
        .map_err(|e| ApiError::internal(format!("failed to prepare workspace directory: {e}")))?;
    Ok(Json(path.to_string_lossy().to_string()))
}

async fn get_openclaw_default_model(
) -> Result<Json<Option<crate::openclaw_config::OpenClawDefaultModel>>, ApiError> {
    let model = crate::commands::get_openclaw_default_model_internal()
        .map_err(|e| ApiError::internal(format!("failed to load openclaw default model: {e}")))?;
    Ok(Json(model))
}

async fn set_openclaw_default_model(
    Json(model): Json<crate::openclaw_config::OpenClawDefaultModel>,
) -> Result<Json<crate::openclaw_config::OpenClawWriteOutcome>, ApiError> {
    let outcome = crate::commands::set_openclaw_default_model_internal(model)
        .map_err(|e| ApiError::internal(format!("failed to save openclaw default model: {e}")))?;
    Ok(Json(outcome))
}

async fn get_openclaw_model_catalog() -> Result<
    Json<Option<HashMap<String, crate::openclaw_config::OpenClawModelCatalogEntry>>>,
    ApiError,
> {
    let catalog = crate::commands::get_openclaw_model_catalog_internal()
        .map_err(|e| ApiError::internal(format!("failed to load openclaw model catalog: {e}")))?;
    Ok(Json(catalog))
}

async fn set_openclaw_model_catalog(
    Json(catalog): Json<HashMap<String, crate::openclaw_config::OpenClawModelCatalogEntry>>,
) -> Result<Json<crate::openclaw_config::OpenClawWriteOutcome>, ApiError> {
    let outcome = crate::commands::set_openclaw_model_catalog_internal(catalog)
        .map_err(|e| ApiError::internal(format!("failed to save openclaw model catalog: {e}")))?;
    Ok(Json(outcome))
}

async fn get_openclaw_agents_defaults(
) -> Result<Json<Option<crate::openclaw_config::OpenClawAgentsDefaults>>, ApiError> {
    let defaults = crate::commands::get_openclaw_agents_defaults_internal()
        .map_err(|e| ApiError::internal(format!("failed to load openclaw agents defaults: {e}")))?;
    Ok(Json(defaults))
}

async fn set_openclaw_agents_defaults(
    Json(defaults): Json<crate::openclaw_config::OpenClawAgentsDefaults>,
) -> Result<Json<crate::openclaw_config::OpenClawWriteOutcome>, ApiError> {
    let outcome = crate::commands::set_openclaw_agents_defaults_internal(defaults)
        .map_err(|e| ApiError::internal(format!("failed to save openclaw agents defaults: {e}")))?;
    Ok(Json(outcome))
}

async fn get_openclaw_env() -> Result<Json<crate::openclaw_config::OpenClawEnvConfig>, ApiError> {
    let env = crate::commands::get_openclaw_env_internal()
        .map_err(|e| ApiError::internal(format!("failed to load openclaw env config: {e}")))?;
    Ok(Json(env))
}

async fn set_openclaw_env(
    Json(env): Json<crate::openclaw_config::OpenClawEnvConfig>,
) -> Result<Json<crate::openclaw_config::OpenClawWriteOutcome>, ApiError> {
    let outcome = crate::commands::set_openclaw_env_internal(env)
        .map_err(|e| ApiError::internal(format!("failed to save openclaw env config: {e}")))?;
    Ok(Json(outcome))
}

async fn get_openclaw_tools() -> Result<Json<crate::openclaw_config::OpenClawToolsConfig>, ApiError>
{
    let tools = crate::commands::get_openclaw_tools_internal()
        .map_err(|e| ApiError::internal(format!("failed to load openclaw tools config: {e}")))?;
    Ok(Json(tools))
}

async fn set_openclaw_tools(
    Json(tools): Json<crate::openclaw_config::OpenClawToolsConfig>,
) -> Result<Json<crate::openclaw_config::OpenClawWriteOutcome>, ApiError> {
    let outcome = crate::commands::set_openclaw_tools_internal(tools)
        .map_err(|e| ApiError::internal(format!("failed to save openclaw tools config: {e}")))?;
    Ok(Json(outcome))
}

async fn scan_openclaw_config_health(
) -> Result<Json<Vec<crate::openclaw_config::OpenClawHealthWarning>>, ApiError> {
    let warnings = crate::commands::scan_openclaw_config_health_internal()
        .map_err(|e| ApiError::internal(format!("failed to scan openclaw config health: {e}")))?;
    Ok(Json(warnings))
}

async fn get_openclaw_live_provider(
    Path(provider_id): Path<String>,
) -> Result<Json<Option<serde_json::Value>>, ApiError> {
    let provider = crate::commands::get_openclaw_live_provider_internal(&provider_id)
        .map_err(|e| ApiError::internal(format!("failed to load openclaw live provider: {e}")))?;
    Ok(Json(provider))
}

#[derive(Debug, Deserialize)]
struct HermesMemoryUpdatePayload {
    content: String,
}

#[derive(Debug, Deserialize)]
struct HermesMemoryEnabledPayload {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
struct HermesWebUiQuery {
    path: Option<String>,
}

async fn get_hermes_web_ui_url(
    Query(query): Query<HermesWebUiQuery>,
) -> Result<Json<String>, ApiError> {
    let url = crate::commands::get_hermes_web_ui_url_internal(query.path)
        .map_err(|e| ApiError::bad_request(e))?;
    Ok(Json(url))
}

async fn launch_hermes_dashboard() -> Result<Json<bool>, ApiError> {
    let opened = crate::commands::launch_hermes_dashboard_internal()
        .map_err(|e| ApiError::internal(format!("failed to launch hermes dashboard: {e}")))?;
    Ok(Json(opened))
}

async fn get_hermes_model_config(
) -> Result<Json<Option<crate::hermes_config::HermesModelConfig>>, ApiError> {
    let model = crate::commands::get_hermes_model_config_internal()
        .map_err(|e| ApiError::internal(format!("failed to load hermes model config: {e}")))?;
    Ok(Json(model))
}

async fn get_hermes_live_provider_ids() -> Result<Json<Vec<String>>, ApiError> {
    let ids = crate::commands::get_hermes_live_provider_ids_internal()
        .map_err(|e| ApiError::internal(format!("failed to load hermes live provider ids: {e}")))?;
    Ok(Json(ids))
}

async fn scan_hermes_config_health(
) -> Result<Json<Vec<crate::hermes_config::HermesHealthWarning>>, ApiError> {
    let warnings = crate::commands::scan_hermes_config_health_internal()
        .map_err(|e| ApiError::internal(format!("failed to scan hermes config health: {e}")))?;
    Ok(Json(warnings))
}

async fn get_hermes_memory(
    Path(kind): Path<crate::hermes_config::MemoryKind>,
) -> Result<Json<String>, ApiError> {
    let content = crate::commands::get_hermes_memory_internal(kind)
        .map_err(|e| ApiError::internal(format!("failed to load hermes memory: {e}")))?;
    Ok(Json(content))
}

async fn set_hermes_memory(
    Path(kind): Path<crate::hermes_config::MemoryKind>,
    Json(payload): Json<HermesMemoryUpdatePayload>,
) -> Result<StatusCode, ApiError> {
    crate::commands::set_hermes_memory_internal(kind, payload.content)
        .map_err(|e| ApiError::internal(format!("failed to save hermes memory: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_hermes_memory_limits(
) -> Result<Json<crate::hermes_config::HermesMemoryLimits>, ApiError> {
    let limits = crate::commands::get_hermes_memory_limits_internal()
        .map_err(|e| ApiError::internal(format!("failed to load hermes memory limits: {e}")))?;
    Ok(Json(limits))
}

async fn set_hermes_memory_enabled(
    Path(kind): Path<crate::hermes_config::MemoryKind>,
    Json(payload): Json<HermesMemoryEnabledPayload>,
) -> Result<StatusCode, ApiError> {
    crate::commands::set_hermes_memory_enabled_internal(kind, payload.enabled)
        .map_err(|e| ApiError::internal(format!("failed to update hermes memory toggle: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_sessions() -> Result<Json<Vec<crate::session_manager::SessionMeta>>, ApiError> {
    let sessions = crate::commands::list_sessions_internal()
        .await
        .map_err(|e| ApiError::internal(format!("failed to list sessions: {e}")))?;
    Ok(Json(sessions))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionContentSearchRequest {
    query: String,
    provider_ids: Option<Vec<String>>,
    limit: Option<usize>,
    request_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionContentSearchCancelRequest {
    request_id: String,
}

/// 后台同步会话正文索引，立即返回当前进度；后续进度走 `/api/events` 的 `session-index-status`
async fn sync_session_index() -> Result<Json<crate::session_manager::search::IndexStatus>, ApiError>
{
    crate::commands::sync_session_index_internal()
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to sync session index: {e}")))
}

async fn search_session_content(
    Json(payload): Json<SessionContentSearchRequest>,
) -> Result<Json<crate::session_manager::search::ContentSearchResult>, ApiError> {
    crate::commands::search_session_content_internal(
        payload.query,
        payload.provider_ids,
        payload.limit,
        payload.request_id,
    )
    .await
    .map(Json)
    .map_err(|e| ApiError::internal(format!("failed to search session content: {e}")))
}

/// 取消一次正文搜索（发起新查询或清空搜索框时前端调用，对应上游跨 IPC 取消）
async fn cancel_session_content_search(
    Json(payload): Json<SessionContentSearchCancelRequest>,
) -> Json<bool> {
    crate::commands::cancel_session_content_search_internal(&payload.request_id);
    Json(true)
}

async fn clear_session_index() -> Result<Json<bool>, ApiError> {
    crate::commands::clear_session_index_internal()
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to clear session index: {e}")))
}

async fn get_session_messages(
    Query(query): Query<SessionMessagesQuery>,
) -> Result<axum::response::Response, ApiError> {
    let body = crate::commands::get_session_messages_internal(query.provider_id, query.source_path)
        .await
        .map_err(|e| ApiError::internal(format!("failed to load session messages: {e}")))?;
    Ok(axum::response::Response::builder()
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .unwrap())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionContentRequest {
    provider_id: String,
    source_path: String,
    content_ref: crate::session_manager::model::ContentRef,
    offset: Option<u32>,
    limit: Option<u32>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionImageRequest {
    provider_id: String,
    source_path: String,
    image: crate::session_manager::model::ImageRef,
}
async fn stream_session_messages(
    Query(query): Query<SessionMessagesQuery>,
) -> Result<axum::response::Response, ApiError> {
    use crate::session_manager::{self, cache::chunk_ranges, model::TranscriptChunk};
    let (tx, rx) = tokio::sync::mpsc::channel::<Vec<u8>>(2);
    tokio::task::spawn_blocking(move || {
        // 缓存里的消息只借用到序列化完成，不必每包都复制一份。
        let send = |chunk: TranscriptChunk<'_>| -> Result<(), String> {
            let mut bytes = serde_json::to_vec(&chunk).map_err(|e| e.to_string())?;
            bytes.push(b'\n');
            tx.blocking_send(bytes)
                .map_err(|_| "reader disconnected".to_string())
        };
        let loaded = match session_manager::load_transcript(&query.provider_id, &query.source_path)
        {
            Ok(loaded) => loaded,
            Err(message) => {
                let _ = send(TranscriptChunk::Error { message: &message });
                return;
            }
        };
        let transcript = loaded.transcript;
        if send(TranscriptChunk::Header {
            total: transcript.messages.len(),
            turns: &transcript.turns,
            cached: loaded.cached,
            parse_ms: loaded.parse_ms,
        })
        .is_err()
        {
            return;
        }
        for (start, end) in chunk_ranges(&transcript.message_bytes) {
            if send(TranscriptChunk::Messages {
                start,
                messages: &transcript.messages[start..end],
            })
            .is_err()
            {
                return;
            }
        }
        let _ = send(TranscriptChunk::Done {
            payload_bytes: transcript.approx_bytes as u64,
        });
    });
    let stream = futures::stream::unfold(rx, |mut rx| async {
        rx.recv()
            .await
            .map(|bytes| (Ok::<_, std::convert::Infallible>(bytes), rx))
    });
    Ok(axum::response::Response::builder()
        .header("content-type", "application/x-ndjson")
        .header("cache-control", "no-store")
        .header("x-content-type-options", "nosniff")
        .body(axum::body::Body::from_stream(stream))
        .unwrap())
}
async fn get_session_block_content(
    Json(p): Json<SessionContentRequest>,
) -> Result<Json<crate::session_manager::content::BlockContent>, ApiError> {
    blocking_json(move || {
        use crate::session_manager::content;
        let source = content::validate_source(&p.provider_id, &p.source_path)?;
        let full = content::resolve_content_ref(&source, &p.content_ref)?;
        Ok::<_, String>(content::paginate(&full, p.offset, p.limit))
    })
    .await
}
async fn get_session_image(
    Json(p): Json<SessionImageRequest>,
) -> Result<axum::response::Response, ApiError> {
    let bytes = tokio::task::spawn_blocking(move || {
        use crate::session_manager::content;
        let source = content::validate_source(&p.provider_id, &p.source_path)?;
        content::load_image(&source, &p.image)
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?
    .map_err(ApiError::bad_request)?;
    Ok(axum::response::Response::builder()
        .header("content-type", "application/octet-stream")
        .header("cache-control", "no-store")
        .header("x-content-type-options", "nosniff")
        .body(axum::body::Body::from(bytes))
        .unwrap())
}

async fn launch_session_terminal(
    State(state): State<WebApiState>,
    #[cfg(windows)] parts: axum::http::request::Parts,
    Json(payload): Json<LaunchSessionTerminalRequest>,
) -> Result<Json<bool>, ApiError> {
    #[cfg(windows)]
    if !crate::web_desktop_app::is_local(&parts) {
        return Err(ApiError {
            status: StatusCode::FORBIDDEN,
            message: "只能在本机恢复会话".into(),
        });
    }
    let opened = crate::commands::launch_session_terminal_internal(
        state.app_state.db.as_ref(),
        payload.command,
        payload.cwd,
        payload.custom_config,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to launch session terminal: {e}")))?;
    Ok(Json(opened))
}

async fn delete_session(
    Json(payload): Json<crate::session_manager::DeleteSessionRequest>,
) -> Result<Json<bool>, ApiError> {
    let deleted = crate::commands::delete_session_internal(
        payload.provider_id,
        payload.session_id,
        payload.source_path,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to delete session: {e}")))?;
    Ok(Json(deleted))
}

async fn delete_sessions(
    Json(items): Json<Vec<crate::session_manager::DeleteSessionRequest>>,
) -> Result<Json<Vec<crate::session_manager::DeleteSessionOutcome>>, ApiError> {
    let results = crate::commands::delete_sessions_internal(items)
        .await
        .map_err(|e| ApiError::internal(format!("failed to delete sessions: {e}")))?;
    Ok(Json(results))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionUsageQuery {
    app_type: String,
    session_id: String,
}
async fn get_session_usage_summary(
    State(state): State<WebApiState>,
    Query(query): Query<SessionUsageQuery>,
) -> Result<Json<crate::services::usage_stats::UsageSummary>, ApiError> {
    blocking_json(move || {
        state
            .app_state
            .db
            .get_session_usage_summary(&query.app_type, &query.session_id)
            .map_err(|e| e.to_string())
    })
    .await
}
async fn get_usage_summary(
    State(state): State<WebApiState>,
    Query(query): Query<UsageRangeQuery>,
) -> Result<Json<crate::services::usage_stats::UsageSummary>, ApiError> {
    blocking_json(move || {
        crate::commands::get_usage_summary_internal(
            state.app_state.as_ref(),
            query.start_date,
            query.end_date,
            query.scope(),
        )
    })
    .await
}

async fn get_usage_summary_by_app(
    State(state): State<WebApiState>,
    Query(query): Query<UsageRangeQuery>,
) -> Result<Json<Vec<crate::services::usage_stats::UsageSummaryByApp>>, ApiError> {
    blocking_json(move || {
        crate::commands::get_usage_summary_by_app_internal(
            state.app_state.as_ref(),
            query.start_date,
            query.end_date,
            query.scope(),
        )
    })
    .await
}

async fn get_usage_first_date(
    State(state): State<WebApiState>,
    Query(query): Query<UsageRangeQuery>,
) -> Result<Json<Option<String>>, ApiError> {
    blocking_json(move || {
        crate::commands::get_usage_first_date_internal(state.app_state.as_ref(), query.scope())
    })
    .await
}

async fn fetch_usage_exchange_rates(
) -> Result<Json<crate::services::exchange_rates::FetchedExchangeRates>, ApiError> {
    let rates = crate::commands::fetch_exchange_rates_internal()
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rates))
}

async fn get_usage_trends(
    State(state): State<WebApiState>,
    Query(query): Query<UsageRangeQuery>,
) -> Result<Json<Vec<crate::services::usage_stats::DailyStats>>, ApiError> {
    blocking_json(move || {
        crate::commands::get_usage_trends_internal(
            state.app_state.as_ref(),
            query.start_date,
            query.end_date,
            query.scope(),
        )
    })
    .await
}

async fn get_usage_provider_stats(
    State(state): State<WebApiState>,
    Query(query): Query<UsageRangeQuery>,
) -> Result<Json<Vec<crate::services::usage_stats::ProviderStats>>, ApiError> {
    blocking_json(move || {
        crate::commands::get_provider_stats_internal(
            state.app_state.as_ref(),
            query.start_date,
            query.end_date,
            query.scope(),
        )
    })
    .await
}

async fn get_usage_model_stats(
    State(state): State<WebApiState>,
    Query(query): Query<UsageRangeQuery>,
) -> Result<Json<Vec<crate::services::usage_stats::ModelStats>>, ApiError> {
    blocking_json(move || {
        crate::commands::get_model_stats_internal(
            state.app_state.as_ref(),
            query.start_date,
            query.end_date,
            query.scope(),
        )
    })
    .await
}

#[derive(Deserialize)]
struct UsageDownload {
    format: String,
    scope: String,
    filters: Option<crate::services::usage_stats::LogFilters>,
}

async fn export_usage_download(
    State(state): State<WebApiState>,
    Json(payload): Json<UsageDownload>,
) -> Result<Response, ApiError> {
    use crate::services::usage_export::{export_usage_data, UsageExportFormat, UsageExportSpec};
    use tokio::io::AsyncReadExt;
    let spec = UsageExportSpec::new(&payload.format, &payload.scope, payload.filters)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let filename = spec.default_file_name(chrono::Local::now());
    let mime = match spec.format {
        UsageExportFormat::Csv => "text/csv; charset=utf-8",
        UsageExportFormat::Xlsx => {
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        }
    };
    // 只接受筛选条件和格式。随机临时目录随下载结束或连接断开释放。
    let (dir, file, count) = tokio::task::spawn_blocking(move || {
        let dir = tempfile::tempdir().map_err(|e| ApiError::internal(e.to_string()))?;
        let path = dir
            .path()
            .join(format!("usage.{}", spec.format.extension()));
        let result = export_usage_data(&state.app_state.db, &path, &spec)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let file = std::fs::File::open(path).map_err(|e| ApiError::internal(e.to_string()))?;
        Ok::<_, ApiError>((dir, file, result.record_count))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))??;
    let stream = futures::stream::try_unfold(
        (tokio::fs::File::from_std(file), dir),
        |(mut file, dir)| async move {
            let mut chunk = vec![0u8; 65536];
            let n = file.read(&mut chunk).await?;
            chunk.truncate(n);
            Ok::<_, std::io::Error>((n > 0).then_some((chunk, (file, dir))))
        },
    );
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(
            header::CONTENT_DISPOSITION,
            format!(r#"attachment; filename="{filename}""#),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-record-count", count.to_string())
        .body(Body::from_stream(stream))
        .map_err(|e| ApiError::internal(e.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrivacyPreview {
    config: PrivacyFilterConfig,
    sample_text: String,
    language: Option<String>,
}

async fn privacy_builtins(
) -> Result<Json<Vec<crate::proxy::types::PrivacyBuiltinRuleInfo>>, ApiError> {
    blocking_json(|| Ok::<_, String>(crate::proxy::privacy_filter::builtin_rules())).await
}

async fn privacy_preview(
    Json(input): Json<PrivacyPreview>,
) -> Result<Json<crate::proxy::types::PrivacyFilterPreviewResult>, ApiError> {
    use crate::proxy::privacy_filter::{self, Placeholders};
    blocking_json(move || {
        let language = input
            .language
            .unwrap_or_else(privacy_filter::placeholder_language);
        Ok::<_, String>(privacy_filter::preview(
            &input.config,
            &input.sample_text,
            Placeholders::for_language(&language),
        ))
    })
    .await
}

async fn get_usage_request_logs(
    State(state): State<WebApiState>,
    Json(payload): Json<RequestLogsPayload>,
) -> Result<Json<crate::services::usage_stats::PaginatedLogs>, ApiError> {
    blocking_json(move || {
        crate::commands::get_request_logs_internal(
            state.app_state.as_ref(),
            payload.filters,
            payload.page.unwrap_or(0),
            payload.page_size.unwrap_or(20),
        )
    })
    .await
}

async fn get_usage_request_detail(
    State(state): State<WebApiState>,
    Path(request_id): Path<String>,
) -> Result<Json<Option<crate::services::usage_stats::RequestLogDetail>>, ApiError> {
    blocking_json(move || {
        crate::commands::get_request_detail_internal(state.app_state.as_ref(), request_id)
    })
    .await
}

async fn last_session_scan() -> Json<Option<i64>> {
    Json(crate::services::session_usage::last_scan_finished())
}

async fn sync_usage_session_logs(
    State(state): State<WebApiState>,
) -> Result<Json<crate::services::session_usage::SessionSyncResult>, ApiError> {
    let result = crate::commands::sync_session_usage_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to sync session usage: {e}")))?;
    Ok(Json(result))
}

async fn rebuild_codex_usage(
    State(state): State<WebApiState>,
) -> Result<Json<crate::services::session_usage::SessionSyncResult>, ApiError> {
    let result = crate::commands::rebuild_codex_usage_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to rebuild Codex usage: {e}")))?;
    Ok(Json(result))
}

async fn get_usage_model_pricing(
    State(state): State<WebApiState>,
) -> Result<Json<Vec<UsageModelPricingInfo>>, ApiError> {
    let pricing = crate::commands::get_model_pricing_internal(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to load model pricing: {e}")))?;
    Ok(Json(
        pricing
            .into_iter()
            .map(|item| UsageModelPricingInfo {
                model_id: item.model_id,
                display_name: item.display_name,
                input_cost_per_million: item.input_cost_per_million,
                output_cost_per_million: item.output_cost_per_million,
                cache_read_cost_per_million: item.cache_read_cost_per_million,
                cache_creation_cost_per_million: item.cache_creation_cost_per_million,
            })
            .collect(),
    ))
}

async fn update_usage_model_pricing(
    State(state): State<WebApiState>,
    Path(model_id): Path<String>,
    Json(payload): Json<UpdateModelPricingPayload>,
) -> Result<StatusCode, ApiError> {
    crate::commands::update_model_pricing_internal(
        state.app_state.as_ref(),
        model_id,
        payload.display_name,
        payload.input_cost,
        payload.output_cost,
        payload.cache_read_cost,
        payload.cache_creation_cost,
    )
    .map_err(|e| ApiError::internal(format!("failed to update model pricing: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_models_dev_sync_config(
    State(state): State<WebApiState>,
) -> Result<Json<crate::services::model_pricing::ModelsDevSyncState>, ApiError> {
    crate::commands::get_models_dev_sync_config_internal(state.app_state.as_ref())
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load models.dev sync config: {e}")))
}

async fn save_models_dev_sync_config(
    State(state): State<WebApiState>,
    Json(config): Json<crate::services::model_pricing::ModelsDevSyncConfig>,
) -> Result<StatusCode, ApiError> {
    crate::commands::save_models_dev_sync_config_internal(state.app_state.as_ref(), config)
        .map_err(|e| ApiError::internal(format!("failed to save models.dev sync config: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn record_models_dev_sync_result(
    State(state): State<WebApiState>,
    Json(payload): Json<RecordModelsDevSyncResultPayload>,
) -> Result<Json<Option<usize>>, ApiError> {
    crate::commands::record_models_dev_sync_result_internal(
        state.app_state.as_ref(),
        payload.expected_source,
        payload.force,
        payload.result,
    )
    .map(Json)
    .map_err(|e| ApiError::internal(format!("failed to record models.dev sync result: {e}")))
}

async fn delete_usage_model_pricing(
    State(state): State<WebApiState>,
    Path(model_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    crate::commands::delete_model_pricing_internal(state.app_state.as_ref(), model_id)
        .map_err(|e| ApiError::internal(format!("failed to delete model pricing: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

fn sanitize_uploaded_archive_name(file_name: &str, index: usize) -> String {
    let fallback = format!("skill-archive-{}.zip", index + 1);
    let candidate = std::path::Path::new(file_name)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&fallback);

    let mut sanitized = candidate
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => ch,
        })
        .collect::<String>();

    if sanitized.trim().is_empty() {
        sanitized = fallback;
    }

    if !sanitized.to_ascii_lowercase().ends_with(".zip") {
        sanitized.push_str(".zip");
    }

    sanitized
}

async fn install_skill_archives(
    State(state): State<WebApiState>,
    mut multipart: Multipart,
) -> Result<Json<Vec<SkillArchiveInstallResult>>, ApiError> {
    let mut current_app: Option<String> = None;
    let mut uploads: Vec<(String, bytes::Bytes)> = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("failed to read upload field: {e}")))?
    {
        match field.name() {
            Some("currentApp") => {
                current_app = Some(
                    field
                        .text()
                        .await
                        .map_err(|e| {
                            ApiError::bad_request(format!(
                                "failed to read currentApp from upload payload: {e}"
                            ))
                        })?
                        .trim()
                        .to_string(),
                );
            }
            Some("archives") => {
                let file_name = field.file_name().unwrap_or("skill-archive.zip").to_string();
                let bytes = field.bytes().await.map_err(|e| {
                    ApiError::bad_request(format!(
                        "failed to read uploaded archive {file_name}: {e}"
                    ))
                })?;
                uploads.push((file_name, bytes));
            }
            _ => {}
        }
    }

    let current_app = current_app
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::bad_request("missing currentApp in upload payload"))?;
    AppType::from_str(&current_app).map_err(|e| ApiError::bad_request(e.to_string()))?;

    if uploads.is_empty() {
        return Err(ApiError::bad_request("missing archives in upload payload"));
    }

    let temp_dir = tempfile::tempdir()
        .map_err(|e| ApiError::internal(format!("failed to prepare upload temp dir: {e}")))?;
    let mut results = Vec::with_capacity(uploads.len());

    for (index, (original_name, bytes)) in uploads.into_iter().enumerate() {
        let is_zip = std::path::Path::new(&original_name)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);
        let file_name = sanitize_uploaded_archive_name(&original_name, index);
        if !is_zip {
            results.push(SkillArchiveInstallResult {
                file_name,
                skipped: Vec::new(),
                installed: Vec::new(),
                error: Some("only .zip archives are supported".to_string()),
            });
            continue;
        }

        let archive_path = temp_dir.path().join(&file_name);
        std::fs::write(&archive_path, &bytes).map_err(|e| {
            ApiError::internal(format!(
                "failed to persist uploaded archive {}: {e}",
                archive_path.display()
            ))
        })?;

        let install_result = crate::commands::install_skills_from_zip_internal(
            state.app_state.as_ref(),
            &archive_path,
            current_app.clone(),
        );

        let _ = std::fs::remove_file(&archive_path);

        match install_result {
            Ok(result) => results.push(SkillArchiveInstallResult {
                file_name,
                skipped: result.skipped,
                installed: result.installed,
                error: None,
            }),
            Err(error) => results.push(SkillArchiveInstallResult {
                file_name,
                skipped: Vec::new(),
                installed: Vec::new(),
                error: Some(error.to_string()),
            }),
        }
    }

    Ok(Json(results))
}

struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorResponse {
                error: self.message,
            }),
        )
            .into_response()
    }
}

async fn root() -> Json<RootResponse> {
    Json(RootResponse {
        name: "cc-switch-web",
        mode: "local-rust-service",
        api_base: "/api",
    })
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        mode: "local-rust-service",
    })
}

async fn web_auth_status(State(state): State<WebApiState>) -> Json<WebAuthStatus> {
    Json(WebAuthStatus {
        required: state.access_key.is_required(),
    })
}

async fn verify_web_access_key(
    State(state): State<WebApiState>,
    headers: HeaderMap,
) -> Result<Json<bool>, Response> {
    if state.access_key.verify(bearer_token(&headers)) {
        Ok(Json(true))
    } else {
        Err(unauthorized_response())
    }
}

/// `GET /api/settings` 的响应：设置本身再加后端实际生效的 Qoder、WorkBuddy 版本。
///
/// Web 专有：没选版本、也没存界面语言时，后端按服务进程的区域回落，浏览器语言后端看不到；
/// 前端只用这里给的版本，两边就不会一个读国内版、一个读国际版。只读，保存设置时忽略。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsResponse {
    #[serde(flatten)]
    settings: crate::settings::AppSettings,
    effective_qoder_edition: crate::settings::QoderEdition,
    effective_workbuddy_edition: crate::settings::WorkBuddyEdition,
    /// 全新安装要自动打开教程时才有：`waiting` 选完才导入，`released` 已经按全部启用工作了
    #[serde(skip_serializing_if = "Option::is_none")]
    initial_setup: Option<crate::initial_setup::TourOffer>,
}

fn settings_response(settings: crate::settings::AppSettings) -> SettingsResponse {
    let effective_qoder_edition = crate::qoder_config::edition_for(&settings);
    let effective_workbuddy_edition = crate::workbuddy_config::edition_for(&settings);
    SettingsResponse {
        settings,
        effective_qoder_edition,
        effective_workbuddy_edition,
        initial_setup: crate::initial_setup::tour_offer(),
    }
}

/// 应用页的「启用 / 停用」。
async fn set_app_managed(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<EnabledRequest>,
) -> Result<Json<crate::commands::AppManagedChange>, ApiError> {
    let app = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    run_to_completion(async move {
        let grok = app == AppType::GrokBuild;
        let change =
            crate::commands::set_app_managed_internal(&state.app_state, app, payload.enabled)
                .await?;
        if grok {
            crate::web_grok::reconcile_usage().await;
        }
        Ok::<_, crate::error::AppError>(change)
    })
    .await
}

/// 设置里的功能开关。
async fn set_feature_enabled(
    State(state): State<WebApiState>,
    Path(feature): Path<String>,
    Json(payload): Json<EnabledRequest>,
) -> Result<Json<bool>, ApiError> {
    let feature = crate::scope::Feature::from_str(&feature)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    run_to_completion(async move {
        let usage = matches!(feature, crate::scope::Feature::Usage);
        let change = crate::commands::set_feature_enabled_internal(
            &state.app_state,
            feature,
            payload.enabled,
        )
        .await?;
        if usage {
            crate::web_grok::reconcile_usage().await;
        }
        Ok::<_, crate::error::AppError>(change)
    })
    .await
}

async fn get_apps_in_use(State(state): State<WebApiState>) -> Result<Json<Vec<String>>, ApiError> {
    blocking_json(move || crate::commands::apps_in_use_internal(&state.app_state.db)).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitialSetupRequest {
    /// 没有这一项＝跳过教程，全部启用
    #[serde(default)]
    apps: Option<Vec<String>>,
    #[serde(default)]
    disabled_features: Vec<String>,
    /// 页面的界面语言，没存过时一起存下
    #[serde(default)]
    language: Option<String>,
}

/// 全新安装的初次选择，可以重复提交，只有第一次生效（见 [`crate::initial_setup::complete`]）。
async fn complete_initial_setup(
    State(state): State<WebApiState>,
    Json(payload): Json<InitialSetupRequest>,
) -> Result<Json<crate::initial_setup::SetupOutcome>, ApiError> {
    let apps = payload
        .apps
        .map(|ids| {
            ids.iter()
                .map(|id| AppType::from_str(id))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let disabled = payload
        .disabled_features
        .iter()
        .map(|id| crate::scope::Feature::from_str(id))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    run_to_completion(async move {
        let outcome = crate::initial_setup::complete(
            &state.app_state,
            apps,
            disabled,
            payload.language.as_deref(),
        )
        .await?;
        crate::web_grok::reconcile_usage().await;
        Ok::<_, crate::error::AppError>(outcome)
    })
    .await
}

/// 全新安装还在等用户选时，脚本直接调用写接口：按全部启用放行后再处理，不让自动化部署卡住。
async fn release_initial_setup_for_scripts(
    State(state): State<WebApiState>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if request.uri().path() != "/api/settings/initial-setup"
        && crate::scope::initial_setup_pending()
        && crate::initial_setup::is_script_write(request.method(), request.headers())
    {
        let released = run_to_completion(async move {
            crate::initial_setup::release(&state.app_state, "有脚本直接调用接口").await;
            Ok::<_, std::convert::Infallible>(())
        })
        .await;
        if let Err(error) = released {
            return error.into_response();
        }
    }
    next.run(request).await
}

async fn get_settings() -> Json<SettingsResponse> {
    Json(settings_response(crate::commands::get_settings_internal()))
}

#[cfg(test)]
mod settings_response_tests {
    use super::settings_response;
    use crate::settings::{AppSettings, QoderEdition, WorkBuddyEdition};

    #[test]
    fn settings_response_reports_effective_qoder_edition() {
        let mut settings = AppSettings::default();
        settings.language = Some("zh-CN".into());
        let json = serde_json::to_value(settings_response(settings.clone())).unwrap();
        // 没选版本：按存下的界面语言回落，和后端读写用的版本一致
        assert_eq!(json["effectiveQoderEdition"], "cn");
        assert!(json.get("qoderEdition").is_none());
        assert_eq!(json["language"], "zh-CN");

        settings.qoder_edition = Some(QoderEdition::Global);
        let json = serde_json::to_value(settings_response(settings)).unwrap();
        assert_eq!(json["effectiveQoderEdition"], "global");
        assert_eq!(json["qoderEdition"], "global");
    }

    #[test]
    fn settings_response_reports_effective_workbuddy_edition() {
        let mut settings = AppSettings::default();
        settings.language = Some("en".into());
        let json = serde_json::to_value(settings_response(settings.clone())).unwrap();
        assert_eq!(json["effectiveWorkbuddyEdition"], "global");
        assert!(json.get("workbuddyEdition").is_none());

        // 选过（或启动时固定过）的版本不看语言
        settings.workbuddy_edition = Some(WorkBuddyEdition::Cn);
        let json = serde_json::to_value(settings_response(settings)).unwrap();
        assert_eq!(json["effectiveWorkbuddyEdition"], "cn");
        assert_eq!(json["workbuddyEdition"], "cn");
    }
}

async fn export_config_download(
    State(state): State<WebApiState>,
    Query(query): Query<ExportConfigQuery>,
) -> Result<Response, ApiError> {
    let sql = state
        .app_state
        .db
        .export_sql_string()
        .map_err(|e| ApiError::internal(format!("failed to export config: {e}")))?;
    let filename = sanitize_export_sql_filename(query.filename);
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
        .map_err(|e| ApiError::internal(format!("failed to encode download filename: {e}")))?;

    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/sql; charset=utf-8"),
            ),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        Body::from(sql.into_bytes()),
    )
        .into_response())
}

async fn import_config_upload(
    State(state): State<WebApiState>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, ApiError> {
    let mut file_name: Option<String> = None;
    let mut sql_raw: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("failed to read upload field: {e}")))?
    {
        if field.name() != Some("file") {
            continue;
        }

        let current_file_name = field
            .file_name()
            .unwrap_or("cc-switch-import.sql")
            .to_string();
        let bytes = field.bytes().await.map_err(|e| {
            ApiError::bad_request(format!(
                "failed to read uploaded config file {current_file_name}: {e}"
            ))
        })?;

        let sql = String::from_utf8(bytes.to_vec()).map_err(|e| {
            ApiError::bad_request(format!(
                "uploaded config file must be valid UTF-8 SQL text: {e}"
            ))
        })?;

        file_name = Some(current_file_name);
        sql_raw = Some(sql);
        break;
    }

    let file_name = file_name.unwrap_or_else(|| "cc-switch-import.sql".to_string());
    if !file_name.to_ascii_lowercase().ends_with(".sql") {
        return Err(ApiError::bad_request("only .sql files are supported"));
    }

    let backup_id = state
        .app_state
        .db
        .import_sql_string(
            sql_raw
                .as_deref()
                .ok_or_else(|| ApiError::bad_request("missing uploaded config file"))?,
        )
        .map_err(|e| ApiError::internal(format!("failed to import config: {e}")))?;

    let warning = crate::commands::post_import_sync_warning_for_state(state.app_state.as_ref());
    if let Some(message) = warning.as_ref() {
        log::warn!("[Import] post-import sync warning: {message}");
    }

    let mut payload = json!({
        "success": true,
        "message": "SQL imported successfully",
        "backupId": backup_id,
    });
    if let Some(message) = warning {
        if let Some(object) = payload.as_object_mut() {
            object.insert("warning".to_string(), Value::String(message));
        }
    }

    Ok(Json(payload))
}

async fn migrate_from_cc_switch(State(state): State<WebApiState>) -> Result<Json<Value>, ApiError> {
    let result = state
        .app_state
        .db
        .migrate_from_cc_switch()
        .map_err(|error| {
            ApiError::internal(format!("failed to migrate from CC Switch: {error}"))
        })?;
    let warning = crate::commands::post_import_sync_warning_for_state(state.app_state.as_ref());
    let payload = serde_json::to_value(result).map_err(|error| {
        ApiError::internal(format!("failed to encode migration result: {error}"))
    })?;
    Ok(Json(crate::commands::attach_warning(payload, warning)))
}

async fn webdav_test_connection(
    Json(payload): Json<WebdavTestRequest>,
) -> Result<Json<Value>, ApiError> {
    crate::commands::webdav_test_connection_internal(
        payload.settings,
        payload.preserve_empty_password,
    )
    .await
    .map(Json)
    .map_err(|e| ApiError::bad_request(e.to_string()))
}

async fn webdav_sync_upload(
    State(state): State<WebApiState>,
    payload: Option<Json<WebdavUploadRequest>>,
) -> Result<Json<Value>, ApiError> {
    let request = payload.map(|Json(request)| request).unwrap_or_default();
    crate::commands::webdav_sync_upload_internal(
        state.app_state.db.clone(),
        request.allow_plaintext_overwrite,
    )
    .await
    .map(Json)
    .map_err(|e| ApiError::internal(format!("failed to upload webdav snapshot: {e}")))
}

async fn webdav_sync_download(State(state): State<WebApiState>) -> Result<Json<Value>, ApiError> {
    crate::commands::webdav_sync_download_internal(state.app_state.db.clone())
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to download webdav snapshot: {e}")))
}

async fn webdav_sync_save_settings(
    Json(payload): Json<WebdavSaveSettingsRequest>,
) -> Result<Json<Value>, ApiError> {
    crate::commands::webdav_sync_save_settings_internal(
        payload.settings,
        payload.password_touched,
        payload.encryption_key_touched,
    )
    .await
    .map(Json)
    .map_err(|e| ApiError::internal(format!("failed to save webdav sync settings: {e}")))
}

async fn webdav_sync_clear_settings() -> Result<Json<Value>, ApiError> {
    crate::commands::webdav_sync_clear_settings_internal()
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to clear webdav sync settings: {e}")))
}

async fn webdav_sync_fetch_remote_info() -> Result<Json<Value>, ApiError> {
    crate::commands::webdav_sync_fetch_remote_info_internal()
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to fetch webdav remote info: {e}")))
}

async fn save_settings(
    State(state): State<WebApiState>,
    Json(settings): Json<crate::settings::AppSettings>,
) -> Result<Json<bool>, ApiError> {
    let existing = crate::settings::get_settings();
    let app_state = state.app_state.clone();
    let saved = blocking_json(move || {
        crate::commands::save_settings_internal(app_state.as_ref(), settings)
    })
    .await?;
    crate::commands::resync_codex_stack_settings(state.app_state.as_ref(), &existing)
        .await
        .map_err(ApiError::internal)?;
    crate::commands::resync_codex_proxy_settings(state.app_state.as_ref(), &existing)
        .await
        .map_err(ApiError::internal)?;
    Ok(saved)
}

async fn codex_forces_multi_agent_v2() -> Result<Json<bool>, ApiError> {
    crate::commands::codex_forces_multi_agent_v2_internal()
        .map(Json)
        .map_err(ApiError::internal)
}

async fn get_codex_session_compression() -> Result<Json<bool>, ApiError> {
    crate::commands::get_codex_session_compression_internal()
        .map(Json)
        .map_err(ApiError::internal)
}

#[derive(Debug, Deserialize)]
struct CodexSessionCompressionRequest {
    enabled: bool,
}

async fn set_codex_session_compression(
    State(state): State<WebApiState>,
    Json(body): Json<CodexSessionCompressionRequest>,
) -> Result<Json<bool>, ApiError> {
    let db = state.app_state.db.clone();
    tokio::task::spawn_blocking(move || {
        crate::commands::set_codex_session_compression_internal(&db, body.enabled)
    })
    .await
    .map_err(|e| ApiError::internal(format!("Codex 会话压缩开关任务失败: {e}")))?
    .map(Json)
    .map_err(ApiError::internal)
}

async fn get_codex_sessions_disk_usage() -> Result<Json<u64>, ApiError> {
    tokio::task::spawn_blocking(crate::commands::get_codex_sessions_disk_usage_internal)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("统计 Codex 会话目录大小失败: {e}")))
}

async fn has_codex_unify_history_backup() -> Json<bool> {
    Json(crate::commands::has_codex_unify_history_backup_internal())
}

async fn restore_codex_unified_history(
) -> Result<Json<crate::commands::CodexUnifyHistoryRestoreResult>, ApiError> {
    tokio::task::spawn_blocking(crate::commands::restore_codex_unified_history_internal)
        .await
        .map_err(|error| ApiError::internal(format!("Codex history restore task failed: {error}")))?
        .map(Json)
        .map_err(|error| ApiError::internal(format!("failed to restore Codex history: {error}")))
}

async fn set_auto_launch(Json(payload): Json<EnabledRequest>) -> Result<Json<bool>, ApiError> {
    crate::commands::set_auto_launch_internal(payload.enabled)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to set auto launch: {e}")))
}

async fn apply_claude_plugin_config(
    Json(payload): Json<OfficialRequest>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::apply_claude_plugin_config_internal(payload.official)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to apply claude plugin config: {e}")))
}

async fn apply_claude_onboarding_skip() -> Result<Json<bool>, ApiError> {
    crate::commands::apply_claude_onboarding_skip_internal()
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to apply claude onboarding skip: {e}")))
}

async fn clear_claude_onboarding_skip() -> Result<Json<bool>, ApiError> {
    crate::commands::clear_claude_onboarding_skip_internal()
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to clear claude onboarding skip: {e}")))
}

async fn get_app_config_dir_override() -> Json<Option<String>> {
    Json(crate::commands::get_app_config_dir_override_internal().unwrap_or(None))
}

async fn get_app_config_dir() -> Result<Json<String>, ApiError> {
    crate::commands::get_app_config_dir_internal()
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load app config dir: {e}")))
}

async fn get_default_app_config_dir() -> Result<Json<String>, ApiError> {
    crate::commands::get_default_app_config_dir_internal()
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load default app config dir: {e}")))
}

async fn set_app_config_dir_override(
    Json(payload): Json<OptionalPathRequest>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::set_app_config_dir_override_internal(payload.path)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to save app config dir override: {e}")))
}

async fn get_common_config_snippet(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<Option<String>>, ApiError> {
    crate::commands::get_common_config_snippet_internal(state.app_state.as_ref(), &app)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load common config snippet: {e}")))
}

async fn set_common_config_snippet(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<SnippetRequest>,
) -> Result<StatusCode, ApiError> {
    match crate::commands::set_common_config_snippet_internal(
        state.app_state.as_ref(),
        &app,
        payload.snippet,
    ) {
        Ok(()) => {}
        Err(crate::commands::ConfigCommandError::BadRequest(message)) => {
            return Err(ApiError::bad_request(message));
        }
        Err(crate::commands::ConfigCommandError::Internal(message)) => {
            return Err(ApiError::internal(format!(
                "failed to save common config snippet: {message}"
            )));
        }
    }

    Ok(StatusCode::NO_CONTENT)
}

async fn extract_common_config_snippet(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<ExtractCommonConfigSnippetRequest>,
) -> Result<Json<String>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;

    let settings =
        if let Some(settings_config) = payload
            .settings_config
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            Some(serde_json::from_str(settings_config).map_err(|e| {
                ApiError::bad_request(crate::commands::invalid_json_format_error(e))
            })?)
        } else {
            None
        };

    match crate::commands::extract_common_config_snippet_internal(
        state.app_state.as_ref(),
        app_type,
        settings,
    ) {
        Ok(snippet) => Ok(Json(snippet)),
        Err(crate::commands::ConfigCommandError::BadRequest(message)) => {
            Err(ApiError::bad_request(message))
        }
        Err(crate::commands::ConfigCommandError::Internal(message)) => Err(ApiError::internal(
            format!("failed to extract common config snippet: {message}"),
        )),
    }
}

async fn update_toml_common_config_snippet(
    Json(payload): Json<UpdateTomlCommonConfigSnippetRequest>,
) -> Result<Json<String>, ApiError> {
    crate::services::provider::update_toml_common_config_snippet(
        &payload.config_toml,
        &payload.snippet_toml,
        payload.enabled,
    )
    .map(Json)
    .map_err(|error| ApiError::bad_request(error.to_string()))
}

async fn sync_current_providers_live(
    State(state): State<WebApiState>,
) -> Result<Json<Value>, ApiError> {
    crate::commands::sync_current_providers_live_internal(state.app_state.db.clone())
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to sync current providers to live: {e}")))
}

async fn get_rectifier_config(
    State(state): State<WebApiState>,
) -> Result<Json<RectifierConfig>, ApiError> {
    crate::commands::get_rectifier_config_internal(state.app_state.as_ref())
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load rectifier config: {e}")))
}

async fn set_rectifier_config(
    State(state): State<WebApiState>,
    Json(config): Json<RectifierConfig>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::set_rectifier_config_internal(state.app_state.as_ref(), config)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to save rectifier config: {e}")))
}

async fn get_optimizer_config(
    State(state): State<WebApiState>,
) -> Result<Json<OptimizerConfig>, ApiError> {
    crate::commands::get_optimizer_config_internal(state.app_state.as_ref())
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load optimizer config: {e}")))
}

async fn set_optimizer_config(
    State(state): State<WebApiState>,
    Json(config): Json<OptimizerConfig>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::set_optimizer_config_internal(state.app_state.as_ref(), config)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to save optimizer config: {e}")))
}

async fn get_privacy_filter_config(
    State(state): State<WebApiState>,
) -> Result<Json<PrivacyFilterConfig>, ApiError> {
    crate::commands::get_privacy_filter_config_internal(state.app_state.as_ref())
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load privacy filter config: {e}")))
}

async fn set_privacy_filter_config(
    State(state): State<WebApiState>,
    Json(config): Json<PrivacyFilterConfig>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::set_privacy_filter_config_internal(state.app_state.as_ref(), config)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to save privacy filter config: {e}")))
}

async fn get_log_config(State(state): State<WebApiState>) -> Result<Json<LogConfig>, ApiError> {
    crate::commands::get_log_config_internal(state.app_state.as_ref())
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to load log config: {e}")))
}

async fn set_log_config(
    State(state): State<WebApiState>,
    Json(config): Json<LogConfig>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::set_log_config_internal(state.app_state.as_ref(), config)
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to save log config: {e}")))
}

async fn get_stream_check_config(
    State(state): State<WebApiState>,
) -> Result<Json<crate::services::stream_check::StreamCheckConfig>, ApiError> {
    let config = crate::commands::get_stream_check_config_internal(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to load stream check config: {e}")))?;
    Ok(Json(config))
}

async fn set_stream_check_config(
    State(state): State<WebApiState>,
    Json(config): Json<crate::services::stream_check::StreamCheckConfig>,
) -> Result<StatusCode, ApiError> {
    crate::commands::save_stream_check_config_internal(state.app_state.as_ref(), config)
        .map_err(|e| ApiError::internal(format!("failed to save stream check config: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_managed_tool_versions(
    Json(payload): Json<ToolManagementRequest>,
) -> Result<Json<Vec<crate::commands::tool_management::ToolVersion>>, ApiError> {
    crate::commands::tool_management::get_tool_versions(payload.tools, payload.wsl_shell_by_tool)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn probe_tool_installations(
    Json(payload): Json<ProbeToolInstallationsRequest>,
) -> Result<Json<Vec<crate::commands::tool_management::ToolInstallationReport>>, ApiError> {
    crate::commands::tool_management::probe_tool_installations(
        payload.tools.unwrap_or_default(),
        payload.native_only,
        payload.install_method,
        payload.include_latest,
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

/// 「应用」页用的安装报告（上游 `get_tool_installation_reports`）。
async fn get_tool_installation_reports(
    Json(payload): Json<ToolManagementRequest>,
) -> Result<Json<Vec<crate::commands::tool_management::ToolInstallationReport>>, ApiError> {
    crate::commands::tool_management::get_tool_installation_reports(
        payload.tools.unwrap_or_default(),
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolInstallationUpdatesRequest {
    tool: String,
    path: Option<std::path::PathBuf>,
    include_latest: Option<bool>,
}

/// 逐处安装的最新版本和升级计划（上游 `get_tool_installation_updates`）。
async fn get_tool_installation_updates(
    Json(payload): Json<ToolInstallationUpdatesRequest>,
) -> Result<Json<Vec<crate::commands::tool_management::ToolInstallationUpdate>>, ApiError> {
    crate::commands::tool_management::get_tool_installation_updates(
        payload.tool,
        payload.path,
        payload.include_latest,
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
struct InstallManagerAvailabilityRequest {
    methods: Vec<crate::commands::tool_management::InstallMethod>,
}

/// 服务端这台机器上各包管理器可不可用（上游 `get_install_manager_availability`）。
async fn get_install_manager_availability(
    Json(payload): Json<InstallManagerAvailabilityRequest>,
) -> Result<Json<HashMap<String, bool>>, ApiError> {
    crate::commands::tool_management::get_install_manager_availability(payload.methods)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// 服务端的系统和架构。安装命令在服务端执行，前端不能拿浏览器所在的系统来挑渠道。
async fn get_tool_host_platform() -> Json<crate::commands::tool_management::ToolHostPlatform> {
    Json(crate::commands::tool_management::get_tool_host_platform())
}

#[derive(Debug, Deserialize)]
struct PreferredToolInstallationQuery {
    tool: String,
}

/// 某个工具有多处安装时 CC Switch 用哪处（上游 `get_preferred_tool_installation`）。
async fn get_preferred_tool_installation(
    Query(query): Query<PreferredToolInstallationQuery>,
) -> Result<Json<crate::commands::tool_management::PreferredToolInstallation>, ApiError> {
    crate::commands::tool_management::get_preferred_tool_installation(query.tool)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

#[derive(Debug, Deserialize)]
struct SetPreferredToolInstallationRequest {
    tool: String,
    path: Option<String>,
    enabled: Option<bool>,
}

/// 指定优先用哪处，或启用 / 停用某处。路径对不上后端扫描结果时拒绝。
async fn set_preferred_tool_installation(
    Json(payload): Json<SetPreferredToolInstallationRequest>,
) -> Result<Json<crate::commands::tool_management::PreferredToolInstallation>, ApiError> {
    crate::commands::tool_management::set_preferred_tool_installation(
        payload.tool,
        payload.path,
        payload.enabled,
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

/// 「应用」页的安装概览：只定位、不跑 `--version`（上游 `list_tool_installations`）。
async fn list_tool_installations(
    Json(payload): Json<ToolManagementRequest>,
) -> Result<Json<Vec<crate::commands::tool_management::ToolInstallationOverview>>, ApiError> {
    crate::commands::tool_management::list_tool_installations(payload.tools.unwrap_or_default())
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolUninstallPlanRequest {
    tool: String,
    wsl_shell_by_tool:
        Option<HashMap<String, crate::commands::tool_management::WslShellPreferenceInput>>,
}

/// 列出某个工具可卸载的安装位置：每处给出待执行的计划，或需要手动卸载的原因。
async fn prepare_tool_uninstall(
    Json(payload): Json<ToolUninstallPlanRequest>,
) -> Result<Json<Vec<crate::commands::tool_management::ToolUninstallCandidate>>, ApiError> {
    crate::commands::tool_management::prepare_tool_uninstall(
        payload.tool,
        payload.wsl_shell_by_tool,
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

async fn run_tool_lifecycle_action(
    Json(payload): Json<ToolManagementRequest>,
) -> Result<Json<bool>, ApiError> {
    crate::commands::tool_management::run_tool_lifecycle_action(
        payload.tools.unwrap_or_default(),
        payload.action.unwrap_or_default(),
        crate::commands::tool_management::ToolLifecycleOptions {
            wsl_shell_by_tool: payload.wsl_shell_by_tool,
            uninstall_plan: payload.uninstall_plan,
            update_plan: payload.update_plan,
            confirmed_update: payload.confirmed_update,
            install_method: payload.install_method,
        },
    )
    .await
    .map_err(ApiError::bad_request)?;
    Ok(Json(true))
}

async fn get_latest_release(
    Query(query): Query<LatestReleaseQuery>,
) -> Result<Json<crate::commands::LatestReleaseInfo>, Response> {
    crate::commands::get_latest_release_info(query.current_version)
        .await
        .map(Json)
        .map_err(latest_release_error_response)
}

/// 检查更新失败是 GitHub 那边的问题，不是本服务出错：限流回 503 并带 Retry-After，其他回 502
fn latest_release_error_response(error: crate::commands::ReleaseCheckError) -> Response {
    let body = Json(ErrorResponse {
        error: error.to_string(),
    });
    match error {
        crate::commands::ReleaseCheckError::RateLimited { retry_after_secs } => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(
                axum::http::header::RETRY_AFTER,
                retry_after_secs.to_string(),
            )],
            body,
        )
            .into_response(),
        crate::commands::ReleaseCheckError::Upstream(_) => {
            (StatusCode::BAD_GATEWAY, body).into_response()
        }
    }
}

async fn auth_start_login(
    State(state): State<WebApiState>,
    Json(payload): Json<AuthStartLoginRequest>,
) -> Result<Json<crate::commands::ManagedAuthDeviceCodeResponse>, ApiError> {
    let response = crate::commands::auth_start_login_internal(
        &payload.auth_provider,
        payload.target_account_id.as_deref(),
        payload.login_method.as_deref(),
        payload.github_domain.as_deref(),
        &state.copilot_auth_state,
        &state.codex_oauth_state,
        &state.xai_oauth_state,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to start auth login: {e}")))?;
    Ok(Json(response))
}

async fn auth_poll_for_account(
    State(state): State<WebApiState>,
    Json(payload): Json<AuthPollForAccountRequest>,
) -> Result<Json<Option<crate::commands::ManagedAuthAccount>>, ApiError> {
    let account = crate::commands::auth_poll_for_account_internal(
        state.app_state.as_ref(),
        &payload.auth_provider,
        &payload.device_code,
        &state.app_state.proxy_service,
        &state.copilot_auth_state,
        &state.codex_oauth_state,
        &state.xai_oauth_state,
    )
    .await
    .map_err(|e| {
        // 重复账号错误码原样透传，前端据此映射本地化提示（上游 92d52916）。
        if e == CodexOAuthError::DuplicateAccount.to_string() {
            ApiError {
                status: StatusCode::CONFLICT,
                message: e,
            }
        } else {
            ApiError::internal(format!("failed to poll auth account: {e}"))
        }
    })?;
    if account.is_some() {
        sync_account_cards(&state, &payload.auth_provider).await;
    }
    Ok(Json(account))
}

/// 用户刚登录或收录了账号：补上它的卡，并通知页面和托盘。
async fn sync_account_cards(state: &WebApiState, auth_provider: &str) {
    if let Some(app) =
        crate::services::provider::official_account_cards::app_for_auth_provider(auth_provider)
    {
        crate::commands::sync_official_cards_and_emit(&state.app_state, &app, true).await;
    }
}

async fn auth_cancel_login(
    State(state): State<WebApiState>,
    Json(payload): Json<AuthPollForAccountRequest>,
) -> Result<Json<bool>, ApiError> {
    let cancelled = crate::commands::auth_cancel_login_internal(
        &payload.auth_provider,
        &payload.device_code,
        &state.codex_oauth_state,
    )
    .await
    .map_err(ApiError::bad_request)?;
    // 没什么可取消的：登录可能刚好完成了，让页面重新读一次账号和卡
    if !cancelled {
        if let Some(app) = crate::services::provider::official_account_cards::app_for_auth_provider(
            &payload.auth_provider,
        ) {
            crate::commands::emit_official_cards_updated(&app);
        }
    }
    Ok(Json(cancelled))
}

async fn auth_get_status(
    State(state): State<WebApiState>,
    Path(auth_provider): Path<String>,
) -> Result<Json<crate::commands::ManagedAuthStatus>, ApiError> {
    let status = crate::commands::auth_get_status_internal(
        &auth_provider,
        &state.copilot_auth_state,
        &state.codex_oauth_state,
        &state.xai_oauth_state,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to load auth status: {e}")))?;
    // 这几个应用查看状态时会读客户端当前登录，可能更新账号表或当前账号
    if matches!(
        auth_provider.as_str(),
        "agy_oauth" | "workbuddy_account" | "codebuddy_oauth" | "stepcode_oauth"
    ) {
        if let Some(app) =
            crate::services::provider::official_account_cards::app_for_auth_provider(&auth_provider)
        {
            crate::commands::sync_official_cards_and_emit(&state.app_state, &app, false).await;
        }
    }
    Ok(Json(status))
}

async fn auth_remove_account(
    State(state): State<WebApiState>,
    Json(payload): Json<AuthAccountRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::auth_remove_account_internal(
        state.app_state.as_ref(),
        &payload.auth_provider,
        &payload.account_id,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to remove auth account: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn auth_set_default_account(
    State(state): State<WebApiState>,
    Json(payload): Json<AuthAccountRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::auth_set_default_account_internal(
        &state.app_state,
        &payload.auth_provider,
        &payload.account_id,
        &state.copilot_auth_state,
        &state.codex_oauth_state,
        &state.xai_oauth_state,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to set default auth account: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn auth_logout(
    State(state): State<WebApiState>,
    Json(payload): Json<AuthStartLoginRequest>,
) -> Result<StatusCode, ApiError> {
    let result = crate::commands::auth_logout_internal(
        state.app_state.as_ref(),
        &payload.auth_provider,
        &state.copilot_auth_state,
        &state.codex_oauth_state,
        &state.xai_oauth_state,
    )
    .await;
    // 登出保留卡（账号不在了就隐藏）。报错时也通知：账号可能已经清掉，只是后续步骤失败
    if let Some(app) = crate::services::provider::official_account_cards::app_for_auth_provider(
        &payload.auth_provider,
    ) {
        crate::commands::emit_official_cards_updated(&app);
    }
    result.map_err(|e| ApiError::internal(format!("failed to logout auth provider: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

/// 当前默认账号可供用户选择的 Copilot 模型，加上账号是否支持 Auto 路由。
async fn get_copilot_models(
    State(state): State<WebApiState>,
) -> Result<Json<crate::proxy::providers::copilot_auth::CopilotModelOptions>, ApiError> {
    let auth_manager = state.copilot_auth_state.read().await;
    let models = auth_manager
        .fetch_model_options()
        .await
        .map_err(|e| ApiError::internal(format!("failed to load copilot models: {e}")))?;
    Ok(Json(models))
}

/// 指定账号可供用户选择的 Copilot 模型，加上账号是否支持 Auto 路由。
async fn get_copilot_models_for_account(
    State(state): State<WebApiState>,
    Path(account_id): Path<String>,
) -> Result<Json<crate::proxy::providers::copilot_auth::CopilotModelOptions>, ApiError> {
    let auth_manager = state.copilot_auth_state.read().await;
    let models = auth_manager
        .fetch_model_options_for_account(&account_id)
        .await
        .map_err(|e| {
            ApiError::internal(format!(
                "failed to load copilot models for account {account_id}: {e}"
            ))
        })?;
    Ok(Json(models))
}

async fn get_copilot_usage(
    State(state): State<WebApiState>,
) -> Result<Json<crate::proxy::providers::copilot_auth::CopilotUsageResponse>, ApiError> {
    let auth_manager = state.copilot_auth_state.read().await;
    let usage = auth_manager
        .fetch_usage()
        .await
        .map_err(|e| ApiError::internal(format!("failed to load copilot usage: {e}")))?;
    Ok(Json(usage))
}

async fn get_copilot_usage_for_account(
    State(state): State<WebApiState>,
    Path(account_id): Path<String>,
) -> Result<Json<crate::proxy::providers::copilot_auth::CopilotUsageResponse>, ApiError> {
    let auth_manager = state.copilot_auth_state.read().await;
    let usage = auth_manager
        .fetch_usage_for_account(&account_id)
        .await
        .map_err(|e| {
            ApiError::internal(format!(
                "failed to load copilot usage for account {account_id}: {e}"
            ))
        })?;
    Ok(Json(usage))
}

/// 服务端这台机器上的 VS Code Stable / Insiders Profile（Copilot CLI 模型同步的目标）。
async fn get_copilot_vscode_targets() -> Result<Json<Vec<String>>, ApiError> {
    tokio::task::spawn_blocking(crate::copilot_vscode::discover_vscode_targets)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("VS Code profile discovery task failed: {e}")))
}

async fn get_copilot_vscode_sync_status(
) -> Result<Json<crate::copilot_vscode::SyncStatus>, ApiError> {
    tokio::task::spawn_blocking(crate::copilot_config::vscode_sync_status)
        .await
        .map_err(|e| ApiError::internal(format!("VS Code sync status task failed: {e}")))?
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}

async fn sync_copilot_vscode() -> Result<Json<()>, ApiError> {
    tokio::task::spawn_blocking(crate::copilot_config::sync_vscode)
        .await
        .map_err(|e| ApiError::internal(format!("VS Code synchronization task failed: {e}")))?
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}

/// Copilot CLI 当前登录的账号（`~/.copilot/config.json` 的 `lastLoggedInUser`），以及授权中心里
/// 按用户名和域名对上的账号 ID。官方 Copilot CLI 卡没绑账号时，额度跟着它查。没登录时为 `null`。
async fn get_copilot_cli_signed_in_account(
    State(state): State<WebApiState>,
) -> Result<Json<Option<crate::copilot_config::CopilotCliSignedInAccount>>, ApiError> {
    let login = tokio::task::spawn_blocking(crate::copilot_config::cli_login)
        .await
        .map_err(|e| ApiError::internal(format!("后台任务失败: {e}")))?;
    let Some((login, github_domain)) = login else {
        return Ok(Json(None));
    };
    let accounts = state
        .copilot_auth_state
        .read()
        .await
        .get_status()
        .await
        .accounts;
    Ok(Json(Some(crate::copilot_config::match_signed_in_account(
        login,
        github_domain,
        &accounts,
    ))))
}

/// `force` / `maxAgeSecs` 目前只对 Antigravity（问 agy 自己的 `/usage`）有意义。
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionQuotaQuery {
    #[serde(default)]
    force: bool,
    #[serde(default)]
    max_age_secs: Option<u64>,
}

async fn get_subscription_quota(
    State(state): State<WebApiState>,
    Path(tool): Path<String>,
    Query(query): Query<SubscriptionQuotaQuery>,
) -> Result<Json<crate::services::subscription::SubscriptionQuota>, ApiError> {
    let quota = crate::commands::get_subscription_quota_internal(
        tool,
        Some(&state.xai_oauth_state),
        query.force,
        query.max_age_secs,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to load subscription quota: {e}")))?;
    Ok(Json(quota))
}

async fn get_codex_oauth_quota(
    State(state): State<WebApiState>,
    Query(query): Query<ManagedAccountQuotaQuery>,
) -> Result<Json<crate::services::subscription::SubscriptionQuota>, ApiError> {
    let quota =
        crate::commands::get_codex_oauth_quota_internal(query.account_id, &state.codex_oauth_state)
            .await
            .map_err(|e| ApiError::internal(format!("failed to load codex oauth quota: {e}")))?;
    Ok(Json(quota))
}

async fn get_xai_oauth_quota(
    State(state): State<WebApiState>,
    Query(query): Query<ManagedAccountQuotaQuery>,
) -> Result<Json<crate::services::subscription::SubscriptionQuota>, ApiError> {
    let quota =
        crate::commands::get_xai_oauth_quota_internal(query.account_id, &state.xai_oauth_state)
            .await
            .map_err(|e| ApiError::internal(format!("failed to load xAI oauth quota: {e}")))?;
    Ok(Json(quota))
}

async fn get_coding_plan_quota(
    Json(payload): Json<CredentialQueryRequest>,
) -> Result<Json<crate::services::subscription::SubscriptionQuota>, ApiError> {
    let quota = crate::commands::get_coding_plan_quota_internal(
        payload.base_url,
        payload.api_key,
        payload.proxy_url,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to load coding plan quota: {e}")))?;
    Ok(Json(quota))
}

async fn get_balance(
    Json(payload): Json<CredentialQueryRequest>,
) -> Result<Json<crate::provider::UsageResult>, ApiError> {
    let result =
        crate::commands::get_balance_internal(payload.base_url, payload.api_key, payload.proxy_url)
            .await
            .map_err(|e| ApiError::internal(format!("failed to load balance: {e}")))?;
    Ok(Json(result))
}

async fn get_env_conflicts(
    Path(app): Path<String>,
) -> Result<Json<Vec<crate::services::env_checker::EnvConflict>>, ApiError> {
    let conflicts = crate::commands::check_env_conflicts_internal(app)
        .map_err(|e| ApiError::internal(format!("failed to check env conflicts: {e}")))?;
    Ok(Json(conflicts))
}

async fn delete_env_conflicts(
    Json(payload): Json<EnvConflictListRequest>,
) -> Result<Json<crate::services::env_manager::BackupInfo>, ApiError> {
    let backup = crate::commands::delete_env_vars_internal(payload.conflicts)
        .map_err(|e| ApiError::internal(format!("failed to delete env vars: {e}")))?;
    Ok(Json(backup))
}

async fn create_db_backup(State(state): State<WebApiState>) -> Result<Json<String>, ApiError> {
    crate::commands::create_db_backup_internal(state.app_state.db.clone())
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to create database backup: {e}")))
}

async fn list_db_backups() -> Result<Json<Vec<crate::database::backup::BackupEntry>>, ApiError> {
    let backups = crate::database::Database::list_backups()
        .map_err(|e| ApiError::internal(format!("failed to list database backups: {e}")))?;
    Ok(Json(backups))
}

async fn list_backup_locations(
) -> Result<Json<Vec<crate::services::backup_storage::BackupLocation>>, ApiError> {
    tokio::task::spawn_blocking(crate::services::backup_storage::list_locations)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to list backup locations: {e}")))
}

async fn delete_backup_location(Path(id): Path<String>) -> Result<Json<u64>, ApiError> {
    tokio::task::spawn_blocking(move || crate::services::backup_storage::delete_location(&id))
        .await
        .map_err(|e| ApiError::internal(format!("failed to delete backup location: {e}")))?
        .map(Json)
        .map_err(|e| ApiError::bad_request(e.to_string()))
}

async fn restore_db_backup(
    State(state): State<WebApiState>,
    Path(filename): Path<String>,
) -> Result<Json<Value>, ApiError> {
    crate::commands::restore_db_backup_internal(state.app_state.clone(), filename)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to restore database backup: {e}")))
}

async fn rename_db_backup(
    Json(payload): Json<RenameBackupRequest>,
) -> Result<Json<String>, ApiError> {
    let filename =
        crate::database::Database::rename_backup(&payload.old_filename, &payload.new_name)
            .map_err(|e| ApiError::internal(format!("failed to rename database backup: {e}")))?;
    Ok(Json(filename))
}

async fn delete_db_backup(Path(filename): Path<String>) -> Result<StatusCode, ApiError> {
    crate::database::Database::delete_backup(&filename)
        .map_err(|e| ApiError::internal(format!("failed to delete database backup: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_providers(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<ProvidersResponse>, ApiError> {
    let providers = crate::commands::get_providers_internal(state.app_state.as_ref(), app.clone())
        .await
        .map_err(|e| ApiError::internal(format!("failed to load providers: {e}")))?;
    let current_provider_id =
        crate::commands::get_current_provider_internal(state.app_state.as_ref(), app)
            .map_err(|e| ApiError::internal(format!("failed to load current provider: {e}")))?;

    Ok(Json(ProvidersResponse {
        providers,
        current_provider_id,
    }))
}

/// 库里读不出来的供应商：不在 `GET /api/providers/:app` 里，界面单独列出、只能删除（上游 fca6b1bb）。
async fn get_unreadable_providers(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<Vec<crate::database::UnreadableEntry>>, ApiError> {
    let entries = crate::commands::get_unreadable_providers_internal(state.app_state.as_ref(), app)
        .map_err(|e| ApiError::internal(format!("failed to load unreadable providers: {e}")))?;
    Ok(Json(entries))
}

async fn get_current_provider(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<String>, ApiError> {
    let current_provider_id =
        crate::commands::get_current_provider_internal(state.app_state.as_ref(), app)
            .map_err(|e| ApiError::internal(format!("failed to load current provider: {e}")))?;

    Ok(Json(current_provider_id))
}

/// 查配置目录时可选的 Qoder / WorkBuddy 版本：设置页切了版本还没保存时按页面上的版本查
/// （上游 #10319、06984b52）。
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigDirQuery {
    #[serde(default)]
    qoder_edition: Option<crate::settings::QoderEdition>,
    #[serde(default)]
    workbuddy_edition: Option<crate::settings::WorkBuddyEdition>,
}

async fn get_config_dir(
    Path(app): Path<String>,
    Query(query): Query<ConfigDirQuery>,
) -> Result<Json<String>, ApiError> {
    let dir =
        crate::commands::get_config_dir_internal(app, query.qoder_edition, query.workbuddy_edition)
            .map_err(|e| ApiError::internal(format!("failed to load config dir: {e}")))?;
    Ok(Json(dir))
}

async fn get_default_config_dir(
    Path(app): Path<String>,
    Query(query): Query<ConfigDirQuery>,
) -> Result<Json<String>, ApiError> {
    let dir = crate::commands::get_default_config_dir_internal(
        app,
        query.qoder_edition,
        query.workbuddy_edition,
    )
    .map_err(|e| ApiError::internal(format!("failed to load default config dir: {e}")))?;
    Ok(Json(dir))
}

async fn get_omo_local_file() -> Result<Json<OmoLocalFileData>, ApiError> {
    let data = crate::commands::read_omo_local_file_internal()
        .await
        .map_err(|e| ApiError::internal(format!("failed to read OMO local file: {e}")))?;
    Ok(Json(data))
}

async fn get_current_omo_provider_id(
    State(state): State<WebApiState>,
) -> Result<Json<String>, ApiError> {
    let provider_id =
        crate::commands::get_current_omo_provider_id_internal(state.app_state.as_ref())
            .await
            .map_err(|e| ApiError::internal(format!("failed to load current OMO provider: {e}")))?;
    Ok(Json(provider_id))
}

async fn disable_current_omo(State(state): State<WebApiState>) -> Result<StatusCode, ApiError> {
    crate::commands::disable_current_omo_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to disable OMO provider: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_omo_slim_local_file() -> Result<Json<OmoLocalFileData>, ApiError> {
    let data = crate::commands::read_omo_slim_local_file_internal()
        .await
        .map_err(|e| ApiError::internal(format!("failed to read OMO Slim local file: {e}")))?;
    Ok(Json(data))
}

async fn get_current_omo_slim_provider_id(
    State(state): State<WebApiState>,
) -> Result<Json<String>, ApiError> {
    let provider_id =
        crate::commands::get_current_omo_slim_provider_id_internal(state.app_state.as_ref())
            .await
            .map_err(|e| {
                ApiError::internal(format!("failed to load current OMO Slim provider: {e}"))
            })?;
    Ok(Json(provider_id))
}

async fn disable_current_omo_slim(
    State(state): State<WebApiState>,
) -> Result<StatusCode, ApiError> {
    crate::commands::disable_current_omo_slim_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to disable OMO Slim provider: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ClaudeEditorSaveRequest {
    provider: Provider,
    editor: crate::services::provider::claude_editor::EditorSave,
    add: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiEditorViewRequest {
    settings: serde_json::Value,
    category: Option<String>,
    provider_id: Option<String>,
    /// Codex 草稿的 meta（GitHub Copilot 托管身份）；给了就优先于已存卡片的 meta
    #[serde(default)]
    meta: Option<crate::provider::ProviderMeta>,
}

/// 分好几步、停在中间会留下半成品的操作：放到独立任务里做完。浏览器断开（点完就关页面）时
/// axum 会丢掉处理函数，直接在里面 await 的话，后面的导入、退回直连就没人做了。
async fn run_to_completion<T: Send + 'static, E: std::fmt::Display + Send + 'static>(
    work: impl std::future::Future<Output = Result<T, E>> + Send + 'static,
) -> Result<Json<T>, ApiError> {
    tokio::spawn(work)
        .await
        .map_err(|e| ApiError::internal(format!("后台任务失败: {e}")))?
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}

#[cfg(test)]
mod run_to_completion_tests {
    use super::run_to_completion;
    use std::time::Duration;

    /// 请求被丢掉后，已经开始的操作照样做完。
    #[tokio::test]
    async fn work_finishes_after_the_browser_disconnects() {
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        let request = tokio::spawn(run_to_completion(async move {
            started_tx.send(()).unwrap();
            go_rx.await.unwrap();
            done_tx.send(()).unwrap();
            Ok::<_, std::convert::Infallible>(())
        }));
        started_rx.await.unwrap();
        request.abort();
        assert!(request.await.is_err_and(|error| error.is_cancelled()));

        go_tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), done_rx)
            .await
            .expect("work was dropped with the request")
            .unwrap();
    }
}

/// 同步供应商服务会等待模式锁、后台模型读取或服务停止；保持 Tokio 调度线程可运行。
async fn blocking_json<T: Send + 'static, E: std::fmt::Display + Send + 'static>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<Json<T>, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::internal(format!("后台任务失败: {e}")))?
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}

/// 增、改、删供应商：除了做完，还报告有没有改到要重启客户端才生效的配置。
async fn save_provider_json<T, E>(
    state: WebApiState,
    app: impl AsRef<str> + Send + 'static,
    work: impl FnOnce(&AppState) -> Result<T, E> + Send + 'static,
) -> Result<Json<ProviderSaveResult>, ApiError>
where
    T: 'static,
    E: std::fmt::Display + Send + 'static,
{
    blocking_json(move || {
        let app_state = state.app_state.as_ref();
        crate::live::client_files::track(&app_state.db, app.as_ref(), || work(app_state))
    })
    .await
}

async fn gemini_editor_view(
    State(state): State<WebApiState>,
    Json(payload): Json<GeminiEditorViewRequest>,
) -> Result<Json<crate::services::provider::claude_editor::EditorView>, ApiError> {
    let category = if let Some(id) = payload.provider_id.as_deref() {
        let row = state
            .app_state
            .db
            .get_provider_by_id(id, &AppType::Gemini)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        if row
            .as_ref()
            .is_some_and(crate::services::provider::gemini_direct::is_official)
        {
            Some("official".to_string())
        } else {
            payload.category
        }
    } else {
        payload.category
    };
    blocking_json(move || {
        crate::services::provider::ProviderService::gemini_editor_view(
            state.app_state.as_ref(),
            &payload.settings,
            category.as_deref(),
        )
    })
    .await
}

async fn save_gemini_editor(
    State(state): State<WebApiState>,
    Json(payload): Json<ClaudeEditorSaveRequest>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, "gemini", move |state| {
        crate::services::provider::ProviderService::save_gemini(
            state,
            payload.provider,
            Some(payload.editor),
            payload.add,
        )
    })
    .await
}

async fn codex_editor_view(
    State(state): State<WebApiState>,
    Json(payload): Json<GeminiEditorViewRequest>,
) -> Result<Json<crate::services::provider::claude_editor::EditorView>, ApiError> {
    let row = match payload.provider_id.as_deref() {
        Some(id) => state
            .app_state
            .db
            .get_provider_by_id(id, &AppType::Codex)
            .map_err(|e| ApiError::internal(e.to_string()))?,
        None => None,
    };
    let category = if row
        .as_ref()
        .is_some_and(crate::services::provider::codex_direct::is_official)
    {
        Some("official".to_string())
    } else {
        payload.category
    };
    // 显式传来的草稿 meta（含空值）优先；没传时沿用已存卡片的 meta
    let meta = payload.meta.or_else(|| row.and_then(|row| row.meta));
    blocking_json(move || {
        crate::services::provider::ProviderService::codex_editor_view_with_meta(
            state.app_state.as_ref(),
            payload.provider_id.as_deref(),
            &payload.settings,
            category.as_deref(),
            meta.as_ref(),
        )
    })
    .await
}

async fn save_codex_editor(
    State(state): State<WebApiState>,
    Json(payload): Json<ClaudeEditorSaveRequest>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, "codex", move |state| {
        crate::services::provider::ProviderService::save_codex(
            state,
            payload.provider,
            Some(payload.editor),
            payload.add,
        )
    })
    .await
}

async fn grok_editor_view(
    State(state): State<WebApiState>,
    Json(payload): Json<GeminiEditorViewRequest>,
) -> Result<Json<crate::services::provider::claude_editor::EditorView>, ApiError> {
    let category = if let Some(id) = payload.provider_id.as_deref() {
        let row = state
            .app_state
            .db
            .get_provider_by_id(id, &AppType::GrokBuild)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        if row
            .as_ref()
            .is_some_and(crate::services::provider::grok_direct::is_official)
        {
            Some("official".to_string())
        } else {
            payload.category
        }
    } else {
        payload.category
    };
    blocking_json(move || {
        crate::services::provider::ProviderService::grok_editor_view(
            state.app_state.as_ref(),
            &payload.settings,
            category.as_deref(),
        )
    })
    .await
}

async fn save_grok_editor(
    State(state): State<WebApiState>,
    Json(payload): Json<ClaudeEditorSaveRequest>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, "grokbuild", move |state| {
        let id = payload.provider.id.clone();
        let previous = crate::web_grok::card(state, &id);
        let result = crate::services::provider::ProviderService::save_grok(
            state,
            payload.provider,
            Some(payload.editor),
            payload.add,
        )?;
        if payload.add {
            crate::web_grok::after_switch(state, &id);
        } else {
            crate::web_grok::after_edit(state, previous, Some(&id));
        }
        Ok::<_, crate::error::AppError>(result)
    })
    .await
}

/// Antigravity 编辑器：底部显示切到这张卡之后的 `~/.gemini/config/config.json`（上游 840b3b25）。
async fn agy_editor_view(
    State(state): State<WebApiState>,
    Json(payload): Json<GeminiEditorViewRequest>,
) -> Result<Json<crate::services::provider::claude_editor::EditorView>, ApiError> {
    let category = if let Some(id) = payload.provider_id.as_deref() {
        let row = state
            .app_state
            .db
            .get_provider_by_id(id, &AppType::Agy)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        if row
            .as_ref()
            .is_some_and(crate::services::provider::agy_direct::is_official)
        {
            Some("official".to_string())
        } else {
            payload.category
        }
    } else {
        payload.category
    };
    blocking_json(move || {
        crate::services::provider::ProviderService::agy_editor_view(
            state.app_state.as_ref(),
            &payload.settings,
            category.as_deref(),
        )
    })
    .await
}

async fn save_agy_editor(
    State(state): State<WebApiState>,
    Json(payload): Json<ClaudeEditorSaveRequest>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, "agy", move |state| {
        crate::services::provider::ProviderService::save_agy(
            state,
            payload.provider,
            Some(payload.editor),
            payload.add,
        )
    })
    .await
}

async fn claude_editor_view(
    State(state): State<WebApiState>,
    Json(settings): Json<serde_json::Value>,
) -> Result<Json<crate::services::provider::claude_editor::EditorView>, ApiError> {
    blocking_json(move || {
        crate::services::provider::ProviderService::claude_editor_view(
            state.app_state.as_ref(),
            &settings,
        )
    })
    .await
}

async fn save_claude_editor(
    State(state): State<WebApiState>,
    Json(payload): Json<ClaudeEditorSaveRequest>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, "claude", move |state| {
        crate::services::provider::ProviderService::save_claude(
            state,
            payload.provider,
            Some(payload.editor),
            payload.add,
        )
    })
    .await
}

async fn add_provider(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<AddProviderRequest>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, app.clone(), move |state| {
        if payload.without_switching {
            return crate::commands::add_provider_without_switching_internal(
                state,
                app,
                payload.provider,
            );
        }
        crate::commands::add_provider_internal(state, app, payload.provider, payload.add_to_live)
    })
    .await
}

async fn update_provider(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(provider): Json<Provider>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, app.clone(), move |state| {
        crate::commands::update_provider_internal(state, app, Some(id), provider)
    })
    .await
}

async fn delete_provider(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<ProviderSaveResult>, ApiError> {
    save_provider_json(state, app.clone(), move |state| {
        crate::commands::delete_provider_internal(state, app, id)
    })
    .await
}

async fn switch_provider(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<SwitchResult>, ApiError> {
    let (event_app, event_id) = (app.clone(), id.clone());
    let result = blocking_json(move || {
        crate::commands::switch_provider_by_name_internal(state.app_state.as_ref(), app, id)
    })
    .await?;
    // 别的标签页 / 客户端也打开着时，靠这条推送刷新当前供应商（发起切换的页面自己会失效）。
    emit_provider_changed(&event_app, &event_id, "switch");
    Ok(result)
}

/// 手动切换、故障转移队列增删后通知所有打开的页面；前端按 `provider-switched` 失效该应用的
/// 供应商列表、模式视图和故障转移队列。别名（如 `copilot-cli`）按规范名发。
pub(crate) fn emit_provider_changed(app: &str, provider_id: &str, source: &str) {
    let app_type = AppType::from_str(app)
        .map(|app| app.as_str().to_string())
        .unwrap_or_else(|_| app.to_string());
    crate::events::emit(
        "provider-switched",
        json!({ "appType": app_type, "providerId": provider_id, "source": source }),
    );
}

async fn open_provider_terminal(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(payload): Json<OpenProviderTerminalRequest>,
) -> Result<Json<bool>, ApiError> {
    let opened = crate::commands::open_provider_terminal_internal(
        state.app_state.as_ref(),
        app,
        id,
        payload.cwd,
        payload.skip_permissions,
        payload.extra_args,
        payload.agy_use_current_login,
    )
    .map_err(|e| ApiError::internal(format!("failed to open provider terminal: {e}")))?;
    Ok(Json(opened))
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RequestedMode {
    Direct,
    Routing,
    Aggregation,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetModeRequest {
    mode: RequestedMode,
    route_provider_id: Option<String>,
}

async fn get_app_mode(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<crate::mode::controller::ModeView>, ApiError> {
    let app = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::mode::controller::view(&state.app_state, &app)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}
async fn set_app_mode(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<SetModeRequest>,
) -> Result<StatusCode, ApiError> {
    let app = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    match payload.mode {
        RequestedMode::Direct => crate::mode::controller::exit(&state.app_state, &app).await,
        RequestedMode::Routing | RequestedMode::Aggregation => {
            crate::mode::controller::enter_mode(
                &state.app_state,
                &app,
                payload.route_provider_id.as_deref(),
                matches!(payload.mode, RequestedMode::Aggregation),
            )
            .await
        }
    }
    .map_err(|e| ApiError::internal(e.to_string()))?;
    crate::web_grok::after_mode(&state.app_state, &app).await;
    Ok(StatusCode::NO_CONTENT)
}
async fn set_aggregation_member(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
    Json(payload): Json<EnabledRequest>,
) -> Result<StatusCode, ApiError> {
    let app = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::mode::controller::set_stack_member(&state.app_state, &app, &id, payload.enabled)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}
/// Claude Code 聚合模式：一次保存四档绑定，跟客户端契约同一次操作落定。
async fn set_stack_role_bindings(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(bindings): Json<crate::mode::state::StackRoleBindings>,
) -> Result<StatusCode, ApiError> {
    let app = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::mode::controller::set_stack_role_bindings(&state.app_state, &app, bindings)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}
async fn restart_proxy_service(
    State(state): State<WebApiState>,
    Json(config): Json<GlobalProxyConfig>,
) -> Result<StatusCode, ApiError> {
    crate::mode::controller::configure_service(&state.app_state, config, true)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Codex 聚合的模型被路由那家自己的模型目录挡住时，改用 CC Switch 生成的目录。返回之后
/// 还剩的提示。
async fn adopt_codex_stack_catalog(
    State(state): State<WebApiState>,
) -> Result<Json<Option<&'static str>>, ApiError> {
    crate::mode::controller::adopt_codex_stack_catalog(&state.app_state)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(e.to_string()))
}

/// 用户关掉「Codex 可能还在用旧的」提示（看不到进程时出的那种）：记下现在的模型目录和文件
/// 登录，同一份不再提示。
async fn acknowledge_codex_stale_clients() -> Result<StatusCode, ApiError> {
    crate::services::provider::codex_direct::off_runtime(|| {
        crate::services::provider::codex_client_catalog::acknowledge(
            &crate::live::engine::DeviceStore::for_device(),
        )
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn restart_codex_daemon(
) -> Result<Json<crate::services::provider::codex_client_catalog::RestartOutcome>, ApiError> {
    blocking_json(|| {
        crate::services::provider::codex_client_catalog::restart_daemon(
            &crate::live::engine::DeviceStore::for_device(),
        )
    })
    .await
}

async fn get_proxy_status(State(state): State<WebApiState>) -> Result<Json<ProxyStatus>, ApiError> {
    let status = crate::commands::get_proxy_status_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to load proxy status: {e}")))?;
    Ok(Json(status))
}

async fn get_proxy_takeover_status(
    State(state): State<WebApiState>,
) -> Result<Json<ProxyTakeoverStatus>, ApiError> {
    let status = crate::commands::get_proxy_takeover_status_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to load proxy takeover status: {e}")))?;
    Ok(Json(status))
}

async fn get_global_proxy_config(
    State(state): State<WebApiState>,
) -> Result<Json<GlobalProxyConfig>, ApiError> {
    let config = crate::commands::get_global_proxy_config_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to load global proxy config: {e}")))?;
    Ok(Json(config))
}

#[derive(Debug, Deserialize)]
struct ProxyClientHostRequest {
    host: String,
}

/// 客户端地址：写进客户端配置的代理主机，空表示按监听地址推。
async fn get_proxy_client_host() -> Json<String> {
    Json(crate::settings::get_proxy_client_host().unwrap_or_default())
}

/// 保存客户端地址并按新地址重写接上路由的客户端；重写失败时地址也已经存下，原样再保存就是重试。
async fn set_proxy_client_host(
    State(state): State<WebApiState>,
    Json(payload): Json<ProxyClientHostRequest>,
) -> Result<StatusCode, ApiError> {
    crate::mode::controller::set_proxy_client_host(state.app_state.as_ref(), &payload.host)
        .await
        .map_err(|e| ApiError::internal(format!("failed to save proxy client host: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_proxy_config_for_app(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<AppProxyConfig>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let config =
        crate::commands::get_proxy_config_for_app_internal(state.app_state.as_ref(), &app_type)
            .await
            .map_err(|e| ApiError::internal(format!("failed to load app proxy config: {e}")))?;
    Ok(Json(config))
}

async fn get_claude_desktop_status(
    State(state): State<WebApiState>,
) -> Result<Json<crate::claude_desktop_config::ClaudeDesktopStatus>, ApiError> {
    let status = crate::commands::get_claude_desktop_status_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to load claude-desktop status: {e}")))?;
    Ok(Json(status))
}

async fn get_claude_desktop_default_routes(
) -> Json<Vec<crate::claude_desktop_config::ClaudeDesktopDefaultRoute>> {
    Json(crate::commands::get_claude_desktop_default_routes_internal())
}

async fn start_proxy_server(
    State(state): State<WebApiState>,
) -> Result<Json<ProxyServerInfo>, ApiError> {
    let info = crate::commands::start_proxy_server_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to start proxy server: {e}")))?;
    Ok(Json(info))
}

async fn stop_proxy_with_restore(State(state): State<WebApiState>) -> Result<StatusCode, ApiError> {
    crate::commands::stop_proxy_with_restore_internal(state.app_state.as_ref())
        .await
        .map_err(|e| ApiError::internal(format!("failed to stop proxy server: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update_global_proxy_config(
    State(state): State<WebApiState>,
    Json(config): Json<GlobalProxyConfig>,
) -> Result<StatusCode, ApiError> {
    crate::commands::update_global_proxy_config_internal(state.app_state.as_ref(), config)
        .await
        .map_err(|e| ApiError::internal(format!("failed to update global proxy config: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_global_proxy_url(
    State(state): State<WebApiState>,
) -> Result<Json<Option<String>>, ApiError> {
    let url = crate::commands::get_global_proxy_url_internal(state.app_state.as_ref())
        .map_err(|e| ApiError::internal(format!("failed to load global proxy url: {e}")))?;
    Ok(Json(url))
}

async fn set_global_proxy_url(
    State(state): State<WebApiState>,
    Json(payload): Json<ValueRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::set_global_proxy_url_internal(state.app_state.as_ref(), payload.value)
        .map_err(ApiError::bad_request)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn test_proxy_url(
    Json(payload): Json<ValueRequest>,
) -> Result<Json<crate::commands::ProxyTestResult>, ApiError> {
    let result = crate::commands::test_proxy_url_internal(payload.value)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(result))
}

async fn scan_local_proxies() -> Json<Vec<crate::commands::DetectedProxy>> {
    Json(crate::commands::scan_local_proxies_internal().await)
}

/// 设置 › 网络的 IP 诊断：经已保存的全局代理（空值跟随系统代理）或临时代理查看出口 IP，
/// 不保存也不改动代理设置；显式代理失败不回落直连。
async fn diagnose_ip(
    Json(payload): Json<ValueRequest>,
) -> Result<Json<crate::services::ip_diagnostics::IpReport>, ApiError> {
    let report = crate::services::ip_diagnostics::diagnose(&payload.value)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(report))
}

// ───────────── 插件页（上游 Tauri 命令 `list_installed_plugins` 等，经各应用官方 CLI） ─────────────

type PluginApp = crate::services::plugin_manager::PluginApp;
type PluginOutcome = crate::services::plugin_manager::PluginActionOutcome;

#[derive(Debug, Deserialize)]
struct PluginIdRequest {
    id: String,
}

#[derive(Debug, Deserialize)]
struct PluginEnabledRequest {
    id: String,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
struct PluginMarketplaceSourceRequest {
    source: String,
}

#[derive(Debug, Deserialize)]
struct PluginMarketplaceNameRequest {
    name: String,
}

async fn list_installed_plugins(
    Path(app): Path<PluginApp>,
) -> Result<Json<Vec<crate::services::plugin_manager::PluginEntry>>, ApiError> {
    crate::commands::list_installed_plugins(app)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn list_plugin_catalog(
    Path(app): Path<PluginApp>,
) -> Result<Json<Vec<crate::services::plugin_manager::PluginEntry>>, ApiError> {
    crate::commands::list_plugin_catalog(app)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn list_plugin_marketplaces(
    Path(app): Path<PluginApp>,
) -> Result<Json<Vec<crate::services::plugin_manager::PluginMarketplace>>, ApiError> {
    crate::commands::list_plugin_marketplaces(app)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn install_plugin(
    Path(app): Path<PluginApp>,
    Json(payload): Json<PluginIdRequest>,
) -> Result<Json<PluginOutcome>, ApiError> {
    crate::commands::install_plugin(app, payload.id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn uninstall_plugin(
    State(state): State<WebApiState>,
    Path(app): Path<PluginApp>,
    Json(payload): Json<PluginIdRequest>,
) -> Result<Json<PluginOutcome>, ApiError> {
    crate::commands::uninstall_plugin(state.app_state.db.clone(), app, payload.id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn set_plugin_enabled(
    State(state): State<WebApiState>,
    Path(app): Path<PluginApp>,
    Json(payload): Json<PluginEnabledRequest>,
) -> Result<Json<PluginOutcome>, ApiError> {
    crate::commands::set_plugin_enabled(
        state.app_state.db.clone(),
        app,
        payload.id,
        payload.enabled,
    )
    .await
    .map(Json)
    .map_err(ApiError::bad_request)
}

async fn update_plugin(
    State(state): State<WebApiState>,
    Path(app): Path<PluginApp>,
    Json(payload): Json<PluginIdRequest>,
) -> Result<Json<PluginOutcome>, ApiError> {
    crate::commands::update_plugin(state.app_state.db.clone(), app, payload.id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn add_plugin_marketplace(
    Path(app): Path<PluginApp>,
    Json(payload): Json<PluginMarketplaceSourceRequest>,
) -> Result<Json<PluginOutcome>, ApiError> {
    crate::commands::add_plugin_marketplace(app, payload.source)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn remove_plugin_marketplace(
    Path(app): Path<PluginApp>,
    Json(payload): Json<PluginMarketplaceNameRequest>,
) -> Result<Json<PluginOutcome>, ApiError> {
    crate::commands::remove_plugin_marketplace(app, payload.name)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn refresh_plugin_marketplaces(
    Path(app): Path<PluginApp>,
) -> Result<Json<PluginOutcome>, ApiError> {
    crate::commands::refresh_plugin_marketplaces(app)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

async fn update_proxy_config_for_app(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(mut config): Json<AppProxyConfig>,
) -> Result<StatusCode, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    config.app_type = app_type.as_str().to_string();
    crate::commands::update_proxy_config_for_app_internal(state.app_state.as_ref(), config)
        .await
        .map_err(|e| ApiError::internal(format!("failed to update app proxy config: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_proxy_takeover_for_app(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<EnabledRequest>,
) -> Result<StatusCode, ApiError> {
    crate::commands::set_proxy_takeover_for_app_internal(
        state.app_state.as_ref(),
        app,
        payload.enabled,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to update proxy takeover: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn switch_proxy_provider(
    State(state): State<WebApiState>,
    Path((app, id)): Path<(String, String)>,
) -> Result<Json<crate::mode::controller::RouteSwitchResult>, ApiError> {
    crate::commands::switch_proxy_provider_internal(state.app_state.as_ref(), app, id)
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to switch proxy provider: {e}")))
}

async fn get_pricing_model_source(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<String>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let value =
        crate::commands::get_pricing_model_source_internal(state.app_state.as_ref(), &app_type)
            .await
            .map_err(|e| ApiError::internal(format!("failed to load pricing model source: {e}")))?;
    Ok(Json(value))
}

async fn set_pricing_model_source(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<ValueRequest>,
) -> Result<StatusCode, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::commands::set_pricing_model_source_internal(
        state.app_state.as_ref(),
        &app_type,
        &payload.value,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to update pricing model source: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_provider_health(
    State(state): State<WebApiState>,
    Path((app, provider_id)): Path<(String, String)>,
) -> Result<Json<ProviderHealth>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let value = crate::commands::get_provider_health_internal(
        state.app_state.as_ref(),
        provider_id,
        &app_type,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to load provider health: {e}")))?;
    Ok(Json(value))
}

async fn reset_circuit_breaker(
    State(state): State<WebApiState>,
    Path((app, provider_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::commands::reset_circuit_breaker_internal(
        state.app_state.as_ref(),
        provider_id,
        &app_type,
    )
    .await
    .map_err(|e| ApiError::internal(format!("failed to reset circuit breaker: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_failover_queue(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<Vec<FailoverQueueItem>>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let queue = state
        .app_state
        .db
        .get_failover_queue(&app_type)
        .map_err(|e| ApiError::internal(format!("failed to load failover queue: {e}")))?;
    Ok(Json(queue))
}

async fn add_to_failover_queue(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<ProviderIdRequest>,
) -> Result<StatusCode, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::proxy::provider_router::require_failover_provider(
        state.app_state.db.as_ref(),
        &app_type,
        &payload.provider_id,
    )
    .map_err(ApiError::bad_request)?;
    state
        .app_state
        .db
        .add_to_failover_queue(&app_type, &payload.provider_id)
        .map_err(|e| {
            ApiError::internal(format!("failed to add provider to failover queue: {e}"))
        })?;
    emit_provider_changed(app_type.as_str(), &payload.provider_id, "failoverQueue");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_from_failover_queue(
    State(state): State<WebApiState>,
    Path((app, provider_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    // 同时丢掉运行中路由里它的熔断器，再加回队列时路由与卡片一致（上游 bd3d3880）。
    state
        .app_state
        .proxy_service
        .remove_from_failover_queue(&app_type, &provider_id)
        .await
        .map_err(|e| {
            ApiError::internal(format!(
                "failed to remove provider from failover queue: {e}"
            ))
        })?;
    emit_provider_changed(app_type.as_str(), &provider_id, "failoverQueue");
    Ok(StatusCode::NO_CONTENT)
}

async fn get_auto_failover_enabled(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
) -> Result<Json<bool>, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let enabled = state
        .app_state
        .db
        .get_proxy_config_for_app(&app_type)
        .await
        .map(|config| config.auto_failover_enabled)
        .map_err(|e| ApiError::internal(format!("failed to load auto failover status: {e}")))?;
    Ok(Json(enabled))
}

async fn set_auto_failover_enabled(
    State(state): State<WebApiState>,
    Path(app): Path<String>,
    Json(payload): Json<EnabledRequest>,
) -> Result<StatusCode, ApiError> {
    let app_type = AppType::from_str(&app).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let app_type_str = app_type.as_str();

    let p1_provider_id = if payload.enabled {
        let mut queue = state
            .app_state
            .db
            .get_failover_queue(&app_type)
            .map_err(|e| ApiError::internal(format!("failed to load failover queue: {e}")))?;

        if queue.is_empty() {
            let current_id = crate::settings::get_effective_current_provider(
                state.app_state.db.as_ref(),
                &app_type,
            )
            .map_err(|e| {
                ApiError::internal(format!("failed to get current provider for failover: {e}"))
            })?;

            let Some(current_id) = current_id else {
                return Err(ApiError::bad_request(
                    "故障转移队列为空，且未设置当前供应商，无法开启故障转移",
                ));
            };

            state
                .app_state
                .db
                .add_to_failover_queue(&app_type, &current_id)
                .map_err(|e| {
                    ApiError::internal(format!(
                        "failed to add current provider into failover queue: {e}"
                    ))
                })?;

            queue = state
                .app_state
                .db
                .get_failover_queue(&app_type)
                .map_err(|e| ApiError::internal(format!("failed to reload failover queue: {e}")))?;
        }

        Some(
            queue
                .first()
                .map(|item| item.provider_id.clone())
                .ok_or_else(|| ApiError::bad_request("故障转移队列为空，无法开启故障转移"))?,
        )
    } else {
        None
    };

    // 「切到 P1，再写开关」都在这个应用的切换锁内完成，避免与路由切换 / 故障转移写回交错。
    // 开启时先切到 P1，切换成功后才写 auto_failover_enabled=true，免得 P1 不可切换（例如
    // 官方供应商）时留下「开关已开但目标未切」的脏状态。
    let guard = crate::mode::controller::lock_settled(state.app_state.as_ref(), &app_type)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;

    if let Some(provider_id) = p1_provider_id.as_deref() {
        state
            .app_state
            .proxy_service
            .switch_proxy_target_locked(app_type_str, provider_id)
            .await
            .map_err(|e| {
                ApiError::internal(format!("failed to switch proxy target for failover: {e}"))
            })?;
    }

    let mut config = state
        .app_state
        .db
        .get_proxy_config_for_app(&app_type)
        .await
        .map_err(|e| ApiError::internal(format!("failed to load app proxy config: {e}")))?;
    config.auto_failover_enabled = payload.enabled;
    state
        .app_state
        .db
        .update_proxy_config_for_app(config)
        .await
        .map_err(|e| ApiError::internal(format!("failed to update auto failover config: {e}")))?;
    drop(guard);

    if let Some(provider_id) = p1_provider_id {
        // 开启故障转移会把路由切到队列第一家：通知其他打开的页面刷新当前供应商
        crate::events::emit(
            "provider-switched",
            json!({
                "appType": app_type_str,
                "providerId": provider_id,
                "source": "failoverEnabled",
            }),
        );
    }

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone)]
struct ResolvedBindOptions {
    ip: IpAddr,
    preferred_port: u16,
    port_scan_count: usize,
}

fn resolve_bind_options(options: &WebServerOptions) -> Result<ResolvedBindOptions, String> {
    let host = options.host.trim();
    if host.is_empty() {
        return Err("bind host cannot be empty".to_string());
    }

    let ip = if host.eq_ignore_ascii_case("localhost") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        host.parse::<IpAddr>()
            .map_err(|e| format!("invalid bind host '{host}': {e}"))?
    };

    Ok(ResolvedBindOptions {
        ip,
        preferred_port: options.preferred_port,
        port_scan_count: options.port_scan_count.max(1),
    })
}

async fn bind_listener(
    options: &ResolvedBindOptions,
) -> Result<(tokio::net::TcpListener, SocketAddr), String> {
    let max_port = u16::MAX as usize;
    let available_slots = max_port.saturating_sub(options.preferred_port as usize) + 1;
    let attempt_count = options.port_scan_count.max(1).min(available_slots);
    let mut last_error = None;
    let mut last_addr = None;

    for offset in 0..attempt_count {
        let port = options.preferred_port + offset as u16;
        let addr = SocketAddr::new(options.ip, port);
        last_addr = Some(addr);

        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => return Ok((listener, addr)),
            Err(error) => {
                last_error = Some(error.to_string());
            }
        }
    }

    let end_port = options.preferred_port + (attempt_count.saturating_sub(1)) as u16;
    let last_addr =
        last_addr.unwrap_or_else(|| SocketAddr::new(options.ip, options.preferred_port));
    let last_error = last_error.unwrap_or_else(|| "unknown bind error".to_string());

    Err(format!(
        "bind failed for {}:{}-{} after {attempt_count} attempts; last error on {last_addr}: {last_error}",
        options.ip, options.preferred_port, end_port
    ))
}

fn resolve_frontend_dist_dir() -> Option<PathBuf> {
    let static_disabled = std::env::var("CC_SWITCH_WEB_DISABLE_STATIC")
        .ok()
        .map(|value| {
            let normalized = value.trim().to_ascii_lowercase();
            matches!(normalized.as_str(), "1" | "true" | "yes" | "on")
        })
        .unwrap_or(false);

    if static_disabled {
        return None;
    }

    let configured = std::env::var("CC_SWITCH_WEB_DIST_DIR")
        .ok()
        .map(PathBuf::from);

    let dist_dir = configured.unwrap_or_else(|| PathBuf::from("dist"));

    if dist_dir.exists() {
        Some(dist_dir)
    } else {
        None
    }
}

fn has_embedded_frontend_dist() -> bool {
    env!("CC_SWITCH_WEB_HAS_EMBEDDED_DIST") == "1"
        && EMBEDDED_FRONTEND_DIST.get_file("index.html").is_some()
}

fn normalize_frontend_path(path: &str) -> Option<String> {
    let trimmed = path.trim_start_matches('/').trim();
    if trimmed.is_empty() {
        return Some("index.html".to_string());
    }

    let segments = trimmed
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();

    if segments
        .iter()
        .any(|segment| *segment == "." || *segment == "..")
    {
        return None;
    }

    Some(segments.join("/"))
}

fn embedded_frontend_candidates(path: &str) -> Option<Vec<String>> {
    let normalized = normalize_frontend_path(path)?;
    let mut candidates = vec![normalized.clone()];

    if !normalized.contains('.') && normalized != "index.html" {
        candidates.push(format!("{normalized}/index.html"));
    }

    if normalized != "index.html" {
        candidates.push("index.html".to_string());
    }

    Some(candidates)
}

fn build_embedded_file_response(path: &str, contents: &'static [u8]) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = Response::new(Body::from(contents));
    *response.status_mut() = StatusCode::OK;

    if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }

    if path.ends_with(".html") {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }

    response
}

fn embedded_frontend_response(path: &str) -> Option<Response> {
    if !has_embedded_frontend_dist() {
        return None;
    }

    let candidates = embedded_frontend_candidates(path)?;

    for candidate in candidates {
        if let Some(file) = EMBEDDED_FRONTEND_DIST.get_file(&candidate) {
            return Some(build_embedded_file_response(&candidate, file.contents()));
        }
    }

    None
}

async fn serve_embedded_frontend(uri: Uri) -> Response {
    embedded_frontend_response(uri.path()).unwrap_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "frontend asset not found".to_string(),
            }),
        )
            .into_response()
    })
}

pub async fn run_web_server() -> Result<(), String> {
    run_web_server_with_options(WebServerOptions::from_env()).await
}

/// 服务实际监听的地址（端口可能因占用顺延）；绑定成功后写入，托盘「在浏览器中打开」用它。
static LISTEN_ADDR: std::sync::OnceLock<SocketAddr> = std::sync::OnceLock::new();

/// 托盘「退出」等进程内的关闭请求：与 Ctrl+C / SIGTERM 走同一条优雅关闭路径。
/// 用 `notify_one` 留一个许可，请求早于服务开始等待时也不会丢。
fn shutdown_request() -> &'static tokio::sync::Notify {
    static NOTIFY: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// 请求优雅关闭服务（撤回客户端、停代理、收尾后 `run_web_server_with_options` 返回）。
pub fn request_shutdown() {
    shutdown_request().notify_one();
}

/// 给本机浏览器打开的地址：监听在通配地址（`0.0.0.0` / `::`）时用回环地址。还没绑定好时为 `None`。
pub fn local_browser_url() -> Option<String> {
    let addr = LISTEN_ADDR.get()?;
    let ip = match addr.ip() {
        ip if ip.is_unspecified() && ip.is_ipv4() => "127.0.0.1".to_string(),
        ip if ip.is_unspecified() => "[::1]".to_string(),
        std::net::IpAddr::V6(ip) => format!("[{ip}]"),
        std::net::IpAddr::V4(ip) => ip.to_string(),
    };
    Some(format!("http://{ip}:{}/", addr.port()))
}

async fn shutdown_signal() {
    let requested = shutdown_request().notified();
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            log::error!("监听 Ctrl+C 失败: {error}");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                log::error!("监听 SIGTERM 失败: {error}");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {}, _ = requested => {} }
}

/// 本进程打开文件描述符的软上限目标。macOS 的 `setrlimit` 不接受超过 `OPEN_MAX`（10240）的值。
#[cfg(unix)]
const OPEN_FILE_SOFT_LIMIT_TARGET: libc::rlim_t = 10240;

/// 由 launchd / 服务管理器启动时继承的软上限（macOS 默认只有 256 个文件描述符）。
/// 本地路由并发时客户端连接、上游连接、日志、数据库和配置文件都要占用描述符，突发请求下
/// accept、上游连接和打开数据库会一起报 EMFILE（Too many open files）。启动时把软上限
/// 提到硬上限（封顶 10240），硬上限更低或已经足够时不动。
#[cfg(unix)]
pub(crate) fn raise_open_file_limit() {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: 传入的是有效的 rlimit 指针，调用只读写这个结构体。
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        log::warn!(
            "读取文件描述符上限失败: {}",
            std::io::Error::last_os_error()
        );
        return;
    }
    let target = OPEN_FILE_SOFT_LIMIT_TARGET.min(limit.rlim_max);
    if limit.rlim_cur >= target {
        return;
    }
    let previous = limit.rlim_cur;
    limit.rlim_cur = target;
    // SAFETY: 同上；软上限不超过硬上限，不需要特权。
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } != 0 {
        log::warn!(
            "提高文件描述符上限失败（当前 {previous}）: {}",
            std::io::Error::last_os_error()
        );
    } else {
        log::info!("文件描述符软上限 {previous} → {target}");
    }
}

/// 备份与日志维护（归档、清理、回收空间）可能长时间占着数据库连接：不在启动路径上同步做，
/// 也不占 async 工作线程。第一次 tick 立即执行即启动维护，之后每天一次；休眠唤醒后不补跑。
fn spawn_periodic_maintenance(db: Arc<Database>) {
    const PERIODIC_MAINTENANCE_INTERVAL_SECS: u64 = 24 * 60 * 60;
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(
            PERIODIC_MAINTENANCE_INTERVAL_SECS,
        ));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let db = db.clone();
            match tokio::task::spawn_blocking(move || db.periodic_backup_if_needed()).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => log::warn!("periodic maintenance failed: {e}"),
                Err(e) => log::warn!("periodic maintenance task failed: {e}"),
            }
        }
    });
}

/// 旧版 AGY 读不了链接进 skills 目录的技能，后台把链接修复为真实目录
/// （用户选了「仅符号链接」时不动）。
fn spawn_agy_skill_link_repair(db: Arc<Database>) {
    tokio::task::spawn_blocking(move || {
        match crate::services::skill::SkillService::repair_agy_skill_links(&db) {
            Ok(count) if count > 0 => log::info!("AGY Skill 链接修复完成，共 {count} 个"),
            Ok(_) => {}
            Err(error) => log::warn!("AGY Skill 链接修复失败: {error}"),
        }
    });
}

/// 启动时按数据库里保存的全局出站代理初始化 HTTP 客户端（与上游 `lib.rs` 启动流程一致）。
/// 保存的配置无效时清掉并改用直连，免得每次启动都失败。
fn init_global_outbound_proxy(db: &Database) {
    let proxy_url = db.get_global_proxy_url().ok().flatten();
    if let Err(e) = crate::proxy::http_client::init(proxy_url.as_deref()) {
        log::error!("[GlobalProxy] [GP-005] Failed to initialize with saved config: {e}");
        if proxy_url.is_some() {
            log::warn!("[GlobalProxy] [GP-006] Clearing invalid proxy config from database");
            if let Err(clear_err) = db.set_global_proxy_url(None) {
                log::error!("[GlobalProxy] [GP-007] Failed to clear invalid config: {clear_err}");
            }
        }
        if let Err(fallback_err) = crate::proxy::http_client::init(None) {
            log::error!(
                "[GlobalProxy] [GP-008] Failed to initialize direct connection: {fallback_err}"
            );
        }
    }
}

/// 打开并升级数据库。升级前备份失败时停止启动，写明原因、怎么排查和怎么跳过备份
/// （上游用弹窗让用户选重试 / 不备份继续 / 退出，这里重试就是重新启动）。
fn open_database() -> Result<Database, String> {
    Database::init().map_err(|error| match error {
        error if Database::is_damaged_file_error(&error.to_string()) => Database::recovery_message(&error.to_string()),
        crate::error::AppError::PreMigrationBackup(reason) => {
            let env = crate::database::UPGRADE_WITHOUT_BACKUP_ENV;
            let data_dir = crate::config::get_app_config_dir();
            let db_path = data_dir.join("cc-switch.db");
            let backup_dir = data_dir.join("backups");
            let (db_path, backup_dir) = (db_path.display(), backup_dir.display());
            format!(
                "升级前备份数据库失败，已停止启动，数据库没有改动。\n\
                 原因：{reason}\n\
                 数据库文件：{db_path}\n\
                 备份目录：{backup_dir}\n\
                 请检查磁盘剩余空间是否放得下一份数据库副本、备份目录是否可以写入，然后重新启动。\n\
                 如果提示完整性检查失败，数据库可能已损坏，重试也不会成功。确定不要备份时，\
                 设置环境变量 {env}=1 再启动一次；升级后旧版本打不开这个数据库，也没有升级前的备份可以恢复。\n\
                 The backup before the database upgrade failed, so the server did not start. The database \
                 has not been changed. Check free disk space and that the backup folder is writable, then \
                 start again. To upgrade without a backup, set {env}=1 for one start; older versions cannot \
                 open the upgraded database."
            )
        }
        error => format!("database init failed: {error}"),
    })
}

/// Codex 会话历史的几段迁移，放后台跑。Codex 停用着（或全新安装还没选好应用）时不动它的会话。
fn spawn_codex_history_migrations(db: Arc<Database>) {
    if !crate::scope::app_enabled(&AppType::Codex) {
        return;
    }
    tokio::task::spawn_blocking(move || {
        match crate::codex_history_migration::maybe_migrate_codex_third_party_history_provider_bucket() {
            Ok(outcome) if outcome.skipped_reason.is_none() => log::info!(
                "Codex 第三方历史归桶迁移完成: sources={}, files={}, rows={}",
                outcome.source_provider_ids.join(","),
                outcome.migrated_jsonl_files,
                outcome.migrated_state_rows
            ),
            Ok(_) => {}
            Err(error) => log::warn!("Codex 第三方历史归桶迁移失败: {error}"),
        }
        match crate::codex_history_migration::maybe_migrate_codex_provider_template_bucket(&db) {
            Ok(outcome)
                if outcome.skipped_reason.is_none()
                    && !outcome.migrated_provider_ids.is_empty() =>
            {
                log::info!(
                    "Codex Provider 模板归桶迁移完成: providers={}",
                    outcome.migrated_provider_ids.join(",")
                )
            }
            Ok(_) => {}
            Err(error) => log::warn!("Codex Provider 模板归桶迁移失败: {error}"),
        }
        // 旧版官方路由桶（cc-switch-official）迁回 openai，须在统一迁移之前：
        // 开关开着时，紧接着的统一迁移会把它们按正常流程带进 custom。
        match crate::codex_history_migration::maybe_migrate_codex_legacy_official_history_to_openai_bucket() {
            Ok(outcome) if outcome.skipped_reason.is_none() => log::info!(
                "Codex 旧版官方路由桶迁回 openai 完成: files={}, rows={}",
                outcome.migrated_jsonl_files,
                outcome.migrated_state_rows
            ),
            Ok(outcome) => log::debug!(
                "Codex 旧版官方路由桶迁移跳过: {}",
                outcome.skipped_reason.unwrap_or_default()
            ),
            Err(error) => log::warn!("Codex 旧版官方路由桶迁移失败: {error}"),
        }
        // 统一会话开关的官方历史迁移：开关开着且勾选了迁入既有会话时，每次启动都把留在
        // openai 桶的会话迁进 custom（否则切到第三方后它们仍走官方）；函数内部自门控，
        // state DB 里没有 openai 线程时直接跳过。
        match crate::codex_history_migration::maybe_migrate_codex_official_history() {
            Ok(outcome) if outcome.skipped_reason.is_none() => log::info!(
                "Codex 官方历史迁移完成: files={}, rows={}",
                outcome.migrated_jsonl_files,
                outcome.migrated_state_rows
            ),
            Ok(_) => {}
            Err(error) => log::warn!("Codex 官方历史启动迁移失败: {error}"),
        }
    });
}

/// 把累加式应用的原生供应商同步进数据库（照上游启动步骤 1.6；用户 2026-12-04 定下）。
/// 导入按 id 幂等：新 id 导入，已有 id 更新配置与显示名，所以每次启动都跑是安全的；
/// 没有原生配置文件时走 Ok(0)。失败只记警告，不挡启动。列表上的导入按钮保留。
fn import_live_providers(state: &AppState) {
    for app in crate::scope::enabled_apps() {
        let label = app.display_name();
        match crate::services::provider::import_additive_providers_from_live(state, &app) {
            None => {}
            Some(Ok(count)) if count > 0 => {
                log::info!("✓ Synced {count} {label} provider(s) from live config")
            }
            Some(Ok(_)) => log::debug!("○ No {label} provider changes from live config"),
            Some(Err(e)) => log::warn!("✗ Failed to import {label} providers: {e}"),
        }
    }
}

/// 全新安装时推迟的启动任务：选好应用（或没人来选、按全部启用放行）之后补做。
pub(crate) async fn run_deferred_startup(state: &AppState) {
    crate::mode::controller::startup(state).await;
    let task_state = state.clone();
    let imported = tokio::task::spawn_blocking(move || import_live_providers(&task_state)).await;
    if let Err(error) = imported {
        log::warn!("初次选择：导入任务失败: {error}");
    }
    // 下面这些不影响界面，放后台。用例里不跑：它们会在用例结束、临时用户目录还原之后继续读写
    #[cfg(not(test))]
    {
        spawn_agy_skill_link_repair(state.db.clone());
        spawn_codex_history_migrations(state.db.clone());
        crate::commands::claude_account_startup(state.db.clone());
        crate::services::provider::codex_official_models::recheck_bundled();
        tokio::spawn(crate::commands::sync_all_official_account_cards_on_startup(
            state.clone(),
        ));
    }
}

pub async fn run_web_server_with_options(options: WebServerOptions) -> Result<(), String> {
    #[cfg(unix)]
    raise_open_file_limit();
    let access_key = WebAccessKey::from_env()?;
    let origin_guard = crate::web_origin::WebOriginGuard::from_env(access_key.is_required())?;
    let before_open = crate::initial_setup::BeforeOpen::observe();
    let db = Arc::new(open_database()?);
    crate::mode::operation::recover_on_startup(db.as_ref());
    // 没选过 WorkBuddy 版本时先按这台机器的情况固定下来：已经在用国内版的机器不会因为界面是英文
    // 被换到国际版。放在用量同步、账号同步和写客户端配置之前。
    if let Some(edition) = crate::workbuddy_config::init_edition_from_installed() {
        log::info!(
            "startup pinned WorkBuddy edition: {}",
            edition.display_name()
        );
    }
    // 上次退出或崩溃前没来得及删的 Claude 空值墓碑（切换时给开着的会话写的）接着删
    crate::services::provider::claude_direct::resume_tombstone_sweep();
    match db.init_default_skill_repos() {
        Ok(count) if count > 0 => {
            log::info!("startup initialized {count} default skill repositories");
        }
        Ok(_) => {}
        Err(err) => {
            log::warn!("startup default skill repository init failed: {err}");
        }
    }
    let app_state = Arc::new(AppState::new(db));
    init_global_outbound_proxy(app_state.db.as_ref());
    crate::events::init();
    // 全新安装：下面经启用名单门控的启动任务都先不做，选完或没人来选时由 `run_deferred_startup` 补上
    match crate::initial_setup::begin_if_fresh(app_state.as_ref(), before_open) {
        Ok(true) => crate::initial_setup::watch_for_idle(app_state.as_ref().clone()),
        Ok(false) => {}
        Err(err) => log::warn!("判断是不是全新安装失败，按已有用户处理: {err}"),
    }
    if !crate::scope::initial_setup_pending() {
        crate::web_grok::reconcile_usage().await;
    }
    spawn_periodic_maintenance(app_state.db.clone());
    spawn_agy_skill_link_repair(app_state.db.clone());
    if let Err(err) = crate::services::provider::ProviderService::scrub_leaked_gemini_common_config(
        app_state.as_ref(),
    )
    .await
    {
        log::warn!("startup Gemini common-config credential scrub failed: {err}");
    }
    crate::services::webdav_auto_sync::start_worker(app_state.db.clone());
    crate::services::session_usage::start_background_sync_worker(app_state.db.clone());
    // CodeBuddy 官方账号：上次退出时终端登录没登完，恢复原来的登录（上游在 Tauri setup 里做）
    crate::commands::init_codebuddy_account_manager();
    spawn_codex_history_migrations(app_state.db.clone());
    let state = WebApiState {
        copilot_auth_state: app_state.copilot_auth_state.clone(),
        codex_oauth_state: app_state.codex_oauth_state.clone(),
        xai_oauth_state: app_state.xai_oauth_state.clone(),
        access_key,
        app_state: app_state.clone(),
    };
    let bind_options = resolve_bind_options(&options)?;

    let app = Router::new()
        .route("/api", get(root))
        .route("/api/health", get(health))
        .route("/api/events", get(server_events))
        .route("/api/auth/status", get(web_auth_status))
        .route("/api/auth/verify", get(verify_web_access_key))
        .route("/api/config/export", get(export_config_download))
        .route("/api/config/import", post(import_config_upload))
        .route(
            "/api/settings/migrate-from-cc-switch",
            post(migrate_from_cc_switch),
        )
        .route("/api/settings", get(get_settings).put(save_settings))
        .route("/api/settings/apps/:app/managed", put(set_app_managed))
        .route("/api/settings/apps-in-use", get(get_apps_in_use))
        .route("/api/settings/features/:feature", put(set_feature_enabled))
        .route("/api/settings/initial-setup", post(complete_initial_setup))
        .route(
            "/api/settings/codex-unify-history-backup",
            get(has_codex_unify_history_backup),
        )
        .route(
            "/api/settings/codex-forces-multi-agent-v2",
            get(codex_forces_multi_agent_v2),
        )
        .route(
            "/api/settings/codex-session-compression",
            get(get_codex_session_compression).put(set_codex_session_compression),
        )
        .route(
            "/api/settings/codex-sessions-disk-usage",
            get(get_codex_sessions_disk_usage),
        )
        .route(
            "/api/settings/codex-unify-history-restore",
            post(restore_codex_unified_history),
        )
        .route("/api/settings/auto-launch", put(set_auto_launch))
        .route(
            "/api/settings/claude-plugin",
            post(apply_claude_plugin_config),
        )
        .route(
            "/api/settings/claude-onboarding-skip",
            post(apply_claude_onboarding_skip).delete(clear_claude_onboarding_skip),
        )
        .route("/api/settings/app-config-dir", get(get_app_config_dir))
        .route(
            "/api/settings/default-app-config-dir",
            get(get_default_app_config_dir),
        )
        .route(
            "/api/settings/app-config-dir-override",
            get(get_app_config_dir_override).put(set_app_config_dir_override),
        )
        .route(
            "/api/settings/default-config-dir/:app",
            get(get_default_config_dir),
        )
        .route(
            "/api/settings/common-config/:app",
            get(get_common_config_snippet).put(set_common_config_snippet),
        )
        .route(
            "/api/settings/common-config/:app/extract",
            post(extract_common_config_snippet),
        )
        .route(
            "/api/settings/common-config/codex/update-toml",
            post(update_toml_common_config_snippet),
        )
        .route(
            "/api/settings/sync-current-providers-live",
            post(sync_current_providers_live),
        )
        .route("/api/webdav/test", post(webdav_test_connection))
        .route("/api/webdav/upload", post(webdav_sync_upload))
        .route("/api/webdav/download", post(webdav_sync_download))
        .route("/api/webdav/settings", post(webdav_sync_save_settings))
        .route(
            "/api/webdav/settings/clear",
            post(webdav_sync_clear_settings),
        )
        .route(
            "/api/webdav/remote-info",
            get(webdav_sync_fetch_remote_info),
        )
        .route(
            "/api/settings/rectifier",
            get(get_rectifier_config).put(set_rectifier_config),
        )
        .route(
            "/api/settings/optimizer",
            get(get_optimizer_config).put(set_optimizer_config),
        )
        .route(
            "/api/settings/privacy-filter",
            get(get_privacy_filter_config).put(set_privacy_filter_config),
        )
        .route(
            "/api/settings/log-config",
            get(get_log_config).put(set_log_config),
        )
        .route(
            "/api/settings/stream-check-config",
            get(get_stream_check_config).put(set_stream_check_config),
        )
        .route("/api/tools/versions", post(get_managed_tool_versions))
        .route("/api/tools/installations", post(probe_tool_installations))
        .route(
            "/api/tools/install-locations",
            post(list_tool_installations),
        )
        .route("/api/tools/action", post(run_tool_lifecycle_action))
        .route("/api/tools/uninstall-plan", post(prepare_tool_uninstall))
        .route(
            "/api/tools/installation-reports",
            post(get_tool_installation_reports),
        )
        .route(
            "/api/tools/installation-updates",
            post(get_tool_installation_updates),
        )
        .route(
            "/api/tools/install-managers",
            post(get_install_manager_availability),
        )
        .route("/api/tools/host-platform", get(get_tool_host_platform))
        .route(
            "/api/tools/preferred-installation",
            get(get_preferred_tool_installation).put(set_preferred_tool_installation),
        )
        .route(
            "/api/settings/windows-env-paths",
            get(get_windows_env_paths),
        )
        .route("/api/settings/latest-release", get(get_latest_release))
        .route("/api/settings/config-dir/:app", get(get_config_dir))
        .route("/api/omo/local-file", get(get_omo_local_file))
        .route(
            "/api/omo/current-provider-id",
            get(get_current_omo_provider_id),
        )
        .route("/api/omo/disable", post(disable_current_omo))
        .route("/api/omo-slim/local-file", get(get_omo_slim_local_file))
        .route(
            "/api/omo-slim/current-provider-id",
            get(get_current_omo_slim_provider_id),
        )
        .route("/api/omo-slim/disable", post(disable_current_omo_slim))
        .route("/api/auth/start-login", post(auth_start_login))
        .route("/api/auth/poll-for-account", post(auth_poll_for_account))
        .route("/api/auth/cancel-login", post(auth_cancel_login))
        .route("/api/auth/:auth_provider/status", get(auth_get_status))
        .route("/api/auth/remove-account", post(auth_remove_account))
        .route(
            "/api/auth/set-default-account",
            post(auth_set_default_account),
        )
        .route("/api/auth/logout", post(auth_logout))
        .route("/api/auth/xai_oauth/models", get(fetch_xai_oauth_models))
        .route("/api/usage/models-dev", get(fetch_models_dev))
        .route("/api/usage/modelinfo-dev", get(fetch_modelinfo_dev))
        .route("/api/auth/agy/quota", get(agy_account_quota))
        .route("/api/auth/agy/last-quota", get(agy_account_last_quota))
        .route(
            "/api/auth/agy/open-login-terminal",
            post(agy_account_open_login_terminal),
        )
        .route("/api/auth/agy/open-desktop", post(agy_account_open_desktop))
        .route(
            "/api/auth/agy/import-current",
            post(agy_account_import_current),
        )
        .route("/api/auth/agy/paste", post(agy_account_submit_paste))
        .route("/api/auth/claude/paste", post(claude_account_submit_paste))
        .route("/api/auth/claude/quota", get(claude_account_quota))
        .route("/api/auth/claude/default-plan", get(claude_default_plan))
        .route("/api/auth/claude/login-switch", get(claude_login_switch))
        .route("/api/agy/desktop-status", get(get_agy_desktop_status))
        .route("/api/dsh/desktop-status", get(get_dsh_desktop_status))
        .route(
            "/api/opencode/desktop-status",
            get(get_opencode_desktop_status),
        )
        .route(
            "/api/claude-desktop/official-installation",
            get(get_official_claude_desktop_installation),
        )
        .route(
            "/api/workbuddy/official-installation",
            get(get_official_workbuddy_installation),
        )
        .route(
            "/api/agy/admin-gateway-path",
            get(get_agy_admin_gateway_path),
        )
        .route("/api/desktop-app/installed", get(is_desktop_app_installed))
        .merge(crate::web_desktop_app::router())
        .merge(crate::web_grok::router(app_state.as_ref().clone()))
        .route("/api/auth/agy/supported", get(agy_account_supported))
        .route(
            "/api/auth/workbuddy/live-state",
            get(workbuddy_account_live_state),
        )
        .route(
            "/api/auth/workbuddy/import-current",
            post(workbuddy_account_import_current),
        )
        .route(
            "/api/auth/workbuddy/prepare-new-login",
            post(workbuddy_account_prepare_new_login),
        )
        .route(
            "/api/auth/workbuddy/open-app",
            post(workbuddy_account_open_app),
        )
        .route("/api/auth/workbuddy/quota", get(workbuddy_account_quota))
        .route("/api/workbuddy/model-owners", get(workbuddy_model_owners))
        .route("/api/workbuddy/config-status", get(workbuddy_config_status))
        .route("/api/zcode/config-status", get(zcode_config_status))
        .route("/api/auth/codebuddy/live", get(codebuddy_account_live))
        .route(
            "/api/auth/codebuddy/import-current",
            post(codebuddy_account_import_current),
        )
        .route(
            "/api/auth/codebuddy/open-login-terminal",
            post(codebuddy_account_open_login_terminal),
        )
        .route(
            "/api/auth/codebuddy/switch-provider",
            post(codebuddy_account_switch_provider),
        )
        .route("/api/auth/codebuddy/quota", get(codebuddy_account_quota))
        .route("/api/codebuddy/config-status", get(codebuddy_config_status))
        .route("/api/qoder/config-status", get(qoder_config_status))
        .route("/api/qoder/default-model", post(qoder_set_default_model))
        .route("/api/qoder/auth/status", get(qoder_auth_status))
        .route(
            "/api/qoder/auth/import-current",
            post(qoder_auth_import_current),
        )
        .route("/api/qoder/auth/login", post(qoder_auth_start_login))
        .route(
            "/api/qoder/auth/login/:flow_id",
            get(qoder_auth_poll_login).delete(qoder_auth_cancel_login),
        )
        .route(
            "/api/qoder/auth/accounts/:account_id/use",
            post(qoder_auth_use_account),
        )
        .route(
            "/api/qoder/auth/accounts/:account_id",
            axum::routing::delete(qoder_auth_delete_account),
        )
        .route("/api/providers/agy/models", post(get_agy_models))
        .route("/api/auth/kimi/status", get(kimi_oauth_status))
        .route("/api/auth/kimi/start", post(kimi_oauth_start))
        .route("/api/auth/kimi/poll", post(kimi_oauth_poll))
        .route("/api/auth/kimi/cancel", post(kimi_oauth_cancel))
        .route("/api/auth/kimi/remove", post(kimi_oauth_remove))
        .route("/api/auth/kimi/quota", get(kimi_oauth_quota))
        .route("/api/auth/kimi/models", get(kimi_oauth_models))
        .route("/api/auth/kimi/use-account", post(kimi_oauth_use_account))
        .route(
            "/api/auth/codex_oauth/models",
            get(fetch_codex_oauth_models),
        )
        .route("/api/copilot/models", get(get_copilot_models))
        .route(
            "/api/copilot/accounts/:account_id/models",
            get(get_copilot_models_for_account),
        )
        .route("/api/copilot/usage", get(get_copilot_usage))
        .route(
            "/api/copilot/accounts/:account_id/usage",
            get(get_copilot_usage_for_account),
        )
        .route(
            "/api/copilot/cli-signed-in-account",
            get(get_copilot_cli_signed_in_account),
        )
        .route(
            "/api/copilot/vscode/targets",
            get(get_copilot_vscode_targets),
        )
        .route(
            "/api/copilot/vscode/sync-status",
            get(get_copilot_vscode_sync_status),
        )
        .route("/api/copilot/vscode/sync", post(sync_copilot_vscode))
        .route("/api/subscription/codex-oauth", get(get_codex_oauth_quota))
        .route("/api/subscription/xai-oauth", get(get_xai_oauth_quota))
        .route("/api/subscription/coding-plan", post(get_coding_plan_quota))
        .route("/api/subscription/balance", post(get_balance))
        .route("/api/subscription/:tool", get(get_subscription_quota))
        .route("/api/env/conflicts/:app", get(get_env_conflicts))
        .route("/api/env/delete", post(delete_env_conflicts))
        .route(
            "/api/backups/db",
            get(list_db_backups).post(create_db_backup),
        )
        .route("/api/backups/db/rename", put(rename_db_backup))
        .route(
            "/api/backups/db/:filename",
            axum::routing::delete(delete_db_backup),
        )
        .route("/api/backups/db/:filename/restore", post(restore_db_backup))
        .route("/api/backups/locations", get(list_backup_locations))
        .route(
            "/api/backups/locations/:id",
            axum::routing::delete(delete_backup_location),
        )
        .route("/api/profiles", get(list_profiles).post(create_profile))
        .route(
            "/api/profiles/current/:scope",
            axum::routing::delete(clear_current_profile),
        )
        .route("/api/profiles/:id/apply", post(apply_profile))
        .route(
            "/api/profiles/:id",
            put(update_profile).delete(delete_profile),
        )
        .route("/api/providers/codex/editor/view", post(codex_editor_view))
        .route("/api/providers/codex/editor/save", post(save_codex_editor))
        .route(
            "/api/providers/grokbuild/editor/view",
            post(grok_editor_view),
        )
        .route(
            "/api/providers/grokbuild/editor/save",
            post(save_grok_editor),
        )
        .route("/api/providers/agy/editor/view", post(agy_editor_view))
        .route("/api/providers/agy/editor/save", post(save_agy_editor))
        .route(
            "/api/providers/gemini/editor/view",
            post(gemini_editor_view),
        )
        .route(
            "/api/providers/gemini/editor/save",
            post(save_gemini_editor),
        )
        .route(
            "/api/providers/claude/editor/view",
            post(claude_editor_view),
        )
        .route(
            "/api/providers/claude/editor/save",
            post(save_claude_editor),
        )
        .route(
            "/api/providers/stepcode/editor/save",
            post(save_stepcode_editor),
        )
        .route("/api/providers/:app", get(get_providers).post(add_provider))
        .route("/api/providers/:app/current", get(get_current_provider))
        .route(
            "/api/providers/:app/unreadable",
            get(get_unreadable_providers),
        )
        .route(
            "/api/providers/:app/import-default",
            post(import_default_provider_config),
        )
        .route(
            "/api/providers/:app/stream-check/:id",
            post(stream_check_provider),
        )
        .route(
            "/api/providers/:app/live-settings",
            get(read_live_provider_settings),
        )
        .route("/api/providers/:app/:id/usage", get(query_provider_usage))
        .route(
            "/api/providers/:app/:id/usage-script",
            put(update_pi_provider_usage_script),
        )
        .route(
            "/api/providers/:app/:id/usage/test",
            post(test_usage_script),
        )
        .route("/api/providers/models/fetch", post(fetch_provider_models))
        .route("/api/opencode/models", get(get_opencode_models))
        .route(
            "/api/opencode/default-model",
            get(get_opencode_default_model).put(set_opencode_default_model),
        )
        .route("/api/providers/endpoints/test", post(test_api_endpoints))
        .route(
            "/api/providers/:app/:id/custom-endpoints",
            get(get_custom_endpoints)
                .post(add_custom_endpoint)
                .delete(remove_custom_endpoint),
        )
        .route(
            "/api/providers/:app/live-provider-ids",
            get(get_live_provider_ids),
        )
        .route(
            "/api/providers/:app/import-live",
            post(import_providers_from_live),
        )
        .route(
            "/api/providers/:app/live-config/:id",
            axum::routing::delete(remove_provider_from_live_config)
                .post(add_provider_to_live_config),
        )
        .route(
            "/api/universal-providers",
            get(get_universal_providers).post(upsert_universal_provider),
        )
        .route(
            "/api/universal-providers/:id",
            axum::routing::delete(delete_universal_provider),
        )
        .route(
            "/api/universal-providers/:id/sync",
            post(sync_universal_provider),
        )
        .route(
            "/api/custom-icons",
            get(get_custom_icons).post(add_custom_icon),
        )
        .route(
            "/api/custom-icons/:id",
            axum::routing::put(rename_custom_icon).delete(delete_custom_icon),
        )
        .route("/api/skills/installed", get(get_installed_skills))
        .route(
            "/api/skills/refresh-local-metadata",
            post(refresh_local_skill_metadata),
        )
        .route("/api/skills/backups", get(get_skill_backups))
        .route("/api/skills/unmanaged", get(scan_unmanaged_skills))
        .route("/api/skills/import", post(import_skills_from_apps))
        .route(
            "/api/skills/repos",
            get(get_skill_repos).post(add_skill_repo),
        )
        .route(
            "/api/skills/repos/:owner/:name",
            axum::routing::delete(remove_skill_repo),
        )
        .route(
            "/api/skills/repo-tokens",
            get(get_skill_repo_tokens).post(set_skill_repo_token),
        )
        .route(
            "/api/skills/repo-tokens/:host",
            axum::routing::delete(delete_skill_repo_token),
        )
        .route("/api/skills/discover", get(discover_available_skills))
        .route("/api/skills/discover-repo", post(discover_repo_skills))
        .route("/api/skills/resync", post(resync_skills))
        .route("/api/skills/storage-paths", get(skill_storage_paths))
        .route("/api/skills/installed-dir", get(installed_skill_dir))
        .route("/api/mcp/resync", post(resync_mcp))
        .route("/api/skills/updates", post(check_skill_updates))
        .route("/api/skills/missing", get(missing_skills))
        .route("/api/skills/missing/remove", post(remove_missing_skills))
        .route("/api/skills/install", post(install_skill_unified))
        .route("/api/skills/install-archives", post(install_skill_archives))
        .route("/api/skills/skillssh/search", get(search_skills_sh))
        .route("/api/skills/update", post(update_skill))
        .route("/api/skills/storage/migrate", post(migrate_skill_storage))
        .route(
            "/api/skills/uninstall",
            post(uninstall_skill_unified_by_body),
        )
        .route("/api/skills/apps/toggle", put(toggle_skill_app_by_body))
        .route(
            "/api/skills/backups/:backup_id",
            post(restore_skill_backup).delete(delete_skill_backup),
        )
        .route(
            "/api/skills/:id",
            axum::routing::delete(uninstall_skill_unified),
        )
        .route("/api/skills/:id/apps/:app", put(toggle_skill_app))
        .route(
            "/api/workspace/files/:filename",
            get(get_workspace_file).put(save_workspace_file),
        )
        .route(
            "/api/workspace/daily-memory",
            get(list_workspace_daily_memory_files),
        )
        .route(
            "/api/workspace/daily-memory/search",
            get(search_workspace_daily_memory_files),
        )
        .route(
            "/api/workspace/daily-memory/:filename",
            get(get_workspace_daily_memory_file)
                .put(save_workspace_daily_memory_file)
                .delete(delete_workspace_daily_memory_file),
        )
        .route(
            "/api/workspace/directories/:subdir/path",
            get(get_workspace_directory_path),
        )
        .route(
            "/api/openclaw/default-model",
            get(get_openclaw_default_model).put(set_openclaw_default_model),
        )
        .route(
            "/api/openclaw/model-catalog",
            get(get_openclaw_model_catalog).put(set_openclaw_model_catalog),
        )
        .route(
            "/api/openclaw/agents-defaults",
            get(get_openclaw_agents_defaults).put(set_openclaw_agents_defaults),
        )
        .route(
            "/api/openclaw/env",
            get(get_openclaw_env).put(set_openclaw_env),
        )
        .route(
            "/api/openclaw/tools",
            get(get_openclaw_tools).put(set_openclaw_tools),
        )
        .route("/api/openclaw/health", get(scan_openclaw_config_health))
        .route(
            "/api/openclaw/live-provider/:provider_id",
            get(get_openclaw_live_provider),
        )
        .route(
            "/api/hermes/memory/:kind",
            get(get_hermes_memory).put(set_hermes_memory),
        )
        .route("/api/hermes/model", get(get_hermes_model_config))
        .route(
            "/api/hermes/live-provider-ids",
            get(get_hermes_live_provider_ids),
        )
        .route("/api/hermes/web-ui-url", get(get_hermes_web_ui_url))
        .route("/api/hermes/dashboard", post(launch_hermes_dashboard))
        .route("/api/hermes/health", get(scan_hermes_config_health))
        .route("/api/hermes/memory-limits", get(get_hermes_memory_limits))
        .route(
            "/api/hermes/memory/:kind/enabled",
            put(set_hermes_memory_enabled),
        )
        .route("/api/sessions", get(list_sessions).delete(delete_session))
        .route(
            "/api/sessions/content-index",
            axum::routing::delete(clear_session_index),
        )
        .route("/api/sessions/content-index/sync", post(sync_session_index))
        .route("/api/sessions/content-search", post(search_session_content))
        .route(
            "/api/sessions/content-search/cancel",
            post(cancel_session_content_search),
        )
        .route("/api/sessions/messages", get(get_session_messages))
        .route("/api/sessions/stream", get(stream_session_messages))
        .route("/api/sessions/usage", get(get_session_usage_summary))
        .route("/api/sessions/content", post(get_session_block_content))
        .route("/api/sessions/image", post(get_session_image))
        .route(
            "/api/sessions/launch-terminal",
            post(launch_session_terminal),
        )
        .route("/api/sessions/delete-batch", post(delete_sessions))
        .route(
            "/api/sessions/windows-terminal",
            get(|parts: axum::http::request::Parts| async move {
                Json(cfg!(windows) && crate::web_desktop_app::is_local(&parts))
            }),
        )
        .route("/api/usage/export", post(export_usage_download))
        .route(
            "/api/settings/privacy-filter/builtins",
            get(privacy_builtins),
        )
        .route(
            "/api/settings/privacy-filter/preview",
            post(privacy_preview),
        )
        .route("/api/usage/summary", get(get_usage_summary))
        .route("/api/usage/summary-by-app", get(get_usage_summary_by_app))
        .route("/api/usage/first-date", get(get_usage_first_date))
        .route("/api/usage/exchange-rates", get(fetch_usage_exchange_rates))
        .route("/api/usage/trends", get(get_usage_trends))
        .route("/api/usage/provider-stats", get(get_usage_provider_stats))
        .route("/api/usage/model-stats", get(get_usage_model_stats))
        .route(
            "/api/usage/session-sync",
            post(sync_usage_session_logs).get(last_session_scan),
        )
        .route("/api/usage/codex/rebuild", post(rebuild_codex_usage))
        .route("/api/usage/request-logs", post(get_usage_request_logs))
        .route(
            "/api/usage/request-logs/:request_id",
            get(get_usage_request_detail),
        )
        .route("/api/usage/model-pricing", get(get_usage_model_pricing))
        .route(
            "/api/usage/model-pricing/:model_id",
            put(update_usage_model_pricing).delete(delete_usage_model_pricing),
        )
        .route(
            "/api/usage/models-dev-sync",
            get(get_models_dev_sync_config).put(save_models_dev_sync_config),
        )
        .route(
            "/api/usage/models-dev-sync/result",
            post(record_models_dev_sync_result),
        )
        .route("/api/prompts/:app", get(get_prompts))
        .route("/api/prompts/:app/import", post(import_prompt_from_file))
        .route(
            "/api/prompts/:app/current-file",
            get(get_current_prompt_file_content),
        )
        .route(
            "/api/prompts/:app/:id",
            put(upsert_prompt).delete(delete_prompt),
        )
        .route("/api/prompts/:app/:id/enable", post(enable_prompt))
        .route("/api/pi/state", get(get_pi_state))
        .route("/api/omp/state", get(get_omp_state))
        .route("/api/stepcode/state", get(get_stepcode_state))
        .route(
            "/api/stepcode/default-model",
            post(stepcode_set_default_model),
        )
        .route("/api/auth/stepcode/live", get(stepcode_account_live))
        .route(
            "/api/auth/stepcode/import-current",
            post(stepcode_account_import_current),
        )
        .route(
            "/api/auth/stepcode/switch-provider",
            post(stepcode_account_switch_provider),
        )
        .route("/api/auth/stepcode/quota", get(stepcode_account_quota))
        .route("/api/omp/api-key-reference", post(omp_api_key_is_reference))
        .route(
            "/api/dsh/account",
            get(get_dsh_account_status).delete(sign_out_dsh_account),
        )
        .route("/api/dsh/account/login", post(start_dsh_account_login))
        .route(
            "/api/dsh/account/login/:flow_id",
            get(poll_dsh_account_login).delete(cancel_dsh_account_login),
        )
        .route(
            "/api/pi/prompt-files/:kind",
            get(get_pi_prompt_file)
                .put(update_pi_prompt_file)
                .delete(delete_pi_prompt_file),
        )
        .route("/api/pi/prompt-templates", get(list_pi_prompt_templates))
        .route(
            "/api/pi/prompt-templates/:slug",
            put(update_pi_prompt_template).delete(delete_pi_prompt_template),
        )
        .route("/api/pi/session-discovery", get(get_pi_session_discovery))
        .route(
            "/api/mcp/servers",
            get(get_mcp_servers).post(upsert_mcp_server),
        )
        .route("/api/mcp/servers/import", post(import_mcp_from_apps))
        .route(
            "/api/mcp/servers/unmanaged",
            get(scan_unmanaged_mcp_servers),
        )
        .route(
            "/api/mcp/servers/unreadable",
            get(get_unreadable_mcp_servers),
        )
        .route(
            "/api/mcp/servers/:id",
            axum::routing::delete(delete_mcp_server),
        )
        .route("/api/mcp/servers/:id/apps/:app", put(toggle_mcp_app))
        .route("/api/mcp/connectivity", post(start_mcp_connectivity_checks))
        .route(
            "/api/mcp/connectivity/:batch",
            get(poll_mcp_connectivity_checks).delete(cancel_mcp_connectivity_checks),
        )
        .route(
            "/api/providers/:app/:id",
            put(update_provider).delete(delete_provider),
        )
        .route("/api/providers/:app/:id/switch", post(switch_provider))
        .route(
            "/api/providers/:app/:id/open-terminal",
            post(open_provider_terminal),
        )
        .route("/api/proxy/status", get(get_proxy_status))
        .route("/api/proxy/takeover-status", get(get_proxy_takeover_status))
        .route(
            "/api/proxy/apps/:app/mode",
            get(get_app_mode).put(set_app_mode),
        )
        .route(
            "/api/proxy/apps/:app/aggregation/:id",
            put(set_aggregation_member),
        )
        .route(
            "/api/proxy/apps/:app/aggregation-roles",
            put(set_stack_role_bindings),
        )
        .route("/api/proxy/restart", post(restart_proxy_service))
        .route(
            "/api/proxy/codex/daemon/restart",
            post(restart_codex_daemon),
        )
        .route(
            "/api/proxy/codex/adopt-catalog",
            post(adopt_codex_stack_catalog),
        )
        .route(
            "/api/proxy/codex/stale-clients/acknowledge",
            post(acknowledge_codex_stale_clients),
        )
        .route(
            "/api/proxy/global-config",
            get(get_global_proxy_config).put(update_global_proxy_config),
        )
        .route(
            "/api/proxy/client-host",
            get(get_proxy_client_host).put(set_proxy_client_host),
        )
        .route(
            "/api/proxy/global-url",
            get(get_global_proxy_url).put(set_global_proxy_url),
        )
        .route("/api/proxy/test", post(test_proxy_url))
        .route("/api/proxy/scan-local", get(scan_local_proxies))
        .route("/api/proxy/diagnose-ip", post(diagnose_ip))
        .route("/api/plugins/:app/installed", get(list_installed_plugins))
        .route("/api/plugins/:app/catalog", get(list_plugin_catalog))
        .route(
            "/api/plugins/:app/marketplaces",
            get(list_plugin_marketplaces).post(add_plugin_marketplace),
        )
        .route(
            "/api/plugins/:app/marketplaces/remove",
            post(remove_plugin_marketplace),
        )
        .route(
            "/api/plugins/:app/marketplaces/refresh",
            post(refresh_plugin_marketplaces),
        )
        .route("/api/plugins/:app/install", post(install_plugin))
        .route("/api/plugins/:app/uninstall", post(uninstall_plugin))
        .route("/api/plugins/:app/enabled", post(set_plugin_enabled))
        .route("/api/plugins/:app/update", post(update_plugin))
        .route(
            "/api/proxy/apps/:app/config",
            get(get_proxy_config_for_app).put(update_proxy_config_for_app),
        )
        .route("/api/claude-desktop/status", get(get_claude_desktop_status))
        .route(
            "/api/claude-desktop/default-routes",
            get(get_claude_desktop_default_routes),
        )
        .route("/api/proxy/start", post(start_proxy_server))
        .route(
            "/api/proxy/stop-with-restore",
            post(stop_proxy_with_restore),
        )
        .route(
            "/api/proxy/apps/:app/takeover",
            put(set_proxy_takeover_for_app),
        )
        .route(
            "/api/proxy/apps/:app/providers/:id/switch",
            post(switch_proxy_provider),
        )
        .route(
            "/api/proxy/apps/:app/pricing-model-source",
            get(get_pricing_model_source).put(set_pricing_model_source),
        )
        .route(
            "/api/failover/apps/:app/queue",
            get(get_failover_queue).post(add_to_failover_queue),
        )
        .route(
            "/api/failover/apps/:app/queue/:provider_id",
            axum::routing::delete(remove_from_failover_queue),
        )
        .route(
            "/api/failover/apps/:app/auto-enabled",
            get(get_auto_failover_enabled).put(set_auto_failover_enabled),
        )
        .route(
            "/api/failover/apps/:app/providers/:provider_id/health",
            get(get_provider_health),
        )
        .route(
            "/api/failover/apps/:app/providers/:provider_id/reset-circuit-breaker",
            post(reset_circuit_breaker),
        )
        .layer(middleware::from_fn(crate::web_scope::reject_disabled))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            release_initial_setup_for_scripts,
        ))
        .layer(middleware::from_fn(api_request_logger))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_access_key,
        ))
        .layer(DefaultBodyLimit::max(128 * 1024 * 1024));
    // 只管上面的接口：静态页面在后面才加，从别的网站点链接过来照常能打开
    let mut app = crate::web_origin::protect(app, origin_guard).with_state(state);

    if let Some(dist_dir) = resolve_frontend_dist_dir() {
        println!(
            "cc-switch web service will serve static assets from {}",
            dist_dir.display()
        );
        app = app.fallback_service(get_service(
            ServeDir::new(dist_dir).append_index_html_on_directories(true),
        ));
    } else if has_embedded_frontend_dist() {
        println!("cc-switch web service will serve embedded frontend static assets");
        app = app.fallback(serve_embedded_frontend);
    } else {
        println!("cc-switch web service running without frontend static assets");
        app = app.route("/", get(root));
    }

    let (listener, bind_addr) = bind_listener(&bind_options).await?;
    let _ = LISTEN_ADDR.set(bind_addr);
    if bind_addr.port() != bind_options.preferred_port {
        println!(
            "preferred cc-switch web port {} unavailable, switched to {}",
            bind_options.preferred_port,
            bind_addr.port()
        );
    }
    println!("cc-switch web service listening on http://{bind_addr}");
    // 用量脚本不能请求 Web 服务自身（会带着用户会话之外的凭据回打本服务的接口与路由）
    let _web_listener_guard = crate::proxy::http_client::register_active_proxy_listener(
        bind_addr.ip().to_string(),
        bind_addr.port(),
    );

    crate::mode::controller::startup(&app_state).await;
    crate::commands::claude_account_startup(app_state.db.clone());
    crate::services::provider::codex_official_models::start_background_checks(
        app_state.as_ref().clone(),
    );
    // 启动时把累加式应用的原生供应商同步进数据库
    import_live_providers(app_state.as_ref());
    // 启动收尾做完（模式接管、累加式导入）：托盘按当前状态建菜单（没开托盘时什么都不做）
    #[cfg(any(windows, target_os = "macos"))]
    crate::tray::server_ready(app_state.as_ref());
    // 给本机已保存的官方账号补缺的卡。可能要读一次钥匙串，放后台跑，不挡服务
    tokio::spawn(crate::commands::sync_all_official_account_cards_on_startup(
        app_state.as_ref().clone(),
    ));
    let mut listener = listener;
    loop {
        // 带上对端地址：重启桌面版的接口靠它判断请求是不是来自本机
        let service = app
            .clone()
            .into_make_service_with_connect_info::<SocketAddr>();
        let result = axum::serve(listener, service)
            .with_graceful_shutdown(shutdown_signal())
            .await;
        // 「添加账号」登到一半就退出：写回被临时清空的 agy 登录（上游在 `cleanup_before_exit` 里做）
        crate::commands::agy_account_manager()
            .abandon_pending_logins()
            .await;
        // 请求排空后撤回客户端。失败时恢复 Web 入口和正在运行的路由，供修正配置后重试退出。
        match crate::mode::controller::detach_all(&app_state).await {
            Ok(()) => {
                // 切换后几秒内退出：给开着的 Claude Code 会话写的空值墓碑现在删掉（刚写的最多
                // 等 3 秒，这 3 秒从写入墓碑时算，撤回客户端、停代理花的时间也算在内），不留到
                // 下次启动；删不掉也无害，下次启动接着删。
                let _ = tokio::task::spawn_blocking(
                    crate::services::provider::claude_direct::finish_tombstones_before_exit,
                )
                .await;
                // 代理已停、客户端已撤回：把 WAL 写回主库并截断 `-wal`，退出后数据目录里
                // 只剩 `cc-switch.db` 一个完整的文件（复制数据卷 / 目录时不会漏掉未检查点的数据）。
                if let Err(error) = app_state.db.run_blocking(|db| db.checkpoint_wal()).await {
                    log::warn!("退出时 WAL checkpoint 失败: {error}");
                }
                return result.map_err(|e| format!("server error: {e}"));
            }
            Err(error) => {
                log::error!("退出已取消，撤回客户端配置失败: {error}；请修正配置后重试");
                // 托盘问题区写出原因，「退出」恢复可点（没开托盘时什么都不做）
                #[cfg(any(windows, target_os = "macos"))]
                crate::tray::quit_failed(&error.to_string());
                listener = tokio::net::TcpListener::bind(bind_addr)
                    .await
                    .map_err(|e| format!("恢复 Web 监听失败: {e}；客户端撤回失败: {error}"))?;
            }
        }
    }
}

#[cfg(test)]
#[path = "web_mode_tests.rs"]
mod mode_tests;

#[cfg(test)]
#[path = "web_session_tests.rs"]
mod session_tests;

#[cfg(test)]
#[path = "web_resource_tests.rs"]
mod resource_tests;

#[cfg(test)]
#[path = "web_events_tests.rs"]
mod events_tests;

#[cfg(test)]
#[path = "web_tools_tests.rs"]
mod tools_tests;

#[cfg(all(test, unix))]
mod open_file_limit_tests {
    #[cfg(unix)]
    #[test]
    fn raise_open_file_limit_lifts_soft_limit_to_target_or_hard_limit() {
        fn current() -> libc::rlimit {
            let mut limit = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            assert_eq!(
                unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) },
                0
            );
            limit
        }

        let before = current();
        super::raise_open_file_limit();
        let after = current();
        let expected = super::OPEN_FILE_SOFT_LIMIT_TARGET.min(after.rlim_max);
        assert!(after.rlim_cur >= expected);
        assert!(after.rlim_cur >= before.rlim_cur);
        assert_eq!(after.rlim_max, before.rlim_max);
    }
}
