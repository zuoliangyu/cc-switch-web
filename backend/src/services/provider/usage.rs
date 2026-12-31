//! Usage script execution
//!
//! Handles executing and formatting usage query results.

use crate::app_config::AppType;
use crate::error::AppError;
use crate::provider::{UsageData, UsageResult, UsageScript};
use crate::settings;
use crate::store::AppState;
use crate::usage_script;

/// 日志用的错误文本：HTTP 错误只留状态（正文是上游回显、截断过，没法可靠脱敏）；其余
/// 文本里的 URL 只留 origin（请求错误会带上完整地址，凭据可能在路径或查询参数里），
/// 再按已知凭据精确脱敏。
fn usage_error_for_log(
    text: &str,
    api_key: &str,
    access_token: Option<&str>,
    user_id: Option<&str>,
) -> String {
    // 从协议头一直吃到下一个空白：路径和查询里可能有括号、引号，提前截断会把后面的
    // 凭据漏出去。宁可把紧跟的标点一起吞掉，日志只剩 origin。
    static URL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)[a-z][a-z0-9+.-]*://\S+").expect("valid regex")
    });
    let text = match text.strip_prefix("HTTP ") {
        Some(rest) => {
            let status = rest.split(" : ").next().unwrap_or(rest);
            return format!("HTTP {status}（响应正文未记录）");
        }
        None => text,
    };
    let without_urls = URL_RE.replace_all(text, |caps: &regex::Captures<'_>| {
        crate::redact_url_origin_for_log(&caps[0])
    });
    let secrets: Vec<String> = [Some(api_key), access_token, user_id]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    crate::redact_known_secrets_strict(&without_urls, &secrets)
}

/// Execute usage script and format result (private helper method)
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_and_format_usage_result(
    script_code: &str,
    api_key: &str,
    base_url: &str,
    timeout: u64,
    access_token: Option<&str>,
    user_id: Option<&str>,
    template_type: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<UsageResult, AppError> {
    match usage_script::execute_usage_script_with_proxy(
        script_code,
        api_key,
        base_url,
        timeout,
        access_token,
        user_id,
        template_type,
        proxy_url,
    )
    .await
    {
        Ok(data) => {
            let format_error = |e: serde_json::Error| {
                log::warn!(
                    "[Usage] 用量脚本返回的数据格式错误 ({}): {}",
                    crate::redact_url_origin_for_log(base_url),
                    usage_error_for_log(&e.to_string(), api_key, access_token, user_id)
                );
                AppError::localized(
                    "usage_script.data_format_error",
                    format!("数据格式错误: {e}"),
                    format!("Data format error: {e}"),
                )
            };
            let usage_list: Vec<UsageData> = if data.is_array() {
                serde_json::from_value(data).map_err(format_error)?
            } else {
                let single: UsageData = serde_json::from_value(data).map_err(format_error)?;
                vec![single]
            };

            Ok(UsageResult {
                success: true,
                data: Some(usage_list),
                error: None,
            })
        }
        Err(err) => {
            // 失败原因前端已经显示，这里留一条日志方便事后排查（#7098）。只记 origin，
            // 错误文本按已知凭据脱敏。
            log::warn!(
                "[Usage] 用量脚本查询失败 ({}): {}",
                crate::redact_url_origin_for_log(base_url),
                usage_error_for_log(&err.to_string(), api_key, access_token, user_id)
            );

            let lang = settings::get_settings()
                .language
                .unwrap_or_else(|| "zh".to_string());

            let msg = match err {
                AppError::Localized { zh, en, .. } => {
                    if lang == "en" {
                        en
                    } else {
                        zh
                    }
                }
                other => other.to_string(),
            };

            Ok(UsageResult {
                success: false,
                data: None,
                error: Some(msg),
            })
        }
    }
}

/// Extract API key from provider configuration
fn extract_api_key_from_provider(provider: &crate::provider::Provider) -> Option<String> {
    if let Some(env) = provider.settings_config.get("env") {
        // Try multiple possible API key fields
        env.get("ANTHROPIC_AUTH_TOKEN")
            .or_else(|| env.get("ANTHROPIC_API_KEY"))
            .or_else(|| env.get("OPENROUTER_API_KEY"))
            .or_else(|| env.get("GOOGLE_API_KEY"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    } else {
        None
    }
}

/// Extract base URL from provider configuration
fn extract_base_url_from_provider(provider: &crate::provider::Provider) -> Option<String> {
    if let Some(env) = provider.settings_config.get("env") {
        // Try multiple possible base URL fields
        env.get("ANTHROPIC_BASE_URL")
            .or_else(|| env.get("GOOGLE_GEMINI_BASE_URL"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim_end_matches('/').to_string())
    } else {
        None
    }
}

/// Query provider usage (using saved script configuration)
pub async fn query_usage(
    state: &AppState,
    app_type: AppType,
    provider_id: &str,
) -> Result<UsageResult, AppError> {
    let (script_code, timeout, api_key, base_url, access_token, user_id, template_type, proxy_url) = {
        let providers = state.db.get_provider_rows(&app_type)?;
        let mut provider = providers.get(provider_id)?.cloned().ok_or_else(|| {
            AppError::localized(
                "provider.not_found",
                format!("供应商不存在: {provider_id}"),
                format!("Provider not found: {provider_id}"),
            )
        })?;
        // Qoder 的地址和 Key 以 settings.json 为准：在 Qoder 里改过之后，不等刷新列表也按新的查
        // （上游 b1236a1b `load_usage_provider`）。
        if matches!(app_type, AppType::Qoder) {
            if let Some(native) =
                crate::qoder_models::providers(crate::qoder_config::current_edition())?
                    .shift_remove(provider_id)
            {
                provider.settings_config = native;
            }
        }
        let provider = &provider;

        let usage_script = provider
            .meta
            .as_ref()
            .and_then(|m| m.usage_script.as_ref())
            .ok_or_else(|| {
                AppError::localized(
                    "provider.usage.script.missing",
                    "未配置用量查询脚本",
                    "Usage script is not configured",
                )
            })?;
        if !usage_script.enabled {
            return Err(AppError::localized(
                "provider.usage.disabled",
                "用量查询未启用",
                "Usage query is disabled",
            ));
        }

        // Get credentials: prioritize UsageScript values, fallback to provider config
        let api_key = usage_script
            .api_key
            .clone()
            .filter(|k| !k.is_empty())
            .or_else(|| extract_api_key_from_provider(provider))
            .unwrap_or_default();

        let base_url = usage_script
            .base_url
            .clone()
            .filter(|u| !u.is_empty())
            .or_else(|| extract_base_url_from_provider(provider))
            .unwrap_or_default();

        // Qoder 的卡片是 settings.json 里的一条（顶层 baseUrl / apiKey）；Key 可以写成 `${VAR}`
        // 引用环境变量，脚本里显式填的也按同样规则解析。
        let (api_key, base_url) = if matches!(app_type, AppType::Qoder) {
            let settings = &provider.settings_config;
            let field = |name: &str| {
                settings
                    .get(name)
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            let api_key = if api_key.is_empty() {
                field("apiKey")
            } else {
                api_key
            };
            let base_url = if base_url.is_empty() {
                field("baseUrl").trim_end_matches('/').to_string()
            } else {
                base_url
            };
            (crate::qoder_config::resolve_credential(&api_key), base_url)
        } else {
            (api_key, base_url)
        };

        (
            usage_script.code.clone(),
            usage_script.timeout.unwrap_or(10),
            api_key,
            base_url,
            usage_script.access_token.clone(),
            usage_script.user_id.clone(),
            usage_script.template_type.clone(),
            provider.effective_proxy_url(),
        )
    };

    execute_and_format_usage_result(
        &script_code,
        &api_key,
        &base_url,
        timeout,
        access_token.as_deref(),
        user_id.as_deref(),
        template_type.as_deref(),
        proxy_url.as_deref(),
    )
    .await
}

/// Test usage script (using temporary script content, not saved)
#[allow(clippy::too_many_arguments)]
pub async fn test_usage_script(
    state: &AppState,
    app_type: AppType,
    provider_id: &str,
    script_code: &str,
    timeout: u64,
    api_key: Option<&str>,
    base_url: Option<&str>,
    access_token: Option<&str>,
    user_id: Option<&str>,
    template_type: Option<&str>,
) -> Result<UsageResult, AppError> {
    // Use provided credential parameters directly for testing
    let proxy_url = state
        .db
        .get_provider_rows(&app_type)?
        .get(provider_id)?
        .and_then(|p| p.effective_proxy_url());
    execute_and_format_usage_result(
        script_code,
        api_key.unwrap_or(""),
        base_url.unwrap_or(""),
        timeout,
        access_token,
        user_id,
        template_type,
        proxy_url.as_deref(),
    )
    .await
}

/// Validate UsageScript configuration (boundary checks)
pub(crate) fn validate_usage_script(script: &UsageScript) -> Result<(), AppError> {
    // Validate auto query interval (0-1440 minutes, max 24 hours)
    if let Some(interval) = script.auto_query_interval {
        if interval > 1440 {
            return Err(AppError::localized(
                "usage_script.interval_too_large",
                format!("自动查询间隔不能超过 1440 分钟（24小时），当前值: {interval}"),
                format!(
                    "Auto query interval cannot exceed 1440 minutes (24 hours), current: {interval}"
                ),
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod usage_log_tests {
    use super::usage_error_for_log;

    #[test]
    fn usage_error_log_drops_url_path_query_and_known_secrets() {
        let text = "error sending request for url (https://relay.example/sk-path-secret/v1/usage?token=q-secret): connection refused; key sk-live-123";
        let logged = usage_error_for_log(text, "sk-live-123", None, None);
        assert!(!logged.contains("sk-path-secret"), "{logged}");
        assert!(!logged.contains("q-secret"), "{logged}");
        assert!(!logged.contains("sk-live-123"), "{logged}");
        assert!(logged.contains("https://relay.example"), "{logged}");
        assert!(logged.contains("connection refused"), "{logged}");

        let with_parens = "error sending request for url (https://relay.example/v1/usage?label=(default)&token=q-secret)";
        let logged = usage_error_for_log(with_parens, "unrelated-key", None, None);
        assert!(!logged.contains("q-secret"), "{logged}");
        assert!(logged.contains("https://relay.example"), "{logged}");

        let cjk = "请求https://relay.example/path-secret/usage?token=query-secret失败";
        let logged = usage_error_for_log(cjk, "unrelated-key", None, None);
        assert!(!logged.contains("path-secret"), "{logged}");
        assert!(!logged.contains("query-secret"), "{logged}");

        let http = "HTTP 401 Unauthorized : {\"error\":\"bad key sk-live-1234567890abc";
        let logged = usage_error_for_log(http, "sk-live-1234567890abcdef", None, None);
        assert_eq!(logged, "HTTP 401 Unauthorized（响应正文未记录）");
    }
}
