use crate::proxy::providers::xai_oauth_auth::{XaiOAuthError, XaiOAuthManager};
use crate::services::subscription::{CredentialStatus, SubscriptionQuota};
use std::sync::Arc;
use tokio::sync::RwLock;

pub(crate) async fn get_xai_oauth_quota_internal(
    account_id: Option<String>,
    state: &Arc<RwLock<XaiOAuthManager>>,
) -> Result<SubscriptionQuota, String> {
    let manager = state.read().await;
    let account_id = match account_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        Some(id) => id.to_string(),
        None => match manager.default_account_id().await {
            Some(id) => id,
            None => return Ok(SubscriptionQuota::not_found("xai_oauth")),
        },
    };
    let token = match manager.get_valid_token_for_account(&account_id).await {
        Ok(token) => token,
        // 网络 / 刷新端点暂时失败不代表登录失效：以 Err 传播，前端 retry 并保留
        // 上次成功值；只有确定的凭据问题才标成过期。
        Err(error) if is_transient_token_error(&error) => {
            return Err(format!("xAI OAuth token unavailable: {error}"));
        }
        Err(error) => {
            return Ok(SubscriptionQuota::error(
                "xai_oauth",
                CredentialStatus::Expired,
                format!("xAI OAuth token unavailable: {error}"),
            ));
        }
    };

    // 套餐（SuperGrok / Heavy）另问 Grok CLI 的设置接口，和额度并行；问不到只是不显示。
    // 上游托盘轮询不问套餐（`with_plan = false`），Web 只有前端调用，总是问。
    crate::services::subscription_grok::query_grok_quota_with_plan(
        &token,
        "xai_oauth",
        "Please re-login via cc-switch.",
        true,
    )
    .await
}

fn is_transient_token_error(error: &XaiOAuthError) -> bool {
    error.is_transient()
}

/// Grok Build 官方卡的订阅额度：先读 Grok CLI 凭据，查不到时用授权中心的同一账号兜底
///
/// Grok CLI 只在自己运行时刷新 ~/.grok/auth.json 的访问令牌（约 6 小时过期），
/// 几天不用 Grok 卡片就会一直「令牌待刷新」。授权中心的 xAI 账号与 Grok CLI 是
/// 同一个 OAuth client，令牌由 CC Switch 自己刷新；只要账号 id 与 Grok CLI 登录的
/// `user_id` 一致，查到的就是同一份订阅额度。不切换 Grok CLI 登录的账号；只有兜底刷新
/// 轮换了两边共用的 refresh token 时，才把新令牌写回 `auth.json`，让 Grok CLI 保持登录。
/// 瞬时失败（`Err`）不兜底，保持前端 retry + 保留上次成功值的语义（上游 77592e14）。
pub(crate) async fn query_grokbuild_quota_with_managed_fallback(
    state: Option<&Arc<RwLock<XaiOAuthManager>>>,
) -> Result<SubscriptionQuota, String> {
    let primary =
        crate::services::subscription_grok::get_grok_subscription_quota_with_plan(true).await?;
    if primary.success {
        return Ok(primary);
    }
    let (Some(state), Some(live)) = (state, crate::grok_auth::read_live_login_from_disk()) else {
        return Ok(primary);
    };
    let managed = get_xai_oauth_quota_internal(Some(live.user_id), state).await;
    pick_grokbuild_quota(primary, managed)
}

/// 兜底查询的取舍：授权中心查到了就用它；没有这个号或要重新登录（`Ok` 但不成功）时回到
/// Grok CLI 凭据的结果；兜底时网络 / 刷新端点暂时失败（`Err`）照样往上传，前端 retry
/// 并保留上次成功值，不用 Grok CLI 那份「令牌过期」盖掉。
fn pick_grokbuild_quota(
    primary: SubscriptionQuota,
    managed: Result<SubscriptionQuota, String>,
) -> Result<SubscriptionQuota, String> {
    match managed? {
        mut quota if quota.success => {
            quota.tool = "grokbuild".to_string();
            Ok(quota)
        }
        _ => Ok(primary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn grokbuild_fallback_propagates_transient_errors_and_keeps_cli_result_otherwise() {
        let primary = || {
            SubscriptionQuota::error(
                "grokbuild",
                CredentialStatus::Expired,
                "cli token expired".to_string(),
            )
        };

        let err = pick_grokbuild_quota(
            primary(),
            Err("xAI OAuth token unavailable: timeout".into()),
        )
        .expect_err("transient managed failure must propagate");
        assert!(err.contains("timeout"));

        let kept = pick_grokbuild_quota(
            primary(),
            Ok(SubscriptionQuota::error(
                "xai_oauth",
                CredentialStatus::Expired,
                "reauth".to_string(),
            )),
        )
        .unwrap();
        assert_eq!(kept.tool, "grokbuild");
        assert_eq!(kept.error.as_deref(), Some("cli token expired"));

        let mut managed = SubscriptionQuota::not_found("xai_oauth");
        managed.success = true;
        managed.plan_name = Some("SuperGrok Heavy".to_string());
        let used = pick_grokbuild_quota(primary(), Ok(managed)).unwrap();
        assert!(used.success);
        assert_eq!(used.tool, "grokbuild");
        assert_eq!(used.plan_name.as_deref(), Some("SuperGrok Heavy"));
    }

    async fn serve_single_http_response(
        status_line: &'static str,
        content_type: &'static str,
        body: &'static str,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local listener");
        let addr = listener.local_addr().expect("local addr");
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                let response = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        format!("http://{addr}/oauth2/token")
    }

    #[test]
    fn transient_token_errors_are_classified_separately_from_auth_failures() {
        assert!(is_transient_token_error(&XaiOAuthError::NetworkError(
            "timeout".to_string()
        )));
        assert!(is_transient_token_error(&XaiOAuthError::TokenFetchFailed(
            "HTTP 503 Service Unavailable".to_string()
        )));
        assert!(is_transient_token_error(&XaiOAuthError::ParseError(
            "OAuth 响应不是有效 JSON".to_string()
        )));
        assert!(is_transient_token_error(&XaiOAuthError::IoError(
            "disk full".to_string()
        )));

        assert!(!is_transient_token_error(
            &XaiOAuthError::RefreshTokenInvalid
        ));
        assert!(!is_transient_token_error(&XaiOAuthError::ReauthRequired(
            "acct-1".to_string()
        )));
        assert!(!is_transient_token_error(&XaiOAuthError::AccountNotFound(
            "acct-1".to_string()
        )));
        assert!(!is_transient_token_error(&XaiOAuthError::AccessDenied));
        assert!(!is_transient_token_error(&XaiOAuthError::ExpiredToken));
        assert!(!is_transient_token_error(
            &XaiOAuthError::AuthorizationPending
        ));
    }

    #[tokio::test]
    async fn query_xai_oauth_quota_propagates_transient_refresh_errors() {
        // 1. Transport failure (connection refused)
        let closed_endpoint = {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            drop(listener);
            format!("http://{addr}/oauth2/token")
        };
        let data_dir = tempfile::tempdir().unwrap();
        let manager = XaiOAuthManager::new(data_dir.path().to_path_buf());
        manager
            .seed_test_account_with_token_endpoint("acct-net", "refresh-1", closed_endpoint)
            .await;
        let state = Arc::new(RwLock::new(manager));

        let net_err = get_xai_oauth_quota_internal(None, &state)
            .await
            .expect_err("connection failure during refresh must propagate as Err");
        assert!(net_err.contains("xAI OAuth token unavailable"), "{net_err}");
        assert!(
            state.read().await.get_status().await.authenticated,
            "transient transport failure must not mark account requires_reauth"
        );

        // 2. Upstream HTTP 503 JSON response
        let json_503 = serve_single_http_response(
            "503 Service Unavailable",
            "application/json",
            r#"{"error":"temporarily_unavailable"}"#,
        )
        .await;
        state
            .read()
            .await
            .seed_test_account_with_token_endpoint("acct-503", "refresh-2", json_503)
            .await;
        let err_503 = get_xai_oauth_quota_internal(Some("acct-503".to_string()), &state)
            .await
            .expect_err("HTTP 503 during refresh must propagate as Err");
        assert!(err_503.contains("xAI OAuth token unavailable"), "{err_503}");

        // 3. Upstream HTTP 502 HTML gateway page
        let html_502 = serve_single_http_response(
            "502 Bad Gateway",
            "text/html",
            "<html><body>502 Bad Gateway</body></html>",
        )
        .await;
        state
            .read()
            .await
            .seed_test_account_with_token_endpoint("acct-502", "refresh-3", html_502)
            .await;
        let err_502 = get_xai_oauth_quota_internal(Some("acct-502".to_string()), &state)
            .await
            .expect_err("HTTP 502 HTML gateway error during refresh must propagate as Err");
        assert!(err_502.contains("xAI OAuth token unavailable"), "{err_502}");
    }

    #[tokio::test]
    async fn query_xai_oauth_quota_marks_auth_failures_expired_and_empty_not_found() {
        let data_dir = tempfile::tempdir().unwrap();
        let manager = XaiOAuthManager::new(data_dir.path().to_path_buf());
        let state = Arc::new(RwLock::new(manager));

        let empty = get_xai_oauth_quota_internal(None, &state)
            .await
            .expect("missing default account returns Ok(not_found)");
        assert!(matches!(
            empty.credential_status,
            CredentialStatus::NotFound
        ));

        let missing = get_xai_oauth_quota_internal(Some("unknown-id".to_string()), &state)
            .await
            .expect("explicit missing account returns Ok(Expired)");
        assert!(!missing.success);
        assert!(matches!(
            missing.credential_status,
            CredentialStatus::Expired
        ));

        let unauthorized = serve_single_http_response(
            "401 Unauthorized",
            "application/json",
            r#"{"error":"invalid_grant"}"#,
        )
        .await;
        state
            .read()
            .await
            .seed_test_account_with_token_endpoint("acct-expired", "bad-refresh", unauthorized)
            .await;

        let expired = get_xai_oauth_quota_internal(Some("acct-expired".to_string()), &state)
            .await
            .expect("HTTP 401 refresh failure returns Ok(Expired)");
        assert!(!expired.success);
        assert!(matches!(
            expired.credential_status,
            CredentialStatus::Expired
        ));
        assert!(!state.read().await.get_status().await.authenticated);
    }
}
