//! 数据库模块 - SQLite 数据持久化
//!
//! 此模块提供应用的核心数据存储功能，包括：
//! - 供应商配置管理
//! - MCP 服务器配置
//! - 提示词管理
//! - Skills 管理
//! - 通用设置存储
//!
//! ## 架构设计
//!
//! ```text
//! database/
//! ├── mod.rs        - Database 结构体 + 初始化
//! ├── schema.rs     - 表结构定义 + Schema 迁移
//! ├── backup.rs     - SQL 导入导出 + 快照备份
//! ├── migration.rs  - JSON → SQLite 数据迁移（仅测试）
//! ├── cc_switch_migration.rs - 从桌面版数据库迁入
//! ├── read_cache.rs - 只读查询缓存
//! └── dao/          - 数据访问对象，按表分文件
//! ```

pub(crate) mod backup;
pub use backup::restore_damaged_database;
mod cc_switch_migration;
mod dao;
#[cfg(test)]
mod migration;
mod read_cache;
mod schema;

#[cfg(test)]
mod tests;

// Failover 队列项仅在 crate 内部 API 层使用
pub use dao::custom_icons::{CustomIconEntry, CUSTOM_ICONS_KEY};
pub(crate) use dao::{
    is_official_account_card_id, official_seed_for_app, FailoverQueueItem, Profile,
    UnreadableEntry, OFFICIAL_ACCOUNT_CARD_INFIX,
};

use crate::app_config::AppType;
use crate::config::get_app_config_dir;
use crate::error::AppError;
use rusqlite::{hooks::Action, Connection};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

// DAO 方法通过 impl Database 提供，无需额外导出

/// 当前 Schema 版本号
/// 每次修改表结构时递增，并在 schema.rs 中添加相应的迁移逻辑
pub(crate) const SCHEMA_VERSION: i32 = 30;

/// 设为 1（也认 true / yes / on）时，升级前备份失败也继续升级。上游用弹窗让用户选择，
/// 服务端没有弹窗；库已损坏时备份永远通不过完整性检查，需要这个出口。
pub(crate) const UPGRADE_WITHOUT_BACKUP_ENV: &str = "CC_SWITCH_WEB_UPGRADE_WITHOUT_BACKUP";

fn upgrade_without_backup_allowed() -> bool {
    std::env::var(UPGRADE_WITHOUT_BACKUP_ENV).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// Claude Desktop 官方预设供应商 ID（恢复官方配置时识别用）
pub(crate) const CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID: &str = "claude-desktop-official";

/// Codex 内置官方供应商 ID；只有这个固定条目允许复用 Codex 原生 ChatGPT 登录。
pub(crate) const CODEX_OFFICIAL_PROVIDER_ID: &str = "codex-official";

// 默认 4 KiB 页大小下，每批最多回收 2 MiB。
const VACUUM_BATCH_PAGES: u32 = 512;

/// 安全地序列化 JSON，避免 unwrap panic
pub(crate) fn to_json_string<T: Serialize>(value: &T) -> Result<String, AppError> {
    serde_json::to_string(value)
        .map_err(|e| AppError::Config(format!("JSON serialization failed: {e}")))
}

/// 获取数据库的锁，锁中毒时清理后继续使用，见 [`lock_recovering`]。
macro_rules! lock_conn {
    ($mutex:expr) => {
        $crate::database::lock_recovering(&$mutex)?
    };
}

// 导出宏供子模块使用
pub(crate) use lock_conn;

/// 持锁的任务 panic 后 `Mutex` 会中毒，之后每次 `lock()` 都失败。整个服务共用一条
/// 数据库连接，中毒后供应商切换、代理开关、停服时写回直连全都失败，只能重启进程。
/// 这里取回锁内的值，清理成功后清除中毒标记照常返回；清理失败则保持中毒并报错。
pub(crate) fn lock_recovering<T: RecoverPoisoned>(
    mutex: &Mutex<T>,
) -> Result<MutexGuard<'_, T>, AppError> {
    mutex.lock().or_else(|poisoned| {
        let mut guard = poisoned.into_inner();
        guard.recover_poisoned()?;
        mutex.clear_poison();
        log::warn!("数据库锁因持锁任务 panic 而中毒，已清理后继续使用");
        Ok(guard)
    })
}

/// 锁中毒后、继续使用锁内的值之前要做的清理。
pub(crate) trait RecoverPoisoned {
    fn recover_poisoned(&mut self) -> Result<(), AppError>;
}

impl RecoverPoisoned for Connection {
    /// rusqlite 的 `Transaction` 在 panic 展开时会自己回滚；这里兜底手写 `BEGIN` 等还停在
    /// 事务里的情况，否则之后的写入都会落进一个永远不会提交的事务。
    fn recover_poisoned(&mut self) -> Result<(), AppError> {
        if !self.is_autocommit() {
            if let Err(e) = self.execute_batch("ROLLBACK") {
                log::error!("数据库锁中毒后回滚未完成的事务失败: {e}");
            }
        }
        if self.is_autocommit() {
            Ok(())
        } else {
            Err(AppError::Database(
                "Mutex lock failed: connection is still in a transaction after poisoning".into(),
            ))
        }
    }
}

impl RecoverPoisoned for Option<crate::services::usage_stats::LogCountCache> {
    /// 只是加速用的缓存，清空后下次查询重新统计。
    fn recover_poisoned(&mut self) -> Result<(), AppError> {
        *self = None;
        Ok(())
    }
}

/// 数据库连接封装
///
/// 使用 Mutex 包装 Connection 以支持在多线程环境中共享。
/// rusqlite::Connection 本身不是 Sync 的，因此需要这层包装。
/// 各字段都是 `Arc`，克隆出来的是同一个库（[`Database::run_blocking`] 靠它把读写挪到阻塞线程）。
#[derive(Clone)]
pub struct Database {
    pub(crate) conn: Arc<Mutex<Connection>>,
    /// 代理热路径读缓存，见 `read_cache` 模块；表变更由连接钩子按表失效
    pub(crate) read_cache: Arc<read_cache::ProxyReadCache>,
    pub(crate) log_count_cache: Arc<Mutex<Option<crate::services::usage_stats::LogCountCache>>>,
    /// 每个应用的路由版本号：路由、模式、Stack、故障转移开关变更时加一，见
    /// [`Database::route_revision`]。只在进程内有效，不落库。
    // 不看启用：数组长度，每个应用一格
    pub(crate) route_revisions: Arc<[AtomicU64; AppType::ALL.len()]>,
}

fn route_revision_slot(app: &AppType) -> usize {
    // 不看启用：按固定清单找这个应用的格子
    AppType::ALL
        .iter()
        .position(|candidate| candidate == app)
        .expect("every app has a route revision slot")
}

fn register_db_change_hook(conn: &Connection, cache: Arc<read_cache::ProxyReadCache>) {
    // DELETE without WHERE normally skips row hooks. Disable only that optimization
    // for cached tables, including when a prepared DELETE statement is reused.
    let ddl_cache = cache.clone();
    let mut dropping_table = None;
    conn.authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| match context.action {
            rusqlite::hooks::AuthAction::DropTable { table_name }
            | rusqlite::hooks::AuthAction::DropTempTable { table_name } => {
                ddl_cache.invalidate_table(table_name);
                dropping_table = Some(table_name.to_owned());
                rusqlite::hooks::Authorization::Allow
            }
            // SQLite also authorizes DELETE as part of DROP TABLE. IGNORE there
            // would silently skip the DROP and break table-rebuilding migrations.
            rusqlite::hooks::AuthAction::Delete { table_name }
                if dropping_table.as_deref() == Some(table_name) =>
            {
                dropping_table = None;
                rusqlite::hooks::Authorization::Allow
            }
            rusqlite::hooks::AuthAction::Delete {
                table_name:
                    "settings"
                    | "proxy_config"
                    | "model_pricing"
                    | "providers"
                    | "provider_endpoints",
            } => rusqlite::hooks::Authorization::Ignore,
            _ => rusqlite::hooks::Authorization::Allow,
        },
    ));
    let rollback_cache = cache.clone();
    conn.rollback_hook(Some(move || rollback_cache.invalidate_all()));
    conn.update_hook(Some(
        move |action: Action, _database: &str, table: &str, _row_id: i64| match action {
            Action::SQLITE_INSERT | Action::SQLITE_UPDATE | Action::SQLITE_DELETE => {
                cache.invalidate_table(table);
                crate::services::webdav_auto_sync::notify_db_changed(table);
            }
            _ => {}
        },
    ));
}

impl Database {
    /// 请求在读取路由策略之前取这个值，这样与之重叠的策略变更不会让旧的选择带上新版本号。
    pub(crate) fn route_revision(&self, app: &AppType) -> u64 {
        self.route_revisions[route_revision_slot(app)].load(Ordering::Acquire)
    }

    pub(crate) fn advance_route_revision(&self, app: &AppType) {
        self.route_revisions[route_revision_slot(app)].fetch_add(1, Ordering::AcqRel);
    }

    /// 主库连接的 PRAGMA：WAL、`synchronous = NORMAL`、5 秒忙等待。整库替换（导入 /
    /// 恢复）之后重新设一次。
    fn configure_connection(conn: &Connection) -> Result<(), AppError> {
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -16000;",
        )
        .map_err(|e| AppError::Database(format!("Configure SQLite connection: {e}")))
    }

    fn from_connection(
        conn: Connection,
        failover_reader: Option<dao::failover::FailoverReader>,
    ) -> Self {
        let read_cache = Arc::new(read_cache::ProxyReadCache {
            failover_reader: failover_reader.map(Mutex::new),
            ..Default::default()
        });
        register_db_change_hook(&conn, read_cache.clone());
        Self {
            conn: Arc::new(Mutex::new(conn)),
            read_cache,
            log_count_cache: Arc::new(Mutex::new(None)),
            route_revisions: Arc::default(),
        }
    }

    /// Run synchronous SQLite/file work away from async executor workers.
    ///
    /// 没有 Tokio 运行时（启动早期经 `futures::executor::block_on` 调用 async DAO）时就地执行。
    pub(crate) async fn run_blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Database) -> Result<T, AppError> + Send + 'static,
    ) -> Result<T, AppError> {
        let db = self.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => runtime
                .spawn_blocking(move || work(&db))
                .await
                .map_err(|e| AppError::Database(format!("Database worker failed: {e}")))?,
            Err(_) => work(&db),
        }
    }

    /// 停止代理写入之后、进程退出之前调用：把 WAL 写回主库并截断 `-wal`。
    pub fn checkpoint_wal(&self) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        if busy != 0 {
            return Err(AppError::Database("WAL checkpoint is busy".into()));
        }
        Ok(())
    }

    /// 释放 SQLite 页缓存里不再活跃的冷页（如全量扫描、定期维护或进入轻量模式后），
    /// 避免 16 MiB 页缓存常驻物理内存。热路径配置读写已有 `ProxyReadCache` 兜底。
    pub fn shrink_memory(&self) {
        if let Ok(conn) = lock_recovering(&self.conn) {
            if let Err(e) = conn.execute_batch("PRAGMA shrink_memory;") {
                log::debug!("PRAGMA shrink_memory 失败: {e}");
            }
        }
    }

    /// 已有的库在任何写入之前：版本过新就拒绝；需要升级就先备份，备份失败返回
    /// [`AppError::PreMigrationBackup`]。没有版本号（`user_version` 为 0）的旧库同样要备份。
    fn guard_before_migration(
        conn: &Connection,
        allow_failed_backup: bool,
    ) -> Result<(), AppError> {
        let version = Self::get_user_version(conn)?;
        if version > SCHEMA_VERSION {
            return Err(AppError::Database(format!(
                "数据库版本过新（{version}），当前应用仅支持 {SCHEMA_VERSION}，请升级应用后再尝试。"
            )));
        }
        if version == SCHEMA_VERSION {
            return Ok(());
        }
        log::info!("Creating pre-migration database backup (v{version} → v{SCHEMA_VERSION})");
        match Self::backup_before_migration(conn) {
            Err(e) if allow_failed_backup => {
                log::warn!(
                    "Pre-migration backup failed, continuing because {UPGRADE_WITHOUT_BACKUP_ENV} is set: {e}"
                );
                Ok(())
            }
            result => result.map_err(|e| AppError::PreMigrationBackup(e.to_string())),
        }
    }

    /// 初始化数据库连接并创建表
    ///
    /// 数据库文件位于 `~/.cc-switch-web/cc-switch.db`。升级已有库前必须先备份成功，
    /// 否则返回 [`AppError::PreMigrationBackup`]，库保持原样；用户设置了
    /// [`UPGRADE_WITHOUT_BACKUP_ENV`] 时备份失败只记日志、继续升级。
    pub fn init() -> Result<Self, AppError> {
        cc_switch_migration::migrate_default_data_dir_if_needed()?;
        // 放在上面的迁移之后：它靠默认数据目录还不存在来判断是不是首次启动。
        #[cfg(unix)]
        crate::config::restrict_default_app_config_dir();
        let db_path = get_app_config_dir().join("cc-switch.db");
        let db_exists = db_path.exists();

        // 确保父目录存在
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| AppError::io(parent, e))?;
        }

        let conn = Connection::open(&db_path).map_err(|e| AppError::Database(e.to_string()))?;

        // 数据库包含供应商 API Key 与账号凭据，在 Unix 上始终收紧为仅属主可读写（0600）。
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) =
                std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600))
            {
                log::warn!(
                    "Failed to restrict permissions on {}: {e}",
                    db_path.display()
                );
            }
        }

        // 启用外键约束
        conn.execute("PRAGMA foreign_keys = ON;", [])
            .map_err(|e| AppError::Database(e.to_string()))?;
        if db_exists {
            // 必须在切 WAL、建表和迁移之前：备份不成或版本过新时，原库一个字节都不改。
            Self::guard_before_migration(&conn, upgrade_without_backup_allowed())?;
        } else {
            // For a brand-new database, configure incremental auto-vacuum
            // before creating any tables so no rebuild is needed later.
            conn.execute("PRAGMA auto_vacuum = INCREMENTAL;", [])
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        Self::configure_connection(&conn)?;
        // 上游 #10185：路由用单独的只读连接按 SQLite 提交感知故障转移队列变化，
        // 外部进程直接改库也能立刻生效，且检查提交不需要拿写连接的锁。
        let failover_reader = dao::failover::FailoverReader::open(&db_path)?;

        let db = Self::from_connection(conn, Some(failover_reader));
        db.create_tables()?;
        db.apply_schema_migrations()?;
        if let Err(e) = db.ensure_incremental_auto_vacuum() {
            log::warn!("Failed to ensure incremental auto-vacuum: {e}");
        }
        db.ensure_model_pricing_seeded()?;
        if let Err(e) = crate::services::model_pricing::sync_local_model_pricing(&db) {
            log::warn!("Failed to sync local model pricing file: {e}");
        }

        // 日志归档 / 清理与空间回收由 periodic_backup_if_needed 在启动恢复之后、
        // 阻塞线程池里做（web_server::spawn_periodic_maintenance）。放在这里会拖慢服务启动，
        // 还会和启动维护重复做一遍。

        Ok(db)
    }

    /// 创建内存数据库（用于测试）
    #[cfg(test)]
    pub fn memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory().map_err(|e| AppError::Database(e.to_string()))?;

        // 启用外键约束
        conn.execute("PRAGMA foreign_keys = ON;", [])
            .map_err(|e| AppError::Database(e.to_string()))?;
        conn.execute("PRAGMA auto_vacuum = INCREMENTAL;", [])
            .map_err(|e| AppError::Database(e.to_string()))?;
        Self::configure_connection(&conn)?;

        let db = Self::from_connection(conn, None);
        db.create_tables()?;
        db.ensure_model_pricing_seeded()?;

        Ok(db)
    }

    pub(crate) fn get_auto_vacuum_mode(conn: &Connection) -> Result<i32, AppError> {
        conn.query_row("PRAGMA auto_vacuum;", [], |row| row.get(0))
            .map_err(|e| AppError::Database(format!("读取 auto_vacuum 失败: {e}")))
    }

    /// 每批独立提交并释放连接锁，前台查询不必等待整个空闲页列表清空。
    /// 用启动本轮时的空闲页数确定批数上限，避免并发删除让维护一直跑下去。
    /// 如果中途退出，下次启动按剩余空闲页继续。
    fn incremental_vacuum_in_batches(
        connection: &Mutex<Connection>,
        mut between_batches: impl FnMut(),
    ) -> Result<(), AppError> {
        let pages: u32 =
            lock_recovering(connection)?
                .query_row("PRAGMA freelist_count", [], |row| row.get(0))?;
        let sql = format!("PRAGMA incremental_vacuum({VACUUM_BATCH_PAGES})");
        for batch in 0..pages.div_ceil(VACUUM_BATCH_PAGES) {
            if batch > 0 {
                between_batches();
            }
            let conn = lock_recovering(connection)?;
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = stmt.query([])?;
            // 每释放一页产出一行；execute_batch 只 step 一次，只能回收 1 页。
            let mut reclaimed = 0;
            while rows.next()?.is_some() {
                reclaimed += 1;
            }
            if reclaimed < VACUUM_BATCH_PAGES {
                break;
            }
        }
        Ok(())
    }

    fn has_user_tables(conn: &Connection) -> Result<bool, AppError> {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                [],
                |row| row.get(0),
            )
            .map_err(|e| AppError::Database(format!("读取表数量失败: {e}")))?;
        Ok(count > 0)
    }

    pub(crate) fn ensure_incremental_auto_vacuum_on_conn(
        conn: &Connection,
    ) -> Result<bool, AppError> {
        let mode = Self::get_auto_vacuum_mode(conn)?;
        if mode == 2 {
            return Ok(false);
        }

        let has_tables = Self::has_user_tables(conn)?;
        conn.execute("PRAGMA auto_vacuum = INCREMENTAL;", [])
            .map_err(|e| AppError::Database(format!("设置 auto_vacuum 失败: {e}")))?;

        if !has_tables {
            return Ok(false);
        }

        conn.execute("VACUUM;", [])
            .map_err(|e| AppError::Database(format!("执行 VACUUM 失败: {e}")))?;
        conn.execute("PRAGMA foreign_keys = ON;", [])
            .map_err(|e| AppError::Database(format!("恢复 foreign_keys 失败: {e}")))?;
        Ok(true)
    }

    pub(crate) fn ensure_incremental_auto_vacuum(&self) -> Result<bool, AppError> {
        let mode = {
            let conn = lock_conn!(self.conn);
            Self::get_auto_vacuum_mode(&conn)?
        };
        if mode == 2 {
            return Ok(false);
        }

        let has_tables = {
            let conn = lock_conn!(self.conn);
            Self::has_user_tables(&conn)?
        };
        if has_tables {
            log::info!(
                "Detected auto_vacuum={mode}, rebuilding database to enable incremental vacuum"
            );
            self.backup_database_file()?;
        }

        let rebuilt = {
            let conn = lock_conn!(self.conn);
            Self::ensure_incremental_auto_vacuum_on_conn(&conn)?
        };

        if rebuilt {
            log::info!("Incremental auto-vacuum enabled after database rebuild");
        } else {
            log::info!("Incremental auto-vacuum configured for new database");
        }

        Ok(rebuilt)
    }
}

#[cfg(all(test, unix))]
mod permission_tests {
    use super::Database;
    use crate::test_support::TempUserHome;
    use serial_test::serial;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    #[serial]
    fn database_init_restricts_db_file_to_0600_on_unix() {
        let _home = TempUserHome::new();
        let db = Database::init().expect("Database::init");
        let db_path = crate::config::get_app_config_dir().join("cc-switch.db");
        let mode = std::fs::metadata(&db_path)
            .expect("db metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o600,
            "cc-switch.db contains credentials and must be 0600 on Unix, got {mode:o}"
        );
        // WAL 侧车文件里同样是库内容，SQLite 按主库文件的权限创建
        db.set_setting("permission_probe", "1").expect("write");
        for sidecar in ["cc-switch.db-wal", "cc-switch.db-shm"] {
            let path = db_path.with_file_name(sidecar);
            let mode = std::fs::metadata(&path)
                .unwrap_or_else(|e| panic!("{sidecar} metadata: {e}"))
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "{sidecar} must be 0600 on Unix, got {mode:o}");
        }
    }
}
