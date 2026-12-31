use crate::services::subscription::SubscriptionQuota;

/// `force` / `max_age_secs` 只对 agy 有意义（见 `agy_account_quota_internal`），别的工具忽略。
pub(crate) async fn get_subscription_quota_internal(
    tool: String,
    xai: Option<
        &std::sync::Arc<
            tokio::sync::RwLock<crate::proxy::providers::xai_oauth_auth::XaiOAuthManager>,
        >,
    >,
    force: bool,
    max_age_secs: Option<u64>,
) -> Result<SubscriptionQuota, String> {
    // Antigravity 官方登录：只问 agy 自己的 `/usage`，短时间内重复的查询共用一次 agy 运行
    if tool == "agy" {
        return crate::commands::agy_quota(
            &crate::commands::agy_account_manager(),
            None,
            crate::commands::effective_interactive_reuse(max_age_secs),
            force,
        )
        .await;
    }
    // Grok Build：Grok CLI 凭据查不到时用授权中心里同一个 xAI 账号兜底（上游 77592e14）
    if tool == "grokbuild" {
        return crate::commands::xai_oauth::query_grokbuild_quota_with_managed_fallback(xai).await;
    }
    crate::services::subscription::get_subscription_quota(&tool).await
}

pub(crate) async fn get_coding_plan_quota_internal(
    base_url: String,
    api_key: String,
    proxy_url: Option<String>,
) -> Result<SubscriptionQuota, String> {
    crate::proxy::http_client::scope_provider_proxy(
        &base_url,
        proxy_url.as_deref(),
        crate::services::coding_plan::get_coding_plan_quota(&base_url, &api_key),
    )
    .await
}

pub(crate) async fn get_balance_internal(
    base_url: String,
    api_key: String,
    proxy_url: Option<String>,
) -> Result<crate::provider::UsageResult, String> {
    crate::proxy::http_client::scope_provider_proxy(
        &base_url,
        proxy_url.as_deref(),
        crate::services::balance::get_balance(&base_url, &api_key),
    )
    .await
}
