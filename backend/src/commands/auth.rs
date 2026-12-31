use crate::app_config::AppType;
use crate::commands::grokbuild_desktop_account::run_grokbuild_desktop;
use crate::commands::official_cards_sync::emit_official_cards_updated;
use crate::commands::workbuddy_account::run_workbuddy;
use crate::error::AppError;
use crate::proxy::providers::codex_oauth_auth::CodexOAuthError;
use crate::proxy::providers::copilot_auth::{
    CopilotAuthError, GitHubAccount, GitHubDeviceCodeResponse,
};
use crate::proxy::providers::xai_oauth_auth::{XaiOAuthAccount, XaiOAuthError};
use crate::services::grokbuild_desktop_account::GrokBuildDesktopAccount;
use crate::services::provider::official_account_cards::{
    app_for_auth_provider, prepare_account_card_removal, sync_agy_official_current_for_account,
};
use std::sync::Arc;
use tokio::sync::RwLock;

const AUTH_PROVIDER_GITHUB_COPILOT: &str = "github_copilot";
const AUTH_PROVIDER_CODEX_OAUTH: &str = "codex_oauth";
const AUTH_PROVIDER_XAI_OAUTH: &str = "xai_oauth";
const AUTH_PROVIDER_AGY_OAUTH: &str = "agy_oauth";
const AUTH_PROVIDER_WORKBUDDY_ACCOUNT: &str = "workbuddy_account";
const AUTH_PROVIDER_CODEBUDDY_OAUTH: &str = "codebuddy_oauth";
const AUTH_PROVIDER_CLAUDE_OFFICIAL: &str = "claude_official";
const AUTH_PROVIDER_STEPCODE_OAUTH: &str = crate::stepcode_config::OFFICIAL_AUTH_PROVIDER;

/// Grok Build Desktop 的登录快照。不在 `OFFICIAL_CARD_APPS` 里：它没有自己的供应商卡，
/// 只能被 Grok 官方卡联动。
const AUTH_PROVIDER_GROKBUILD_DESKTOP: &str = "grokbuild_desktop_account";

#[derive(Debug, Clone, serde::Serialize)]
pub struct ManagedAuthAccount {
    pub id: String,
    pub provider: String,
    pub login: String,
    pub avatar_url: Option<String>,
    pub authenticated_at: i64,
    pub is_default: bool,
    pub github_domain: String,
    /// Codex 旧账号缺少写入原生 auth.json 所需的 id_token。
    pub reauth_required: bool,
    /// Codex 专用：同一邮箱登录了多个 workspace 时用来区分的名称
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_name: Option<String>,
    pub requires_reauth: bool,
    /// WorkBuddy 专用：版型 / 套餐（明文画像的 `editionType`），没有时退回账号类型（`account.type`）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_kind: Option<String>,
    /// Claude 官方专用：不在 Claude Code 默认登录里的账号，登录约什么时候过期（毫秒）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_expires_at: Option<i64>,
    /// Claude 官方专用：套餐（`pro` / `max` / `team` / `enterprise`）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// Claude 官方专用：凭据里的 `rateLimitTier`，区分 Max 5x / 20x
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limit_tier: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ManagedAuthStatus {
    pub provider: String,
    pub authenticated: bool,
    pub default_account_id: Option<String>,
    pub migration_error: Option<String>,
    pub accounts: Vec<ManagedAuthAccount>,
    /// agy-only：钥匙串里现在的登录还没收录进账号表，这里给出它的显示名，界面凭它
    /// 提示用户点「收录当前账号」（状态读取不自动收录，见 agy_account 模块文档）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncollected_login: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ManagedAuthDeviceCodeResponse {
    pub provider: String,
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    /// agy 专用：这次登录的入口——`acp`（服务端后台跑 `agy acp --login`，授权链接回给浏览器、
    /// 授权码由用户粘贴回来）、`terminal`（服务端终端里跑 agy）或 `desktop`（服务端上的
    /// Antigravity 桌面端登录）。前端按它切换提示文案与操作按钮。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_surface: Option<String>,
}

fn ensure_auth_provider(auth_provider: &str) -> Result<&str, String> {
    match auth_provider {
        AUTH_PROVIDER_GITHUB_COPILOT => Ok(AUTH_PROVIDER_GITHUB_COPILOT),
        AUTH_PROVIDER_CODEX_OAUTH => Ok(AUTH_PROVIDER_CODEX_OAUTH),
        AUTH_PROVIDER_XAI_OAUTH => Ok(AUTH_PROVIDER_XAI_OAUTH),
        AUTH_PROVIDER_AGY_OAUTH => Ok(AUTH_PROVIDER_AGY_OAUTH),
        AUTH_PROVIDER_GROKBUILD_DESKTOP => Ok(AUTH_PROVIDER_GROKBUILD_DESKTOP),
        AUTH_PROVIDER_WORKBUDDY_ACCOUNT => Ok(AUTH_PROVIDER_WORKBUDDY_ACCOUNT),
        AUTH_PROVIDER_CODEBUDDY_OAUTH => Ok(AUTH_PROVIDER_CODEBUDDY_OAUTH),
        AUTH_PROVIDER_CLAUDE_OFFICIAL => Ok(AUTH_PROVIDER_CLAUDE_OFFICIAL),
        AUTH_PROVIDER_STEPCODE_OAUTH => Ok(AUTH_PROVIDER_STEPCODE_OAUTH),
        _ => Err(format!("Unsupported auth provider: {auth_provider}")),
    }
}

fn map_account(
    provider: &str,
    account: GitHubAccount,
    default_account_id: Option<&str>,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: default_account_id == Some(account.id.as_str()),
        workspace_name: account.workspace_name,
        id: account.id,
        provider: provider.to_string(),
        login: account.login,
        avatar_url: account.avatar_url,
        authenticated_at: account.authenticated_at,
        github_domain: account.github_domain,
        reauth_required: account.reauth_required,
        requires_reauth: false,
        account_kind: None,
        login_expires_at: None,
        plan: None,
        rate_limit_tier: None,
    }
}

fn map_xai_account(
    account: XaiOAuthAccount,
    default_account_id: Option<&str>,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: default_account_id == Some(account.id.as_str()),
        id: account.id,
        provider: AUTH_PROVIDER_XAI_OAUTH.to_string(),
        login: account.login,
        avatar_url: account.avatar_url,
        authenticated_at: account.authenticated_at,
        github_domain: account.github_domain,
        reauth_required: false,
        workspace_name: None,
        requires_reauth: account.requires_reauth,
        account_kind: None,
        login_expires_at: None,
        plan: None,
        rate_limit_tier: None,
    }
}

pub(crate) fn map_agy_account(
    account: crate::services::agy_account::AgyAccount,
    current_account_id: Option<&str>,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: current_account_id == Some(account.id.as_str()),
        login: account.label(),
        avatar_url: None,
        authenticated_at: account.authenticated_at,
        github_domain: "google.com".to_string(),
        reauth_required: false,
        workspace_name: None,
        requires_reauth: account.requires_reauth,
        provider: AUTH_PROVIDER_AGY_OAUTH.to_string(),
        id: account.id,
        account_kind: None,
        login_expires_at: None,
        plan: None,
        rate_limit_tier: None,
    }
}

/// WorkBuddy 的「默认」是对应版本桌面端现在登着的那个号；明文刷新期限已过的标成需要重新登录。
/// `github_domain` 放版本标识（`workbuddy` / `workbuddy-ai`），前端据此分辨账号属于哪一版。
pub(crate) fn map_workbuddy_account(
    account: crate::services::workbuddy_account::WorkBuddyAccount,
    current_account_id: Option<&str>,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: current_account_id == Some(account.id.as_str()),
        login: account.label(),
        avatar_url: None,
        authenticated_at: account.added_at,
        github_domain: account.edition.auth_domain().to_string(),
        reauth_required: false,
        workspace_name: None,
        requires_reauth: account.expired,
        provider: AUTH_PROVIDER_WORKBUDDY_ACCOUNT.to_string(),
        // 优先显示版型 / 套餐（editionType，如 free / pro），没有时退回账号类型（personal 等）。
        // 两者都是 WorkBuddy 明文字段，前端按已知 code 本地化、未知 code 原样显示。
        account_kind: account.plan.or(account.kind),
        login_expires_at: None,
        plan: None,
        rate_limit_tier: None,
        id: account.id,
    }
}

fn workbuddy_login_unsupported() -> String {
    "WorkBuddy accounts are added from the desktop app's current sign-in".to_string()
}

/// CodeBuddy 账号：`github_domain` 放 `auth.domain`（国内版 / 国际版），`requires_reauth` 表示
/// refresh token 已过期。
pub(crate) fn map_codebuddy_account(
    account: crate::services::codebuddy_account::CodebuddyAccount,
    current_account_id: Option<&str>,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: current_account_id == Some(account.id.as_str()),
        login: account.label(),
        avatar_url: None,
        authenticated_at: account.authenticated_at,
        github_domain: account.domain.clone().unwrap_or_default(),
        reauth_required: false,
        workspace_name: None,
        requires_reauth: account.expired,
        login_expires_at: None,
        plan: None,
        rate_limit_tier: None,
        account_kind: None,
        provider: AUTH_PROVIDER_CODEBUDDY_OAUTH.to_string(),
        id: account.id,
    }
}

/// Claude 官方账号没有「默认账号」：用哪个号由绑定它的官方卡决定。
fn map_claude_account(
    account: crate::services::claude_account::ClaudeAccount,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: false,
        login: account.label(),
        avatar_url: None,
        authenticated_at: account.authenticated_at,
        github_domain: "claude.ai".to_string(),
        reauth_required: false,
        workspace_name: None,
        requires_reauth: account.requires_reauth,
        account_kind: None,
        login_expires_at: account.login_expires_at,
        plan: account.plan.clone(),
        rate_limit_tier: account.rate_limit_tier.clone(),
        provider: AUTH_PROVIDER_CLAUDE_OFFICIAL.to_string(),
        id: account.id,
    }
}

pub(crate) fn map_grokbuild_desktop_account(
    account: GrokBuildDesktopAccount,
    current_account_id: Option<&str>,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: current_account_id == Some(account.id.as_str()),
        login: account.label(),
        avatar_url: None,
        authenticated_at: account.added_at,
        github_domain: "grokbuild-desktop".to_string(),
        reauth_required: false,
        workspace_name: None,
        requires_reauth: false,
        provider: AUTH_PROVIDER_GROKBUILD_DESKTOP.to_string(),
        account_kind: account.sign_up_type,
        login_expires_at: None,
        plan: account.plan,
        rate_limit_tier: None,
        id: account.id,
    }
}

/// Step Code 的 Step Plan 账号：`github_domain` 和 `account_kind` 都放站点（`step_plan` 国内 /
/// `step_plan_oversea` 海外）。只挑显示字段，凭据不出这里。
pub(crate) fn map_stepcode_account(
    account: crate::services::stepcode_account::StepCodeAccount,
    current_account_id: Option<&str>,
) -> ManagedAuthAccount {
    ManagedAuthAccount {
        is_default: current_account_id == Some(account.id.as_str()),
        login: account.login,
        avatar_url: None,
        authenticated_at: account.authenticated_at,
        github_domain: account.profile.clone(),
        reauth_required: account.requires_reauth,
        workspace_name: None,
        requires_reauth: account.requires_reauth,
        account_kind: Some(account.profile),
        login_expires_at: None,
        plan: None,
        rate_limit_tier: None,
        provider: AUTH_PROVIDER_STEPCODE_OAUTH.to_string(),
        id: account.id,
    }
}

fn grokbuild_desktop_login_unsupported() -> String {
    "Grok Build Desktop accounts are imported from the desktop app's current sign-in".to_string()
}

fn map_device_code_response(
    provider: &str,
    response: GitHubDeviceCodeResponse,
) -> ManagedAuthDeviceCodeResponse {
    ManagedAuthDeviceCodeResponse {
        provider: provider.to_string(),
        device_code: response.device_code,
        user_code: response.user_code,
        verification_uri: response.verification_uri,
        expires_in: response.expires_in,
        interval: response.interval,
        login_surface: None,
    }
}

pub(crate) async fn auth_start_login_internal(
    auth_provider: &str,
    target_account_id: Option<&str>,
    login_method: Option<&str>,
    // Step Code 用它选站点（`step_plan` / `step_plan_oversea`）；别的账号不看
    region: Option<&str>,
    copilot_state: &Arc<RwLock<crate::proxy::providers::copilot_auth::CopilotAuthManager>>,
    codex_state: &Arc<RwLock<crate::proxy::providers::codex_oauth_auth::CodexOAuthManager>>,
    xai_state: &Arc<RwLock<crate::proxy::providers::xai_oauth_auth::XaiOAuthManager>>,
) -> Result<ManagedAuthDeviceCodeResponse, String> {
    let auth_provider = ensure_auth_provider(auth_provider)?;
    // 部分 ChatGPT 工作区禁用设备码登录：Codex OAuth 另有浏览器登录（PKCE，回调落在服务端本机 1455 端口）
    let browser_login = match login_method.unwrap_or("device_code") {
        "device_code" => false,
        "browser" if auth_provider == AUTH_PROVIDER_CODEX_OAUTH => true,
        // Claude 官方账号：只给链接、不打开浏览器（Web 本来就不在服务端开浏览器，见下）
        "copy_link" if auth_provider == AUTH_PROVIDER_CLAUDE_OFFICIAL => false,
        _ => return Err("Unsupported login method for this auth provider".into()),
    };
    match auth_provider {
        AUTH_PROVIDER_GITHUB_COPILOT => {
            if target_account_id.is_some() {
                return Err("Targeted re-authentication is only supported for Codex OAuth".into());
            }
            let auth_manager = copilot_state.read().await;
            let response = auth_manager
                .start_device_flow()
                .await
                .map_err(|e| e.to_string())?;
            Ok(map_device_code_response(auth_provider, response))
        }
        AUTH_PROVIDER_CODEX_OAUTH => {
            let auth_manager = codex_state.read().await;
            let response = if browser_login {
                auth_manager.start_browser_flow(target_account_id).await
            } else {
                auth_manager.start_device_flow(target_account_id).await
            }
            .map_err(|e| e.to_string())?;
            Ok(map_device_code_response(auth_provider, response))
        }
        AUTH_PROVIDER_XAI_OAUTH => {
            if target_account_id.is_some() {
                return Err("Targeted re-authentication is only supported for Codex OAuth".into());
            }
            let auth_manager = xai_state.read().await;
            let response = auth_manager
                .start_device_flow()
                .await
                .map_err(|e| e.to_string())?;
            Ok(map_device_code_response(auth_provider, response))
        }
        // 在 agy 里登录（上游 137f5f7c、869907db5）：服务端这台机器上找到支持应用内登录的 agy 时，
        // 后台跑 `agy login --no-browser`（1.5.28+，支持 Unified Google Session）或旧版的
        // `agy acp --login`，把 Google 授权链接回给浏览器；用户在自己的浏览器里授权后把回调地址
        // 或授权码粘贴回页面（`agy_account_submit_paste`），令牌由 agy 自己写进钥匙串——全程交给
        // 官方 agy，不冒充客户端，浏览器不在服务端那台机器上也能完成。旧版 agy 退回服务端终端跑
        // `agy`，钥匙串里的登录换了就收录（上游 9f387c2e）；没装 agy 但装了 Antigravity 桌面端
        // 时，登录交给桌面端自己完成，这里只观察收录；桌面端已有没收录过的登录时直接收录，不用
        // 重新登（上游 700ff619）。重新登录也是这样：同一个号登录后按账号覆盖旧副本，所以不需要
        // target_account_id。device_code 放这次登录的 id。
        AUTH_PROVIDER_AGY_OAUTH => {
            use crate::commands::agy_account::{
                LoginSurface, LOGIN_SURFACE_ACP, LOGIN_SURFACE_DESKTOP, LOGIN_SURFACE_TERMINAL,
            };
            let manager = crate::commands::agy_account_manager();
            match crate::commands::agy_account::resolve_login_surface().await {
                LoginSurface::Terminal(bin) => {
                    if let Some(mode) =
                        crate::services::agy_account::acp_login::resolve_in_app_login_mode(&bin)
                            .await
                    {
                        let start = manager
                            .start_login_in_app(&bin, mode)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(ManagedAuthDeviceCodeResponse {
                            provider: auth_provider.to_string(),
                            device_code: start.flow_id,
                            user_code: String::new(),
                            verification_uri: start.auth_url.unwrap_or_default(),
                            expires_in: start.expires_in,
                            interval: 1,
                            login_surface: Some(LOGIN_SURFACE_ACP.into()),
                        })
                    } else {
                        let start = manager.start_login().await.map_err(|e| e.to_string())?;
                        if let Err(error) = crate::commands::agy_account::open_terminal_with_bin(
                            Some(bin),
                            start.exit_status_file.clone(),
                        )
                        .await
                        {
                            manager.cancel_login(&start.flow_id).await;
                            return Err(error);
                        }
                        Ok(ManagedAuthDeviceCodeResponse {
                            provider: auth_provider.to_string(),
                            device_code: start.flow_id,
                            user_code: String::new(),
                            verification_uri: String::new(),
                            expires_in: start.expires_in,
                            interval: 2,
                            login_surface: Some(LOGIN_SURFACE_TERMINAL.into()),
                        })
                    }
                }
                LoginSurface::Desktop(launchable) => {
                    let start = manager
                        .start_login_desktop()
                        .await
                        .map_err(|e| e.to_string())?;
                    // 钥匙串里已经是没收录过的登录：第一次轮询就直接收录，不用打开桌面端
                    if !start.already_signed_in {
                        // 打开失败不取消：用户手动打开桌面端也能完成这次登录
                        if let Err(error) =
                            crate::commands::agy_account::open_desktop_with_target(launchable)
                                .await
                        {
                            log::warn!("[AgyAccount] 自动打开 Antigravity 桌面端失败: {error}");
                        }
                    }
                    Ok(ManagedAuthDeviceCodeResponse {
                        provider: auth_provider.to_string(),
                        device_code: start.flow_id,
                        user_code: String::new(),
                        verification_uri: String::new(),
                        expires_in: start.expires_in,
                        interval: 2,
                        login_surface: Some(LOGIN_SURFACE_DESKTOP.into()),
                    })
                }
                LoginSurface::Unavailable(error) => Err(error),
                LoginSurface::Missing => Err(crate::error::AppError::localized(
                    "agy.account.login_surface_missing",
                    "服务端没有找到 Antigravity CLI（agy），也没有检测到 Antigravity 桌面端。请先在运行 CC Switch 的这台机器上安装其中一个，再点「添加账号」（Docker 镜像里不带 agy）。",
                    "No Antigravity CLI (agy) was found on the server and no Antigravity desktop install was detected. Install either one on the machine running CC Switch and try again (the Docker image does not include agy).",
                )
                .to_string()),
            }
        }
        // 同上：在新账号目录里跑 `claude auth login`，授权页地址是它要打开的那个。Web 一律不在
        // 服务端开浏览器（用户的浏览器可能在别的机器上）：地址交给前端，回不到服务端本机时
        // 由用户把落地页地址或代码贴回来（claude_account_submit_paste）
        AUTH_PROVIDER_CLAUDE_OFFICIAL => {
            if target_account_id.is_some() {
                return Err("Targeted re-authentication is only supported for Codex OAuth".into());
            }
            let start = crate::commands::claude_account_manager()
                .start_login(false)
                .await
                .map_err(|e| e.to_string())?;
            Ok(ManagedAuthDeviceCodeResponse {
                provider: auth_provider.to_string(),
                device_code: start.flow_id,
                user_code: String::new(),
                verification_uri: start.auth_url,
                expires_in: start.expires_in,
                interval: 1,
                login_surface: None,
            })
        }
        AUTH_PROVIDER_WORKBUDDY_ACCOUNT => Err(workbuddy_login_unsupported()),
        AUTH_PROVIDER_GROKBUILD_DESKTOP => Err(grokbuild_desktop_login_unsupported()),
        // 终端登录：在服务端这台机器上打开终端跑 `codebuddy`，凭据文件变了就收录。已经登着号时
        // 先写登出标记，CLI 才会直接进登录界面（见 `CodebuddyAccountManager::start_login`）。
        // 重新登录就是普通的终端登录：收录时按 uid + 站点覆盖旧副本，所以 target_account_id
        // 不需要单独处理。既没有用户码也没有授权页，device_code 放这次登录的 id。
        AUTH_PROVIDER_CODEBUDDY_OAUTH => {
            let manager = crate::commands::codebuddy_account_manager();
            let start = manager.start_login().await.map_err(|e| e.to_string())?;
            if let Err(error) = crate::commands::open_codebuddy_login_terminal().await {
                // 终端没打开：把刚写的登出标记收回去，原来的登录不受影响
                if let Err(restore) = manager.cancel_login(&start.flow_id).await {
                    log::warn!("[CodebuddyAccount] 终端打开失败后恢复原登录失败: {restore}");
                }
                return Err(error);
            }
            Ok(ManagedAuthDeviceCodeResponse {
                provider: auth_provider.to_string(),
                device_code: start.flow_id,
                user_code: String::new(),
                verification_uri: String::new(),
                expires_in: start.expires_in,
                interval: 2,
                login_surface: None,
            })
        }
        // 云端轮询：授权页由用户的浏览器打开，间隔和有效期都用服务端给的
        AUTH_PROVIDER_STEPCODE_OAUTH => {
            let start = crate::commands::stepcode_account_manager()
                .start_login(region)
                .await
                .map_err(|e| e.to_string())?;
            Ok(ManagedAuthDeviceCodeResponse {
                provider: auth_provider.to_string(),
                device_code: start.flow_id,
                user_code: String::new(),
                verification_uri: start.verification_uri,
                expires_in: start.expires_in,
                interval: start.interval,
                login_surface: None,
            })
        }
        _ => unreachable!(),
    }
}

pub(crate) async fn auth_poll_for_account_internal(
    app_state: &crate::store::AppState,
    auth_provider: &str,
    device_code: &str,
    proxy_service: &crate::services::proxy::ProxyService,
    copilot_state: &Arc<RwLock<crate::proxy::providers::copilot_auth::CopilotAuthManager>>,
    codex_state: &Arc<RwLock<crate::proxy::providers::codex_oauth_auth::CodexOAuthManager>>,
    xai_state: &Arc<RwLock<crate::proxy::providers::xai_oauth_auth::XaiOAuthManager>>,
) -> Result<Option<ManagedAuthAccount>, String> {
    let auth_provider = ensure_auth_provider(auth_provider)?;
    match auth_provider {
        AUTH_PROVIDER_GITHUB_COPILOT => {
            // 轮询要联网：拿读锁（方法只要 `&self`，内部有自己的锁），不挡住供应商列表和代理
            let auth_manager = copilot_state.read().await;
            match auth_manager.poll_for_token(device_code).await {
                Ok(account) => {
                    let default_account_id = auth_manager.get_status().await.default_account_id;
                    Ok(account.map(|account| {
                        map_account(auth_provider, account, default_account_id.as_deref())
                    }))
                }
                Err(CopilotAuthError::AuthorizationPending) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }
        AUTH_PROVIDER_CODEX_OAUTH => {
            // 下面提交新账号时要等 Codex 切换锁，而切换、删号、刷新供应商列表都是先拿切换锁再
            // 读账号：这里（和 Codex 的其他账号操作）拿写锁会互相等死，一律拿读锁
            let auth_manager = codex_state.read().await;
            // 提交新账号前持有 Codex 切换锁，避免与 Provider 切换 / 接管并发写 live（上游 c2ec78dd）。
            match auth_manager
                .poll_for_token(device_code, || async {
                    proxy_service
                        .lock_switch_for_app(crate::app_config::AppType::Codex.as_str())
                        .await
                })
                .await
            {
                Ok(account) => {
                    let default_account_id = auth_manager.get_status().await.default_account_id;
                    Ok(account.map(|account| {
                        map_account(auth_provider, account, default_account_id.as_deref())
                    }))
                }
                Err(CodexOAuthError::AuthorizationPending) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }
        AUTH_PROVIDER_XAI_OAUTH => {
            let auth_manager = xai_state.read().await;
            match auth_manager.poll_for_token(device_code).await {
                Ok(account) => {
                    let default_account_id = auth_manager.get_status().await.default_account_id;
                    Ok(account
                        .map(|account| map_xai_account(account, default_account_id.as_deref())))
                }
                Err(XaiOAuthError::AuthorizationPending) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }
        AUTH_PROVIDER_AGY_OAUTH => {
            let manager = crate::commands::agy_account_manager();
            let Some(account) = manager
                .poll_login(device_code)
                .await
                .map_err(|e| e.to_string())?
            else {
                return Ok(None);
            };
            let current = manager
                .status()
                .await
                .ok()
                .and_then(|status| status.current_account_id);
            Ok(Some(map_agy_account(account, current.as_deref())))
        }
        AUTH_PROVIDER_WORKBUDDY_ACCOUNT => Err(workbuddy_login_unsupported()),
        AUTH_PROVIDER_GROKBUILD_DESKTOP => Err(grokbuild_desktop_login_unsupported()),
        AUTH_PROVIDER_CODEBUDDY_OAUTH => {
            let manager = crate::commands::codebuddy_account_manager();
            let Some(account) = manager
                .poll_login(device_code)
                .await
                .map_err(|e| e.to_string())?
            else {
                return Ok(None);
            };
            let current = manager
                .status()
                .await
                .ok()
                .and_then(|status| status.current_account_id);
            Ok(Some(map_codebuddy_account(account, current.as_deref())))
        }
        AUTH_PROVIDER_CLAUDE_OFFICIAL => {
            let account = crate::commands::claude_account_manager()
                .poll_login(device_code)
                .await
                .map_err(|e| e.to_string())?;
            if account.is_some() {
                // 同一账号重新登录会换掉目录：正在用它的官方卡要把新目录写进 live
                crate::services::provider::claude_official::refresh_live_after_account_change(
                    app_state,
                    &crate::commands::claude_account_manager(),
                )
                .await?;
            }
            Ok(account.map(map_claude_account))
        }
        AUTH_PROVIDER_STEPCODE_OAUTH => {
            let manager = crate::commands::stepcode_account_manager();
            let Some(account) = manager
                .poll_login(device_code)
                .await
                .map_err(|e| e.to_string())?
            else {
                return Ok(None);
            };
            let current = manager.active_account_id().await;
            Ok(Some(map_stepcode_account(account, current.as_deref())))
        }
        _ => unreachable!(),
    }
}

/// 取消进行中的 Codex OAuth device flow（仅 Codex 支持）。
pub(crate) async fn auth_cancel_login_internal(
    auth_provider: &str,
    device_code: &str,
    codex_state: &Arc<RwLock<crate::proxy::providers::codex_oauth_auth::CodexOAuthManager>>,
) -> Result<bool, String> {
    let auth_provider = ensure_auth_provider(auth_provider)?;
    if auth_provider == AUTH_PROVIDER_AGY_OAUTH {
        return Ok(crate::commands::agy_account_manager()
            .cancel_login(device_code)
            .await);
    }
    if auth_provider == AUTH_PROVIDER_CLAUDE_OFFICIAL {
        return Ok(crate::commands::claude_account_manager()
            .cancel_login(device_code)
            .await);
    }
    // 放弃 CodeBuddy 登录：开始时为了让 CLI 进登录界面写的登出标记也删掉，原来的登录回来
    if auth_provider == AUTH_PROVIDER_CODEBUDDY_OAUTH {
        return crate::commands::codebuddy_account_manager()
            .cancel_login(device_code)
            .await
            .map_err(|e| e.to_string());
    }
    if auth_provider == AUTH_PROVIDER_STEPCODE_OAUTH {
        return Ok(crate::commands::stepcode_account_manager()
            .cancel_login(device_code)
            .await);
    }
    if auth_provider != AUTH_PROVIDER_CODEX_OAUTH {
        return Err("Login cancellation is only supported for Codex OAuth".to_string());
    }
    Ok(codex_state
        .read()
        .await
        .cancel_device_flow(device_code)
        .await)
}

pub(crate) async fn auth_get_status_internal(
    auth_provider: &str,
    copilot_state: &Arc<RwLock<crate::proxy::providers::copilot_auth::CopilotAuthManager>>,
    codex_state: &Arc<RwLock<crate::proxy::providers::codex_oauth_auth::CodexOAuthManager>>,
    xai_state: &Arc<RwLock<crate::proxy::providers::xai_oauth_auth::XaiOAuthManager>>,
) -> Result<ManagedAuthStatus, String> {
    let auth_provider = ensure_auth_provider(auth_provider)?;
    match auth_provider {
        AUTH_PROVIDER_GITHUB_COPILOT => {
            let auth_manager = copilot_state.read().await;
            let status = auth_manager.get_status().await;
            let default_account_id = status.default_account_id.clone();
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: status.authenticated,
                default_account_id: default_account_id.clone(),
                migration_error: status.migration_error,
                uncollected_login: None,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| {
                        map_account(auth_provider, account, default_account_id.as_deref())
                    })
                    .collect(),
            })
        }
        AUTH_PROVIDER_CODEX_OAUTH => {
            let auth_manager = codex_state.read().await;
            let status = auth_manager.get_status().await;
            let default_account_id = status.default_account_id.clone();
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: status.authenticated,
                default_account_id: default_account_id.clone(),
                migration_error: None,
                uncollected_login: None,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| {
                        map_account(auth_provider, account, default_account_id.as_deref())
                    })
                    .collect(),
            })
        }
        AUTH_PROVIDER_XAI_OAUTH => {
            let auth_manager = xai_state.read().await;
            let status = auth_manager.get_status().await;
            let default_account_id = status.default_account_id.clone();
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: status.authenticated,
                default_account_id: default_account_id.clone(),
                migration_error: None,
                uncollected_login: None,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| map_xai_account(account, default_account_id.as_deref()))
                    .collect(),
            })
        }
        // 「默认账号」在这里是 agy 当前登录的那个号
        AUTH_PROVIDER_AGY_OAUTH => {
            let status = crate::commands::agy_account_manager()
                .status()
                .await
                .map_err(|e| e.to_string())?;
            let current = status.current_account_id;
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: !status.accounts.is_empty(),
                default_account_id: current.clone(),
                migration_error: None,
                uncollected_login: status.uncollected_login,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| map_agy_account(account, current.as_deref()))
                    .collect(),
            })
        }
        // 「默认账号」是当前选中版本的 WorkBuddy 桌面端登着的那个号
        AUTH_PROVIDER_WORKBUDDY_ACCOUNT => {
            let edition = crate::workbuddy_config::current_edition();
            let status = run_workbuddy(move |manager| manager.status_for(edition)).await?;
            let current = status.current_account_id;
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: !status.accounts.is_empty(),
                default_account_id: current.clone(),
                migration_error: None,
                uncollected_login: None,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| map_workbuddy_account(account, current.as_deref()))
                    .collect(),
            })
        }
        AUTH_PROVIDER_GROKBUILD_DESKTOP => {
            let status =
                run_grokbuild_desktop(crate::web_grok::accounts(), |manager| manager.status())
                    .await?;
            let current = status.current_account_id;
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: !status.accounts.is_empty(),
                default_account_id: current.clone(),
                migration_error: None,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| map_grokbuild_desktop_account(account, current.as_deref()))
                    .collect(),
                uncollected_login: status.uncollected_login,
            })
        }
        // 「默认账号」在这里是 CodeBuddy 当前登录的那个号
        AUTH_PROVIDER_CODEBUDDY_OAUTH => {
            let status = crate::commands::codebuddy_account_manager()
                .status()
                .await
                .map_err(|e| e.to_string())?;
            let current = status.current_account_id;
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: !status.accounts.is_empty(),
                default_account_id: current.clone(),
                migration_error: None,
                uncollected_login: None,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| map_codebuddy_account(account, current.as_deref()))
                    .collect(),
            })
        }
        // 「默认账号」在这里是 Step Code 当前登录的那个号
        AUTH_PROVIDER_STEPCODE_OAUTH => {
            let status = crate::commands::stepcode_account_manager()
                .status()
                .await
                .map_err(|e| e.to_string())?;
            let current = status.current_account_id;
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: !status.accounts.is_empty(),
                default_account_id: current.clone(),
                migration_error: None,
                uncollected_login: None,
                accounts: status
                    .accounts
                    .into_iter()
                    .map(|account| map_stepcode_account(account, current.as_deref()))
                    .collect(),
            })
        }
        AUTH_PROVIDER_CLAUDE_OFFICIAL => {
            let accounts = crate::commands::claude_account_manager().list().await;
            Ok(ManagedAuthStatus {
                provider: auth_provider.to_string(),
                authenticated: !accounts.is_empty(),
                default_account_id: None,
                migration_error: None,
                uncollected_login: None,
                accounts: accounts.into_iter().map(map_claude_account).collect(),
            })
        }
        _ => unreachable!(),
    }
}

/// 删账号，连同它在供应商页的卡。只删 CC Switch 里的副本，不替客户端登出。
pub(crate) async fn auth_remove_account_internal(
    app_state: &crate::store::AppState,
    auth_provider: &str,
    account_id: &str,
) -> Result<(), String> {
    if auth_provider == AUTH_PROVIDER_GROKBUILD_DESKTOP {
        let account_id = account_id.to_owned();
        return run_grokbuild_desktop(crate::web_grok::accounts(), move |manager| {
            manager.remove(&account_id)
        })
        .await;
    }
    let auth_provider = ensure_auth_provider(auth_provider)?;
    let app = app_for_auth_provider(auth_provider)
        .ok_or_else(|| format!("Unsupported auth provider: {auth_provider}"))?;
    let result = remove_account_and_cards(app_state, &app, account_id).await;
    // 失败时也通知：指针可能已经移走，或账号已删、只是卡没删掉
    emit_official_cards_updated(&app);
    result
}

/// 先把指着它的卡的当前供应商、路由移到本机登录卡，再删账号，最后删卡。整个过程拿着切换锁：
/// 已经预检过凭据的切换不会在删号后又把登录写回来，列表刷新也不会把卡建回来。
async fn remove_account_and_cards(
    state: &crate::store::AppState,
    app: &AppType,
    account_id: &str,
) -> Result<(), String> {
    let additive = app.spec().additive;
    // 换路由、退出路由要拿模式服务锁，顺序固定在切换锁之前
    let _service = if additive {
        None
    } else {
        Some(crate::mode::controller::lock_service().await)
    };
    let _guard = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    // 累加式的卡没有指针要移，管理器删的时候自己会查 ID
    if !additive
        && !crate::commands::collect_saved_accounts(state, app)
            .await
            .entries
            .iter()
            .any(|account| account.id == account_id)
    {
        return Err(AppError::localized(
            "auth.account.notFound",
            "这个账号不在这台电脑上",
            "This account isn't on this computer",
        )
        .to_string());
    }
    let cards = {
        let (state, app, account_id) = (state.clone(), app.clone(), account_id.to_string());
        tokio::task::spawn_blocking(move || {
            if app.spec().route_mode {
                crate::mode::controller::settle_locked(&state, &app)?;
            }
            prepare_account_card_removal(&state, &app, &account_id)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?
    };

    // Copilot / Codex / xAI 的方法都只要 `&self`，拿读锁：联网刷新不挡住代理和额度查询
    match app {
        AppType::Copilot => state
            .copilot_auth_state
            .read()
            .await
            .remove_account(account_id)
            .await
            .map_err(|e| e.to_string())?,
        AppType::Codex => state
            .codex_oauth_state
            .read()
            .await
            .remove_account(account_id)
            .await
            .map_err(|e| e.to_string())?,
        AppType::GrokBuild => state
            .xai_oauth_state
            .read()
            .await
            .remove_account(account_id)
            .await
            .map_err(|e| e.to_string())?,
        AppType::Agy => crate::commands::agy_account_manager()
            .remove(account_id)
            .await
            .map_err(|e| e.to_string())?,
        AppType::WorkBuddy => {
            let account_id = account_id.to_string();
            run_workbuddy(move |manager| manager.remove(&account_id)).await?;
        }
        AppType::Codebuddy => crate::commands::codebuddy_account_manager()
            .remove(account_id)
            .await
            .map_err(|e| e.to_string())?,
        // 只删 CC Switch 的副本，不替 Step Code 登出
        AppType::StepCode => crate::commands::stepcode_account_manager()
            .remove_account(account_id)
            .await
            .map_err(|e| e.to_string())?,
        // 删目录和钥匙串条目（不吊销、不登出）
        AppType::Claude => crate::commands::claude_account_manager()
            .remove(account_id)
            .await
            .map_err(|e| e.to_string())?,
        _ => unreachable!("official account app"),
    }
    state
        .db
        .delete_provider_rows(app, &cards)
        .map_err(|e| format!("账号已删除，但清理官方账号卡片失败: {e}"))?;
    if *app == AppType::Codex {
        // 绑着这个号的第三方 Codex 卡解绑
        state
            .db
            .unbind_codex_managed_accounts(&[account_id.to_string()])
            .map_err(|error| {
                format!("账号已删除，但 Codex 供应商解绑失败；请切换其他账号卡片或前往授权中心重新登录: {error}")
            })?;
    }
    Ok(())
}

pub(crate) async fn auth_set_default_account_internal(
    app_state: &Arc<crate::store::AppState>,
    auth_provider: &str,
    account_id: &str,
    copilot_state: &Arc<RwLock<crate::proxy::providers::copilot_auth::CopilotAuthManager>>,
    codex_state: &Arc<RwLock<crate::proxy::providers::codex_oauth_auth::CodexOAuthManager>>,
    xai_state: &Arc<RwLock<crate::proxy::providers::xai_oauth_auth::XaiOAuthManager>>,
) -> Result<(), String> {
    let auth_provider = ensure_auth_provider(auth_provider)?;
    match auth_provider {
        AUTH_PROVIDER_GITHUB_COPILOT => {
            let auth_manager = copilot_state.write().await;
            auth_manager
                .set_default_account(account_id)
                .await
                .map_err(|e| e.to_string())
        }
        AUTH_PROVIDER_CODEX_OAUTH => {
            let auth_manager = codex_state.read().await;
            auth_manager
                .set_default_account(account_id)
                .await
                .map_err(|e| e.to_string())
        }
        AUTH_PROVIDER_XAI_OAUTH => {
            let auth_manager = xai_state.write().await;
            auth_manager
                .set_default_account(account_id)
                .await
                .map_err(|e| e.to_string())
        }
        // 切 agy 的全局登录（写钥匙串），同时切到这个账号的官方卡（`agy_direct::switch_account`）
        AUTH_PROVIDER_AGY_OAUTH => {
            let state = app_state.clone();
            let accounts = crate::commands::agy_account_manager();
            let account_id = account_id.to_string();
            let changed = tokio::task::spawn_blocking(move || {
                if crate::services::provider::agy_direct::switch_account(
                    &state,
                    &accounts,
                    &account_id,
                )? {
                    return Ok(true);
                }
                // 登录已经换好：指针没对上只记日志，不报成切号失败
                Ok(
                    sync_agy_official_current_for_account(&state, &account_id, None)
                        .unwrap_or_else(|error| {
                            log::warn!("[AgyAccount] 切号后对齐当前卡失败: {error}");
                            false
                        }),
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e: AppError| e.to_string())?;
            if changed {
                emit_official_cards_updated(&AppType::Agy);
            }
            Ok(())
        }
        // 还原这个账号的那组凭据文件（要求 WorkBuddy 已退出）；另一版的账号会被拒绝
        AUTH_PROVIDER_WORKBUDDY_ACCOUNT => {
            let account_id = account_id.to_string();
            let edition = crate::workbuddy_config::current_edition();
            run_workbuddy(move |manager| manager.switch_to_in_edition(&account_id, edition)).await
        }
        // 切 Grok Build Desktop 登录快照（要求桌面端已手动关闭）
        AUTH_PROVIDER_GROKBUILD_DESKTOP => {
            crate::scope::require_enabled(&AppType::GrokBuild).map_err(|e| e.to_string())?;
            let account_id = account_id.to_owned();
            run_grokbuild_desktop(crate::web_grok::accounts(), move |manager| {
                manager.switch_to(&account_id)
            })
            .await
        }
        // 切 CodeBuddy 的全局登录（写凭据文件并清理站点缓存，运行中的 CLI 会自己换号；跨站切换要先退出它）
        AUTH_PROVIDER_CODEBUDDY_OAUTH => crate::commands::codebuddy_account_manager()
            .switch_to(account_id)
            .await
            .map_err(|e| e.to_string()),
        // 切 Step Code 的登录（auth.json 的 `step` 一项和 step-login.json），默认供应商和模型一起写
        AUTH_PROVIDER_STEPCODE_OAUTH => {
            let _guard = app_state
                .proxy_service
                .lock_switch_for_app(AppType::StepCode.as_str())
                .await;
            crate::commands::stepcode_account_manager()
                .switch_to(account_id)
                .await
                .map_err(|e| e.to_string())
        }
        AUTH_PROVIDER_CLAUDE_OFFICIAL => {
            let _ = account_id;
            Err("Claude accounts are used through the official provider card bound to them".into())
        }
        _ => unreachable!(),
    }
}

pub(crate) async fn auth_logout_internal(
    app_state: &crate::store::AppState,
    auth_provider: &str,
    copilot_state: &Arc<RwLock<crate::proxy::providers::copilot_auth::CopilotAuthManager>>,
    codex_state: &Arc<RwLock<crate::proxy::providers::codex_oauth_auth::CodexOAuthManager>>,
    xai_state: &Arc<RwLock<crate::proxy::providers::xai_oauth_auth::XaiOAuthManager>>,
) -> Result<(), String> {
    let auth_provider = ensure_auth_provider(auth_provider)?;
    match auth_provider {
        AUTH_PROVIDER_GITHUB_COPILOT => {
            let auth_manager = copilot_state.write().await;
            auth_manager.clear_auth().await.map_err(|e| e.to_string())
        }
        AUTH_PROVIDER_CODEX_OAUTH => {
            let _switch_guard = app_state
                .proxy_service
                .lock_switch_for_app(crate::app_config::AppType::Codex.as_str())
                .await;
            let auth_manager = codex_state.read().await;
            // 只解绑本机的账号：供应商行跨设备同步，绑着别的设备账号的行保持原样
            let removed: Vec<String> = auth_manager
                .list_accounts()
                .await
                .into_iter()
                .map(|account| account.id)
                .collect();
            auth_manager.clear_auth().await.map_err(|e| e.to_string())?;
            app_state
                .db
                .unbind_codex_managed_accounts(&removed)
                .map_err(|error| {
                    format!("托管账号已登出，但 Codex 供应商解绑失败；请切换其他账号卡片或前往授权中心重新登录: {error}")
                })?;
            Ok(())
        }
        AUTH_PROVIDER_XAI_OAUTH => {
            // 同移除账号：只要读锁，联网刷新时不挡住代理和额度查询
            let auth_manager = xai_state.read().await;
            auth_manager.clear_auth().await.map_err(|e| e.to_string())
        }
        AUTH_PROVIDER_AGY_OAUTH => crate::commands::agy_account_manager()
            .remove_all()
            .await
            .map(|_| ())
            .map_err(|e| e.to_string()),
        // WorkBuddy 账号只能逐个删除，没有「删除全部」
        AUTH_PROVIDER_WORKBUDDY_ACCOUNT => Err("WorkBuddy 账号请逐个删除".to_string()),
        AUTH_PROVIDER_GROKBUILD_DESKTOP => Err("Grok Build Desktop 账号请逐个删除".to_string()),
        // CodeBuddy 账号只能逐个删除，没有「删除全部」
        AUTH_PROVIDER_CODEBUDDY_OAUTH => Err("CodeBuddy 账号请逐个删除".to_string()),
        AUTH_PROVIDER_STEPCODE_OAUTH => Err("Step Code 账号请逐个删除".to_string()),
        AUTH_PROVIDER_CLAUDE_OFFICIAL => {
            crate::commands::claude_account_manager()
                .remove_all()
                .await
                .map_err(|e| e.to_string())?;
            crate::services::provider::claude_official::refresh_live_after_account_change(
                app_state,
                &crate::commands::claude_account_manager(),
            )
            .await
        }
        _ => unreachable!(),
    }
}
