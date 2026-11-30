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
    // 上游托盘轮询不问套餐（`with_plan = false`），Web 只有前端这一处调用，总是问。
    let (quota, plan) = tokio::join!(
        crate::services::subscription_grok::query_grok_quota(
            &token,
            "xai_oauth",
            "Please re-login via cc-switch.",
        ),
        crate::services::subscription_grok::query_grok_plan(&token),
    );
    let mut quota = quota?;
    if quota.success {
        quota.plan_name = plan;
    }
    Ok(quota)
}

fn is_transient_token_error(error: &XaiOAuthError) -> bool {
    matches!(
        error,
        XaiOAuthError::NetworkError(_)
            | XaiOAuthError::TokenFetchFailed(_)
            | XaiOAuthError::ParseError(_)
            | XaiOAuthError::IoError(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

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
