//! 更新检测：目录哈希、检查与执行更新。

use super::update_fetch::{CheckedRepo, FetchedRepo, RemoteHashes};
use super::*;
use futures::StreamExt;

impl SkillService {
    /// 计算目录内容的 SHA-256 哈希
    ///
    /// 递归遍历目录下所有非隐藏文件，按相对路径字典序排列，
    /// 将 "相对路径\0内容\0" 逐文件 feed 给同一个 hasher。
    /// Python 字节码（`__pycache__/`、`*.pyc`）不计入，见 `collect_files_for_hash`。
    pub fn compute_dir_hash(dir: &Path) -> Result<String> {
        Self::compute_dir_hash_with(dir, true)
    }

    /// 旧版算法：字节码也计入。库里在 #7772 修复前保存的 content_hash 是用它
    /// 算的；只给 check_updates 识别并迁移这类旧缓存用。
    pub(super) fn compute_legacy_dir_hash(dir: &Path) -> Result<String> {
        Self::compute_dir_hash_with(dir, false)
    }

    pub(super) fn compute_dir_hash_with(dir: &Path, skip_bytecode: bool) -> Result<String> {
        use sha2::{Digest, Sha256};

        let mut files: Vec<PathBuf> = Vec::new();
        Self::collect_files_for_hash(dir, dir, skip_bytecode, &mut files)?;
        files.sort();

        let mut hasher = Sha256::new();
        for file_path in &files {
            let relative = file_path.strip_prefix(dir).unwrap_or(file_path);
            let rel_str = relative.to_string_lossy().replace('\\', "/");
            hasher.update(rel_str.as_bytes());
            hasher.update(b"\0");
            let content = fs::read(file_path)
                .with_context(|| format!("读取文件失败: {}", file_path.display()))?;
            hasher.update(&content);
            hasher.update(b"\0");
        }

        Ok(format!("{:x}", hasher.finalize()))
    }

    /// 递归收集目录下所有非隐藏文件。
    ///
    /// `__pycache__/` 目录与 `*.pyc` 文件是 Python 运行/导入时生成的字节码缓存，
    /// 不属于 Skill 自身内容；只跑一遍 Skill（不修改任何源文件）就会让目录哈希
    /// 发生变化，结果是 Skill 会被报为「有更新」，用户点更新又会触发整目录替
    /// 换（见 #7772）。忽略这两类条目后，运行 Skill 不再影响哈希。
    #[allow(clippy::only_used_in_recursion)]
    pub(super) fn collect_files_for_hash(
        base: &Path,
        current: &Path,
        skip_bytecode: bool,
        files: &mut Vec<PathBuf>,
    ) -> Result<()> {
        let _ = base;
        let entries = fs::read_dir(current)
            .with_context(|| format!("读取目录失败: {}", current.display()))?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                if skip_bytecode && name == "__pycache__" {
                    continue;
                }
                Self::collect_files_for_hash(base, &path, skip_bytecode, files)?;
            } else {
                if skip_bytecode && name.ends_with(".pyc") {
                    continue;
                }
                files.push(path);
            }
        }
        Ok(())
    }

    /// Pi copy 部署的破坏性操作需要比较完整目录树，不能沿用更新检测哈希：
    /// 隐藏文件、空目录或文件类型变化都意味着用户已修改原生目录。
    /// 但运行 Python 类 Skill 生成的普通字节码缓存（`*.pyc` 普通文件与仅含 `*.pyc`
    /// 普通文件的 `__pycache__` 真实目录）不属于用户改动，需容忍（同 #7772），同时保留对
    /// `__pycache__` 内非 `.pyc` 文件、子目录及同名符号链接/目录联接的保护。
    pub(super) fn compute_pi_deployment_hash(dir: &Path) -> Result<String> {
        use sha2::{Digest, Sha256};

        let mut entries = Vec::new();
        Self::collect_tree_entries(dir, &mut entries)?;
        entries.sort();

        let mut hasher = Sha256::new();
        for path in entries {
            let relative = path.strip_prefix(dir).unwrap_or(&path);
            hasher.update(relative.to_string_lossy().replace('\\', "/").as_bytes());
            hasher.update(b"\0");

            let metadata = fs::symlink_metadata(&path)?;
            let file_type = metadata.file_type();
            if file_type.is_symlink() {
                hasher.update(b"link\0");
                hasher.update(fs::read_link(&path)?.to_string_lossy().as_bytes());
            } else if file_type.is_dir() {
                hasher.update(b"dir\0");
            } else if file_type.is_file() {
                hasher.update(b"file\0");
                hasher.update(fs::read(&path)?);
            } else {
                hasher.update(b"other\0");
            }
            hasher.update(b"\0");
        }

        Ok(format!("{:x}", hasher.finalize()))
    }

    fn is_pure_pycache_dir(dir: &Path) -> Result<bool> {
        for entry in
            fs::read_dir(dir).with_context(|| format!("读取目录失败: {}", dir.display()))?
        {
            let entry = entry?;
            let name = entry.file_name();
            if !entry.file_type()?.is_file()
                || !name.to_str().is_some_and(|text| text.ends_with(".pyc"))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn collect_tree_entries(current: &Path, entries: &mut Vec<PathBuf>) -> Result<()> {
        for entry in
            fs::read_dir(current).with_context(|| format!("读取目录失败: {}", current.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            let name = entry.file_name();
            // 仅忽略普通 Python 字节码缓存文件，目录或符号链接同名条目仍参与校验。
            if file_type.is_file() && name.to_str().is_some_and(|text| text.ends_with(".pyc")) {
                continue;
            }
            // 仅当 `__pycache__` 是真实目录且内部只含普通 `*.pyc` 文件时忽略；
            // 若里面存在用户文件、子目录或符号链接，则保留整个目录参与归属校验。
            if file_type.is_dir() && name == "__pycache__" && Self::is_pure_pycache_dir(&path)? {
                continue;
            }
            entries.push(path.clone());
            if file_type.is_dir() {
                Self::collect_tree_entries(&path, entries)?;
            }
        }
        Ok(())
    }

    pub(super) fn local_hash_for_update_check(
        ssot_dir: &Path,
        raw_directory: &str,
        cached_hash: Option<&str>,
    ) -> Option<(String, bool)> {
        let directory = match Self::require_valid_directory(raw_directory) {
            Ok(directory) => directory,
            Err(err) => {
                log::warn!("Skill directory 非法，跳过本地目录检查: {err}");
                return cached_hash.map(|hash| (hash.to_string(), false));
            }
        };
        let local_dir = ssot_dir.join(directory);
        if !local_dir.exists() {
            return None;
        }
        if let Some(hash) = cached_hash {
            return Some((hash.to_string(), false));
        }
        Self::compute_dir_hash(&local_dir)
            .ok()
            .map(|hash| (hash, true))
    }

    /// 库里缓存的哈希是否是该远端目录按旧算法（字节码计入）算出的值。
    ///
    /// 上游仓库自带 `.pyc` / `__pycache__` 时，#7772 修复前安装的 Skill 缓存的
    /// 是旧算法的哈希，与新算法的远端哈希必然不等；不识别就会对未变化的
    /// Skill 误报「有更新」，用户点更新又是一次整目录替换。远端不含字节码时
    /// 新旧算法结果相同，前面的相等比较已经放行，不会走到这里。
    pub(super) fn is_legacy_hash_of(cached_hash: &str, remote_dir: &Path) -> bool {
        Self::compute_legacy_dir_hash(remote_dir).is_ok_and(|legacy| legacy == cached_hash)
    }

    /// 检查更新，并逐仓库报告没读到的仓库（下载失败 / 超时 / 扫描失败）。
    /// 远端提交没变的仓库沿用上次算好的哈希，不重新下载；传了 `skill_ids` 只查这些。
    pub async fn check_updates_report(
        &self,
        db: &Arc<Database>,
        skill_ids: Option<&[String]>,
    ) -> Result<SkillUpdateCheckResult> {
        let skills = db.get_all_installed_skills()?;
        let mut updates = Vec::new();
        let mut failures = Vec::new();

        // 按 (host, owner, name, branch) 分组
        let mut repo_groups: HashMap<RepoCacheKey, Vec<InstalledSkill>> = HashMap::new();

        for skill in skills.into_values() {
            let (owner, name) = match (&skill.repo_owner, &skill.repo_name) {
                (Some(o), Some(n)) => (o.clone(), n.clone()),
                _ => continue,
            };
            let host = skill.repo_host.clone().unwrap_or_else(default_repo_host);
            let branch = skill
                .repo_branch
                .clone()
                .unwrap_or_else(|| "main".to_string());
            repo_groups
                .entry((host, owner, name, branch))
                .or_default()
                .push(skill);
        }

        if let Some(skill_ids) = skill_ids {
            repo_groups.retain(|_, skills| skills.iter().any(|s| skill_ids.contains(&s.id)));
        }

        let ssot_dir = Self::get_ssot_dir()?;
        let mut checked_repos = Self::load_checked_repos();
        let mut fetches = self.fetch_repo_groups(repo_groups, &checked_repos);

        while let Some((key, repo, group_skills, fetched)) = fetches.next().await {
            let (owner, name) = (&repo.owner, &repo.name);
            let snapshot = match fetched {
                Ok(FetchedRepo::Changed(snapshot)) => snapshot,
                Ok(FetchedRepo::Unchanged(remote_hashes)) => {
                    updates.extend(Self::updates_from_known_hashes(
                        &ssot_dir,
                        &group_skills,
                        &remote_hashes,
                    ));
                    continue;
                }
                Err(e) => {
                    log::warn!("检查更新时下载 {}/{} 失败: {e}", owner, name);
                    failures.push(Self::repo_failure(&repo, e.to_string()));
                    continue;
                }
            };
            let temp_dir = snapshot.temp_dir.path();
            let mut remote_hashes: RemoteHashes = group_skills
                .iter()
                .map(|skill| (skill.id.clone(), None))
                .collect();
            let mut all_hashed = true;
            let known_updates = updates.len();

            // 扫描仓库中的所有 Skill 目录
            let mut remote_skills: Vec<DiscoverableSkill> = Vec::new();
            if let Err(e) = self.scan_dir_recursive(temp_dir, temp_dir, &repo, &mut remote_skills) {
                // 扫到一半失败：已扫到的照常比对，但如实报告这个仓库可能不完整
                log::warn!("检查更新时扫描 {}/{} 失败: {e}", owner, name);
                failures.push(Self::repo_failure(&repo, e.to_string()));
                all_hashed = false;
            }

            // Remote I/O is complete. Stabilize the local DB + SSOT while hashes
            // are read and any missing hash metadata is backfilled.
            let _state_guard = skill_state_read_guard();

            for skill in &group_skills {
                let remote_match = Self::find_remote_skill_for_install(
                    &remote_skills,
                    &skill.directory,
                    skill.readme_url.as_deref(),
                );
                let remote_skill_dir = match remote_match {
                    Some(rs) => match Self::resolve_skill_source_dir(temp_dir, &rs.directory) {
                        Some(path) => path,
                        None => continue,
                    },
                    None => continue,
                };

                let remote_hash = match Self::compute_dir_hash(&remote_skill_dir) {
                    Ok(h) => h,
                    Err(e) => {
                        log::warn!("计算远程哈希失败 {}: {e}", skill.id);
                        all_hashed = false;
                        continue;
                    }
                };
                remote_hashes.insert(skill.id.clone(), Some(remote_hash.clone()));

                let local_hash = match Self::local_hash_for_update_check(
                    &ssot_dir,
                    &skill.directory,
                    skill.content_hash.as_deref(),
                ) {
                    Some((h, freshly_computed)) => {
                        if freshly_computed {
                            let _ = db.update_skill_hash(&skill.id, &h, 0);
                            Some(h)
                        } else if h != remote_hash && Self::is_legacy_hash_of(&h, &remote_skill_dir)
                        {
                            // 旧版缓存（字节码计入）与上游一致：迁移成新算法的
                            // 值，不报「有更新」；更新时间保持原值。
                            let _ = db.update_skill_hash(&skill.id, &remote_hash, skill.updated_at);
                            Some(remote_hash.clone())
                        } else {
                            Some(h)
                        }
                    }
                    None => None,
                };

                if local_hash.as_deref() != Some(&remote_hash) {
                    updates.push(SkillUpdateInfo {
                        id: skill.id.clone(),
                        name: skill.name.clone(),
                        current_hash: local_hash,
                        remote_hash,
                    });
                }
            }

            if updates.len() == known_updates {
                self.update_fetch.forget_archive(&key);
            }
            if let (true, Some(commit_sha)) = (all_hashed, snapshot.commit_sha) {
                checked_repos.insert(
                    key,
                    CheckedRepo {
                        commit_sha,
                        remote_hashes,
                    },
                );
                Self::save_checked_repos(&checked_repos);
            }
        }
        if let Some(skill_ids) = skill_ids {
            updates.retain(|update| skill_ids.contains(&update.id));
        }

        // 分组用的是 HashMap，排一下让结果稳定
        failures.sort_by(|a: &SkillRepoFailure, b| (&a.owner, &a.name).cmp(&(&b.owner, &b.name)));
        Ok(SkillUpdateCheckResult { updates, failures })
    }

    pub(super) fn repo_failure(repo: &SkillRepo, error: String) -> SkillRepoFailure {
        SkillRepoFailure {
            owner: repo.owner.clone(),
            name: repo.name.clone(),
            branch: repo.branch.clone(),
            error,
        }
    }

    pub(super) fn download_timeout_error(repo: &SkillRepo) -> String {
        let seconds = DOWNLOAD_TOTAL_TIMEOUT.as_secs().to_string();
        format_skill_error(
            "DOWNLOAD_TIMEOUT",
            &[
                ("owner", &repo.owner),
                ("name", &repo.name),
                ("timeout", &seconds),
            ],
            Some("checkNetwork"),
        )
    }

    /// 下载仓库并套上总时长上限。停滞判定在 `download_and_extract` 里逐块做，
    /// 这里只兜底「一直有零星数据却始终下不完」这种不该无限挂着的情况。
    pub(super) async fn download_repo_bounded(
        &self,
        repo: &SkillRepo,
    ) -> Result<(tempfile::TempDir, String)> {
        timeout(DOWNLOAD_TOTAL_TIMEOUT, self.download_repo(repo))
            .await
            .map_err(|_| anyhow!(Self::download_timeout_error(repo)))?
    }

    /// 更新单个 Skill（重新下载并替换本地文件）
    pub async fn update_skill(&self, db: &Arc<Database>, skill_id: &str) -> Result<InstalledSkill> {
        let skill = db
            .get_installed_skill(skill_id)?
            .ok_or_else(|| anyhow!("Skill not found: {skill_id}"))?;
        Self::require_valid_directory(&skill.directory)?;

        let (owner, name, branch) = match (&skill.repo_owner, &skill.repo_name) {
            (Some(owner), Some(name)) => (
                owner.clone(),
                name.clone(),
                skill
                    .repo_branch
                    .clone()
                    .unwrap_or_else(|| "main".to_string()),
            ),
            _ => return Err(anyhow!("Cannot update local skill: {skill_id}")),
        };

        let host = skill.repo_host.clone().unwrap_or_else(default_repo_host);
        let repo = SkillRepo {
            host: host.clone(),
            owner: owner.clone(),
            name: name.clone(),
            branch: branch.clone(),
            enabled: true,
        };

        let ssot_dir = Self::get_ssot_dir()?;
        let (temp_guard, used_branch) = self.fetch_repo_for_update(&repo).await?;
        let temp_dir = temp_guard.path();

        let mut remote_skills = Vec::new();
        let _ = self.scan_dir_recursive(temp_dir, temp_dir, &repo, &mut remote_skills);

        let remote_match = Self::find_remote_skill_for_install(
            &remote_skills,
            &skill.directory,
            skill.readme_url.as_deref(),
        )
        .ok_or_else(|| {
            anyhow!(format_skill_error(
                "SKILL_DIR_NOT_FOUND",
                &[("path", &skill.directory)],
                Some("checkRepoUrl"),
            ))
        })?;

        let source = temp_dir.join(&remote_match.directory);
        if !source.exists() {
            return Err(anyhow!(format_skill_error(
                "SKILL_DIR_NOT_FOUND",
                &[("path", &source.display().to_string())],
                Some("checkRepoUrl"),
            )));
        }

        let canonical_temp = temp_dir
            .canonicalize()
            .unwrap_or_else(|_| temp_dir.to_path_buf());
        let resolved_doc_path = source
            .canonicalize()
            .ok()
            .and_then(|source| Self::doc_path_for_source(&canonical_temp, &source));

        // Network I/O is complete. Revalidate the installation generation before mutation.
        let _state_guard = skill_state_write_guard();
        let current_skill = db
            .get_installed_skill(&skill.id)?
            .ok_or_else(|| anyhow!("Skill was uninstalled while update was downloading"))?;
        if current_skill.directory != skill.directory
            || current_skill.repo_host != skill.repo_host
            || current_skill.repo_owner != skill.repo_owner
            || current_skill.repo_name != skill.repo_name
            || current_skill.repo_branch != skill.repo_branch
            || current_skill.installed_at != skill.installed_at
        {
            return Err(anyhow!(
                "Skill installation changed while update was downloading; please retry"
            ));
        }
        // Pi、Oh My Pi 没有数据库列，按原生目录是否存在现算。
        let mut skill = current_skill;
        skill.apps.pi = Self::skill_exists_in_app(&skill.directory, &AppType::Pi);
        skill.apps.omp = Self::skill_exists_in_app(&skill.directory, &AppType::Omp);

        // 改动 SSOT 之前核对 Pi 一类应用目录里的同名条目：受管副本的哈希要和替换前的
        // SSOT 比，替换之后就分不清是旧副本还是用户改过的目录了。
        let dest = ssot_dir.join(&skill.directory);
        let mut deployments = Vec::new();
        for app in [
            AppType::Pi,
            AppType::Mcode,
            AppType::Agy,
            AppType::Kimi,
            AppType::Dsh,
            AppType::Omp,
            AppType::Copilot,
            AppType::WorkBuddy,
            AppType::Codebuddy,
            AppType::StepCode,
        ] {
            // 停用的应用不碰它的目录，重新启用时 `sync_to_app` 再补
            if skill.apps.is_enabled_for(&app) && Feature::Skills.enabled_for(&app) {
                let destination = Self::get_app_skills_dir(&app)?.join(&skill.directory);
                if let Some(deployment) =
                    Self::inspect_update_destination(&app, &dest, &destination, &skill.directory)?
                {
                    deployments.push((destination, deployment, app));
                }
            }
        }

        // 备份旧文件
        if let Err(e) = Self::create_uninstall_backup(&skill) {
            log::warn!("更新前备份 Skill {} 失败: {e}", skill.directory);
        }

        Self::replace_dir_staged(&source, &dest)?;

        let new_hash = Self::compute_dir_hash(&dest).ok();
        let skill_md = dest.join("SKILL.md");
        let (new_name, new_description) = Self::read_skill_name_desc(&skill_md, &skill.directory);

        let doc_path = Self::choose_doc_path(
            resolved_doc_path,
            skill.readme_url.as_deref(),
            &skill.directory,
        );
        let readme_url = Self::build_skill_doc_url(
            self.known_platform(&host),
            &host,
            &owner,
            &name,
            &used_branch,
            &doc_path,
        );

        let updated_skill = InstalledSkill {
            id: skill.id.clone(),
            name: new_name,
            description: new_description,
            directory: skill.directory.clone(),
            repo_host: skill.repo_host.clone(),
            repo_owner: skill.repo_owner.clone(),
            repo_name: skill.repo_name.clone(),
            repo_branch: Some(used_branch),
            readme_url,
            apps: skill.apps.clone(),
            installed_at: skill.installed_at,
            content_hash: new_hash,
            updated_at: chrono::Utc::now().timestamp(),
        };

        db.save_skill(&updated_skill)?;

        for (destination, deployment, app) in &deployments {
            if let Err(err) = Self::refresh_pi_skill_destination(
                &dest,
                destination,
                &updated_skill.directory,
                deployment,
                app,
            ) {
                log::warn!("刷新 {:?} 中更新后的 Skill 失败: {err}", app);
            }
        }

        for app in updated_skill.apps.enabled_apps() {
            // Pi / Omp 只刷新上面核对过的受管条目；其余 Pi 一类应用核对过的也已刷新，
            // 只有目录里还没有这个 Skill 的才走普通同步（Step Code 里跳过的用户同名条目，
            // 普通同步也会拒绝覆盖，只记日志）。
            if matches!(app, AppType::Pi | AppType::Omp)
                || deployments
                    .iter()
                    .any(|(_, _, refreshed)| *refreshed == app)
            {
                continue;
            }
            if let Err(err) = Self::sync_to_app_dir(&updated_skill.directory, &app) {
                log::warn!("同步更新后的 Skill 到 {:?} 失败: {err}", app);
            }
        }

        log::info!("Skill {} 更新成功", updated_skill.name);
        Ok(updated_skill)
    }

    /// 更新时检查一个应用目录里的同名条目。Pi / Omp / Step Code 的技能目录常由它们自己管理，同名
    /// 条目可能是指向别处（如 `~/.agents/skills/`）的软链或用户自己的目录：这类条目不归
    /// CC Switch，跳过不刷新，其余应用照常更新，而不是让整个更新失败（#6675）。其他应用
    /// 仍按原规则拒绝。
    pub(super) fn inspect_update_destination(
        app: &AppType,
        source: &Path,
        destination: &Path,
        directory: &str,
    ) -> Result<Option<PiSkillDeployment>> {
        match Self::inspect_pi_skill_destination(source, destination, directory, app) {
            Err(error) if matches!(app, AppType::Pi | AppType::Omp | AppType::StepCode) => {
                log::warn!(
                    "跳过更新 {:?} 中不受 CC Switch 管理的同名 Skill {}: {error}",
                    app,
                    destination.display()
                );
                Ok(None)
            }
            other => other,
        }
    }

    /// Copy `source` into a sibling staging directory first and only then swap it
    /// in for `dest`, so a copy that fails part-way (I/O error, permissions, path
    /// length) leaves the installed skill untouched instead of deleting it (#9521).
    pub(super) fn replace_dir_staged(source: &Path, dest: &Path) -> Result<()> {
        let parent = dest.parent().context("Skill destination has no parent")?;
        fs::create_dir_all(parent)?;
        let staging = tempfile::Builder::new()
            .prefix(".skill-update-")
            .tempdir_in(parent)?;
        let replacement = staging.path().join("new");
        Self::copy_dir_recursive(source, &replacement)?;

        let previous = staging.path().join("old");
        let existed = dest.exists() || Self::is_symlink(dest);
        if existed {
            fs::rename(dest, &previous)?;
        }
        if let Err(error) = fs::rename(&replacement, dest) {
            if existed {
                if let Err(restore_error) = fs::rename(&previous, dest) {
                    let kept = staging.keep();
                    return Err(anyhow!(
                        "{error}; restoring the previous skill failed: {restore_error}; previous copy kept at {}",
                        kept.join("old").display()
                    ));
                }
            }
            return Err(error.into());
        }
        // The new copy is in place; a leftover staging dir is hidden from skill
        // scans, so failing to delete it only warrants a warning.
        let staging_path = staging.path().to_path_buf();
        if let Err(error) = staging.close() {
            log::warn!(
                "Skill updated, but removing staging dir {} failed: {error}",
                staging_path.display()
            );
        }
        Ok(())
    }

    /// 为本地 Skill（无仓库来源）刷新过期元数据（name/description/content_hash）。
    ///
    /// 手动编辑 SSOT 目录下的 SKILL.md 后，数据库元数据仍是安装时的快照，
    /// 技能列表会一直显示旧描述（issue #7848）。按 content_hash 失配检测
    /// 本地文件变化并回写重新解析的结果。仓库 Skill 不在此处理：其哈希
    /// 语义由 check_updates / update_skill 管理，重算会干扰远端更新比对。
    ///
    /// 目录哈希可能很慢，因此只在快照技能列表时短暂持有读锁，扫描本身不占
    /// 全局写锁（否则技能开关等同步命令会一直等扫描结束）；写回时再短持写锁，
    /// 重新读取并核对安装代次、目录与旧哈希，避免覆盖扫描期间的并发更新。
    pub fn refresh_local_skill_metadata(db: &Arc<Database>) -> Result<usize> {
        let ssot_dir = Self::get_ssot_dir()?;
        let candidates = Self::collect_local_skill_metadata_candidates(&ssot_dir, db)?;
        if candidates.is_empty() {
            return Ok(0);
        }

        let _state_guard = skill_state_write_guard();
        // 等待写锁期间可能发生了 SSOT 迁移；旧目录上的扫描结果不能写回。
        if Self::get_ssot_dir()?.as_path() != ssot_dir {
            return Ok(0);
        }
        Self::apply_local_skill_metadata_candidates(db, candidates)
    }

    #[cfg(test)]
    pub(super) fn refresh_local_skill_metadata_in(
        ssot_dir: &Path,
        db: &Arc<Database>,
    ) -> Result<usize> {
        let candidates = Self::collect_local_skill_metadata_candidates(ssot_dir, db)?;
        if candidates.is_empty() {
            return Ok(0);
        }
        let _state_guard = skill_state_write_guard();
        Self::apply_local_skill_metadata_candidates(db, candidates)
    }

    pub(super) fn collect_local_skill_metadata_candidates(
        ssot_dir: &Path,
        db: &Arc<Database>,
    ) -> Result<Vec<LocalSkillMetadataCandidate>> {
        let skills = {
            let _state_guard = skill_state_read_guard();
            db.get_all_installed_skills()?
        };
        let mut candidates = Vec::new();

        for skill in skills.into_values() {
            if skill.repo_owner.is_some() {
                continue;
            }
            let directory = match Self::require_valid_directory(&skill.directory) {
                Ok(d) => d,
                Err(err) => {
                    log::warn!("Skill directory 非法，跳过元数据刷新: {err}");
                    continue;
                }
            };
            let local_dir = ssot_dir.join(&directory);
            let skill_md = local_dir.join("SKILL.md");
            if !skill_md.is_file() {
                continue;
            }
            let new_hash = match Self::compute_dir_hash(&local_dir) {
                Ok(h) => h,
                Err(err) => {
                    log::warn!("计算 Skill {directory} 哈希失败，跳过元数据刷新: {err}");
                    continue;
                }
            };
            if skill.content_hash.as_deref() == Some(new_hash.as_str()) {
                continue;
            }
            let (new_name, new_description) = Self::read_skill_name_desc(&skill_md, &directory);
            candidates.push(LocalSkillMetadataCandidate {
                id: skill.id,
                directory,
                installed_at: skill.installed_at,
                previous_hash: skill.content_hash,
                name: new_name,
                description: new_description,
                new_hash,
            });
        }

        Ok(candidates)
    }

    /// 调用方必须持有 [`skill_state_write_guard`]。
    pub(super) fn apply_local_skill_metadata_candidates(
        db: &Arc<Database>,
        candidates: Vec<LocalSkillMetadataCandidate>,
    ) -> Result<usize> {
        let mut refreshed = 0;
        for candidate in candidates {
            let Some(mut skill) = db.get_installed_skill(&candidate.id)? else {
                continue;
            };
            if skill.installed_at != candidate.installed_at
                || skill.directory != candidate.directory
                || skill.repo_owner.is_some()
                || skill.content_hash != candidate.previous_hash
            {
                continue;
            }
            skill.name = candidate.name;
            skill.description = candidate.description;
            skill.content_hash = Some(candidate.new_hash);
            skill.updated_at = chrono::Utc::now().timestamp();
            if db.update_skill_metadata(&skill)? {
                refreshed += 1;
                log::info!("已刷新本地 Skill {} 的过期元数据", candidate.directory);
            }
        }
        Ok(refreshed)
    }
}
