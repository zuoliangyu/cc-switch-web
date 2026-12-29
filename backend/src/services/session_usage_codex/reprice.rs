//! 升级后给还留着明细的会话行重算一次费用（要求原始会话文件还在）。
//! 行游标保持不动：重放插入会把已经过期汇总的用量再导入一遍。

use super::*;

/// 记在 `session_log_sync.parser_state`：有值就说明这个文件已经按分档计价处理过。
pub(super) const VERSION: &str = "codex-pricing-v1";

pub(super) fn mark_checked(db: &Database, path: &str) -> Result<(), AppError> {
    lock_conn!(db.conn).prepare_cached(
        "UPDATE session_log_sync SET parser_state = ?1 WHERE file_path = ?2 AND parser_state IS NULL",
    )?.execute([VERSION, path])?;
    Ok(())
}

/// 按 Codex 的 request_id 前缀定位这个会话文件的行。这里不走 app_type 或 model 索引：
/// 那样每个旧文件都要把留存的全部历史扫一遍。
pub(super) fn has_retained_usage(db: &Database, path: &Path) -> Result<bool, AppError> {
    let Some(id) = thread_id_from_filename(path) else {
        return Ok(false);
    };
    let found: bool = lock_conn!(db.conn)
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM proxy_request_logs
             WHERE request_id GLOB ?1 AND data_source = 'codex_session'
               AND lower(model) GLOB 'gpt-6*')",
        )?
        .query_row(
            [format!("{CODEX_THREAD_REQUEST_ID_PREFIX}:{id}:*")],
            |row| row.get(0),
        )?;
    if !found {
        mark_checked(db, &path.to_string_lossy())?;
    }
    Ok(found)
}

pub(super) fn repair(
    db: &Database,
    parsed: &ParsedCodexFile,
    id: &str,
    replay_prefix: usize,
    offset: i64,
    cache: &mut HashMap<String, Option<ModelPricing>>,
) -> Result<(), AppError> {
    let events = parsed
        .token_events
        .iter()
        .skip(replay_prefix)
        .chain(&parsed.usage_record_events)
        .filter(|event| {
            event.line_offset <= offset
                && (event.speed != SpeedTier::Standard
                    || event.delta.input > codex_pricing::LONG_CONTEXT_THRESHOLD)
                && codex_pricing::supports_tiers(&event.model)
        })
        .collect::<Vec<_>>();
    for batch in events.chunks(CODEX_INSERT_BATCH_SIZE) {
        let conn = lock_conn!(db.conn);
        let tx = conn.unchecked_transaction()?;
        for event in batch {
            let Some(suffix) = event
                .event_index
                .map(|idx| idx.to_string())
                .or_else(|| event.request_suffix.clone())
            else {
                continue;
            };
            let Some(timestamp) = event
                .timestamp
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            else {
                continue;
            };
            let model = &event.model;
            let usage = codex_usage(&event.delta, model);
            let price = cache
                .entry(model.clone())
                .or_insert_with(|| find_codex_pricing(&tx, model));
            let multiplier = codex_pricing::multiplier(model, event.speed, timestamp.timestamp());
            let costs = codex_costs(&usage, model, price, multiplier);
            let legacy = cost_columns("codex", &usage, price.as_ref(), Decimal::ONE);
            let standard = codex_costs(&usage, model, price, Decimal::ONE);

            // 只替换旧估价、0，或启动回填刚按标准档算出来的金额；其他金额说明历史费用
            // 按别的价格算过或被改过，保持不变。
            tx.prepare_cached(
                "UPDATE proxy_request_logs SET input_cost_usd=?1, output_cost_usd=?2,
                    cache_read_cost_usd=?3, cache_creation_cost_usd=?4,
                    total_cost_usd=?5, cost_multiplier=?6, pricing_tier=?17
                 WHERE request_id=?7 AND app_type='codex' AND data_source='codex_session'
                    AND model=?8 AND created_at=?9 AND input_tokens=?10 AND output_tokens=?11
                    AND cache_read_tokens=?12 AND cache_creation_tokens=?13
                    AND input_token_semantics=?14 AND pricing_model IS NULL
                    AND CAST(cost_multiplier AS REAL)=1
                    AND CAST(total_cost_usd AS REAL) IN (0, CAST(?15 AS REAL), CAST(?16 AS REAL))",
            )?
            .execute(rusqlite::params![
                costs[0],
                costs[1],
                costs[2],
                costs[3],
                costs[4],
                multiplier.to_string(),
                format!("{CODEX_THREAD_REQUEST_ID_PREFIX}:{id}:{suffix}"),
                model,
                timestamp.timestamp(),
                usage.input_tokens,
                usage.output_tokens,
                usage.cache_read_tokens,
                usage.cache_creation_tokens,
                INPUT_TOKEN_SEMANTICS_TOTAL,
                legacy[4],
                standard[4],
                codex_pricing::pricing_tier(
                    "codex",
                    model,
                    event.speed,
                    timestamp.timestamp(),
                    usage.input_tokens
                )
            ])?;
        }
        tx.commit()?;
    }
    Ok(())
}
