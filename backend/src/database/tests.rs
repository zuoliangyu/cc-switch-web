//! 数据库模块测试
//!
//! 包含 Schema 迁移和基本功能的测试。

use super::*;
use crate::app_config::{AppType, MultiAppConfig};
use crate::provider::{Provider, ProviderManager};
use indexmap::IndexMap;
use rusqlite::{params, Connection};
use serde_json::json;
use std::collections::HashMap;
use tempfile::NamedTempFile;

// Startup must reject a database created by a newer app before create_tables
// changes even one schema object. Test only uses a synthetic SQLite file.
#[test]
#[serial_test::serial]
fn database_init_rejects_future_version_before_any_schema_write() -> Result<(), AppError> {
    struct RestoreTestHome(Option<std::ffi::OsString>);
    impl Drop for RestoreTestHome {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
        }
    }

    let temp = tempfile::tempdir().expect("synthetic future-version home");
    let _restore = RestoreTestHome(std::env::var_os("CC_SWITCH_TEST_HOME"));
    std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
    let config_dir = crate::config::get_app_config_dir();
    assert!(config_dir.starts_with(temp.path()));
    std::fs::create_dir_all(&config_dir).expect("create synthetic config");
    let db_path = config_dir.join("cc-switch.db");
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "CREATE TABLE future_only_sentinel (marker TEXT NOT NULL);\
         INSERT INTO future_only_sentinel VALUES ('preserve-newer-data');",
    )?;
    Database::set_user_version(&conn, SCHEMA_VERSION + 1)?;
    drop(conn);
    let original = std::fs::read(&db_path).expect("read original database");

    // 「不备份继续」只管备份失败，不能让过新的库通过。
    let _env = crate::test_support::EnvVars::new().set(UPGRADE_WITHOUT_BACKUP_ENV, "1");
    let rejected = Database::init();
    assert!(
        rejected.is_err(),
        "unsupported future schema must be rejected"
    );
    assert_eq!(std::fs::read(&db_path).expect("reread database"), original);
    assert!(!config_dir.join("backups").exists());
    let conn = Connection::open(&db_path)?;
    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION + 1);
    assert!(
        !Database::table_exists(&conn, "providers")?,
        "future-version startup must not create even normal app tables"
    );
    let marker: String = conn.query_row("SELECT marker FROM future_only_sentinel", [], |row| {
        row.get(0)
    })?;
    assert_eq!(marker, "preserve-newer-data");
    Ok(())
}

// An upgrade safety backup must capture committed rows still living in the
// source database's WAL, not merely the checkpointed main .db image.
#[test]
#[serial_test::serial]
fn pre_migration_backup_wal_rows_remain_recoverable() -> Result<(), AppError> {
    struct RestoreTestHome(Option<std::ffi::OsString>);
    impl Drop for RestoreTestHome {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
        }
    }

    let temp = tempfile::tempdir().expect("synthetic WAL database home");
    let _restore = RestoreTestHome(std::env::var_os("CC_SWITCH_TEST_HOME"));
    std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
    let config_dir = crate::config::get_app_config_dir();
    assert!(config_dir.starts_with(temp.path()));
    std::fs::create_dir_all(&config_dir).expect("create synthetic config");
    let db_path = config_dir.join("cc-switch.db");

    // Keep this writer connection open: its committed sentinel must still be
    // available in the WAL when Database::init takes the safety snapshot.
    let conn = Connection::open(&db_path)?;
    let journal_mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    Database::create_tables_on_conn(&conn)?;
    conn.execute_batch("ALTER TABLE mcp_servers DROP COLUMN enabled_omp; ALTER TABLE mcp_servers DROP COLUMN enabled_dsh; ALTER TABLE skills DROP COLUMN enabled_dsh;")?;
    conn.execute(
        "INSERT INTO mcp_servers (id, name, server_config) VALUES (?1, ?2, ?3)",
        params!["wal-safety-sentinel", "committed-in-wal", "{}"],
    )?;
    // Web v19（上游 v22）：还没有 omp、dsh 列。
    Database::set_user_version(&conn, 19)?;
    assert!(
        db_path.with_file_name("cc-switch.db-wal").exists(),
        "fixture should retain WAL while writer connection is open"
    );

    // Block backup creation without touching a real profile or live DB.
    let backup_dir = config_dir.join("backups");
    std::fs::write(&backup_dir, b"synthetic blocked backups directory").expect("block backup");
    let refused = Database::init();
    assert!(
        refused.is_err(),
        "migration must refuse an existing WAL database when backup fails"
    );
    assert_eq!(Database::get_user_version(&conn)?, 19);
    assert!(!Database::has_column(&conn, "mcp_servers", "enabled_omp")?);
    assert!(!Database::has_column(&conn, "mcp_servers", "enabled_dsh")?);
    let before: String = conn.query_row(
        "SELECT name FROM mcp_servers WHERE id = 'wal-safety-sentinel'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(before, "committed-in-wal");

    std::fs::remove_file(&backup_dir).expect("clear synthetic obstruction");
    let upgraded = Database::init()?;
    drop(upgraded);
    let after = Connection::open(&db_path)?;
    assert_eq!(Database::get_user_version(&after)?, SCHEMA_VERSION);
    let marker: String = after.query_row(
        "SELECT name FROM mcp_servers WHERE id = 'wal-safety-sentinel'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(marker, "committed-in-wal");

    let mut found_recoverable_snapshot = false;
    for entry in std::fs::read_dir(&backup_dir).expect("list synthetic backups") {
        let path = entry.expect("backup entry").path();
        if path.extension().is_none_or(|ext| ext != "db") {
            continue;
        }
        let saved = Connection::open(&path)?;
        if Database::get_user_version(&saved)? != 19 {
            continue;
        }
        let preserved: String = saved.query_row(
            "SELECT name FROM mcp_servers WHERE id = 'wal-safety-sentinel'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(preserved, "committed-in-wal");
        assert!(!Database::has_column(&saved, "mcp_servers", "enabled_omp")?);
        assert!(!Database::has_column(&saved, "mcp_servers", "enabled_dsh")?);
        found_recoverable_snapshot = true;
    }
    assert!(
        found_recoverable_snapshot,
        "pre-migration v19 safety backup must include committed WAL rows"
    );
    Ok(())
}

const LEGACY_SCHEMA_SQL: &str = r#"
    CREATE TABLE providers (
        id TEXT NOT NULL,
        app_type TEXT NOT NULL,
        name TEXT NOT NULL,
        settings_config TEXT NOT NULL,
        PRIMARY KEY (id, app_type)
    );
    CREATE TABLE provider_endpoints (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        provider_id TEXT NOT NULL,
        app_type TEXT NOT NULL,
        url TEXT NOT NULL
    );
    CREATE TABLE mcp_servers (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        server_config TEXT NOT NULL
    );
    CREATE TABLE prompts (
        id TEXT NOT NULL,
        app_type TEXT NOT NULL,
        name TEXT NOT NULL,
        content TEXT NOT NULL,
        PRIMARY KEY (id, app_type)
    );
    CREATE TABLE skills (
        key TEXT PRIMARY KEY,
        installed BOOLEAN NOT NULL DEFAULT 0
    );
    CREATE TABLE skill_repos (
        owner TEXT NOT NULL,
        name TEXT NOT NULL,
        PRIMARY KEY (owner, name)
    );
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT
    );
"#;

// v3.8.x（schema v1）的真实表结构快照：用于验证从 v3.8.* 升级到当前版本的迁移链路
// 参考：tag v3.8.3 的 backend/src/database/schema.rs
pub(crate) const V3_8_SCHEMA_V1_SQL: &str = r#"
    CREATE TABLE providers (
        id TEXT NOT NULL,
        app_type TEXT NOT NULL,
        name TEXT NOT NULL,
        settings_config TEXT NOT NULL,
        website_url TEXT,
        category TEXT,
        created_at INTEGER,
        sort_index INTEGER,
        notes TEXT,
        icon TEXT,
        icon_color TEXT,
        meta TEXT NOT NULL DEFAULT '{}',
        is_current BOOLEAN NOT NULL DEFAULT 0,
        PRIMARY KEY (id, app_type)
    );
    CREATE TABLE provider_endpoints (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        provider_id TEXT NOT NULL,
        app_type TEXT NOT NULL,
        url TEXT NOT NULL,
        added_at INTEGER,
        FOREIGN KEY (provider_id, app_type) REFERENCES providers(id, app_type) ON DELETE CASCADE
    );
    CREATE TABLE mcp_servers (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        server_config TEXT NOT NULL,
        description TEXT,
        homepage TEXT,
        docs TEXT,
        tags TEXT NOT NULL DEFAULT '[]',
        enabled_claude BOOLEAN NOT NULL DEFAULT 0,
        enabled_codex BOOLEAN NOT NULL DEFAULT 0,
        enabled_gemini BOOLEAN NOT NULL DEFAULT 0
    );
    CREATE TABLE prompts (
        id TEXT NOT NULL,
        app_type TEXT NOT NULL,
        name TEXT NOT NULL,
        content TEXT NOT NULL,
        description TEXT,
        enabled BOOLEAN NOT NULL DEFAULT 1,
        created_at INTEGER,
        updated_at INTEGER,
        PRIMARY KEY (id, app_type)
    );
    CREATE TABLE skills (
        key TEXT PRIMARY KEY,
        installed BOOLEAN NOT NULL DEFAULT 0,
        installed_at INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE skill_repos (
        owner TEXT NOT NULL,
        name TEXT NOT NULL,
        branch TEXT NOT NULL DEFAULT 'main',
        enabled BOOLEAN NOT NULL DEFAULT 1,
        PRIMARY KEY (owner, name)
    );
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT
    );
"#;

#[derive(Debug)]
struct ColumnInfo {
    r#type: String,
    notnull: i64,
    default: Option<String>,
}

fn get_column_info(conn: &Connection, table: &str, column: &str) -> ColumnInfo {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info(\"{table}\");"))
        .expect("prepare pragma");
    let mut rows = stmt.query([]).expect("query pragma");
    while let Some(row) = rows.next().expect("read row") {
        let column_name: String = row.get(1).expect("name");
        if column_name.eq_ignore_ascii_case(column) {
            return ColumnInfo {
                r#type: row.get::<_, String>(2).expect("type"),
                notnull: row.get::<_, i64>(3).expect("notnull"),
                default: row.get::<_, Option<String>>(4).ok().flatten(),
            };
        }
    }
    panic!("column {table}.{column} not found");
}

fn normalize_default(default: &Option<String>) -> Option<String> {
    default
        .as_ref()
        .map(|s| s.trim_matches('\'').trim_matches('"').to_string())
}

#[test]
fn schema_migration_sets_user_version_when_missing() {
    let conn = Connection::open_in_memory().expect("open memory db");

    Database::create_tables_on_conn(&conn).expect("create tables");
    assert_eq!(
        Database::get_user_version(&conn).expect("read version before"),
        0
    );

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migration");

    assert_eq!(
        Database::get_user_version(&conn).expect("read version after"),
        SCHEMA_VERSION
    );
}

#[test]
fn schema_migration_rejects_future_version() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::set_user_version(&conn, SCHEMA_VERSION + 1).expect("set future version");

    let err =
        Database::apply_schema_migrations_on_conn(&conn).expect_err("should reject higher version");
    assert!(
        err.to_string().contains("数据库版本过新"),
        "unexpected error: {err}"
    );
}

#[test]
fn schema_migration_accepts_latest_previous_version_on_current_schema() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::set_user_version(&conn, SCHEMA_VERSION - 1).expect("set previous version");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migration from latest step");

    assert_eq!(
        Database::get_user_version(&conn).expect("read version after"),
        SCHEMA_VERSION
    );
}

/// Web v28 -> v29（上游 80bbfbc0 的 v29 -> v30）：重建 `proxy_config` 让 CHECK 收下 agy，
/// 补上 agy 这一行，已有的行原样保留。
#[test]
fn migrate_v28_to_v29_adds_agy_proxy_row_and_preserves_values() -> Result<(), AppError> {
    // 造一个 v28 的表：CHECK 里没有 agy，没有 agy 这一行。
    let conn = Connection::open_in_memory()?;
    Database::create_tables_on_conn(&conn)?;
    let ddl: String = conn.query_row(
        "SELECT sql FROM sqlite_master WHERE name = 'proxy_config'",
        [],
        |row| row.get(0),
    )?;
    conn.execute("DELETE FROM proxy_config WHERE app_type = 'agy'", [])?;
    conn.execute("ALTER TABLE proxy_config RENAME TO proxy_config_old", [])?;
    conn.execute(&ddl.replace(",'agy'", ""), [])?;
    conn.execute(
        "INSERT INTO proxy_config SELECT * FROM proxy_config_old",
        [],
    )?;
    conn.execute("DROP TABLE proxy_config_old", [])?;
    assert!(conn
        .execute("INSERT INTO proxy_config (app_type) VALUES ('agy')", [])
        .is_err());
    conn.execute(
        "UPDATE proxy_config SET auto_failover_enabled = 1, max_retries = 7 WHERE app_type = 'gemini'",
        [],
    )?;
    Database::set_user_version(&conn, 28)?;

    Database::apply_schema_migrations_on_conn(&conn)?;

    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION);
    let agy: (i64, i64) = conn.query_row(
        "SELECT enabled, auto_failover_enabled FROM proxy_config WHERE app_type = 'agy'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(agy, (0, 0));
    let gemini: (i64, i64) = conn.query_row(
        "SELECT auto_failover_enabled, max_retries FROM proxy_config WHERE app_type = 'gemini'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(gemini, (1, 7));
    Ok(())
}

#[test]
fn schema_v12_adds_grokbuild_skill_and_mcp_flags() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(
        "CREATE TABLE mcp_servers (
            id TEXT PRIMARY KEY,
            enabled_codex BOOLEAN NOT NULL DEFAULT 0
        );
        CREATE TABLE skills (
            id TEXT PRIMARY KEY,
            enabled_codex BOOLEAN NOT NULL DEFAULT 0
        );",
    )
    .expect("create v11 tables");
    conn.execute(
        "INSERT INTO mcp_servers (id, enabled_codex) VALUES ('mcp-1', 1)",
        [],
    )
    .expect("seed mcp");
    conn.execute(
        "INSERT INTO skills (id, enabled_codex) VALUES ('skill-1', 1)",
        [],
    )
    .expect("seed skill");
    Database::set_user_version(&conn, 11).expect("set v11");

    Database::apply_schema_migrations_on_conn(&conn).expect("migrate to v12");

    assert!(Database::has_column(&conn, "mcp_servers", "enabled_grokbuild").unwrap());
    assert!(Database::has_column(&conn, "skills", "enabled_grokbuild").unwrap());
    let mcp: (i64, i64) = conn
        .query_row(
            "SELECT enabled_codex, enabled_grokbuild FROM mcp_servers WHERE id = 'mcp-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let skill: (i64, i64) = conn
        .query_row(
            "SELECT enabled_codex, enabled_grokbuild FROM skills WHERE id = 'skill-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(mcp, (1, 0));
    assert_eq!(skill, (1, 0));
}

/// 上游 06082e18 的 v18 -> v19 在 Web 版本链中对应 v15 -> v16。
#[test]
fn schema_v16_adds_mcode_skill_and_mcp_flags() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(
        "CREATE TABLE mcp_servers (
            id TEXT PRIMARY KEY,
            enabled_codex BOOLEAN NOT NULL DEFAULT 0
        );
        CREATE TABLE skills (
            id TEXT PRIMARY KEY,
            enabled_codex BOOLEAN NOT NULL DEFAULT 0
        );
        INSERT INTO mcp_servers (id, enabled_codex) VALUES ('mcp-1', 1);
        INSERT INTO skills (id, enabled_codex) VALUES ('skill-1', 1);",
    )
    .expect("create v15 tables");
    Database::set_user_version(&conn, 15).expect("set v15");

    Database::apply_schema_migrations_on_conn(&conn).expect("migrate to v16");

    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    for table in ["mcp_servers", "skills"] {
        assert!(Database::has_column(&conn, table, "enabled_mcode").unwrap());
        let flags: (i64, i64) = conn
            .query_row(
                &format!("SELECT enabled_codex, enabled_mcode FROM {table}"),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(flags, (1, 0), "{table}");
    }
}

/// 上游 d455dd85 的 v19 -> v20 在 Web 版本链中对应 v16 -> v17。
#[test]
fn schema_v17_adds_pi_mcp_flag_and_keeps_existing_flags() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(
        "CREATE TABLE mcp_servers (
            id TEXT PRIMARY KEY,
            enabled_codex BOOLEAN NOT NULL DEFAULT 0,
            enabled_mcode BOOLEAN NOT NULL DEFAULT 0
        );
        INSERT INTO mcp_servers (id, enabled_codex, enabled_mcode) VALUES ('mcp-1', 1, 1);",
    )
    .expect("create v16 tables");
    Database::set_user_version(&conn, 16).expect("set v16");

    Database::apply_schema_migrations_on_conn(&conn).expect("migrate to v17");

    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    let values: (i64, i64, i64) = conn
        .query_row(
            "SELECT enabled_codex, enabled_mcode, enabled_pi FROM mcp_servers WHERE id = 'mcp-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(values, (1, 1, 0));
}

#[test]
fn schema_v13_adds_grokbuild_proxy_row_and_preserves_existing_values() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(
        "CREATE TABLE proxy_config (
            app_type TEXT PRIMARY KEY CHECK (app_type IN ('claude','codex','gemini')),
            enabled INTEGER NOT NULL DEFAULT 0,
            auto_failover_enabled INTEGER NOT NULL DEFAULT 0,
            max_retries INTEGER NOT NULL DEFAULT 3,
            streaming_first_byte_timeout INTEGER NOT NULL DEFAULT 60,
            streaming_idle_timeout INTEGER NOT NULL DEFAULT 120,
            non_streaming_timeout INTEGER NOT NULL DEFAULT 600,
            circuit_failure_threshold INTEGER NOT NULL DEFAULT 4,
            circuit_success_threshold INTEGER NOT NULL DEFAULT 2,
            circuit_timeout_seconds INTEGER NOT NULL DEFAULT 60,
            circuit_error_rate_threshold REAL NOT NULL DEFAULT 0.6,
            circuit_min_requests INTEGER NOT NULL DEFAULT 10
        );
        INSERT INTO proxy_config (app_type, enabled, max_retries)
        VALUES ('codex', 1, 9);",
    )
    .expect("create v12 proxy table");
    Database::set_user_version(&conn, 12).expect("set v12");

    Database::create_tables_on_conn(&conn).expect("startup table initialization");
    Database::apply_schema_migrations_on_conn(&conn).expect("migrate to v13");

    let codex: (i64, i64) = conn
        .query_row(
            "SELECT enabled, max_retries FROM proxy_config WHERE app_type = 'codex'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let grok_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM proxy_config WHERE app_type = 'grokbuild'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(codex, (1, 9));
    assert_eq!(grok_count, 1);
}

/// 上游 #10558：旧库 proxy_config 的列里有空值，重建表时原样拷进 NOT NULL 的新表，整次迁移
/// 回滚、程序起不来。两次重建（v12 -> v13、v28 -> v29）都要用列默认值兜底。
#[test]
fn proxy_config_rebuild_fills_nulls_left_in_legacy_rows() {
    for version in [12, 28] {
        let conn = Connection::open_in_memory().expect("open memory db");
        conn.execute_batch(
            r#"
            CREATE TABLE proxy_config (
                app_type TEXT PRIMARY KEY CHECK (app_type IN ('claude','codex','gemini','grokbuild')),
                proxy_enabled INTEGER,
                listen_address TEXT,
                listen_port INTEGER,
                enable_logging INTEGER,
                enabled INTEGER,
                auto_failover_enabled INTEGER,
                max_retries INTEGER,
                streaming_first_byte_timeout INTEGER,
                streaming_idle_timeout INTEGER,
                non_streaming_timeout INTEGER,
                circuit_failure_threshold INTEGER,
                circuit_success_threshold INTEGER,
                circuit_timeout_seconds INTEGER,
                circuit_error_rate_threshold REAL,
                circuit_min_requests INTEGER,
                default_cost_multiplier TEXT,
                pricing_model_source TEXT,
                live_takeover_active INTEGER,
                created_at TEXT,
                updated_at TEXT
            );
            INSERT INTO proxy_config (app_type, max_retries) VALUES ('claude', 5);
            "#,
        )
        .expect("seed proxy_config with nulls");
        Database::set_user_version(&conn, version).expect("set user_version");

        Database::apply_schema_migrations_on_conn(&conn)
            .unwrap_or_else(|err| panic!("upgrade v{version} database: {err}"));
        assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);

        let (multiplier, source, port, retries): (String, String, i64, i64) = conn
            .query_row(
                "SELECT default_cost_multiplier, pricing_model_source, listen_port, max_retries
                 FROM proxy_config WHERE app_type = 'claude'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("read migrated claude row");
        assert_eq!(multiplier, "1");
        assert_eq!(source, "response");
        assert_eq!(port, 15721);
        assert_eq!(retries, 5, "non-null values are kept");
        let agy_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM proxy_config WHERE app_type = 'agy'",
                [],
                |row| row.get(0),
            )
            .expect("count agy rows");
        assert_eq!(agy_rows, 1);
    }
}

#[test]
fn schema_migration_from_v7_preserves_skills_columns() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::set_user_version(&conn, 7).expect("set user_version=7");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations from v7 to current");

    assert_eq!(
        Database::get_user_version(&conn).expect("version after migration"),
        SCHEMA_VERSION
    );
    assert!(
        Database::has_column(&conn, "skills", "content_hash").expect("check content_hash"),
        "skills.content_hash should remain available"
    );
    assert!(
        Database::has_column(&conn, "skills", "updated_at").expect("check updated_at"),
        "skills.updated_at should remain available"
    );
    assert!(
        Database::has_column(&conn, "skills", "enabled_hermes").expect("check enabled_hermes"),
        "skills.enabled_hermes should be added by v9->v10 migration"
    );
    assert!(
        Database::has_column(&conn, "mcp_servers", "enabled_hermes")
            .expect("check mcp_servers.enabled_hermes"),
        "mcp_servers.enabled_hermes should be added by v9->v10 migration"
    );
}

#[test]
fn schema_migration_adds_missing_columns_for_providers() {
    let conn = Connection::open_in_memory().expect("open memory db");

    // 创建旧版 providers 表，缺少新增列
    conn.execute_batch(LEGACY_SCHEMA_SQL)
        .expect("seed old schema");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    // 验证关键新增列已补齐
    for (table, column) in [
        ("providers", "meta"),
        ("providers", "is_current"),
        ("provider_endpoints", "added_at"),
        ("mcp_servers", "enabled_gemini"),
        ("prompts", "updated_at"),
        ("skills", "installed_at"),
        ("skill_repos", "enabled"),
    ] {
        assert!(
            Database::has_column(&conn, table, column).expect("check column"),
            "{table}.{column} should exist after migration"
        );
    }

    // 验证 meta 列约束保持一致
    let meta = get_column_info(&conn, "providers", "meta");
    assert_eq!(meta.notnull, 1, "meta should be NOT NULL");
    assert_eq!(
        normalize_default(&meta.default).as_deref(),
        Some("{}"),
        "meta default should be '{{}}'"
    );

    assert_eq!(
        Database::get_user_version(&conn).expect("version after migration"),
        SCHEMA_VERSION
    );
}

#[test]
fn schema_migration_aligns_column_defaults_and_types() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(LEGACY_SCHEMA_SQL)
        .expect("seed old schema");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    let is_current = get_column_info(&conn, "providers", "is_current");
    assert_eq!(is_current.r#type, "BOOLEAN");
    assert_eq!(is_current.notnull, 1);
    assert_eq!(normalize_default(&is_current.default).as_deref(), Some("0"));

    let tags = get_column_info(&conn, "mcp_servers", "tags");
    assert_eq!(tags.r#type, "TEXT");
    assert_eq!(tags.notnull, 1);
    assert_eq!(normalize_default(&tags.default).as_deref(), Some("[]"));

    let enabled = get_column_info(&conn, "prompts", "enabled");
    assert_eq!(enabled.r#type, "BOOLEAN");
    assert_eq!(enabled.notnull, 1);
    assert_eq!(normalize_default(&enabled.default).as_deref(), Some("1"));

    let installed_at = get_column_info(&conn, "skills", "installed_at");
    assert_eq!(installed_at.r#type, "INTEGER");
    assert_eq!(installed_at.notnull, 1);
    assert_eq!(
        normalize_default(&installed_at.default).as_deref(),
        Some("0")
    );

    let branch = get_column_info(&conn, "skill_repos", "branch");
    assert_eq!(branch.r#type, "TEXT");
    assert_eq!(normalize_default(&branch.default).as_deref(), Some("main"));

    let skill_repo_enabled = get_column_info(&conn, "skill_repos", "enabled");
    assert_eq!(skill_repo_enabled.r#type, "BOOLEAN");
    assert_eq!(skill_repo_enabled.notnull, 1);
    assert_eq!(
        normalize_default(&skill_repo_enabled.default).as_deref(),
        Some("1")
    );
}

#[test]
fn schema_create_tables_include_pricing_model_columns() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");

    let multiplier = get_column_info(&conn, "proxy_config", "default_cost_multiplier");
    assert_eq!(multiplier.r#type, "TEXT");
    assert_eq!(multiplier.notnull, 1);
    assert_eq!(normalize_default(&multiplier.default).as_deref(), Some("1"));

    let pricing_source = get_column_info(&conn, "proxy_config", "pricing_model_source");
    assert_eq!(pricing_source.r#type, "TEXT");
    assert_eq!(pricing_source.notnull, 1);
    assert_eq!(
        normalize_default(&pricing_source.default).as_deref(),
        Some("response")
    );

    let request_model = get_column_info(&conn, "proxy_request_logs", "request_model");
    assert_eq!(request_model.r#type, "TEXT");
    assert_eq!(request_model.notnull, 0);
}

#[test]
fn schema_migration_v4_adds_pricing_model_columns() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(
        r#"
        CREATE TABLE providers (
            id TEXT NOT NULL,
            app_type TEXT NOT NULL,
            name TEXT NOT NULL,
            settings_config TEXT NOT NULL DEFAULT '{}',
            meta TEXT NOT NULL DEFAULT '{}',
            PRIMARY KEY (id, app_type)
        );
        CREATE TABLE proxy_config (app_type TEXT PRIMARY KEY);
        CREATE TABLE proxy_request_logs (request_id TEXT PRIMARY KEY, model TEXT NOT NULL);
        CREATE TABLE mcp_servers (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            server_config TEXT NOT NULL,
            enabled_claude INTEGER NOT NULL DEFAULT 0,
            enabled_codex INTEGER NOT NULL DEFAULT 0,
            enabled_gemini INTEGER NOT NULL DEFAULT 0,
            enabled_opencode INTEGER NOT NULL DEFAULT 0
        );
        "#,
    )
    .expect("seed v4 schema");

    Database::set_user_version(&conn, 4).expect("set user_version=4");
    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    let multiplier = get_column_info(&conn, "proxy_config", "default_cost_multiplier");
    assert_eq!(multiplier.r#type, "TEXT");
    assert_eq!(multiplier.notnull, 1);
    assert_eq!(normalize_default(&multiplier.default).as_deref(), Some("1"));

    let pricing_source = get_column_info(&conn, "proxy_config", "pricing_model_source");
    assert_eq!(pricing_source.r#type, "TEXT");
    assert_eq!(pricing_source.notnull, 1);
    assert_eq!(
        normalize_default(&pricing_source.default).as_deref(),
        Some("response")
    );

    let request_model = get_column_info(&conn, "proxy_request_logs", "request_model");
    assert_eq!(request_model.r#type, "TEXT");
    assert_eq!(request_model.notnull, 0);

    assert_eq!(
        Database::get_user_version(&conn).expect("version after migration"),
        SCHEMA_VERSION
    );
}

#[test]
fn schema_create_tables_repairs_legacy_proxy_config_singleton_to_per_app() {
    let conn = Connection::open_in_memory().expect("open memory db");

    // 模拟测试版 v2：user_version=2，但 proxy_config 仍是单例结构（无 app_type）
    Database::set_user_version(&conn, 2).expect("set user_version");
    conn.execute_batch(
        r#"
        CREATE TABLE proxy_config (
            id INTEGER PRIMARY KEY,
            enabled INTEGER NOT NULL DEFAULT 0,
            listen_address TEXT NOT NULL DEFAULT '127.0.0.1',
            listen_port INTEGER NOT NULL DEFAULT 5000,
            max_retries INTEGER NOT NULL DEFAULT 3,
            request_timeout INTEGER NOT NULL DEFAULT 300,
            enable_logging INTEGER NOT NULL DEFAULT 1,
            target_app TEXT NOT NULL DEFAULT 'claude',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        INSERT INTO proxy_config (id, enabled) VALUES (1, 1);
        "#,
    )
    .expect("seed legacy proxy_config");

    Database::create_tables_on_conn(&conn).expect("create tables should repair proxy_config");

    assert!(
        Database::has_column(&conn, "proxy_config", "app_type").expect("check app_type"),
        "proxy_config should be migrated to per-app structure"
    );

    let count: i32 = conn
        .query_row("SELECT COUNT(*) FROM proxy_config", [], |r| r.get(0))
        .expect("count rows");
    assert_eq!(count, 3, "per-app proxy_config should have 3 rows");

    // 新结构下应能按 app_type 查询
    let _: i32 = conn
        .query_row(
            "SELECT COUNT(*) FROM proxy_config WHERE app_type = 'claude'",
            [],
            |r| r.get(0),
        )
        .expect("query by app_type");
}

#[test]
fn migration_from_v3_8_schema_v1_to_current_schema_v3() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute("PRAGMA foreign_keys = ON;", [])
        .expect("enable foreign keys");

    // 模拟 v3.8.* 用户的数据库（schema v1）
    conn.execute_batch(V3_8_SCHEMA_V1_SQL)
        .expect("seed v3.8 schema v1");
    Database::set_user_version(&conn, 1).expect("set user_version=1");

    // 插入一条旧版 Provider + Skill（用于验证迁移不会破坏既有数据）
    conn.execute(
        "INSERT INTO providers (
            id, app_type, name, settings_config, website_url, category,
            created_at, sort_index, notes, icon, icon_color, meta, is_current
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            "p1",
            "claude",
            "Test Provider",
            serde_json::to_string(&json!({ "anthropicApiKey": "sk-test" })).unwrap(),
            Option::<String>::None,
            Option::<String>::None,
            Option::<i64>::None,
            Option::<usize>::None,
            Option::<String>::None,
            Option::<String>::None,
            Option::<String>::None,
            "{}",
            1,
        ],
    )
    .expect("seed provider");

    conn.execute(
        "INSERT INTO skills (key, installed, installed_at) VALUES (?1, ?2, ?3)",
        params!["claude:demo-skill", 1, 1700000000i64],
    )
    .expect("seed legacy skill");

    // 按应用启动流程：先 create_tables（补齐新增表），再 apply_schema_migrations（按 user_version 迁移）
    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    assert_eq!(
        Database::get_user_version(&conn).expect("user_version after migration"),
        SCHEMA_VERSION
    );

    // v1 -> v2：providers 新增字段必须补齐
    for column in [
        "cost_multiplier",
        "limit_daily_usd",
        "limit_monthly_usd",
        "provider_type",
        "in_failover_queue",
    ] {
        assert!(
            Database::has_column(&conn, "providers", column).expect("check column"),
            "providers.{column} should exist after migration"
        );
    }

    // 旧 provider 不应丢失，且新增字段应有默认值
    let provider_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM providers WHERE id = 'p1' AND app_type = 'claude'",
            [],
            |r| r.get(0),
        )
        .expect("count providers");
    assert_eq!(provider_count, 1);

    let cost_multiplier: String = conn
        .query_row(
            "SELECT cost_multiplier FROM providers WHERE id = 'p1' AND app_type = 'claude'",
            [],
            |r| r.get(0),
        )
        .expect("read cost_multiplier");
    assert_eq!(cost_multiplier, "1.0");

    // v2 -> v3：skills 表重建为统一结构，并设置 pending 标记（后续由启动时扫描文件系统重建数据）
    assert!(
        Database::has_column(&conn, "skills", "enabled_claude").expect("check skills v3 column"),
        "skills table should be migrated to v3 structure"
    );
    let skills_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM skills", [], |r| r.get(0))
        .expect("count skills");
    assert_eq!(skills_count, 0, "skills table should be rebuilt empty");

    let pending: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'skills_ssot_migration_pending'",
            [],
            |r| r.get(0),
        )
        .ok();
    assert!(
        matches!(pending.as_deref(), Some("true") | Some("1")),
        "skills_ssot_migration_pending should be set after v2->v3 migration"
    );
    let snapshot: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'skills_ssot_migration_snapshot'",
            [],
            |r| r.get(0),
        )
        .ok();
    let snapshot = snapshot.expect("skills migration snapshot should be recorded");
    let snapshot_rows: serde_json::Value =
        serde_json::from_str(&snapshot).expect("parse skills migration snapshot");
    assert!(
        snapshot_rows
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| {
                row.get("directory").and_then(|v| v.as_str()) == Some("demo-skill")
                    && row.get("app_type").and_then(|v| v.as_str()) == Some("claude")
            })),
        "skills migration snapshot should preserve legacy app mapping"
    );

    // 当前支持的五个代理应用 seed 必须存在（否则 UI 会查不到默认值）
    let proxy_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM proxy_config", [], |r| r.get(0))
        .expect("count proxy_config rows");
    assert_eq!(proxy_rows, 5);

    // model_pricing 应具备默认数据（迁移时会 seed）
    let pricing_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM model_pricing", [], |r| r.get(0))
        .expect("count model_pricing rows");
    assert!(pricing_rows > 0, "model_pricing should be seeded");
}

#[test]
fn json_migration_accepts_minimal_config() {
    // Create minimal valid config for migration
    let mut apps = HashMap::new();
    apps.insert("claude".to_string(), ProviderManager::default());

    let config = MultiAppConfig {
        version: 2,
        apps,
        mcp: Default::default(),
        prompts: Default::default(),
        skills: Default::default(),
        common_config_snippets: Default::default(),
        claude_common_config_snippet: None,
    };

    let db = Database::memory().expect("create memory db");
    let result = db.migrate_from_json(&config);
    assert!(
        result.is_ok(),
        "Migration should succeed with valid config: {result:?}"
    );
}

#[test]
fn json_migration_imports_provider_data() {
    // Create config with actual provider data
    let mut providers = IndexMap::new();
    providers.insert(
        "test-provider".to_string(),
        Provider {
            id: "test-provider".to_string(),
            name: "Test Provider".to_string(),
            settings_config: json!({
                "anthropicApiKey": "sk-test-123",
            }),
            website_url: None,
            category: None,
            created_at: Some(1234567890),
            sort_index: None,
            notes: None,
            meta: None,
            icon: None,
            icon_color: None,
            in_failover_queue: false,
        },
    );

    let manager = ProviderManager {
        providers,
        current: "test-provider".to_string(),
    };

    let mut apps = HashMap::new();
    apps.insert("claude".to_string(), manager);

    let config = MultiAppConfig {
        version: 2,
        apps,
        mcp: Default::default(),
        prompts: Default::default(),
        skills: Default::default(),
        common_config_snippets: Default::default(),
        claude_common_config_snippet: None,
    };

    let db = Database::memory().expect("create memory db");
    let result = db.migrate_from_json(&config);
    assert!(
        result.is_ok(),
        "Migration should succeed with provider data: {result:?}"
    );
    let migrated = db
        .get_all_providers(&AppType::Claude)
        .expect("read providers");
    assert_eq!(migrated["test-provider"].name, "Test Provider");
}

#[test]
fn schema_model_pricing_is_seeded_on_init() {
    let db = Database::memory().expect("create memory db");

    let conn = db.conn.lock().expect("lock conn");

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM model_pricing", [], |row| row.get(0))
        .expect("count pricing");

    assert!(
        count > 0,
        "模型定价数据应该在初始化时自动填充，实际数量: {}",
        count
    );

    // 验证包含 Claude 模型
    let claude_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM model_pricing WHERE model_id LIKE 'claude-%'",
            [],
            |row| row.get(0),
        )
        .expect("check claude");
    assert!(
        claude_count > 0,
        "应该包含 Claude 模型定价，实际数量: {}",
        claude_count
    );

    // 验证包含 GPT 模型
    let gpt_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM model_pricing WHERE model_id LIKE 'gpt-%'",
            [],
            |row| row.get(0),
        )
        .expect("check gpt");
    assert!(
        gpt_count > 0,
        "应该包含 GPT 模型定价，实际数量: {}",
        gpt_count
    );

    // 验证包含 Gemini 模型
    let gemini_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM model_pricing WHERE model_id LIKE 'gemini-%'",
            [],
            |row| row.get(0),
        )
        .expect("check gemini");
    assert!(
        gemini_count > 0,
        "应该包含 Gemini 模型定价，实际数量: {}",
        gemini_count
    );
}

#[test]
fn schema_model_pricing_contains_current_models() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let expected = [
        ("claude-opus-5", "5", "25", "0.50", "6.25"),
        // 2026-09 OpenAI 促销价（上游 ccc140a2）已撤，2026-12-02 起恢复挂牌价（上游 f19c65c9）
        ("gpt-5.6-sol", "5", "30", "0.50", "6.25"),
        ("gpt-5.6-terra", "2", "12", "0.20", "2.50"),
        ("gpt-5.6-luna", "0.20", "1.20", "0.02", "0.25"),
        ("grok-4.5", "2", "6", "0.30", "0"),
        ("kimi-k3", "3.00", "15.00", "0.30", "3.00"),
    ];

    for (model_id, input, output, cache_read, cache_creation) in expected {
        let actual: (String, String, String, String) = conn
            .query_row(
                "SELECT input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                 FROM model_pricing WHERE model_id = ?1",
                [model_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap_or_else(|error| panic!("missing pricing for {model_id}: {error}"));
        assert_eq!(
            actual,
            (
                input.to_string(),
                output.to_string(),
                cache_read.to_string(),
                cache_creation.to_string(),
            ),
            "unexpected pricing for {model_id}",
        );
    }
}

// ---- 上游模型定价 seed/repair 回归测试（同步自 cc-switch） ----

#[test]
fn model_pricing_repair_restores_deepseek_v4_pro_after_retracted_cutover() {
    let db = Database::memory().expect("create memory db");

    {
        let conn = db.conn.lock().expect("lock conn");
        // v3.20.3 已发货形态：09-11 条目提前把 V4 Pro 推到了 V4.1 Flash 高峰档
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '0.3',
                 output_cost_per_million = '1.2',
                 cache_read_cost_per_million = '0.006',
                 cache_creation_cost_per_million = '0'
             WHERE model_id = 'deepseek-v4-pro'",
            [],
        )
        .expect("restore v3.20.3 DeepSeek V4 Pro price");
    }

    // 连跑两次：锁住修回后价格稳定，不会在两档之间来回改写
    for _ in 0..2 {
        db.ensure_model_pricing_seeded()
            .expect("ensure pricing seeded");
    }

    let conn = db.conn.lock().expect("lock conn");
    let price: (String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million, cache_read_cost_per_million
             FROM model_pricing WHERE model_id = 'deepseek-v4-pro'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("query DeepSeek V4 Pro price");
    assert_eq!(
        price,
        ("1.32".to_string(), "3.96".to_string(), "0.044".to_string())
    );
}

#[test]
fn model_pricing_seed_repairs_known_outdated_builtin_prices() {
    let db = Database::memory().expect("create memory db");

    {
        let conn = db.conn.lock().expect("lock conn");
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '1.68',
                 output_cost_per_million = '3.36',
                 cache_read_cost_per_million = '0.14',
                 cache_creation_cost_per_million = '0'
             WHERE model_id = 'deepseek-v4-pro'",
            [],
        )
        .expect("restore old DeepSeek price");
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '9',
                 output_cost_per_million = '9',
                 cache_read_cost_per_million = '9',
                 cache_creation_cost_per_million = '0'
             WHERE model_id = 'glm-5.1'",
            [],
        )
        .expect("set custom GLM price");
        // <v3.19 老库形态：cache_write 仍是最初 seed 的 0（07-12 条目才补成 6.25）
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '5',
                 output_cost_per_million = '30',
                 cache_read_cost_per_million = '0.50',
                 cache_creation_cost_per_million = '0'
             WHERE model_id = 'gpt-5.6-sol'",
            [],
        )
        .expect("restore pre-v3.19 GPT-5.6 Sol price");
        // 最早 seed 的 M2.5 价（bb7c83c2 时代）
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '0.12',
                 output_cost_per_million = '0.95',
                 cache_read_cost_per_million = '0.03',
                 cache_creation_cost_per_million = '0'
             WHERE model_id = 'minimax-m2.5'",
            [],
        )
        .expect("restore oldest MiniMax M2.5 price");
        // 2026-07-31 之前的 V4 Flash 形态（cache_read 尚未修正为 0.0028）
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '0.14',
                 output_cost_per_million = '0.28',
                 cache_read_cost_per_million = '0.028',
                 cache_creation_cost_per_million = '0'
             WHERE model_id = 'deepseek-v4-flash'",
            [],
        )
        .expect("restore oldest DeepSeek V4 Flash price");
    }

    db.ensure_model_pricing_seeded()
        .expect("ensure pricing seeded");

    let conn = db.conn.lock().expect("lock conn");
    let deepseek: (String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million, cache_read_cost_per_million
             FROM model_pricing WHERE model_id = 'deepseek-v4-pro'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("query DeepSeek price");
    // 从远古价 1.68/3.36/0.14 出发要连跳两级才能到位：
    //   1.68/3.36/0.14 →(2026-07 条目)→ 0.435/0.87/0.003625
    //                  →(2026-08-16 峰谷调价条目)→ 1.32/3.96/0.044
    // 这同时锁住了 repair 条目的顺序：新条目必须排在旧条目之后，
    // 否则老库会停在中间价位，本断言即会失败。v3.20.3 错价的修回另见
    // model_pricing_repair_restores_deepseek_v4_pro_after_retracted_cutover。
    assert_eq!(
        deepseek,
        ("1.32".to_string(), "3.96".to_string(), "0.044".to_string())
    );

    let glm: (String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million, cache_read_cost_per_million
             FROM model_pricing WHERE model_id = 'glm-5.1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("query GLM price");
    assert_eq!(glm, ("9".to_string(), "9".to_string(), "9".to_string()));

    // 2026-09-06 条目同样依赖顺序：
    //   gpt-5.6-sol  5/30/0.50/0 →(07-12 补 cache_write)→ 5/30/0.50/6.25（12-02 促销结束，
    //   「挂牌→促销」条目已删，停在挂牌价；促销价行的修回见 model_pricing_repair_reverts_expired_promotions）
    //   minimax-m2.5 0.12/0.95/0.03/0 →(0.12→0.15 条目)→ 0.15/… →(09-06 官方价)→ 0.30/1.20/0.03/0.375
    let sol: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'gpt-5.6-sol'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query GPT-5.6 Sol price");
    assert_eq!(
        sol,
        (
            "5".to_string(),
            "30".to_string(),
            "0.50".to_string(),
            "6.25".to_string()
        )
    );
    let m25: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'minimax-m2.5'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query MiniMax M2.5 price");
    assert_eq!(
        m25,
        (
            "0.30".to_string(),
            "1.20".to_string(),
            "0.03".to_string(),
            "0.375".to_string()
        )
    );

    // 2026-09-11 条目是 DeepSeek V4 Flash 链条的第三级，从最老形态出发要连跳三级：
    //   0.14/0.28/0.028 →(2026-07 修 cache_read)→ 0.14/0.28/0.0028
    //                   →(2026-08-16 峰谷调价)→ 0.44/1.32/0.014
    //                   →(2026-09-11 V4.1 Flash 承接)→ 0.3/1.2/0.006
    // 任一条目被挪到前面，老库都会停在中间价位，本断言即失败。
    let flash: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'deepseek-v4-flash'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query DeepSeek V4 Flash price");
    assert_eq!(
        flash,
        (
            "0.3".to_string(),
            "1.2".to_string(),
            "0.006".to_string(),
            "0".to_string()
        )
    );
}

#[test]
fn model_pricing_seed_covers_deepseek_v41_flash_aliases() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    // 官方定价页（2026-09-11）：deepseek-flash 是唯一推荐名，两个 legacy 名仍被接受
    // 但均由 V4.1-Flash 承接并按 Flash 价计费 → 四行同价（本表统一录高峰档）。
    // 查价前缀兜底是 LIKE '{id}-%'，只命中更长的行，任一行缺失都会静默按 0 计费。
    for model_id in [
        "deepseek-flash",
        "deepseek-v4.1-flash",
        "deepseek-v4.1-flash-1017",
        "deepseek-v4.1-flash-1214",
        "deepseek-v4-flash",
        "deepseek-v4-flash-0731",
        "deepseek-v4-flash-vision-exp",
    ] {
        let price: (String, String, String, String) = conn
            .query_row(
                "SELECT input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                 FROM model_pricing WHERE model_id = ?1",
                [model_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("query DeepSeek V4.1 Flash family price");
        assert_eq!(
            price,
            (
                "0.3".to_string(),
                "1.2".to_string(),
                "0.006".to_string(),
                "0".to_string()
            ),
            "{model_id}"
        );
    }
}

#[test]
fn model_pricing_seed_includes_claude_fable_and_mythos_5_2() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    for model_id in ["claude-fable-5-2", "claude-mythos-5-2"] {
        let price: (String, String, String, String) = conn
            .query_row(
                "SELECT input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                 FROM model_pricing WHERE model_id = ?1",
                [model_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap_or_else(|e| panic!("query {model_id} price: {e}"));

        assert_eq!(
            price,
            (
                "8".to_string(),
                "40".to_string(),
                "0.20".to_string(),
                "10".to_string(),
            ),
            "{model_id}"
        );
    }
}

#[test]
fn model_pricing_seed_includes_claude_5_1_and_standard_sonnet_5_prices() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    for model_id in ["claude-fable-5-1", "claude-mythos-5-1"] {
        let price: (String, String, String, String) = conn
            .query_row(
                "SELECT input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                 FROM model_pricing WHERE model_id = ?1",
                [model_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("query Fable 5.1 family price");
        // 缓存读 0.025x = $0.25，不是 Fable 5 的 $1
        assert_eq!(
            price,
            (
                "10".to_string(),
                "50".to_string(),
                "0.25".to_string(),
                "12.50".to_string(),
            ),
            "{model_id}"
        );
    }

    let sonnet: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'claude-sonnet-5'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query Sonnet 5 price");
    // $2/$10 介绍价已转为正式价（原定 2026-09-01 涨至 $3/$15 取消）
    assert_eq!(
        sonnet,
        (
            "2".to_string(),
            "10".to_string(),
            "0.20".to_string(),
            "2.50".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_claude_opus_5_5() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'claude-opus-5-5'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query Opus 5.5 price");

    // 缓存读 0.05x = $0.20：不是常规 0.1x 的 $0.40，也不是 Opus 5 的 $0.50
    assert_eq!(
        price,
        (
            "4".to_string(),
            "20".to_string(),
            "0.20".to_string(),
            "5".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_claude_sonnet_5_5_and_haiku_5_5() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price_of = |model_id: &str| -> (String, String, String, String) {
        conn.query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = ?1",
            [model_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap_or_else(|e| panic!("query {model_id} price: {e}"))
    };

    // 缓存读 0.05x = $0.10：不是 Sonnet 5 的 $0.20
    assert_eq!(
        price_of("claude-sonnet-5-5"),
        (
            "2".to_string(),
            "10".to_string(),
            "0.10".to_string(),
            "2.50".to_string(),
        )
    );
    // 10 万 token 以内的标准档
    assert_eq!(
        price_of("claude-haiku-5-5"),
        (
            "0.10".to_string(),
            "0.50".to_string(),
            "0.01".to_string(),
            "0.125".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_claude_5_6_mistral_5_and_december_models() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    for (model_id, expected) in [
        ("claude-opus-5-6", ["4", "20", "0.20", "5"]),
        ("claude-sonnet-5-6", ["2", "10", "0.10", "2.50"]),
        ("mistral-5-flash", ["0.21", "0.60", "0.025", "0"]),
        ("mistral-5-0-flash", ["0.21", "0.60", "0.025", "0"]),
        ("mistral-5-nano", ["0.105", "0.30", "0.0125", "0"]),
        ("mistral-5-0-nano", ["0.105", "0.30", "0.0125", "0"]),
        ("mistral-small-2603", ["0.15", "0.60", "0.015", "0"]),
        ("longcat-2.5", ["0.30", "1.20", "0.006", "0"]),
        ("longcat-2.0", ["0.30", "1.20", "0.006", "0"]),
        ("gemini-helium", ["1.50", "7.50", "0.075", "0"]),
        ("gpt-6.3-astra", ["8", "40", "0.40", "10"]),
        ("qwen4-35b-a3b", ["0.06", "0.36", "0.003", "0.075"]),
        ("kimi-k3.2-flash", ["0.30", "1.20", "0.006", "0.30"]),
        ("k3.2-flash", ["0.30", "1.20", "0.006", "0.30"]),
        ("muse-wonder-1.0", ["4", "20", "0.20", "0"]),
        ("muse-spark-1.3", ["1.25", "4.25", "0.15", "0"]),
        ("hy4", ["0.834", "2.501", "0.042", "0"]),
        ("hy4-flash", ["0.07", "0.281", "0.003", "0"]),
        ("hy4.1-flash", ["0.07", "0.281", "0.003", "0"]),
        ("doubao-seed-2-2-turbo", ["0.42", "2.1", "0.021", "0"]),
        ("doubao-seed-2.2-turbo", ["0.42", "2.1", "0.021", "0"]),
    ] {
        let price: [String; 4] = conn
            .query_row(
                "SELECT input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                 FROM model_pricing WHERE model_id = ?1",
                [model_id],
                |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?]),
            )
            .unwrap_or_else(|e| panic!("query {model_id} price: {e}"));
        assert_eq!(price, expected, "{model_id}");
    }
}

#[test]
fn model_pricing_december_audit_seeds_and_repairs_old_prices() {
    type Price = [String; 4];
    fn price(db: &Database, model_id: &str) -> Price {
        let conn = db.conn.lock().expect("lock conn");
        conn.query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = ?1",
            [model_id],
            |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?]),
        )
        .unwrap_or_else(|e| panic!("query {model_id} price: {e}"))
    }
    fn set_price(db: &Database, model_id: &str, p: [&str; 4]) {
        let conn = db.conn.lock().expect("lock conn");
        let changed = conn
            .execute(
                "UPDATE model_pricing SET input_cost_per_million = ?2,
                    output_cost_per_million = ?3, cache_read_cost_per_million = ?4,
                    cache_creation_cost_per_million = ?5 WHERE model_id = ?1",
                rusqlite::params![model_id, p[0], p[1], p[2], p[3]],
            )
            .expect("set price");
        assert_eq!(changed, 1, "{model_id}");
    }

    let db = Database::memory().expect("create memory db");
    for (model_id, expected) in [
        ("mistral-large-4", ["0.70", "2.10", "0.07", "0"]),
        ("minimax-m4-highspeed", ["1.60", "6.20", "0.10", "0"]),
        ("step-5", ["1.00", "2.70", "0.10", "0"]),
    ] {
        assert_eq!(price(&db, model_id), expected, "{model_id}");
    }

    // 每个曾随正式版写入的旧价都要能走到新价，含缓存列还是 0 的最早形态
    let repairs: [(&str, [&str; 4], [&str; 4]); 13] = [
        (
            "qwen3.6-plus",
            ["0.325", "1.95", "0", "0"],
            ["0.50", "3", "0.05", "0.625"],
        ),
        (
            "qwen3.6-plus",
            ["0.325", "1.95", "0.065", "0"],
            ["0.50", "3", "0.05", "0.625"],
        ),
        (
            "qwen3.5-plus",
            ["0.26", "1.56", "0", "0"],
            ["0.40", "2.40", "0.04", "0.50"],
        ),
        (
            "qwen3.5-plus",
            ["0.26", "1.56", "0.052", "0"],
            ["0.40", "2.40", "0.04", "0.50"],
        ),
        (
            "qwen3.6-flash",
            ["0.1875", "1.125", "0.0375", "0"],
            ["0.25", "1.50", "0.025", "0.3125"],
        ),
        (
            "qwen3-coder-flash",
            ["0.195", "0.975", "0", "0"],
            ["0.30", "1.50", "0.06", "0.375"],
        ),
        (
            "qwen3-coder-flash",
            ["0.195", "0.975", "0.039", "0"],
            ["0.30", "1.50", "0.06", "0.375"],
        ),
        (
            "qwen3.7-max",
            ["2.50", "7.50", "0.25", "0"],
            ["2.50", "7.50", "0.50", "3.125"],
        ),
        (
            "qwen3.7-plus",
            ["0.40", "1.60", "0.08", "0"],
            ["0.40", "1.60", "0.08", "0.50"],
        ),
        (
            "step-5-preview",
            ["0.98", "2.80", "0.05", "0"],
            ["1.00", "2.70", "0.10", "0"],
        ),
        (
            "step-5-preview",
            ["0.98", "2.80", "0.10", "0"],
            ["1.00", "2.70", "0.10", "0"],
        ),
        (
            "step-3.7-flash",
            ["0.19", "1.13", "0.04", "0"],
            ["0.20", "1.15", "0.04", "0"],
        ),
        (
            "mistral-small-4",
            ["0.10", "0.30", "0.01", "0"],
            ["0.15", "0.60", "0.015", "0"],
        ),
    ];
    for (model_id, old, expected) in repairs {
        assert_eq!(price(&db, model_id), expected, "{model_id} seed");
        set_price(&db, model_id, old);
        // 跑两遍：结果须稳定，不能来回改写
        for _ in 0..2 {
            db.ensure_model_pricing_seeded().expect("repair pricing");
            assert_eq!(price(&db, model_id), expected, "{model_id} from {old:?}");
        }
    }

    // 用户手填的价格不动：四项里只要有一项不同就不算旧内置价
    let custom = ["0.325", "1.95", "0.01", "0"];
    set_price(&db, "qwen3.6-plus", custom);
    set_price(&db, "mistral-small-4", ["0.10", "0.30", "0.02", "0"]);
    db.ensure_model_pricing_seeded().expect("repair pricing");
    assert_eq!(price(&db, "qwen3.6-plus"), custom);
    assert_eq!(price(&db, "mistral-small-4"), ["0.10", "0.30", "0.02", "0"]);
}

/// `pricing_tier` 不升 Schema 版本号：新库、已是当前版本的旧库、重复启动都要有这一列，
/// 旧行保持 NULL，其他内容不变。
#[test]
fn pricing_tier_column_is_added_to_new_and_existing_current_version_databases() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::apply_schema_migrations_on_conn(&conn).expect("migrate");
    assert!(Database::has_column(&conn, "proxy_request_logs", "pricing_tier").unwrap());

    // 退回到补列之前的 v29 库
    conn.execute_batch(
        "ALTER TABLE proxy_request_logs DROP COLUMN pricing_tier;
         INSERT INTO proxy_request_logs (
             request_id, provider_id, app_type, model, input_tokens, output_tokens,
             total_cost_usd, latency_ms, status_code, cost_multiplier, created_at
         ) VALUES ('old', 'p', 'codex', 'gpt-5.5', 10, 2, '1.25', 5, 200, '1.5', 100);",
    )
    .unwrap();
    let version = Database::get_user_version(&conn).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    assert!(!Database::has_column(&conn, "proxy_request_logs", "pricing_tier").unwrap());

    // 每次启动都会走这两步；多跑一遍不报错
    for _ in 0..2 {
        Database::create_tables_on_conn(&conn).expect("reopen: create tables");
        Database::apply_schema_migrations_on_conn(&conn).expect("reopen: migrate");
        assert!(Database::has_column(&conn, "proxy_request_logs", "pricing_tier").unwrap());
        assert_eq!(Database::get_user_version(&conn).unwrap(), version);
        let row: (String, String, Option<String>) = conn
            .query_row(
                "SELECT total_cost_usd, cost_multiplier, pricing_tier
                 FROM proxy_request_logs WHERE request_id = 'old'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, ("1.25".to_string(), "1.5".to_string(), None));
    }
}

/// 思考强度的两列同样不升版本号：新库、已是当前版本的旧库、重复启动都要有，旧行和同步游标
/// 不变，回填标记从 0 开始。
#[test]
fn create_tables_adds_reasoning_columns_to_released_databases() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::apply_schema_migrations_on_conn(&conn).expect("migrate");
    let version = Database::get_user_version(&conn).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    conn.execute_batch(
        "ALTER TABLE proxy_request_logs DROP COLUMN reasoning_effort;
         ALTER TABLE session_log_sync DROP COLUMN reasoning_effort_synced;
         INSERT INTO proxy_request_logs (
            request_id, provider_id, app_type, model, input_tokens, total_cost_usd,
            latency_ms, status_code, created_at
         ) VALUES ('existing', 'p', 'codex', 'gpt-5', 123, '0.25', 1, 200, 1);
         INSERT INTO session_log_sync (
            file_path, last_modified, last_line_offset, last_synced_at, last_byte_offset,
            last_tail_fingerprint, parser_state
         ) VALUES ('session.jsonl', 123, 7, 456, 789, 42, '[]');",
    )
    .unwrap();

    for _ in 0..2 {
        Database::create_tables_on_conn(&conn).expect("reopen: create tables");
        Database::apply_schema_migrations_on_conn(&conn).expect("reopen: migrate");

        assert_eq!(Database::get_user_version(&conn).unwrap(), version);
        let usage: (String, i64, String, Option<String>) = conn
            .query_row(
                "SELECT model, input_tokens, total_cost_usd, reasoning_effort
                 FROM proxy_request_logs WHERE request_id = 'existing'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(usage, ("gpt-5".to_string(), 123, "0.25".to_string(), None));
        let cursor: (i64, i64, i64, i64, Option<String>, bool) = conn
            .query_row(
                "SELECT last_modified, last_line_offset, last_byte_offset,
                        last_tail_fingerprint, parser_state, reasoning_effort_synced
                 FROM session_log_sync WHERE file_path = 'session.jsonl'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(cursor, (123, 7, 789, 42, Some("[]".to_string()), false));
    }
}

/// 导入没有这两列的旧备份：行照样进来，列补上。
#[test]
#[serial_test::serial]
fn importing_an_old_backup_adds_the_reasoning_columns() {
    // 导入前会在应用配置目录里做安全备份，不能落到真实的用户目录
    let _home = crate::test_support::TestHome::new();
    let source = Database::memory().expect("source db");
    {
        let conn = source.conn.lock().unwrap();
        conn.execute_batch(
            "ALTER TABLE proxy_request_logs DROP COLUMN reasoning_effort;
             ALTER TABLE session_log_sync DROP COLUMN reasoning_effort_synced;
             INSERT INTO proxy_request_logs (
                request_id, provider_id, app_type, model, latency_ms, status_code, created_at
             ) VALUES ('old', 'p', 'codex', 'gpt-5', 1, 200, 1);
             INSERT INTO session_log_sync (file_path, last_modified, last_synced_at)
             VALUES ('session.jsonl', 1, 1);",
        )
        .unwrap();
    }
    let sql = source.export_sql_string().expect("export");
    assert!(!sql.contains("reasoning_effort"));

    let target = Database::memory().expect("target db");
    target.import_sql_string(&sql).expect("import");
    let conn = target.conn.lock().unwrap();
    let row: (Option<String>, bool) = conn
        .query_row(
            "SELECT l.reasoning_effort, s.reasoning_effort_synced
             FROM proxy_request_logs l, session_log_sync s
             WHERE l.request_id = 'old' AND s.file_path = 'session.jsonl'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, (None, false));
}

#[test]
fn model_pricing_refresh_finishes_old_repair_chains_and_preserves_custom_prices() {
    let db = Database::memory().expect("create memory db");
    {
        let conn = db.conn.lock().unwrap();
        conn.execute_batch(
            "UPDATE model_pricing SET input_cost_per_million = '0.09',
                output_cost_per_million = '0.29', cache_read_cost_per_million = '0.009',
                cache_creation_cost_per_million = '0' WHERE model_id = 'mimo-v2.5';
             UPDATE model_pricing SET input_cost_per_million = '9.99' WHERE model_id = 'o3-mini';",
        )
        .unwrap();
    }
    db.ensure_model_pricing_seeded().unwrap();
    for _ in 0..2 {
        {
            let conn = db.conn.lock().unwrap();
            let output: String = conn
                .query_row(
                    "SELECT output_cost_per_million FROM model_pricing WHERE model_id = 'mimo-v2.5'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(output, "0.28");
            let custom: String = conn
                .query_row(
                    "SELECT input_cost_per_million FROM model_pricing WHERE model_id = 'o3-mini'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(custom, "9.99");
        }
        db.ensure_model_pricing_seeded().unwrap();
    }
}

#[test]
fn model_pricing_seed_adds_gpt_6_1_sol_without_overwriting_custom_prices() {
    let db = Database::memory().expect("create memory db");
    {
        let conn = db.conn.lock().expect("lock conn");
        conn.execute(
            "DELETE FROM model_pricing WHERE model_id = 'gpt-6.1-sol'",
            [],
        )
        .expect("simulate existing database without the new model");
    }
    db.ensure_model_pricing_seeded()
        .expect("seed missing price");
    {
        let conn = db.conn.lock().expect("lock conn");
        let price: (String, String, String, String) = conn
            .query_row(
                "SELECT input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                 FROM model_pricing WHERE model_id = 'gpt-6.1-sol'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("query seeded price");
        assert_eq!(
            price,
            ("2".into(), "10".into(), "0.10".into(), "2.50".into())
        );
        conn.execute(
            "UPDATE model_pricing SET input_cost_per_million = '7' WHERE model_id = 'gpt-6.1-sol'",
            [],
        )
        .expect("set custom price");
    }
    db.ensure_model_pricing_seeded()
        .expect("seed on next startup");
    let conn = db.conn.lock().expect("lock conn");
    let input: String = conn
        .query_row(
            "SELECT input_cost_per_million FROM model_pricing WHERE model_id = 'gpt-6.1-sol'",
            [],
            |row| row.get(0),
        )
        .expect("read custom price");
    assert_eq!(input, "7");
}

#[test]
fn model_pricing_seed_includes_qwen4_max() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'qwen4-max'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query Qwen4 Max price");

    assert_eq!(
        price,
        (
            "1.50".to_string(),
            "4.50".to_string(),
            "0.075".to_string(),
            "1.875".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_gpt_6_astra() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'gpt-6-astra'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query GPT-6 Astra price");

    assert_eq!(
        price,
        (
            "10".to_string(),
            "50".to_string(),
            "1".to_string(),
            "12.5".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_glm_5_3_flash() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'glm-5.3-flash'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query GLM-5.3-Flash price");

    assert_eq!(
        price,
        (
            "0.15".to_string(),
            "0.50".to_string(),
            "0.03".to_string(),
            "0".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_gemini_4_neon() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'gemini-4-neon'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query Gemini 4 Neon price");

    assert_eq!(
        price,
        (
            "3.00".to_string(),
            "15.00".to_string(),
            "0.15".to_string(),
            "0".to_string(),
        )
    );
}

#[test]
fn model_pricing_repair_reverts_expired_promotions() {
    // 2026-12-02：GPT-5.6 Sol 促销价、Gemini 4 Argon / Carbon 介绍价到期，gemini-2.5-pro 停用后按
    // 3.8 Flash 计费。老库里停在旧价的行应被改回；用户手改过的行（这里是 gpt-5.6-low）不动。
    let db = Database::memory().expect("create memory db");
    let set = |conn: &rusqlite::Connection, id: &str, p: [&str; 4]| {
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = ?2,
                 output_cost_per_million = ?3,
                 cache_read_cost_per_million = ?4,
                 cache_creation_cost_per_million = ?5
             WHERE model_id = ?1",
            rusqlite::params![id, p[0], p[1], p[2], p[3]],
        )
        .expect("set old price");
    };
    {
        let conn = db.conn.lock().expect("lock conn");
        for id in ["gpt-5.6-sol", "gpt-5.6", "gpt-5.6-high"] {
            set(&conn, id, ["4", "20", "0.40", "5"]);
        }
        set(&conn, "gpt-5.6-low", ["3", "18", "0.30", "4"]);
        for id in ["gemini-4-argon", "gemini-4-carbon"] {
            set(&conn, id, ["2.00", "10.00", "0.10", "0"]);
        }
        set(&conn, "gemini-2.5-pro", ["1.25", "10", "0.125", "0"]);
    }

    // 跑两次：确认 repair 条目之间不会来回改（旧的「挂牌→促销」条目若还在，就会跟新条目互相覆盖）
    db.ensure_model_pricing_seeded()
        .expect("ensure pricing seeded");
    db.ensure_model_pricing_seeded()
        .expect("ensure pricing seeded again");

    let conn = db.conn.lock().expect("lock conn");
    let get = |id: &str| -> (String, String, String, String) {
        conn.query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query price")
    };
    let owned = |p: [&str; 4]| {
        (
            p[0].to_string(),
            p[1].to_string(),
            p[2].to_string(),
            p[3].to_string(),
        )
    };
    for id in ["gpt-5.6-sol", "gpt-5.6", "gpt-5.6-high"] {
        assert_eq!(get(id), owned(["5", "30", "0.50", "6.25"]), "{id}");
    }
    assert_eq!(get("gpt-5.6-low"), owned(["3", "18", "0.30", "4"]));
    for id in ["gemini-4-argon", "gemini-4-carbon"] {
        assert_eq!(get(id), owned(["4.00", "20.00", "0.20", "0"]), "{id}");
    }
    assert_eq!(get("gemini-2.5-pro"), owned(["0.75", "3.75", "0.075", "0"]));
}

#[test]
fn model_pricing_seed_includes_gemini_4_argon() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'gemini-4-argon'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query Gemini 4 Argon price");

    assert_eq!(
        price,
        (
            "4.00".to_string(),
            "20.00".to_string(),
            "0.20".to_string(),
            "0".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_gemini_4_carbon() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'gemini-4-carbon'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query Gemini 4 Carbon price");

    assert_eq!(
        price,
        (
            "4.00".to_string(),
            "20.00".to_string(),
            "0.20".to_string(),
            "0".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_includes_gemini_3_8_flash() {
    let db = Database::memory().expect("create memory db");
    let conn = db.conn.lock().expect("lock conn");

    let price: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'gemini-3.8-flash'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query Gemini 3.8 Flash price");

    assert_eq!(
        price,
        (
            "0.75".to_string(),
            "3.75".to_string(),
            "0.075".to_string(),
            "0".to_string(),
        )
    );
}

#[test]
fn model_pricing_seed_repairs_sonnet_5_list_price_but_keeps_custom_price() {
    let db = Database::memory().expect("create memory db");

    {
        let conn = db.conn.lock().expect("lock conn");
        // 旧 seed 按 list 价录入的行 → 应被修正
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '3',
                 output_cost_per_million = '15',
                 cache_read_cost_per_million = '0.30',
                 cache_creation_cost_per_million = '3.75'
             WHERE model_id = 'claude-sonnet-5'",
            [],
        )
        .expect("restore old Sonnet 5 list price");
    }

    db.ensure_model_pricing_seeded()
        .expect("ensure pricing seeded");

    {
        let conn = db.conn.lock().expect("lock conn");
        let sonnet: (String, String, String, String) = conn
            .query_row(
                "SELECT input_cost_per_million, output_cost_per_million,
                        cache_read_cost_per_million, cache_creation_cost_per_million
                 FROM model_pricing WHERE model_id = 'claude-sonnet-5'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("query repaired Sonnet 5 price");
        assert_eq!(
            sonnet,
            (
                "2".to_string(),
                "10".to_string(),
                "0.20".to_string(),
                "2.50".to_string(),
            )
        );

        // 用户手改过的价（不匹配旧 seed 值）不动
        conn.execute(
            "UPDATE model_pricing
             SET input_cost_per_million = '9',
                 output_cost_per_million = '9',
                 cache_read_cost_per_million = '9',
                 cache_creation_cost_per_million = '9'
             WHERE model_id = 'claude-sonnet-5'",
            [],
        )
        .expect("set custom Sonnet 5 price");
    }

    db.ensure_model_pricing_seeded()
        .expect("ensure pricing seeded again");

    let conn = db.conn.lock().expect("lock conn");
    let custom: (String, String, String, String) = conn
        .query_row(
            "SELECT input_cost_per_million, output_cost_per_million,
                    cache_read_cost_per_million, cache_creation_cost_per_million
             FROM model_pricing WHERE model_id = 'claude-sonnet-5'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("query custom Sonnet 5 price");
    assert_eq!(
        custom,
        (
            "9".to_string(),
            "9".to_string(),
            "9".to_string(),
            "9".to_string(),
        )
    );
}

#[test]
fn ensure_incremental_auto_vacuum_rebuilds_existing_file_db() {
    let temp = NamedTempFile::new().expect("create temp db file");
    let path = temp.path().to_path_buf();

    let conn = Connection::open(&path).expect("open temp db");
    conn.execute("PRAGMA auto_vacuum = NONE;", [])
        .expect("set none auto_vacuum");
    Database::create_tables_on_conn(&conn).expect("create tables");

    assert_eq!(
        Database::get_auto_vacuum_mode(&conn).expect("auto_vacuum before rebuild"),
        0,
        "existing file db should start with NONE auto_vacuum"
    );

    let rebuilt =
        Database::ensure_incremental_auto_vacuum_on_conn(&conn).expect("enable incremental mode");
    assert!(rebuilt, "existing db should require rebuild via VACUUM");
    drop(conn);

    let reopened = Connection::open(&path).expect("reopen temp db");
    assert_eq!(
        Database::get_auto_vacuum_mode(&reopened).expect("auto_vacuum after rebuild"),
        2,
        "file db should persist INCREMENTAL auto_vacuum after VACUUM rebuild"
    );
}

#[test]
fn schema_v14_creates_session_usage_dedup_for_new_and_existing_databases() {
    let fresh = Database::memory().expect("create fresh database");
    let fresh_conn = fresh.conn.lock().expect("lock fresh database");
    assert!(Database::table_exists(&fresh_conn, "session_usage_dedup").expect("check fresh ledger"));

    let conn = Connection::open_in_memory().expect("open existing database");
    Database::set_user_version(&conn, 13).expect("set v13");
    Database::apply_schema_migrations_on_conn(&conn).expect("migrate v13 to v14");

    assert_eq!(
        Database::get_user_version(&conn).expect("read migrated version"),
        SCHEMA_VERSION
    );
    conn.execute(
        "INSERT INTO session_usage_dedup
         (data_source, request_id, semantic_id, has_entry_id)
         VALUES ('pi_session', 'request', 'semantic', 1)",
        [],
    )
    .expect("insert ledger row");
}

#[test]
fn schema_v15_adds_byte_cursor_columns_to_existing_sync_table() {
    // 真实升级路径：v14 库带旧 DDL 的 session_log_sync（无字节游标/指纹列）与存量
    // 游标行；迁移后两列补上、存量行保持 NULL（首轮按旧行号游标转换）。
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(
        "CREATE TABLE session_log_sync (
            file_path TEXT PRIMARY KEY,
            last_modified INTEGER NOT NULL,
            last_line_offset INTEGER NOT NULL DEFAULT 0,
            last_synced_at INTEGER NOT NULL
         );
         INSERT INTO session_log_sync VALUES ('/tmp/a.jsonl', 5, 3, 1);",
    )
    .expect("seed legacy sync table");
    Database::set_user_version(&conn, 14).expect("set v14");

    Database::apply_schema_migrations_on_conn(&conn).expect("migrate to current");

    assert_eq!(
        Database::get_user_version(&conn).expect("user_version"),
        SCHEMA_VERSION
    );
    for column in ["last_byte_offset", "last_tail_fingerprint"] {
        assert!(
            Database::has_column(&conn, "session_log_sync", column).expect("has column"),
            "missing {column}"
        );
    }
    let (byte_offset, fingerprint): (Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT last_byte_offset, last_tail_fingerprint
             FROM session_log_sync WHERE file_path = '/tmp/a.jsonl'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read legacy row");
    assert_eq!(byte_offset, None, "存量行的字节游标必须为 NULL");
    assert_eq!(fingerprint, None, "存量行的尾部指纹必须为 NULL");
}

fn vacuum_fixture() -> (NamedTempFile, Mutex<Connection>) {
    let temp = NamedTempFile::new().expect("create temp db file");
    let conn = Connection::open(temp.path()).expect("open temp db");
    conn.execute_batch("PRAGMA page_size = 4096; PRAGMA auto_vacuum = INCREMENTAL;")
        .expect("set page size and incremental auto_vacuum");
    Database::configure_connection(&conn).expect("enable WAL");
    conn.execute_batch(
        "CREATE TABLE bulk (payload BLOB);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2400)
         INSERT INTO bulk SELECT zeroblob(4096) FROM n;
         DELETE FROM bulk WHERE rowid > 1000;",
    )
    .expect("leave both free pages and live rows");
    assert!(freelist_count(&conn) > 2 * VACUUM_BATCH_PAGES);
    (temp, Mutex::new(conn))
}

fn freelist_count(conn: &Connection) -> u32 {
    conn.query_row("PRAGMA freelist_count", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn incremental_vacuum_reclaims_entire_freelist() {
    let (temp, shared) = vacuum_fixture();
    let observer = Connection::open(temp.path()).unwrap();
    let initial = freelist_count(&observer);
    let mut previous = initial;

    Database::incremental_vacuum_in_batches(&shared, || {
        let conn = shared
            .try_lock()
            .expect("yield the connection between batches");
        let remaining = freelist_count(&conn);
        assert_eq!(previous - remaining, VACUUM_BATCH_PAGES);
        assert_eq!(
            freelist_count(&observer),
            remaining,
            "batch must be committed"
        );
        previous = remaining;
    })
    .unwrap();

    assert!(previous < initial, "expected at least one handoff");
    assert_eq!(freelist_count(&observer), 0);
    let kept: u32 = observer
        .query_row("SELECT count(*) FROM bulk", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, 1000);
}

// The companion case is genuinely new installation: no existing DB means
// there is no user data to protect, even when backups/ is obstructed.
#[test]
#[serial_test::serial]
fn pre_migration_backup_gate_allows_brand_new_database() -> Result<(), AppError> {
    struct RestoreTestHome(Option<std::ffi::OsString>);
    impl Drop for RestoreTestHome {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
        }
    }
    let temp = tempfile::tempdir().expect("synthetic new-install home");
    let _restore = RestoreTestHome(std::env::var_os("CC_SWITCH_TEST_HOME"));
    std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
    let config_dir = crate::config::get_app_config_dir();
    assert!(config_dir.starts_with(temp.path()));
    std::fs::create_dir_all(&config_dir).expect("make synthetic config");
    let backup_dir = config_dir.join("backups");
    std::fs::write(&backup_dir, b"synthetic directory obstruction").expect("block backups");
    let db_path = config_dir.join("cc-switch.db");
    assert!(
        !db_path.exists(),
        "fixture must represent a new installation"
    );
    let db = Database::init()?;
    drop(db);
    let conn = Connection::open(&db_path)?;
    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION);
    assert_eq!(
        std::fs::read(&backup_dir).expect("unchanged obstruction"),
        b"synthetic directory obstruction"
    );
    Ok(())
}

// An existing unversioned SQLite file can contain real legacy records.
// Treat it differently from a genuinely new install when deciding whether
// a failed pre-migration backup may block startup.
#[test]
#[serial_test::serial]
fn pre_migration_backup_failure_guards_existing_unversioned_database() -> Result<(), AppError> {
    struct RestoreTestHome(Option<std::ffi::OsString>);
    impl Drop for RestoreTestHome {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
        }
    }
    let temp = tempfile::tempdir().expect("synthetic pre-migration home");
    let _restore = RestoreTestHome(std::env::var_os("CC_SWITCH_TEST_HOME"));
    std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
    let config_dir = crate::config::get_app_config_dir();
    assert!(config_dir.starts_with(temp.path()));
    std::fs::create_dir_all(&config_dir).expect("make synthetic config");
    let db_path = config_dir.join("cc-switch.db");
    let conn = Connection::open(&db_path)?;
    Database::create_tables_on_conn(&conn)?;
    conn.execute(
        "INSERT INTO mcp_servers (id, name, server_config) VALUES (?1, ?2, ?3)",
        params!["legacy-v0-sentinel", "unversioned", "{}"],
    )?;
    // SQLite defaults user_version to 0: no explicit PRAGMA write.
    assert_eq!(Database::get_user_version(&conn)?, 0);
    drop(conn);

    let backup_dir = config_dir.join("backups");
    std::fs::write(&backup_dir, b"synthetic directory obstruction").expect("block backup");
    let attempted = Database::init();
    assert!(
        attempted.is_err(),
        "existing unversioned DB must not upgrade without a backup"
    );
    let conn = Connection::open(&db_path)?;
    assert_eq!(Database::get_user_version(&conn)?, 0);
    let unchanged: String = conn.query_row(
        "SELECT name FROM mcp_servers WHERE id = 'legacy-v0-sentinel'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(unchanged, "unversioned");
    drop(conn);

    std::fs::remove_file(&backup_dir).expect("clear synthetic obstruction");
    let upgraded = Database::init()?;
    drop(upgraded);
    let conn = Connection::open(&db_path)?;
    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION);
    let preserved: String = conn.query_row(
        "SELECT name FROM mcp_servers WHERE id = 'legacy-v0-sentinel'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(preserved, "unversioned");
    drop(conn);
    let mut saw_v0_snapshot = false;
    for entry in std::fs::read_dir(&backup_dir).expect("backups after successful upgrade") {
        let path = entry.expect("backup entry").path();
        if path.extension().is_some_and(|ext| ext == "db") {
            let backup = Connection::open(path)?;
            if Database::get_user_version(&backup)? == 0 {
                saw_v0_snapshot = true;
            }
        }
    }
    assert!(
        saw_v0_snapshot,
        "recoverable v0 snapshot must exist before migration"
    );
    Ok(())
}

// An installed Web v20 database (upstream v23) must not be upgraded unless a readable
// pre-migration backup is secured. Both phases use only synthetic data.
#[test]
#[serial_test::serial]
fn pre_migration_backup_failure_preserves_database_until_safe_retry() -> Result<(), AppError> {
    struct RestoreTestHome(Option<std::ffi::OsString>);
    impl Drop for RestoreTestHome {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
        }
    }

    let temp = tempfile::tempdir().expect("isolated test home");
    let _restore = RestoreTestHome(std::env::var_os("CC_SWITCH_TEST_HOME"));
    std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
    let config_dir = crate::config::get_app_config_dir();
    assert!(
        config_dir.starts_with(temp.path()),
        "must never use real user home"
    );
    std::fs::create_dir_all(&config_dir).expect("create synthetic config dir");
    let db_path = config_dir.join("cc-switch.db");

    // Published v20 fixture: the v21 DSH columns have not been created.
    let conn = Connection::open(&db_path)?;
    Database::create_tables_on_conn(&conn)?;
    conn.execute_batch("ALTER TABLE mcp_servers DROP COLUMN enabled_dsh; ALTER TABLE skills DROP COLUMN enabled_dsh;")?;
    conn.execute(
        "INSERT INTO mcp_servers (id, name, server_config) VALUES (?1, ?2, ?3)",
        params!["synthetic-provider", "synthetic", "{}"],
    )?;
    Database::set_user_version(&conn, 20)?;
    drop(conn);
    let original = std::fs::read(&db_path).expect("read original database");

    // A regular file at the backup path deterministically makes mkdir fail.
    let backup_dir = config_dir.join("backups");
    std::fs::write(&backup_dir, b"synthetic directory obstruction").expect("set up backup failure");
    let attempted = Database::init();
    assert!(
        attempted.is_err(),
        "upgrading without a recoverable pre-migration backup must fail closed"
    );
    assert_eq!(
        std::fs::read(&db_path).expect("reread database"),
        original,
        "a refused upgrade must leave every byte unchanged"
    );

    let conn = Connection::open(&db_path)?;
    assert_eq!(
        Database::get_user_version(&conn)?,
        20,
        "failed backup must leave schema version unchanged"
    );
    assert!(Database::has_column(&conn, "mcp_servers", "enabled_omp")?);
    assert!(!Database::has_column(&conn, "mcp_servers", "enabled_dsh")?);
    assert!(!Database::has_column(&conn, "skills", "enabled_dsh")?);
    let sentinel: String = conn.query_row(
        "SELECT name FROM mcp_servers WHERE id = 'synthetic-provider'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(sentinel, "synthetic");
    drop(conn);

    // Remove only the synthetic obstruction. A verified backup must then
    // allow the migration, preserving user rows and the pre-upgrade snapshot.
    std::fs::remove_file(&backup_dir).expect("clear synthetic obstruction");
    let upgraded = Database::init()?;
    drop(upgraded);
    let conn = Connection::open(&db_path)?;
    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION);
    assert!(Database::has_column(&conn, "mcp_servers", "enabled_omp")?);
    assert!(Database::has_column(&conn, "mcp_servers", "enabled_dsh")?);
    assert!(Database::has_column(&conn, "skills", "enabled_dsh")?);
    let preserved: String = conn.query_row(
        "SELECT name FROM mcp_servers WHERE id = 'synthetic-provider'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(preserved, "synthetic");

    // The startup auto-vacuum path may create a later post-upgrade backup
    // too. Require at least one original v20 snapshot, not that an arbitrary
    // directory iteration entry is necessarily the pre-migration snapshot.
    let mut found_pre_migration = false;
    for entry in std::fs::read_dir(&backup_dir).expect("verified backup directory") {
        let path = entry.expect("backup directory entry").path();
        if path.extension().is_none_or(|ext| ext != "db") {
            continue;
        }
        let saved = Connection::open(&path)?;
        if Database::get_user_version(&saved)? == 20 {
            assert!(Database::has_column(&saved, "mcp_servers", "enabled_omp")?);
            assert!(!Database::has_column(&saved, "mcp_servers", "enabled_dsh")?);
            assert!(!Database::has_column(&saved, "skills", "enabled_dsh")?);
            found_pre_migration = true;
        }
    }
    assert!(
        found_pre_migration,
        "at least one readable pre-upgrade v20 database backup must remain"
    );
    Ok(())
}

// Retrying cannot repair a damaged database, so the user must be able to
// upgrade without the backup.
#[test]
#[serial_test::serial]
fn pre_migration_backup_failure_can_be_skipped_for_a_damaged_database() -> Result<(), AppError> {
    let _home = crate::test_support::TempUserHome::new();
    let config_dir = crate::config::get_app_config_dir();
    std::fs::create_dir_all(&config_dir).expect("create config dir");
    let db_path = config_dir.join("cc-switch.db");
    {
        let conn = Connection::open(&db_path)?;
        Database::create_tables_on_conn(&conn)?;
        conn.execute(
            "INSERT INTO mcp_servers (id, name, server_config) VALUES ('kept', 'kept', '{}')",
            [],
        )?;
        // A NULL in a NOT NULL column makes `PRAGMA quick_check` fail.
        conn.execute_batch(
            "CREATE TABLE damaged (value TEXT);
             INSERT INTO damaged VALUES (NULL);
             PRAGMA writable_schema = ON;
             UPDATE sqlite_master SET sql = 'CREATE TABLE damaged (value TEXT NOT NULL)'
             WHERE name = 'damaged';",
        )?;
        Database::set_user_version(&conn, SCHEMA_VERSION - 1)?;
    }

    let original = std::fs::read(&db_path).expect("read original database");
    // 没设环境变量、设成空或 0 都不放行，原库一个字节都不变。
    for value in [None, Some(""), Some("0")] {
        let _env = match value {
            Some(value) => {
                crate::test_support::EnvVars::new().set(UPGRADE_WITHOUT_BACKUP_ENV, value)
            }
            None => crate::test_support::EnvVars::new().remove(UPGRADE_WITHOUT_BACKUP_ENV),
        };
        assert!(matches!(
            Database::init(),
            Err(AppError::PreMigrationBackup(_))
        ));
        assert_eq!(std::fs::read(&db_path).expect("reread database"), original);
    }

    let _env = crate::test_support::EnvVars::new().set(UPGRADE_WITHOUT_BACKUP_ENV, "1");
    drop(Database::init()?);
    let conn = Connection::open(&db_path)?;
    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION);
    let kept: i64 = conn.query_row(
        "SELECT COUNT(*) FROM mcp_servers WHERE id = 'kept'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(kept, 1);
    Ok(())
}

#[test]
fn incremental_vacuum_limits_each_pass_and_resumes_after_reopen() {
    let (temp, shared) = vacuum_fixture();
    Database::incremental_vacuum_in_batches(&shared, || {
        let conn = shared.try_lock().expect("allow writes between batches");
        conn.execute("DELETE FROM bulk", []).unwrap();
    })
    .unwrap();
    drop(shared);

    let reopened = Connection::open(temp.path()).unwrap();
    assert!(freelist_count(&reopened) > 0, "do not chase new deletions");
    let shared = Mutex::new(reopened);
    Database::incremental_vacuum_in_batches(&shared, || {}).unwrap();
    assert_eq!(freelist_count(&shared.lock().unwrap()), 0);
}

/// Web v19 -> v20（上游 v22 -> v23）：补上 `mcp_servers.enabled_omp`，否则读 MCP 列表报
/// `no such column`。Skills 没有 omp 列（启用状态按原生目录现算）。
#[test]
fn migration_v19_to_v20_adds_enabled_omp_to_mcp_servers_only() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    conn.execute_batch("ALTER TABLE mcp_servers DROP COLUMN enabled_omp;")
        .expect("rewind mcp_servers to v19 shape");
    conn.execute(
        "INSERT INTO mcp_servers (id, name, server_config, enabled_pi) VALUES ('mcp-1', 'm', '{}', 1)",
        [],
    )
    .expect("seed mcp row");
    Database::set_user_version(&conn, 19).expect("set user_version=19");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    assert!(Database::has_column(&conn, "mcp_servers", "enabled_omp").unwrap());
    assert!(!Database::has_column(&conn, "skills", "enabled_omp").unwrap());
    let (pi, omp): (i64, i64) = conn
        .query_row(
            "SELECT enabled_pi, enabled_omp FROM mcp_servers WHERE id = 'mcp-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read mcp row");
    assert_eq!((pi, omp), (1, 0));
}

/// Web v20 -> v21（上游 v23 -> v24）：mcp_servers、skills 补上 `enabled_dsh`，session_log_sync 补上
/// `parser_state`，已有的会话游标原样保留，Oh My Pi 的开关不受影响。
#[test]
fn migration_v20_to_v21_adds_dsh_flags_and_parser_state_preserving_cursors() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    conn.execute_batch(
        "ALTER TABLE mcp_servers DROP COLUMN enabled_dsh;
         ALTER TABLE skills DROP COLUMN enabled_dsh;
         ALTER TABLE session_log_sync DROP COLUMN parser_state;
         INSERT INTO mcp_servers (id, name, server_config, enabled_omp) VALUES ('shared', 'm', '{}', 1);
         INSERT INTO session_log_sync (file_path, last_modified, last_line_offset, last_synced_at, last_byte_offset)
         VALUES ('dsh:test', 11, 123, 12, 123);",
    )
    .expect("rewind to v20 shape");
    Database::set_user_version(&conn, 20).expect("set user_version=20");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");
    Database::apply_schema_migrations_on_conn(&conn).expect("re-apply migrations");

    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    assert!(Database::has_column(&conn, "skills", "enabled_dsh").unwrap());
    let (omp, dsh): (i64, i64) = conn
        .query_row(
            "SELECT enabled_omp, enabled_dsh FROM mcp_servers WHERE id = 'shared'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read mcp row");
    assert_eq!((omp, dsh), (1, 0));
    let cursor: (i64, i64, Option<String>) = conn
        .query_row(
            "SELECT last_modified, last_byte_offset, parser_state FROM session_log_sync",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("read cursor");
    assert_eq!(cursor, (11, 123, None));
}

/// Web v21 形状的用量明细与日汇总（没有 pricing_model / input_token_semantics，汇总主键不含
/// request_model / pricing_model），带几行能区分输入 Token 语义回填规则的数据。
fn seed_v21_usage_tables(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE proxy_request_logs (
            request_id TEXT PRIMARY KEY, provider_id TEXT NOT NULL, app_type TEXT NOT NULL,
            model TEXT NOT NULL, request_model TEXT,
            input_tokens INTEGER NOT NULL DEFAULT 0, output_tokens INTEGER NOT NULL DEFAULT 0,
            cache_read_tokens INTEGER NOT NULL DEFAULT 0, cache_creation_tokens INTEGER NOT NULL DEFAULT 0,
            total_cost_usd TEXT NOT NULL DEFAULT '0', latency_ms INTEGER NOT NULL,
            status_code INTEGER NOT NULL, session_id TEXT, created_at INTEGER NOT NULL,
            data_source TEXT NOT NULL DEFAULT 'proxy'
        );
        CREATE TABLE usage_daily_rollups (
            date TEXT NOT NULL, app_type TEXT NOT NULL, provider_id TEXT NOT NULL, model TEXT NOT NULL,
            request_count INTEGER NOT NULL DEFAULT 0, success_count INTEGER NOT NULL DEFAULT 0,
            input_tokens INTEGER NOT NULL DEFAULT 0, output_tokens INTEGER NOT NULL DEFAULT 0,
            cache_read_tokens INTEGER NOT NULL DEFAULT 0, cache_creation_tokens INTEGER NOT NULL DEFAULT 0,
            total_cost_usd TEXT NOT NULL DEFAULT '0', avg_latency_ms INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (date, app_type, provider_id, model)
        );
        INSERT INTO proxy_request_logs
            (request_id, provider_id, app_type, model, input_tokens, cache_read_tokens,
             cache_creation_tokens, latency_ms, status_code, created_at)
        VALUES
            ('codex-total', 'p', 'codex', 'gpt-5.6', 1000, 300, 200, 1, 200, 1),
            ('codex-legacy', 'p', 'codex', 'gpt-5.6', 400, 300, 200, 1, 200, 1),
            ('codex-no-write', 'p', 'codex', 'gpt-5.6', 1000, 300, 0, 1, 200, 1),
            ('claude-fresh', 'p', 'claude', 'claude-sonnet-5', 100, 50, 20, 1, 200, 1);
        INSERT INTO usage_daily_rollups
            (date, app_type, provider_id, model, request_count, success_count,
             input_tokens, cache_read_tokens, cache_creation_tokens, total_cost_usd)
        VALUES
            ('2026-10-01', 'codex', 'p', 'gpt-5.6', 3, 3, 1000, 300, 200, '0.30'),
            ('2026-10-01', 'gemini', 'p', 'gemini-4', 2, 2, 400, 300, 200, '0.10');",
    )
    .expect("seed v21 usage tables");
}

/// 迁移前后按 `fresh_input_sql` 算出的新增输入与 Web 原先的展示口径一致。
fn assert_usage_dimensions_upgraded(conn: &Connection) {
    let pricing_model = get_column_info(conn, "proxy_request_logs", "pricing_model");
    assert_eq!(pricing_model.r#type, "TEXT");
    assert_eq!(pricing_model.notnull, 0);
    let semantics = get_column_info(conn, "proxy_request_logs", "input_token_semantics");
    assert_eq!(semantics.notnull, 1);
    assert_eq!(normalize_default(&semantics.default).as_deref(), Some("0"));
    for column in ["request_model", "pricing_model", "input_token_semantics"] {
        assert_eq!(
            get_column_info(conn, "usage_daily_rollups", column).notnull,
            1,
            "{column}"
        );
    }

    let fresh = crate::services::sql_helpers::fresh_input_sql("");
    let mut stmt = conn
        .prepare(&format!(
            "SELECT request_id, input_token_semantics, pricing_model IS NULL, {fresh}
             FROM proxy_request_logs ORDER BY request_id"
        ))
        .unwrap();
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("claude-fresh".to_string(), 0, true, 100),
            ("codex-legacy".to_string(), 0, true, 100),
            ("codex-no-write".to_string(), 0, true, 700),
            ("codex-total".to_string(), 1, true, 500),
        ]
    );

    let mut stmt = conn
        .prepare(&format!(
            "SELECT app_type, request_model, pricing_model, input_token_semantics, request_count, {fresh}
             FROM usage_daily_rollups ORDER BY app_type"
        ))
        .unwrap();
    let rollups = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        rollups,
        vec![
            ("codex".to_string(), String::new(), String::new(), 1, 3, 500),
            (
                "gemini".to_string(),
                String::new(),
                String::new(),
                0,
                2,
                100
            ),
        ]
    );

    // 主键带上 request_model：同一模型不同客户端别名可以并存
    conn.execute(
        "INSERT INTO usage_daily_rollups
            (date, app_type, provider_id, model, request_model, request_count)
         VALUES ('2026-10-01', 'codex', 'p', 'gpt-5.6', 'gpt-5.6-alias', 1)",
        [],
    )
    .expect("same model with another request_model");
}

#[test]
fn migration_v21_to_v22_adds_usage_dimensions_and_keeps_web_input_semantics() {
    let conn = Connection::open_in_memory().expect("open memory db");
    seed_v21_usage_tables(&conn);
    Database::set_user_version(&conn, 21).expect("set user_version=21");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");
    Database::apply_schema_migrations_on_conn(&conn).expect("re-apply migrations");

    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    assert_usage_dimensions_upgraded(&conn);
}

/// Web v22 -> v23（上游 v24 -> v25）-> v24（WorkBuddy，上游 v25 -> v26）-> v25（CodeBuddy，
/// 上游 v27 -> v28）-> v26（ZCode，上游 v28 -> v29）：mcp_servers、skills 补上 `enabled_copilot`、
/// `enabled_workbuddy`、`enabled_codebuddy` 与 `enabled_zcode`，默认关，其余应用的开关原样保留；
/// 重复执行迁移不改动已经打开的开关。
#[test]
fn migration_from_v22_adds_copilot_and_workbuddy_flags_without_changing_dsh_state() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    conn.execute_batch(
        "ALTER TABLE mcp_servers DROP COLUMN enabled_copilot;
         ALTER TABLE skills DROP COLUMN enabled_copilot;
         ALTER TABLE mcp_servers DROP COLUMN enabled_workbuddy;
         ALTER TABLE skills DROP COLUMN enabled_workbuddy;
         ALTER TABLE mcp_servers DROP COLUMN enabled_codebuddy;
         ALTER TABLE skills DROP COLUMN enabled_codebuddy;
         ALTER TABLE mcp_servers DROP COLUMN enabled_zcode;
         ALTER TABLE skills DROP COLUMN enabled_zcode;
         INSERT INTO mcp_servers (id, name, server_config, enabled_dsh)
         VALUES ('shared', 'Shared MCP', '{}', 1);
         INSERT INTO skills (id, name, directory, enabled_dsh)
         VALUES ('skill', 'Skill', 'skill', 1);",
    )
    .expect("rewind to v22 shape");
    Database::set_user_version(&conn, 22).expect("set user_version=22");

    Database::apply_schema_migrations_on_conn(&conn).expect("upgrade v22 database");
    // v22 → … → v26（ZCode）→ v27（技能仓库主机）→ v28（Qoder）→ v29（agy 代理配置）→ v30（Step Code）
    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    assert_eq!(SCHEMA_VERSION, 30);
    for table in ["mcp_servers", "skills"] {
        let flags: (bool, bool, bool, bool, bool) = conn
            .query_row(
                &format!(
                    "SELECT enabled_dsh, enabled_copilot, enabled_workbuddy, enabled_codebuddy, enabled_zcode FROM {table}"
                ),
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .expect("read migrated flags");
        assert_eq!(flags, (true, false, false, false, false), "{table}");
    }

    conn.execute("UPDATE skills SET enabled_copilot = 1", [])
        .unwrap();
    Database::apply_schema_migrations_on_conn(&conn).expect("reopen migrated database");
    assert!(conn
        .query_row("SELECT enabled_copilot FROM skills", [], |row| row
            .get::<_, bool>(0))
        .unwrap());
}

/// 全新安装：先建表，再从 user_version=0 跑迁移，两张表都有 DSH、Copilot、WorkBuddy 与
/// CodeBuddy 的开关列。
#[test]
fn fresh_install_has_dsh_copilot_and_workbuddy_flags_at_current_version() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");
    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    for table in ["mcp_servers", "skills"] {
        for column in [
            "enabled_dsh",
            "enabled_copilot",
            "enabled_workbuddy",
            "enabled_codebuddy",
            "enabled_zcode",
            "enabled_qoder",
            "enabled_stepcode",
        ] {
            assert!(
                Database::has_column(&conn, table, column).expect("inspect column"),
                "{table}.{column} missing on fresh install"
            );
        }
    }
}

/// 上游 04f13831（`qoder_migration_adds_enabled_qoder_to_v30_and_fresh_databases`，上游编号
/// v30 -> v31）：Web v27 库（还没有 Qoder）升级后两张表都有 `enabled_qoder`，已有行默认 0、
/// 别的开关原样；全新库同样有这一列。
#[test]
fn qoder_migration_adds_enabled_qoder_to_v27_and_fresh_databases() -> Result<(), AppError> {
    let conn = Connection::open_in_memory()?;
    Database::create_tables_on_conn(&conn)?;
    for table in ["mcp_servers", "skills"] {
        conn.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN enabled_qoder;"))?;
    }
    conn.execute_batch("INSERT INTO mcp_servers (id, name, server_config, enabled_zcode) VALUES ('m', 'm', '{\"command\":\"echo\"}', 1); INSERT INTO skills (id, name, directory, enabled_zcode) VALUES ('s', 's', 's', 1);")?;
    Database::set_user_version(&conn, 27)?;
    Database::apply_schema_migrations_on_conn(&conn)?;
    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION);
    for (table, id) in [("mcp_servers", "m"), ("skills", "s")] {
        let flags = conn.query_row(
            &format!("SELECT enabled_zcode, enabled_qoder FROM {table} WHERE id = '{id}'"),
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?;
        assert_eq!(flags, (1, 0), "{table}");
    }

    let fresh = Connection::open_in_memory()?;
    Database::create_tables_on_conn(&fresh)?;
    Database::apply_schema_migrations_on_conn(&fresh)?;
    for table in ["mcp_servers", "skills"] {
        assert!(Database::has_column(&fresh, table, "enabled_qoder")?);
    }
    Ok(())
}

/// 上游 26cc203eb（上游编号 v31 -> v32）：Web v29 库（还没有 Step Code）升级后两张表都有
/// `enabled_stepcode`，已有行默认 0、别的开关原样；重复打开不改动已经打开的开关。
#[test]
fn stepcode_migration_adds_enabled_stepcode_to_v29_databases() -> Result<(), AppError> {
    let conn = Connection::open_in_memory()?;
    Database::create_tables_on_conn(&conn)?;
    for table in ["mcp_servers", "skills"] {
        conn.execute_batch(&format!(
            "ALTER TABLE {table} DROP COLUMN enabled_stepcode;"
        ))?;
    }
    conn.execute_batch("INSERT INTO mcp_servers (id, name, server_config, enabled_qoder) VALUES ('m', 'm', '{\"command\":\"echo\"}', 1); INSERT INTO skills (id, name, directory, enabled_qoder) VALUES ('s', 's', 's', 1);")?;
    Database::set_user_version(&conn, 29)?;
    Database::apply_schema_migrations_on_conn(&conn)?;
    assert_eq!(Database::get_user_version(&conn)?, SCHEMA_VERSION);
    let flags = |table: &str| {
        conn.query_row(
            &format!("SELECT enabled_qoder, enabled_stepcode FROM {table}"),
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
    };
    for table in ["mcp_servers", "skills"] {
        assert_eq!(flags(table)?, (1, 0), "{table}");
        conn.execute(&format!("UPDATE {table} SET enabled_stepcode = 1"), [])?;
    }
    Database::create_tables_on_conn(&conn)?;
    Database::apply_schema_migrations_on_conn(&conn)?;
    for table in ["mcp_servers", "skills"] {
        assert_eq!(flags(table)?, (1, 1), "{table}");
    }
    Ok(())
}

/// Step Code 的 MCP / Skills 开关与其他应用的开关各自读写，互不影响（列序写错会串到别的应用）。
#[test]
fn stepcode_flags_persist_independently_of_other_apps() {
    let db = Database::memory().expect("memory db");
    let server: crate::app_config::McpServer = serde_json::from_value(json!({
        "id": "m", "name": "m", "server": {"command": "echo"},
        "apps": {"stepcode": true, "pi": true}
    }))
    .unwrap();
    db.save_mcp_server(&server).unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(saved["m"].apps.stepcode && saved["m"].apps.pi && !saved["m"].apps.qoder);
    assert_eq!(
        db.mcp_server_ids_enabled_for(&AppType::StepCode).unwrap(),
        ["m"]
    );
    db.update_mcp_server_app_enabled("m", &AppType::StepCode, false)
        .unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(!saved["m"].apps.stepcode && saved["m"].apps.pi);

    let skill: crate::app_config::InstalledSkill = serde_json::from_value(json!({
        "id": "s", "name": "s", "description": "", "directory": "s",
        "apps": {"stepcode": true, "claude": true}, "installedAt": 0
    }))
    .unwrap();
    db.save_skill(&skill).unwrap();
    let saved = db.get_installed_skill("s").unwrap().unwrap();
    assert!(saved.apps.stepcode && saved.apps.claude && !saved.apps.qoder);
    let mut apps = saved.apps.clone();
    apps.stepcode = false;
    apps.qoder = true;
    db.update_skill_apps("s", &apps).unwrap();
    let saved = &db.get_all_installed_skills().unwrap()["s"];
    assert!(!saved.apps.stepcode && saved.apps.qoder && saved.apps.claude);
}

/// 上游 d0da1349（workbuddy_fresh_install_has_columns_and_persists_flags_independently）：
/// WorkBuddy 的 MCP / Skills 开关与其他应用的开关各自读写，互不影响。上游另有几条从上游
/// v22–v25 与 WorkBuddy 开发版补列的迁移用例，Web 的版本链不同（v23 -> v24 只补 WorkBuddy 列），不迁。
#[test]
fn workbuddy_flags_persist_independently_of_other_apps() {
    let db = Database::memory().expect("memory db");
    let server: crate::app_config::McpServer = serde_json::from_value(json!({
        "id": "m", "name": "m", "server": {"command": "echo"},
        "apps": {"workbuddy": true, "dsh": true, "omp": true, "kimi": true}
    }))
    .unwrap();
    db.save_mcp_server(&server).unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(saved["m"].apps.workbuddy && saved["m"].apps.dsh && saved["m"].apps.omp);
    db.update_mcp_server_app_enabled("m", &AppType::WorkBuddy, false)
        .unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(!saved["m"].apps.workbuddy);
    assert!(saved["m"].apps.dsh && saved["m"].apps.omp && saved["m"].apps.kimi);
    db.update_mcp_server_app_enabled("m", &AppType::Dsh, false)
        .unwrap();
    db.update_mcp_server_app_enabled("m", &AppType::WorkBuddy, true)
        .unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(saved["m"].apps.workbuddy && !saved["m"].apps.dsh && saved["m"].apps.kimi);

    let skill: crate::app_config::InstalledSkill = serde_json::from_value(json!({
        "id": "s", "name": "s", "description": "", "directory": "s",
        "apps": {"workbuddy": true, "dsh": true, "claude": true}, "installedAt": 0
    }))
    .unwrap();
    db.save_skill(&skill).unwrap();
    let saved = db.get_installed_skill("s").unwrap().unwrap();
    assert!(saved.apps.workbuddy && saved.apps.dsh && saved.apps.claude);
    let mut apps = saved.apps.clone();
    apps.workbuddy = false;
    db.update_skill_apps("s", &apps).unwrap();
    let saved = &db.get_all_installed_skills().unwrap()["s"];
    assert!(!saved.apps.workbuddy && saved.apps.dsh && saved.apps.claude);
    let mut apps = saved.apps.clone();
    apps.dsh = false;
    apps.workbuddy = true;
    db.update_skill_apps("s", &apps).unwrap();
    let saved = &db.get_all_installed_skills().unwrap()["s"];
    assert!(saved.apps.workbuddy && !saved.apps.dsh && saved.apps.claude);
}

/// Web v24 -> v25（CodeBuddy，上游 e6fd4acc 的 v27 -> v28）：只补 `enabled_codebuddy`，默认关，
/// 已有的 WorkBuddy 开关不变；已打开的 CodeBuddy 开关在重复迁移后仍保留，且与 WorkBuddy 各自读写。
/// 上游另有「开发版 v27 补 GitLab 列」的用例，Web 版本链不同，不迁。
#[test]
fn migration_v24_to_v25_adds_codebuddy_flags_independently_of_workbuddy() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    conn.execute_batch(
        "ALTER TABLE mcp_servers DROP COLUMN enabled_codebuddy;
         ALTER TABLE skills DROP COLUMN enabled_codebuddy;
         INSERT INTO mcp_servers (id, name, server_config, enabled_workbuddy)
         VALUES ('shared', 'Shared MCP', '{}', 1);
         INSERT INTO skills (id, name, directory, enabled_workbuddy)
         VALUES ('skill', 'Skill', 'skill', 1);",
    )
    .expect("rewind to v24 shape");
    Database::set_user_version(&conn, 24).expect("set user_version=24");

    Database::apply_schema_migrations_on_conn(&conn).expect("upgrade v24 database");
    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    for table in ["mcp_servers", "skills"] {
        let flags: (bool, bool) = conn
            .query_row(
                &format!("SELECT enabled_workbuddy, enabled_codebuddy FROM {table}"),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read migrated flags");
        assert_eq!(flags, (true, false), "{table}");
        conn.execute(&format!("UPDATE {table} SET enabled_codebuddy = 1"), [])
            .unwrap();
    }

    Database::set_user_version(&conn, 24).unwrap();
    Database::apply_schema_migrations_on_conn(&conn).expect("re-run v24 -> v25");
    for table in ["mcp_servers", "skills"] {
        let enabled: bool = conn
            .query_row(
                &format!("SELECT enabled_codebuddy FROM {table}"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(enabled, "{table}");
    }

    let db = Database::memory().expect("memory db");
    let server: crate::app_config::McpServer = serde_json::from_value(json!({
        "id": "m", "name": "m", "server": {"command": "echo"},
        "apps": {"codebuddy": true, "workbuddy": true}
    }))
    .unwrap();
    db.save_mcp_server(&server).unwrap();
    db.update_mcp_server_app_enabled("m", &AppType::Codebuddy, false)
        .unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(!saved["m"].apps.codebuddy && saved["m"].apps.workbuddy);

    let skill: crate::app_config::InstalledSkill = serde_json::from_value(json!({
        "id": "s", "name": "s", "description": "", "directory": "s",
        "apps": {"codebuddy": true}, "installedAt": 0
    }))
    .unwrap();
    db.save_skill(&skill).unwrap();
    let mut apps = db.get_installed_skill("s").unwrap().unwrap().apps;
    assert!(apps.codebuddy && !apps.workbuddy);
    apps.codebuddy = false;
    apps.workbuddy = true;
    db.update_skill_apps("s", &apps).unwrap();
    let saved = &db.get_all_installed_skills().unwrap()["s"];
    assert!(!saved.apps.codebuddy && saved.apps.workbuddy);
}

/// Web v25 -> v26（ZCode，上游 d26be6ec 的 v28 -> v29，对应上游
/// `zcode_migration_adds_enabled_zcode_to_v28_and_fresh_databases`）：只补 `enabled_zcode`，
/// 默认关，已有的 CodeBuddy 开关不变；已打开的 ZCode 开关在重复迁移后仍保留，且与 CodeBuddy 各自读写。
#[test]
fn migration_v25_to_v26_adds_zcode_flags_independently_of_codebuddy() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    conn.execute_batch(
        "ALTER TABLE mcp_servers DROP COLUMN enabled_zcode;
         ALTER TABLE skills DROP COLUMN enabled_zcode;
         INSERT INTO mcp_servers (id, name, server_config, enabled_codebuddy)
         VALUES ('shared', 'Shared MCP', '{}', 1);
         INSERT INTO skills (id, name, directory, enabled_codebuddy)
         VALUES ('skill', 'Skill', 'skill', 1);",
    )
    .expect("rewind to v25 shape");
    Database::set_user_version(&conn, 25).expect("set user_version=25");

    Database::apply_schema_migrations_on_conn(&conn).expect("upgrade v25 database");
    assert_eq!(Database::get_user_version(&conn).unwrap(), SCHEMA_VERSION);
    for table in ["mcp_servers", "skills"] {
        let flags: (bool, bool) = conn
            .query_row(
                &format!("SELECT enabled_codebuddy, enabled_zcode FROM {table}"),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read migrated flags");
        assert_eq!(flags, (true, false), "{table}");
        conn.execute(&format!("UPDATE {table} SET enabled_zcode = 1"), [])
            .unwrap();
    }

    Database::set_user_version(&conn, 25).unwrap();
    Database::apply_schema_migrations_on_conn(&conn).expect("re-run v25 -> v26");
    for table in ["mcp_servers", "skills"] {
        let enabled: bool = conn
            .query_row(&format!("SELECT enabled_zcode FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(enabled, "{table}");
    }

    let db = Database::memory().expect("memory db");
    let server: crate::app_config::McpServer = serde_json::from_value(json!({
        "id": "m", "name": "m", "server": {"command": "echo"},
        "apps": {"zcode": true, "codebuddy": true}
    }))
    .unwrap();
    db.save_mcp_server(&server).unwrap();
    db.update_mcp_server_app_enabled("m", &AppType::ZCode, false)
        .unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(!saved["m"].apps.zcode && saved["m"].apps.codebuddy);

    let skill: crate::app_config::InstalledSkill = serde_json::from_value(json!({
        "id": "s", "name": "s", "description": "", "directory": "s",
        "apps": {"zcode": true}, "installedAt": 0
    }))
    .unwrap();
    db.save_skill(&skill).unwrap();
    let mut apps = db.get_installed_skill("s").unwrap().unwrap().apps;
    assert!(apps.zcode && !apps.codebuddy);
    apps.zcode = false;
    apps.codebuddy = true;
    db.update_skill_apps("s", &apps).unwrap();
    let saved = &db.get_all_installed_skills().unwrap()["s"];
    assert!(!saved.apps.zcode && saved.apps.codebuddy);
}

/// Web v26 -> v27（上游 dbc7eb71 的 v26 -> v27，对应上游
/// `migration_v26_to_v27_adds_skill_repo_host`）：skill_repos 加 `host`（默认 github.com）、
/// skills 加 `repo_host`（不回填，NULL 按 github.com 读）；重复执行不报错、不改值。
#[test]
fn migration_v26_to_v27_adds_skill_repo_host() {
    let conn = Connection::open_in_memory().expect("open memory db");
    conn.execute_batch(
        r#"
        CREATE TABLE skills (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            directory TEXT NOT NULL,
            repo_owner TEXT,
            repo_name TEXT
        );
        INSERT INTO skills (id, name, directory, repo_owner, repo_name)
        VALUES ('owner/repo:demo', 'Demo', 'demo', 'owner', 'repo');

        CREATE TABLE skill_repos (
            owner TEXT NOT NULL, name TEXT NOT NULL, branch TEXT NOT NULL DEFAULT 'main',
            enabled BOOLEAN NOT NULL DEFAULT 1, PRIMARY KEY (owner, name)
        );
        INSERT INTO skill_repos (owner, name, branch, enabled)
        VALUES ('owner', 'repo', 'develop', 0);
        "#,
    )
    .expect("seed v26 skill tables");
    Database::set_user_version(&conn, 26).expect("set user_version=26");

    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    assert_eq!(
        Database::get_user_version(&conn).expect("version after migration"),
        SCHEMA_VERSION
    );
    // 已有仓库原样保留，主机靠列默认值落成 github.com
    let (host, branch, enabled): (String, String, bool) = conn
        .query_row("SELECT host, branch, enabled FROM skill_repos", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .expect("migrated repo");
    assert_eq!(
        (host.as_str(), branch.as_str(), enabled),
        ("github.com", "develop", false)
    );
    // 已安装的技能不回填：NULL 就按 github.com 读
    let repo_host: Option<String> = conn
        .query_row("SELECT repo_host FROM skills", [], |row| row.get(0))
        .expect("migrated skill");
    assert_eq!(repo_host, None);

    // 可重复执行：再跑一遍迁移不报错，值不变
    conn.execute("UPDATE skill_repos SET host = 'gitlab.example.com'", [])
        .unwrap();
    Database::set_user_version(&conn, 26).unwrap();
    Database::apply_schema_migrations_on_conn(&conn).expect("re-run v26 -> v27");
    let host: String = conn
        .query_row("SELECT host FROM skill_repos", [], |row| row.get(0))
        .unwrap();
    assert_eq!(host, "gitlab.example.com");
}

/// 全新安装与桌面端快照兜底：建表语句自带两列；缺列的快照（版本号已是当前版本）由建表阶段补上。
#[test]
fn skill_repo_host_columns_exist_on_fresh_and_patched_snapshots() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    assert!(Database::has_column(&conn, "skill_repos", "host").unwrap());
    assert!(Database::has_column(&conn, "skills", "repo_host").unwrap());

    conn.execute_batch(
        "ALTER TABLE skills DROP COLUMN repo_host;
         CREATE TABLE skill_repos_old AS SELECT owner, name, branch, enabled FROM skill_repos;
         DROP TABLE skill_repos;
         ALTER TABLE skill_repos_old RENAME TO skill_repos;",
    )
    .expect("rewind to snapshot without host columns");
    Database::set_user_version(&conn, SCHEMA_VERSION).unwrap();
    Database::create_tables_on_conn(&conn).expect("patch snapshot");
    assert!(Database::has_column(&conn, "skill_repos", "host").unwrap());
    assert!(Database::has_column(&conn, "skills", "repo_host").unwrap());
}

/// 桌面端快照（版本号被改写为 Web 当前版本、不再走迁移）缺 `enabled_copilot` 时由建表阶段补上，
/// 已有的开关不受影响，读写 MCP / Skills 不报 `no such column`。
#[test]
fn create_tables_patches_copilot_flags_into_current_version_snapshots() {
    let conn = Connection::open_in_memory().expect("open memory db");
    Database::create_tables_on_conn(&conn).expect("create tables");
    conn.execute_batch(
        "ALTER TABLE mcp_servers DROP COLUMN enabled_copilot;
         ALTER TABLE skills DROP COLUMN enabled_copilot;
         INSERT INTO mcp_servers (id, name, server_config, enabled_kimi)
         VALUES ('m', 'm', '{}', 1);
         INSERT INTO skills (id, name, directory, enabled_claude)
         VALUES ('s', 's', 's', 1);",
    )
    .expect("desktop snapshot without copilot flags");
    Database::set_user_version(&conn, SCHEMA_VERSION).expect("set current user_version");

    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    for (table, flag) in [
        ("mcp_servers", "enabled_kimi"),
        ("skills", "enabled_claude"),
    ] {
        assert!(Database::has_column(&conn, table, "enabled_copilot").unwrap());
        let flags: (bool, bool) = conn
            .query_row(
                &format!("SELECT {flag}, enabled_copilot FROM {table}"),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(flags, (true, false), "{table}");
    }
}

/// MCP 与 Skills 的 Copilot 开关在库里各自独立保存（上游 copilot_clean_database 用例）。
#[test]
fn copilot_clean_database_persists_mcp_and_skill_flags_independently() {
    let db = Database::memory().unwrap();
    let server = serde_json::from_value(json!({
        "id": "m", "name": "m", "server": {"command": "echo"},
        "apps": {"copilot": true, "kimi": true}
    }))
    .unwrap();
    db.save_mcp_server(&server).unwrap();
    db.update_mcp_server_app_enabled("m", &AppType::Copilot, false)
        .unwrap();
    let saved = db.get_all_mcp_servers().unwrap();
    assert!(!saved["m"].apps.copilot);
    assert!(saved["m"].apps.kimi);

    let skill = serde_json::from_value(json!({
        "id": "s", "name": "s", "description": "", "directory": "s",
        "apps": {"copilot": true, "claude": true}, "installedAt": 0
    }))
    .unwrap();
    db.save_skill(&skill).unwrap();
    let saved = db.get_installed_skill("s").unwrap().unwrap();
    assert!(saved.apps.copilot && saved.apps.claude);
    let mut apps = saved.apps.clone();
    apps.copilot = false;
    db.update_skill_apps("s", &apps).unwrap();
    let saved = db.get_all_installed_skills().unwrap();
    assert!(!saved["s"].apps.copilot && saved["s"].apps.claude);
}

/// 桌面端快照迁入时版本号被改写为 Web 当前版本、不再走迁移，缺的用量列由建表阶段补上。
#[test]
fn create_tables_patches_usage_dimensions_into_current_version_snapshots() {
    let conn = Connection::open_in_memory().expect("open memory db");
    seed_v21_usage_tables(&conn);
    Database::set_user_version(&conn, SCHEMA_VERSION).expect("set current user_version");

    Database::create_tables_on_conn(&conn).expect("create tables");
    Database::create_tables_on_conn(&conn).expect("create tables again");
    Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

    assert_usage_dimensions_upgraded(&conn);
}

// 上游 4aeaccf1 / e34b91cf：删托管账号时解绑绑着它的第三方 Codex 卡；官方卡（含没分类的旧卡）
// 和绑着别的账号的卡都保持原样
#[test]
fn unbind_codex_managed_accounts_detaches_only_the_removed_accounts() {
    let db = Database::memory().expect("create memory db");
    let bound = |account: &str| {
        json!({
            "authBinding": {
                "source": "managed_account",
                "authProvider": "codex_oauth",
                "accountId": account
            },
        })
    };
    // 有自己的上游地址才算第三方卡，否则绑着托管账号就认作官方卡
    let relay = "model_provider = \"relay\"\n[model_providers.relay]\nbase_url = \"https://relay.example/v1\"\n";
    for (id, account, category, config) in [
        ("official", "acct-gone", Some("official"), ""),
        ("legacy", " acct-gone ", None, ""),
        ("relay", " acct-gone ", Some("custom"), relay),
        ("other", "acct-other", Some("custom"), relay),
    ] {
        let mut provider = Provider::with_id(
            id.to_string(),
            id.to_string(),
            json!({ "auth": { "tokens": { "access_token": "t" } }, "config": config }),
            None,
        );
        provider.category = category.map(str::to_string);
        provider.meta = Some(serde_json::from_value(bound(account)).unwrap());
        db.save_provider(&AppType::Codex, &provider).unwrap();
    }
    let before = serde_json::to_value(db.get_all_providers(&AppType::Codex).unwrap()).unwrap();

    let affected = db
        .unbind_codex_managed_accounts(&["acct-gone".to_string()])
        .unwrap();
    assert_eq!(affected, vec!["relay".to_string()]);

    let after = serde_json::to_value(db.get_all_providers(&AppType::Codex).unwrap()).unwrap();
    assert!(after["relay"]["meta"].get("authBinding").is_none());
    assert_eq!(after["relay"]["settingsConfig"]["auth"], json!({}));
    for id in ["official", "legacy", "other"] {
        assert_eq!(after[id], before[id], "{id}");
    }

    assert!(db.unbind_codex_managed_accounts(&[]).unwrap().is_empty());
}

#[test]
fn recovers_after_a_panic_poisons_the_connection_lock() {
    let db = std::sync::Arc::new(Database::memory().expect("memory db"));
    db.set_setting("kept", "1").expect("seed");

    let poisoner = std::sync::Arc::clone(&db);
    let joined = std::thread::spawn(move || {
        let conn = poisoner.conn.lock().expect("lock conn");
        conn.execute_batch("BEGIN; INSERT INTO settings (key, value) VALUES ('lost', '1');")
            .expect("open transaction");
        panic!("task panics while holding the lock");
    })
    .join();
    assert!(joined.is_err());
    assert!(db.conn.is_poisoned());

    // 中毒后仍能读写，半截事务被回滚
    assert_eq!(
        db.get_setting("kept")
            .expect("read after poison")
            .as_deref(),
        Some("1")
    );
    assert_eq!(db.get_setting("lost").expect("read after poison"), None);
    db.set_setting("after", "1").expect("write after poison");
    assert!(!db.conn.is_poisoned());
}

#[test]
fn keeps_the_lock_poisoned_when_rollback_fails() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};
    let db = std::sync::Arc::new(Database::memory().expect("memory db"));

    let poisoner = std::sync::Arc::clone(&db);
    let joined = std::thread::spawn(move || {
        let conn = poisoner.conn.lock().expect("lock conn");
        conn.execute_batch("BEGIN").expect("open transaction");
        conn.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
            AuthAction::Transaction {
                operation: TransactionOperation::Rollback,
            } => Authorization::Deny,
            _ => Authorization::Allow,
        }));
        panic!("task panics while holding the lock");
    })
    .join();
    assert!(joined.is_err());

    assert!(db.get_setting("kept").is_err());
    assert!(db.conn.is_poisoned());
}

// 上游还覆盖 `get_proxy_client_endpoint_sync`（`is_live_takeover_active_sync` 已随上游
// `8f465ebd` 删除），Web 没有这个 DAO；Web proxy DAO 里直接加锁的三处（读写代理开关、补建 proxy_config 行）都在这里。
#[tokio::test]
async fn proxy_dao_calls_survive_a_poisoned_lock() {
    let db = std::sync::Arc::new(Database::memory().expect("memory db"));
    db.set_proxy_flags_sync(&AppType::Claude, true, true)
        .expect("set flags");

    // 每次调用前都重新毒化，确保每个调用点自己完成恢复
    let poison = || {
        let poisoner = std::sync::Arc::clone(&db);
        let joined = std::thread::spawn(move || {
            let _conn = poisoner.conn.lock().expect("lock conn");
            panic!("task panics while holding the lock");
        })
        .join();
        assert!(joined.is_err());
        assert!(db.conn.is_poisoned());
    };

    poison();
    db.set_proxy_flags_sync(&AppType::Claude, true, false)
        .expect("set flags after poison");
    poison();
    assert_eq!(
        db.get_proxy_flags_sync(&AppType::Claude),
        (true, false),
        "get_proxy_flags_sync after poison"
    );
    poison();
    db.set_pricing_model_source(&AppType::Claude, "request")
        .await
        .expect("set pricing source after poison");
    assert_eq!(
        db.get_pricing_model_source(&AppType::Claude)
            .await
            .expect("read pricing source"),
        "request"
    );
}
