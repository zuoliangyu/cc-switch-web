//! Codex 历史会话归桶迁移，以及官方会话的可选统一与账本恢复。

use crate::app_config::AppType;
use crate::codex_config::{
    get_codex_config_dir, read_codex_config_text, CC_SWITCH_CODEX_MODEL_PROVIDER_ID,
    CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID,
};
use crate::codex_rollout_file;
use crate::config::{atomic_write, get_app_config_dir, get_home_dir};
use crate::database::{Database, CODEX_OFFICIAL_PROVIDER_ID};
use crate::error::AppError;
use crate::live::project::codex::is_cc_switch_route_id;
use crate::settings::{
    CodexLegacyOfficialHistoryBucketMigration, CodexOfficialHistoryUnifyMigration,
    CodexProviderTemplateMigration, CodexThirdPartyHistoryProviderBucketMigration,
};
use crate::sync_utils::MutexExt;
use chrono::{Local, Utc};
use rusqlite::{backup::Backup, params_from_iter, Connection};
use serde_json::Value;
use std::collections::{hash_map::DefaultHasher, BTreeSet, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use toml_edit::DocumentMut;

pub(crate) const THIRD_PARTY_MIGRATION_NAME: &str = "codex-history-provider-migration-v1";
pub(crate) const MIGRATION_NAME: &str = "codex-official-history-unify-v1";
pub(crate) const RESTORE_BACKUP_NAME: &str = "codex-official-history-unify-restore-v1";
const OFFICIAL_PROVIDER_ID: &str = "openai";
const STATE_DB_FILENAME: &str = "state_5.sqlite";
const STATE_DB_ID_CHUNK: usize = 500;

/// 旧版 CC Switch 自己写过的 provider id：前一段是和桌面端共有的旧预设，最后几个只有 Web
/// 旧版用过（旧预设，以及通用供应商生成的 `newapi`）。记在这些 id 下的会话归 custom 组；
/// 别的 id 是用户自己起的，配置和会话都不碰。`azure`、`xai` 也当过预设的 id，但用户自己
/// 也常这么起名，认不准就按用户的处理。
const CC_SWITCH_LEGACY_CODEX_MODEL_PROVIDER_IDS: &[&str] = &[
    "ccswitch",
    "aicodemirror",
    "aicoding",
    "aigocode",
    "aihubmix",
    "ark_agentplan",
    "bailian",
    "bailing",
    "byteplus",
    "claudecn",
    "compshare",
    "compshare_coding",
    "crazyrouter",
    "ctok",
    "cubence",
    "deepseek",
    "dmxapi",
    "doubaoseed",
    "eflowcode",
    "etok",
    "kimi",
    "lemondata",
    "longcat",
    "micu",
    "minimax",
    "minimax_en",
    "modelscope",
    "novita",
    "nvidia",
    "openrouter",
    "packycode",
    "patewayai",
    "pipellm",
    "qianfan_coding",
    "relaxycode",
    "rightcode",
    "runapi",
    "shengsuanyun",
    "siliconflow",
    "siliconflow_en",
    "sssaicode",
    "stepfun",
    "stepfun_en",
    "therouter",
    "xiaomi_mimo",
    "xiaomi_mimo_token_plan",
    "zhipu_glm",
    "zhipu_glm_en",
    "a6api",
    "ddshub",
    "e-flowcode",
    "lionccapi",
    "newapi",
    "x_code",
];

/// 是不是旧版 CC Switch 预设用过的 provider id。
pub(crate) fn is_known_cc_switch_legacy_codex_model_provider_id(provider_id: &str) -> bool {
    CC_SWITCH_LEGACY_CODEX_MODEL_PROVIDER_IDS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(provider_id))
}

static OP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 用户在「备份与恢复」里删除迁移备份目录时拿同一把锁，避免抽掉正在写的备份。
pub(crate) fn lock_history_op_for_backup_cleanup() -> std::sync::MutexGuard<'static, ()> {
    lock_operation()
}

fn lock_operation() -> std::sync::MutexGuard<'static, ()> {
    OP_LOCK.lock_recover()
}

#[derive(Debug, Clone, Default)]
pub struct MigrationOutcome {
    pub migrated_jsonl_files: usize,
    pub migrated_state_rows: usize,
    pub skipped_reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RestoreOutcome {
    pub restored_jsonl_files: usize,
    pub restored_state_rows: usize,
    pub skipped_reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ThirdPartyMigrationOutcome {
    pub source_provider_ids: Vec<String>,
    pub migrated_jsonl_files: usize,
    pub migrated_state_rows: usize,
    pub skipped_reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ProviderTemplateMigrationOutcome {
    pub migrated_provider_ids: Vec<String>,
    pub skipped_reason: Option<String>,
}

pub fn maybe_migrate_codex_third_party_history_provider_bucket(
) -> Result<ThirdPartyMigrationOutcome, AppError> {
    let was_migrated = crate::settings::is_codex_third_party_history_provider_bucket_migrated();
    let codex_dir = get_codex_config_dir();
    let config_text = read_codex_config_text().unwrap_or_default();
    let source_provider_ids = collect_history_model_provider_ids(&codex_dir, &config_text)?;
    if source_provider_ids.is_empty() {
        let live_config_changed =
            crate::codex_config::normalize_codex_live_model_provider_bucket()?;
        if was_migrated && !live_config_changed {
            return Ok(ThirdPartyMigrationOutcome {
                skipped_reason: Some("already_migrated".to_string()),
                ..Default::default()
            });
        }
        crate::settings::mark_codex_third_party_history_provider_bucket_migrated(
            CodexThirdPartyHistoryProviderBucketMigration {
                completed_at: Utc::now().to_rfc3339(),
                target_provider_id: CC_SWITCH_CODEX_MODEL_PROVIDER_ID.to_string(),
                source_provider_ids: Vec::new(),
                migrated_jsonl_files: 0,
                migrated_state_rows: 0,
                scanned_history_files: true,
            },
        )?;
        return Ok(ThirdPartyMigrationOutcome {
            skipped_reason: Some("no_third_party_provider_ids".to_string()),
            ..Default::default()
        });
    }

    let backup_root = migration_backup_root(THIRD_PARTY_MIGRATION_NAME);
    let migrated_jsonl_files = migrate_jsonl_files(&codex_dir, &source_provider_ids, &backup_root)?;
    let migrated_state_rows =
        migrate_state_dbs(&codex_dir, &config_text, &source_provider_ids, &backup_root)?;
    crate::codex_config::normalize_codex_live_model_provider_bucket()?;
    let source_provider_ids = source_provider_ids.into_iter().collect::<Vec<_>>();

    crate::settings::mark_codex_third_party_history_provider_bucket_migrated(
        CodexThirdPartyHistoryProviderBucketMigration {
            completed_at: Utc::now().to_rfc3339(),
            target_provider_id: CC_SWITCH_CODEX_MODEL_PROVIDER_ID.to_string(),
            source_provider_ids: source_provider_ids.clone(),
            migrated_jsonl_files,
            migrated_state_rows,
            scanned_history_files: true,
        },
    )?;

    Ok(ThirdPartyMigrationOutcome {
        source_provider_ids,
        migrated_jsonl_files,
        migrated_state_rows,
        skipped_reason: None,
    })
}

pub fn maybe_migrate_codex_provider_template_bucket(
    db: &Database,
) -> Result<ProviderTemplateMigrationOutcome, AppError> {
    if crate::settings::is_codex_provider_template_migrated() {
        return Ok(ProviderTemplateMigrationOutcome {
            skipped_reason: Some("already_migrated".to_string()),
            ..Default::default()
        });
    }

    let backup_root = migration_backup_root(THIRD_PARTY_MIGRATION_NAME);
    let outcome = migrate_provider_templates_to_custom(db, &backup_root)?;
    crate::settings::mark_codex_provider_template_migrated(CodexProviderTemplateMigration {
        completed_at: Utc::now().to_rfc3339(),
        migrated_provider_ids: outcome.migrated_provider_ids.clone(),
    })?;
    Ok(outcome)
}

/// v3.17–v3.20 官方账号走本地路由时，会话记在 `cc-switch-official` 桶下；v4 起这张表
/// 不再写、旧表被清理，这些会话恢复时报「Model provider `cc-switch-official` not found」
/// （#7948）。它们用的是官方登录、表名本就是 "OpenAI"，迁回内置 "openai" 桶后能力不变，
/// 且这个 id 永远能解析。统一会话开关开着时，随后的统一迁移会再把它们按正常流程搬进
/// custom 桶（备份里记为 openai，关开关时可精确还原），所以这里不看开关。
///
/// config.toml 一个字节都不动。当前选路或某个 profile 仍选着这个 id（Web 仍在用旧版接管、
/// 或用户手动修过）时不迁；state DB 打不开（WSL 路径）时不迁也不写标记，只改 jsonl 恢复时
/// 仍会报错。备份放在已有的会话分组迁移备份目录里。
pub fn maybe_migrate_codex_legacy_official_history_to_openai_bucket(
) -> Result<ThirdPartyMigrationOutcome, AppError> {
    let _guard = lock_operation();
    let codex_dir = get_codex_config_dir();
    let codex_dir_key = canonical_dir_string(&codex_dir);
    if crate::settings::is_codex_legacy_official_history_bucket_migrated_for_dir(&codex_dir_key) {
        return Ok(ThirdPartyMigrationOutcome {
            skipped_reason: Some("already_migrated".to_string()),
            ..Default::default()
        });
    }

    let config_text = read_codex_config_text().unwrap_or_default();
    if codex_config_selects_provider(&config_text, CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID) {
        return Ok(ThirdPartyMigrationOutcome {
            skipped_reason: Some("legacy_route_in_use".to_string()),
            ..Default::default()
        });
    }
    if crate::codex_state_db::codex_state_db_paths(&codex_dir, &config_text)
        .iter()
        .any(|path| path.exists() && !crate::codex_state_db::codex_state_db_is_lockable(path))
    {
        return Ok(ThirdPartyMigrationOutcome {
            skipped_reason: Some("state_db_unlockable".to_string()),
            ..Default::default()
        });
    }

    let source_provider_ids: BTreeSet<String> =
        std::iter::once(CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID.to_string()).collect();
    let backup_root = migration_backup_root(THIRD_PARTY_MIGRATION_NAME);
    let migrated_jsonl_files = migrate_jsonl_files_to(
        &codex_dir,
        &source_provider_ids,
        OFFICIAL_PROVIDER_ID,
        &backup_root,
    )?;
    let migrated_state_rows = migrate_state_dbs_to(
        &codex_dir,
        &config_text,
        &source_provider_ids,
        OFFICIAL_PROVIDER_ID,
        &backup_root,
    )?;

    crate::settings::mark_codex_legacy_official_history_bucket_migrated(
        CodexLegacyOfficialHistoryBucketMigration {
            completed_at: Utc::now().to_rfc3339(),
            target_provider_id: OFFICIAL_PROVIDER_ID.to_string(),
            migrated_jsonl_files,
            migrated_state_rows,
            codex_config_dir: Some(codex_dir_key),
        },
    )?;

    Ok(ThirdPartyMigrationOutcome {
        source_provider_ids: source_provider_ids.into_iter().collect(),
        migrated_jsonl_files,
        migrated_state_rows,
        skipped_reason: None,
    })
}

/// 顶层 `model_provider` 或任一 `[profiles.*]` 的 `model_provider` 是否选着 `provider_id`。
fn codex_config_selects_provider(config_text: &str, provider_id: &str) -> bool {
    let Ok(doc) = config_text.parse::<DocumentMut>() else {
        return false;
    };
    let selects = |item: Option<&toml_edit::Item>| {
        item.and_then(|item| item.as_str())
            .is_some_and(|id| id.trim() == provider_id)
    };
    selects(doc.get("model_provider"))
        || doc
            .get("profiles")
            .and_then(|item| item.as_table_like())
            .is_some_and(|profiles| {
                profiles.iter().any(|(_, profile)| {
                    profile
                        .as_table_like()
                        .is_some_and(|profile| selects(profile.get("model_provider")))
                })
            })
}

/// 统一会话开关的迁移：把留在内建 "openai" 桶的官方会话迁入共享 "custom" 桶。
///
/// 仅当用户在开启弹窗里勾选了"迁入既有官方会话"（`unify_codex_migrate_existing`）时执行；
/// 开关关闭时标记与勾选意愿都会被清除（见 `save_settings_internal`）。
/// 勾选后不只跑一次：开启时一次、之后每次服务启动一次。Codex 续聊用线程自己记的 provider id，
/// 开关开着（live 选 custom）时之后又落进 openai 桶的会话（开关关过又开、绕过 CC Switch
/// 用过 Codex）也得跟着迁，否则切到第三方后它们仍走官方，不跟着切换。
/// 为免每次启动都扫一遍会话目录（几千个文件、还要解压 .zst），先查 state DB：
/// 没有 openai 线程就跳过；读不到 state DB 时退回「每个 Codex 目录只全扫一次」。
pub fn maybe_migrate_codex_official_history() -> Result<MigrationOutcome, AppError> {
    if !crate::settings::unify_codex_session_history() {
        return Ok(MigrationOutcome {
            skipped_reason: Some("unify_toggle_off".to_string()),
            ..Default::default()
        });
    }
    if !crate::settings::unify_codex_migrate_existing_requested() {
        return Ok(MigrationOutcome {
            skipped_reason: Some("migration_not_requested".to_string()),
            ..Default::default()
        });
    }

    let _guard = lock_operation();
    let codex_dir = get_codex_config_dir();
    let codex_dir_key = canonical_dir_string(&codex_dir);

    let config_text = read_codex_config_text().unwrap_or_default();
    if !config_routes_to_unified_bucket(&config_text) {
        return Ok(MigrationOutcome {
            skipped_reason: Some("live_not_unified".to_string()),
            ..Default::default()
        });
    }
    match crate::codex_state_db::count_threads_with_model_provider(
        &codex_dir,
        &config_text,
        OFFICIAL_PROVIDER_ID,
    ) {
        Some(0) => {
            return Ok(MigrationOutcome {
                skipped_reason: Some("nothing_to_migrate".to_string()),
                ..Default::default()
            });
        }
        Some(_) => {}
        None if crate::settings::is_codex_official_history_unify_migrated_for_dir(
            &codex_dir_key,
        ) =>
        {
            return Ok(MigrationOutcome {
                skipped_reason: Some("already_migrated".to_string()),
                ..Default::default()
            });
        }
        None => {}
    }

    let source_ids: BTreeSet<String> = std::iter::once(OFFICIAL_PROVIDER_ID.to_string()).collect();
    let backup_root = migration_backup_root(MIGRATION_NAME);
    let migrated_jsonl_files = migrate_jsonl_files(&codex_dir, &source_ids, &backup_root)?;
    let migrated_state_rows =
        migrate_state_dbs(&codex_dir, &config_text, &source_ids, &backup_root)?;
    write_generation_meta(&backup_root, &codex_dir_key)?;

    let outcome = MigrationOutcome {
        migrated_jsonl_files,
        migrated_state_rows,
        skipped_reason: None,
    };
    let marker_written = crate::settings::mark_codex_official_history_unify_migrated_if_enabled(
        CodexOfficialHistoryUnifyMigration {
            completed_at: Utc::now().to_rfc3339(),
            target_provider_id: CC_SWITCH_CODEX_MODEL_PROVIDER_ID.to_string(),
            migrated_jsonl_files,
            migrated_state_rows,
            codex_config_dir: Some(codex_dir_key),
        },
    )?;
    if !marker_written {
        return Ok(MigrationOutcome {
            skipped_reason: Some("toggle_disabled_during_migration".to_string()),
            ..outcome
        });
    }
    Ok(outcome)
}

/// 一次 Codex 切换让新会话换了组（openai ↔ custom），而统一会话开关关着。
/// Codex 0.168 起续聊用线程自己记的 provider id（0.167 是直接只读），所以原来那组的
/// 旧会话不会跟着换到新供应商，前端在「切换成功」提示里带一句。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexHistorySplitHint {
    /// 切换前新会话记的 provider id
    pub previous_bucket: String,
    /// 切换后新会话记的 provider id
    pub current_bucket: String,
    /// state DB 里记在切换前那组的线程数（这些不会跟着切换）
    pub locked_threads: usize,
}

/// live config.toml 下新会话会记的 provider id：顶层 `model_provider`，缺省是内建 "openai"。
/// 配置读不到或解析失败时为 None。
pub fn codex_live_history_bucket() -> Option<String> {
    let text = read_codex_config_text().ok()?;
    codex_config_text_history_bucket(&text)
}

fn codex_config_text_history_bucket(config_text: &str) -> Option<String> {
    let doc = config_text.parse::<DocumentMut>().ok()?;
    let id = doc
        .get("model_provider")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or(OFFICIAL_PROVIDER_ID);
    Some(id.to_string())
}

/// 切换完成后判断要不要提示：开关关着、新会话从 openai 换到 custom（或反过来），并且
/// 原来那组确实有线程。只看 CC Switch 自己会写的这两组。
pub fn codex_history_split_hint(previous_bucket: Option<&str>) -> Option<CodexHistorySplitHint> {
    if crate::settings::unify_codex_session_history() {
        return None;
    }
    let config_text = read_codex_config_text().ok()?;
    codex_history_split_hint_for(previous_bucket?, &config_text, |bucket| {
        crate::codex_state_db::count_threads_with_model_provider(
            &get_codex_config_dir(),
            &config_text,
            bucket,
        )
    })
}

fn codex_history_split_hint_for(
    previous_bucket: &str,
    config_text: &str,
    count_threads: impl FnOnce(&str) -> Option<usize>,
) -> Option<CodexHistorySplitHint> {
    let is_managed = |bucket: &str| {
        bucket == OFFICIAL_PROVIDER_ID || bucket == CC_SWITCH_CODEX_MODEL_PROVIDER_ID
    };
    let current_bucket = codex_config_text_history_bucket(config_text)?;
    if previous_bucket == current_bucket
        || !is_managed(previous_bucket)
        || !is_managed(&current_bucket)
    {
        return None;
    }
    let locked_threads = count_threads(previous_bucket)?;
    (locked_threads > 0).then(|| CodexHistorySplitHint {
        previous_bucket: previous_bucket.to_string(),
        current_bucket,
        locked_threads,
    })
}

pub fn has_codex_official_history_backup() -> bool {
    has_backup_for_dir(
        &backup_parent(),
        &canonical_dir_string(&get_codex_config_dir()),
    )
}

pub fn restore_codex_official_history() -> Result<RestoreOutcome, AppError> {
    let _guard = lock_operation();
    if crate::settings::unify_codex_session_history() {
        return Ok(RestoreOutcome {
            skipped_reason: Some("unify_toggle_on".to_string()),
            ..Default::default()
        });
    }
    let codex_dir = get_codex_config_dir();
    let config_text = read_codex_config_text().unwrap_or_default();
    restore_history_inner(
        &codex_dir,
        &backup_parent(),
        &migration_backup_root(RESTORE_BACKUP_NAME),
        &config_text,
    )
}

fn config_routes_to_unified_bucket(config_text: &str) -> bool {
    config_text
        .parse::<DocumentMut>()
        .ok()
        .and_then(|doc| {
            doc.get("model_provider")
                .and_then(|item| item.as_str())
                .map(|id| id.trim() == CC_SWITCH_CODEX_MODEL_PROVIDER_ID)
        })
        .unwrap_or(false)
}

fn canonical_dir_string(dir: &Path) -> String {
    fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .to_string()
}

fn migration_backup_root(name: &str) -> PathBuf {
    get_app_config_dir()
        .join("backups")
        .join(name)
        .join(Local::now().format("%Y%m%d_%H%M%S").to_string())
}

fn backup_parent() -> PathBuf {
    get_app_config_dir().join("backups").join(MIGRATION_NAME)
}

fn write_generation_meta(root: &Path, codex_dir_key: &str) -> Result<(), AppError> {
    if !root.exists() {
        return Ok(());
    }
    let bytes = serde_json::to_vec_pretty(&serde_json::json!({
        "codexConfigDir": codex_dir_key,
    }))
    .map_err(|source| AppError::JsonSerialize { source })?;
    atomic_write(&root.join("meta.json"), &bytes)
}

fn has_backup_for_dir(parent: &Path, codex_dir_key: &str) -> bool {
    let Ok(entries) = fs::read_dir(parent) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let generation = entry.path();
        generation.is_dir() && generation_matches_dir(&generation, codex_dir_key)
    })
}

fn restore_history_inner(
    codex_dir: &Path,
    ledger_parent: &Path,
    restore_backup_root: &Path,
    config_text: &str,
) -> Result<RestoreOutcome, AppError> {
    let (session_ids, thread_ids) =
        collect_official_ledger(ledger_parent, &canonical_dir_string(codex_dir))?;
    if session_ids.is_empty() && thread_ids.is_empty() {
        return Ok(RestoreOutcome {
            skipped_reason: Some("no_backup_ledger".to_string()),
            ..Default::default()
        });
    }

    let mut files = Vec::new();
    collect_files(&codex_dir.join("sessions"), "jsonl", &mut files, 0, 8);
    collect_files(
        &codex_dir.join("archived_sessions"),
        "jsonl",
        &mut files,
        0,
        4,
    );
    let mut restored_jsonl_files = 0;
    for path in files {
        if rewrite_session_file(&path, codex_dir, restore_backup_root, |line| {
            rewrite_session_meta_for_restore(line, &session_ids)
        })? {
            restored_jsonl_files += 1;
        }
    }

    let mut restored_state_rows = 0;
    for path in state_db_paths(codex_dir, config_text) {
        restored_state_rows +=
            restore_state_db(&path, codex_dir, &thread_ids, restore_backup_root)?;
    }
    if restored_jsonl_files == 0 && restored_state_rows == 0 {
        return Ok(RestoreOutcome {
            skipped_reason: Some("nothing_to_restore".to_string()),
            ..Default::default()
        });
    }
    Ok(RestoreOutcome {
        restored_jsonl_files,
        restored_state_rows,
        skipped_reason: None,
    })
}

fn collect_official_ledger(
    parent: &Path,
    codex_dir_key: &str,
) -> Result<(HashSet<String>, BTreeSet<String>), AppError> {
    let mut session_ids = HashSet::new();
    let mut thread_ids = BTreeSet::new();
    let Ok(entries) = fs::read_dir(parent) else {
        return Ok((session_ids, thread_ids));
    };
    for entry in entries.flatten() {
        let generation = entry.path();
        if !generation.is_dir() || !generation_matches_dir(&generation, codex_dir_key) {
            continue;
        }
        let mut jsonl_files = Vec::new();
        collect_files(&generation.join("jsonl"), "jsonl", &mut jsonl_files, 0, 10);
        for path in jsonl_files {
            collect_official_session_ids(&path, &mut session_ids);
        }
        let mut db_files = Vec::new();
        collect_files(&generation.join("state"), "sqlite", &mut db_files, 0, 4);
        for path in db_files {
            collect_official_thread_ids(&path, &mut thread_ids);
        }
    }
    Ok((session_ids, thread_ids))
}

fn generation_matches_dir(generation: &Path, codex_dir_key: &str) -> bool {
    let Ok(text) = fs::read_to_string(generation.join("meta.json")) else {
        return true;
    };
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|value| {
            value
                .get("codexConfigDir")
                .and_then(Value::as_str)
                .map(|dir| dir == codex_dir_key)
        })
        .unwrap_or(true)
}

fn collect_official_session_ids(path: &Path, ids: &mut HashSet<String>) {
    let Ok(content) = codex_rollout_file::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if value.get("type").and_then(Value::as_str) != Some("session_meta") {
            continue;
        }
        let Some(payload) = value.get("payload") else {
            continue;
        };
        if payload.get("model_provider").and_then(Value::as_str) == Some(OFFICIAL_PROVIDER_ID) {
            if let Some(id) = payload.get("id").and_then(Value::as_str) {
                ids.insert(id.to_string());
            }
        }
    }
}

fn collect_official_thread_ids(path: &Path, ids: &mut BTreeSet<String>) {
    let Ok(conn) = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return;
    };
    if !Database::table_exists(&conn, "threads").unwrap_or(false)
        || !Database::has_column(&conn, "threads", "model_provider").unwrap_or(false)
    {
        return;
    }
    let Ok(mut statement) = conn.prepare("SELECT id FROM threads WHERE model_provider = ?1") else {
        return;
    };
    let Ok(rows) = statement.query_map([OFFICIAL_PROVIDER_ID], |row| row.get::<_, String>(0))
    else {
        return;
    };
    ids.extend(rows.flatten());
}

/// 按扩展名收集文件；`"jsonl"` 同时收 Codex 压缩过的 rollout（`*.jsonl.zst`）。
fn collect_files(dir: &Path, extension: &str, files: &mut Vec<PathBuf>, depth: u8, max_depth: u8) {
    if depth > max_depth || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, extension, files, depth + 1, max_depth);
        } else if if extension == "jsonl" {
            codex_rollout_file::is_rollout_file(&path)
        } else {
            path.extension().and_then(|value| value.to_str()) == Some(extension)
        } {
            files.push(path);
        }
    }
}

fn migrate_provider_templates_to_custom(
    db: &Database,
    backup_root: &Path,
) -> Result<ProviderTemplateMigrationOutcome, AppError> {
    let providers = db.get_all_providers(&AppType::Codex)?;
    let mut migrated_provider_ids = Vec::new();

    for (_, provider) in providers {
        if is_official_codex_provider(&provider) {
            continue;
        }
        let Some(config_text) = provider
            .settings_config
            .get("config")
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(migrated_config) = migrate_provider_config_template_to_custom(config_text)? else {
            continue;
        };

        let mut settings = provider.settings_config.clone();
        let Some(settings_object) = settings.as_object_mut() else {
            log::warn!(
                "跳过 Codex Provider 模板迁移，settingsConfig 不是对象: {}",
                provider.id
            );
            continue;
        };
        backup_provider_settings_config(&provider.id, &provider.settings_config, backup_root)?;
        settings_object.insert("config".to_string(), Value::String(migrated_config));
        db.update_provider_settings_config(&AppType::Codex, &provider.id, &settings)?;
        migrated_provider_ids.push(provider.id);
    }

    Ok(ProviderTemplateMigrationOutcome {
        migrated_provider_ids,
        skipped_reason: None,
    })
}

fn collect_history_model_provider_ids(
    codex_dir: &Path,
    config_text: &str,
) -> Result<BTreeSet<String>, AppError> {
    let mut ids = BTreeSet::new();
    let mut files = Vec::new();
    collect_files(&codex_dir.join("sessions"), "jsonl", &mut files, 0, 8);
    collect_files(
        &codex_dir.join("archived_sessions"),
        "jsonl",
        &mut files,
        0,
        4,
    );
    for path in files {
        // 压缩的 rollout 只解压开头几行
        let Ok(reader) = codex_rollout_file::open_reader(&path) else {
            log::debug!("读取 Codex 历史桶失败，跳过 {}", path.display());
            continue;
        };
        for line in reader.lines().take(20).flatten() {
            if !line.contains("\"session_meta\"") || !line.contains("\"model_provider\"") {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value.get("type").and_then(Value::as_str) != Some("session_meta") {
                continue;
            }
            if let Some(provider_id) = value
                .get("payload")
                .and_then(|payload| payload.get("model_provider"))
                .and_then(Value::as_str)
            {
                insert_history_source_provider_id(&mut ids, provider_id);
            }
            break;
        }
    }

    for path in state_db_paths(codex_dir, config_text) {
        if !path.exists() {
            continue;
        }
        let conn = open_state_db(&path)?;
        if !has_provider_column(&conn)? {
            continue;
        }
        let mut statement = conn
            .prepare("SELECT DISTINCT model_provider FROM threads")
            .map_err(|error| {
                AppError::Database(format!("读取 Codex state DB 历史桶失败: {error}"))
            })?;
        let rows = statement
            .query_map([], |row| row.get::<_, Option<String>>(0))
            .map_err(|error| {
                AppError::Database(format!("查询 Codex state DB 历史桶失败: {error}"))
            })?;
        for provider_id in rows.flatten().flatten() {
            insert_history_source_provider_id(&mut ids, &provider_id);
        }
    }
    Ok(ids)
}

fn is_official_codex_provider(provider: &crate::provider::Provider) -> bool {
    provider.has_official_category()
        || provider.id == CODEX_OFFICIAL_PROVIDER_ID
        || provider.is_codex_oauth()
}

/// 只收 CC Switch 自己用过的 id：用户自己起的 id 原样写进 config.toml，会话搬走了就续不上。
fn insert_history_source_provider_id(ids: &mut BTreeSet<String>, provider_id: &str) {
    let provider_id = provider_id.trim();
    if !is_cc_switch_route_id(provider_id)
        || provider_id.eq_ignore_ascii_case(CC_SWITCH_CODEX_MODEL_PROVIDER_ID)
        || provider_id.eq_ignore_ascii_case(CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID)
    {
        return;
    }
    ids.insert(provider_id.to_string());
}

fn trusted_legacy_provider_ids_from_document(document: &DocumentMut) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    insert_trusted_config_provider_id(&mut ids, document, document.get("model_provider"));
    if let Some(profiles) = document
        .get("profiles")
        .and_then(|item| item.as_table_like())
    {
        for (_, profile) in profiles.iter() {
            if let Some(profile) = profile.as_table_like() {
                insert_trusted_config_provider_id(
                    &mut ids,
                    document,
                    profile.get("model_provider"),
                );
            }
        }
    }
    ids
}

fn insert_trusted_config_provider_id(
    ids: &mut BTreeSet<String>,
    document: &DocumentMut,
    item: Option<&toml_edit::Item>,
) {
    let Some(provider_id) = item.and_then(|item| item.as_str()).map(str::trim) else {
        return;
    };
    if is_cc_switch_route_id(provider_id)
        && provider_id != CC_SWITCH_CODEX_MODEL_PROVIDER_ID
        && config_defines_provider(document, provider_id)
    {
        ids.insert(provider_id.to_string());
    }
}

fn config_defines_provider(document: &DocumentMut, provider_id: &str) -> bool {
    document
        .get("model_providers")
        .and_then(|item| item.as_table())
        .and_then(|table| table.get(provider_id))
        .and_then(|item| item.as_table())
        .is_some()
}

fn migrate_provider_config_template_to_custom(
    config_text: &str,
) -> Result<Option<String>, AppError> {
    if config_text.trim().is_empty() {
        return Ok(None);
    }
    let mut document = config_text
        .parse::<DocumentMut>()
        .map_err(|error| AppError::Message(format!("Invalid Codex config.toml: {error}")))?;
    let source_provider_ids = trusted_legacy_provider_ids_from_document(&document);
    if source_provider_ids.is_empty() {
        return Ok(None);
    }

    let active_provider_id = document
        .get("model_provider")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|provider_id| !provider_id.is_empty())
        .map(str::to_string);
    let custom_exists = config_defines_provider(&document, CC_SWITCH_CODEX_MODEL_PROVIDER_ID);
    let source_to_move = active_provider_id
        .as_deref()
        .filter(|provider_id| source_provider_ids.contains(*provider_id))
        .map(str::to_string)
        .or_else(|| {
            if custom_exists {
                None
            } else {
                source_provider_ids.iter().next().cloned()
            }
        });

    let mut changed = false;
    if let Some(source_provider_id) = source_to_move {
        let Some(model_providers) = document
            .get_mut("model_providers")
            .and_then(|item| item.as_table_mut())
        else {
            return Ok(None);
        };
        let Some(provider_table) = model_providers.remove(&source_provider_id) else {
            return Ok(None);
        };
        model_providers[CC_SWITCH_CODEX_MODEL_PROVIDER_ID] = provider_table;
        changed = true;
    }
    if active_provider_id
        .as_deref()
        .is_some_and(|provider_id| source_provider_ids.contains(provider_id))
    {
        document["model_provider"] = toml_edit::value(CC_SWITCH_CODEX_MODEL_PROVIDER_ID);
        changed = true;
    }
    for source_provider_id in source_provider_ids {
        if rewrite_legacy_profile_refs(&mut document, &source_provider_id) {
            changed = true;
        }
    }

    Ok(changed.then(|| document.to_string()))
}

fn rewrite_legacy_profile_refs(document: &mut DocumentMut, source_provider_id: &str) -> bool {
    let Some(profiles) = document
        .get_mut("profiles")
        .and_then(|item| item.as_table_like_mut())
    else {
        return false;
    };
    let profile_keys = profiles
        .iter()
        .map(|(key, _)| key.to_string())
        .collect::<Vec<_>>();
    let mut changed = false;
    for profile_key in profile_keys {
        let Some(profile) = profiles
            .get_mut(&profile_key)
            .and_then(|item| item.as_table_like_mut())
        else {
            continue;
        };
        if profile.get("model_provider").and_then(|item| item.as_str()) == Some(source_provider_id)
        {
            profile.insert(
                "model_provider",
                toml_edit::value(CC_SWITCH_CODEX_MODEL_PROVIDER_ID),
            );
            changed = true;
        }
    }
    changed
}

fn migrate_jsonl_files(
    codex_dir: &Path,
    source_ids: &BTreeSet<String>,
    backup_root: &Path,
) -> Result<usize, AppError> {
    migrate_jsonl_files_to(
        codex_dir,
        source_ids,
        CC_SWITCH_CODEX_MODEL_PROVIDER_ID,
        backup_root,
    )
}

fn migrate_jsonl_files_to(
    codex_dir: &Path,
    source_ids: &BTreeSet<String>,
    target_provider: &str,
    backup_root: &Path,
) -> Result<usize, AppError> {
    let mut files = Vec::new();
    collect_files(&codex_dir.join("sessions"), "jsonl", &mut files, 0, 8);
    collect_files(
        &codex_dir.join("archived_sessions"),
        "jsonl",
        &mut files,
        0,
        4,
    );
    let source_ids: HashSet<String> = source_ids.iter().cloned().collect();
    let mut migrated = 0;
    for path in files {
        if rewrite_session_file(&path, codex_dir, backup_root, |line| {
            rewrite_session_meta_for_migration(line, &source_ids, target_provider)
        })? {
            migrated += 1;
        }
    }
    Ok(migrated)
}

fn rewrite_session_file(
    path: &Path,
    codex_dir: &Path,
    backup_root: &Path,
    rewrite_line: impl Fn(&str) -> Option<String>,
) -> Result<bool, AppError> {
    let metadata = fs::metadata(path).map_err(|error| AppError::io(path, error))?;
    let modified = metadata.modified().ok();
    let len = metadata.len();
    // Codex 压缩过的 rollout（`.jsonl.zst`）解压后改写、再压回原形态
    let content =
        codex_rollout_file::read_to_string(path).map_err(|error| AppError::io(path, error))?;
    let mut output = String::with_capacity(content.len());
    let mut changed = false;
    // 每处改动都能原地写时的补丁；有一处不行（或是压缩文件）就为 None，整份替换。
    let mut patches = (!codex_rollout_file::is_compressed(path)).then(Vec::new);
    let mut offset = 0;
    for segment in content.split_inclusive('\n') {
        let (line, newline) = segment
            .strip_suffix('\n')
            .map(|line| (line, "\n"))
            .unwrap_or((segment, ""));
        if let Some(next) = rewrite_line(line) {
            patches = patches.and_then(|mut patches| {
                let mut patch = session_meta_provider_patch(line, &next)?;
                patch.offset += offset;
                patches.push(patch);
                Some(patches)
            });
            output.push_str(&next);
            changed = true;
        } else {
            output.push_str(line);
        }
        output.push_str(newline);
        offset += segment.len();
    }
    if !changed {
        return Ok(false);
    }

    // Codex 打开着的会话一直握着 rollout 的追加句柄，两轮之间闲着时长度和 mtime 都不变。
    // 整份替换会让它继续写进已脱链的旧文件，之后的对话全部丢失（上游 #10941），所以优先
    // 原地改：文件还是同一个，正在追加也不受影响。
    backup_file(path, codex_dir, backup_root.join("jsonl"))?;
    if let Some(patches) = patches {
        if codex_rollout_file::patch_in_place(path, &patches)? {
            return Ok(true);
        }
    }

    ensure_file_unchanged(path, modified, len)?;
    codex_rollout_file::write_rollout(path, output.as_bytes())?;
    Ok(true)
}

/// 把 `line` 改成与 `next_line` 等价所需的原地补丁：只换 `model_provider` 的值，
/// 新值较短时在引号后补空格（JSON 允许），长度不变。新值放不下时返回 `None`。
fn session_meta_provider_patch(
    line: &str,
    next_line: &str,
) -> Option<codex_rollout_file::InPlacePatch> {
    const KEY: &str = "\"model_provider\"";
    let provider = |value: &Value| {
        value
            .pointer("/payload/model_provider")
            .map(Value::to_string)
    };
    let current = provider(&serde_json::from_str(line).ok()?)?;
    let next_value: Value = serde_json::from_str(next_line).ok()?;
    let next = provider(&next_value)?;
    let padding = current.len().checked_sub(next.len())?;
    let replacement = format!("{next}{}", " ".repeat(padding));

    line.match_indices(KEY).find_map(|(key_start, _)| {
        let after_key = line[key_start + KEY.len()..].trim_start();
        let value = after_key.strip_prefix(':')?.trim_start();
        if !value.starts_with(&current) {
            return None;
        }
        let offset = line.len() - value.len();
        let mut patched = line.to_string();
        patched.replace_range(offset..offset + current.len(), &replacement);
        // 同名键可能出现在别处：只认改完与目标内容一致的那一处
        (serde_json::from_str::<Value>(&patched).ok()? == next_value).then(|| {
            codex_rollout_file::InPlacePatch {
                offset,
                current: current.clone(),
                replacement: replacement.clone(),
            }
        })
    })
}

fn ensure_file_unchanged(
    path: &Path,
    modified: Option<SystemTime>,
    len: u64,
) -> Result<(), AppError> {
    let current = fs::metadata(path).map_err(|error| AppError::io(path, error))?;
    if current.modified().ok() != modified || current.len() != len {
        return Err(AppError::Message(format!(
            "Codex 会话文件在迁移期间发生变化: {}",
            path.display()
        )));
    }
    Ok(())
}

fn rewrite_session_meta_for_migration(
    line: &str,
    source_ids: &HashSet<String>,
    target_provider: &str,
) -> Option<String> {
    rewrite_session_meta(
        line,
        |provider, _| source_ids.contains(provider),
        target_provider,
    )
}

fn rewrite_session_meta_for_restore(
    line: &str,
    official_session_ids: &HashSet<String>,
) -> Option<String> {
    rewrite_session_meta(
        line,
        |provider, id| {
            provider == CC_SWITCH_CODEX_MODEL_PROVIDER_ID && official_session_ids.contains(id)
        },
        OFFICIAL_PROVIDER_ID,
    )
}

fn rewrite_session_meta(
    line: &str,
    matches: impl Fn(&str, &str) -> bool,
    target_provider: &str,
) -> Option<String> {
    if !line.contains("\"session_meta\"") || !line.contains("\"model_provider\"") {
        return None;
    }
    let mut value: Value = serde_json::from_str(line).ok()?;
    if value.get("type").and_then(Value::as_str) != Some("session_meta") {
        return None;
    }
    let payload = value.get_mut("payload")?.as_object_mut()?;
    let provider = payload.get("model_provider")?.as_str()?;
    let id = payload.get("id")?.as_str()?;
    if !matches(provider, id) {
        return None;
    }
    payload.insert(
        "model_provider".to_string(),
        Value::String(target_provider.to_string()),
    );
    serde_json::to_string(&value).ok()
}

fn migrate_state_dbs(
    codex_dir: &Path,
    config_text: &str,
    source_ids: &BTreeSet<String>,
    backup_root: &Path,
) -> Result<usize, AppError> {
    migrate_state_dbs_to(
        codex_dir,
        config_text,
        source_ids,
        CC_SWITCH_CODEX_MODEL_PROVIDER_ID,
        backup_root,
    )
}

fn migrate_state_dbs_to(
    codex_dir: &Path,
    config_text: &str,
    source_ids: &BTreeSet<String>,
    target_provider: &str,
    backup_root: &Path,
) -> Result<usize, AppError> {
    let mut migrated = 0;
    for path in state_db_paths(codex_dir, config_text) {
        migrated +=
            migrate_state_db_to(&path, codex_dir, source_ids, target_provider, backup_root)?;
    }
    Ok(migrated)
}

#[cfg(test)]
fn migrate_state_db(
    path: &Path,
    codex_dir: &Path,
    source_ids: &BTreeSet<String>,
    backup_root: &Path,
) -> Result<usize, AppError> {
    migrate_state_db_to(
        path,
        codex_dir,
        source_ids,
        CC_SWITCH_CODEX_MODEL_PROVIDER_ID,
        backup_root,
    )
}

fn migrate_state_db_to(
    path: &Path,
    codex_dir: &Path,
    source_ids: &BTreeSet<String>,
    target_provider: &str,
    backup_root: &Path,
) -> Result<usize, AppError> {
    if !path.exists() || source_ids.is_empty() {
        return Ok(0);
    }
    let mut conn = open_state_db(path)?;
    if !has_provider_column(&conn)? {
        return Ok(0);
    }
    let placeholders = placeholders(source_ids.len());
    let count_sql =
        format!("SELECT COUNT(*) FROM threads WHERE model_provider IN ({placeholders})");
    let count: i64 = conn
        .query_row(&count_sql, params_from_iter(source_ids.iter()), |row| {
            row.get(0)
        })
        .map_err(|error| {
            AppError::Database(format!("统计 Codex state DB 待迁移行失败: {error}"))
        })?;
    if count == 0 {
        return Ok(0);
    }
    backup_state_db(path, codex_dir, backup_root, &conn)?;
    let update_sql =
        format!("UPDATE threads SET model_provider = ? WHERE model_provider IN ({placeholders})");
    let mut values = Vec::with_capacity(source_ids.len() + 1);
    values.push(target_provider.to_string());
    values.extend(source_ids.iter().cloned());
    let transaction = conn.transaction()?;
    let changed = transaction.execute(&update_sql, params_from_iter(values.iter()))?;
    transaction.commit()?;
    Ok(changed)
}

fn restore_state_db(
    path: &Path,
    codex_dir: &Path,
    thread_ids: &BTreeSet<String>,
    backup_root: &Path,
) -> Result<usize, AppError> {
    if !path.exists() || thread_ids.is_empty() {
        return Ok(0);
    }
    let mut conn = open_state_db(path)?;
    if !has_provider_column(&conn)? {
        return Ok(0);
    }
    let ids: Vec<&String> = thread_ids.iter().collect();
    let mut count = 0_i64;
    for chunk in ids.chunks(STATE_DB_ID_CHUNK) {
        let placeholders = placeholders(chunk.len());
        let sql = format!(
            "SELECT COUNT(*) FROM threads WHERE model_provider = ? AND id IN ({placeholders})"
        );
        let mut values = vec![CC_SWITCH_CODEX_MODEL_PROVIDER_ID.to_string()];
        values.extend(chunk.iter().map(|id| (*id).clone()));
        let chunk_count: i64 =
            conn.query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))?;
        count += chunk_count;
    }
    if count == 0 {
        return Ok(0);
    }
    backup_state_db(path, codex_dir, backup_root, &conn)?;
    let transaction = conn.transaction()?;
    let mut changed = 0;
    for chunk in ids.chunks(STATE_DB_ID_CHUNK) {
        let placeholders = placeholders(chunk.len());
        let sql = format!(
            "UPDATE threads SET model_provider = ? WHERE model_provider = ? AND id IN ({placeholders})"
        );
        let mut values = vec![
            OFFICIAL_PROVIDER_ID.to_string(),
            CC_SWITCH_CODEX_MODEL_PROVIDER_ID.to_string(),
        ];
        values.extend(chunk.iter().map(|id| (*id).clone()));
        changed += transaction.execute(&sql, params_from_iter(values.iter()))?;
    }
    transaction.commit()?;
    Ok(changed)
}

fn open_state_db(path: &Path) -> Result<Connection, AppError> {
    let conn = Connection::open(path)
        .map_err(|error| AppError::Database(format!("打开 Codex state DB 失败: {error}")))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| AppError::Database(format!("设置 Codex state DB 超时失败: {error}")))?;
    Ok(conn)
}

fn has_provider_column(conn: &Connection) -> Result<bool, AppError> {
    Ok(Database::table_exists(conn, "threads")?
        && Database::has_column(conn, "threads", "model_provider")?)
}

fn state_db_paths(codex_dir: &Path, config_text: &str) -> Vec<PathBuf> {
    let mut paths = vec![codex_dir.join(STATE_DB_FILENAME)];
    // Codex Desktop 没写 sqlite_home 时也会把状态库放在 `<CODEX_HOME>/sqlite/` 下（上游 #4289），
    // 只认根目录那份时迁不到真正在用的库；显式配置的库放最后（同 codex_state_db_paths）。
    let sqlite_subdir = codex_dir.join("sqlite").join(STATE_DB_FILENAME);
    if !paths.contains(&sqlite_subdir) {
        paths.push(sqlite_subdir);
    }
    let sqlite_home = sqlite_home_from_config(config_text).or_else(sqlite_home_from_env);
    if let Some(home) = sqlite_home {
        let path = home.join(STATE_DB_FILENAME);
        paths.retain(|existing| existing != &path);
        paths.push(path);
    }
    // Windows 经 9P 访问 WSL 里的库拿不到字节范围锁，每次打开都会等满忙等超时再失败：
    // 跳过这类库（迁移按零行计、照常写完成标记），见 codex_state_db_is_lockable。
    paths.retain(|path| crate::codex_state_db::codex_state_db_is_lockable(path));
    paths
}

fn sqlite_home_from_config(config_text: &str) -> Option<PathBuf> {
    let doc = config_text.parse::<DocumentMut>().ok()?;
    resolve_sqlite_home(doc.get("sqlite_home")?.as_str()?)
}

fn sqlite_home_from_env() -> Option<PathBuf> {
    resolve_sqlite_home(&std::env::var("CODEX_SQLITE_HOME").ok()?)
}

fn resolve_sqlite_home(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw == "~" {
        return Some(get_home_dir());
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return Some(get_home_dir().join(rest));
    }
    Some(PathBuf::from(raw))
}

fn placeholders(count: usize) -> String {
    std::iter::repeat("?")
        .take(count)
        .collect::<Vec<_>>()
        .join(", ")
}

fn backup_state_db(
    path: &Path,
    codex_dir: &Path,
    backup_root: &Path,
    source: &Connection,
) -> Result<(), AppError> {
    let target = backup_root
        .join("state")
        .join(relative_backup_path(path, codex_dir));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| AppError::io(parent, error))?;
    }
    let mut target_conn = Connection::open(&target)
        .map_err(|error| AppError::Database(format!("创建 Codex state DB 备份失败: {error}")))?;
    let backup = Backup::new(source, &mut target_conn)?;
    // 一步拷完（rusqlite 不收 -1，用 c_int::MAX 等价）：Codex 的 state DB 是 WAL 库，
    // 备份只占一个读快照，不挡 Codex 写；原先每步 5 页、歇 25ms，42MB 的库要拷一分半，
    // 迁入 / 还原都得干等。碰上锁（Busy/Locked）时 run_to_completion 会歇一下再试。
    backup.run_to_completion(std::ffi::c_int::MAX, Duration::from_millis(50), None)?;
    Ok(())
}

fn backup_file(source: &Path, root: &Path, backup_namespace: PathBuf) -> Result<(), AppError> {
    let target = backup_namespace.join(relative_backup_path(source, root));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| AppError::io(parent, error))?;
    }
    fs::copy(source, &target).map_err(|error| AppError::IoContext {
        context: format!(
            "复制 Codex 迁移备份失败 ({} -> {})",
            source.display(),
            target.display()
        ),
        source: error,
    })?;
    Ok(())
}

fn backup_provider_settings_config(
    provider_id: &str,
    settings_config: &Value,
    backup_root: &Path,
) -> Result<(), AppError> {
    let target = backup_root
        .join("providers")
        .join(provider_settings_backup_filename(provider_id));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| AppError::io(parent, error))?;
    }
    let payload = serde_json::json!({
        "providerId": provider_id,
        "settingsConfig": settings_config,
    });
    let bytes =
        serde_json::to_vec_pretty(&payload).map_err(|source| AppError::JsonSerialize { source })?;
    atomic_write(&target, &bytes)
}

fn provider_settings_backup_filename(provider_id: &str) -> String {
    let safe_id = provider_id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    let safe_id = if safe_id.is_empty() {
        "provider"
    } else {
        &safe_id
    };
    let mut hasher = DefaultHasher::new();
    provider_id.hash(&mut hasher);
    format!("{:016x}-{safe_id}.settings_config.json", hasher.finish())
}

fn relative_backup_path(path: &Path, root: &Path) -> PathBuf {
    if let Ok(relative) = path.strip_prefix(root) {
        return relative.to_path_buf();
    }
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    PathBuf::from("external").join(format!("{:016x}-{file_name}", hasher.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{EnvVars, TestHome};
    use serial_test::serial;
    use tempfile::tempdir;

    #[test]
    fn jsonl_migration_and_ledger_restore_round_trip() {
        let temp = tempdir().unwrap();
        let codex_dir = temp.path().join("codex");
        let session_dir = codex_dir.join("sessions/2026/07/30");
        fs::create_dir_all(&session_dir).unwrap();
        let session = session_dir.join("rollout.jsonl");
        fs::write(
            &session,
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"official-1\",\"model_provider\":\"openai\"}}\n{\"type\":\"message\"}\n",
        )
        .unwrap();
        let ledger_parent = temp.path().join("ledger");
        let generation = ledger_parent.join("generation");
        let sources = std::iter::once(OFFICIAL_PROVIDER_ID.to_string()).collect();

        assert_eq!(
            migrate_jsonl_files(&codex_dir, &sources, &generation).unwrap(),
            1
        );
        write_generation_meta(&generation, &canonical_dir_string(&codex_dir)).unwrap();
        assert!(fs::read_to_string(&session).unwrap().contains("custom"));

        let outcome =
            restore_history_inner(&codex_dir, &ledger_parent, &temp.path().join("restore"), "")
                .unwrap();
        assert_eq!(outcome.restored_jsonl_files, 1);
        assert!(fs::read_to_string(&session).unwrap().contains("openai"));
    }

    /// Codex 打开着的会话一直握着追加句柄：迁移和还原都不能换掉文件，否则它之后写的
    /// 内容会留在已脱链的旧文件里（上游 #10941）。
    #[test]
    fn migration_and_restore_keep_appends_from_an_open_codex_writer() {
        use std::io::Write;

        let temp = tempdir().unwrap();
        let codex_dir = temp.path().join("codex");
        let session_dir = codex_dir.join("sessions/2026/12/23");
        fs::create_dir_all(&session_dir).unwrap();
        let path = session_dir.join("rollout-open.jsonl");
        // 正文里的同名键不能被当成会话归属改掉
        let original = concat!(
            "{\"type\":\"session_meta\",\"payload\":{\"git\":{\"model_provider\":\"openai\"},",
            "\"id\":\"s1\",\"model_provider\":\"openai\"}}\n",
            "{\"type\":\"event_msg\",\"payload\":{\"text\":\"turn 1\"}}\n"
        );
        fs::write(&path, original).unwrap();
        let old_mtime = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(old_mtime))
            .unwrap();
        let mut writer = fs::File::options().append(true).open(&path).unwrap();

        let ledger = temp.path().join("ledger");
        let sources = std::iter::once(OFFICIAL_PROVIDER_ID.to_string()).collect();
        assert_eq!(
            migrate_jsonl_files(&codex_dir, &sources, &ledger.join("generation")).unwrap(),
            1
        );
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), old_mtime);
        writer.write_all(b"turn 2\n").unwrap();
        let migrated = original.replace(
            "\"id\":\"s1\",\"model_provider\":\"openai\"",
            "\"id\":\"s1\",\"model_provider\":\"custom\"",
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{migrated}turn 2\n")
        );

        let restored =
            restore_history_inner(&codex_dir, &ledger, &temp.path().join("restore"), "").unwrap();
        assert_eq!(restored.restored_jsonl_files, 1);
        writer.write_all(b"turn 3\n").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{original}turn 2\nturn 3\n")
        );
    }

    #[test]
    fn rewrites_shorter_provider_ids_in_place_and_longer_ones_by_replacing() {
        let temp = tempdir().unwrap();
        for (name, source, target, same_len) in [
            ("shorter", "cc-switch-official", "openai", true),
            ("longer", "kimi", "custom", false),
        ] {
            let path = temp.path().join(format!("{name}.jsonl"));
            let original = format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"s1\",\"model_provider\":\"{source}\",\"cwd\":\"/x\"}}}}\n"
            );
            fs::write(&path, &original).unwrap();
            let sources = HashSet::from([source.to_string()]);
            assert!(rewrite_session_file(
                &path,
                temp.path(),
                &temp.path().join("backup"),
                |line| rewrite_session_meta_for_migration(line, &sources, target),
            )
            .unwrap());

            let next = fs::read_to_string(&path).unwrap();
            assert_eq!(next.len() == original.len(), same_len, "{name}");
            let meta: Value = serde_json::from_str(next.trim_end()).unwrap();
            assert_eq!(meta["payload"]["model_provider"], target);
            assert_eq!(meta["payload"]["cwd"], "/x");
        }
    }

    /// 不可写的文件不会有 Codex 在追加，仍按整份替换迁移。
    #[cfg(unix)]
    #[test]
    fn rewrites_read_only_session_files_by_replacing() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempdir().unwrap();
        let path = temp.path().join("readonly.jsonl");
        fs::write(
            &path,
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"s1\",\"model_provider\":\"openai\"}}\n",
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let sources = HashSet::from([OFFICIAL_PROVIDER_ID.to_string()]);

        let backup = temp.path().join("backup");
        let rewritten = rewrite_session_file(&path, temp.path(), &backup, |line| {
            rewrite_session_meta_for_migration(line, &sources, CC_SWITCH_CODEX_MODEL_PROVIDER_ID)
        });
        assert!(rewritten.unwrap());
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("\"model_provider\":\"custom\""));
    }

    #[test]
    fn compressed_rollout_is_rewritten_in_place_and_stays_compressed() {
        let temp = tempdir().unwrap();
        let codex_dir = temp.path().join("codex");
        let session_dir = codex_dir.join("sessions/2026/05/20");
        fs::create_dir_all(&session_dir).unwrap();
        let session = session_dir.join("rollout-test.jsonl.zst");
        let original = concat!(
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"official-1\",\"model_provider\":\"openai\"}}
",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":\"hi\"}}
"
        );
        fs::write(
            &session,
            zstd::stream::encode_all(original.as_bytes(), 3).unwrap(),
        )
        .unwrap();
        let old_mtime = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::File::options()
            .write(true)
            .open(&session)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(old_mtime))
            .unwrap();
        let generation = temp.path().join("ledger/generation");
        let sources = std::iter::once(OFFICIAL_PROVIDER_ID.to_string()).collect();

        assert_eq!(
            migrate_jsonl_files(&codex_dir, &sources, &generation).unwrap(),
            1
        );
        // 压缩会话的最后活跃时间取 mtime，改写不能让它变成「刚刚」
        assert_eq!(
            fs::metadata(&session).unwrap().modified().unwrap(),
            old_mtime
        );
        let raw = fs::read(&session).unwrap();
        assert_eq!(&raw[..4], &[0x28, 0xB5, 0x2F, 0xFD], "still zstd");
        let next = codex_rollout_file::read_to_string(&session).unwrap();
        assert!(next.contains(CC_SWITCH_CODEX_MODEL_PROVIDER_ID));
        assert!(next.ends_with(
            "\"content\":\"hi\"}}
"
        ));
        let backup =
            fs::read(generation.join("jsonl/sessions/2026/05/20/rollout-test.jsonl.zst")).unwrap();
        assert_eq!(
            zstd::stream::decode_all(backup.as_slice()).unwrap(),
            original.as_bytes()
        );
    }

    #[test]
    fn state_db_migration_and_ledger_restore_round_trip() {
        let temp = tempdir().unwrap();
        let codex_dir = temp.path().join("codex");
        fs::create_dir_all(&codex_dir).unwrap();
        let db_path = codex_dir.join(STATE_DB_FILENAME);
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE threads (id TEXT PRIMARY KEY, model_provider TEXT NOT NULL);
             INSERT INTO threads VALUES ('official-1', 'openai');
             INSERT INTO threads VALUES ('third-party', 'ccswitch');",
        )
        .unwrap();
        drop(conn);
        let ledger_parent = temp.path().join("ledger");
        let generation = ledger_parent.join("generation");
        let sources = std::iter::once(OFFICIAL_PROVIDER_ID.to_string()).collect();

        assert_eq!(
            migrate_state_db(&db_path, &codex_dir, &sources, &generation).unwrap(),
            1
        );
        write_generation_meta(&generation, &canonical_dir_string(&codex_dir)).unwrap();
        let conn = Connection::open(&db_path).unwrap();
        assert_eq!(
            conn.query_row(
                "SELECT model_provider FROM threads WHERE id = 'official-1'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
            CC_SWITCH_CODEX_MODEL_PROVIDER_ID
        );
        drop(conn);

        let outcome =
            restore_history_inner(&codex_dir, &ledger_parent, &temp.path().join("restore"), "")
                .unwrap();
        assert_eq!(outcome.restored_state_rows, 1);
        let conn = Connection::open(&db_path).unwrap();
        assert_eq!(
            conn.query_row(
                "SELECT model_provider FROM threads WHERE id = 'official-1'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
            OFFICIAL_PROVIDER_ID
        );
        assert_eq!(
            conn.query_row(
                "SELECT model_provider FROM threads WHERE id = 'third-party'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
            "ccswitch"
        );
    }

    #[test]
    fn discovers_only_history_buckets_cc_switch_used() {
        let temp = tempdir().unwrap();
        let codex_dir = temp.path().join("codex");
        let sessions = codex_dir.join("sessions/2026/08/18");
        let archived = codex_dir.join("archived_sessions");
        fs::create_dir_all(&sessions).unwrap();
        fs::create_dir_all(&archived).unwrap();
        for (index, provider_id) in [
            "e-flowcode",
            "yunyi",
            "openai",
            "custom",
            CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID,
        ]
        .into_iter()
        .enumerate()
        {
            let directory = if index % 2 == 0 { &sessions } else { &archived };
            fs::write(
                directory.join(format!("session-{index}.jsonl")),
                format!(
                    "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"s-{index}\",\"model_provider\":\"{provider_id}\"}}}}\n"
                ),
            )
            .unwrap();
        }
        let db_path = codex_dir.join(STATE_DB_FILENAME);
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE threads (id TEXT PRIMARY KEY, model_provider TEXT);
             INSERT INTO threads VALUES ('state-custom', 'custom');
             INSERT INTO threads VALUES ('state-legacy', 'newapi');
             INSERT INTO threads VALUES ('state-manual', 'sub2api');",
        )
        .unwrap();
        drop(conn);

        let ids = collect_history_model_provider_ids(&codex_dir, "").unwrap();

        // yunyi、sub2api 是用户自己起的 id，会话留在原来的组里。
        assert_eq!(
            ids,
            ["e-flowcode", "newapi"]
                .into_iter()
                .map(str::to_string)
                .collect()
        );
    }

    #[test]
    fn normalizes_legacy_provider_template_and_profile_but_keeps_user_ids() {
        let user_config = r#"model_provider = "my-private-relay"
profile = "work"

[model_providers.my-private-relay]
name = "Private Relay"
base_url = "https://relay.example/v1"

[profiles.work]
model_provider = "my-private-relay"
"#;
        assert_eq!(
            migrate_provider_config_template_to_custom(user_config).unwrap(),
            None,
            "a user-chosen id is never rewritten"
        );

        let config = user_config.replace("my-private-relay", "aihubmix");
        let migrated = migrate_provider_config_template_to_custom(&config)
            .unwrap()
            .expect("template should migrate");
        let document = migrated.parse::<DocumentMut>().unwrap();

        assert_eq!(
            document
                .get("model_provider")
                .and_then(|item| item.as_str()),
            Some(CC_SWITCH_CODEX_MODEL_PROVIDER_ID)
        );
        assert!(document["model_providers"]
            .as_table()
            .unwrap()
            .contains_key(CC_SWITCH_CODEX_MODEL_PROVIDER_ID));
        assert_eq!(
            document["profiles"]["work"]["model_provider"].as_str(),
            Some(CC_SWITCH_CODEX_MODEL_PROVIDER_ID)
        );
    }

    #[test]
    fn restore_only_touches_session_ids_proven_by_ledger() {
        let known: HashSet<String> = ["official-1".to_string()].into_iter().collect();
        let unknown = "{\"type\":\"session_meta\",\"payload\":{\"id\":\"third-party\",\"model_provider\":\"ccswitch\"}}";
        assert!(rewrite_session_meta_for_restore(unknown, &known).is_none());
    }

    #[test]
    #[serial]
    fn state_paths_use_env_and_config_takes_precedence() {
        let temp = tempdir().unwrap();
        let codex_dir = temp.path().join("codex");
        let env_home = temp.path().join("env");
        let config_home = temp.path().join("config");
        let _guard = EnvVars::new().set("CODEX_SQLITE_HOME", &env_home);

        assert_eq!(
            state_db_paths(&codex_dir, ""),
            vec![
                codex_dir.join(STATE_DB_FILENAME),
                codex_dir.join("sqlite").join(STATE_DB_FILENAME),
                env_home.join(STATE_DB_FILENAME),
            ]
        );
        let config = format!("sqlite_home = '{}'\n", config_home.display());
        assert_eq!(
            state_db_paths(&codex_dir, &config),
            vec![
                codex_dir.join(STATE_DB_FILENAME),
                codex_dir.join("sqlite").join(STATE_DB_FILENAME),
                config_home.join(STATE_DB_FILENAME),
            ]
        );
    }

    fn session_meta_line(id: &str, provider: &str) -> String {
        format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"model_provider\":\"{provider}\"}}}}\n"
        )
    }

    fn seed_threads(db_path: &Path, rows: &[(&str, &str)]) {
        let conn = Connection::open(db_path).expect("open state db");
        conn.execute_batch(
            "CREATE TABLE threads (id TEXT PRIMARY KEY, model_provider TEXT NOT NULL);",
        )
        .expect("create threads");
        for (id, provider) in rows {
            conn.execute(
                "INSERT INTO threads (id, model_provider) VALUES (?1, ?2)",
                [id, provider],
            )
            .expect("insert thread");
        }
    }

    fn thread_provider(db_path: &Path, id: &str) -> String {
        Connection::open(db_path)
            .expect("open state db")
            .query_row(
                "SELECT model_provider FROM threads WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .expect("thread provider")
    }

    #[test]
    #[serial]
    fn migrates_legacy_official_route_sessions_to_openai_bucket() {
        if crate::config::sqlite_unsupported_in_temp_dir() {
            return;
        }
        let home = TestHome::new();
        let codex_dir = home.path().join(".codex");
        let session_dir = codex_dir.join("sessions/2026/09/01");
        fs::create_dir_all(&session_dir).expect("create session dir");
        // 休眠 custom 表保持原样：迁移不碰 config.toml。
        let config = "model = \"gpt-5.5\"\n\n[model_providers.custom]\nname = \"custom\"\nbase_url = \"http://127.0.0.1:15721/v1\"\nexperimental_bearer_token = \"PROXY_MANAGED\"\n";
        fs::write(codex_dir.join("config.toml"), config).expect("write config");

        let plain = session_dir.join("rollout-legacy.jsonl");
        fs::write(
            &plain,
            session_meta_line("s1", "cc-switch-official")
                + "{\"type\":\"response_item\",\"payload\":{\"text\":\"cc-switch-official\"}}\n",
        )
        .expect("write plain session");
        let compressed = session_dir.join("rollout-legacy-zst.jsonl.zst");
        fs::write(
            &compressed,
            zstd::stream::encode_all(session_meta_line("s2", "cc-switch-official").as_bytes(), 3)
                .expect("encode"),
        )
        .expect("write zst session");
        let third_party = session_dir.join("rollout-custom.jsonl");
        fs::write(&third_party, session_meta_line("s3", "custom")).expect("write custom session");

        let state_db = codex_dir.join(STATE_DB_FILENAME);
        seed_threads(
            &state_db,
            &[
                ("s1", "cc-switch-official"),
                ("s2", "cc-switch-official"),
                ("s3", "custom"),
                ("s4", "openai"),
            ],
        );

        let outcome = maybe_migrate_codex_legacy_official_history_to_openai_bucket()
            .expect("migrate legacy official bucket");
        assert_eq!(outcome.skipped_reason, None);
        assert_eq!(outcome.migrated_jsonl_files, 2);
        assert_eq!(outcome.migrated_state_rows, 2);

        let plain_text = fs::read_to_string(&plain).expect("read plain");
        assert!(plain_text.contains("\"model_provider\":\"openai\""));
        // 只改 session_meta，正文里出现的同名字符串不动。
        assert!(plain_text.contains(
            "{\"type\":\"response_item\",\"payload\":{\"text\":\"cc-switch-official\"}}"
        ));
        let raw = fs::read(&compressed).expect("read zst");
        assert_eq!(&raw[..4], &[0x28, 0xB5, 0x2F, 0xFD], "still zstd");
        let decoded = String::from_utf8(zstd::stream::decode_all(raw.as_slice()).expect("decode"))
            .expect("utf8");
        assert!(decoded.contains("\"model_provider\":\"openai\""));
        assert_eq!(
            fs::read_to_string(&third_party).expect("read custom"),
            session_meta_line("s3", "custom")
        );

        assert_eq!(thread_provider(&state_db, "s1"), "openai");
        assert_eq!(thread_provider(&state_db, "s2"), "openai");
        assert_eq!(thread_provider(&state_db, "s3"), "custom");
        assert_eq!(thread_provider(&state_db, "s4"), "openai");

        assert_eq!(
            fs::read_to_string(codex_dir.join("config.toml")).expect("read config"),
            config
        );
        let backups = get_app_config_dir()
            .join("backups")
            .join(THIRD_PARTY_MIGRATION_NAME);
        assert!(
            backups.is_dir(),
            "backup written under {}",
            backups.display()
        );

        let rerun = maybe_migrate_codex_legacy_official_history_to_openai_bucket().expect("rerun");
        assert_eq!(rerun.skipped_reason.as_deref(), Some("already_migrated"));
    }

    #[test]
    #[serial]
    fn skips_legacy_official_migration_while_a_profile_still_selects_it() {
        if crate::config::sqlite_unsupported_in_temp_dir() {
            return;
        }
        let home = TestHome::new();
        let codex_dir = home.path().join(".codex");
        fs::create_dir_all(&codex_dir).expect("create codex dir");
        fs::write(
            codex_dir.join("config.toml"),
            "[profiles.legacy]\nmodel_provider = \"cc-switch-official\"\n\n[model_providers.cc-switch-official]\nname = \"OpenAI\"\nrequires_openai_auth = true\n",
        )
        .expect("write config");
        let state_db = codex_dir.join(STATE_DB_FILENAME);
        seed_threads(&state_db, &[("s1", "cc-switch-official")]);

        let outcome = maybe_migrate_codex_legacy_official_history_to_openai_bucket()
            .expect("check legacy official bucket");
        assert_eq!(
            outcome.skipped_reason.as_deref(),
            Some("legacy_route_in_use")
        );
        assert_eq!(thread_provider(&state_db, "s1"), "cc-switch-official");
        // 没写完成标记：用户把 profile 改掉后下次启动照常迁移。
        assert!(
            !crate::settings::is_codex_legacy_official_history_bucket_migrated_for_dir(
                &canonical_dir_string(&codex_dir)
            )
        );
    }

    #[test]
    fn detects_provider_selected_at_top_level_or_by_a_profile() {
        let id = "cc-switch-official";
        assert!(codex_config_selects_provider(
            "model_provider = \"cc-switch-official\"\n",
            id
        ));
        assert!(codex_config_selects_provider(
            "[profiles.a]\nmodel = \"x\"\n\n[profiles.b]\nmodel_provider = \"cc-switch-official\"\n",
            id
        ));
        assert!(!codex_config_selects_provider(
            "model_provider = \"custom\"\n\n[model_providers.cc-switch-official]\nname = \"OpenAI\"\n",
            id
        ));
        assert!(!codex_config_selects_provider("not = [valid", id));
    }

    fn enable_unify_toggle(migrate_existing: bool) {
        let mut settings = crate::settings::get_settings();
        settings.unify_codex_session_history = true;
        settings.unify_codex_migrate_existing = migrate_existing.then_some(true);
        crate::settings::update_settings(settings).expect("enable unify toggle");
    }

    const UNIFIED_CONFIG: &str = "model_provider = \"custom\"\n\n[model_providers.custom]\nname = \"OpenAI\"\nrequires_openai_auth = true\nwire_api = \"responses\"\n";

    #[test]
    #[serial]
    fn unify_migration_keeps_moving_new_official_sessions_after_opt_in() {
        if crate::config::sqlite_unsupported_in_temp_dir() {
            return;
        }
        let home = TestHome::new();
        enable_unify_toggle(true);
        let codex_dir = home.path().join(".codex");
        let session_dir = codex_dir.join("sessions/2026/11/08");
        fs::create_dir_all(&session_dir).expect("create session dir");
        fs::write(codex_dir.join("config.toml"), UNIFIED_CONFIG).expect("write config");
        fs::write(
            session_dir.join("rollout-s1.jsonl"),
            session_meta_line("s1", "openai"),
        )
        .expect("write s1");
        fs::write(
            session_dir.join("rollout-s2.jsonl"),
            session_meta_line("s2", "custom"),
        )
        .expect("write s2");
        let state_db = codex_dir.join(STATE_DB_FILENAME);
        seed_threads(&state_db, &[("s1", "openai"), ("s2", "custom")]);

        let first = maybe_migrate_codex_official_history().expect("first pass");
        assert_eq!(first.skipped_reason, None);
        assert_eq!(first.migrated_jsonl_files, 1);
        assert_eq!(first.migrated_state_rows, 1);
        assert_eq!(thread_provider(&state_db, "s1"), "custom");

        // 之后又冒出一个 openai 会话（例如开关关过又开、或绕过 CC Switch 用过 Codex）：
        // 完成标记不再挡住，下一次照样迁。
        fs::write(
            session_dir.join("rollout-s3.jsonl"),
            session_meta_line("s3", "openai"),
        )
        .expect("write s3");
        Connection::open(&state_db)
            .expect("open state db")
            .execute(
                "INSERT INTO threads (id, model_provider) VALUES ('s3', 'openai')",
                [],
            )
            .expect("insert s3");
        let second = maybe_migrate_codex_official_history().expect("second pass");
        assert_eq!(second.skipped_reason, None);
        assert_eq!(second.migrated_state_rows, 1);
        assert_eq!(thread_provider(&state_db, "s3"), "custom");
        assert!(fs::read_to_string(session_dir.join("rollout-s3.jsonl"))
            .expect("read s3")
            .contains("\"model_provider\":\"custom\""));

        // 再没有 openai 线程：只查一次 state DB 就返回，不扫会话目录。
        let third = maybe_migrate_codex_official_history().expect("third pass");
        assert_eq!(third.skipped_reason.as_deref(), Some("nothing_to_migrate"));
    }

    #[test]
    #[serial]
    fn unify_migration_waits_until_live_selects_the_shared_bucket() {
        if crate::config::sqlite_unsupported_in_temp_dir() {
            return;
        }
        let home = TestHome::new();
        enable_unify_toggle(true);
        let codex_dir = home.path().join(".codex");
        fs::create_dir_all(&codex_dir).expect("create codex dir");
        fs::write(codex_dir.join("config.toml"), "model = \"gpt-5.5\"\n").expect("write config");
        let state_db = codex_dir.join(STATE_DB_FILENAME);
        seed_threads(&state_db, &[("s1", "openai")]);

        let outcome = maybe_migrate_codex_official_history().expect("check");
        assert_eq!(outcome.skipped_reason.as_deref(), Some("live_not_unified"));
        assert_eq!(thread_provider(&state_db, "s1"), "openai");
    }

    #[test]
    #[serial]
    fn unify_migration_leaves_sessions_alone_without_opt_in() {
        if crate::config::sqlite_unsupported_in_temp_dir() {
            return;
        }
        let home = TestHome::new();
        enable_unify_toggle(false);
        let codex_dir = home.path().join(".codex");
        fs::create_dir_all(&codex_dir).expect("create codex dir");
        fs::write(codex_dir.join("config.toml"), UNIFIED_CONFIG).expect("write config");
        let state_db = codex_dir.join(STATE_DB_FILENAME);
        seed_threads(&state_db, &[("s1", "openai")]);

        let outcome = maybe_migrate_codex_official_history().expect("check");
        assert_eq!(
            outcome.skipped_reason.as_deref(),
            Some("migration_not_requested")
        );
        assert_eq!(thread_provider(&state_db, "s1"), "openai");
    }

    #[test]
    fn history_bucket_defaults_to_builtin_openai() {
        assert_eq!(
            codex_config_text_history_bucket("model = \"gpt-5.5\"\n").as_deref(),
            Some("openai")
        );
        assert_eq!(
            codex_config_text_history_bucket(UNIFIED_CONFIG).as_deref(),
            Some("custom")
        );
        assert_eq!(codex_config_text_history_bucket("not = [valid"), None);
    }

    #[test]
    fn split_hint_only_when_switch_crosses_managed_buckets_with_old_threads() {
        let custom = UNIFIED_CONFIG;
        let official = "model = \"gpt-5.5\"\n";

        let hint = codex_history_split_hint_for("openai", custom, |bucket| {
            assert_eq!(bucket, "openai", "counts the bucket that just got locked");
            Some(3)
        });
        assert_eq!(
            hint,
            Some(CodexHistorySplitHint {
                previous_bucket: "openai".to_string(),
                current_bucket: "custom".to_string(),
                locked_threads: 3,
            })
        );
        assert!(codex_history_split_hint_for("custom", official, |_| Some(2)).is_some());

        // 没换组 / 换的不是 CC Switch 管的两组 / 旧组没线程 / 读不到 state DB：都不提示。
        assert_eq!(
            codex_history_split_hint_for("custom", custom, |_| Some(9)),
            None
        );
        assert_eq!(
            codex_history_split_hint_for("cc-switch-official", official, |_| Some(9)),
            None
        );
        assert_eq!(
            codex_history_split_hint_for("openai", custom, |_| Some(0)),
            None
        );
        assert_eq!(
            codex_history_split_hint_for("openai", custom, |_| None),
            None
        );
    }
}
