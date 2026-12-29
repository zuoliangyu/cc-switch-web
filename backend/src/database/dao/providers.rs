use super::{Rows, UnreadableEntry};
use crate::app_config::AppType;
use crate::database::{lock_conn, Database};
use crate::error::AppError;
use crate::provider::{Provider, ProviderMeta};
use indexmap::IndexMap;
use rusqlite::{params, OptionalExtension};

#[cfg(test)]
#[path = "providers_tests.rs"]
mod tests;

type OmoProviderRow = (
    String,
    String,
    String,
    Option<String>,
    Option<i64>,
    Option<usize>,
    Option<String>,
    String,
);

const PROVIDER_SELECT: &str = "SELECT id, name, settings_config, website_url, category, created_at, sort_index, notes, icon, icon_color, meta, in_failover_queue FROM providers";

/// 按 [`PROVIDER_SELECT`] 的列序（`id, name, settings_config, website_url, category, created_at, sort_index, notes, icon,
/// icon_color, meta, in_failover_queue`）读一行供应商。JSON 列读不出来时报错点名，不换成默认值（上游 fca6b1bb）。
fn row_to_provider(row: &rusqlite::Row<'_>) -> rusqlite::Result<Provider> {
    let id: String = row.get(0)?;
    let entry = format!("供应商 {id}");
    Ok(Provider {
        settings_config: super::json_column(row, 2, &entry)?,
        meta: Some(super::json_column::<ProviderMeta>(row, 10, &entry)?),
        id,
        name: row.get(1)?,
        website_url: row.get(3)?,
        category: row.get(4)?,
        created_at: row.get(5)?,
        sort_index: row.get(6)?,
        notes: row.get(7)?,
        icon: row.get(8)?,
        icon_color: row.get(9)?,
        in_failover_queue: row.get(11)?,
    })
}

impl Database {
    /// Detach non-official Codex providers bound to these deleted local accounts, atomically.
    /// Official cards stay bound: logging out keeps them, removing an account deletes them.
    /// Only this device's account IDs are passed in: provider rows sync across
    /// devices, and a row bound to another device's account must stay bound.
    /// Keep raw JSON so unrelated and future metadata survives the update.
    pub(crate) fn unbind_codex_managed_accounts(
        &self,
        account_ids: &[String],
    ) -> Result<Vec<String>, AppError> {
        if account_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = lock_conn!(self.conn);
        let tx = conn
            .transaction()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let rows = {
            let mut stmt = tx
                .prepare(
                    "SELECT id, meta, settings_config, category,
                        trim(json_extract(meta, '$.authBinding.accountId')) FROM providers
                 WHERE app_type = 'codex'
                   AND json_extract(meta, '$.authBinding.source') = 'managed_account'
                   AND json_extract(meta, '$.authBinding.authProvider') = 'codex_oauth'
                 ORDER BY id",
                )
                .map_err(|e| AppError::Database(e.to_string()))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                })
                .map_err(|e| AppError::Database(e.to_string()))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| AppError::Database(e.to_string()))?
        };
        let mut affected = Vec::new();
        for (id, meta_text, settings_text, category, bound) in rows {
            if !bound.is_some_and(|bound| account_ids.iter().any(|id| id.trim() == bound)) {
                continue;
            }
            let parse_error = |error: serde_json::Error| {
                AppError::Database(format!("供应商 {id} 配置无效: {error}"))
            };
            let mut meta: serde_json::Value =
                serde_json::from_str(&meta_text).map_err(parse_error)?;
            let mut settings: serde_json::Value =
                serde_json::from_str(&settings_text).map_err(parse_error)?;
            let mut provider = Provider::with_id(id.clone(), String::new(), settings.clone(), None);
            provider.category = category;
            provider.meta = Some(serde_json::from_value(meta.clone()).map_err(parse_error)?);
            // 官方账号卡不解绑：解绑后就成了「本机登录」卡，会出现在每台设备上（上游 e34b91cf）
            if crate::services::provider::codex_direct::is_official(&provider) {
                continue;
            }
            meta.as_object_mut()
                .ok_or_else(|| AppError::Config(format!("供应商 {id} 的 meta 必须是对象")))?
                .remove("authBinding");
            settings
                .as_object_mut()
                .ok_or_else(|| {
                    AppError::Config(format!("供应商 {id} 的 settings_config 必须是对象"))
                })?
                .insert("auth".to_string(), serde_json::json!({}));
            tx.execute(
                "UPDATE providers SET meta = ?1, settings_config = ?2, category = ?3
                 WHERE app_type = 'codex' AND id = ?4",
                params![
                    meta.to_string(),
                    settings.to_string(),
                    provider.category,
                    id
                ],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
            affected.push(id);
        }
        tx.commit().map_err(|e| AppError::Database(e.to_string()))?;
        Ok(affected)
    }

    /// 一行读不出来就整体报错（见 [`super::Rows::into_strict`]）。只展示、不写的地方用
    /// [`Self::get_provider_rows`]。
    pub fn get_all_providers(
        &self,
        app_type: &AppType,
    ) -> Result<IndexMap<String, Provider>, AppError> {
        self.load_providers(app_type, false)?.into_strict()
    }

    /// 能读的供应商照常返回，读不出来的单独列出，不让一行坏数据拖垮整个列表。
    pub fn get_provider_rows(&self, app_type: &AppType) -> Result<Rows<Provider>, AppError> {
        self.load_providers(app_type, false)
    }

    /// 这一行在库里、但存的 JSON 读不出来。
    pub fn get_unreadable_provider(
        &self,
        app_type: &AppType,
        id: &str,
    ) -> Result<Option<UnreadableEntry>, AppError> {
        Ok(self.read_provider(app_type, id)?.and_then(Result::err))
    }

    /// 按 id 读一行，读不出来时放在内层的 `Err` 里：调用方可以把它当成跳过的一项，
    /// 不必让整个操作失败。
    pub fn read_provider(
        &self,
        app_type: &AppType,
        id: &str,
    ) -> Result<Option<Result<Provider, UnreadableEntry>>, AppError> {
        let conn = lock_conn!(self.conn);
        conn.query_row(
            &format!("{PROVIDER_SELECT} WHERE id = ?1 AND app_type = ?2"),
            params![id, app_type],
            |row| super::read_row(row, row_to_provider),
        )
        .optional()
        .map_err(|e| AppError::Database(e.to_string()))
    }

    /// 任何一个应用有没有供应商。只数行，不解析它存的 JSON。
    pub fn has_any_provider(&self) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        conn.query_row("SELECT EXISTS(SELECT 1 FROM providers)", [], |row| {
            row.get(0)
        })
        .map_err(|e| AppError::Database(e.to_string()))
    }

    /// 库里有没有这一行，不解析它存的 JSON：只问「在不在」的地方（指针校验、种子、
    /// 起名查重）不该因为这一行读不出来就失败。
    pub fn provider_exists(&self, id: &str, app_type: &AppType) -> Result<bool, AppError> {
        self.read_cache
            .provider_exists
            .get_or_load(&format!("{app_type}:{id}"), || {
                self.provider_exists_uncached(id, app_type)
            })
    }

    fn provider_exists_uncached(&self, id: &str, app_type: &AppType) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM providers WHERE id = ?1 AND app_type = ?2)",
            params![id, app_type],
            |row| row.get(0),
        )
        .map_err(|e| AppError::Database(e.to_string()))
    }

    /// 只读 id 列，不解析 JSON：只需要「这个 app 下有哪些 id」的地方用（上游同名函数）。
    pub fn get_provider_ids(
        &self,
        app_type: &AppType,
    ) -> Result<std::collections::HashSet<String>, AppError> {
        let conn = lock_conn!(self.conn);
        let mut stmt = conn
            .prepare("SELECT id FROM providers WHERE app_type = ?1")
            .map_err(|e| AppError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![app_type], |row| row.get::<_, String>(0))
            .map_err(|e| AppError::Database(e.to_string()))?;
        rows.collect::<Result<_, _>>()
            .map_err(|e| AppError::Database(e.to_string()))
    }

    /// 路由快照里的「正在用的那家」：代理路由 > 设备本地的直连指针 > 库里的 `is_current`，
    /// 和 `mode::current` 的指针优先级一致（上游 #10185）。读不出来的行按没有处理。
    pub(super) fn routing_current_on_conn(
        conn: &rusqlite::Connection,
        app_type: &AppType,
        proxy_id: Option<&str>,
        local_id: Option<&str>,
    ) -> Result<Option<Provider>, AppError> {
        static QUERY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
            format!(
                "{PROVIDER_SELECT}
                 WHERE app_type = ?1 AND id = COALESCE(
                     (SELECT id FROM providers WHERE app_type = ?1 AND id = ?2),
                     (SELECT id FROM providers WHERE app_type = ?1 AND id = ?3),
                     (SELECT id FROM providers WHERE app_type = ?1 AND is_current = 1 LIMIT 1)
                 )"
            )
        });
        let current = conn
            .prepare_cached(&QUERY)?
            .query_row(params![app_type, proxy_id, local_id], |row| {
                super::read_row(row, row_to_provider)
            })
            .optional()?;
        match current {
            Some(Ok(provider)) => Ok(Some(provider)),
            Some(Err(entry)) => {
                log::warn!(
                    "故障转移: 跳过读不出来的当前供应商 {}: {}",
                    entry.id,
                    entry.error
                );
                Ok(None)
            }
            None => Ok(None),
        }
    }

    /// 路由只加载故障转移队列；端点一次批量读取，避免每张卡再查一次。
    pub(super) fn load_providers(
        &self,
        app_type: &AppType,
        failover_only: bool,
    ) -> Result<Rows<Provider>, AppError> {
        let conn = lock_conn!(self.conn);
        Self::load_providers_on_conn(&conn, app_type, failover_only)
    }

    pub(super) fn load_providers_on_conn(
        conn: &rusqlite::Connection,
        app_type: &AppType,
        failover_only: bool,
    ) -> Result<Rows<Provider>, AppError> {
        let query = if failover_only {
            format!(
                "{PROVIDER_SELECT} WHERE app_type = ?1 AND in_failover_queue = 1
                 ORDER BY COALESCE(sort_index, 999999), id ASC"
            )
        } else {
            format!(
                "{PROVIDER_SELECT} WHERE app_type = ?1
                 ORDER BY COALESCE(sort_index, 999999), created_at ASC, id ASC"
            )
        };
        let mut stmt = conn
            .prepare_cached(&query)
            .map_err(|e| AppError::Database(e.to_string()))?;

        let provider_iter = stmt
            .query_map(params![app_type], |row| {
                super::read_row(row, row_to_provider)
            })
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut providers = IndexMap::new();
        let mut unreadable = Vec::new();
        for provider_res in provider_iter {
            let mut provider = match provider_res.map_err(|e| AppError::Database(e.to_string()))? {
                Ok(provider) => provider,
                Err(entry) => {
                    unreadable.push(entry);
                    continue;
                }
            };
            if let Some(meta) = &mut provider.meta {
                // 端点表说了算，表里没有端点时也一样。
                meta.custom_endpoints.clear();
            }
            providers.insert(provider.id.clone(), provider);
        }

        if providers.is_empty() {
            return Ok(Rows {
                readable: providers,
                unreadable,
            });
        }

        let mut stmt_endpoints = conn
            .prepare_cached(
                "SELECT e.provider_id, e.url, e.added_at
             FROM provider_endpoints e
             INNER JOIN providers p ON p.id = e.provider_id AND p.app_type = e.app_type
             WHERE e.app_type = ?1 AND (?2 = 0 OR p.in_failover_queue = 1)
             ORDER BY e.added_at ASC, e.url ASC",
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        let endpoints = stmt_endpoints
            .query_map(params![app_type, failover_only], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            })
            .map_err(|e| AppError::Database(e.to_string()))?;

        for endpoint in endpoints {
            let (provider_id, url, added_at) =
                endpoint.map_err(|e| AppError::Database(e.to_string()))?;
            if let Some(meta) = providers
                .get_mut(&provider_id)
                .and_then(|provider| provider.meta.as_mut())
            {
                meta.custom_endpoints.insert(
                    url.clone(),
                    crate::settings::CustomEndpoint {
                        url,
                        added_at: added_at.unwrap_or(0),
                        last_used: None,
                    },
                );
            }
        }

        Ok(Rows {
            readable: providers,
            unreadable,
        })
    }

    pub fn get_current_provider(&self, app_type: &AppType) -> Result<Option<String>, AppError> {
        self.read_cache
            .current_provider
            .get_or_load(app_type.as_str(), || {
                self.get_current_provider_uncached(app_type)
            })
    }

    fn get_current_provider_uncached(
        &self,
        app_type: &AppType,
    ) -> Result<Option<String>, AppError> {
        let conn = lock_conn!(self.conn);
        let mut stmt = conn
            .prepare("SELECT id FROM providers WHERE app_type = ?1 AND is_current = 1 LIMIT 1")
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut rows = stmt
            .query(params![app_type])
            .map_err(|e| AppError::Database(e.to_string()))?;

        if let Some(row) = rows.next().map_err(|e| AppError::Database(e.to_string()))? {
            Ok(Some(
                row.get(0).map_err(|e| AppError::Database(e.to_string()))?,
            ))
        } else {
            Ok(None)
        }
    }

    pub fn get_provider_by_id(
        &self,
        id: &str,
        app_type: &AppType,
    ) -> Result<Option<Provider>, AppError> {
        self.read_cache
            .providers
            .get_or_load(&format!("{app_type}:{id}"), || {
                self.get_provider_by_id_uncached(id, app_type)
            })
    }

    fn get_provider_by_id_uncached(
        &self,
        id: &str,
        app_type: &AppType,
    ) -> Result<Option<Provider>, AppError> {
        let conn = lock_conn!(self.conn);
        let result = conn.query_row(
            &format!("{PROVIDER_SELECT} WHERE id = ?1 AND app_type = ?2"),
            params![id, app_type],
            row_to_provider,
        );

        match result {
            Ok(provider) => Ok(Some(provider)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(AppError::Database(e.to_string())),
        }
    }

    pub fn save_provider(&self, app_type: &AppType, provider: &Provider) -> Result<(), AppError> {
        let mut conn = lock_conn!(self.conn);
        let tx = conn
            .transaction()
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut meta_clone = provider.meta.clone().unwrap_or_default();
        let endpoints = std::mem::take(&mut meta_clone.custom_endpoints);
        let mut meta_json = serde_json::to_string(&meta_clone)
            .map_err(|e| AppError::Database(format!("Failed to serialize meta: {e}")))?;

        let existing: Option<(bool, bool, String)> = tx
            .query_row(
                "SELECT is_current, in_failover_queue, meta FROM providers WHERE id = ?1 AND app_type = ?2",
                params![provider.id, app_type],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .ok();

        let is_update = existing.is_some();
        let (is_current, in_failover_queue) = match existing {
            Some((current, queued, stored_meta)) => {
                // meta 里有 HashMap（请求头、模型路由），每次读出后键序都可能变。等价时沿用库里的
                // JSON，免得下面「无变化不更新」的条件被键序误判；字节不同才解析，平常的刷新不多花。
                if meta_json != stored_meta
                    && matches!(
                        (
                            serde_json::from_str::<serde_json::Value>(&meta_json),
                            serde_json::from_str::<serde_json::Value>(&stored_meta),
                        ),
                        (Ok(new), Ok(old)) if new == old
                    )
                {
                    meta_json = stored_meta;
                }
                (current, queued)
            }
            None => (false, provider.in_failover_queue),
        };

        if is_update {
            // 原生供应商列表刷新也走这里：没变的行不能弄脏数据库、也不能触发云同步。
            tx.execute(
                "UPDATE providers SET
                    name = ?1,
                    settings_config = ?2,
                    website_url = ?3,
                    category = ?4,
                    created_at = ?5,
                    sort_index = ?6,
                    notes = ?7,
                    icon = ?8,
                    icon_color = ?9,
                    meta = ?10,
                    is_current = ?11,
                    in_failover_queue = ?12
                WHERE id = ?13 AND app_type = ?14
                  AND (name IS NOT ?1 OR settings_config IS NOT ?2
                       OR website_url IS NOT ?3 OR category IS NOT ?4
                       OR created_at IS NOT ?5 OR sort_index IS NOT ?6
                       OR notes IS NOT ?7 OR icon IS NOT ?8 OR icon_color IS NOT ?9
                       OR meta IS NOT ?10 OR is_current IS NOT ?11
                       OR in_failover_queue IS NOT ?12)",
                params![
                    provider.name,
                    serde_json::to_string(&provider.settings_config).map_err(|e| {
                        AppError::Database(format!("Failed to serialize settings_config: {e}"))
                    })?,
                    provider.website_url,
                    provider.category,
                    provider.created_at,
                    provider.sort_index,
                    provider.notes,
                    provider.icon,
                    provider.icon_color,
                    meta_json,
                    is_current,
                    in_failover_queue,
                    provider.id,
                    app_type,
                ],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        } else {
            tx.execute(
                "INSERT INTO providers (
                    id, app_type, name, settings_config, website_url, category,
                    created_at, sort_index, notes, icon, icon_color, meta, is_current, in_failover_queue
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    provider.id,
                    app_type,
                    provider.name,
                    serde_json::to_string(&provider.settings_config)
                        .map_err(|e| AppError::Database(format!("Failed to serialize settings_config: {e}")))?,
                    provider.website_url,
                    provider.category,
                    provider.created_at,
                    provider.sort_index,
                    provider.notes,
                    provider.icon,
                    provider.icon_color,
                    meta_json,
                    is_current,
                    in_failover_queue,
                ],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;

            for (url, endpoint) in endpoints {
                tx.execute(
                    "INSERT INTO provider_endpoints (provider_id, app_type, url, added_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![provider.id, app_type, url, endpoint.added_at],
                )
                .map_err(|e| AppError::Database(e.to_string()))?;
            }
        }

        tx.commit().map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 换掉供应商的 key：同一事务里改掉库里所有引用旧 key 的地方，任一步失败都整体回滚。
    pub fn replace_provider_id(
        &self,
        app_type: &AppType,
        original_id: &str,
        provider: &Provider,
    ) -> Result<(), AppError> {
        let mut conn = lock_conn!(self.conn);
        let tx = conn
            .transaction()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let (is_current, in_failover_queue): (bool, bool) = tx
            .query_row(
                "SELECT is_current, in_failover_queue FROM providers WHERE id = ?1 AND app_type = ?2",
                params![original_id, app_type],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut meta = provider.meta.clone().unwrap_or_default();
        // 自定义端点另存一张表，下面直接改引用。
        meta.custom_endpoints.clear();
        tx.execute(
            "INSERT INTO providers (
                id, app_type, name, settings_config, website_url, category,
                created_at, sort_index, notes, icon, icon_color, meta, is_current, in_failover_queue
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                provider.id,
                app_type,
                provider.name,
                serde_json::to_string(&provider.settings_config).map_err(|e| {
                    AppError::Database(format!("Failed to serialize settings_config: {e}"))
                })?,
                provider.website_url,
                provider.category,
                provider.created_at,
                provider.sort_index,
                provider.notes,
                provider.icon,
                provider.icon_color,
                serde_json::to_string(&meta)
                    .map_err(|e| AppError::Database(format!("Failed to serialize meta: {e}")))?,
                is_current,
                in_failover_queue,
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        for sql in [
            "UPDATE provider_endpoints SET provider_id = ?1 WHERE provider_id = ?2 AND app_type = ?3",
            "UPDATE provider_health SET provider_id = ?1 WHERE provider_id = ?2 AND app_type = ?3",
        ] {
            tx.execute(sql, params![provider.id, original_id, app_type])
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        tx.execute(
            "DELETE FROM providers WHERE id = ?1 AND app_type = ?2",
            params![original_id, app_type],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        tx.commit().map_err(|e| AppError::Database(e.to_string()))
    }

    /// 一条语句删掉一个账号的全部卡（端点跟着外键一起删）。
    pub(crate) fn delete_provider_rows(
        &self,
        app_type: &AppType,
        ids: &[String],
    ) -> Result<(), AppError> {
        if ids.is_empty() {
            return Ok(());
        }
        let ids = crate::database::to_json_string(&ids)?;
        lock_conn!(self.conn).execute(
            "DELETE FROM providers WHERE app_type = ?1 AND id IN (SELECT value FROM json_each(?2))",
            params![app_type, ids],
        )?;
        Ok(())
    }

    /// 追加到列表末尾的排序号。已有的行里有没排过序的（列表把它们排在最后、彼此按添加时间）时
    /// 返回 `None`：新行也不写排序号，才会排在它们后面，不插到用户原来的卡前面。
    pub(crate) fn next_sort_index_for_app(
        &self,
        app_type: &AppType,
    ) -> Result<Option<usize>, AppError> {
        let (unsorted, max): (i64, Option<i64>) = lock_conn!(self.conn).query_row(
            "SELECT COUNT(*) - COUNT(sort_index), MAX(sort_index) FROM providers WHERE app_type = ?1",
            params![app_type],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((unsorted == 0).then(|| max.map_or(0, |max| max.max(-1) + 1) as usize))
    }

    pub fn delete_provider(&self, app_type: &AppType, id: &str) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "DELETE FROM providers WHERE id = ?1 AND app_type = ?2",
            params![id, app_type],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn set_current_provider(&self, app_type: &AppType, id: &str) -> Result<(), AppError> {
        let mut conn = lock_conn!(self.conn);
        let tx = conn
            .transaction()
            .map_err(|e| AppError::Database(e.to_string()))?;

        tx.execute(
            "UPDATE providers SET is_current = 0 WHERE app_type = ?1",
            params![app_type],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;

        tx.execute(
            "UPDATE providers SET is_current = 1 WHERE id = ?1 AND app_type = ?2",
            params![id, app_type],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;

        tx.commit().map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn update_provider_settings_config(
        &self,
        app_type: &AppType,
        provider_id: &str,
        settings_config: &serde_json::Value,
    ) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "UPDATE providers SET settings_config = ?1 WHERE id = ?2 AND app_type = ?3",
            params![
                serde_json::to_string(settings_config).map_err(|e| AppError::Database(format!(
                    "Failed to serialize settings_config: {e}"
                )))?,
                provider_id,
                app_type
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn add_custom_endpoint(
        &self,
        app_type: &AppType,
        provider_id: &str,
        url: &str,
    ) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        let added_at = chrono::Utc::now().timestamp_millis();
        conn.execute(
            "INSERT INTO provider_endpoints (provider_id, app_type, url, added_at) VALUES (?1, ?2, ?3, ?4)",
            params![provider_id, app_type, url, added_at],
        ).map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn remove_custom_endpoint(
        &self,
        app_type: &AppType,
        provider_id: &str,
        url: &str,
    ) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "DELETE FROM provider_endpoints WHERE provider_id = ?1 AND app_type = ?2 AND url = ?3",
            params![provider_id, app_type, url],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn set_omo_provider_current(
        &self,
        app_type: &AppType,
        provider_id: &str,
        category: &str,
    ) -> Result<(), AppError> {
        let mut conn = lock_conn!(self.conn);
        let tx = conn
            .transaction()
            .map_err(|e| AppError::Database(e.to_string()))?;
        tx.execute(
            "UPDATE providers SET is_current = 0 WHERE app_type = ?1 AND category = ?2",
            params![app_type, category],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        // OMO ↔ OMO Slim mutually exclusive: deactivate the opposite category
        let opposite = match category {
            "omo" => Some("omo-slim"),
            "omo-slim" => Some("omo"),
            _ => None,
        };
        if let Some(opp) = opposite {
            tx.execute(
                "UPDATE providers SET is_current = 0 WHERE app_type = ?1 AND category = ?2",
                params![app_type, opp],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        }
        let updated = tx
            .execute(
                "UPDATE providers SET is_current = 1 WHERE id = ?1 AND app_type = ?2 AND category = ?3",
                params![provider_id, app_type, category],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        if updated != 1 {
            return Err(AppError::Database(format!(
                "Failed to set {category} provider current: provider '{provider_id}' not found in app '{app_type}'"
            )));
        }
        tx.commit().map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn is_omo_provider_current(
        &self,
        app_type: &AppType,
        provider_id: &str,
        category: &str,
    ) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        match conn.query_row(
            "SELECT is_current FROM providers
             WHERE id = ?1 AND app_type = ?2 AND category = ?3",
            params![provider_id, app_type, category],
            |row| row.get(0),
        ) {
            Ok(is_current) => Ok(is_current),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(AppError::Database(e.to_string())),
        }
    }

    pub fn clear_omo_provider_current(
        &self,
        app_type: &AppType,
        provider_id: &str,
        category: &str,
    ) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "UPDATE providers SET is_current = 0
             WHERE id = ?1 AND app_type = ?2 AND category = ?3",
            params![provider_id, app_type, category],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 这一类（`omo` / `omo-slim`）全部取消启用。只改 `is_current`，不读各行存的 JSON。
    pub fn clear_omo_category_current(
        &self,
        app_type: &AppType,
        category: &str,
    ) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "UPDATE providers SET is_current = 0 WHERE app_type = ?1 AND category = ?2",
            params![app_type, category],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 这一类（`omo` / `omo-slim`）当前项的 id。只读 id，不解析各行存的 JSON。
    pub fn get_current_omo_provider_id(
        &self,
        app_type: &AppType,
        category: &str,
    ) -> Result<Option<String>, AppError> {
        let conn = lock_conn!(self.conn);
        match conn.query_row(
            "SELECT id FROM providers
             WHERE app_type = ?1 AND category = ?2 AND is_current = 1
             LIMIT 1",
            params![app_type, category],
            |row| row.get(0),
        ) {
            Ok(id) => Ok(Some(id)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(AppError::Database(e.to_string())),
        }
    }

    pub fn get_current_omo_provider(
        &self,
        app_type: &AppType,
        category: &str,
    ) -> Result<Option<Provider>, AppError> {
        let conn = lock_conn!(self.conn);
        let row_data: Result<OmoProviderRow, rusqlite::Error> = conn.query_row(
            "SELECT id, name, settings_config, category, created_at, sort_index, notes, meta
             FROM providers
             WHERE app_type = ?1 AND category = ?2 AND is_current = 1
             LIMIT 1",
            params![app_type, category],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        );

        let (id, name, settings_config_str, _row_category, created_at, sort_index, notes, meta_str) =
            match row_data {
                Ok(v) => v,
                Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
                Err(e) => return Err(AppError::Database(e.to_string())),
            };

        let settings_config = serde_json::from_str(&settings_config_str).map_err(|e| {
            AppError::Database(format!(
                "Failed to parse {category} provider settings_config (provider_id={id}): {e}"
            ))
        })?;
        let meta: crate::provider::ProviderMeta = if meta_str.trim().is_empty() {
            crate::provider::ProviderMeta::default()
        } else {
            serde_json::from_str(&meta_str).map_err(|e| {
                AppError::Database(format!(
                    "Failed to parse {category} provider meta (provider_id={id}): {e}"
                ))
            })?
        };

        Ok(Some(Provider {
            id,
            name,
            settings_config,
            website_url: None,
            category: Some(category.to_string()),
            created_at,
            sort_index,
            notes,
            meta: Some(meta),
            icon: None,
            icon_color: None,
            in_failover_queue: false,
        }))
    }
}
