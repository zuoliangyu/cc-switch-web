use indexmap::IndexMap;
use std::path::Path;

use crate::app_config::AppType;
use crate::config::write_text_file;
use crate::error::AppError;
use crate::prompt::Prompt;
use crate::prompt_files::{prompt_file_path, validate_prompt_content, warn_if_prompt_shadowed};
use crate::scope::Feature;
use crate::services::pi_prompt_files::PiAgentsFileGuard;
use crate::store::AppState;

/// 安全地获取当前 Unix 时间戳
fn get_unix_timestamp() -> Result<i64, AppError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .map_err(|e| AppError::Message(format!("Failed to get system time: {e}")))
}

pub struct PromptService;

impl PromptService {
    pub fn get_prompts(
        state: &AppState,
        app: AppType,
    ) -> Result<IndexMap<String, Prompt>, AppError> {
        // 功能关着或应用停用着不读应用的文件；重新打开后第一次读列表时再回填。
        if !Feature::Prompts.enabled_for(&app) {
            return state.db.get_prompts(&app);
        }
        if app == AppType::Pi {
            return get_pi_prompts(state);
        }
        // A restore replaces the DB before projecting it to live files. Keep
        // backfill outside that window, including calls outside the UI command.
        let Ok(_sync_guard) = super::webdav_sync::sync_mutex().try_lock() else {
            return state.db.get_prompts(&app);
        };
        let mut prompts = state.db.get_prompts(&app)?;
        // External editors change the live file without updating the saved
        // selection. Refresh only that selection; inactive templates are separate.
        if let Some(prompt) = prompts.values_mut().find(|prompt| prompt.enabled) {
            match Self::get_current_file_content(app.clone()) {
                Ok(Some(content)) if !content.trim().is_empty() && prompt.content != content => {
                    prompt.content = content;
                    prompt.updated_at = Some(get_unix_timestamp()?);
                    state.db.save_prompt(&app, prompt)?;
                }
                Ok(_) => {}
                Err(error) => log::warn!(
                    "Failed to refresh {} prompt from live file; keeping saved prompts: {error}",
                    app.as_str()
                ),
            }
        }
        Ok(prompts)
    }

    pub fn upsert_prompt(
        state: &AppState,
        app: AppType,
        id: &str,
        prompt: Prompt,
    ) -> Result<(), AppError> {
        Feature::Prompts.require_for(&app)?;
        if app == AppType::Pi {
            return upsert_pi_prompt(state, id, prompt);
        }
        if matches!(app, AppType::Mcode | AppType::StepCode) {
            return upsert_atomic_prompt(state, &app, id, prompt, &prompt_file_path(&app)?);
        }
        validate_prompt_content(&app, &prompt.content)?;
        let prompts = state.db.get_prompts(&app)?;
        // 只有停用最后一条启用中的提示词时才清空文件；新建、导入或重存
        // 停用条目时，文件可能是用户自己写的，必须原样保留
        let clear_live = !prompt.enabled
            && prompts.get(id).is_some_and(|previous| previous.enabled)
            && !prompts
                .iter()
                .any(|(key, prompt)| key != id && prompt.enabled);
        state.db.save_prompt(&app, &prompt)?;

        if prompt.enabled {
            let target_path = prompt_file_path(&app)?;
            write_text_file(&target_path, &prompt.content)?;
        } else if clear_live {
            let target_path = prompt_file_path(&app)?;
            if target_path.exists() {
                write_text_file(&target_path, "")?;
            }
        }

        Ok(())
    }

    pub fn delete_prompt(state: &AppState, app: AppType, id: &str) -> Result<(), AppError> {
        Feature::Prompts.require_for(&app)?;
        if app == AppType::Pi {
            return delete_pi_prompt(state, id);
        }
        let _guard = prompt_write_lock(&app).map(crate::sync_utils::lock_file_operation);
        let prompts = state.db.get_prompts(&app)?;

        if let Some(prompt) = prompts.get(id) {
            if prompt.enabled {
                return Err(AppError::InvalidInput("无法删除已启用的提示词".to_string()));
            }
        }

        state.db.delete_prompt(&app, id)?;
        Ok(())
    }

    pub fn enable_prompt(state: &AppState, app: AppType, id: &str) -> Result<(), AppError> {
        Feature::Prompts.require_for(&app)?;
        if app == AppType::Pi {
            return enable_pi_prompt(state, id);
        }
        if matches!(app, AppType::Mcode | AppType::StepCode) {
            return enable_atomic_prompt(state, &app, id, &prompt_file_path(&app)?);
        }
        // 回填当前 live 文件内容到已启用的提示词，或创建备份
        let target_path = prompt_file_path(&app)?;
        if target_path.exists() {
            if let Ok(live_content) = std::fs::read_to_string(&target_path) {
                if !live_content.trim().is_empty() {
                    let mut prompts = state.db.get_prompts(&app)?;

                    // 尝试回填到当前已启用的提示词
                    if let Some((enabled_id, enabled_prompt)) = prompts
                        .iter_mut()
                        .find(|(_, p)| p.enabled)
                        .map(|(id, p)| (id.clone(), p))
                    {
                        let timestamp = get_unix_timestamp()?;
                        enabled_prompt.content = live_content.clone();
                        enabled_prompt.updated_at = Some(timestamp);
                        log::info!("回填 live 提示词内容到已启用项: {enabled_id}");
                        state.db.save_prompt(&app, enabled_prompt)?;
                    } else {
                        // 没有已启用的提示词，则创建一次备份（避免重复备份）
                        let content_exists = prompts
                            .values()
                            .any(|p| p.content.trim() == live_content.trim());
                        if !content_exists {
                            let timestamp = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs() as i64;
                            let backup_id = format!("backup-{timestamp}");
                            let backup_prompt = Prompt {
                                id: backup_id.clone(),
                                name: format!(
                                    "原始提示词 {}",
                                    chrono::Local::now().format("%Y-%m-%d %H:%M")
                                ),
                                content: live_content,
                                description: Some("自动备份的原始提示词".to_string()),
                                enabled: false,
                                created_at: Some(timestamp),
                                updated_at: Some(timestamp),
                            };
                            log::info!("回填 live 提示词内容，创建备份: {backup_id}");
                            state.db.save_prompt(&app, &backup_prompt)?;
                        }
                    }
                }
            }
        }

        // 启用目标提示词并写入文件
        let mut prompts = state.db.get_prompts(&app)?;

        for prompt in prompts.values_mut() {
            prompt.enabled = false;
        }

        if let Some(prompt) = prompts.get_mut(id) {
            validate_prompt_content(&app, &prompt.content)?;
            prompt.enabled = true;
            write_text_file(&target_path, &prompt.content)?; // 原子写入
            state.db.save_prompt(&app, prompt)?;
        } else {
            return Err(AppError::InvalidInput(format!("提示词 {id} 不存在")));
        }

        // Save all prompts to disable others
        for (_, prompt) in prompts.iter() {
            state.db.save_prompt(&app, prompt)?;
        }

        Ok(())
    }

    pub fn import_from_file(state: &AppState, app: AppType) -> Result<String, AppError> {
        Feature::Prompts.require_for(&app)?;
        let content = if app == AppType::Pi {
            PiAgentsFileGuard::acquire()?
                .read()?
                .content
                .ok_or_else(|| AppError::Message("提示词文件不存在".to_string()))?
        } else {
            let file_path = prompt_file_path(&app)?;
            if !file_path.exists() {
                return Err(AppError::Message("提示词文件不存在".to_string()));
            }
            std::fs::read_to_string(&file_path).map_err(|e| AppError::io(&file_path, e))?
        };
        validate_prompt_content(&app, &content)?;
        let timestamp = get_unix_timestamp()?;

        let id = format!("imported-{timestamp}");
        let prompt = Prompt {
            id: id.clone(),
            name: format!(
                "导入的提示词 {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M")
            ),
            content,
            description: Some("从现有配置文件导入".to_string()),
            enabled: false,
            created_at: Some(timestamp),
            updated_at: Some(timestamp),
        };

        Self::upsert_prompt(state, app, &id, prompt)?;
        Ok(id)
    }

    pub fn get_current_file_content(app: AppType) -> Result<Option<String>, AppError> {
        if app == AppType::Pi {
            return Ok(PiAgentsFileGuard::acquire()?.read()?.content);
        }
        let file_path = prompt_file_path(&app)?;
        if !file_path.exists() {
            return Ok(None);
        }
        let content =
            std::fs::read_to_string(&file_path).map_err(|e| AppError::io(&file_path, e))?;
        Ok(Some(content))
    }

    /// 把库里启用的那条写进应用的提示词文件；没有启用的不动文件。不回填磁盘上的内容。
    /// Pi 的启用状态以自己的 AGENTS.md 为准，不从这里投影。停用的应用不写，重新启用时走
    /// [`Self::resume_for_app`]。
    pub fn sync_to_live(state: &AppState, app: AppType) -> Result<(), AppError> {
        if matches!(app, AppType::ClaudeDesktop | AppType::Pi)
            || !Feature::Prompts.enabled_for(&app)
        {
            return Ok(());
        }
        let _guard = prompt_write_lock(&app).map(crate::sync_utils::lock_file_operation);
        let prompts = state.db.get_prompts(&app)?;
        let Some(enabled) = prompts.values().find(|prompt| prompt.enabled) else {
            return Ok(());
        };
        let target_path = prompt_file_path(&app)?;
        validate_prompt_content(&app, &enabled.content)?;
        warn_if_prompt_shadowed(&app, &target_path);
        write_text_file(&target_path, &enabled.content)
    }

    /// 重新启用一个应用（或重新打开提示词功能）之后接回提示词文件：停用期间文件归用户自己，
    /// 文件在就以它为准，读回启用的那条；不在才把库里启用的写出去。
    pub fn resume_for_app(state: &AppState, app: AppType) -> Result<(), AppError> {
        if matches!(app, AppType::ClaudeDesktop | AppType::Pi)
            || !Feature::Prompts.enabled_for(&app)
        {
            return Ok(());
        }
        if prompt_file_path(&app)?.exists() {
            return Self::get_prompts(state, app).map(|_| ());
        }
        Self::sync_to_live(state, app)
    }

    /// 换了客户端版本后把启用的提示词写进新版本的目录（上游 06984b52）。目标文件里有内容、库里
    /// 又没有同样内容的提示词时，先存成一条未启用的备份；不回填、不改启用的那一条。没有启用的
    /// 提示词时不动文件。
    pub fn sync_to_live_preserving_existing(
        state: &AppState,
        app: AppType,
    ) -> Result<(), AppError> {
        if !Feature::Prompts.enabled_for(&app) {
            return Ok(());
        }
        let prompts = state.db.get_prompts(&app)?;
        let Some(enabled) = prompts.values().find(|prompt| prompt.enabled) else {
            return Ok(());
        };
        let target_path = prompt_file_path(&app)?;
        if target_path.exists() {
            let live_content =
                std::fs::read_to_string(&target_path).map_err(|e| AppError::io(&target_path, e))?;
            let saved = prompts
                .values()
                .any(|prompt| prompt.content.trim() == live_content.trim());
            if !live_content.trim().is_empty() && !saved {
                let timestamp = get_unix_timestamp()?;
                let backup = Prompt {
                    id: format!("backup-{}", uuid::Uuid::new_v4()),
                    name: format!(
                        "原始提示词 {}",
                        chrono::Local::now().format("%Y-%m-%d %H:%M")
                    ),
                    content: live_content,
                    description: Some("自动备份的原始提示词".to_string()),
                    enabled: false,
                    created_at: Some(timestamp),
                    updated_at: Some(timestamp),
                };
                log::info!("切换 {} 版本前备份目标提示词文件", app.as_str());
                state.db.save_prompt(&app, &backup)?;
            }
        }
        write_text_file(&target_path, &enabled.content)
    }
}

static MCODE_PROMPT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static STEPCODE_PROMPT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 提示词文件和数据库要一起提交的应用，各用一把锁。
fn prompt_write_lock(app: &AppType) -> Option<&'static std::sync::Mutex<()>> {
    match app {
        AppType::Mcode => Some(&MCODE_PROMPT_LOCK),
        AppType::StepCode => Some(&STEPCODE_PROMPT_LOCK),
        _ => None,
    }
}

/// 先写文件再提交数据库，提交失败时把文件还原。
fn write_and_commit_prompt(
    app: &AppType,
    target_path: &Path,
    content: &str,
    commit: impl FnOnce() -> Result<(), AppError>,
) -> Result<(), AppError> {
    validate_prompt_content(app, content)?;
    warn_if_prompt_shadowed(app, target_path);
    crate::mcode_config::write_and_commit(
        target_path,
        || write_text_file(target_path, content),
        commit,
    )
}

fn upsert_atomic_prompt(
    state: &AppState,
    app: &AppType,
    id: &str,
    prompt: Prompt,
    target_path: &Path,
) -> Result<(), AppError> {
    let _guard = prompt_write_lock(app).map(crate::sync_utils::lock_file_operation);
    validate_prompt_content(app, &prompt.content)?;
    let prompts = state.db.get_prompts(app)?;
    let clear_live = !prompt.enabled
        && prompts.get(id).is_some_and(|previous| previous.enabled)
        && !prompts
            .iter()
            .any(|(key, prompt)| key != id && prompt.enabled)
        && target_path.exists();
    if !prompt.enabled && !clear_live {
        return state.db.save_prompt(app, &prompt);
    }
    write_and_commit_prompt(
        app,
        target_path,
        if clear_live { "" } else { &prompt.content },
        || state.db.save_prompt(app, &prompt),
    )
}

fn enable_atomic_prompt(
    state: &AppState,
    app: &AppType,
    id: &str,
    target_path: &Path,
) -> Result<(), AppError> {
    let _guard = prompt_write_lock(app).map(crate::sync_utils::lock_file_operation);
    let mut prompts = state.db.get_prompts(app)?;
    let target = prompts
        .get(id)
        .ok_or_else(|| AppError::InvalidInput(format!("提示词 {id} 不存在")))?;
    validate_prompt_content(app, &target.content)?;

    let live_content = match std::fs::read_to_string(target_path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(AppError::io(target_path, error)),
    };
    if !live_content.trim().is_empty() {
        let timestamp = get_unix_timestamp()?;
        if let Some(current) = prompts.values_mut().find(|prompt| prompt.enabled) {
            current.content = live_content;
            current.updated_at = Some(timestamp);
        } else if !prompts
            .values()
            .any(|prompt| prompt.content.trim() == live_content.trim())
        {
            let backup_id = format!("backup-{}", uuid::Uuid::new_v4());
            prompts.insert(
                backup_id.clone(),
                Prompt {
                    id: backup_id,
                    name: format!(
                        "原始提示词 {}",
                        chrono::Local::now().format("%Y-%m-%d %H:%M")
                    ),
                    content: live_content,
                    description: Some("自动备份的原始提示词".to_string()),
                    enabled: false,
                    created_at: Some(timestamp),
                    updated_at: Some(timestamp),
                },
            );
        }
    }
    for (key, prompt) in &mut prompts {
        prompt.enabled = key == id;
    }
    write_and_commit_prompt(app, target_path, &prompts[id].content, || {
        state.db.save_prompts_in_transaction(app, &prompts)
    })
}

fn pi_active_prompt_id(
    prompts: &IndexMap<String, Prompt>,
    live_content: Option<&str>,
) -> Option<String> {
    let live_content = live_content?;
    prompts
        .iter()
        .find(|(_, prompt)| prompt.content == live_content)
        .map(|(id, _)| id.clone())
}

fn get_pi_prompts(state: &AppState) -> Result<IndexMap<String, Prompt>, AppError> {
    let guard = PiAgentsFileGuard::acquire()?;
    let mut prompts = state.db.get_prompts(&AppType::Pi)?;
    let active_id = pi_active_prompt_id(&prompts, guard.read()?.content.as_deref());
    for (id, prompt) in &mut prompts {
        prompt.enabled = active_id.as_ref() == Some(id);
    }
    Ok(prompts)
}

fn upsert_pi_prompt(state: &AppState, id: &str, mut prompt: Prompt) -> Result<(), AppError> {
    if prompt.id != id {
        return Err(AppError::InvalidInput(
            "Pi prompt id does not match the requested id".to_string(),
        ));
    }
    let guard = PiAgentsFileGuard::acquire()?;
    let prompts = state.db.get_prompts(&AppType::Pi)?;
    let snapshot = guard.read()?;
    let was_active =
        pi_active_prompt_id(&prompts, snapshot.content.as_deref()).as_deref() == Some(id);
    let requested_active = prompt.enabled;
    let previous = prompts.get(id).cloned();
    prompt.enabled = false;

    if requested_active && !was_active {
        return Err(AppError::Conflict(
            "Pi AGENTS.md changed outside CC Switch; reload before editing it".to_string(),
        ));
    }
    persist_pi_prompt_with_native_update(state, id, &prompt, previous.as_ref(), || {
        if requested_active {
            guard.replace(&snapshot.revision, &prompt.content)
        } else if was_active {
            guard.delete(&snapshot.revision)
        } else {
            Ok(())
        }
    })
}

/// 先存库再改 AGENTS.md；改文件失败或中途 panic 时把库里的提示词改回去（上游 761b4c02）。
fn persist_pi_prompt_with_native_update(
    state: &AppState,
    id: &str,
    stored: &Prompt,
    previous: Option<&Prompt>,
    update_native: impl FnOnce() -> Result<(), AppError>,
) -> Result<(), AppError> {
    state.db.save_prompt(&AppType::Pi, stored)?;
    let rollback = || match previous {
        Some(previous) => state.db.save_prompt(&AppType::Pi, previous),
        None => state.db.delete_prompt(&AppType::Pi, id),
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(update_native));
    if let Err(native_error) = crate::sync_utils::resume_after_rollback(outcome, rollback) {
        if let Err(rollback_error) = rollback() {
            return Err(AppError::Message(format!(
                "Pi prompt update failed ({native_error}); database rollback also failed: {rollback_error}"
            )));
        }
        return Err(native_error);
    }
    Ok(())
}

fn enable_pi_prompt(state: &AppState, id: &str) -> Result<(), AppError> {
    let guard = PiAgentsFileGuard::acquire()?;
    let prompts = state.db.get_prompts(&AppType::Pi)?;
    let target = prompts
        .get(id)
        .ok_or_else(|| AppError::InvalidInput(format!("提示词 {id} 不存在")))?;
    let snapshot = guard.read()?;

    if let Some(content) = snapshot.content.as_ref() {
        let already_saved = prompts.values().any(|prompt| prompt.content == *content);
        if !content.trim().is_empty() && !already_saved {
            let timestamp = get_unix_timestamp()?;
            let mut backup_id = format!("backup-{timestamp}");
            let mut suffix = 2;
            while prompts.contains_key(&backup_id) {
                backup_id = format!("backup-{timestamp}-{suffix}");
                suffix += 1;
            }
            state.db.save_prompt(
                &AppType::Pi,
                &Prompt {
                    id: backup_id,
                    name: format!(
                        "原始提示词 {}",
                        chrono::Local::now().format("%Y-%m-%d %H:%M")
                    ),
                    content: content.clone(),
                    description: Some("自动备份的原始提示词".to_string()),
                    enabled: false,
                    created_at: Some(timestamp),
                    updated_at: Some(timestamp),
                },
            )?;
        }
    }
    guard.replace(&snapshot.revision, &target.content)
}

fn delete_pi_prompt(state: &AppState, id: &str) -> Result<(), AppError> {
    let guard = PiAgentsFileGuard::acquire()?;
    let prompts = state.db.get_prompts(&AppType::Pi)?;
    let snapshot = guard.read()?;
    if pi_active_prompt_id(&prompts, snapshot.content.as_deref()).as_deref() == Some(id) {
        return Err(AppError::InvalidInput("无法删除已启用的提示词".to_string()));
    }
    state.db.delete_prompt(&AppType::Pi, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pi_config::test_support::TestAgentDir;
    use serial_test::serial;
    use std::sync::Arc;

    fn memory_state() -> AppState {
        AppState::new(Arc::new(
            crate::database::Database::memory().expect("database"),
        ))
    }

    fn select_workbuddy_global() -> (crate::test_support::TestHome, crate::test_support::EnvVars) {
        let home = crate::test_support::TestHome::new();
        let env = crate::test_support::EnvVars::new()
            .remove("WORKBUDDY_CONFIG_DIR")
            .remove("WORKBUDDY_AI_CONFIG_DIR");
        crate::settings::update_settings(crate::settings::AppSettings {
            workbuddy_edition: Some(crate::workbuddy_config::WorkBuddyEdition::Global),
            ..Default::default()
        })
        .unwrap();
        (home, env)
    }

    fn workbuddy_prompt(id: &str, content: &str, enabled: bool) -> Prompt {
        Prompt {
            id: id.into(),
            name: id.into(),
            content: content.into(),
            description: None,
            enabled,
            created_at: Some(1),
            updated_at: Some(1),
        }
    }

    /// 上游 fc1db2db 的同名用例：功能关着时读列表不回填，重新打开后以磁盘为准。
    #[test]
    #[serial]
    fn prompt_list_leaves_the_file_alone_while_the_prompts_feature_is_off() {
        let _home = crate::test_support::TestHome::new();
        let state = memory_state();
        state
            .db
            .save_prompt(&AppType::Claude, &workbuddy_prompt("active", "saved", true))
            .unwrap();
        let path = prompt_file_path(&AppType::Claude).unwrap();
        write_text_file(&path, "edited by hand").unwrap();

        {
            let _off = crate::scope::disable_features_for_test(&[Feature::Prompts]);
            let listed = PromptService::get_prompts(&state, AppType::Claude).unwrap();
            assert_eq!(listed["active"].content, "saved");
            let stored = state.db.get_prompts(&AppType::Claude).unwrap();
            assert_eq!(stored["active"].content, "saved");
        }

        let listed = PromptService::get_prompts(&state, AppType::Claude).unwrap();
        assert_eq!(listed["active"].content, "edited by hand");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited by hand");
    }

    /// 停用的应用：增删改、启用、导入都拒绝，文件和库都不变。
    #[test]
    #[serial]
    fn a_disabled_app_keeps_its_prompt_file_and_rows() {
        let _home = crate::test_support::TestHome::new();
        let state = memory_state();
        let active = workbuddy_prompt("active", "saved", true);
        state.db.save_prompt(&AppType::Claude, &active).unwrap();
        state
            .db
            .save_prompt(&AppType::Claude, &workbuddy_prompt("other", "other", false))
            .unwrap();
        let path = prompt_file_path(&AppType::Claude).unwrap();
        write_text_file(&path, "edited by hand").unwrap();

        let _scope = crate::scope::enable_only_for_test(&[AppType::Codex]);
        let app = || AppType::Claude;
        let off = workbuddy_prompt("active", "saved", false);
        assert!(PromptService::upsert_prompt(&state, app(), "active", off).is_err());
        assert!(PromptService::enable_prompt(&state, app(), "other").is_err());
        assert!(PromptService::delete_prompt(&state, app(), "other").is_err());
        assert!(PromptService::import_from_file(&state, app()).is_err());
        PromptService::sync_to_live(&state, app()).unwrap();
        PromptService::sync_to_live_preserving_existing(&state, app()).unwrap();
        PromptService::resume_for_app(&state, app()).unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited by hand");
        let stored = state.db.get_prompts(&AppType::Claude).unwrap();
        assert_eq!(stored.len(), 2);
        assert!(stored["active"].enabled);
        assert_eq!(stored["active"].content, "saved");
    }

    /// 上游 ed90c639 的同名用例：重新启用以磁盘为准，文件不在才写出去。
    #[test]
    #[serial]
    fn resuming_an_app_keeps_a_hand_edited_file_and_only_creates_a_missing_one() {
        let _home = crate::test_support::TestHome::new();
        for app in [AppType::Claude, AppType::StepCode] {
            let state = memory_state();
            state
                .db
                .save_prompt(&app, &workbuddy_prompt("active", "saved", true))
                .unwrap();
            let path = prompt_file_path(&app).unwrap();
            assert!(!path.exists());

            PromptService::resume_for_app(&state, app.clone()).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "saved", "{app:?}");

            std::fs::write(&path, "edited by hand").unwrap();
            PromptService::resume_for_app(&state, app.clone()).unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                "edited by hand",
                "{app:?}"
            );
            // 读回启用的那条，也不另存备份
            let stored = state.db.get_prompts(&app).unwrap();
            assert_eq!(stored.len(), 1, "{app:?}");
            assert_eq!(stored["active"].content, "edited by hand", "{app:?}");
        }
    }

    /// 上游 06984b52 的同名用例。
    #[test]
    #[serial]
    fn workbuddy_sync_preserving_existing_backs_up_target_before_overwrite() {
        let (home, _env) = select_workbuddy_global();
        let state = memory_state();
        state
            .db
            .save_prompt(
                &AppType::WorkBuddy,
                &workbuddy_prompt("enabled", "cn active prompt", true),
            )
            .unwrap();
        let ai_memory = home.path().join(".workbuddy-ai/MEMORY.md");

        // 第二轮目标内容已经在库里：不重复备份
        for _ in 0..2 {
            write_text_file(&ai_memory, "handwritten global memory").unwrap();
            PromptService::sync_to_live_preserving_existing(&state, AppType::WorkBuddy).unwrap();
            assert_eq!(
                std::fs::read_to_string(&ai_memory).unwrap(),
                "cn active prompt"
            );
            let saved = state.db.get_prompts(&AppType::WorkBuddy).unwrap();
            assert_eq!(saved["enabled"].content, "cn active prompt");
            assert!(saved["enabled"].enabled);
            let backups: Vec<_> = saved
                .values()
                .filter(|prompt| prompt.id.starts_with("backup-"))
                .collect();
            assert_eq!(backups.len(), 1);
            assert!(!backups[0].enabled);
            assert_eq!(backups[0].content, "handwritten global memory");
        }
    }

    /// 上游 06984b52 的同名用例。
    #[test]
    #[serial]
    fn workbuddy_sync_preserving_existing_leaves_target_untouched_when_none_enabled() {
        let (home, _env) = select_workbuddy_global();
        let state = memory_state();
        state
            .db
            .save_prompt(
                &AppType::WorkBuddy,
                &workbuddy_prompt("disabled", "unused", false),
            )
            .unwrap();
        let ai_memory = home.path().join(".workbuddy-ai/MEMORY.md");
        write_text_file(&ai_memory, "keep me untouched").unwrap();

        PromptService::sync_to_live_preserving_existing(&state, AppType::WorkBuddy).unwrap();
        assert_eq!(
            std::fs::read_to_string(&ai_memory).unwrap(),
            "keep me untouched"
        );
        assert_eq!(state.db.get_prompts(&AppType::WorkBuddy).unwrap().len(), 1);
    }

    /// 上游 tests/prompt_live_sync.rs（b34753b8）：Oh My Pi 的提示词写进 agent 目录的 AGENTS.md
    #[test]
    #[serial]
    fn omp_prompts_write_agents_md_in_the_agent_directory() {
        let _agent = crate::omp_config::test_support::TestAgentDir::new();
        let agent_dir = crate::omp_config::get_omp_agent_dir().unwrap();
        let state = memory_state();

        let prompt = Prompt {
            id: "global".into(),
            name: "Global".into(),
            content: "Use the project conventions.".into(),
            description: None,
            enabled: false,
            created_at: None,
            updated_at: None,
        };
        PromptService::upsert_prompt(&state, AppType::Omp, "global", prompt).unwrap();
        PromptService::enable_prompt(&state, AppType::Omp, "global").unwrap();
        assert_eq!(
            std::fs::read_to_string(agent_dir.join("AGENTS.md")).unwrap(),
            "Use the project conventions."
        );
    }

    #[test]
    #[serial]
    fn inactive_prompt_saves_preserve_external_file_until_last_active_is_disabled() {
        struct HomeGuard(Option<std::ffi::OsString>);
        impl Drop for HomeGuard {
            fn drop(&mut self) {
                match &self.0 {
                    Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                    None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
                }
                let _ = crate::settings::reload_settings();
            }
        }
        let temp = tempfile::tempdir().expect("temp home");
        let _guard = HomeGuard(std::env::var_os("CC_SWITCH_TEST_HOME"));
        std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
        crate::settings::reload_settings().expect("reload settings");
        let state = memory_state();
        let path = prompt_file_path(&AppType::Claude).unwrap();
        write_text_file(&path, "external instructions").unwrap();
        let mut prompt = Prompt {
            id: "draft".into(),
            name: "Draft".into(),
            content: "saved instructions".into(),
            description: None,
            enabled: false,
            created_at: None,
            updated_at: None,
        };
        for _ in 0..2 {
            PromptService::upsert_prompt(&state, AppType::Claude, "draft", prompt.clone()).unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                "external instructions"
            );
        }
        prompt.enabled = true;
        PromptService::upsert_prompt(&state, AppType::Claude, "draft", prompt.clone()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "saved instructions"
        );
        prompt.enabled = false;
        PromptService::upsert_prompt(&state, AppType::Claude, "draft", prompt.clone()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        write_text_file(&path, "new external instructions").unwrap();
        PromptService::upsert_prompt(&state, AppType::Claude, "draft", prompt).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "new external instructions"
        );
    }

    #[test]
    #[serial]
    fn grokbuild_prompt_writes_agents_file() {
        let temp = tempfile::tempdir().expect("temp home");
        let previous = std::env::var_os("CC_SWITCH_TEST_HOME");
        std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
        crate::settings::reload_settings().expect("reload settings");
        let db = Arc::new(crate::database::Database::memory().expect("database"));
        let state = AppState::new(db);
        let prompt = Prompt {
            id: "grok-prompt".to_string(),
            name: "Grok Prompt".to_string(),
            content: "Use the project instructions.".to_string(),
            description: None,
            enabled: true,
            created_at: None,
            updated_at: None,
        };

        PromptService::upsert_prompt(&state, AppType::GrokBuild, "grok-prompt", prompt)
            .expect("write prompt");
        assert_eq!(
            std::fs::read_to_string(temp.path().join(".grok").join("AGENTS.md")).unwrap(),
            "Use the project instructions."
        );

        match previous {
            Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
            None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
        }
        crate::settings::reload_settings().expect("restore settings");
    }

    #[test]
    #[serial]
    fn pi_enable_backs_up_external_agents_content() {
        let _agent = TestAgentDir::new();
        let state = memory_state();
        let agent_dir = crate::pi_config::get_pi_agent_dir().unwrap();
        std::fs::create_dir_all(&agent_dir).unwrap();
        std::fs::write(agent_dir.join("AGENTS.md"), "external instructions").unwrap();
        let prompt = Prompt {
            id: "managed".to_string(),
            name: "Managed".to_string(),
            content: "managed instructions".to_string(),
            description: None,
            enabled: false,
            created_at: None,
            updated_at: None,
        };
        PromptService::upsert_prompt(&state, AppType::Pi, "managed", prompt)
            .expect("save managed prompt");

        PromptService::enable_prompt(&state, AppType::Pi, "managed")
            .expect("enable managed prompt");

        assert_eq!(
            std::fs::read_to_string(agent_dir.join("AGENTS.md")).unwrap(),
            "managed instructions"
        );
        assert!(state
            .db
            .get_prompts(&AppType::Pi)
            .unwrap()
            .values()
            .any(|entry| entry.content == "external instructions"));
    }

    #[test]
    #[serial]
    fn pi_stale_active_prompt_cannot_overwrite_external_change() {
        let _agent = TestAgentDir::new();
        let state = memory_state();
        let agent_dir = crate::pi_config::get_pi_agent_dir().unwrap();
        std::fs::create_dir_all(&agent_dir).unwrap();
        let prompt = Prompt {
            id: "managed".to_string(),
            name: "Managed".to_string(),
            content: "managed instructions".to_string(),
            description: None,
            enabled: false,
            created_at: None,
            updated_at: None,
        };
        PromptService::upsert_prompt(&state, AppType::Pi, "managed", prompt)
            .expect("save managed prompt");
        PromptService::enable_prompt(&state, AppType::Pi, "managed")
            .expect("enable managed prompt");
        std::fs::write(agent_dir.join("AGENTS.md"), "external change").unwrap();

        let mut stale = state
            .db
            .get_prompts(&AppType::Pi)
            .unwrap()
            .get("managed")
            .unwrap()
            .clone();
        stale.enabled = true;
        stale.content = "stale overwrite".to_string();
        assert!(PromptService::upsert_prompt(&state, AppType::Pi, "managed", stale).is_err());
        assert_eq!(
            std::fs::read_to_string(agent_dir.join("AGENTS.md")).unwrap(),
            "external change"
        );
    }

    /// 上游 761b4c02：改 AGENTS.md 时 panic，库里的提示词改回原样。
    #[test]
    #[serial]
    fn panicking_pi_native_update_restores_the_database_prompt() {
        let _agent = TestAgentDir::new();
        let state = memory_state();
        let previous = Prompt {
            id: "test-prompt".to_string(),
            name: "Test".to_string(),
            content: "managed content".to_string(),
            description: None,
            enabled: false,
            created_at: None,
            updated_at: None,
        };
        state.db.save_prompt(&AppType::Pi, &previous).unwrap();
        let mut edited = previous.clone();
        edited.content = "interrupted edit".to_string();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = persist_pi_prompt_with_native_update(
                &state,
                &edited.id,
                &edited,
                Some(&previous),
                || panic!("native write interrupted"),
            );
        }))
        .is_err());
        assert_eq!(
            state.db.get_prompts(&AppType::Pi).unwrap()[&previous.id].content,
            previous.content
        );
    }

    /// Step Code：数据库写不进时提示词文件保持原样；可写后能正常切换并回填原内容。
    #[test]
    #[serial]
    fn stepcode_prompt_atomic_write_and_commit_rolls_back_on_db_failure() {
        let _home = crate::test_support::TestHome::new();
        let _agent = crate::stepcode_config::test_support::TestAgentDir::new();
        let path = prompt_file_path(&AppType::StepCode).unwrap();
        assert_eq!(
            path,
            crate::stepcode_config::get_stepcode_agent_dir()
                .unwrap()
                .join("AGENTS.md")
        );
        std::fs::write(path.with_file_name("AGENTS.override.md"), "override").unwrap();

        let prompt = |id: &str, content: &str, enabled: bool| -> Prompt {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "content": content, "enabled": enabled
            }))
            .unwrap()
        };
        let state = memory_state();
        let query_only = |on: bool| {
            let sql = format!("PRAGMA query_only = {}", if on { "ON" } else { "OFF" });
            state.db.conn.lock().unwrap().execute_batch(&sql).unwrap();
        };
        for item in [
            prompt("active", "original", true),
            prompt("target", "switched", false),
        ] {
            state.db.save_prompt(&AppType::StepCode, &item).unwrap();
        }
        std::fs::write(&path, "native original").unwrap();

        query_only(true);
        let edited = prompt("active", "edited", true);
        assert!(PromptService::upsert_prompt(&state, AppType::StepCode, "active", edited).is_err());
        assert!(PromptService::enable_prompt(&state, AppType::StepCode, "target").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "native original");
        assert!(!state.db.get_prompts(&AppType::StepCode).unwrap()["target"].enabled);

        query_only(false);
        PromptService::enable_prompt(&state, AppType::StepCode, "target").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "switched");
        let saved = state.db.get_prompts(&AppType::StepCode).unwrap();
        assert!(!saved["active"].enabled);
        assert_eq!(saved["active"].content, "native original");
        assert!(saved["target"].enabled);
        // 用户自己的覆盖文件只提醒，不改动
        assert_eq!(
            std::fs::read_to_string(path.with_file_name("AGENTS.override.md")).unwrap(),
            "override"
        );
    }

    /// 移植自上游 tests/mcode_commands.rs（06082e18）。
    #[test]
    #[serial]
    fn failed_mcode_prompt_writes_preserve_state_and_can_be_retried() {
        let temp = tempfile::tempdir().expect("temp home");
        let previous = std::env::var_os("CC_SWITCH_TEST_HOME");
        std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());
        std::env::remove_var("MINIMAX_DATA_DIR");
        std::env::remove_var("MAVIS_DATA_DIR");
        crate::settings::reload_settings().expect("reload settings");
        let state = memory_state();
        let path = temp.path().join(".minimax/AGENTS.md");
        let active: Prompt = serde_json::from_value(serde_json::json!({
            "id":"active", "name":"Active", "content":"original", "enabled":true
        }))
        .unwrap();
        state.db.save_prompt(&AppType::Mcode, &active).unwrap();
        // A directory at the file path deterministically rejects the atomic rename.
        std::fs::create_dir_all(&path).unwrap();
        let mut edited = active.clone();
        edited.content = "updated".into();
        assert!(
            PromptService::upsert_prompt(&state, AppType::Mcode, &active.id, edited.clone())
                .is_err()
        );
        let mut disabled = active.clone();
        disabled.enabled = false;
        assert!(
            PromptService::upsert_prompt(&state, AppType::Mcode, &active.id, disabled.clone())
                .is_err()
        );
        let stored = &state.db.get_prompts(&AppType::Mcode).unwrap()[&active.id];
        assert!(stored.enabled);
        assert_eq!(stored.content, "original");
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, "original").unwrap();
        PromptService::upsert_prompt(&state, AppType::Mcode, &active.id, disabled).unwrap();
        assert!(!state.db.get_prompts(&AppType::Mcode).unwrap()[&active.id].enabled);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        PromptService::upsert_prompt(&state, AppType::Mcode, &active.id, edited).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "updated");
        assert!(state.db.get_prompts(&AppType::Mcode).unwrap()[&active.id].enabled);

        match previous {
            Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
            None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
        }
        crate::settings::reload_settings().expect("restore settings");
    }
}
