//! 使用统计相关命令

use crate::error::AppError;
use crate::services::model_pricing::{
    ModelCatalogSource, ModelPricingInfo, ModelsDevSyncConfig, ModelsDevSyncResult,
    ModelsDevSyncState,
};
use crate::services::session_usage::SessionSyncResult;
use crate::services::usage_stats::*;
use crate::store::AppState;

/// Dashboard 顶栏的全局筛选：应用、供应商（展示名）、模型（有效计价模型）。
#[derive(Debug, Clone, Default)]
pub struct UsageScope {
    pub app_type: Option<String>,
    pub provider_name: Option<String>,
    pub model: Option<String>,
}

pub fn get_usage_summary_internal(
    state: &AppState,
    start_date: Option<i64>,
    end_date: Option<i64>,
    scope: UsageScope,
) -> Result<UsageSummary, AppError> {
    state.db.get_usage_summary(
        start_date,
        end_date,
        scope.app_type.as_deref(),
        scope.provider_name.as_deref(),
        scope.model.as_deref(),
    )
}

pub fn get_usage_summary_by_app_internal(
    state: &AppState,
    start_date: Option<i64>,
    end_date: Option<i64>,
    scope: UsageScope,
) -> Result<Vec<UsageSummaryByApp>, AppError> {
    state.db.get_usage_summary_by_app(
        start_date,
        end_date,
        scope.provider_name.as_deref(),
        scope.model.as_deref(),
    )
}

pub fn get_usage_trends_internal(
    state: &AppState,
    start_date: Option<i64>,
    end_date: Option<i64>,
    scope: UsageScope,
) -> Result<Vec<DailyStats>, AppError> {
    state.db.get_daily_trends(
        start_date,
        end_date,
        scope.app_type.as_deref(),
        scope.provider_name.as_deref(),
        scope.model.as_deref(),
    )
}

/// 最早有用量记录的日期（本地 `YYYY-MM-DD`），没有记录时为 None
pub fn get_usage_first_date_internal(
    state: &AppState,
    scope: UsageScope,
) -> Result<Option<String>, AppError> {
    state.db.get_first_usage_date(
        scope.app_type.as_deref(),
        scope.provider_name.as_deref(),
        scope.model.as_deref(),
    )
}

pub fn get_provider_stats_internal(
    state: &AppState,
    start_date: Option<i64>,
    end_date: Option<i64>,
    scope: UsageScope,
) -> Result<Vec<ProviderStats>, AppError> {
    state.db.get_provider_stats(
        start_date,
        end_date,
        scope.app_type.as_deref(),
        scope.provider_name.as_deref(),
        scope.model.as_deref(),
    )
}

pub fn get_model_stats_internal(
    state: &AppState,
    start_date: Option<i64>,
    end_date: Option<i64>,
    scope: UsageScope,
) -> Result<Vec<ModelStats>, AppError> {
    state.db.get_model_stats(
        start_date,
        end_date,
        scope.app_type.as_deref(),
        scope.provider_name.as_deref(),
        scope.model.as_deref(),
    )
}

pub fn get_request_logs_internal(
    state: &AppState,
    filters: LogFilters,
    page: u32,
    page_size: u32,
) -> Result<PaginatedLogs, AppError> {
    state.db.get_request_logs(&filters, page, page_size)
}

pub fn get_request_detail_internal(
    state: &AppState,
    request_id: String,
) -> Result<Option<RequestLogDetail>, AppError> {
    state.db.get_request_detail(&request_id)
}

pub async fn sync_session_usage_internal(state: &AppState) -> Result<SessionSyncResult, AppError> {
    let db = state.db.clone();
    let _guard = crate::services::session_usage::session_sync_mutex()
        .lock()
        .await;
    tokio::task::spawn_blocking(move || crate::services::session_usage::sync_all_unlocked(&db))
        .await
        .map_err(|error| AppError::Message(format!("会话用量同步任务失败: {error}")))
}

/// Codex reset 成功后，无论重导是否导入新行或返回错误，都必须通知前端刷新。
/// 调用方应只在 reset 成功后调用，避免把未发生的数据变更误报为重建完成。
fn finish_codex_rebuild(
    result: Result<crate::services::session_usage::SessionSyncResult, AppError>,
) -> Result<crate::services::session_usage::SessionSyncResult, AppError> {
    crate::events::notify_log_recorded();
    result
}

pub async fn rebuild_codex_usage_internal(state: &AppState) -> Result<SessionSyncResult, AppError> {
    let db = state.db.clone();
    let _guard = crate::services::session_usage::session_sync_mutex()
        .lock()
        .await;
    tokio::task::spawn_blocking(move || {
        db.backup_database_file()?;
        db.reset_codex_usage()?;
        let result = crate::services::session_usage_codex::sync_codex_usage(&db);
        finish_codex_rebuild(result)
    })
    .await
    .map_err(|error| AppError::Message(format!("Codex 用量重建任务失败: {error}")))?
}

/// 取 USD 对各显示币种的汇率：主源 open.er-api.com，失败退 floatrates.com。
/// 只用于金额换算显示；失败时前端保留上次缓存或手填的汇率。
pub async fn fetch_exchange_rates_internal(
) -> Result<crate::services::exchange_rates::FetchedExchangeRates, AppError> {
    crate::services::exchange_rates::fetch_usd_rates().await
}

pub fn get_model_pricing_internal(state: &AppState) -> Result<Vec<ModelPricingInfo>, AppError> {
    log::info!("获取模型定价列表");
    state.db.ensure_model_pricing_seeded()?;
    crate::services::model_pricing::sync_local_model_pricing(&state.db)?;

    let db = state.db.clone();
    let conn = crate::database::lock_conn!(db.conn);

    let table_exists: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='model_pricing'",
            [],
            |row| row.get::<_, i64>(0).map(|count| count > 0),
        )
        .unwrap_or(false);

    if !table_exists {
        log::error!("model_pricing 表不存在,可能需要重启应用以触发数据库迁移");
        return Ok(Vec::new());
    }

    let mut stmt = conn.prepare(
        "SELECT model_id, display_name, input_cost_per_million, output_cost_per_million,
                cache_read_cost_per_million, cache_creation_cost_per_million
         FROM model_pricing
         ORDER BY COALESCE(NULLIF(display_name, ''), model_id) COLLATE NOCASE,
                  model_id COLLATE NOCASE, model_id",
    )?;

    let rows = stmt.query_map([], |row| {
        Ok(ModelPricingInfo {
            model_id: row.get(0)?,
            display_name: row.get(1)?,
            input_cost_per_million: row.get(2)?,
            output_cost_per_million: row.get(3)?,
            cache_read_cost_per_million: row.get(4)?,
            cache_creation_cost_per_million: row.get(5)?,
        })
    })?;

    let mut pricing = Vec::new();
    for row in rows {
        pricing.push(row?);
    }

    log::info!("成功获取 {} 条模型定价数据", pricing.len());
    Ok(pricing)
}

pub fn update_model_pricing_internal(
    state: &AppState,
    model_id: String,
    display_name: String,
    input_cost: String,
    output_cost: String,
    cache_read_cost: String,
    cache_creation_cost: String,
) -> Result<(), AppError> {
    crate::services::model_pricing::update_model_pricing(
        &state.db,
        ModelPricingInfo {
            model_id,
            display_name,
            input_cost_per_million: input_cost,
            output_cost_per_million: output_cost,
            cache_read_cost_per_million: cache_read_cost,
            cache_creation_cost_per_million: cache_creation_cost,
        },
    )?;

    Ok(())
}

pub fn get_models_dev_sync_config_internal(
    state: &AppState,
) -> Result<ModelsDevSyncState, AppError> {
    crate::services::model_pricing::get_models_dev_sync_state(&state.db)
}

pub fn save_models_dev_sync_config_internal(
    state: &AppState,
    config: ModelsDevSyncConfig,
) -> Result<(), AppError> {
    crate::services::model_pricing::save_models_dev_sync_config(&state.db, config)
}

pub fn record_models_dev_sync_result_internal(
    state: &AppState,
    expected_source: ModelCatalogSource,
    force: bool,
    result: ModelsDevSyncResult,
) -> Result<Option<usize>, AppError> {
    crate::services::model_pricing::record_models_dev_sync_result(
        &state.db,
        expected_source,
        force,
        result,
    )
}

pub fn delete_model_pricing_internal(state: &AppState, model_id: String) -> Result<(), AppError> {
    crate::services::model_pricing::delete_model_pricing(&state.db, &model_id)?;

    log::info!("已删除模型定价: {model_id}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[serial_test::serial]
    fn model_pricing_orders_display_names_case_insensitively_with_stable_fallbacks() {
        let _home = crate::test_support::TestHome::new();
        let state = AppState::new(std::sync::Arc::new(
            crate::database::Database::memory().unwrap(),
        ));
        let fixtures = [
            ("pricing-sort-b", "Same"),
            ("pricing-sort-z", "Zed"),
            ("pricing-sort-gpt", "GPT"),
            ("pricing-sort-B", "same"),
            ("middle-empty-pricing-sort", ""),
            ("pricing-sort-a", "Same"),
            ("pricing-sort-deepseek", "deepseek-ai/DeepSeek-V4.1-Flash"),
        ];
        {
            let conn = state.db.conn.lock().unwrap();
            for (model_id, display_name) in fixtures {
                // 直接写库，才能覆盖显示名为空的旧行
                conn.execute(
                    "INSERT INTO model_pricing (
                        model_id, display_name, input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                     ) VALUES (?1, ?2, '1.25', '5', '0.1', '1.5')",
                    rusqlite::params![model_id, display_name],
                )
                .unwrap();
            }
        }

        let pricing = get_model_pricing_internal(&state).unwrap();
        let custom: Vec<_> = pricing
            .iter()
            .filter(|row| fixtures.iter().any(|(id, _)| *id == row.model_id))
            .collect();
        assert_eq!(
            custom
                .iter()
                .map(|row| row.model_id.as_str())
                .collect::<Vec<_>>(),
            [
                "pricing-sort-deepseek",
                "pricing-sort-gpt",
                "middle-empty-pricing-sort",
                "pricing-sort-a",
                "pricing-sort-B",
                "pricing-sort-b",
                "pricing-sort-z",
            ]
        );
        for row in custom {
            let (_, display_name) = fixtures.iter().find(|(id, _)| *id == row.model_id).unwrap();
            assert_eq!(row.display_name, *display_name);
            assert_eq!(row.input_cost_per_million, "1.25");
        }
    }

    #[test]
    fn codex_rebuild_notifies_on_empty_or_failed_reimport() {
        crate::events::take_test_notify_count();
        let result = finish_codex_rebuild(Ok(SessionSyncResult::default())).expect("空重导应成功");
        assert_eq!(result.imported, 0);
        assert_eq!(crate::events::take_test_notify_count(), 1);

        let err = finish_codex_rebuild(Err(AppError::Message(
            "synthetic reimport failure".to_string(),
        )));
        assert!(err.is_err());
        assert_eq!(crate::events::take_test_notify_count(), 1);
    }
}
