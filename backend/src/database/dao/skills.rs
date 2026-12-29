//! Skills 数据访问对象
//!
//! 提供 Skills 和 Skill Repos 的 CRUD 操作。
//!
//! v3.10.0+ 统一管理架构：
//! - Skills 使用统一的 id 主键，支持四应用启用标志
//! - 实际文件存储在 ~/.cc-switch-web/skills/，同步到各应用目录

use crate::app_config::{InstalledSkill, SkillApps};
use crate::database::{lock_conn, Database};
use crate::error::AppError;
use crate::services::skill::SkillRepo;
use indexmap::IndexMap;
use rusqlite::params;

const INSTALLED_SKILL_SELECT: &str = "SELECT id, name, description, directory, repo_owner, repo_name, repo_branch,
        readme_url, enabled_claude, enabled_codex, enabled_gemini, enabled_grokbuild, enabled_opencode, enabled_hermes,
        installed_at, content_hash, updated_at, enabled_mcode, enabled_kimi, enabled_agy, enabled_dsh, enabled_copilot, enabled_workbuddy, enabled_codebuddy, enabled_zcode, repo_host, enabled_qoder, enabled_stepcode
 FROM skills";

fn row_to_installed_skill(row: &rusqlite::Row<'_>) -> rusqlite::Result<InstalledSkill> {
    Ok(InstalledSkill {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        directory: row.get(3)?,
        repo_host: row.get(25)?,
        repo_owner: row.get(4)?,
        repo_name: row.get(5)?,
        repo_branch: row.get(6)?,
        readme_url: row.get(7)?,
        apps: SkillApps {
            claude: row.get(8)?,
            codex: row.get(9)?,
            gemini: row.get(10)?,
            grokbuild: row.get(11)?,
            opencode: row.get(12)?,
            hermes: row.get(13)?,
            pi: false,
            mcode: row.get(17)?,
            kimi: row.get(18)?,
            agy: row.get(19)?,
            omp: false,
            dsh: row.get(20)?,
            copilot: row.get(21)?,
            workbuddy: row.get(22)?,
            codebuddy: row.get(23)?,
            zcode: row.get(24)?,
            qoder: row.get(26)?,
            stepcode: row.get(27)?,
        },
        installed_at: row.get(14)?,
        content_hash: row.get(15)?,
        updated_at: row.get::<_, i64>(16).unwrap_or(0),
    })
}

impl Database {
    // ========== InstalledSkill CRUD ==========

    /// 获取所有已安装的 Skills
    pub fn get_all_installed_skills(&self) -> Result<IndexMap<String, InstalledSkill>, AppError> {
        let conn = lock_conn!(self.conn);
        let mut stmt = conn
            .prepare(&format!("{INSTALLED_SKILL_SELECT} ORDER BY name ASC"))
            .map_err(|e| AppError::Database(e.to_string()))?;

        let skill_iter = stmt
            .query_map([], row_to_installed_skill)
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut skills = IndexMap::new();
        for skill_res in skill_iter {
            let skill = skill_res.map_err(|e| AppError::Database(e.to_string()))?;
            skills.insert(skill.id.clone(), skill);
        }
        Ok(skills)
    }

    /// 获取单个已安装的 Skill
    pub fn get_installed_skill(&self, id: &str) -> Result<Option<InstalledSkill>, AppError> {
        let conn = lock_conn!(self.conn);
        let mut stmt = conn
            .prepare(&format!("{INSTALLED_SKILL_SELECT} WHERE id = ?1"))
            .map_err(|e| AppError::Database(e.to_string()))?;

        let result = stmt.query_row([id], row_to_installed_skill);

        match result {
            Ok(skill) => Ok(Some(skill)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(AppError::Database(e.to_string())),
        }
    }

    /// 保存 Skill（添加或更新）
    pub fn save_skill(&self, skill: &InstalledSkill) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "INSERT OR REPLACE INTO skills
             (id, name, description, directory, repo_owner, repo_name, repo_branch,
              readme_url, enabled_claude, enabled_codex, enabled_gemini, enabled_grokbuild, enabled_opencode, enabled_hermes,
              installed_at, content_hash, updated_at, enabled_mcode, enabled_kimi, enabled_agy, enabled_dsh, enabled_copilot, enabled_workbuddy, enabled_codebuddy, enabled_zcode, repo_host, enabled_qoder, enabled_stepcode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28)",
            params![
                skill.id,
                skill.name,
                skill.description,
                skill.directory,
                skill.repo_owner,
                skill.repo_name,
                skill.repo_branch,
                skill.readme_url,
                skill.apps.claude,
                skill.apps.codex,
                skill.apps.gemini,
                skill.apps.grokbuild,
                skill.apps.opencode,
                skill.apps.hermes,
                skill.installed_at,
                skill.content_hash,
                skill.updated_at,
                skill.apps.mcode,
                skill.apps.kimi,
                skill.apps.agy,
                skill.apps.dsh,
                skill.apps.copilot,
                skill.apps.workbuddy,
                skill.apps.codebuddy,
                skill.apps.zcode,
                skill.repo_host,
                skill.apps.qoder,
                skill.apps.stepcode,
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 仅更新已安装 Skill 的元数据，不修改各应用的启用状态。
    ///
    /// 与 [`Self::save_skill`] 不同，本方法不会插入缺失记录，也不会改写重新安装后的
    /// 新一代记录（`installed_at` 不同）。元数据刷新在全局写锁外扫描目录，期间可能
    /// 与启用状态切换或卸载并发发生，因此调用方必须保留数据库中的 `enabled_*` 字段。
    pub fn update_skill_metadata(&self, skill: &InstalledSkill) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        let affected = conn
            .execute(
                "UPDATE skills
                 SET name = ?1,
                     description = ?2,
                     directory = ?3,
                     repo_owner = ?4,
                     repo_name = ?5,
                     repo_branch = ?6,
                     readme_url = ?7,
                     installed_at = ?8,
                     content_hash = ?9,
                     updated_at = ?10
                 WHERE id = ?11 AND installed_at = ?12",
                params![
                    skill.name,
                    skill.description,
                    skill.directory,
                    skill.repo_owner,
                    skill.repo_name,
                    skill.repo_branch,
                    skill.readme_url,
                    skill.installed_at,
                    skill.content_hash,
                    skill.updated_at,
                    skill.id,
                    skill.installed_at,
                ],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(affected > 0)
    }

    /// 删除 Skill
    pub fn delete_skill(&self, id: &str) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        let affected = conn
            .execute("DELETE FROM skills WHERE id = ?1", params![id])
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(affected > 0)
    }

    /// 清空所有 Skills（用于迁移）
    #[cfg(test)]
    pub fn clear_skills(&self) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute("DELETE FROM skills", [])
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 更新 Skill 的应用启用状态
    pub fn update_skill_apps(&self, id: &str, apps: &SkillApps) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        let affected = conn
            .execute(
                "UPDATE skills SET enabled_claude = ?1, enabled_codex = ?2, enabled_gemini = ?3, enabled_grokbuild = ?4, enabled_opencode = ?5, enabled_hermes = ?6, enabled_mcode = ?8, enabled_kimi = ?9, enabled_agy = ?10, enabled_dsh = ?11, enabled_copilot = ?12, enabled_workbuddy = ?13, enabled_codebuddy = ?14, enabled_zcode = ?15, enabled_qoder = ?16, enabled_stepcode = ?17 WHERE id = ?7",
                params![apps.claude, apps.codex, apps.gemini, apps.grokbuild, apps.opencode, apps.hermes, id, apps.mcode, apps.kimi, apps.agy, apps.dsh, apps.copilot, apps.workbuddy, apps.codebuddy, apps.zcode, apps.qoder, apps.stepcode],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(affected > 0)
    }

    /// 更新 Skill 的内容哈希和更新时间
    pub fn update_skill_hash(
        &self,
        id: &str,
        content_hash: &str,
        updated_at: i64,
    ) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        let affected = conn
            .execute(
                "UPDATE skills SET content_hash = ?1, updated_at = ?2 WHERE id = ?3",
                params![content_hash, updated_at, id],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(affected > 0)
    }

    // ========== SkillRepo CRUD（保持原有） ==========

    /// 获取所有 Skill 仓库
    pub fn get_skill_repos(&self) -> Result<Vec<SkillRepo>, AppError> {
        let conn = lock_conn!(self.conn);
        let mut stmt = conn
            .prepare(
                "SELECT owner, name, branch, enabled, host FROM skill_repos ORDER BY owner ASC, name ASC",
            )
            .map_err(|e| AppError::Database(e.to_string()))?;

        let repo_iter = stmt
            .query_map([], |row| {
                Ok(SkillRepo {
                    host: row.get(4)?,
                    owner: row.get(0)?,
                    name: row.get(1)?,
                    branch: row.get(2)?,
                    enabled: row.get(3)?,
                })
            })
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut repos = Vec::new();
        for repo_res in repo_iter {
            repos.push(repo_res.map_err(|e| AppError::Database(e.to_string()))?);
        }
        Ok(repos)
    }

    /// 保存 Skill 仓库
    pub fn save_skill_repo(&self, repo: &SkillRepo) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "INSERT OR REPLACE INTO skill_repos (owner, name, branch, enabled, host) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![repo.owner, repo.name, repo.branch, repo.enabled, repo.host],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 当仓库配置分支仍为发现启动时的哨兵值（空串或 HEAD）且同主机/仍启用时，回写解析出的真实分支。
    pub fn update_skill_repo_branch(
        &self,
        host: &str,
        owner: &str,
        name: &str,
        expected_branch: &str,
        resolved_branch: &str,
    ) -> Result<bool, AppError> {
        let conn = lock_conn!(self.conn);
        let affected = conn
            .execute(
                "UPDATE skill_repos SET branch = ?1 WHERE host = ?2 AND owner = ?3 AND name = ?4 AND branch = ?5 AND enabled = 1",
                params![resolved_branch, host, owner, name, expected_branch],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(affected > 0)
    }

    /// 删除 Skill 仓库
    pub fn delete_skill_repo(&self, owner: &str, name: &str) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "DELETE FROM skill_repos WHERE owner = ?1 AND name = ?2",
            params![owner, name],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    /// 初始化默认的 Skill 仓库（启动时调用，补充缺失的默认仓库）
    pub fn init_default_skill_repos(&self) -> Result<usize, AppError> {
        // 获取已有仓库列表
        let existing = self.get_skill_repos()?;
        let existing_keys: std::collections::HashSet<(String, String)> = existing
            .iter()
            .map(|r| (r.owner.clone(), r.name.clone()))
            .collect();

        // 获取默认仓库列表
        let default_store = crate::services::skill::SkillStore::default();
        let mut count = 0;

        // 仅插入缺失的默认仓库
        for repo in &default_store.repos {
            let key = (repo.owner.clone(), repo.name.clone());
            if !existing_keys.contains(&key) {
                self.save_skill_repo(repo)?;
                count += 1;
                log::info!("补充默认 Skill 仓库: {}/{}", repo.owner, repo.name);
            }
        }

        if count > 0 {
            log::info!("补充默认 Skill 仓库完成，新增 {count} 个");
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_config::AppType;
    use rusqlite::Connection;
    use std::sync::Mutex;

    #[test]
    fn init_default_skill_repos_seeds_once() {
        let conn = Connection::open_in_memory().expect("open memory db");
        Database::create_tables_on_conn(&conn).expect("create tables");
        Database::apply_schema_migrations_on_conn(&conn).expect("apply migrations");

        let db = Database {
            log_count_cache: std::sync::Arc::new(Mutex::new(None)),
            conn: std::sync::Arc::new(Mutex::new(conn)),
            read_cache: Default::default(),
            route_revisions: Default::default(),
        };

        let expected = crate::services::skill::SkillStore::default().repos.len();

        assert!(db.get_skill_repos().expect("initial repos").is_empty());

        let inserted = db
            .init_default_skill_repos()
            .expect("seed default skill repos");
        assert_eq!(inserted, expected);
        assert_eq!(db.get_skill_repos().expect("seeded repos").len(), expected);

        let inserted_again = db
            .init_default_skill_repos()
            .expect("seed default skill repos again");
        assert_eq!(inserted_again, 0);
        assert_eq!(
            db.get_skill_repos().expect("repos after reseed").len(),
            expected
        );
    }

    fn skill(id: &str, name: &str, apps: SkillApps) -> InstalledSkill {
        InstalledSkill {
            id: id.to_string(),
            name: name.to_string(),
            description: Some(format!("{name} description")),
            directory: format!("{name}-directory"),
            repo_host: None,
            repo_owner: Some("owner".to_string()),
            repo_name: Some("repo".to_string()),
            repo_branch: Some("main".to_string()),
            readme_url: Some(format!("https://example.com/{name}")),
            apps,
            installed_at: 1,
            content_hash: Some(format!("{name}-hash")),
            updated_at: 2,
        }
    }

    #[test]
    fn repo_and_skill_hosts_round_trip() {
        let db = Database::memory().expect("memory db");

        db.save_skill_repo(&SkillRepo {
            host: "gitlab.example.com:8443".to_string(),
            owner: "group/subgroup".to_string(),
            name: "skills".to_string(),
            branch: "main".to_string(),
            enabled: true,
        })
        .expect("save gitlab repo");
        let repos = db.get_skill_repos().expect("get repos");
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].host, "gitlab.example.com:8443");
        assert_eq!(repos[0].owner, "group/subgroup");

        let mut gitlab_skill = skill("group/subgroup/skills:demo", "demo", SkillApps::default());
        gitlab_skill.repo_host = Some("gitlab.example.com:8443".to_string());
        db.save_skill(&gitlab_skill).expect("save gitlab skill");
        db.save_skill(&skill("owner/repo:plain", "plain", SkillApps::default()))
            .expect("save github skill");

        let stored = db.get_all_installed_skills().expect("get skills");
        assert_eq!(
            stored[&gitlab_skill.id].repo_host.as_deref(),
            Some("gitlab.example.com:8443")
        );
        assert_eq!(stored["owner/repo:plain"].repo_host, None);
        assert_eq!(
            db.get_installed_skill(&gitlab_skill.id)
                .expect("get skill")
                .expect("skill exists")
                .repo_host
                .as_deref(),
            Some("gitlab.example.com:8443")
        );
    }

    /// 发现时把哨兵分支（HEAD）解析出的真实分支回写：只改同主机、仍是哨兵值且启用的那一行。
    #[test]
    fn update_skill_repo_branch_only_rewrites_matching_sentinel_rows() {
        let db = Database::memory().expect("memory db");
        let repo = |host: &str, branch: &str, enabled: bool| SkillRepo {
            host: host.to_string(),
            owner: "owner".to_string(),
            name: "repo".to_string(),
            branch: branch.to_string(),
            enabled,
        };

        db.save_skill_repo(&repo("github.com", "HEAD", true))
            .expect("save repo");
        // 主机不对、哨兵值已变都不改
        assert!(!db
            .update_skill_repo_branch("gitlab.example.com", "owner", "repo", "HEAD", "trunk")
            .expect("update"));
        assert!(!db
            .update_skill_repo_branch("github.com", "owner", "repo", "", "trunk")
            .expect("update"));
        assert!(db
            .update_skill_repo_branch("github.com", "owner", "repo", "HEAD", "trunk")
            .expect("update"));
        assert_eq!(db.get_skill_repos().expect("repos")[0].branch, "trunk");

        // 停用的仓库不回写
        db.save_skill_repo(&repo("github.com", "HEAD", false))
            .expect("save disabled repo");
        assert!(!db
            .update_skill_repo_branch("github.com", "owner", "repo", "HEAD", "trunk")
            .expect("update"));
        assert_eq!(db.get_skill_repos().expect("repos")[0].branch, "HEAD");
    }

    #[test]
    fn update_skill_metadata_preserves_enabled_apps() {
        let db = Database::memory().expect("memory db");
        let installed_apps = SkillApps::only(&AppType::Codex);
        let original = skill("owner/repo:skill", "original", installed_apps.clone());
        db.save_skill(&original).expect("seed skill");

        let mut candidate = skill(&original.id, "updated", SkillApps::only(&AppType::Claude));
        candidate.repo_branch = Some("next".to_string());
        candidate.updated_at = 42;

        assert!(db
            .update_skill_metadata(&candidate)
            .expect("update metadata"));

        let stored = db
            .get_installed_skill(&original.id)
            .expect("query skill")
            .expect("skill remains installed");
        assert_eq!(stored.name, candidate.name);
        assert_eq!(stored.description, candidate.description);
        assert_eq!(stored.directory, candidate.directory);
        assert_eq!(stored.repo_branch, candidate.repo_branch);
        assert_eq!(stored.readme_url, candidate.readme_url);
        assert_eq!(stored.content_hash, candidate.content_hash);
        assert_eq!(stored.updated_at, candidate.updated_at);
        assert_eq!(stored.apps, installed_apps);
    }

    #[test]
    fn update_skill_metadata_does_not_insert_missing_skill() {
        let db = Database::memory().expect("memory db");
        let candidate = skill(
            "owner/repo:missing",
            "missing",
            SkillApps::only(&AppType::Claude),
        );

        assert!(!db
            .update_skill_metadata(&candidate)
            .expect("missing update is not an error"));
        assert!(db
            .get_installed_skill(&candidate.id)
            .expect("query skill")
            .is_none());
    }

    #[test]
    fn update_skill_metadata_does_not_touch_reinstalled_generation() {
        let db = Database::memory().expect("memory db");
        let stale_update = skill(
            "owner/repo:skill",
            "stale-update",
            SkillApps::only(&AppType::Claude),
        );

        let mut reinstalled = skill(
            &stale_update.id,
            "reinstalled",
            SkillApps::only(&AppType::Gemini),
        );
        reinstalled.installed_at = stale_update.installed_at + 1;
        db.save_skill(&reinstalled).expect("seed reinstalled skill");

        assert!(!db
            .update_skill_metadata(&stale_update)
            .expect("stale generation update is not an error"));

        let stored = db
            .get_installed_skill(&reinstalled.id)
            .expect("query skill")
            .expect("reinstalled generation remains");
        assert_eq!(stored.name, reinstalled.name);
        assert_eq!(stored.installed_at, reinstalled.installed_at);
        assert_eq!(stored.apps, reinstalled.apps);
    }
}
