use crate::app_config::AppType;
use crate::error::AppError;
use crate::provider::Provider;
use crate::services::provider::{ProviderService, SwitchResult};
use crate::services::speedtest::{EndpointLatency, SpeedtestService};
use crate::store::AppState;
use indexmap::IndexMap;
use std::str::FromStr;
use std::sync::Arc;
use tokio::sync::RwLock;

// 常量定义
const TEMPLATE_TYPE_GITHUB_COPILOT: &str = "github_copilot";
const TEMPLATE_TYPE_TOKEN_PLAN: &str = "token_plan";
const TEMPLATE_TYPE_BALANCE: &str = "balance";
const COPILOT_UNIT_PREMIUM: &str = "requests";

/// 供应商页的列表。官方账号先补缺的卡，再隐藏账号不在这台电脑上的卡（上游 e34b91cf）。
pub(crate) async fn get_providers_internal(
    state: &AppState,
    app: String,
) -> Result<IndexMap<String, Provider>, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    let has_account_cards =
        crate::services::provider::official_account_cards::auth_provider_for_app(&app_type)
            .is_some();
    if !has_account_cards {
        return ProviderService::list(state, app_type).map_err(|e| e.to_string());
    }
    let (accounts, changed) = crate::commands::sync_saved_accounts(state, &app_type, false).await;
    // 列表里就是新的：只告诉托盘，不发页面事件，免得页面收到后又来取一次
    #[cfg(any(windows, target_os = "macos"))]
    if changed > 0 {
        crate::tray::notify_changed();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = changed;
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        let mut providers = ProviderService::list(&state, app_type.clone())?;
        let in_use = card_in_use(&state, &app_type);
        crate::services::provider::official_account_cards::retain_local_accounts(
            &mut providers,
            &app_type,
            in_use.as_deref(),
            |id| accounts.may_be_local(id),
        );
        Ok(providers)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e: AppError| e.to_string())
}

/// 正在用的那张卡，隐藏时要留下它。累加式应用没有唯一「在用的那家」；读不出来时按没有处理。
pub(crate) fn card_in_use(state: &AppState, app: &AppType) -> Option<String> {
    if app.spec().additive {
        return None;
    }
    crate::mode::current::provider_for(&state.db, app, crate::mode::current::Purpose::InUse)
        .unwrap_or_else(|error| {
            log::warn!("读取 {app} 正在用的供应商失败: {error}");
            None
        })
}

/// 库里读不出来的供应商（只给界面展示、删除；上游 fca6b1bb 的 `get_unreadable_providers`）。
pub(crate) fn get_unreadable_providers_internal(
    state: &AppState,
    app: String,
) -> Result<Vec<crate::database::UnreadableEntry>, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::list_unreadable(state, app_type).map_err(|e| e.to_string())
}

pub(crate) fn get_current_provider_internal(
    state: &AppState,
    app: String,
) -> Result<String, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::current(state, app_type).map_err(|e| e.to_string())
}

pub(crate) fn add_provider_internal(
    state: &AppState,
    app: String,
    provider: Provider,
    add_to_live: Option<bool>,
) -> Result<bool, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    let grok_id = (app_type == AppType::GrokBuild).then(|| provider.id.clone());
    let added = ProviderService::add(state, app_type, provider, add_to_live.unwrap_or(true))
        .map_err(|e| e.to_string())?;
    if let Some(id) = grok_id {
        crate::web_grok::after_switch(state, &id);
    }
    Ok(added)
}

/// 只保存供应商行、不切换（深链接导入时关掉「导入后立即切换」）
pub(crate) fn add_provider_without_switching_internal(
    state: &AppState,
    app: String,
    provider: Provider,
) -> Result<bool, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::add_without_switching(state, app_type, provider).map_err(|e| e.to_string())
}

pub(crate) fn update_provider_internal(
    state: &AppState,
    app: String,
    original_id: Option<String>,
    provider: Provider,
) -> Result<bool, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    let grok_change = (app_type == AppType::GrokBuild).then(|| {
        (
            crate::web_grok::card(state, original_id.as_deref().unwrap_or(&provider.id)),
            provider.id.clone(),
        )
    });
    let updated = ProviderService::update(state, app_type, original_id.as_deref(), provider)
        .map_err(|e| e.to_string())?;
    if let Some((previous, next)) = grok_change {
        crate::web_grok::after_edit(state, previous, Some(&next));
    }
    Ok(updated)
}

pub(crate) fn delete_provider_internal(
    state: &AppState,
    app: String,
    id: String,
) -> Result<bool, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    let previous = (app_type == AppType::GrokBuild).then(|| crate::web_grok::card(state, &id));
    ProviderService::delete(state, app_type, &id).map_err(|e| e.to_string())?;
    if let Some(previous) = previous {
        crate::web_grok::after_edit(state, previous, None);
    }
    Ok(true)
}

pub(crate) fn remove_provider_from_live_config_internal(
    state: &AppState,
    app: String,
    id: String,
) -> Result<bool, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::remove_from_live_config(state, app_type, &id)
        .map(|_| true)
        .map_err(|e| e.to_string())
}

fn switch_provider_internal(
    state: &AppState,
    app_type: AppType,
    id: &str,
) -> Result<SwitchResult, AppError> {
    // Codex：切换前后各看一次新会话落在哪组，跨组时提示（另一组的旧会话不会跟着切换）。
    let codex_bucket_before = matches!(app_type, AppType::Codex)
        .then(crate::codex_history_migration::codex_live_history_bucket)
        .flatten();
    let mut result = ProviderService::switch(state, app_type.clone(), id)?;
    if app_type == AppType::GrokBuild {
        crate::web_grok::after_switch(state, id);
    }
    if matches!(app_type, AppType::Codex) {
        result.codex_history_split = crate::codex_history_migration::codex_history_split_hint(
            codex_bucket_before.as_deref(),
        );
    }
    Ok(result)
}

pub(crate) fn switch_provider_by_name_internal(
    state: &AppState,
    app: String,
    id: String,
) -> Result<SwitchResult, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    // Antigravity 官方卡绑了授权中心账号时先换 agy 的登录（上游 37ddb153 的命令层）。
    if app_type == AppType::Agy {
        return crate::services::provider::agy_direct::switch_with_login(
            state,
            &crate::commands::agy_account_manager(),
            &id,
        )
        .map_err(|e| e.to_string());
    }
    switch_provider_internal(state, app_type, &id).map_err(|e| e.to_string())
}

fn import_default_config_internal(state: &AppState, app_type: AppType) -> Result<bool, AppError> {
    if matches!(app_type, AppType::Hermes) {
        return crate::services::provider::import_hermes_providers_from_live(state)
            .map(|count| count > 0);
    }

    if matches!(app_type, AppType::GrokBuild) {
        if let Ok(settings) = crate::grok_config::read_grok_live_settings() {
            let config = settings
                .get("config")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if crate::grok_config::is_official_live_config(config) {
                ensure_grokbuild_official_provider(state)?;
                state
                    .db
                    .set_current_provider(&app_type, crate::grok_config::OFFICIAL_PROVIDER_ID)?;
                crate::settings::set_current_provider(
                    &app_type,
                    Some(crate::grok_config::OFFICIAL_PROVIDER_ID),
                )?;
                return Ok(true);
            }
        }
    }

    let import_result = ProviderService::import_default_config(state, app_type.clone());
    if matches!(app_type, AppType::GrokBuild) {
        if let Err(error) = ensure_grokbuild_official_provider(state) {
            log::warn!("补充 Grok Official 供应商失败: {error}");
        }
    }
    let imported = import_result?;

    if imported {
        // Extract common config snippet (mirrors old startup logic in lib.rs)
        if state.db.should_auto_extract_config_snippet(&app_type)? {
            match ProviderService::extract_common_config_snippet(state, app_type.clone()) {
                Ok(snippet) if !snippet.is_empty() && snippet != "{}" => {
                    let _ = state.db.set_config_snippet(&app_type, Some(snippet));
                    let _ = state.db.set_config_snippet_cleared(&app_type, false);
                }
                _ => {}
            }
        }

        ProviderService::migrate_legacy_common_config_usage_if_needed(state, app_type.clone())?;
    }

    Ok(imported)
}

fn ensure_grokbuild_official_provider(state: &AppState) -> Result<bool, AppError> {
    if state
        .db
        .get_provider_by_id(
            crate::grok_config::OFFICIAL_PROVIDER_ID,
            &AppType::GrokBuild,
        )?
        .is_some()
    {
        return Ok(false);
    }

    let mut provider = Provider::with_id(
        crate::grok_config::OFFICIAL_PROVIDER_ID.to_string(),
        "Grok Official".to_string(),
        serde_json::json!({ "config": "" }),
        Some("https://grok.com".to_string()),
    );
    provider.category = Some("official".to_string());
    provider.icon = Some("grok".to_string());
    state.db.save_provider(&AppType::GrokBuild, &provider)?;
    Ok(true)
}

pub(crate) fn import_default_config_for_app_internal(
    state: &AppState,
    app_type: AppType,
) -> Result<bool, AppError> {
    import_default_config_internal(state, app_type)
}

pub(crate) async fn query_provider_usage_internal(
    state: &AppState,
    copilot_state: &Arc<RwLock<crate::proxy::providers::copilot_auth::CopilotAuthManager>>,
    app_type: AppType,
    provider_id: &str,
) -> Result<crate::provider::UsageResult, AppError> {
    let (
        is_copilot_template,
        copilot_account_id,
        template_type,
        provider_proxy,
        admin_key,
        usage_credentials,
    ) = {
        // 只读这一家：别的行读不出来不影响；这一行本身读不出来就点名报错（上游 fca6b1bb）。
        let providers = state.db.get_provider_rows(&app_type)?;
        let provider = providers.get(provider_id)?;
        // 新建的 Copilot 反代卡不存用量配置（入口已隐藏），按卡认（上游 #10106）。
        let copilot_proxy =
            app_type != AppType::Copilot && provider.is_some_and(|p| p.is_github_copilot());
        let is_copilot = copilot_proxy
            || provider
                .and_then(|p| p.meta.as_ref())
                .and_then(|m| m.usage_script.as_ref())
                .and_then(|s| s.template_type.as_ref())
                .map(|t| t == TEMPLATE_TYPE_GITHUB_COPILOT)
                .unwrap_or(false);
        let template_type = provider
            .and_then(|p| p.meta.as_ref())
            .and_then(|m| m.usage_script.as_ref())
            .and_then(|s| s.template_type.clone())
            .unwrap_or_default();
        let account_id = provider
            .and_then(|p| p.meta.as_ref())
            .and_then(|m| m.managed_account_id_for(TEMPLATE_TYPE_GITHUB_COPILOT));
        let admin_key = provider
            .and_then(|p| p.meta.as_ref())
            .and_then(|m| m.usage_script.as_ref())
            .and_then(|script| script.access_token.clone());
        // Token Plan 按 app 解析凭据（上游 cc-switch 270a4ff3：OpenCode Go 预设遍布
        // claude/claude-desktop/codex/opencode/pi，不能只读 Claude env）。
        let usage_credentials = provider
            .map(|p| p.resolve_usage_credentials(&app_type))
            .unwrap_or_default();

        (
            is_copilot,
            account_id,
            template_type,
            provider.and_then(Provider::effective_proxy_url),
            admin_key,
            usage_credentials,
        )
    };

    if is_copilot_template {
        // 使用 Copilot 专用 API
        let auth_manager = copilot_state.read().await;
        let usage = match copilot_account_id.as_deref() {
            Some(account_id) => auth_manager
                .fetch_usage_for_account(account_id)
                .await
                .map_err(|e| AppError::Message(format!("Failed to fetch Copilot usage: {e}")))?,
            None => auth_manager
                .fetch_usage()
                .await
                .map_err(|e| AppError::Message(format!("Failed to fetch Copilot usage: {e}")))?,
        };
        let premium = &usage.quota_snapshots.premium_interactions;
        let used = premium.entitlement - premium.remaining;

        return Ok(crate::provider::UsageResult {
            success: true,
            data: Some(vec![crate::provider::UsageData {
                pace_window: Default::default(),
                remaining_kind: None,
                plan_name: Some(usage.copilot_plan),
                remaining: Some(premium.remaining as f64),
                total: Some(premium.entitlement as f64),
                used: Some(used as f64),
                unit: Some(COPILOT_UNIT_PREMIUM.to_string()),
                is_valid: Some(true),
                invalid_message: None,
                extra: Some(format!("Reset: {}", usage.quota_reset_date)),
            }]),
            error: None,
        });
    }

    use crate::proxy::http_client::scope_provider_proxy;
    let proxy_url = provider_proxy.as_deref();
    if template_type == TEMPLATE_TYPE_TOKEN_PLAN {
        let (base_url, api_key) = &usage_credentials;

        let outcome = scope_provider_proxy(
            base_url,
            proxy_url,
            crate::services::coding_plan::query_coding_plan(base_url, api_key),
        )
        .await
        .map_err(|e| AppError::Message(format!("Failed to query coding plan: {e}")))?;

        // 智谱按量账户没有 Coding Plan：有套餐显示套餐，没有就显示账户余额（#8465），
        // 不再显示「查询失败」让人以为供应商坏了。卡片按余额样式显示这条结果。
        let quota = match outcome {
            crate::services::coding_plan::CodingPlanOutcome::Quota(quota) => quota,
            crate::services::coding_plan::CodingPlanOutcome::ZhipuNoPlan(_) => {
                return scope_provider_proxy(base_url, proxy_url, async {
                    Ok(crate::services::balance::query_zhipu_balance(base_url, api_key).await)
                })
                .await
                .map_err(AppError::Message);
            }
            crate::services::coding_plan::CodingPlanOutcome::MiniMaxPayg(_) => {
                return scope_provider_proxy(
                    base_url,
                    proxy_url,
                    crate::services::balance::query_minimax_balance(base_url, admin_key.as_deref()),
                )
                .await
                .map_err(AppError::Message);
            }
        };

        if !quota.success {
            return Ok(crate::provider::UsageResult {
                success: false,
                data: None,
                error: quota.error,
            });
        }

        let data: Vec<crate::provider::UsageData> = quota
            .tiers
            .iter()
            .map(|tier| crate::provider::UsageData {
                pace_window: tier.pace_window,
                remaining_kind: None,
                plan_name: Some(tier.name.clone()),
                remaining: Some(100.0 - tier.utilization),
                total: Some(100.0),
                used: Some(tier.utilization),
                unit: Some("%".to_string()),
                is_valid: Some(true),
                invalid_message: None,
                extra: tier.resets_at.clone(),
            })
            .collect();

        return Ok(crate::provider::UsageResult {
            success: true,
            data: if data.is_empty() { None } else { Some(data) },
            error: None,
        });
    }

    if template_type == TEMPLATE_TYPE_BALANCE {
        let (base_url, api_key) = &usage_credentials;
        return scope_provider_proxy(base_url, proxy_url, async {
            if crate::services::balance::is_minimax(base_url) {
                crate::services::balance::query_minimax_balance(base_url, admin_key.as_deref())
                    .await
            } else {
                crate::services::balance::get_balance(base_url, api_key).await
            }
        })
        .await
        .map_err(|e| AppError::Message(format!("Failed to query balance: {e}")));
    }

    ProviderService::query_usage(state, app_type, provider_id).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn test_usage_script_internal(
    state: &AppState,
    app_type: AppType,
    provider_id: &str,
    script_code: &str,
    timeout: Option<u64>,
    api_key: Option<&str>,
    base_url: Option<&str>,
    access_token: Option<&str>,
    user_id: Option<&str>,
    template_type: Option<&str>,
) -> Result<crate::provider::UsageResult, AppError> {
    ProviderService::test_usage_script(
        state,
        app_type,
        provider_id,
        script_code,
        timeout.unwrap_or(10),
        api_key,
        base_url,
        access_token,
        user_id,
        template_type,
    )
    .await
}

pub(crate) fn read_live_provider_settings_internal(
    app: String,
) -> Result<serde_json::Value, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::read_live_settings(app_type).map_err(|e| e.to_string())
}

pub(crate) async fn test_api_endpoints_internal(
    urls: Vec<String>,
    timeout_secs: Option<u64>,
    proxy_url: Option<String>,
) -> Result<Vec<EndpointLatency>, String> {
    SpeedtestService::test_endpoints(urls, timeout_secs, proxy_url.as_deref())
        .await
        .map_err(|e| e.to_string())
}

pub(crate) fn get_custom_endpoints_internal(
    state: &AppState,
    app: String,
    provider_id: String,
) -> Result<Vec<crate::settings::CustomEndpoint>, String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::get_custom_endpoints(state, app_type, &provider_id).map_err(|e| e.to_string())
}

pub(crate) fn add_custom_endpoint_internal(
    state: &AppState,
    app: String,
    provider_id: String,
    url: String,
) -> Result<(), String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::add_custom_endpoint(state, app_type, &provider_id, url)
        .map_err(|e| e.to_string())
}

pub(crate) fn remove_custom_endpoint_internal(
    state: &AppState,
    app: String,
    provider_id: String,
    url: String,
) -> Result<(), String> {
    let app_type = AppType::from_str(&app).map_err(|e| e.to_string())?;
    ProviderService::remove_custom_endpoint(state, app_type, &provider_id, url)
        .map_err(|e| e.to_string())
}

use crate::provider::UniversalProvider;
use std::collections::HashMap;

pub(crate) fn get_universal_providers_internal(
    state: &AppState,
) -> Result<HashMap<String, UniversalProvider>, String> {
    ProviderService::list_universal(state).map_err(|e| e.to_string())
}

pub(crate) fn upsert_universal_provider_internal(
    state: &AppState,
    provider: UniversalProvider,
) -> Result<bool, String> {
    ProviderService::upsert_universal(state, provider).map_err(|e| e.to_string())
}

pub(crate) fn delete_universal_provider_internal(
    state: &AppState,
    id: String,
) -> Result<bool, String> {
    ProviderService::delete_universal(state, &id).map_err(|e| e.to_string())
}

pub(crate) fn sync_universal_provider_internal(
    state: &AppState,
    id: String,
) -> Result<bool, String> {
    ProviderService::sync_universal_to_apps(state, &id).map_err(|e| e.to_string())
}

pub(crate) fn import_opencode_providers_from_live_internal(
    state: &AppState,
) -> Result<usize, crate::error::AppError> {
    crate::services::provider::import_opencode_providers_from_live(state)
}

// ============================================================================
// Claude Desktop 3P 命令（C-Phase3）
// ============================================================================

/// 获取 Claude Desktop 3P 状态（漂移信号：stale models / missing routes /
/// proxy stopped / base url mismatch / missing token）。
pub(crate) async fn get_claude_desktop_status_internal(
    state: &AppState,
) -> Result<crate::claude_desktop_config::ClaudeDesktopStatus, String> {
    let proxy_running = state.proxy_service.is_running().await;
    crate::claude_desktop_config::get_status(state.db.as_ref(), proxy_running)
        .map_err(|e| e.to_string())
}

/// 获取 Claude Desktop proxy 模式的默认模型路由（唯一来源）。
pub(crate) fn get_claude_desktop_default_routes_internal(
) -> Vec<crate::claude_desktop_config::ClaudeDesktopDefaultRoute> {
    crate::claude_desktop_config::default_proxy_routes()
}

// ============================================================================
// OpenClaw 专属命令 → 已迁移至 commands/openclaw.rs
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use serial_test::serial;
    use std::sync::Arc;

    struct TestHome {
        previous: Option<std::ffi::OsString>,
        _dir: tempfile::TempDir,
    }

    impl TestHome {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("temp home");
            let previous = std::env::var_os("CC_SWITCH_TEST_HOME");
            std::env::set_var("CC_SWITCH_TEST_HOME", dir.path());
            crate::settings::reload_settings().expect("reload test settings");
            Self {
                previous,
                _dir: dir,
            }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
            crate::settings::reload_settings().expect("restore settings");
        }
    }

    #[test]
    #[serial]
    fn manual_import_maps_official_grok_live_to_official_provider() {
        let _home = TestHome::new();
        crate::grok_config::write_grok_live_settings(&serde_json::json!({
            "config": "[mcp_servers.echo]\ncommand = \"echo\"\n"
        }))
        .expect("write official live config");
        let db = Arc::new(crate::database::Database::memory().expect("database"));
        let state = AppState::new(db.clone());

        assert!(import_default_config_for_app_internal(&state, AppType::GrokBuild).unwrap());
        let provider = db
            .get_provider_by_id(
                crate::grok_config::OFFICIAL_PROVIDER_ID,
                &AppType::GrokBuild,
            )
            .unwrap()
            .expect("official provider");
        assert_eq!(provider.category.as_deref(), Some("official"));
        assert_eq!(
            crate::settings::get_current_provider(&AppType::GrokBuild).as_deref(),
            Some(crate::grok_config::OFFICIAL_PROVIDER_ID)
        );
    }
}
