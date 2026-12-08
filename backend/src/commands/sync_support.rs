use serde_json::Value;
use std::sync::Arc;

use crate::database::Database;
use crate::error::AppError;
use crate::services::provider::ProviderService;
use crate::settings;
use crate::store::AppState;

pub(crate) fn run_post_import_sync(db: Arc<Database>) -> Result<(), AppError> {
    let app_state = AppState::new(db);
    // 代理重载不依赖 live 同步，先做：后面哪步失败都不能让运行态停在导入前的代理上。
    let proxy = reload_global_proxy(&app_state);
    ProviderService::sync_current_to_live(&app_state)?;
    settings::reload_settings()?;
    proxy
}

pub(crate) fn post_import_sync_warning_for_state(state: &AppState) -> Option<String> {
    let proxy = reload_global_proxy(state);
    match ProviderService::sync_current_to_live(state) {
        Ok(()) => settings::reload_settings()
            .and(proxy)
            .err()
            .map(post_sync_warning),
        Err(error) => Some(post_sync_warning(error)),
    }
}

/// 导入 / 恢复整表替换了 settings，全局出站代理按新库重建；无效时已退回直连，错误作为警告。
fn reload_global_proxy(state: &AppState) -> Result<(), AppError> {
    super::global_proxy::reload_global_proxy_from_db(&state.db)
        .map_err(|error| AppError::Message(format!("global proxy: {error}")))
}

fn post_sync_warning<E: std::fmt::Display>(err: E) -> String {
    AppError::localized(
        "sync.post_operation_sync_failed",
        format!("后置同步状态失败: {err}"),
        format!("Post-operation synchronization failed: {err}"),
    )
    .to_string()
}

pub(crate) fn post_sync_warning_from_result(
    result: Result<Result<(), AppError>, String>,
) -> Option<String> {
    match result {
        Ok(Ok(())) => None,
        Ok(Err(err)) => Some(post_sync_warning(err)),
        Err(err) => Some(post_sync_warning(err)),
    }
}

pub(crate) fn attach_warning(mut value: Value, warning: Option<String>) -> Value {
    if let Some(message) = warning {
        if let Some(obj) = value.as_object_mut() {
            obj.insert("warning".to_string(), Value::String(message));
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::{attach_warning, post_sync_warning_from_result};
    use serde_json::json;

    #[test]
    fn post_sync_warning_formats_errors_and_attaches_to_payload() {
        assert!(post_sync_warning_from_result(Ok(Ok(()))).is_none());
        assert!(
            post_sync_warning_from_result(Ok(Err(crate::error::AppError::Config("boom".into()))))
                .is_some()
        );
        assert!(post_sync_warning_from_result(Err("task panicked".into())).is_some());

        let updated = attach_warning(
            json!({ "status": "downloaded" }),
            Some("post sync warning".to_string()),
        );
        assert_eq!(
            updated.get("status").and_then(|v| v.as_str()),
            Some("downloaded")
        );
        assert_eq!(
            updated.get("warning").and_then(|v| v.as_str()),
            Some("post sync warning")
        );
    }
}
