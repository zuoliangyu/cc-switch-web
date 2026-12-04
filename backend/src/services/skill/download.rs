//! 下载仓库归档并在预算内解压；在解压出的仓库里定位技能目录。

use super::*;

impl SkillService {
    /// 在仓库里按目录名查找技能（最多向下 3 层）。
    ///
    /// 先只走非隐藏目录（保持既有选择顺序）；找不到再放开点开头目录，
    /// 因为不少仓库只把技能放在 `.claude/skills/<name>`、`.agents/skills/<name>`
    /// 这类客户端目录里（#10040）。`.git` 始终跳过。
    pub(super) fn find_skill_dir_by_name(root: &Path, target_name: &str) -> Option<PathBuf> {
        fn walk(dir: &Path, target: &str, depth: usize, include_hidden: bool) -> Option<PathBuf> {
            if depth > 3 {
                return None;
            }
            for entry in fs::read_dir(dir).ok()?.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') && (!include_hidden || name == ".git") {
                    continue;
                }
                if name.eq_ignore_ascii_case(target) && path.join("SKILL.md").is_file() {
                    return Some(path);
                }
                if let Some(found) = walk(&path, target, depth + 1, include_hidden) {
                    return Some(found);
                }
            }
            None
        }
        walk(root, target_name, 0, false).or_else(|| walk(root, target_name, 0, true))
    }

    /// 在仓库扫描结果中定位已安装的技能：已保存的源路径优先，其次目录名，
    /// metadata name 仅作唯一兜底。
    pub(super) fn find_remote_skill_for_install<'a>(
        remote_skills: &'a [DiscoverableSkill],
        install_name: &str,
        stored_readme_url: Option<&str>,
    ) -> Option<&'a DiscoverableSkill> {
        let stored_doc_path = stored_readme_url.and_then(Self::extract_doc_path_from_url);
        stored_doc_path
            .as_deref()
            .and_then(|doc_path| {
                remote_skills.iter().find(|skill| {
                    skill
                        .readme_url
                        .as_deref()
                        .and_then(Self::extract_doc_path_from_url)
                        .as_deref()
                        == Some(doc_path)
                })
            })
            .or_else(|| {
                remote_skills.iter().find(|skill| {
                    skill
                        .directory
                        .rsplit('/')
                        .next()
                        .unwrap_or(&skill.directory)
                        .eq_ignore_ascii_case(install_name)
                })
            })
            .or_else(|| {
                let mut matches = remote_skills
                    .iter()
                    .filter(|skill| skill.name.trim().eq_ignore_ascii_case(install_name));
                let found = matches.next()?;
                matches.next().is_none().then_some(found)
            })
    }

    pub(super) fn resolve_skill_source_dir(root: &Path, raw_directory: &str) -> Option<PathBuf> {
        let source_rel = Self::sanitize_skill_source_path(raw_directory)?;
        let install_name = source_rel.file_name()?.to_string_lossy().to_string();
        let direct = root.join(&source_rel);
        if direct.is_dir() && direct.join("SKILL.md").is_file() {
            return Some(direct);
        }
        if let Some(found) = Self::find_skill_dir_by_name(root, &install_name) {
            return Some(found);
        }
        // skills.sh 的 skillId 可能与目录名不同；仅接受唯一 metadata 匹配，
        // 避免同名 skill 因文件系统遍历顺序不同而随机安装（上游 8272707d）。
        if let Ok(skill_dirs) = Self::scan_skills_in_dir(root) {
            let mut metadata_matches = skill_dirs.into_iter().filter(|path| {
                Self::parse_skill_metadata_static(&path.join("SKILL.md"))
                    .ok()
                    .and_then(|metadata| metadata.name)
                    .is_some_and(|name| name.trim().eq_ignore_ascii_case(install_name.as_str()))
            });
            if let Some(found) = metadata_matches.next() {
                if metadata_matches.next().is_some() {
                    log::warn!(
                        "Multiple skill directories declare metadata name '{install_name}'; refusing ambiguous install"
                    );
                    return None;
                }
                return Some(found);
            }
        }
        root.join("SKILL.md").is_file().then(|| root.to_path_buf())
    }

    pub(super) fn doc_path_for_source(repo_root: &Path, source: &Path) -> Option<String> {
        let rel = source.strip_prefix(repo_root).ok()?;
        let mut parts: Vec<String> = rel
            .components()
            .filter_map(|component| match component {
                std::path::Component::Normal(part) => Some(part.to_string_lossy().to_string()),
                _ => None,
            })
            .collect();
        parts.push("SKILL.md".to_string());
        Some(parts.join("/"))
    }

    pub(super) fn choose_doc_path(
        resolved_source_doc_path: Option<String>,
        readme_url: Option<&str>,
        directory: &str,
    ) -> String {
        if let Some(path) = resolved_source_doc_path {
            return path;
        }
        if let Some(path) = readme_url.and_then(Self::extract_doc_path_from_url) {
            if path.ends_with("/SKILL.md") || path == "SKILL.md" {
                return path;
            }
            return format!("{}/SKILL.md", path.trim_end_matches('/'));
        }
        format!("{}/SKILL.md", directory.trim_end_matches('/'))
    }

    /// 去重技能列表（基于完整 key，不同仓库的同名 skill 分开显示）
    pub(super) fn deduplicate_discoverable_skills(skills: &mut Vec<DiscoverableSkill>) {
        let mut seen = HashMap::new();
        skills.retain(|skill| {
            // 使用完整 key（owner/repo:directory）作为唯一标识
            // 这样不同仓库的同名 skill 会分开显示
            let unique_key = skill.key.to_lowercase();
            if let std::collections::hash_map::Entry::Vacant(e) = seen.entry(unique_key) {
                e.insert(true);
                true
            } else {
                false
            }
        });
    }

    /// 下载仓库
    ///
    /// 这里是仓库坐标进入 URL 的**唯一收敛点**——`fetch_repo_skills`、`install`、
    /// `check_updates`、`update_skill` 四条路径都经过它，而 `skill_repos` / `skills`
    /// 两张表都会被同步导入的远端快照整表覆盖，入库校验管不住它们。所以主防线放这里。
    pub(super) async fn download_repo(
        &self,
        repo: &SkillRepo,
    ) -> Result<(tempfile::TempDir, String)> {
        Self::validate_repo(repo)?;

        // 单元测试不联网，用夹具目录走真实的安装 / 更新流程。
        #[cfg(test)]
        if let Some(fixture) = &self.repo_fixture {
            let temp_dir = tempfile::tempdir()?;
            Self::copy_dir_recursive(fixture, temp_dir.path())?;
            return Ok((temp_dir, repo.branch.clone()));
        }

        let epoch = self.credential_epoch.load(Ordering::SeqCst);
        let token = self.repo_token(&repo.host).await?;
        let token = token.as_deref();
        let platform = self.resolve_platform(&repo.host, token, epoch).await;
        Self::try_repo_branches(repo, platform, token.is_some(), |url| async move {
            self.download_and_extract_temp(&url, token).await
        })
        .await
    }

    /// 这台主机的访问令牌。读系统凭据库可能起子进程，放到阻塞线程里做。
    pub(super) async fn repo_token(&self, host: &str) -> Result<Option<String>> {
        let store = Arc::clone(&self.repo_tokens);
        let host = host.to_string();
        tokio::task::spawn_blocking(move || store.get(&host)).await?
    }

    /// 设置了访问令牌的主机，给仓库管理面板看（不含令牌本身）。
    pub fn repo_token_list(&self) -> Result<RepoTokenList> {
        self.repo_tokens.list()
    }

    /// 保存一台主机的访问令牌（覆盖旧的），返回规范化后的主机名。
    pub fn set_repo_token(&self, host: &str, token: &str) -> Result<String> {
        let host = self.repo_tokens.set(host, token)?;
        self.forget_platform(&host);
        Ok(host)
    }

    /// 删除一台主机的访问令牌，返回规范化后的主机名。
    pub fn delete_repo_token(&self, host: &str) -> Result<String> {
        let host = self.repo_tokens.remove(host)?;
        self.forget_platform(&host);
        Ok(host)
    }

    /// 令牌变了，平台要按新身份重新探测：没令牌时强制登录的 Gitea 会被认成 GitLab。
    /// 这台主机的发现缓存也作废：删了令牌，私有仓库的技能列表不该再显示或留在磁盘缓存里。
    pub(super) fn forget_platform(&self, host: &str) {
        {
            let mut cache = self.platform_cache.lock_recover();
            self.credential_epoch.fetch_add(1, Ordering::SeqCst);
            cache.remove(host);
        }
        let had_disk_cache = self.discovery_cache_loaded.load(Ordering::Acquire)
            || Self::discovery_cache_path().exists();
        if had_disk_cache {
            self.ensure_discovery_cache_loaded();
        }
        let removed = {
            let mut cache = self.discovery_cache.lock_recover();
            let before = cache.len();
            cache.retain(|key, _| key.0 != host);
            cache.len() != before
        };
        if had_disk_cache && removed {
            self.persist_discovery_cache();
        }
    }

    #[cfg(test)]
    pub(crate) fn with_repo_tokens(mut self, store: RepoTokenStore) -> Self {
        self.repo_tokens = Arc::new(store);
        self
    }

    /// 依次尝试「配置分支 → main → master」，返回第一个下载成功的结果及真实分支。
    ///
    /// 只有「分支不存在」（HTTP 404）才换下一个分支：超时、超过体积上限、解压失败、
    /// 网络错误换个分支也不会好，继续试只会让 master 的 404 盖掉真实原因，界面变成
    /// 「仓库或分支不存在」。抽成接收 `attempt` 的函数是为了不联网也能单测这条规则。
    pub(super) async fn try_repo_branches<T, F, Fut>(
        repo: &SkillRepo,
        platform: RepoPlatform,
        authenticated: bool,
        mut attempt: F,
    ) -> Result<(T, String)>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut branches = Vec::new();
        if !Self::is_default_branch_sentinel(&repo.branch) {
            branches.push(repo.branch.as_str());
        }
        if !branches.contains(&"main") {
            branches.push("main");
        }
        if !branches.contains(&"master") {
            branches.push("master");
        }

        let mut last_error = None;
        for branch in branches {
            let url = Self::build_archive_url(repo, platform, branch, authenticated)?;

            match attempt(url).await {
                Ok(value) => return Ok((value, branch.to_string())),
                Err(e) if Self::is_branch_not_found(&e) => {
                    last_error = Some(e);
                }
                Err(e) => return Err(Self::with_repo_context(e, repo)),
            }
        }

        Err(last_error
            .map(|e| Self::with_repo_context(e, repo))
            .unwrap_or_else(|| anyhow::anyhow!("所有分支下载失败")))
    }

    /// 探测仓库目标分支及最新 commit SHA（Git Smart HTTP `info/refs`）。
    ///
    /// 请求头与整段响应共用同一个 `PLATFORM_PROBE_TIMEOUT` 截止时间，防止慢速代理滴流阻塞。
    /// 失败、非 200、超时或超过上限一律返回 `None`，由调用方无感回退到归档下载。
    pub(super) async fn probe_repo_ref(
        &self,
        repo: &SkillRepo,
        platform: RepoPlatform,
        token: Option<&str>,
    ) -> Option<ProbedGitRef> {
        let url = Self::build_git_info_refs_url(repo).ok()?;
        let client = Self::http_client(token.is_some()).ok()?;
        let mut request = client
            .get(&url)
            .header(reqwest::header::USER_AGENT, SKILL_DOWNLOAD_USER_AGENT);
        if let Some(token) = token {
            let username = match platform {
                RepoPlatform::GitLab => "oauth2",
                RepoPlatform::GitHub | RepoPlatform::Gitea => "x-access-token",
            };
            request = Self::with_basic_auth(request, username, token).ok()?;
        }

        timeout(PLATFORM_PROBE_TIMEOUT, async {
            let mut response = request.send().await.ok()?;
            if !response.status().is_success() {
                return None;
            }

            let mut buf = Vec::new();
            loop {
                match response.chunk().await {
                    Ok(Some(chunk)) => {
                        let remaining = GIT_INFO_REFS_MAX_BYTES.saturating_sub(buf.len());
                        let take = chunk.len().min(remaining);
                        buf.extend_from_slice(&chunk[..take]);
                        let hit_cap = buf.len() >= GIT_INFO_REFS_MAX_BYTES;
                        // 传 `eof = false`：命中分支或越过 `refs/heads/` 立即返回 Complete；
                        // 达到 512 KiB 上限仍未越过 `refs/heads/` 时返回 NeedMore，由下一分支回退。
                        match Self::parse_git_info_refs(&buf, &repo.branch, false) {
                            repo::GitRefParseOutcome::Complete(res) => return res,
                            repo::GitRefParseOutcome::Invalid => return None,
                            repo::GitRefParseOutcome::NeedMore if hit_cap => return None,
                            repo::GitRefParseOutcome::NeedMore => {}
                        }
                    }
                    Ok(None) => {
                        return match Self::parse_git_info_refs(&buf, &repo.branch, true) {
                            repo::GitRefParseOutcome::Complete(res) => res,
                            repo::GitRefParseOutcome::Invalid
                            | repo::GitRefParseOutcome::NeedMore => None,
                        };
                    }
                    Err(_) => return None,
                }
            }
        })
        .await
        .ok()
        .flatten()
    }

    /// 按不可变 commit SHA 下载仓库归档到匿名临时文件，保证内容与缓存 SHA 严格一致。
    pub(super) async fn download_commit_archive_bounded(
        &self,
        repo: &SkillRepo,
        platform: RepoPlatform,
        commit_sha: &str,
        token: Option<&str>,
    ) -> Result<fs::File> {
        let url = Self::build_commit_archive_url(repo, platform, commit_sha, token.is_some())?;
        timeout(
            DOWNLOAD_TOTAL_TIMEOUT,
            self.download_archive_file(&url, token),
        )
        .await
        .map_err(|_| anyhow!(Self::download_timeout_error(repo)))?
        .map_err(|e| Self::with_repo_context(e, repo))
    }

    /// 仅下载仓库归档到匿名临时文件（不解压落盘），供发现阶段在内存中只读 `SKILL.md`。
    pub(super) async fn download_repo_archive_bounded(
        &self,
        repo: &SkillRepo,
        platform: RepoPlatform,
        token: Option<&str>,
    ) -> Result<(fs::File, String)> {
        Self::validate_repo(repo)?;
        timeout(
            DOWNLOAD_TOTAL_TIMEOUT,
            Self::try_repo_branches(repo, platform, token.is_some(), |url| async move {
                self.download_archive_file(&url, token).await
            }),
        )
        .await
        .map_err(|_| anyhow!(Self::download_timeout_error(repo)))?
    }

    /// 归档地址返回 404，即这个分支（或整个仓库）不存在。
    pub(super) fn is_branch_not_found(error: &anyhow::Error) -> bool {
        serde_json::from_str::<serde_json::Value>(&error.to_string())
            .is_ok_and(|v| v["code"] == "DOWNLOAD_FAILED" && v["context"]["status"] == "404")
    }

    /// 给结构化错误补上仓库坐标。
    ///
    /// 下载 / 解压这一层只拿到 URL，报出的错误不带 owner / name；而前端文案
    /// （如 `skills.error.downloadTimeout`）要插值 `{{owner}}/{{name}}`，缺了就会把
    /// 占位符原样显示出来。已有的键不覆盖，非结构化错误原样返回。
    pub(super) fn with_repo_context(error: anyhow::Error, repo: &SkillRepo) -> anyhow::Error {
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&error.to_string()) else {
            return error;
        };
        let Some(context) = value
            .get_mut("context")
            .and_then(serde_json::Value::as_object_mut)
        else {
            return error;
        };
        for (key, val) in [("owner", &repo.owner), ("name", &repo.name)] {
            context
                .entry(key)
                .or_insert_with(|| serde_json::Value::String(val.clone()));
        }
        anyhow::anyhow!(value.to_string())
    }

    /// 流式下载归档到匿名临时文件，按实际字节数卡住上限。
    pub(super) async fn download_archive_file(
        &self,
        url: &str,
        token: Option<&str>,
    ) -> Result<fs::File> {
        let client = Self::http_client(token.is_some())?;
        // 共享客户端不带默认 User-Agent；GitHub 归档下载对无 UA 请求更容易被限流成 429（#8813）
        let mut request = client
            .get(url)
            .header(reqwest::header::USER_AGENT, SKILL_DOWNLOAD_USER_AGENT);
        if let Some(token) = token {
            request = Self::with_bearer(request, token)?;
        }
        let response = timeout(DOWNLOAD_STALL_TIMEOUT, request.send())
            .await
            .map_err(|_| Self::download_stalled_error())??;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let github = url::Url::parse(url)
                .is_ok_and(|u| matches!(u.host_str(), Some("github.com" | "api.github.com")));
            let status = status.to_string();
            return Err(anyhow::anyhow!(format_skill_error(
                "DOWNLOAD_FAILED",
                &[("status", &status)],
                Some(Self::download_failure_hint(
                    &status,
                    token.is_some(),
                    github
                )),
            )));
        }

        // 归档写进匿名临时文件（关闭即删，失败路径也不留残留），内存只占一个块。
        let mut response = response;
        let mut body = std::io::BufWriter::new(tempfile::tempfile()?);
        let mut received: u64 = 0;
        while let Some(chunk) = timeout(DOWNLOAD_STALL_TIMEOUT, response.chunk())
            .await
            .map_err(|_| Self::download_stalled_error())??
        {
            received = received.saturating_add(chunk.len() as u64);
            if received > MAX_ARCHIVE_DOWNLOAD_BYTES {
                let limit_mb = (MAX_ARCHIVE_DOWNLOAD_BYTES / 1024 / 1024).to_string();
                return Err(anyhow!(format_skill_error(
                    "ARCHIVE_DOWNLOAD_TOO_LARGE",
                    &[("limit_mb", &limit_mb)],
                    None,
                )));
            }
            std::io::Write::write_all(&mut body, &chunk)?;
        }

        body.into_inner()
            .map_err(|e| anyhow::Error::from(e.into_error()))
    }

    /// 下载并解压到独占临时目录。`TempDir` 守卫由阻塞任务全程持有，超时取消时由任务结束自动清理，
    /// 避免外层先 drop 守卫后阻塞解压继续重建目录留下残留。
    pub(super) async fn download_and_extract_temp(
        &self,
        url: &str,
        token: Option<&str>,
    ) -> Result<tempfile::TempDir> {
        let file = self.download_archive_file(url, token).await?;
        tokio::task::spawn_blocking(move || -> Result<tempfile::TempDir> {
            let temp_dir = tempfile::tempdir()?;
            let archive = Self::open_downloaded_archive(file)?;
            Self::extract_repo_archive(archive, temp_dir.path())?;
            Ok(temp_dir)
        })
        .await
        .map_err(|e| anyhow!("解压归档任务异常中止: {e}"))?
    }

    /// 打开下载到的归档。不兼容 GitHub / GitLab / Gitea 接口的站点（如 cnb.cool，#9812）
    /// 对任何地址都回 200 的网页，拿到的不是 ZIP：报成结构化错误，让仓库显示「没有读到」
    /// 和原因，而不是 zip 库的原文。
    pub(super) fn open_downloaded_archive<R: std::io::Read + std::io::Seek>(
        reader: R,
    ) -> Result<zip::ZipArchive<R>> {
        zip::ZipArchive::new(reader).map_err(|e| {
            log::warn!("下载到的内容不是 ZIP 归档: {e}");
            anyhow::anyhow!(format_skill_error(
                "ARCHIVE_INVALID",
                &[],
                Some("checkRepoUrl"),
            ))
        })
    }

    /// 下载停滞的结构化错误。owner / name 由分支回落那一层的 `with_repo_context` 补上。
    pub(super) fn download_stalled_error() -> anyhow::Error {
        let seconds = DOWNLOAD_STALL_TIMEOUT.as_secs().to_string();
        anyhow!(format_skill_error(
            "DOWNLOAD_STALLED",
            &[("timeout", &seconds)],
            Some("checkNetwork"),
        ))
    }

    /// 归档下载失败时给前端的提示键。带没带令牌要分开说：私有仓库不带令牌时 GitHub、
    /// GitLab 都回 404，只说「仓库不存在」会把人引到检查地址上；带了令牌还被拒，
    /// 就是令牌本身的问题。强制登录的 Gitea 对匿名请求回 401 / 403。
    pub(super) fn download_failure_hint(
        status: &str,
        authenticated: bool,
        github: bool,
    ) -> &'static str {
        match (status, authenticated) {
            ("401", true) => "http401Token",
            ("403", true) => "http403Token",
            ("404", true) => "http404Token",
            ("401", false) => "httpAuthRequired",
            // GitHub 匿名 403 多半是限流（#8813），别的主机匿名 403 是要求登录
            ("403", false) if github => "http403",
            ("403", false) => "httpAuthRequired",
            ("404", false) => "http404",
            ("429", _) => "http429",
            _ => "checkNetwork",
        }
    }

    pub(super) fn copy_entry_within_budget<R: std::io::Read, W: std::io::Write>(
        reader: &mut R,
        writer: &mut W,
        total_bytes: &mut u64,
    ) -> Result<()> {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                return Ok(());
            }
            Self::charge_archive_budget(total_bytes, read as u64)?;
            writer.write_all(&buffer[..read])?;
        }
    }

    /// 把单个文件条目写到 `dest` 并计入归档预算，不足一个磁盘块的按一块补齐。
    pub(super) fn write_file_within_budget<R: std::io::Read>(
        reader: &mut R,
        dest: &Path,
        total_bytes: &mut u64,
    ) -> Result<()> {
        let mut writer = fs::File::create(dest)?;
        let before = *total_bytes;
        Self::copy_entry_within_budget(reader, &mut writer, total_bytes)?;
        let written = total_bytes.saturating_sub(before);
        if written < FILE_ENTRY_BUDGET_COST {
            Self::charge_archive_budget(total_bytes, FILE_ENTRY_BUDGET_COST - written)?;
        }
        Ok(())
    }

    pub(super) fn read_symlink_target<R: std::io::Read>(
        reader: &mut R,
        total_bytes: &mut u64,
    ) -> Result<Option<String>> {
        let mut raw = Vec::new();
        let mut limited = std::io::Read::take(reader, MAX_SYMLINK_TARGET_BYTES + 1);
        std::io::Read::read_to_end(&mut limited, &mut raw)?;
        if raw.len() as u64 > MAX_SYMLINK_TARGET_BYTES {
            return Ok(None);
        }
        Self::charge_archive_budget(total_bytes, raw.len() as u64)?;
        Ok(String::from_utf8(raw)
            .ok()
            .map(|target| target.trim().to_string()))
    }

    pub(super) fn create_dir_all_within_budget(path: &Path, total_bytes: &mut u64) -> Result<()> {
        let missing = path.ancestors().take_while(|p| !p.exists()).count() as u64;
        Self::charge_archive_budget(total_bytes, missing * DIRECTORY_BUDGET_COST)?;
        fs::create_dir_all(path)?;
        Ok(())
    }

    pub(super) fn charge_archive_budget(total_bytes: &mut u64, amount: u64) -> Result<()> {
        if total_bytes.saturating_add(amount) > MAX_ARCHIVE_TOTAL_BYTES {
            let limit_mb = (MAX_ARCHIVE_TOTAL_BYTES / 1024 / 1024).to_string();
            return Err(anyhow!(format_skill_error(
                "ARCHIVE_TOO_LARGE",
                &[("limit_mb", &limit_mb)],
                Some("checkZipContent"),
            )));
        }
        *total_bytes += amount;
        Ok(())
    }

    pub(super) fn extract_repo_archive<R: std::io::Read + std::io::Seek>(
        mut archive: zip::ZipArchive<R>,
        dest: &Path,
    ) -> Result<()> {
        if archive.is_empty() {
            return Err(anyhow!(format_skill_error(
                "EMPTY_ARCHIVE",
                &[],
                Some("checkRepoUrl"),
            )));
        }

        let root_name = {
            let first_file = archive.by_index(0)?;
            let name = first_file.name();
            name.split('/').next().unwrap_or("").to_string()
        };

        if archive.len() > MAX_ARCHIVE_ENTRIES {
            let count = archive.len().to_string();
            let limit = MAX_ARCHIVE_ENTRIES.to_string();
            return Err(anyhow!(format_skill_error(
                "ARCHIVE_TOO_MANY_ENTRIES",
                &[("count", &count), ("limit", &limit)],
                Some("checkZipContent"),
            )));
        }

        let mut total_bytes = 0;
        let mut symlinks: Vec<(PathBuf, String)> = Vec::new();

        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let Some(safe_path) = file.enclosed_name() else {
                log::warn!("跳过不安全的压缩包条目: {}", file.name());
                continue;
            };
            let Ok(relative_path) = safe_path.strip_prefix(&root_name) else {
                continue;
            };

            if relative_path.as_os_str().is_empty()
                || relative_path
                    .components()
                    .any(|component| matches!(component, Component::ParentDir))
            {
                continue;
            }

            let outpath = dest.join(relative_path);

            if file.is_symlink() {
                if let Some(target) = Self::read_symlink_target(&mut file, &mut total_bytes)? {
                    symlinks.push((outpath, target));
                }
            } else if file.is_dir() {
                Self::create_dir_all_within_budget(&outpath, &mut total_bytes)?;
            } else {
                if let Some(parent) = outpath.parent() {
                    Self::create_dir_all_within_budget(parent, &mut total_bytes)?;
                }
                Self::write_file_within_budget(&mut file, &outpath, &mut total_bytes)?;
            }
        }

        Self::resolve_symlinks_in_dir(dest, &symlinks, &mut total_bytes)?;

        Ok(())
    }

    pub(super) fn copy_dir_within_budget(
        src: &Path,
        dest: &Path,
        total_bytes: &mut u64,
    ) -> Result<()> {
        Self::create_dir_all_within_budget(dest, total_bytes)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            let dest_path = dest.join(entry.file_name());
            if path.is_dir() {
                Self::copy_dir_within_budget(&path, &dest_path, total_bytes)?;
            } else {
                Self::copy_file_within_budget(&path, &dest_path, total_bytes)?;
            }
        }
        Ok(())
    }

    pub(super) fn copy_file_within_budget(
        src: &Path,
        dest: &Path,
        total_bytes: &mut u64,
    ) -> Result<()> {
        let mut reader = fs::File::open(src)?;
        Self::write_file_within_budget(&mut reader, dest, total_bytes)
    }

    /// 递归复制目录
    pub(super) fn copy_dir_recursive(src: &Path, dest: &Path) -> Result<()> {
        fs::create_dir_all(dest)?;

        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            let dest_path = dest.join(entry.file_name());

            if path.is_dir() {
                Self::copy_dir_recursive(&path, &dest_path)?;
            } else {
                fs::copy(&path, &dest_path)?;
            }
        }

        Ok(())
    }
}
