//! Skills 命令层
//!
//! v3.10.0+ 统一管理架构：
//! - 支持三应用开关（Claude/Codex/Gemini）
//! - SSOT 存储在 ~/.cc-switch-web/skills/

use crate::app_config::{AppType, InstalledSkill, UnmanagedSkill};
use crate::services::skill::{
    DiscoverableSkill, ImportSkillSelection, MigrationResult, SkillBackupEntry,
    SkillDiscoveryResult, SkillRepo, SkillService, SkillStorageLocation, SkillUninstallResult,
    SkillUpdateCheckResult, SkillsShSearchResult, ZipInstallResult,
};
use crate::services::skill_repo_tokens::RepoTokenList;
use crate::store::AppState;
use std::path::Path;

/// 解析 app 参数为 AppType
fn parse_app_type(app: &str) -> Result<AppType, String> {
    app.parse::<AppType>().map_err(|e| e.to_string())
}

// ========== 统一管理命令 ==========

/// 获取所有已安装的 Skills
///
/// 只读数据库，不扫描 SSOT 目录；元数据刷新由
/// [`refresh_local_skill_metadata_internal`] 单独在后台完成（issue #7848）。
pub(crate) fn get_installed_skills_internal(
    app_state: &AppState,
) -> Result<Vec<InstalledSkill>, String> {
    SkillService::get_all_installed(&app_state.db).map_err(|e| e.to_string())
}

/// 刷新本地 Skill 的过期元数据（手动编辑 SKILL.md 后同步名称/描述/哈希）。
///
/// 全目录哈希可能读入较大的资源文件，HTTP 层放到阻塞线程池执行；返回实际
/// 更新的数量，前端仅在大于 0 时刷新列表。
pub(crate) fn refresh_local_skill_metadata_internal(app_state: &AppState) -> Result<usize, String> {
    SkillService::refresh_local_skill_metadata(&app_state.db).map_err(|e| e.to_string())
}

pub(crate) fn get_skill_backups_internal() -> Result<Vec<SkillBackupEntry>, String> {
    SkillService::list_backups().map_err(|e| e.to_string())
}

pub(crate) fn delete_skill_backup_internal(backup_id: String) -> Result<bool, String> {
    SkillService::delete_backup(&backup_id).map_err(|e| e.to_string())?;
    Ok(true)
}

pub(crate) fn uninstall_skill_unified_internal(
    app_state: &AppState,
    id: String,
) -> Result<SkillUninstallResult, String> {
    SkillService::uninstall(&app_state.db, &id).map_err(|e| e.to_string())
}

pub(crate) fn restore_skill_backup_internal(
    app_state: &AppState,
    backup_id: String,
    current_app: String,
) -> Result<InstalledSkill, String> {
    let app_type = parse_app_type(&current_app)?;
    SkillService::restore_from_backup(&app_state.db, &backup_id, &app_type)
        .map_err(|e| e.to_string())
}

pub(crate) fn toggle_skill_app_internal(
    app_state: &AppState,
    id: String,
    app: String,
    enabled: bool,
) -> Result<bool, String> {
    let app_type = parse_app_type(&app)?;
    SkillService::toggle_app(&app_state.db, &id, &app_type, enabled).map_err(|e| e.to_string())?;
    Ok(true)
}

pub(crate) fn scan_unmanaged_skills_internal(
    app_state: &AppState,
) -> Result<Vec<UnmanagedSkill>, String> {
    SkillService::scan_unmanaged(&app_state.db).map_err(|e| e.to_string())
}

pub(crate) fn import_skills_from_apps_internal(
    app_state: &AppState,
    imports: Vec<ImportSkillSelection>,
) -> Result<Vec<InstalledSkill>, String> {
    SkillService::import_from_apps(&app_state.db, imports).map_err(|e| e.to_string())
}

pub(crate) async fn install_skill_unified_internal(
    app_state: &AppState,
    skill: DiscoverableSkill,
    current_app: String,
) -> Result<InstalledSkill, String> {
    let app_type = parse_app_type(&current_app)?;
    SkillService::new()
        .install(&app_state.db, &skill, &app_type)
        .await
        .map_err(|e| e.to_string())
}

pub(crate) fn install_skills_from_zip_internal(
    app_state: &AppState,
    zip_path: &Path,
    current_app: String,
) -> Result<ZipInstallResult, String> {
    let app_type = parse_app_type(&current_app)?;
    SkillService::install_from_zip(&app_state.db, zip_path, &app_type).map_err(|e| e.to_string())
}

// ========== 发现功能命令 ==========

/// 发现可安装的 Skills（从仓库获取），并逐仓库报告没读到的仓库
///
/// `force_refresh` 为 true（手动刷新）时绕过按仓库的发现缓存。
pub(crate) async fn discover_available_skills_internal(
    app_state: &AppState,
    force_refresh: bool,
) -> Result<SkillDiscoveryResult, String> {
    SkillService::new()
        .discover_available_for_db(&app_state.db, force_refresh)
        .await
        .map_err(|e| e.to_string())
}

/// 只发现一个已保存的仓库（添加、重新启用仓库后用，不重拉其它仓库）。
/// 仓库不存在或已停用时返回空结果。
pub(crate) async fn discover_repo_skills_internal(
    app_state: &AppState,
    owner: &str,
    name: &str,
) -> Result<SkillDiscoveryResult, String> {
    let repos = app_state.db.get_skill_repos().map_err(|e| e.to_string())?;
    let Some(repo) = repos
        .into_iter()
        .find(|repo| repo.owner == owner && repo.name == name)
    else {
        return Ok(SkillDiscoveryResult::default());
    };
    Ok(SkillService::new()
        .discover_repo_for_db(&app_state.db, &repo)
        .await)
}

pub(crate) async fn check_skill_updates_internal(
    app_state: &AppState,
    ids: Option<&[String]>,
) -> Result<SkillUpdateCheckResult, String> {
    SkillService::new()
        .check_updates_report(&app_state.db, ids)
        .await
        .map_err(|e| e.to_string())
}

pub(crate) async fn update_skill_internal(
    app_state: &AppState,
    id: String,
) -> Result<InstalledSkill, String> {
    SkillService::new()
        .update_skill(&app_state.db, &id)
        .await
        .map_err(|e| e.to_string())
}

pub(crate) fn migrate_skill_storage_internal(
    app_state: &AppState,
    target: SkillStorageLocation,
) -> Result<MigrationResult, String> {
    SkillService::migrate_storage(&app_state.db, target).map_err(|e| e.to_string())
}

pub(crate) async fn search_skills_sh_internal(
    query: String,
    limit: usize,
) -> Result<SkillsShSearchResult, String> {
    SkillService::search_skills_sh(&query, limit)
        .await
        .map_err(|e| e.to_string())
}

// ========== 仓库管理命令 ==========

pub(crate) fn get_skill_repos_internal(app_state: &AppState) -> Result<Vec<SkillRepo>, String> {
    app_state.db.get_skill_repos().map_err(|e| e.to_string())
}

pub(crate) fn add_skill_repo_internal(
    app_state: &AppState,
    mut repo: SkillRepo,
) -> Result<bool, String> {
    // 主机名不分大小写，统一存小写；校验只认规范形式。
    repo.host = repo.host.trim().to_ascii_lowercase();
    // 整个结构体由前端反序列化而来，host/owner/name/branch 会被拼进归档下载 URL。
    // 主防线在 download_repo，这里让非法值当场报错而不是沉淀进表。
    SkillService::validate_repo(&repo).map_err(|e| e.to_string())?;
    app_state
        .db
        .save_skill_repo(&repo)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

pub(crate) fn remove_skill_repo_internal(
    app_state: &AppState,
    owner: String,
    name: String,
) -> Result<bool, String> {
    app_state
        .db
        .delete_skill_repo(&owner, &name)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

// ========== 仓库访问令牌（上游 #9666） ==========
//
// 令牌按主机存在本机（系统凭据库或 0600 文件），不进数据库、不随 WebDAV 同步与备份。
// 读写凭据库可能起子进程或走 D-Bus，路由层放到阻塞线程里调。令牌只进不出：
// 列表只回主机名，不回令牌本身。

/// 设置了访问令牌的主机（不含令牌本身）
pub(crate) fn get_skill_repo_tokens_internal() -> Result<RepoTokenList, String> {
    SkillService::new()
        .repo_token_list()
        .map_err(|e| e.to_string())
}

/// 保存（覆盖）一台主机的访问令牌，返回规范化后的主机名
pub(crate) fn set_skill_repo_token_internal(host: &str, token: &str) -> Result<String, String> {
    SkillService::new()
        .set_repo_token(host, token)
        .map_err(|e| e.to_string())
}

/// 删除一台主机的访问令牌，返回规范化后的主机名
pub(crate) fn delete_skill_repo_token_internal(host: &str) -> Result<String, String> {
    SkillService::new()
        .delete_repo_token(host)
        .map_err(|e| e.to_string())
}
