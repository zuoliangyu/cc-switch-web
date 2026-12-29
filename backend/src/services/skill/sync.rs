//! 把 SSOT 里的技能同步（链接或复制）到各应用目录，及从应用目录移除。

use super::*;

impl SkillService {
    // ========== 文件同步方法 ==========

    /// 创建符号链接（跨平台）
    ///
    /// - Unix: 使用 std::os::unix::fs::symlink
    /// - Windows: 先用 std::os::windows::fs::symlink_dir；没开开发者模式、也不是管理员时
    ///   它报缺权限，这时退回目录联接（junction），普通用户也能建。std 把 junction 也当
    ///   符号链接（`is_symlink` 为真、`read_link` 读得出目标、`remove_dir` 只删链接），
    ///   所以检测、校验和删除不用另写分支。
    ///
    /// 命令层用 `to_string()` 把错误交给前端，只显示最外层 context，所以系统错误
    /// （如 Windows 的 `os error 5`）必须写进消息本身，否则用户只看到「失败」。
    pub(super) fn create_symlink(src: &Path, dest: &Path) -> Result<()> {
        #[cfg(unix)]
        let result = std::os::unix::fs::symlink(src, dest);
        #[cfg(windows)]
        let result = match std::os::windows::fs::symlink_dir(src, dest) {
            Ok(()) => Ok(()),
            // 1314 = ERROR_PRIVILEGE_NOT_HELD：缺建符号链接的权限。其他错误（目标已存在、
            // WSL 共享拒绝等）junction 一样建不成，原样报出。
            Err(error) if error.raw_os_error() != Some(1314) => Err(error),
            Err(error) => match Self::create_junction(src, dest) {
                Ok(()) => {
                    log::info!(
                        "目录符号链接创建失败（{error}），已改用目录联接: {} -> {}",
                        src.display(),
                        dest.display()
                    );
                    Ok(())
                }
                Err(junction_error) => {
                    log::warn!("目录联接也创建失败: {junction_error}");
                    Err(error)
                }
            },
        };
        result.map_err(|error| {
            anyhow!(
                "创建符号链接失败: {} -> {}: {error}",
                src.display(),
                dest.display()
            )
        })
    }

    /// 用 `mklink /J` 建目录联接。junction 只认绝对路径，目标先转成绝对路径。
    ///
    /// 路径里有来自技能仓库的目录名，而 `cmd` 会解释 `&`、`|` 等元字符，`Command::arg`
    /// 的转义防不住它，所以两个路径都自己加双引号、经 `raw_arg` 原样交给 cmd：引号里的
    /// 元字符按字面处理；`/V:OFF` 关掉 `!` 延迟展开，`/D` 不跑注册表里的 AutoRun。引号里
    /// 仍会展开的 `%` 直接拒绝（Windows 路径本来就不能含 `"`）。
    #[cfg(windows)]
    pub(super) fn create_junction(src: &Path, dest: &Path) -> std::io::Result<()> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        fn quoted(path: &Path) -> std::io::Result<String> {
            match path.to_str() {
                Some(text) if !text.contains(['"', '%']) => Ok(format!("\"{text}\"")),
                _ => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("路径不能交给 mklink: {}", path.display()),
                )),
            }
        }

        let link = std::path::absolute(dest)?;
        let target = std::path::absolute(src)?;
        let output = std::process::Command::new("cmd")
            .raw_arg(format!(
                "/D /V:OFF /C mklink /J {} {}",
                quoted(&link)?,
                quoted(&target)?
            ))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "mklink /J 失败（{}）: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )))
        }
    }

    /// 检查路径是否为符号链接
    pub(super) fn is_symlink(path: &Path) -> bool {
        path.symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    }

    /// 技能目录可能放着不归 CC Switch 的同名条目、覆盖或删除前要先核对归属的应用。
    pub(super) fn is_pi_family_app(app: &AppType) -> bool {
        matches!(
            app,
            AppType::Pi
                | AppType::Mcode
                | AppType::Agy
                | AppType::Kimi
                | AppType::Dsh
                | AppType::Omp
                | AppType::Copilot
                | AppType::WorkBuddy
                | AppType::Codebuddy
                | AppType::StepCode
        )
    }

    pub(super) fn skill_exists_in_app(directory: &str, app: &AppType) -> bool {
        let Ok(directory) = Self::require_valid_directory(directory) else {
            return false;
        };
        let Ok(app_dir) = Self::get_app_skills_dir(app) else {
            return false;
        };
        app_dir.join(directory).is_dir()
    }

    pub(super) fn ensure_pi_skill_destination_matches(
        source: &Path,
        destination: &Path,
        directory: &str,
        app: &AppType,
    ) -> Result<()> {
        Self::inspect_pi_skill_destination(source, destination, directory, app).map(|_| ())
    }

    pub(super) fn link_points_to_managed_copy(resolved: &Path, source: &Path) -> bool {
        matches!(
            (resolved.canonicalize(), source.canonicalize()),
            (Ok(resolved), Ok(source)) if resolved == source
        ) || (!source.exists() && resolved == source)
    }

    fn resolve_link_target(destination: &Path) -> Result<PathBuf> {
        let target = fs::read_link(destination)?;
        Ok(if target.is_absolute() {
            target
        } else {
            destination
                .parent()
                .map(|parent| parent.join(&target))
                .unwrap_or(target)
        })
    }

    /// 核对应用目录里的同名条目是否归 CC Switch：指向受管副本的软链，或内容与受管副本
    /// 完全相同的目录。不存在返回 `None`；归属不明返回错误，调用方不得覆盖或删除它。
    pub(super) fn inspect_pi_skill_destination(
        source: &Path,
        destination: &Path,
        directory: &str,
        app: &AppType,
    ) -> Result<Option<PiSkillDeployment>> {
        if !destination.exists() && !Self::is_symlink(destination) {
            return Ok(None);
        }

        if Self::is_symlink(destination) {
            let resolved = Self::resolve_link_target(destination)?;
            if Self::link_points_to_managed_copy(&resolved, source) {
                return Ok(Some(PiSkillDeployment::Symlink {
                    expected_target: resolved,
                }));
            }
        } else if destination.is_dir() {
            if let (Ok(destination_hash), Ok(source_hash)) = (
                Self::compute_pi_deployment_hash(destination),
                Self::compute_pi_deployment_hash(source),
            ) {
                if destination_hash == source_hash {
                    return Ok(Some(PiSkillDeployment::Copy {
                        expected_hash: destination_hash,
                    }));
                }
            }
        }

        Err(anyhow!(
            "{} 中已存在同名但内容不同的 Skill，拒绝覆盖或删除: {directory}",
            app.as_str()
        ))
    }

    /// 应用目录里的这一项是不是 CC Switch 放的：指向主副本目录的链接，或者内容和主副本一样。
    /// 没勾选的应用里可能有用户自己的同名 Skill，清理前先问这一句。
    pub(super) fn is_own_deployment(
        ssot_dir: &Path,
        destination: &Path,
        directory: &str,
        app: &AppType,
    ) -> bool {
        Self::is_symlink_to_ssot(destination, ssot_dir)
            || matches!(
                Self::inspect_pi_skill_destination(
                    &ssot_dir.join(directory),
                    destination,
                    directory,
                    app,
                ),
                Ok(Some(_))
            )
    }

    /// 按更新前核对过的部署方式刷新应用目录里的条目；期间被改动过就拒绝覆盖。
    pub(super) fn refresh_pi_skill_destination(
        source: &Path,
        destination: &Path,
        directory: &str,
        deployment: &PiSkillDeployment,
        app: &AppType,
    ) -> Result<()> {
        let label = app.as_str();
        let changed = || anyhow!("{label} 中的 Skill 已在操作期间发生变化，拒绝覆盖: {directory}");

        match deployment {
            PiSkillDeployment::Symlink { expected_target } => {
                if !Self::is_symlink(destination)
                    || &Self::resolve_link_target(destination)? != expected_target
                {
                    return Err(changed());
                }
                if Self::app_requires_copy_sync(app) {
                    Self::replace_dir_staged(source, destination)?;
                } else {
                    Self::remove_path(destination)?;
                    Self::create_symlink(source, destination)?;
                }
            }
            PiSkillDeployment::Copy { expected_hash } => {
                if Self::is_symlink(destination)
                    || !destination.is_dir()
                    || !matches!(
                        Self::compute_pi_deployment_hash(destination),
                        Ok(current_hash) if &current_hash == expected_hash
                    )
                {
                    return Err(changed());
                }
                Self::replace_dir_staged(source, destination)?;
            }
        }

        Ok(())
    }

    /// 获取当前同步方式配置
    pub(super) fn get_sync_method() -> SyncMethod {
        crate::settings::get_skill_sync_method()
    }

    /// 旧版 Antigravity（AGY）读不了链接进 skills 目录的技能，所以默认以复制方式落盘：
    /// - Windows：扫描时跳过 NTFS ReparsePoint（符号链接和目录联接），技能直接不加载
    ///   （上游 #10422，agy 1.6.2 修复）；
    /// - agy 1.5.29 ~ 1.6.0：读文件前先解析链接，`~/.gemini/config/skills` 里指向别处的链接
    ///   会命中 “hardcoded system protection boundary rule”，技能列得出来但 SKILL.md 读不了。
    ///
    /// 用户明确选了「只用软链接」就照办（上游 #10949）。不按版本判断：桌面版和 CLI 共用
    /// 这个目录，版本号却是两套。
    pub(super) fn app_requires_copy_sync(app: &AppType) -> bool {
        matches!(app, AppType::Agy) && Self::get_sync_method() != SyncMethod::Symlink
    }

    /// 应用与目标路径实际应采用的同步方式。
    pub(super) fn effective_sync_method(app: &AppType, dest: &Path) -> SyncMethod {
        if Self::app_requires_copy_sync(app) {
            return SyncMethod::Copy;
        }
        // WSL targets reject directory symlinks outright (ERROR_ACCESS_DENIED),
        // so Auto skips the doomed symlink attempt and goes straight to copy.
        let sync_method = Self::get_sync_method();
        if matches!(sync_method, SyncMethod::Auto) && crate::config::is_wsl_path(dest) {
            SyncMethod::Copy
        } else {
            sync_method
        }
    }

    pub fn sync_to_app_dir(directory: &str, app: &AppType) -> Result<()> {
        // 安装、更新、从备份恢复都会走到这里：应用停用着只记库里的勾选，重新启用时再写过去
        if !Feature::Skills.enabled_for(app) {
            return Ok(());
        }
        let directory = Self::require_valid_directory(directory)?;
        let ssot_dir = Self::get_ssot_dir()?;
        let source = ssot_dir.join(&directory);

        if !source.exists() {
            return Err(anyhow!("Skill 不存在于 SSOT: {directory}"));
        }

        let app_dir = Self::get_app_skills_dir(app)?;
        fs::create_dir_all(&app_dir)?;

        let dest = app_dir.join(&directory);

        // Pi 一类应用的技能目录里可能有用户自己（或应用自己）放的同名条目：只有确认是
        // CC Switch 的软链或内容一致的副本才删掉重建，否则拒绝，不碰用户的条目。
        if Self::is_pi_family_app(app) && (dest.exists() || Self::is_symlink(&dest)) {
            Self::ensure_pi_skill_destination_matches(&source, &dest, &directory, app)?;
        }

        let sync_method = Self::effective_sync_method(app, &dest);
        // 如果已存在则先删除（无论是 symlink 还是真实目录）。复制方式先备好新副本再替换，
        // 复制中途失败时原来的条目还在。
        if sync_method != SyncMethod::Copy && (dest.exists() || Self::is_symlink(&dest)) {
            Self::remove_path(&dest)?;
        }

        match sync_method {
            SyncMethod::Auto => {
                // 优先尝试 symlink
                match Self::create_symlink(&source, &dest) {
                    Ok(()) => {
                        log::debug!("Skill {directory} 已通过 symlink 同步到 {app:?}");
                        return Ok(());
                    }
                    Err(err) => {
                        log::warn!(
                            "Symlink 创建失败，将回退到文件复制: {} -> {}. 错误: {err:#}",
                            source.display(),
                            dest.display()
                        );
                    }
                }
                // Fallback 到 copy
                Self::copy_dir_recursive(&source, &dest)?;
                log::debug!("Skill {directory} 已通过复制同步到 {app:?}");
            }
            SyncMethod::Symlink => {
                Self::create_symlink(&source, &dest)?;
                log::debug!("Skill {directory} 已通过 symlink 同步到 {app:?}");
            }
            SyncMethod::Copy => {
                Self::replace_dir_staged(&source, &dest)?;
                log::debug!("Skill {directory} 已通过复制同步到 {app:?}");
            }
        }

        Ok(())
    }

    /// 删除路径（支持 symlink 和真实目录）
    pub(super) fn remove_path(path: &Path) -> Result<()> {
        if Self::is_symlink(path) {
            // 符号链接：仅删除链接本身，不影响源文件
            #[cfg(unix)]
            fs::remove_file(path)?;
            #[cfg(windows)]
            fs::remove_dir(path)?; // Windows 的目录 symlink 需要用 remove_dir
        } else if path.is_dir() {
            // 真实目录：递归删除
            fs::remove_dir_all(path)?;
        } else if path.exists() {
            // 普通文件
            fs::remove_file(path)?;
        }
        Ok(())
    }

    /// 判断路径是否为指向 SSOT 目录内的符号链接。
    pub(super) fn is_symlink_to_ssot(path: &Path, ssot_dir: &Path) -> bool {
        if !Self::is_symlink(path) {
            return false;
        }

        let Ok(target) = fs::read_link(path) else {
            return false;
        };

        if target.is_absolute() && target.starts_with(ssot_dir) {
            return true;
        }

        let resolved = path
            .parent()
            .map(|parent| parent.join(&target))
            .unwrap_or(target.clone());

        let canonical_ssot = ssot_dir
            .canonicalize()
            .unwrap_or_else(|_| ssot_dir.to_path_buf());
        let canonical_target = resolved.canonicalize().unwrap_or(resolved);

        canonical_target.starts_with(&canonical_ssot)
    }

    /// 主副本目录搬家后，把应用目录里指向旧位置的链接改指新位置。只动这种链接，复制的
    /// 副本和用户自己的条目不碰。返回没改成的。
    pub(super) fn relink_moved_skills<'a>(
        skills: impl Iterator<Item = &'a InstalledSkill>,
        old_dir: &Path,
        new_dir: &Path,
        app: &AppType,
    ) -> Vec<String> {
        let Ok(app_dir) = Self::get_app_skills_dir(app) else {
            return Vec::new();
        };
        let mut errors = Vec::new();
        for skill in skills {
            let Ok(directory) = Self::require_valid_directory(&skill.directory) else {
                continue;
            };
            let link = app_dir.join(&directory);
            let source = new_dir.join(&directory);
            if !source.exists() || !Self::is_symlink_to_ssot(&link, old_dir) {
                continue;
            }
            let relinked = Self::remove_path(&link).and_then(|()| {
                Self::create_symlink(&source, &link)
                    .or_else(|_| Self::copy_dir_recursive(&source, &link))
            });
            if let Err(error) = relinked {
                errors.push(format!("{}/{directory}: {error:#}", app.as_str()));
            }
        }
        errors
    }

    /// 从应用目录删除 Skill（支持 symlink 和真实目录）
    pub fn remove_from_app(directory: &str, app: &AppType) -> Result<()> {
        let directory = Self::require_valid_directory(directory)?;
        let app_dir = Self::get_app_skills_dir(app)?;
        let skill_path = app_dir.join(&directory);

        if skill_path.exists() || Self::is_symlink(&skill_path) {
            if Self::is_pi_family_app(app) {
                let source = Self::get_ssot_dir()?.join(&directory);
                Self::ensure_pi_skill_destination_matches(&source, &skill_path, &directory, app)?;
            }
            Self::remove_path(&skill_path)?;
            log::debug!("Skill {directory} 已从 {app:?} 删除");
        }

        Ok(())
    }

    /// 同步所有已启用的 Skills 到指定应用。应用停用着（[`crate::scope`]）就什么都不做。
    pub fn sync_to_app(db: &Arc<Database>, app: &AppType) -> Result<()> {
        if !Feature::Skills.enabled_for(app) {
            return Ok(());
        }
        let _state_guard = skill_state_read_guard();
        Self::sync_to_app_unlocked(db, app).map(|_| ())
    }

    pub(super) fn is_sync_managed_app(app: &AppType) -> bool {
        !matches!(
            app,
            AppType::ClaudeDesktop | AppType::OpenClaw | AppType::Pi | AppType::Omp
        )
    }

    pub fn resync_all_apps(db: &Arc<Database>) -> Vec<SkillAppSyncOutcome> {
        let _state_guard = skill_state_read_guard();
        Feature::Skills
            .apps()
            .filter(Self::is_sync_managed_app)
            .map(|app| {
                let (error, failed_skills) = match Self::sync_to_app_unlocked(db, &app) {
                    Ok(failed) => (None, failed),
                    Err(err) => {
                        log::warn!("重新同步 Skill 到 {app:?} 失败: {err:#}");
                        (Some(format!("{err:#}")), Vec::new())
                    }
                };
                SkillAppSyncOutcome {
                    app: app.as_str().to_string(),
                    ok: error.is_none() && failed_skills.is_empty(),
                    error,
                    failed_skills,
                }
            })
            .collect()
    }

    pub(super) fn sync_to_app_unlocked(
        db: &Arc<Database>,
        app: &AppType,
    ) -> Result<Vec<SkillSyncFailure>> {
        let mut failed = Vec::new();
        if !Self::is_sync_managed_app(app) {
            return Ok(failed);
        }
        let skills = db.get_all_installed_skills()?;
        let ssot_dir = Self::get_ssot_dir()?;
        let app_dir = Self::get_app_skills_dir(app)?;

        let indexed_skills: HashMap<String, &InstalledSkill> = skills
            .values()
            .map(|skill| (skill.directory.to_lowercase(), skill))
            .collect();

        // Unselected MCode / Kimi / DSH / agy / Copilot CLI / WorkBuddy / CodeBuddy / Step Code directories may have been
        // installed outside CC Switch. Explicit disable/uninstall handles removal of managed deployments.
        if app_dir.exists()
            && !matches!(
                app,
                AppType::Mcode
                    | AppType::Kimi
                    | AppType::Dsh
                    | AppType::Agy
                    | AppType::Copilot
                    | AppType::WorkBuddy
                    | AppType::Codebuddy
                    | AppType::StepCode
            )
        {
            for entry in fs::read_dir(&app_dir)? {
                let entry = entry?;
                let path = entry.path();
                let dir_name = entry.file_name().to_string_lossy().to_string();

                if dir_name.starts_with('.') {
                    continue;
                }

                if let Some(skill) = indexed_skills.get(&dir_name.to_lowercase()) {
                    if !skill.apps.is_enabled_for(app) {
                        if Self::is_own_deployment(&ssot_dir, &path, &skill.directory, app) {
                            Self::remove_path(&path)?;
                        } else {
                            log::debug!(
                                "{app:?} 里的同名 Skill {dir_name} 不是 CC Switch 放的，保留"
                            );
                        }
                    }
                    continue;
                }

                if Self::is_symlink_to_ssot(&path, &ssot_dir) {
                    Self::remove_path(&path)?;
                }
            }
        }

        for skill in skills.values() {
            if skill.apps.is_enabled_for(app) {
                if let Err(err) = Self::sync_to_app_dir(&skill.directory, app) {
                    log::warn!(
                        "同步 skill {} 到 {app:?} 失败，跳过该条: {err}",
                        skill.directory
                    );
                    failed.push(SkillSyncFailure {
                        directory: skill.directory.clone(),
                        error: format!("{err:#}"),
                    });
                }
            }
        }

        Ok(failed)
    }

    /// 导入时处理 Antigravity 目录里的同名链接：内容与主副本一致就改由 CC Switch 管理
    /// （默认换成真实目录副本），外部源目录不动；不是链接的原样保留。
    pub(super) fn adopt_agy_link(managed: &Path, directory: &str) -> Result<()> {
        let app = AppType::Agy;
        let native = Self::get_app_skills_dir(&app)?.join(directory);
        if !Self::is_symlink(&native) {
            return Ok(());
        }
        if Self::compute_pi_deployment_hash(&native)? != Self::compute_pi_deployment_hash(managed)?
        {
            return Err(anyhow!(
                "Skill 与托管副本内容不同，拒绝替换链接: {directory}"
            ));
        }
        match Self::inspect_pi_skill_destination(&native, &native, directory, &app)? {
            Some(deployment) => {
                Self::refresh_pi_skill_destination(managed, &native, directory, &deployment, &app)
            }
            None => Ok(()),
        }
    }

    /// 启动自愈：把 AGY skills 目录里旧版本建的符号链接 / 目录联接换成真实目录副本，
    /// 原因见 `app_requires_copy_sync`；用户选了「只用软链接」时链接就是想要的结果，不动。
    /// 指向外部目录的链接（用户自己建的）会被 `ensure_pi_skill_destination_matches` 拒绝，保留。
    pub fn repair_agy_skill_links(db: &Arc<Database>) -> Result<usize> {
        if !Feature::Skills.enabled_for(&AppType::Agy) {
            return Ok(0);
        }
        let _state_guard = skill_state_write_guard();
        if !Self::app_requires_copy_sync(&AppType::Agy) {
            return Ok(0);
        }
        let agy_dirs: Vec<String> = db
            .get_all_installed_skills()?
            .into_values()
            .filter(|skill| skill.apps.agy)
            .map(|skill| skill.directory)
            .collect();
        if agy_dirs.is_empty() {
            return Ok(0);
        }

        let app_dir = Self::get_app_skills_dir(&AppType::Agy)?;
        let mut repaired = 0usize;
        for raw_dir in agy_dirs {
            let directory = match Self::require_valid_directory(&raw_dir) {
                Ok(directory) => directory,
                Err(err) => {
                    log::warn!("跳过非法 AGY Skill 目录名 {raw_dir}: {err}");
                    continue;
                }
            };
            let dest = app_dir.join(&directory);
            if !Self::is_symlink(&dest) {
                continue;
            }
            match Self::sync_to_app_dir(&directory, &AppType::Agy) {
                Ok(()) => {
                    repaired += 1;
                    log::info!("已将 AGY Skill 链接修复为真实目录副本: {}", dest.display());
                }
                Err(err) => log::warn!(
                    "修复 AGY Skill 链接失败，已跳过 {}: {err:#}",
                    dest.display()
                ),
            }
        }
        Ok(repaired)
    }
}
