use serde_json::{json, Value};
use tokio::task::spawn_blocking;

use crate::database::Database;
use crate::error::AppError;
use crate::services::provider::ProviderService;
use crate::store::AppState;

// ─── File import/export ──────────────────────────────────────

pub async fn sync_current_providers_live_internal(
    db: std::sync::Arc<Database>,
) -> Result<Value, String> {
    spawn_blocking(move || {
        let app_state = AppState::new(db);
        ProviderService::sync_current_to_live(&app_state)?;
        Ok::<_, AppError>(json!({
            "success": true,
            "message": "Live configuration synchronized"
        }))
    })
    .await
    .map_err(|e| format!("同步当前供应商失败: {e}"))?
    .map_err(|e: AppError| e.to_string())
}

// ─── Database backup management ─────────────────────────────

/// Manually create a database backup
pub async fn create_db_backup_internal(db: std::sync::Arc<Database>) -> Result<String, String> {
    spawn_blocking(move || match db.backup_database_file()? {
        Some(path) => Ok(path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()),
        None => Err(AppError::Config(
            "Database file not found, backup skipped".to_string(),
        )),
    })
    .await
    .map_err(|e| format!("Backup failed: {e}"))?
    .map_err(|e: AppError| e.to_string())
}

/// Restore database from a backup file, then sync the restored state to live configs.
/// 恢复成功后的同步失败只作为 `warning` 返回，和导入 SQL 一致。
pub async fn restore_db_backup_internal(
    state: std::sync::Arc<AppState>,
    filename: String,
) -> Result<Value, String> {
    spawn_blocking(move || {
        let restored = state.db.restore_from_backup(&filename)?;
        // 恢复整表替换了 settings：全局出站代理也在这一步里跟着新库重建。
        let warning = super::sync_support::post_import_sync_warning_for_state(&state);
        if let Some(message) = &warning {
            log::warn!("[Restore] post-import sync warning: {message}");
        }
        Ok(json!({ "backupId": restored, "warning": warning }))
    })
    .await
    .map_err(|e| format!("Restore failed: {e}"))?
    .map_err(|e: AppError| e.to_string())
}
