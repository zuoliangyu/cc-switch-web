//! MCP 服务器数据访问对象
//!
//! 提供 MCP 服务器的 CRUD 操作。

use super::{Rows, UnreadableEntry};
use crate::app_config::{AppType, McpApps, McpServer};
use crate::database::{lock_conn, Database};
use crate::error::AppError;
use indexmap::IndexMap;
use rusqlite::{params, OptionalExtension, Row};

const MCP_SERVER_SELECT: &str =
    "SELECT id, name, server_config, description, homepage, docs, tags, enabled_claude, enabled_codex, enabled_gemini, enabled_grokbuild, enabled_opencode, enabled_hermes, enabled_mcode, enabled_pi, enabled_kimi, enabled_agy, enabled_omp, enabled_dsh, enabled_copilot, enabled_workbuddy, enabled_codebuddy, enabled_zcode, enabled_qoder, enabled_stepcode FROM mcp_servers";

fn row_to_mcp_server(row: &Row<'_>) -> rusqlite::Result<(String, McpServer)> {
    let id: String = row.get(0)?;
    // JSON 列读不出来时报错点名，不换成默认值（上游 fca6b1bb）。
    let entry = format!("MCP 服务器 {id}");
    let server = super::json_column(row, 2, &entry)?;
    let tags = super::json_column(row, 6, &entry)?;
    Ok((
        id.clone(),
        McpServer {
            id,
            name: row.get(1)?,
            server,
            description: row.get(3)?,
            homepage: row.get(4)?,
            docs: row.get(5)?,
            tags,
            apps: McpApps {
                claude: row.get(7)?,
                codex: row.get(8)?,
                gemini: row.get(9)?,
                grokbuild: row.get(10)?,
                opencode: row.get(11)?,
                hermes: row.get(12)?,
                mcode: row.get(13)?,
                pi: row.get(14)?,
                kimi: row.get(15)?,
                agy: row.get(16)?,
                omp: row.get(17)?,
                dsh: row.get(18)?,
                copilot: row.get(19)?,
                workbuddy: row.get(20)?,
                codebuddy: row.get(21)?,
                zcode: row.get(22)?,
                qoder: row.get(23)?,
                stepcode: row.get(24)?,
            },
        },
    ))
}

/// 应用对应的 `enabled_*` 列；Claude Desktop、OpenClaw 在库里没有 MCP 标志（上游 52497306）。
fn mcp_flag_column(app: &AppType) -> Option<&'static str> {
    match app {
        AppType::Claude => Some("enabled_claude"),
        AppType::Codex => Some("enabled_codex"),
        AppType::Gemini => Some("enabled_gemini"),
        AppType::GrokBuild => Some("enabled_grokbuild"),
        AppType::OpenCode => Some("enabled_opencode"),
        AppType::Hermes => Some("enabled_hermes"),
        AppType::Mcode => Some("enabled_mcode"),
        AppType::Pi => Some("enabled_pi"),
        AppType::Kimi => Some("enabled_kimi"),
        AppType::Agy => Some("enabled_agy"),
        AppType::Omp => Some("enabled_omp"),
        AppType::Dsh => Some("enabled_dsh"),
        AppType::Copilot => Some("enabled_copilot"),
        AppType::WorkBuddy => Some("enabled_workbuddy"),
        AppType::Codebuddy => Some("enabled_codebuddy"),
        AppType::ZCode => Some("enabled_zcode"),
        AppType::Qoder => Some("enabled_qoder"),
        AppType::StepCode => Some("enabled_stepcode"),
        AppType::ClaudeDesktop | AppType::OpenClaw => None,
    }
}

impl Database {
    /// 获取所有 MCP 服务器。一行读不出来就整体报错（见 [`super::Rows::into_strict`]）；
    /// 只展示、不写的地方用 [`Self::get_mcp_server_rows`]。非测试代码已全部按上游改用
    /// 可读 / 按 id 读取，这里只留给用例。
    #[cfg(test)]
    pub fn get_all_mcp_servers(&self) -> Result<IndexMap<String, McpServer>, AppError> {
        self.get_mcp_server_rows()?.into_strict()
    }

    /// 能读的 MCP 服务器照常返回，读不出来的单独列出。
    pub fn get_mcp_server_rows(&self) -> Result<Rows<McpServer>, AppError> {
        let conn = lock_conn!(self.conn);
        let mut stmt = conn
            .prepare(&format!("{MCP_SERVER_SELECT} ORDER BY name ASC, id ASC"))
            .map_err(|e| AppError::Database(e.to_string()))?;

        let server_iter = stmt
            .query_map([], |row| super::read_row(row, row_to_mcp_server))
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut rows = Rows {
            readable: IndexMap::new(),
            unreadable: Vec::new(),
        };
        for server_res in server_iter {
            match server_res.map_err(|e| AppError::Database(e.to_string()))? {
                Ok((id, server)) => {
                    rows.readable.insert(id, server);
                }
                Err(entry) => rows.unreadable.push(entry),
            }
        }
        Ok(rows)
    }

    /// 这一行在库里、但存的 JSON 读不出来。
    pub fn get_unreadable_mcp_server(&self, id: &str) -> Result<Option<UnreadableEntry>, AppError> {
        let conn = lock_conn!(self.conn);
        let result = conn
            .query_row(
                &format!("{MCP_SERVER_SELECT} WHERE id = ?1"),
                params![id],
                |row| super::read_row(row, row_to_mcp_server),
            )
            .optional()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(result.and_then(Result::err))
    }

    /// 给某个应用开着的 MCP 服务器 id。只读布尔列、不解码 JSON，所以存坏的行也能判断归属
    /// （上游 52497306）。
    pub fn mcp_server_ids_enabled_for(&self, app: &AppType) -> Result<Vec<String>, AppError> {
        let Some(column) = mcp_flag_column(app) else {
            return Ok(Vec::new());
        };
        let conn = lock_conn!(self.conn);
        // `column` 只来自 `mcp_flag_column` 的固定列表。
        let mut stmt = conn
            .prepare(&format!("SELECT id FROM mcp_servers WHERE {column} <> 0"))
            .map_err(|e| AppError::Database(e.to_string()))?;
        let ids = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| AppError::Database(e.to_string()))?
            .collect::<Result<_, _>>()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(ids)
    }

    /// 原子更新单个应用列，避免并发开关用陈旧整行快照互相覆盖。更新与读回在同一事务里，
    /// 读不回来（存的 JSON 坏了）就回滚这次开关（上游 fca6b1bb）。
    pub fn update_mcp_server_app_enabled(
        &self,
        id: &str,
        app: &AppType,
        enabled: bool,
    ) -> Result<Option<McpServer>, AppError> {
        let mut conn = lock_conn!(self.conn);
        let conn = conn
            .transaction()
            .map_err(|e| AppError::Database(e.to_string()))?;
        if let Some(column) = mcp_flag_column(app) {
            // `column` 只来自 `mcp_flag_column` 的固定列表。
            let affected = conn
                .execute(
                    &format!("UPDATE mcp_servers SET {column} = ?1 WHERE id = ?2"),
                    params![enabled, id],
                )
                .map_err(|e| AppError::Database(e.to_string()))?;
            if affected == 0 {
                return Ok(None);
            }
        }

        let server = conn
            .query_row(
                &format!("{MCP_SERVER_SELECT} WHERE id = ?1"),
                params![id],
                |row| row_to_mcp_server(row).map(|(_, server)| server),
            )
            .optional()
            .map_err(|e| AppError::Database(e.to_string()))?;
        conn.commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(server)
    }

    /// 保存 MCP 服务器
    pub fn save_mcp_server(&self, server: &McpServer) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "INSERT OR REPLACE INTO mcp_servers (
                id, name, server_config, description, homepage, docs, tags,
                enabled_claude, enabled_codex, enabled_gemini, enabled_grokbuild, enabled_opencode, enabled_hermes, enabled_mcode, enabled_pi, enabled_kimi, enabled_agy, enabled_omp, enabled_dsh, enabled_copilot, enabled_workbuddy, enabled_codebuddy, enabled_zcode, enabled_qoder, enabled_stepcode
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)",
            params![
                server.id,
                server.name,
                serde_json::to_string(&server.server).map_err(|e| AppError::Database(format!(
                    "Failed to serialize server config: {e}"
                )))?,
                server.description,
                server.homepage,
                server.docs,
                serde_json::to_string(&server.tags)
                    .map_err(|e| AppError::Database(format!("Failed to serialize tags: {e}")))?,
                server.apps.claude,
                server.apps.codex,
                server.apps.gemini,
                server.apps.grokbuild,
                server.apps.opencode,
                server.apps.hermes,
                server.apps.mcode,
                server.apps.pi,
                server.apps.kimi,
                server.apps.agy,
                server.apps.omp,
                server.apps.dsh,
                server.apps.copilot,
                server.apps.workbuddy,
                server.apps.codebuddy,
                server.apps.zcode,
                server.apps.qoder,
                server.apps.stepcode,
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 删除 MCP 服务器
    pub fn delete_mcp_server(&self, id: &str) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute("DELETE FROM mcp_servers WHERE id = ?1", params![id])
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Barrier};
    use std::thread;

    fn test_server() -> McpServer {
        McpServer {
            id: "shared-server".to_string(),
            name: "Shared Server".to_string(),
            server: json!({ "command": "echo", "args": ["hello"] }),
            apps: McpApps {
                gemini: true,
                ..McpApps::default()
            },
            description: Some("description".to_string()),
            homepage: None,
            docs: None,
            tags: vec!["shared".to_string()],
        }
    }

    #[test]
    fn app_flag_update_preserves_other_flags() {
        let db = Database::memory().expect("create memory db");
        db.save_mcp_server(&test_server()).expect("seed server");

        let updated = db
            .update_mcp_server_app_enabled("shared-server", &AppType::Claude, true)
            .expect("enable Claude")
            .expect("server exists");

        assert!(updated.apps.claude);
        assert!(updated.apps.gemini);
    }

    #[test]
    fn concurrent_app_flag_updates_do_not_lose_each_other() {
        let db = Arc::new(Database::memory().expect("create memory db"));
        db.save_mcp_server(&test_server()).expect("seed server");
        let barrier = Arc::new(Barrier::new(3));
        let handles = [AppType::Claude, AppType::Codex].map(|app| {
            let db = Arc::clone(&db);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                db.update_mcp_server_app_enabled("shared-server", &app, true)
                    .expect("update flag");
            })
        });

        barrier.wait();
        for handle in handles {
            handle.join().expect("join toggle");
        }

        let stored = db
            .get_all_mcp_servers()
            .expect("read servers")
            .shift_remove("shared-server")
            .expect("stored server");
        assert!(stored.apps.claude);
        assert!(stored.apps.codex);
        assert!(stored.apps.gemini);
    }

    #[test]
    fn pi_mcp_flag_round_trips_through_the_database() {
        let db = Database::memory().expect("create memory db");
        db.save_mcp_server(&test_server()).expect("seed server");
        let returned = db
            .update_mcp_server_app_enabled("shared-server", &AppType::Pi, true)
            .expect("toggle pi")
            .expect("server exists");
        assert!(returned.apps.pi);
        assert!(db.get_all_mcp_servers().unwrap()["shared-server"].apps.pi);
    }

    #[test]
    fn unreadable_stored_server_config_is_reported_and_left_untouched() {
        let db = Database::memory().unwrap();
        db.save_mcp_server(&test_server()).unwrap();
        let read_raw = |db: &Database| -> (String, String) {
            db.conn
                .lock()
                .unwrap()
                .query_row(
                    "SELECT server_config, tags FROM mcp_servers WHERE id = 'shared-server'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap()
        };
        db.conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE mcp_servers SET server_config = '{\"command\":' WHERE id = 'shared-server'",
                [],
            )
            .unwrap();
        let stored = read_raw(&db);

        let error = db.get_all_mcp_servers().unwrap_err().to_string();
        assert!(
            error.contains("shared-server") && error.contains("server_config"),
            "{error}"
        );
        assert_eq!(read_raw(&db), stored);
    }
}
