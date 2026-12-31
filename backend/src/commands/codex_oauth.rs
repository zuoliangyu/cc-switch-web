use crate::proxy::providers::codex_oauth_auth::{CodexOAuthError, CodexOAuthManager};
use crate::services::codex_oauth_models::CodexOAuthModelsError;
use crate::services::codex_workspaces::fetch_workspace_names;
use crate::services::model_fetch::FetchedModel;
use crate::services::subscription::{
    query_codex_quota_with_auth_status, CredentialStatus, SubscriptionQuota,
};
use std::future::Future;
use std::sync::Arc;
use tokio::sync::RwLock;

fn is_transient_token_error(error: &CodexOAuthError) -> bool {
    matches!(
        error,
        CodexOAuthError::NetworkError(_)
            | CodexOAuthError::TokenFetchFailed(_)
            | CodexOAuthError::IoError(_)
    )
}

pub(crate) async fn get_codex_oauth_quota_internal(
    account_id: Option<String>,
    state: &Arc<RwLock<CodexOAuthManager>>,
) -> Result<SubscriptionQuota, String> {
    let manager = state.read().await;

    let resolved = match account_id {
        Some(id) => Some(id),
        None => manager.default_account_id().await,
    };
    let Some(id) = resolved else {
        return Ok(SubscriptionQuota::not_found("codex_oauth"));
    };

    let quota =
        query_codex_oauth_quota_with(&manager, &id, |token, chatgpt_account_id| async move {
            Ok(query_codex_quota_with_auth_status(
                &token,
                Some(&chatgpt_account_id),
                "codex_oauth",
                "Codex OAuth access token expired or rejected. Please re-login via cc-switch.",
            )
            .await)
        })
        .await?;
    drop(manager);
    if quota.success {
        refresh_workspace_names_in_background(state.clone(), id);
    }
    Ok(quota)
}

/// 账号表在后台变了（前端据此重新读取），payload 是 auth provider
const MANAGED_AUTH_UPDATED_EVENT: &str = "managed-auth-updated";

/// 额度查成功后顺带补 workspace 名称（#11023）。放后台：不拖慢额度显示，查不到也只是
/// 继续显示邮箱，下次刷新额度再试。
fn refresh_workspace_names_in_background(manager: Arc<RwLock<CodexOAuthManager>>, id: String) {
    tokio::spawn(async move {
        let refreshed = manager
            .read()
            .await
            .refresh_workspace_names(&id, |token, workspace| async move {
                fetch_workspace_names(&token, &workspace).await
            })
            .await;
        match refreshed {
            Ok(true) => {
                crate::events::emit(MANAGED_AUTH_UPDATED_EVENT, serde_json::json!("codex_oauth"));
                #[cfg(any(windows, target_os = "macos"))]
                crate::tray::notify_changed();
            }
            Ok(false) => {}
            Err(e) => log::warn!("[CodexOAuth] 查询 workspace 名称失败: {e}"),
        }
    });
}

async fn resolve_account_token_for_quota(
    manager: &CodexOAuthManager,
    id: &str,
) -> Result<Result<String, SubscriptionQuota>, String> {
    match manager.get_valid_token_for_account(id).await {
        Ok(token) => Ok(Ok(token)),
        // 网络 / 刷新端点暂时失败不代表登录失效：以 Err 传播，前端 retry 并保留
        // 上次成功值；只有确定的凭据问题才标成过期。
        Err(error) if is_transient_token_error(&error) => {
            Err(format!("Codex OAuth token unavailable: {error}"))
        }
        Err(error) => Ok(Err(SubscriptionQuota::error(
            "codex_oauth",
            CredentialStatus::Expired,
            format!("Codex OAuth token unavailable: {error}"),
        ))),
    }
}

/// 查一个账号的额度。`fetcher` 收到 `(access_token, workspace ID)`，返回额度和「是否 401」；
/// 401 时作废这个 access_token，刷新一次再查一次。
async fn query_codex_oauth_quota_with<F, Fut>(
    manager: &CodexOAuthManager,
    id: &str,
    mut fetcher: F,
) -> Result<SubscriptionQuota, String>
where
    F: FnMut(String, String) -> Fut,
    Fut: Future<Output = Result<(SubscriptionQuota, bool), String>>,
{
    let token = match resolve_account_token_for_quota(manager, id).await? {
        Ok(token) => token,
        Err(expired) => return Ok(expired),
    };
    let chatgpt_account_id = manager
        .chatgpt_account_id_for_account(id)
        .await
        .map_err(|e| e.to_string())?;

    let (quota, unauthorized) = fetcher(token.clone(), chatgpt_account_id).await?;
    if !unauthorized {
        return Ok(quota);
    }

    // 仅上游明确返回 401 时失效持久化 access_token，刷新一次后重试额度查询
    manager.invalidate_access_token_if_matches(id, &token).await;
    let new_token = match resolve_account_token_for_quota(manager, id).await? {
        Ok(token) => token,
        Err(expired) => return Ok(expired),
    };
    if new_token.trim() == token.trim() {
        return Ok(quota);
    }
    let new_chatgpt_account_id = manager
        .chatgpt_account_id_for_account(id)
        .await
        .map_err(|e| e.to_string())?;
    fetcher(new_token, new_chatgpt_account_id)
        .await
        .map(|(retry_quota, _)| retry_quota)
}

/// 取一个账号的模型列表，401 的处理同 [`query_codex_oauth_quota_with`]。
pub(crate) async fn get_codex_oauth_models_with<F, Fut>(
    manager: &CodexOAuthManager,
    id: &str,
    mut fetcher: F,
) -> Result<Vec<FetchedModel>, String>
where
    F: FnMut(String, String) -> Fut,
    Fut: Future<Output = Result<Vec<FetchedModel>, CodexOAuthModelsError>>,
{
    let token = manager
        .get_valid_token_for_account(id)
        .await
        .map_err(|e| format!("Codex OAuth token unavailable: {e}"))?;
    let chatgpt_account_id = manager
        .chatgpt_account_id_for_account(id)
        .await
        .map_err(|e| e.to_string())?;

    match fetcher(token.clone(), chatgpt_account_id).await {
        Ok(models) => Ok(models),
        Err(CodexOAuthModelsError::Other(msg)) => Err(msg),
        Err(CodexOAuthModelsError::Unauthorized(msg)) => {
            manager.invalidate_access_token_if_matches(id, &token).await;
            let new_token = manager
                .get_valid_token_for_account(id)
                .await
                .map_err(|e| format!("Codex OAuth token unavailable: {e}"))?;
            if new_token.trim() == token.trim() {
                return Err(msg);
            }
            let new_chatgpt_account_id = manager
                .chatgpt_account_id_for_account(id)
                .await
                .map_err(|e| e.to_string())?;
            fetcher(new_token, new_chatgpt_account_id)
                .await
                .map_err(CodexOAuthModelsError::into_message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::providers::codex_oauth_auth::tests::{
        new_mock_test_manager, seed_mock_account_with_persisted_token, spawn_mock_oauth_server,
    };
    use crate::test_support::TestHome;
    use serial_test::serial;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    const DAY_MS: i64 = 24 * 3_600_000;

    fn valid_quota() -> SubscriptionQuota {
        SubscriptionQuota {
            tool: "codex_oauth".to_string(),
            credential_status: CredentialStatus::Valid,
            credential_message: None,
            success: true,
            tiers: vec![],
            extra_usage: None,
            reset_credits: None,
            credits_balance: None,
            plan_name: Some("Plus".to_string()),
            error: None,
            queried_at: None,
        }
    }

    fn rejected_quota(message: &str) -> SubscriptionQuota {
        SubscriptionQuota::error(
            "codex_oauth",
            CredentialStatus::Expired,
            message.to_string(),
        )
    }

    #[tokio::test]
    #[serial]
    async fn quota_401_invalidates_persisted_token_refreshes_and_retries_once() {
        let _home = TestHome::new();
        let (url, mock, server) = spawn_mock_oauth_server(Duration::ZERO).await;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().to_path_buf();
        let now_ms = chrono::Utc::now().timestamp_millis();

        let manager = new_mock_test_manager(path.clone(), url.clone());
        let account = seed_mock_account_with_persisted_token(
            &manager,
            "quota401",
            "rt-initial",
            Some(("at-stale", now_ms + 5 * DAY_MS, now_ms - DAY_MS)),
        )
        .await;

        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let quota = query_codex_oauth_quota_with(&manager, &account.id, {
            let seen = Arc::clone(&seen);
            move |token, workspace| {
                let seen = Arc::clone(&seen);
                async move {
                    seen.lock().unwrap().push((token.clone(), workspace));
                    if token == "at-stale" {
                        Ok((rejected_quota("HTTP 401"), true))
                    } else {
                        Ok((valid_quota(), false))
                    }
                }
            }
        })
        .await
        .unwrap();

        assert!(quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Valid));
        // 请求头要的是 workspace ID，不是本地账号 ID
        assert_eq!(
            *seen.lock().unwrap(),
            vec![
                ("at-stale".to_string(), "ws-quota401".to_string()),
                ("at-rotated-1".to_string(), "ws-quota401".to_string()),
            ]
        );
        assert_eq!(mock.hits.load(Ordering::SeqCst), 1);

        let reloaded = new_mock_test_manager(path, url);
        assert_eq!(
            reloaded
                .get_valid_token_for_account(&account.id)
                .await
                .unwrap(),
            "at-rotated-1"
        );
        assert_eq!(mock.hits.load(Ordering::SeqCst), 1);

        server.abort();
    }

    /// 换了新 token 仍然 401：后续自动查额度不能每次都再轮换一次 refresh_token。
    #[tokio::test]
    #[serial]
    async fn persistent_quota_401_rotates_the_refresh_token_only_once() {
        let _home = TestHome::new();
        let (url, mock, server) = spawn_mock_oauth_server(Duration::ZERO).await;
        let temp = tempfile::tempdir().unwrap();
        let now_ms = chrono::Utc::now().timestamp_millis();

        let manager = new_mock_test_manager(temp.path().to_path_buf(), url);
        let account = seed_mock_account_with_persisted_token(
            &manager,
            "quota401loop",
            "rt-initial",
            Some(("at-stale", now_ms + 5 * DAY_MS, now_ms - DAY_MS)),
        )
        .await;

        for _ in 0..5 {
            let quota = query_codex_oauth_quota_with(&manager, &account.id, |_, _| async {
                Ok((rejected_quota("HTTP 401"), true))
            })
            .await
            .unwrap();
            assert!(matches!(quota.credential_status, CredentialStatus::Expired));
        }
        assert_eq!(mock.hits.load(Ordering::SeqCst), 1);

        server.abort();
    }

    #[tokio::test]
    #[serial]
    async fn quota_403_does_not_invalidate_persisted_token_or_retry() {
        let _home = TestHome::new();
        let (url, mock, server) = spawn_mock_oauth_server(Duration::ZERO).await;
        let temp = tempfile::tempdir().unwrap();
        let now_ms = chrono::Utc::now().timestamp_millis();

        let manager = new_mock_test_manager(temp.path().to_path_buf(), url);
        let account = seed_mock_account_with_persisted_token(
            &manager,
            "quota403",
            "rt-initial",
            Some(("at-valid", now_ms + 5 * DAY_MS, now_ms)),
        )
        .await;

        let calls = Arc::new(AtomicUsize::new(0));
        let quota = query_codex_oauth_quota_with(&manager, &account.id, {
            let calls = Arc::clone(&calls);
            move |_, _| {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok((rejected_quota("HTTP 403"), false))
                }
            }
        })
        .await
        .unwrap();

        assert!(!quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Expired));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(mock.hits.load(Ordering::SeqCst), 0);
        assert_eq!(
            manager
                .get_valid_token_for_account(&account.id)
                .await
                .unwrap(),
            "at-valid"
        );

        server.abort();
    }

    #[tokio::test]
    #[serial]
    async fn models_401_invalidates_persisted_token_refreshes_and_retries_once() {
        let _home = TestHome::new();
        let (url, mock, server) = spawn_mock_oauth_server(Duration::ZERO).await;
        let temp = tempfile::tempdir().unwrap();
        let now_ms = chrono::Utc::now().timestamp_millis();

        let manager = new_mock_test_manager(temp.path().to_path_buf(), url);
        let account = seed_mock_account_with_persisted_token(
            &manager,
            "models401",
            "rt-initial",
            Some(("at-stale", now_ms + 5 * DAY_MS, now_ms - DAY_MS)),
        )
        .await;

        let calls = Arc::new(AtomicUsize::new(0));
        let models = get_codex_oauth_models_with(&manager, &account.id, {
            let calls = Arc::clone(&calls);
            move |token, _| {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    if token == "at-stale" {
                        Err(CodexOAuthModelsError::Unauthorized(
                            "HTTP 401 Unauthorized".to_string(),
                        ))
                    } else {
                        Ok(vec![FetchedModel {
                            id: "gpt-5".to_string(),
                            owned_by: Some("openai".to_string()),
                        }])
                    }
                }
            }
        })
        .await
        .unwrap();

        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gpt-5");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(mock.hits.load(Ordering::SeqCst), 1);

        server.abort();
    }
}
