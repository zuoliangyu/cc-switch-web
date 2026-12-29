//! Step Code 官方 Step Plan 账号的状态与专用操作（登录、列号、删号走授权中心的通用 `auth_*`
//! 接口，provider id `stepcode_oauth`）。
//!
//! Web 版不经 Tauri State：管理器是进程级单例（[`stepcode_account_manager`]）。账号表和
//! Step Code 的登录文件都在服务端这台机器上，授权页由用户自己的浏览器打开。

use std::sync::{Arc, LazyLock};

use crate::app_config::AppType;
use crate::commands::auth::{map_stepcode_account, ManagedAuthAccount};
use crate::error::AppError;
use crate::services::stepcode_account::{StepCodeAccountManager, StepCodeLiveSummary};
use crate::services::subscription::SubscriptionQuota;
use crate::store::AppState;

static STEPCODE_ACCOUNT_MANAGER: LazyLock<Arc<StepCodeAccountManager>> = LazyLock::new(|| {
    Arc::new(StepCodeAccountManager::new(
        crate::config::get_app_config_dir(),
    ))
});

pub(crate) fn stepcode_account_manager() -> Arc<StepCodeAccountManager> {
    STEPCODE_ACCOUNT_MANAGER.clone()
}

/// Step Code 现在登着谁：没登录 / 已收录 / 未收录 / 开放平台 Key / 认不出。
pub(crate) async fn stepcode_account_live_internal() -> Result<StepCodeLiveSummary, String> {
    stepcode_account_manager()
        .live_summary()
        .await
        .map_err(|e| e.to_string())
}

/// 收录 Step Code 当前登录的账号（已收录就更新副本）。
pub(crate) async fn stepcode_account_import_current_internal() -> Result<ManagedAuthAccount, String>
{
    let account = stepcode_account_manager()
        .import_current()
        .await
        .map_err(|e| e.to_string())?;
    let current = Some(account.id.clone());
    Ok(map_stepcode_account(account, current.as_deref()))
}

fn official_card_account_id(provider: &crate::provider::Provider) -> Result<String, AppError> {
    if !crate::stepcode_config::is_official_provider(provider) {
        return Err(AppError::localized(
            "stepcode.official.not_official",
            "这张卡不是 Step Code 官方登录卡",
            "This card is not a Step Code official sign-in card",
        ));
    }
    crate::stepcode_config::official_account_id(provider).ok_or_else(|| {
        AppError::localized(
            "stepcode.official.unbound",
            "这张卡未绑定 Step Plan 账号，请在授权中心管理账号",
            "Manage Step Plan accounts in the Authorization Center to sign in.",
        )
    })
}

/// 官方登录卡的「设为默认」：把 Step Code 的登录换成卡片绑定的账号，并把默认供应商和模型
/// 一起指过去。返回切到的账号 ID。
pub(crate) async fn stepcode_account_switch_provider_internal(
    app_state: &AppState,
    provider_id: &str,
) -> Result<String, String> {
    crate::scope::require_enabled(&AppType::StepCode).map_err(|e| e.to_string())?;
    let _guard = app_state
        .proxy_service
        .lock_switch_for_app(AppType::StepCode.as_str())
        .await;
    let provider = app_state
        .db
        .get_provider_by_id(provider_id, &AppType::StepCode)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("供应商 {provider_id} 不存在"))?;
    let account_id = official_card_account_id(&provider).map_err(|e| e.to_string())?;
    stepcode_account_manager()
        .switch_to(&account_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(account_id)
}

/// 账号的 Step Plan 额度，不用先切过去。5 分钟内重复查询走缓存，`force` 为 true 时跳过。
pub(crate) async fn stepcode_account_quota_internal(
    account_id: &str,
    force: bool,
) -> Result<SubscriptionQuota, String> {
    stepcode_account_manager()
        .quota(account_id, force)
        .await
        .map_err(|e| e.to_string())
}
