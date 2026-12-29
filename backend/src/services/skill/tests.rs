use super::*;
use crate::database::Database;
use crate::settings::{update_settings, AppSettings};
use crate::test_support::TempUserHome;
use serial_test::serial;
use std::sync::Arc;

mod agy_projection;
mod missing;
mod update_fetch;

/// `#7772`：运行 Skill 留下的 `__pycache__/`、`*.pyc` 不属于 Skill 自身
/// 内容，必须在目录哈希里忽略，否则只跑一遍 Skill 就会改变哈希并被报为
/// 「有更新」，点更新又会触发整目录替换、覆盖本地修改。
#[test]
fn compute_dir_hash_ignores_python_bytecode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let baseline = dir.path().join("baseline");
    fs::create_dir(&baseline).expect("create baseline dir");
    fs::write(baseline.join("SKILL.md"), "---\nname: x\n---\n").expect("write skill");
    fs::write(baseline.join("helper.py"), "def f():\n    return 1\n").expect("write helper");
    let baseline_hash = SkillService::compute_dir_hash(&baseline).expect("baseline hash");

    // 复制一份并补上 `__pycache__/` 与同名 `.pyc`，其它内容不变。
    let with_bytecode = dir.path().join("with-bytecode");
    SkillService::copy_dir_recursive(&baseline, &with_bytecode).expect("copy baseline");
    fs::create_dir(with_bytecode.join("__pycache__")).expect("create pycache dir");
    fs::write(
        with_bytecode
            .join("__pycache__")
            .join("helper.cpython-311.pyc"),
        b"\x00\x00\x00\x00 bytecode blob \x00\x00",
    )
    .expect("write nested pyc");
    fs::write(
        with_bytecode.join("helper.pyc"),
        b"\x00\x00\x00\x00 standalone pyc \x00\x00",
    )
    .expect("write root pyc");
    let with_bytecode_hash =
        SkillService::compute_dir_hash(&with_bytecode).expect("with-bytecode hash");

    assert_eq!(
        baseline_hash, with_bytecode_hash,
        "__pycache__/ 与 *.pyc 不应影响目录哈希"
    );

    // 仍然要识别真正修改过的源文件。
    let edited = dir.path().join("edited");
    SkillService::copy_dir_recursive(&baseline, &edited).expect("copy edited");
    fs::write(edited.join("helper.py"), "def f():\n    return 2\n").expect("edit helper");
    let edited_hash = SkillService::compute_dir_hash(&edited).expect("edited hash");
    assert_ne!(
        baseline_hash, edited_hash,
        "修改过的源文件仍必须改变目录哈希"
    );
}

/// 上游仓库自带字节码时，#7772 修复前保存的缓存哈希按旧算法计入了
/// `.pyc`；检查更新要能认出它，而不是对未变化的 Skill 误报「有更新」。
#[test]
fn legacy_cached_hash_with_upstream_bytecode_is_recognized() {
    let dir = tempfile::tempdir().expect("tempdir");
    let remote = dir.path().join("remote");
    fs::create_dir_all(remote.join("__pycache__")).expect("create remote dir");
    fs::write(remote.join("SKILL.md"), "---\nname: x\n---\n").expect("write skill");
    fs::write(remote.join("helper.py"), "def f():\n    return 1\n").expect("write helper");
    fs::write(remote.join("helper.pyc"), b"\x00 shipped pyc \x00").expect("write pyc");
    fs::write(
        remote.join("__pycache__").join("helper.cpython-311.pyc"),
        b"\x00 shipped nested pyc \x00",
    )
    .expect("write nested pyc");

    let legacy_cached = SkillService::compute_legacy_dir_hash(&remote).expect("legacy hash");
    let new_remote = SkillService::compute_dir_hash(&remote).expect("new hash");
    assert_ne!(legacy_cached, new_remote, "上游带字节码时新旧算法结果不同");
    assert!(SkillService::is_legacy_hash_of(&legacy_cached, &remote));

    // 上游真的改了源文件：旧缓存对不上新内容，仍要报更新。
    let changed = dir.path().join("changed");
    SkillService::copy_dir_recursive(&remote, &changed).expect("copy remote");
    fs::write(changed.join("helper.py"), "def f():\n    return 2\n").expect("edit helper");
    assert!(!SkillService::is_legacy_hash_of(&legacy_cached, &changed));
}

#[test]
#[serial]
fn sync_to_openclaw_preserves_unmanaged_and_same_name_skills() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();
    let ssot = home.join(".cc-switch-web").join("skills");
    write_skill(&ssot.join("shared-name"), "Managed");
    let own_dir = home.join(".openclaw").join("skills");
    write_skill(&own_dir.join("shared-name"), "OpenClaw Own");
    write_skill(&own_dir.join("other"), "Other");
    let own_file = own_dir.join("shared-name").join("SKILL.md");
    let original = fs::read(&own_file).unwrap();
    let db = create_test_db();
    db.save_skill(&InstalledSkill {
        id: "local:shared-name".to_string(),
        name: "Shared".to_string(),
        description: None,
        directory: "shared-name".to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps {
            claude: true,
            ..Default::default()
        },
        installed_at: 0,
        content_hash: None,
        updated_at: 0,
    })
    .expect("save skill");
    SkillService::sync_to_app(&db, &AppType::OpenClaw).expect("no-op sync");
    assert_eq!(fs::read(&own_file).unwrap(), original);
    assert!(own_dir.join("other").join("SKILL.md").exists());
}

#[test]
fn resolve_skill_source_dir_falls_back_to_unique_metadata_name() {
    // tencent/WeChatReading: skills.sh returns `weread-skills`, while the
    // repository stores it at skills/SKILL.md with `name: weread-skills`.
    let temp = tempfile::tempdir().expect("tempdir");
    let skill_dir = temp.path().join("skills");
    write_skill(&skill_dir, "weread-skills");

    let resolved = SkillService::resolve_skill_source_dir(temp.path(), "weread-skills")
        .expect("skillId should resolve through the SKILL.md metadata name");

    assert_eq!(resolved, skill_dir);
}

#[test]
fn resolve_skill_source_dir_rejects_duplicate_metadata_names() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_skill(&temp.path().join("skills-a"), "duplicate-skill");
    write_skill(&temp.path().join("skills-b"), "duplicate-skill");

    let resolved = SkillService::resolve_skill_source_dir(temp.path(), "duplicate-skill");

    assert!(
        resolved.is_none(),
        "ambiguous metadata names must not select an arbitrary skill directory"
    );
}

#[test]
fn update_lookup_uses_unique_metadata_name_without_overriding_directory_match() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_skill(&temp.path().join("skills"), "weread-skills");
    let repo = SkillRepo {
        host: default_repo_host(),
        owner: "owner".to_string(),
        name: "repo".to_string(),
        branch: "main".to_string(),
        enabled: true,
    };
    let scan = || {
        let mut skills = Vec::new();
        SkillService::new()
            .scan_dir_recursive(temp.path(), temp.path(), &repo, &mut skills)
            .expect("scan skills");
        skills
    };

    let skills = scan();
    assert_eq!(
        SkillService::find_remote_skill_for_install(&skills, "weread-skills", None)
            .map(|skill| skill.directory.as_str()),
        Some("skills")
    );

    write_skill(&temp.path().join("other"), "weread-skills");
    assert!(
        SkillService::find_remote_skill_for_install(&scan(), "weread-skills", None).is_none(),
        "duplicate metadata names must remain ambiguous during updates"
    );

    write_skill(&temp.path().join("weread-skills"), "Other Skill");
    assert_eq!(
        SkillService::find_remote_skill_for_install(&scan(), "weread-skills", None)
            .map(|skill| skill.directory.as_str()),
        Some("weread-skills"),
        "an exact directory match must keep its original priority"
    );

    let root_only = tempfile::tempdir().expect("root tempdir");
    write_skill(root_only.path(), "Root Skill");
    let mut root_skills = Vec::new();
    SkillService::new()
        .scan_dir_recursive(root_only.path(), root_only.path(), &repo, &mut root_skills)
        .expect("scan root skill");
    assert!(
        SkillService::find_remote_skill_for_install(&root_skills, "removed-child", None).is_none(),
        "a removed child skill must not fall back to an unrelated root skill"
    );
}

#[test]
fn discovery_lists_one_copy_per_install_name_like_waza_layout() {
    // tw93/Waza 把每个技能放两份：skills/<名> 和 plugins/waza/skills/<名>。
    let temp = tempfile::tempdir().expect("tempdir");
    for name in ["check", "hunt"] {
        write_skill(&temp.path().join("plugins/waza/skills").join(name), name);
        write_skill(&temp.path().join("skills").join(name), name);
    }
    write_skill(&temp.path().join("b/Utils"), "utils-b");
    write_skill(&temp.path().join("a/utils"), "utils-a");
    let repo = SkillRepo {
        host: default_repo_host(),
        owner: "tw93".to_string(),
        name: "Waza".to_string(),
        branch: "main".to_string(),
        enabled: true,
    };
    let mut skills = Vec::new();
    SkillService::new()
        .scan_dir_recursive(temp.path(), temp.path(), &repo, &mut skills)
        .expect("scan skills");
    assert_eq!(skills.len(), 6, "检查更新要看到每一份，扫描本身不去重");

    SkillService::keep_one_per_install_name(&mut skills);
    let mut directories: Vec<_> = skills.iter().map(|s| s.directory.as_str()).collect();
    directories.sort_unstable();
    assert_eq!(directories, ["a/utils", "skills/check", "skills/hunt"]);
}

#[test]
fn update_lookup_prefers_persisted_source_path_after_metadata_rename() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_skill(&temp.path().join("skills"), "renamed-skill");
    write_skill(&temp.path().join("weread-skills"), "weread-skills");
    let repo = SkillRepo {
        host: default_repo_host(),
        owner: "owner".to_string(),
        name: "repo".to_string(),
        branch: "main".to_string(),
        enabled: true,
    };
    let mut skills = Vec::new();
    SkillService::new()
        .scan_dir_recursive(temp.path(), temp.path(), &repo, &mut skills)
        .expect("scan skills");

    let stored_url = "https://github.com/owner/repo/blob/main/skills/SKILL.md";
    assert_eq!(
        SkillService::find_remote_skill_for_install(&skills, "weread-skills", Some(stored_url),)
            .map(|skill| skill.directory.as_str()),
        Some("skills"),
        "persisted source path should survive metadata changes and competing matches"
    );
}

#[test]
fn downloaded_html_page_is_reported_as_invalid_archive() {
    let page = std::io::Cursor::new(b"<!DOCTYPE html><html><body>app</body></html>".to_vec());
    let err = SkillService::open_downloaded_archive(page).unwrap_err();
    let value: serde_json::Value = serde_json::from_str(&err.to_string()).unwrap();
    assert_eq!(value["code"], "ARCHIVE_INVALID");
    assert_eq!(value["suggestion"], "checkRepoUrl");
    // 不是 404，不能触发换分支重试
    assert!(!SkillService::is_branch_not_found(&err));
}

#[test]
fn extract_repo_archive_accepts_real_world_sized_skill_repos() {
    // #7475：hugohe3/ppt-master 整仓归档 13_248 条目，旧上限 10_000 把它当成
    // 压缩炸弹拒掉。下载的是整个仓库而非单个技能目录，上限必须容得下这种规模。
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    const ENTRIES: usize = 13_248;
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default();
        zip.start_file("ppt-master-main/skills/ppt-master/SKILL.md", opts)
            .unwrap();
        zip.write_all(b"---\nname: ppt-master\n---\n").unwrap();
        for i in 1..ENTRIES {
            zip.start_file(
                format!("ppt-master-main/skills/ppt-master/templates/t{i}.md"),
                opts,
            )
            .unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
    }

    let temp = tempfile::tempdir().expect("tempdir");
    let archive = zip::ZipArchive::new(std::io::Cursor::new(buf)).expect("archive parses");
    SkillService::extract_repo_archive(archive, temp.path())
        .expect("a 13k-entry skill repo must extract");
    assert!(temp.path().join("skills/ppt-master/SKILL.md").is_file());
    assert!(temp
        .path()
        .join(format!("skills/ppt-master/templates/t{}.md", ENTRIES - 1))
        .is_file());
}

#[test]
fn file_entries_are_charged_at_least_one_block() {
    // 空文件与小文件照样占 inode 和磁盘块。只按内容字节计费时，全是空文件的
    // 归档预算读数一直是 0，条目上限提高后就没有东西兜底了。
    let temp = tempfile::tempdir().expect("tempdir");

    let mut total_bytes = 0u64;
    let mut empty = std::io::Cursor::new(Vec::<u8>::new());
    SkillService::write_file_within_budget(
        &mut empty,
        &temp.path().join("empty"),
        &mut total_bytes,
    )
    .expect("within budget");
    assert_eq!(total_bytes, FILE_ENTRY_BUDGET_COST);

    let mut small = std::io::Cursor::new(vec![7u8; 64]);
    SkillService::write_file_within_budget(
        &mut small,
        &temp.path().join("small"),
        &mut total_bytes,
    )
    .expect("within budget");
    assert_eq!(total_bytes, 2 * FILE_ENTRY_BUDGET_COST);

    // 超过一块的文件按实际字节计，不重复加最小值
    let mut large = std::io::Cursor::new(vec![7u8; FILE_ENTRY_BUDGET_COST as usize + 1]);
    SkillService::write_file_within_budget(
        &mut large,
        &temp.path().join("large"),
        &mut total_bytes,
    )
    .expect("within budget");
    assert_eq!(total_bytes, 3 * FILE_ENTRY_BUDGET_COST + 1);

    // 预算只差一个字节就满，再写一个 1 字节文件也必须被拦下
    let mut total_bytes = MAX_ARCHIVE_TOTAL_BYTES - FILE_ENTRY_BUDGET_COST + 1;
    let mut tiny = std::io::Cursor::new(vec![7u8; 1]);
    let err = SkillService::write_file_within_budget(
        &mut tiny,
        &temp.path().join("tiny"),
        &mut total_bytes,
    )
    .expect_err("a file that would exceed the block budget must be rejected");
    assert!(
        err.to_string().contains("ARCHIVE_TOO_LARGE"),
        "unexpected error: {err}"
    );
}

#[test]
fn skill_state_lock_allows_snapshots_but_excludes_writers() {
    let first_reader = skill_state_read_guard();
    let second_reader = skill_state_read_guard();
    assert!(skill_state_lock().try_write().is_err());

    drop(second_reader);
    drop(first_reader);
    // 锁是全局的：并行的其他 Skills 用例可能正好短暂持锁，等一小会儿再判断
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while skill_state_lock().try_write().is_err() {
        assert!(
            std::time::Instant::now() < deadline,
            "writer still excluded after every snapshot reader was dropped"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn replace_dir_staged_keeps_installed_skill_when_copy_fails() {
    let root = tempfile::tempdir().expect("tempdir");
    let dest = root.path().join("skills").join("demo");
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("SKILL.md"), "old").unwrap();

    let missing_source = root.path().join("missing");
    assert!(SkillService::replace_dir_staged(&missing_source, &dest).is_err());

    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), "old");
    let leftovers: Vec<_> = fs::read_dir(dest.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != "demo")
        .collect();
    assert!(leftovers.is_empty(), "staging left behind: {leftovers:?}");
}

#[test]
fn replace_dir_staged_swaps_in_new_contents() {
    let root = tempfile::tempdir().expect("tempdir");
    let source = root.path().join("source");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(source.join("SKILL.md"), "new").unwrap();
    fs::write(source.join("nested").join("a.txt"), "a").unwrap();
    let dest = root.path().join("skills").join("demo");
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("SKILL.md"), "old").unwrap();
    fs::write(dest.join("stale.txt"), "stale").unwrap();

    SkillService::replace_dir_staged(&source, &dest).unwrap();

    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), "new");
    assert_eq!(
        fs::read_to_string(dest.join("nested").join("a.txt")).unwrap(),
        "a"
    );
    assert!(!dest.join("stale.txt").exists());
    assert_eq!(fs::read_dir(dest.parent().unwrap()).unwrap().count(), 1);
}

fn local_skill_snapshot(
    id: &str,
    dir_name: &str,
    repo_owner: Option<&str>,
    content_hash: &str,
) -> InstalledSkill {
    InstalledSkill {
        id: id.to_string(),
        name: "demo".to_string(),
        description: Some("old snapshot".to_string()),
        directory: dir_name.to_string(),
        repo_host: None,
        repo_owner: repo_owner.map(str::to_string),
        repo_name: repo_owner.map(|_| "repo".to_string()),
        repo_branch: repo_owner.map(|_| "main".to_string()),
        readme_url: None,
        apps: SkillApps::only(&AppType::Claude),
        installed_at: 1,
        content_hash: Some(content_hash.to_string()),
        updated_at: 0,
    }
}

#[test]
fn refresh_local_skill_metadata_updates_stale_snapshot() {
    let db = Arc::new(Database::memory().expect("memory db"));
    let ssot = tempfile::tempdir().expect("ssot tempdir");
    let dir_name = "demo-skill";
    let skill_dir = ssot.path().join(dir_name);
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: demo\ndescription: old snapshot\n---\nbody\n",
    )
    .unwrap();

    let installed =
        local_skill_snapshot(&format!("local:{dir_name}"), dir_name, None, "stale-hash");
    db.save_skill(&installed).unwrap();

    // 缓存哈希失配但文件未再变：回写真实哈希，description 保持原值
    let refreshed = SkillService::refresh_local_skill_metadata_in(ssot.path(), &db).unwrap();
    assert_eq!(refreshed, 1);
    let after = db.get_installed_skill(&installed.id).unwrap().unwrap();
    assert_eq!(after.description.as_deref(), Some("old snapshot"));
    assert_ne!(after.content_hash.as_deref(), Some("stale-hash"));
    let healed_hash = after.content_hash.clone();

    // 手动编辑 SKILL.md：description 随哈希一起刷新
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: demo\ndescription: edited externally\n---\nbody\n",
    )
    .unwrap();
    let refreshed = SkillService::refresh_local_skill_metadata_in(ssot.path(), &db).unwrap();
    assert_eq!(refreshed, 1);
    let after = db.get_installed_skill(&installed.id).unwrap().unwrap();
    assert_eq!(after.description.as_deref(), Some("edited externally"));
    assert_ne!(after.content_hash, healed_hash);
    assert!(after.apps.claude, "元数据刷新不能改应用开关");

    // 幂等：无变化时不再刷新
    let refreshed = SkillService::refresh_local_skill_metadata_in(ssot.path(), &db).unwrap();
    assert_eq!(refreshed, 0);
}

#[test]
fn refresh_local_skill_metadata_skips_repo_skills() {
    let db = Arc::new(Database::memory().expect("memory db"));
    let ssot = tempfile::tempdir().expect("ssot tempdir");
    let dir_name = "repo-skill";
    let skill_dir = ssot.path().join(dir_name);
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: repo\ndescription: edited externally\n---\nbody\n",
    )
    .unwrap();

    let installed = local_skill_snapshot(
        &format!("repo:{dir_name}"),
        dir_name,
        Some("owner"),
        "repo-hash",
    );
    db.save_skill(&installed).unwrap();

    let refreshed = SkillService::refresh_local_skill_metadata_in(ssot.path(), &db).unwrap();
    assert_eq!(refreshed, 0);
    let after = db.get_installed_skill(&installed.id).unwrap().unwrap();
    assert_eq!(after.description.as_deref(), Some("old snapshot"));
    assert_eq!(after.content_hash.as_deref(), Some("repo-hash"));
}

#[test]
fn refresh_local_skill_metadata_discards_candidates_changed_during_scan() {
    let db = Arc::new(Database::memory().expect("memory db"));
    let ssot = tempfile::tempdir().expect("ssot tempdir");
    let dir_name = "demo-skill";
    let skill_dir = ssot.path().join(dir_name);
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: demo\ndescription: edited externally\n---\nbody\n",
    )
    .unwrap();

    let installed =
        local_skill_snapshot(&format!("local:{dir_name}"), dir_name, None, "stale-hash");
    db.save_skill(&installed).unwrap();

    let candidates =
        SkillService::collect_local_skill_metadata_candidates(ssot.path(), &db).unwrap();
    assert_eq!(candidates.len(), 1);

    // 扫描完成后、写回之前发生了重装/并发更新：旧快照必须被丢弃。
    let mut concurrent = db.get_installed_skill(&installed.id).unwrap().unwrap();
    concurrent.description = Some("newer value".to_string());
    concurrent.content_hash = Some("newer-hash".to_string());
    concurrent.installed_at = 2;
    db.save_skill(&concurrent).unwrap();

    let _state_guard = skill_state_write_guard();
    let refreshed = SkillService::apply_local_skill_metadata_candidates(&db, candidates).unwrap();
    assert_eq!(refreshed, 0);
    let after = db.get_installed_skill(&installed.id).unwrap().unwrap();
    assert_eq!(after.description.as_deref(), Some("newer value"));
    assert_eq!(after.content_hash.as_deref(), Some("newer-hash"));
    assert_eq!(after.installed_at, 2);
}

fn temp_home() -> TempUserHome {
    let home = TempUserHome::new();
    reset_test_fs();
    home
}

fn reset_test_fs() {
    let home = crate::config::get_home_dir();
    for sub in [
        ".claude",
        ".codex",
        ".cc-switch",
        ".cc-switch-web",
        ".gemini",
        ".config",
        ".openclaw",
    ] {
        let path = home.join(sub);
        if path.exists() {
            let _ = fs::remove_dir_all(&path);
        }
    }
    let claude_json = home.join(".claude.json");
    if claude_json.exists() {
        let _ = fs::remove_file(&claude_json);
    }
    let _ = update_settings(AppSettings::default());
}

fn create_test_db() -> Arc<Database> {
    Arc::new(Database::init().expect("init db"))
}

fn write_skill(dir: &Path, name: &str) {
    fs::create_dir_all(dir).expect("create skill dir");
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Test skill\n---\n"),
    )
    .expect("write SKILL.md");
}

#[cfg(unix)]
fn symlink_dir(src: &Path, dest: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(src, dest)
}

#[cfg(windows)]
fn symlink_dir(src: &Path, dest: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_dir(src, dest)
}

#[test]
#[serial]
fn import_from_apps_respects_explicit_app_selection() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();

    write_skill(
        &home.join(".claude").join("skills").join("shared-skill"),
        "Shared",
    );
    write_skill(
        &home
            .join(".config")
            .join("opencode")
            .join("skills")
            .join("shared-skill"),
        "Shared",
    );

    let db = create_test_db();

    let imported = SkillService::import_from_apps(
        &db,
        vec![ImportSkillSelection {
            directory: "shared-skill".to_string(),
            apps: SkillApps {
                claude: false,
                codex: false,
                gemini: false,
                grokbuild: false,
                opencode: true,
                hermes: false,
                pi: false,
                mcode: false,
                kimi: false,
                agy: false,
                omp: false,
                dsh: false,
                copilot: false,
                workbuddy: false,
                codebuddy: false,
                zcode: false,
                qoder: false,
                stepcode: false,
            },
        }],
    )
    .expect("import skills");

    assert_eq!(imported.len(), 1, "expected exactly one imported skill");
    let skill = imported.first().expect("imported skill");
    assert!(skill.apps.opencode);
    assert!(!skill.apps.claude && !skill.apps.codex && !skill.apps.gemini);
}

#[test]
#[serial]
fn sync_to_app_removes_disabled_and_orphaned_ssot_symlinks() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();

    let ssot_dir = home.join(".cc-switch-web").join("skills");
    let disabled_skill = ssot_dir.join("disabled-skill");
    let orphan_skill = ssot_dir.join("orphan-skill");
    write_skill(&disabled_skill, "Disabled");
    write_skill(&orphan_skill, "Orphan");

    let opencode_skills_dir = home.join(".config").join("opencode").join("skills");
    fs::create_dir_all(&opencode_skills_dir).expect("create opencode skills dir");
    for (source, target) in [
        (&disabled_skill, opencode_skills_dir.join("disabled-skill")),
        (&orphan_skill, opencode_skills_dir.join("orphan-skill")),
    ] {
        if let Err(error) = symlink_dir(source, &target) {
            #[cfg(windows)]
            if error.raw_os_error() == Some(1314) {
                eprintln!(
                    "skipping symlink cleanup test: Windows symlink privilege is unavailable"
                );
                return;
            }

            panic!("create symlink {}: {error}", target.display());
        }
    }

    let db = create_test_db();
    db.save_skill(&InstalledSkill {
        id: "local:disabled-skill".to_string(),
        name: "Disabled".to_string(),
        description: None,
        directory: "disabled-skill".to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps {
            claude: false,
            codex: false,
            gemini: false,
            grokbuild: false,
            opencode: false,
            hermes: false,
            pi: false,
            mcode: false,
            kimi: false,
            agy: false,
            omp: false,
            dsh: false,
            copilot: false,
            workbuddy: false,
            codebuddy: false,
            zcode: false,
            qoder: false,
            stepcode: false,
        },
        installed_at: 0,
        content_hash: Some("disabled-hash".to_string()),
        updated_at: 0,
    })
    .expect("save disabled skill");

    SkillService::sync_to_app(&db, &AppType::OpenCode).expect("reconcile skills");

    assert!(!opencode_skills_dir.join("disabled-skill").exists());
    assert!(!opencode_skills_dir.join("orphan-skill").exists());
}

#[test]
#[serial]
fn sync_to_grokbuild_uses_grok_skills_directory() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();
    let source = home
        .join(".cc-switch-web")
        .join("skills")
        .join("grok-skill");
    write_skill(&source, "Grok Skill");
    let db = create_test_db();
    db.save_skill(&InstalledSkill {
        id: "local:grok-skill".to_string(),
        name: "Grok Skill".to_string(),
        description: None,
        directory: "grok-skill".to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps {
            grokbuild: true,
            ..Default::default()
        },
        installed_at: 0,
        content_hash: None,
        updated_at: 0,
    })
    .expect("save skill");

    SkillService::sync_to_app(&db, &AppType::GrokBuild).expect("sync Grok Build skill");

    assert!(home
        .join(".grok")
        .join("skills")
        .join("grok-skill")
        .join("SKILL.md")
        .exists());
}

/// 上游 06082e18：MiniMax Code 技能目录位于其数据目录下，自动同步只部署已启用的
/// Skill，不清理 CC Switch 之外安装的同名/未选中目录。
#[test]
#[serial]
fn sync_to_mcode_deploys_enabled_and_preserves_unmanaged_directories() {
    let _home = temp_home();
    std::env::remove_var("MINIMAX_DATA_DIR");
    std::env::remove_var("MAVIS_DATA_DIR");
    let home = crate::config::get_home_dir();
    let ssot = home.join(".cc-switch-web").join("skills");
    write_skill(&ssot.join("mcode-skill"), "MCode Skill");
    write_skill(&ssot.join("disabled-skill"), "Disabled");
    let mcode_skills = home.join(".minimax").join("skills");
    write_skill(&mcode_skills.join("user-skill"), "User");
    write_skill(&mcode_skills.join("disabled-skill"), "User Copy");

    let db = create_test_db();
    for (directory, mcode) in [("mcode-skill", true), ("disabled-skill", false)] {
        db.save_skill(&InstalledSkill {
            id: format!("local:{directory}"),
            name: directory.to_string(),
            description: None,
            directory: directory.to_string(),
            repo_host: None,
            repo_owner: None,
            repo_name: None,
            repo_branch: None,
            readme_url: None,
            apps: SkillApps {
                mcode,
                ..Default::default()
            },
            installed_at: 0,
            content_hash: None,
            updated_at: 0,
        })
        .expect("save skill");
    }

    assert_eq!(
        SkillService::get_app_skills_dir(&AppType::Mcode).unwrap(),
        mcode_skills
    );
    SkillService::sync_to_app(&db, &AppType::Mcode).expect("sync MCode skills");

    assert!(mcode_skills.join("mcode-skill").join("SKILL.md").exists());
    assert!(mcode_skills.join("user-skill").join("SKILL.md").exists());
    assert!(mcode_skills
        .join("disabled-skill")
        .join("SKILL.md")
        .exists());

    SkillService::toggle_app(&db, "local:mcode-skill", &AppType::Mcode, false)
        .expect("disable MCode skill");
    assert!(!mcode_skills.join("mcode-skill").exists());
    assert!(
        !db.get_installed_skill("local:mcode-skill")
            .unwrap()
            .unwrap()
            .apps
            .mcode
    );
}

#[test]
#[serial]
fn uninstall_skill_creates_backup_before_removing_ssot() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();

    let ssot_skill_dir = home
        .join(".cc-switch-web")
        .join("skills")
        .join("backup-skill");
    write_skill(&ssot_skill_dir, "Backup Skill");
    fs::write(ssot_skill_dir.join("prompt.md"), "backup me").expect("write prompt.md");

    let db = create_test_db();
    db.save_skill(&InstalledSkill {
        id: "local:backup-skill".to_string(),
        name: "Backup Skill".to_string(),
        description: Some("Back me up before uninstall".to_string()),
        directory: "backup-skill".to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps {
            claude: true,
            codex: false,
            gemini: false,
            grokbuild: false,
            opencode: false,
            hermes: false,
            pi: false,
            mcode: false,
            kimi: false,
            agy: false,
            omp: false,
            dsh: false,
            copilot: false,
            workbuddy: false,
            codebuddy: false,
            zcode: false,
            qoder: false,
            stepcode: false,
        },
        installed_at: 123,
        content_hash: Some("backup-hash".to_string()),
        updated_at: 0,
    })
    .expect("save skill");

    let result = SkillService::uninstall(&db, "local:backup-skill").expect("uninstall skill");
    let backup_path = result.backup_path.expect("backup path should be returned");
    let backup_dir = PathBuf::from(&backup_path);

    assert!(backup_dir.exists());
    assert!(backup_dir.join("skill").join("SKILL.md").exists());
    assert_eq!(
        fs::read_to_string(backup_dir.join("skill").join("prompt.md"))
            .expect("read backed up prompt"),
        "backup me"
    );

    let metadata: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(backup_dir.join("meta.json")).expect("read backup metadata"),
    )
    .expect("parse backup metadata");
    assert_eq!(metadata["skill"]["directory"], "backup-skill");
    assert_eq!(metadata["skill"]["name"], "Backup Skill");
    assert!(!ssot_skill_dir.exists());
    assert!(db
        .get_installed_skill("local:backup-skill")
        .expect("query skill")
        .is_none());
}

#[test]
#[serial]
fn restore_skill_backup_restores_files_to_ssot_and_current_app() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();

    let ssot_skill_dir = home
        .join(".cc-switch-web")
        .join("skills")
        .join("restore-skill");
    write_skill(&ssot_skill_dir, "Restore Skill");
    fs::write(ssot_skill_dir.join("prompt.md"), "restore me").expect("write prompt.md");

    let db = create_test_db();
    db.save_skill(&InstalledSkill {
        id: "local:restore-skill".to_string(),
        name: "Restore Skill".to_string(),
        description: Some("Bring the files back".to_string()),
        directory: "restore-skill".to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps {
            claude: true,
            codex: false,
            gemini: false,
            grokbuild: false,
            opencode: false,
            hermes: false,
            pi: false,
            mcode: false,
            kimi: false,
            agy: false,
            omp: false,
            dsh: false,
            copilot: false,
            workbuddy: false,
            codebuddy: false,
            zcode: false,
            qoder: false,
            stepcode: false,
        },
        installed_at: 456,
        content_hash: Some("restore-hash".to_string()),
        updated_at: 0,
    })
    .expect("save skill");

    let uninstall = SkillService::uninstall(&db, "local:restore-skill").expect("uninstall skill");
    let backup_id = Path::new(
        &uninstall
            .backup_path
            .expect("backup path should be returned on uninstall"),
    )
    .file_name()
    .expect("backup dir name")
    .to_string_lossy()
    .to_string();

    let restored = SkillService::restore_from_backup(&db, &backup_id, &AppType::Claude)
        .expect("restore from backup");

    assert_eq!(restored.directory, "restore-skill");
    assert!(restored.apps.claude);
    assert!(!restored.apps.codex && !restored.apps.gemini && !restored.apps.opencode);
    assert!(home
        .join(".cc-switch-web")
        .join("skills")
        .join("restore-skill")
        .join("prompt.md")
        .exists());
    assert!(home
        .join(".claude")
        .join("skills")
        .join("restore-skill")
        .join("prompt.md")
        .exists());
    assert!(db
        .get_installed_skill("local:restore-skill")
        .expect("query restored skill")
        .is_some());
}

#[test]
#[serial]
fn delete_skill_backup_removes_backup_directory() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();

    let ssot_skill_dir = home
        .join(".cc-switch-web")
        .join("skills")
        .join("delete-backup-skill");
    write_skill(&ssot_skill_dir, "Delete Backup Skill");

    let db = create_test_db();
    db.save_skill(&InstalledSkill {
        id: "local:delete-backup-skill".to_string(),
        name: "Delete Backup Skill".to_string(),
        description: Some("Remove my backup".to_string()),
        directory: "delete-backup-skill".to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps {
            claude: true,
            codex: false,
            gemini: false,
            grokbuild: false,
            opencode: false,
            hermes: false,
            pi: false,
            mcode: false,
            kimi: false,
            agy: false,
            omp: false,
            dsh: false,
            copilot: false,
            workbuddy: false,
            codebuddy: false,
            zcode: false,
            qoder: false,
            stepcode: false,
        },
        installed_at: 789,
        content_hash: Some("delete-backup-hash".to_string()),
        updated_at: 0,
    })
    .expect("save skill");

    let uninstall =
        SkillService::uninstall(&db, "local:delete-backup-skill").expect("uninstall skill");
    let backup_path = uninstall
        .backup_path
        .expect("backup path should be returned on uninstall");
    let backup_id = Path::new(&backup_path)
        .file_name()
        .expect("backup dir name")
        .to_string_lossy()
        .to_string();

    assert!(Path::new(&backup_path).exists());
    SkillService::delete_backup(&backup_id).expect("delete backup");
    assert!(!Path::new(&backup_path).exists());
    assert!(SkillService::list_backups()
        .expect("list backups")
        .into_iter()
        .all(|entry| entry.backup_id != backup_id));
}

#[test]
#[serial]
fn migration_snapshot_overrides_multi_source_directory_inference() {
    let _home = temp_home();
    let home = crate::config::get_home_dir();

    write_skill(
        &home.join(".claude").join("skills").join("demo-skill"),
        "Demo",
    );
    write_skill(
        &home
            .join(".config")
            .join("opencode")
            .join("skills")
            .join("demo-skill"),
        "Demo",
    );

    let db = create_test_db();
    db.set_setting(
        "skills_ssot_migration_snapshot",
        r#"[{"directory":"demo-skill","app_type":"claude"}]"#,
    )
    .expect("seed migration snapshot");

    let count = migrate_skills_to_ssot(&db).expect("migrate skills to ssot");
    assert_eq!(count, 1);

    let skills = db.get_all_installed_skills().expect("get skills");
    let migrated = skills
        .values()
        .find(|skill| skill.directory == "demo-skill")
        .expect("migrated demo-skill");

    assert!(migrated.apps.claude);
    assert!(!migrated.apps.opencode);
}

#[test]
fn skill_paths_and_repo_refs_reject_traversal() {
    assert_eq!(
        SkillService::require_valid_directory("my-skill").expect("valid directory"),
        "my-skill"
    );
    for bad in ["..", "../../etc", "a/b", "a\\b", ".hidden", "C:\\evil"] {
        assert!(SkillService::require_valid_directory(bad).is_err());
    }

    assert!(SkillService::validate_repo_ref("owner", "repo", "feature/topic").is_ok());
    for branch in [
        "../../../releases/download/v1/evil",
        "../x",
        "a/./b",
        "a/../../b",
        "frag#ment",
        "pct%2e%2e",
    ] {
        assert!(SkillService::validate_repo_ref("owner", "repo", branch).is_err());
    }
}

#[test]
fn create_symlink_error_message_keeps_the_os_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source = temp.path().join("source");
    let dest = temp.path().join("dest");
    fs::create_dir_all(&source).expect("create source");
    fs::create_dir_all(&dest).expect("occupy dest");

    // 命令层用 to_string() 传给前端，系统错误必须在这一层就可见。
    let message = SkillService::create_symlink(&source, &dest)
        .expect_err("dest already exists")
        .to_string();

    assert!(message.contains("创建符号链接失败"), "{message}");
    assert!(message.contains("os error"), "{message}");
}

/// 上游 #9668：托管副本已丢失、应用目录只剩指向它的悬空链接时也要能卸载。
/// Web 的卸载不检查应用目录里的部署形态，悬空链接本来就会被移除，这里留回归用例。
#[test]
#[serial]
fn uninstall_removes_a_dangling_link_to_a_missing_managed_copy() {
    for app in [AppType::Dsh, AppType::Agy] {
        let _home = temp_home();
        let db = create_test_db();
        let mut skill = poisoned_skill("owner/repo:skill", "test-skill");
        skill.apps.set_enabled_for(&app, true);
        db.save_skill(&skill).unwrap();
        let source = SkillService::get_ssot_dir().unwrap().join("test-skill");
        let native = SkillService::get_app_skills_dir(&app)
            .unwrap()
            .join("test-skill");
        write_skill(&source, "managed");
        fs::create_dir_all(native.parent().unwrap()).unwrap();
        let linked = SkillService::create_symlink(&source, &native);
        #[cfg(windows)]
        if linked.is_err() {
            return;
        }
        linked.unwrap();
        fs::remove_dir_all(&source).unwrap();

        SkillService::uninstall(&db, &skill.id).expect("uninstall with a missing managed copy");

        assert!(db.get_installed_skill(&skill.id).unwrap().is_none());
        assert!(
            !SkillService::is_symlink(&native),
            "dangling link must be removed"
        );
    }
}

/// 上游 f34d55b77：没勾选的应用里只清 CC Switch 放的副本，用户自己的同名 Skill 在同步和
/// 卸载后都要留着。
#[test]
#[serial]
fn sync_and_uninstall_keep_an_apps_own_skill_of_the_same_name() {
    let _home = temp_home();
    let db = create_test_db();
    let ssot_dir = SkillService::get_ssot_dir().unwrap();
    let codex_dir = SkillService::get_app_skills_dir(&AppType::Codex).unwrap();
    for name in ["foo", "bar"] {
        let mut skill = poisoned_skill(&format!("local:{name}"), name);
        skill.apps.set_enabled_for(&AppType::Claude, true);
        db.save_skill(&skill).unwrap();
        write_skill(&ssot_dir.join(name), "managed");
    }
    // Codex 里的 foo 是用户自己的，bar 是以前同步过去、内容一致的副本
    write_skill(&codex_dir.join("foo"), "user copy");
    let notes = codex_dir.join("foo").join("notes.txt");
    fs::write(&notes, "only here").unwrap();
    write_skill(&codex_dir.join("bar"), "managed");

    SkillService::sync_to_app(&db, &AppType::Codex).unwrap();
    assert!(notes.exists(), "同步后");
    assert!(
        !codex_dir.join("bar").exists(),
        "CC Switch 放的、没勾选的副本照常清理"
    );

    write_skill(&codex_dir.join("bar"), "managed");
    SkillService::uninstall(&db, "local:bar").unwrap();
    assert!(
        !codex_dir.join("bar").exists(),
        "卸载时内容一致的副本照常清理"
    );

    SkillService::sync_to_app(&db, &AppType::Claude).unwrap();
    let claude_copy = SkillService::get_app_skills_dir(&AppType::Claude)
        .unwrap()
        .join("foo");
    assert!(claude_copy.exists());
    SkillService::uninstall(&db, "local:foo").unwrap();
    assert!(notes.exists(), "卸载后");
    assert!(!claude_copy.exists() && !SkillService::is_symlink(&claude_copy));
    assert!(!ssot_dir.join("foo").exists());
}

/// 只测卸载这一条路径：不先同步，没勾选的应用里用户自己的同名 Skill 也不能被带走。
#[test]
#[serial]
fn uninstall_alone_keeps_an_unselected_apps_own_skill() {
    let _home = temp_home();
    let db = create_test_db();
    let mut skill = poisoned_skill("local:foo", "foo");
    skill.apps.set_enabled_for(&AppType::Claude, true);
    db.save_skill(&skill).unwrap();
    write_skill(
        &SkillService::get_ssot_dir().unwrap().join("foo"),
        "managed",
    );
    let own = SkillService::get_app_skills_dir(&AppType::Codex)
        .unwrap()
        .join("foo");
    write_skill(&own, "user copy");

    SkillService::uninstall(&db, "local:foo").unwrap();
    assert!(own.join("SKILL.md").exists());
}

#[cfg(unix)]
#[test]
#[serial]
fn migrate_storage_reports_skills_an_app_could_not_relink() {
    use std::os::unix::fs::PermissionsExt;

    let _home = temp_home();
    let db = create_test_db();
    let mut skill = poisoned_skill("owner/repo:skill", "test-skill");
    skill.apps.set_enabled_for(&AppType::Claude, true);
    db.save_skill(&skill).expect("save skill");
    write_skill(
        &SkillService::get_ssot_dir().unwrap().join("test-skill"),
        "managed",
    );
    SkillService::sync_to_app_dir("test-skill", &AppType::Claude).expect("enable skill");

    // Claude 的 skills 目录只读：旧链接摘不掉，也建不了新链接。
    let claude_dir = SkillService::get_app_skills_dir(&AppType::Claude).unwrap();
    fs::set_permissions(&claude_dir, fs::Permissions::from_mode(0o555)).unwrap();
    // root（如 Docker 里跑测试）不受目录权限限制，造不出「重链失败」，跳过。
    let probe = claude_dir.join(".write-probe");
    if fs::write(&probe, b"").is_ok() {
        let _ = fs::remove_file(&probe);
        fs::set_permissions(&claude_dir, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("skipped: directory permissions are not enforced for this user (root?)");
        return;
    }
    let result = SkillService::migrate_storage(&db, SkillStorageLocation::Unified);
    fs::set_permissions(&claude_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let result = result.expect("migration itself completes");

    assert_eq!(result.migrated_count, 1);
    assert!(
        result
            .errors
            .iter()
            .any(|error| error.starts_with("claude/test-skill: ")),
        "{:?}",
        result.errors
    );
}

/// 停用的应用、以及覆盖前要核对归属的应用，搬家后链接都要指向新位置；停用的不补新的。
#[test]
#[serial]
fn migrate_storage_relinks_disabled_and_ownership_checked_apps() {
    let _home = temp_home();
    let db = create_test_db();
    let mut skill = poisoned_skill("owner/repo:skill", "test-skill");
    for app in [AppType::Claude, AppType::Kimi, AppType::Gemini] {
        skill.apps.set_enabled_for(&app, true);
    }
    db.save_skill(&skill).expect("save skill");
    let old_dir = SkillService::get_ssot_dir().unwrap();
    write_skill(&old_dir.join("test-skill"), "managed");
    let link = |app: &AppType| {
        SkillService::get_app_skills_dir(app)
            .unwrap()
            .join("test-skill")
    };
    for app in [AppType::Claude, AppType::Kimi] {
        fs::create_dir_all(link(&app).parent().unwrap()).unwrap();
        SkillService::create_symlink(&old_dir.join("test-skill"), &link(&app)).unwrap();
    }

    let _scope = crate::scope::enable_only_for_test(&[AppType::Kimi]);
    let result = SkillService::migrate_storage(&db, SkillStorageLocation::Unified).unwrap();

    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert!(!old_dir.join("test-skill").exists());
    let new_dir = SkillService::get_ssot_dir().unwrap();
    assert_ne!(new_dir, old_dir);
    for app in [AppType::Claude, AppType::Kimi] {
        assert!(link(&app).join("SKILL.md").exists(), "{app:?}");
        assert!(
            SkillService::is_symlink_to_ssot(&link(&app), &new_dir),
            "{app:?}"
        );
    }
    assert!(!link(&AppType::Gemini).exists());
}

#[test]
#[serial]
fn migrate_storage_reports_an_app_whose_skills_dir_cannot_be_read() {
    let _home = temp_home();
    let db = create_test_db();
    let skill = poisoned_skill("owner/repo:skill", "test-skill");
    db.save_skill(&skill).expect("save skill");
    write_skill(
        &SkillService::get_ssot_dir().unwrap().join("test-skill"),
        "managed",
    );
    // Codex 的 skills 路径被一个普通文件占了，整应用的重链都做不了。
    let codex_dir = SkillService::get_app_skills_dir(&AppType::Codex).unwrap();
    fs::create_dir_all(codex_dir.parent().unwrap()).unwrap();
    fs::write(&codex_dir, "not a directory").unwrap();

    let result = SkillService::migrate_storage(&db, SkillStorageLocation::Unified)
        .expect("migration itself completes");

    assert_eq!(result.migrated_count, 1);
    assert!(
        result
            .errors
            .iter()
            .any(|error| error.starts_with("codex: ")),
        "{:?}",
        result.errors
    );
}

#[test]
fn repo_archive_skips_traversal_and_self_containing_symlink() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let options = SimpleFileOptions::default();
        zip.start_file("repo-main/SKILL.md", options).unwrap();
        zip.write_all(b"---\nname: safe\n---\n").unwrap();
        zip.start_file("repo-main/../escaped.txt", options).unwrap();
        zip.write_all(b"unsafe").unwrap();
        zip.add_directory("repo-main/dir/", options).unwrap();
        zip.add_symlink("repo-main/dir/link", "..", options)
            .unwrap();
        zip.finish().unwrap();
    }

    let temp = tempfile::tempdir().unwrap();
    let dest = temp.path().join("nested").join("dest");
    fs::create_dir_all(&dest).unwrap();
    let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    SkillService::extract_repo_archive(archive, &dest).unwrap();

    assert!(dest.join("SKILL.md").is_file());
    assert!(!temp.path().join("nested").join("escaped.txt").exists());
    assert!(!dest.join("dir").join("link").exists());
}

#[test]
fn w3_source_resolution_uses_inner_skill_instead_of_same_name_wrapper() {
    let temp = tempfile::tempdir().unwrap();
    let wrapper = temp.path().join("ast-grep");
    fs::create_dir_all(wrapper.join(".claude-plugin")).unwrap();
    let real_skill = wrapper.join("skills").join("ast-grep");
    write_skill(&real_skill, "ast-grep");

    assert_eq!(
        SkillService::resolve_skill_source_dir(temp.path(), "ast-grep"),
        Some(real_skill)
    );
}

#[test]
fn resolve_skill_source_dir_finds_skill_under_hidden_client_dir() {
    // #10040：nextlevelbuilder/ui-ux-pro-max-skill 只把技能放在
    // .claude/skills/ui-ux-pro-max，skills.sh 只给 skillId。
    let temp = tempfile::tempdir().expect("tempdir");
    let hidden_skill = temp
        .path()
        .join(".claude")
        .join("skills")
        .join("ui-ux-pro-max");
    write_skill(&hidden_skill, "ui-ux-pro-max");
    write_skill(
        &temp
            .path()
            .join("cli")
            .join("assets")
            .join("skills")
            .join("brand"),
        "brand",
    );

    let resolved = SkillService::resolve_skill_source_dir(temp.path(), "ui-ux-pro-max")
        .expect("skill stored only under .claude/skills should resolve");

    assert_eq!(resolved, hidden_skill);
}

#[test]
fn resolve_skill_source_dir_prefers_visible_copy_over_hidden_dir() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_skill(
        &temp.path().join(".agents").join("skills").join("foo"),
        "foo",
    );
    let visible = temp.path().join("skills").join("foo");
    write_skill(&visible, "foo");

    let resolved =
        SkillService::resolve_skill_source_dir(temp.path(), "foo").expect("should resolve foo");

    assert_eq!(resolved, visible);
}

#[test]
fn find_skill_dir_by_name_never_enters_git_dir() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_skill(&temp.path().join(".git").join("foo"), "foo");

    assert!(SkillService::find_skill_dir_by_name(temp.path(), "foo").is_none());
}

#[test]
fn w3_resolved_source_builds_nested_readme_path() {
    let root = Path::new("repo");
    let source = root.join("skills").join("category").join("demo");
    assert_eq!(
        SkillService::doc_path_for_source(root, &source),
        Some("skills/category/demo/SKILL.md".to_string())
    );
    assert_eq!(
        SkillService::choose_doc_path(
            Some("skills/category/demo/SKILL.md".to_string()),
            Some("https://github.com/o/r"),
            "demo",
        ),
        "skills/category/demo/SKILL.md"
    );
}

#[test]
fn w3_update_check_ignores_cached_hash_when_ssot_dir_is_missing() {
    let ssot = tempfile::tempdir().unwrap();
    assert_eq!(
        SkillService::local_hash_for_update_check(ssot.path(), "demo", Some("cached")),
        None
    );
}
fn poisoned_skill(id: &str, directory: &str) -> InstalledSkill {
    InstalledSkill {
        id: id.to_string(),
        name: "poisoned".to_string(),
        description: None,
        directory: directory.to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps::default(),
        installed_at: 0,
        content_hash: None,
        updated_at: 0,
    }
}
fn repo(owner: &str, name: &str, enabled: bool) -> SkillRepo {
    SkillRepo {
        host: default_repo_host(),
        owner: owner.to_string(),
        name: name.to_string(),
        branch: "main".to_string(),
        enabled,
    }
}

#[tokio::test]
async fn discover_report_lists_unreadable_repos_and_ignores_disabled_ones() {
    let remote = tempfile::tempdir().expect("remote repo");
    write_skill(&remote.path().join("pdf"), "pdf");
    let service = SkillService {
        repo_fixture: Some(remote.path().to_path_buf()),
        ..SkillService::new()
    };

    let report = service
        .discover_available_report(
            vec![
                repo("owner", "repo", true),
                // 坐标不合法：下载前就失败，不碰网络
                repo("bad owner!", "broken", true),
                // 停用的仓库不读，也不该出现在失败里
                repo("bad owner?", "disabled", false),
            ],
            false,
        )
        .await
        .expect("discover report");

    assert_eq!(
        report
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect::<Vec<_>>(),
        vec!["pdf"]
    );
    assert_eq!(report.failures.len(), 1);
    let failure = &report.failures[0];
    assert_eq!(
        (
            failure.owner.as_str(),
            failure.name.as_str(),
            failure.branch.as_str()
        ),
        ("bad owner!", "broken", "main")
    );
    assert!(
        failure.error.contains("INVALID_REPO_REF"),
        "unexpected error: {}",
        failure.error
    );
}

#[tokio::test]
async fn discover_reuses_cached_repos_unless_forced() {
    let remote = tempfile::tempdir().expect("remote repo");
    write_skill(&remote.path().join("pdf"), "pdf");
    let service = SkillService {
        repo_fixture: Some(remote.path().to_path_buf()),
        ..SkillService::new()
    };
    let repos = || vec![repo("owner", "repo", true)];

    let first = service
        .discover_available_report(repos(), false)
        .await
        .expect("first discover");
    assert_eq!(first.skills.len(), 1);

    // 仓库里多了一个 Skill：缓存期内不重新下载，强制刷新才看得到
    write_skill(&remote.path().join("docx"), "docx");
    let cached = service
        .discover_available_report(repos(), false)
        .await
        .expect("cached discover");
    assert_eq!(cached.skills.len(), 1);
    let single = service.discover_repo(&repo("owner", "repo", true)).await;
    assert_eq!(single.skills.len(), 1);

    let forced = service
        .discover_available_report(repos(), true)
        .await
        .expect("forced discover");
    assert_eq!(forced.skills.len(), 2);
    // 强制刷新的结果写回缓存
    let single = service.discover_repo(&repo("owner", "repo", true)).await;
    assert_eq!(single.skills.len(), 2);
}

#[tokio::test]
async fn discover_repo_reports_failure_and_skips_disabled_repo() {
    let service = SkillService::new();

    let failed = service
        .discover_repo(&repo("bad owner!", "broken", true))
        .await;
    assert!(failed.skills.is_empty());
    assert_eq!(failed.failures.len(), 1);
    assert!(failed.failures[0].error.contains("INVALID_REPO_REF"));

    let disabled = service
        .discover_repo(&repo("bad owner!", "broken", false))
        .await;
    assert!(disabled.skills.is_empty());
    assert!(disabled.failures.is_empty());
}

#[tokio::test]
#[serial_test::serial]
async fn check_updates_report_lists_unreadable_repos() {
    let _home = temp_home();
    let db = Arc::new(Database::memory().expect("memory db"));
    let mut installed = poisoned_skill("bad owner!/broken:skill", "skill");
    installed.repo_owner = Some("bad owner!".to_string());
    installed.repo_name = Some("broken".to_string());
    installed.repo_branch = Some("main".to_string());
    db.save_skill(&installed).expect("seed installed skill");

    let report = SkillService::new()
        .check_updates_report(&db, None)
        .await
        .expect("check updates report");

    assert!(report.updates.is_empty());
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].owner, "bad owner!");
    assert_eq!(report.failures[0].name, "broken");
    assert!(report.failures[0].error.contains("INVALID_REPO_REF"));
}

fn build_skills_zip(dirs: &[&str]) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default();
        for dir in dirs {
            zip.start_file(format!("{dir}/SKILL.md"), opts).unwrap();
            zip.write_all(format!("---\nname: {dir}\ndescription: zipped\n---\n").as_bytes())
                .unwrap();
        }
        zip.finish().unwrap();
    }
    buf
}

/// #3749：ZIP 里和已安装 Skill 同名的被跳过时要如实返回，而不是让界面说「ZIP 中没有技能」。
#[test]
#[serial_test::serial]
fn install_from_zip_reports_skills_skipped_for_taken_directory() {
    let _home = temp_home();
    let db = Arc::new(Database::memory().expect("memory db"));
    let mut existing = poisoned_skill("local:my-helper", "my-helper");
    existing.name = "My Helper".to_string();
    db.save_skill(&existing).expect("seed existing skill");

    let zip_path = _home.path().join("team.zip");
    fs::write(&zip_path, build_skills_zip(&["My-Helper", "fresh"])).expect("write zip");

    let result =
        SkillService::install_from_zip(&db, &zip_path, &AppType::Claude).expect("install from zip");

    assert_eq!(
        result
            .installed
            .iter()
            .map(|skill| skill.directory.as_str())
            .collect::<Vec<_>>(),
        vec!["fresh"]
    );
    assert_eq!(
        result.skipped,
        vec![ZipSkippedSkill {
            directory: "My-Helper".to_string(),
            existing_id: "local:my-helper".to_string(),
            existing_name: "My Helper".to_string(),
        }]
    );

    // 全部同名：不再报错，安装列表为空、跳过列表如实给出
    let only_taken = _home.path().join("taken.zip");
    fs::write(&only_taken, build_skills_zip(&["fresh"])).expect("write zip");
    let result = SkillService::install_from_zip(&db, &only_taken, &AppType::Claude)
        .expect("all-skipped ZIP is not an error");
    assert!(result.installed.is_empty());
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].existing_id, "local:fresh");
}

#[test]
#[serial_test::serial]
fn resync_all_apps_reports_each_app_and_failed_skills() {
    let _home = temp_home();
    let ssot_dir = SkillService::get_ssot_dir().expect("ssot dir");
    write_skill(&ssot_dir.join("good-skill"), "good");

    let db = Arc::new(Database::memory().expect("memory db"));
    let mut good = poisoned_skill("owner/repo:good", "good-skill");
    good.name = "good".to_string();
    good.apps = SkillApps::only(&AppType::Claude);
    good.apps.codex = true;
    db.save_skill(&good).expect("seed good row");
    let mut bad = poisoned_skill("owner/repo:bad", "../../escape-sync");
    bad.apps = SkillApps::only(&AppType::Claude);
    db.save_skill(&bad).expect("seed poisoned row");

    let outcomes = SkillService::resync_all_apps(&db);

    let apps: Vec<&str> = outcomes.iter().map(|o| o.app.as_str()).collect();
    assert!(!apps.contains(&"claude-desktop") && !apps.contains(&"pi"));
    assert!(apps.contains(&"claude") && apps.contains(&"codex"));

    let claude = outcomes.iter().find(|o| o.app == "claude").unwrap();
    assert!(!claude.ok);
    assert!(claude.error.is_none());
    assert_eq!(claude.failed_skills.len(), 1);
    assert_eq!(claude.failed_skills[0].directory, "../../escape-sync");

    let codex = outcomes.iter().find(|o| o.app == "codex").unwrap();
    assert!(codex.ok, "codex should sync: {codex:?}");
    for app in [AppType::Claude, AppType::Codex] {
        let dir = SkillService::get_app_skills_dir(&app).expect("app dir");
        assert!(dir.join("good-skill").join("SKILL.md").exists());
    }
    assert!(outcomes.iter().filter(|o| o.app != "claude").all(|o| o.ok));
}

/// OpenClaw 不支持 Skills，`~/.openclaw/skills` 归它自己：里面和受管 Skill 同名的
/// 真实目录不能被当成「已关掉的投影」删掉。
#[test]
#[serial_test::serial]
fn resync_all_apps_leaves_openclaw_skills_dir_alone() {
    let _home = temp_home();
    let ssot_dir = SkillService::get_ssot_dir().expect("ssot dir");
    write_skill(&ssot_dir.join("shared-name"), "managed copy");

    let openclaw_dir = SkillService::get_app_skills_dir(&AppType::OpenClaw).expect("dir");
    let own_skill = openclaw_dir.join("shared-name").join("SKILL.md");
    fs::create_dir_all(own_skill.parent().unwrap()).unwrap();
    fs::write(&own_skill, "openclaw's own skill").unwrap();
    write_skill(&openclaw_dir.join("other"), "untouched");

    let db = Arc::new(Database::memory().expect("memory db"));
    let mut skill = poisoned_skill("owner/repo:shared", "shared-name");
    skill.name = "shared".to_string();
    skill.apps = SkillApps::only(&AppType::Claude);
    db.save_skill(&skill).expect("seed row");

    let outcomes = SkillService::resync_all_apps(&db);

    assert!(outcomes.iter().all(|o| o.app != "openclaw"));
    assert!(outcomes.iter().all(|o| o.ok), "{outcomes:?}");
    assert_eq!(
        fs::read_to_string(&own_skill).unwrap(),
        "openclaw's own skill"
    );
    assert!(openclaw_dir.join("other").join("SKILL.md").exists());

    // 切换供应商走的同一条同步也不能碰它
    SkillService::sync_to_app(&db, &AppType::OpenClaw).expect("no-op sync");
    assert!(own_skill.exists());
}

fn branch_fallback_repo(branch: &str) -> SkillRepo {
    SkillRepo {
        host: default_repo_host(),
        owner: "acme".to_string(),
        name: "skills".to_string(),
        branch: branch.to_string(),
        enabled: true,
    }
}

fn http404_error() -> anyhow::Error {
    anyhow!(format_skill_error(
        "DOWNLOAD_FAILED",
        &[("status", "404")],
        Some("http404"),
    ))
}

/// 按分支名返回预设结果，并记下实际尝试过的分支。
async fn run_branch_fallback(
    repo: &SkillRepo,
    mut outcome: impl FnMut(&str) -> Result<()>,
) -> (Result<String>, Vec<String>) {
    let mut attempted = Vec::new();
    let platform = SkillService::default_platform(&repo.host);
    let result = SkillService::try_repo_branches(repo, platform, false, |url| {
        let branch = url
            .rsplit('/')
            .next()
            .and_then(|file| file.strip_suffix(".zip"))
            .unwrap()
            .to_string();
        let result = outcome(&branch);
        attempted.push(branch);
        async move { result }
    })
    .await
    .map(|((), branch)| branch);
    (result, attempted)
}

fn error_json(error: &anyhow::Error) -> serde_json::Value {
    serde_json::from_str(&error.to_string()).expect("structured skill error")
}

#[tokio::test]
async fn branch_fallback_keeps_non_404_error_from_main() {
    let repo = branch_fallback_repo("main");

    // 超过下载上限：不再去试 master，原始错误原样报出
    let (result, attempted) = run_branch_fallback(&repo, |branch| match branch {
        "main" => Err(anyhow!(format_skill_error(
            "ARCHIVE_DOWNLOAD_TOO_LARGE",
            &[("limit_mb", "512")],
            None,
        ))),
        _ => Err(http404_error()),
    })
    .await;
    assert_eq!(attempted, ["main"]);
    let err = error_json(&result.unwrap_err());
    assert_eq!(err["code"], "ARCHIVE_DOWNLOAD_TOO_LARGE");
    assert_eq!(err["context"]["limit_mb"], "512");

    // 超时（结构化与 reqwest 那种非结构化两种形状）同样不被 master 的 404 盖掉
    let (result, attempted) = run_branch_fallback(&repo, |branch| match branch {
        "main" => Err(anyhow!(format_skill_error(
            "DOWNLOAD_TIMEOUT",
            &[("timeout", "30")],
            Some("checkNetwork"),
        ))),
        _ => Err(http404_error()),
    })
    .await;
    assert_eq!(attempted, ["main"]);
    assert_eq!(error_json(&result.unwrap_err())["code"], "DOWNLOAD_TIMEOUT");

    let (result, attempted) = run_branch_fallback(&repo, |branch| match branch {
        "main" => Err(anyhow!("operation timed out")),
        _ => Err(http404_error()),
    })
    .await;
    assert_eq!(attempted, ["main"]);
    assert_eq!(result.unwrap_err().to_string(), "operation timed out");
}

#[tokio::test]
async fn stalled_download_stops_branch_fallback_and_carries_repo_coordinates() {
    // 下载停滞换个分支也不会好：不去试 master，停滞原因原样报出并补上坐标
    let (result, attempted) =
        run_branch_fallback(&branch_fallback_repo("main"), |branch| match branch {
            "main" => Err(SkillService::download_stalled_error()),
            _ => Err(http404_error()),
        })
        .await;
    assert_eq!(attempted, ["main"]);
    let err = error_json(&result.unwrap_err());
    assert_eq!(err["code"], "DOWNLOAD_STALLED");
    assert_eq!(err["context"]["owner"], "acme");
    assert_eq!(err["context"]["name"], "skills");
    assert_eq!(err["context"]["timeout"], "60");
    assert_eq!(err["suggestion"], "checkNetwork");
}

#[test]
fn total_download_timeout_reports_the_real_ceiling() {
    let err: serde_json::Value = serde_json::from_str(&SkillService::download_timeout_error(
        &branch_fallback_repo("main"),
    ))
    .expect("structured skill error");
    assert_eq!(err["code"], "DOWNLOAD_TIMEOUT");
    assert_eq!(
        err["context"]["timeout"],
        DOWNLOAD_TOTAL_TIMEOUT.as_secs().to_string()
    );
}

#[tokio::test]
async fn branch_fallback_moves_on_only_after_404() {
    // main 404、master 成功：装得上，且记下真实分支
    let (result, attempted) =
        run_branch_fallback(&branch_fallback_repo("main"), |branch| match branch {
            "master" => Ok(()),
            _ => Err(http404_error()),
        })
        .await;
    assert_eq!(result.unwrap(), "master");
    assert_eq!(attempted, ["main", "master"]);

    // 自定义分支 404 时照旧回落到 main
    let (result, attempted) =
        run_branch_fallback(&branch_fallback_repo("dev"), |branch| match branch {
            "main" => Ok(()),
            _ => Err(http404_error()),
        })
        .await;
    assert_eq!(result.unwrap(), "main");
    assert_eq!(attempted, ["dev", "main"]);
}

#[tokio::test]
async fn branch_fallback_error_carries_repo_coordinates() {
    // 只有 master 的仓库在 master 上出错：报的是 master 的错误，
    // 且补上前端文案插值要用的 owner / name
    let (result, attempted) =
        run_branch_fallback(&branch_fallback_repo("main"), |branch| match branch {
            "master" => Err(anyhow!(format_skill_error(
                "DOWNLOAD_TIMEOUT",
                &[("timeout", "30")],
                Some("checkNetwork"),
            ))),
            _ => Err(http404_error()),
        })
        .await;
    assert_eq!(attempted, ["main", "master"]);
    let err = error_json(&result.unwrap_err());
    assert_eq!(err["code"], "DOWNLOAD_TIMEOUT");
    assert_eq!(err["context"]["owner"], "acme");
    assert_eq!(err["context"]["name"], "skills");
    assert_eq!(err["context"]["timeout"], "30");
    assert_eq!(err["suggestion"], "checkNetwork");

    // 全部 404：报最后一个 404，同样带坐标
    let (result, attempted) =
        run_branch_fallback(&branch_fallback_repo("main"), |_| Err(http404_error())).await;
    assert_eq!(attempted, ["main", "master"]);
    let err = error_json(&result.unwrap_err());
    assert_eq!(err["code"], "DOWNLOAD_FAILED");
    assert_eq!(err["context"]["status"], "404");
    assert_eq!(err["context"]["owner"], "acme");
}

// ========== 仓库平台层：GitLab（上游 dbc7eb71）、Gitea / Forgejo（8cb33413）、
// 私有仓库令牌（ef9467ad）、发现优化（df5069cf） ==========

fn gitlab_repo(host: &str, owner: &str, name: &str, branch: &str) -> SkillRepo {
    SkillRepo {
        host: host.to_string(),
        owner: owner.to_string(),
        name: name.to_string(),
        branch: branch.to_string(),
        enabled: true,
    }
}

#[test]
fn validate_repo_accepts_real_world_gitlab_coordinates() {
    for (host, owner, name) in [
        ("gitlab.com", "gitlab-org", "gitlab"),
        // 嵌套分组
        ("gitlab.com", "gitlab-org/api", "client-go"),
        // 自建实例：带端口、裸 IP、分组名含下划线和点（#8389 报告人的坐标）
        (
            "gitlab.example.com:8443",
            "team.platform/ai_tools",
            "skills",
        ),
        ("10.22.36.105:8081", "me_release", "SkillList"),
    ] {
        assert!(
            SkillService::validate_repo(&gitlab_repo(host, owner, name, "main")).is_ok(),
            "must accept {host}/{owner}/{name}"
        );
    }
}

#[test]
fn validate_repo_rejects_gitlab_host_and_path_injection() {
    for (host, owner, name, branch) in [
        // 主机里夹带路径、用户信息、查询、片段
        ("gitlab.example.com/evil", "group", "skills", "main"),
        ("user@gitlab.example.com", "group", "skills", "main"),
        ("gitlab.example.com?x=1", "group", "skills", "main"),
        ("gitlab.example.com#x", "group", "skills", "main"),
        ("https://gitlab.example.com", "group", "skills", "main"),
        ("", "group", "skills", "main"),
        // 入库前统一成小写，校验不认大写
        ("GitLab.example.com", "group", "skills", "main"),
        // 端口不是数字
        ("gitlab.example.com:8443x", "group", "skills", "main"),
        // 借端口绕开 GitHub 的规则
        ("github.com:443", "group/sub", "skills", "main"),
        // 分组路径
        ("gitlab.example.com", "../group", "skills", "main"),
        ("gitlab.example.com", "group//sub", "skills", "main"),
        ("gitlab.example.com", "group/", "skills", "main"),
        ("gitlab.example.com", "-group", "skills", "main"),
        ("gitlab.example.com", "group%2Fx", "skills", "main"),
        // 仓库名、分支沿用既有规则
        ("gitlab.example.com", "group", "..", "main"),
        ("gitlab.example.com", "group", "skills", "../../../issues"),
    ] {
        assert!(
            SkillService::validate_repo(&gitlab_repo(host, owner, name, branch)).is_err(),
            "must reject {host:?} {owner:?} {name:?} {branch:?}"
        );
    }
    // GitHub 的规则不因为多了 GitLab 而放宽：owner 里仍不许有 `/`
    assert!(
        SkillService::validate_repo(&gitlab_repo(GITHUB_HOST, "group/sub", "skills", "main"))
            .is_err()
    );
}

#[test]
fn build_archive_url_targets_the_gitlab_api_on_the_configured_host() {
    let repo = gitlab_repo(
        "gitlab.example.com:8443",
        "group/subgroup",
        "skills",
        "main",
    );
    // 项目路径是一段，`/` 编码成 %2F；分支在查询参数里，带 `/` 也不会混进路径
    assert_eq!(
        SkillService::build_archive_url(&repo, RepoPlatform::GitLab, "feature/env", false).unwrap(),
        "https://gitlab.example.com:8443/api/v4/projects/group%2Fsubgroup%2Fskills/repository/archive.zip?sha=feature%2Fenv"
    );
    // 分支名允许 `&` `=`，不能让它们变成额外的查询参数
    assert_eq!(
        SkillService::build_archive_url(&repo, RepoPlatform::GitLab, "a&ref=b", false).unwrap(),
        "https://gitlab.example.com:8443/api/v4/projects/group%2Fsubgroup%2Fskills/repository/archive.zip?sha=a%26ref%3Db"
    );
    // GitHub 的地址不变
    assert_eq!(
        SkillService::build_archive_url(
            &branch_fallback_repo("main"),
            RepoPlatform::GitHub,
            "main",
            false,
        )
        .unwrap(),
        "https://github.com/acme/skills/archive/refs/heads/main.zip"
    );
}

#[tokio::test]
async fn branch_fallback_walks_gitlab_branches_on_404() {
    let repo = gitlab_repo("gitlab.com", "group/sub", "skills", "develop");
    let mut attempted = Vec::new();
    let result = SkillService::try_repo_branches(&repo, RepoPlatform::GitLab, false, |url| {
        let found = url.ends_with("?sha=master");
        attempted.push(url);
        async move {
            if found {
                Ok(())
            } else {
                Err(http404_error())
            }
        }
    })
    .await
    .map(|((), branch)| branch);
    assert_eq!(result.unwrap(), "master");
    let prefix = "https://gitlab.com/api/v4/projects/group%2Fsub%2Fskills/repository/archive.zip";
    assert_eq!(
        attempted,
        [
            format!("{prefix}?sha=develop"),
            format!("{prefix}?sha=main"),
            format!("{prefix}?sha=master"),
        ]
    );
}

#[test]
fn gitlab_doc_url_round_trips_through_extract_doc_path() {
    // 分组名恰好叫 blob：只找 `/blob/` 会切在分组路径上
    let url = SkillService::build_skill_doc_url(
        RepoPlatform::GitLab,
        "gitlab.example.com",
        "blob/tools",
        "skills",
        "main",
        "demo/SKILL.md",
    )
    .unwrap();
    assert_eq!(
        url,
        "https://gitlab.example.com/blob/tools/skills/-/blob/main/demo/SKILL.md"
    );
    assert_eq!(
        SkillService::extract_doc_path_from_url(&url).as_deref(),
        Some("demo/SKILL.md")
    );
    assert!(SkillService::build_skill_doc_url(
        RepoPlatform::GitLab,
        "gitlab.example.com/evil",
        "group",
        "skills",
        "main",
        "x"
    )
    .is_none());
}

#[test]
fn skill_repo_without_host_deserializes_as_github() {
    // 旧前端、旧 config.json、深链接都不带 host
    let repo: SkillRepo =
        serde_json::from_str(r#"{"owner":"o","name":"r","branch":"main","enabled":true}"#).unwrap();
    assert!(repo.is_github());
}

#[test]
fn platform_probe_only_treats_a_version_json_as_gitea() {
    use RepoPlatform::{GitLab, Gitea};
    let classify =
        |status: u16, body: &[u8]| SkillService::classify_platform_probe(status, body, false);
    // Gitea 与 Forgejo（Codeberg）的真实回答
    assert_eq!(classify(200, br#"{"version":"1.22.3"}"#), Some(Gitea));
    assert_eq!(
        classify(200, br#"{"version":"9.0.3+gitea-1.22.0"}"#),
        Some(Gitea)
    );
    // GitLab 没有这个地址；自建实例前面的网关还可能对任何地址都回 200 的登录页
    assert_eq!(classify(404, br#"{"error":"404 Not Found"}"#), Some(GitLab));
    assert_eq!(classify(401, b""), Some(GitLab));
    assert_eq!(
        classify(200, b"<!DOCTYPE html><html>Sign in</html>"),
        Some(GitLab)
    );
    assert_eq!(classify(200, br#"{"version":17}"#), Some(GitLab));
    assert_eq!(classify(200, br#"{"message":"ok"}"#), Some(GitLab));
    // 没问到就不下结论：限流和服务端错误不能把一个 Gitea 主机记成 GitLab
    assert_eq!(classify(429, b""), None);
    assert_eq!(classify(502, br#"{"version":"1.22.3"}"#), None);
    // 超过读取上限的响应体不解析
    let mut oversized = br#"{"version":"1","pad":""#.to_vec();
    oversized.resize(PLATFORM_PROBE_MAX_BODY_BYTES + 1, b'a');
    oversized.extend_from_slice(br#""}"#);
    assert_eq!(classify(200, &oversized), Some(GitLab));

    // 带令牌（#9666）：401 只说明令牌被拒，不下结论；令牌有效时照常判
    let with_token =
        |status: u16, body: &[u8]| SkillService::classify_platform_probe(status, body, true);
    assert_eq!(with_token(401, b""), None);
    assert_eq!(with_token(200, br#"{"version":"1.22.3"}"#), Some(Gitea));
    assert_eq!(with_token(404, b""), Some(GitLab));
}

#[tokio::test]
async fn platform_lookup_never_probes_github_and_reuses_what_it_learned() {
    let service = SkillService::new();
    // github.com 不联网直接定；没探过的主机拼文档链接时按 GitLab
    assert_eq!(
        service.resolve_platform(GITHUB_HOST, None, 0).await,
        RepoPlatform::GitHub
    );
    assert_eq!(service.known_platform(GITHUB_HOST), RepoPlatform::GitHub);
    assert_eq!(
        service.known_platform("git.example.com"),
        RepoPlatform::GitLab
    );
    // 不合法的主机不发请求
    assert_eq!(
        service
            .resolve_platform("git.example.com/evil", None, 0)
            .await,
        RepoPlatform::GitLab
    );

    service
        .platform_cache
        .lock_recover()
        .insert("git.example.com".to_string(), RepoPlatform::Gitea);
    assert_eq!(
        service.resolve_platform("git.example.com", None, 0).await,
        RepoPlatform::Gitea
    );
    assert_eq!(
        service.known_platform("git.example.com"),
        RepoPlatform::Gitea
    );
}

#[test]
fn build_archive_url_targets_the_gitea_api() {
    let build = |repo: &SkillRepo, branch: &str| {
        SkillService::build_archive_url(repo, RepoPlatform::Gitea, branch, false)
    };
    let repo = gitlab_repo("git.example.com:3000", "team", "skills", "main");
    assert_eq!(
        build(&repo, "main").unwrap(),
        "https://git.example.com:3000/api/v1/repos/team/skills/archive/main.zip"
    );
    // 分支里的 `/` 是路径分隔；`&` `=` 留在路径里，变不成查询参数
    assert_eq!(
        build(&repo, "feature/env").unwrap(),
        "https://git.example.com:3000/api/v1/repos/team/skills/archive/feature/env.zip"
    );
    assert_eq!(
        build(&repo, "a&ref=b").unwrap(),
        "https://git.example.com:3000/api/v1/repos/team/skills/archive/a&ref=b.zip"
    );
    // 点段会被 URL 解析吃掉、把落点挪到别的接口上：出口断言拦住
    assert!(build(&repo, "../../../../user").is_err());
    // Gitea 的 owner 只有一段，GitLab 式的嵌套分组不是合法坐标
    let nested = gitlab_repo("git.example.com", "group/sub", "skills", "main");
    assert!(build(&nested, "main").is_err());
    // 主机才是准绳：github.com 不会因为传错平台就去打 Gitea 的接口
    assert_eq!(
        build(&branch_fallback_repo("main"), "main").unwrap(),
        "https://github.com/acme/skills/archive/refs/heads/main.zip"
    );
}

#[tokio::test]
async fn branch_fallback_walks_gitea_branches_on_404() {
    let repo = gitlab_repo("codeberg.org", "team", "skills", "develop");
    let mut attempted = Vec::new();
    let result = SkillService::try_repo_branches(&repo, RepoPlatform::Gitea, false, |url| {
        let found = url.ends_with("/master.zip");
        attempted.push(url);
        async move {
            if found {
                Ok(())
            } else {
                Err(http404_error())
            }
        }
    })
    .await
    .map(|((), branch)| branch);
    assert_eq!(result.unwrap(), "master");
    let prefix = "https://codeberg.org/api/v1/repos/team/skills/archive";
    assert_eq!(
        attempted,
        [
            format!("{prefix}/develop.zip"),
            format!("{prefix}/main.zip"),
            format!("{prefix}/master.zip"),
        ]
    );
}

#[test]
fn gitea_doc_url_round_trips_through_extract_doc_path() {
    // 仓库里恰好有个 blob 目录：标记要取最靠前的 `/src/branch/`，不是后面的 `/blob/`
    let url = SkillService::build_skill_doc_url(
        RepoPlatform::Gitea,
        "git.example.com:3000",
        "team",
        "skills",
        "main",
        "tools/blob/demo/SKILL.md",
    )
    .unwrap();
    assert_eq!(
        url,
        "https://git.example.com:3000/team/skills/src/branch/main/tools/blob/demo/SKILL.md"
    );
    assert_eq!(
        SkillService::extract_doc_path_from_url(&url).as_deref(),
        Some("tools/blob/demo/SKILL.md")
    );
    // 标记按位置认，不在整条地址里搜：GitHub 仓库里有 src/branch 目录、
    // 仓库名或 owner 恰好叫 tree / blob，都不能切错
    for (url, expected) in [
        (
            "https://github.com/o/r/blob/main/src/branch/demo/SKILL.md",
            "src/branch/demo/SKILL.md",
        ),
        (
            "https://github.com/acme/tree/blob/main/tools/demo/SKILL.md",
            "tools/demo/SKILL.md",
        ),
        (
            "https://github.com/blob/tree/tree/main/demo/SKILL.md",
            "demo/SKILL.md",
        ),
        (
            "https://git.example.com/team/blob/src/branch/main/demo/SKILL.md",
            "demo/SKILL.md",
        ),
        // 不带 `/-/` 的老式 GitLab 链接仍按原来的搜法
        (
            "https://gitlab.example.com/group/sub/skills/blob/main/demo/SKILL.md",
            "demo/SKILL.md",
        ),
    ] {
        assert_eq!(
            SkillService::extract_doc_path_from_url(url).as_deref(),
            Some(expected),
            "{url}"
        );
    }
    assert_eq!(
        SkillService::extract_doc_path_from_url("https://github.com/o/r"),
        None
    );
}

#[test]
fn doc_url_platform_falls_back_to_the_shape_of_the_discovered_link() {
    let skill = |host: &str, readme_url: &str| DiscoverableSkill {
        key: "team/skills:demo".to_string(),
        name: "demo".to_string(),
        description: String::new(),
        directory: "demo".to_string(),
        readme_url: Some(readme_url.to_string()),
        repo_host: host.to_string(),
        repo_owner: "team".to_string(),
        repo_name: "skills".to_string(),
        repo_branch: "main".to_string(),
    };
    let gitea_link = "https://git.example.com/team/skills/src/branch/main/demo/SKILL.md";
    let gitlab_link = "https://git.example.com/team/skills/-/blob/main/demo/SKILL.md";
    let service = SkillService::new();

    // 重启后还没探测过：安装跳过下载时，按发现阶段的链接形状定
    assert_eq!(
        service.platform_for_doc_url(&skill("git.example.com", gitea_link)),
        RepoPlatform::Gitea
    );
    assert_eq!(
        service.platform_for_doc_url(&skill("git.example.com", gitlab_link)),
        RepoPlatform::GitLab
    );
    // 链接指向别的仓库或别的主机，不算数
    assert_eq!(
        service.platform_for_doc_url(&skill(
            "git.example.com",
            "https://git.example.com/other/skills/src/branch/main/demo/SKILL.md"
        )),
        RepoPlatform::GitLab
    );
    assert_eq!(
        service.platform_for_doc_url(&skill(
            GITHUB_HOST,
            "https://github.com/team/skills/src/branch/main/demo/SKILL.md"
        )),
        RepoPlatform::GitHub
    );
    // 探测过的以探测结果为准
    service
        .platform_cache
        .lock_recover()
        .insert("git.example.com".to_string(), RepoPlatform::GitLab);
    assert_eq!(
        service.platform_for_doc_url(&skill("git.example.com", gitea_link)),
        RepoPlatform::GitLab
    );
}

#[test]
fn authenticated_github_downloads_go_through_the_api_zipball() {
    let repo = branch_fallback_repo("main");
    assert_eq!(
        SkillService::build_archive_url(&repo, RepoPlatform::GitHub, "feature/x", true).unwrap(),
        "https://api.github.com/repos/acme/skills/zipball/refs/heads/feature/x"
    );
    // GitLab、Gitea 带不带令牌都是同一个 API 地址
    let gitlab = gitlab_repo("gitlab.example.com", "group", "skills", "main");
    assert_eq!(
        SkillService::build_archive_url(&gitlab, RepoPlatform::GitLab, "main", true).unwrap(),
        SkillService::build_archive_url(&gitlab, RepoPlatform::GitLab, "main", false).unwrap(),
    );

    let ok = "https://api.github.com/repos/acme/skills/zipball/refs/heads/main";
    assert!(SkillService::assert_github_api_archive_url(ok, "acme", "skills").is_ok());
    for bad in [
        "http://api.github.com/repos/acme/skills/zipball/main",
        "https://github.com/repos/acme/skills/zipball/main",
        "https://api.github.com:8443/repos/acme/skills/zipball/main",
        "https://evil@api.github.com/repos/acme/skills/zipball/main",
        "https://api.github.com/repos/acme/other/zipball/main",
        "https://api.github.com/repos/acme/skills/tarball/main",
        "https://api.github.com/repos/acme/skills/zipball/main?x=1",
        // 不带 refs/heads/ 的会命中同名 tag
        "https://api.github.com/repos/acme/skills/zipball/main",
    ] {
        assert!(
            SkillService::assert_github_api_archive_url(bad, "acme", "skills").is_err(),
            "{bad}"
        );
    }
}

#[test]
fn download_failure_hints_separate_missing_tokens_from_rejected_ones() {
    let hint = SkillService::download_failure_hint;
    // 不带令牌：404 提示私有仓库要设令牌，GitHub 的 403 仍按限流说
    assert_eq!(hint("404", false, true), "http404");
    assert_eq!(hint("404", false, false), "http404");
    assert_eq!(hint("403", false, true), "http403");
    assert_eq!(hint("403", false, false), "httpAuthRequired");
    assert_eq!(hint("401", false, false), "httpAuthRequired");
    // 带了令牌：问题在令牌
    assert_eq!(hint("401", true, false), "http401Token");
    assert_eq!(hint("403", true, true), "http403Token");
    assert_eq!(hint("404", true, false), "http404Token");
    assert_eq!(hint("429", true, true), "http429");
    assert_eq!(hint("500", false, true), "checkNetwork");
}

#[tokio::test]
#[serial_test::serial]
async fn set_and_delete_repo_token_reprobe_the_platform() {
    let _home = temp_home();
    let dir = tempfile::tempdir().unwrap();
    let (store, secrets) = crate::services::skill_repo_tokens::tests::memory_store(dir.path());
    let service = SkillService::new().with_repo_tokens(store);
    service
        .platform_cache
        .lock_recover()
        .insert("git.example.com".into(), RepoPlatform::GitLab);
    let cached = |host: &str| (host.to_string(), "o".into(), "n".into(), "main".into());
    for host in ["git.example.com", "other.example.com"] {
        service.discovery_cache.lock_recover().insert(
            cached(host),
            CachedRepoDiscovery {
                fetched_at: Some(Instant::now()),
                commit_sha: Some("a".repeat(40)),
                resolved_branch: "main".to_string(),
                skills: Vec::new(),
            },
        );
    }
    // 匿名探测还在途中时保存了令牌
    let stale_epoch = service.credential_epoch.load(Ordering::SeqCst);

    let host = service
        .set_repo_token("Git.Example.com", "tok_123")
        .unwrap();
    assert_eq!(host, "git.example.com");
    assert!(!service.platform_cache.lock_recover().contains_key(&host));
    // 这台主机的发现缓存作废，别的主机不动
    {
        let discovery = service.discovery_cache.lock_recover();
        assert!(!discovery.contains_key(&cached("git.example.com")));
        assert!(discovery.contains_key(&cached("other.example.com")));
    }
    // 按旧身份得出的探测结论不入缓存，新的照常记
    service.remember_platform(&host, RepoPlatform::GitLab, stale_epoch);
    assert!(!service.platform_cache.lock_recover().contains_key(&host));
    let epoch = service.credential_epoch.load(Ordering::SeqCst);
    service.remember_platform(&host, RepoPlatform::Gitea, epoch);
    assert_eq!(
        service.platform_cache.lock_recover().get(&host).copied(),
        Some(RepoPlatform::Gitea)
    );
    assert_eq!(
        service.repo_token(&host).await.unwrap().as_deref(),
        Some("tok_123")
    );
    assert_eq!(service.repo_token("github.com").await.unwrap(), None);
    assert_eq!(
        service.repo_token_list().unwrap().hosts,
        vec!["git.example.com".to_string()]
    );

    service
        .platform_cache
        .lock_recover()
        .insert(host.clone(), RepoPlatform::Gitea);
    service.delete_repo_token(&host).unwrap();
    assert!(!service.platform_cache.lock_recover().contains_key(&host));
    assert_eq!(service.repo_token(&host).await.unwrap(), None);
    assert!(secrets.entries.lock_recover().is_empty());
}

fn pkt_line(payload: &[u8]) -> Vec<u8> {
    let mut out = format!("{:04x}", payload.len() + 4).into_bytes();
    out.extend_from_slice(payload);
    out
}

#[test]
fn parse_git_info_refs_resolves_head_symref_and_stops_before_tags() {
    use super::repo::GitRefParseOutcome;

    let sha_main = "1111111111111111111111111111111111111111";
    let sha_master = "2222222222222222222222222222222222222222";
    let sha_dev = "3333333333333333333333333333333333333333";

    let mut payload = Vec::new();
    payload.extend_from_slice(&pkt_line(b"# service=git-upload-pack\n"));
    payload.extend_from_slice(b"0000");
    payload.extend_from_slice(&pkt_line(
        format!("{sha_master} HEAD\0multi_ack symref=HEAD:refs/heads/master agent=git/2.40\n")
            .as_bytes(),
    ));
    payload.extend_from_slice(&pkt_line(format!("{sha_dev} refs/heads/dev\n").as_bytes()));
    payload.extend_from_slice(&pkt_line(
        format!("{sha_master} refs/heads/master\n").as_bytes(),
    ));
    // 越过 refs/heads/ 即应提前结束，无需读完后续 pull/tags
    payload.extend_from_slice(&pkt_line(
        format!("{sha_main} refs/pull/1/head\n").as_bytes(),
    ));
    payload.extend_from_slice(&pkt_line(b"not-reached-after-pull"));

    // HEAD / 空串直接取 symref 默认分支，首行即可命中并标记 from_head_symref = true
    assert_eq!(
        SkillService::parse_git_info_refs(&payload, "HEAD", false),
        GitRefParseOutcome::Complete(Some(ProbedGitRef {
            branch: "master".to_string(),
            commit_sha: sha_master.to_string(),
            from_head_symref: true,
        }))
    );
    assert_eq!(
        SkillService::parse_git_info_refs(&payload, "", false),
        GitRefParseOutcome::Complete(Some(ProbedGitRef {
            branch: "master".to_string(),
            commit_sha: sha_master.to_string(),
            from_head_symref: true,
        }))
    );
    // 显式分支命中即停
    assert_eq!(
        SkillService::parse_git_info_refs(&payload, "dev", false),
        GitRefParseOutcome::Complete(Some(ProbedGitRef {
            branch: "dev".to_string(),
            commit_sha: sha_dev.to_string(),
            from_head_symref: false,
        }))
    );
    // 配置 main 但仓库只有 master：越过 refs/heads/ 后回退到 master，不必等到 eof
    assert_eq!(
        SkillService::parse_git_info_refs(&payload, "main", false),
        GitRefParseOutcome::Complete(Some(ProbedGitRef {
            branch: "master".to_string(),
            commit_sha: sha_master.to_string(),
            from_head_symref: false,
        }))
    );
    // 非法 pkt-line（如 HTML 登录页）立判 Invalid
    assert_eq!(
        SkillService::parse_git_info_refs(b"<!DOCTYPE html>", "main", true),
        GitRefParseOutcome::Invalid
    );
    // 未读到 refs/heads/ 结束且未到 eof 时继续等下一块（即便落在完整 pkt-line 边界，
    // 用于 512 KiB 上限截断时返回 NeedMore 触发回退而非误判 EOF）
    let mut partial = pkt_line(b"# service=git-upload-pack\n");
    partial.extend_from_slice(b"0000");
    partial.extend_from_slice(&pkt_line(
        format!("{sha_master} refs/heads/master\n").as_bytes(),
    ));
    assert_eq!(
        SkillService::parse_git_info_refs(&partial, "main", false),
        GitRefParseOutcome::NeedMore
    );

    // 显式分支（非哨兵 HEAD/空串）在无 main/master 时不得回退到 HEAD symref，
    // 保持与 try_repo_branches / countRepoSkills 一致
    let mut develop_only = pkt_line(b"# service=git-upload-pack\n");
    develop_only.extend_from_slice(b"0000");
    develop_only.extend_from_slice(&pkt_line(
        format!("{sha_dev} HEAD\0symref=HEAD:refs/heads/develop\n").as_bytes(),
    ));
    develop_only.extend_from_slice(&pkt_line(
        format!("{sha_dev} refs/heads/develop\n").as_bytes(),
    ));
    assert_eq!(
        SkillService::parse_git_info_refs(&develop_only, "main", true),
        GitRefParseOutcome::Complete(None)
    );
    assert_eq!(
        SkillService::parse_git_info_refs(&develop_only, "HEAD", true),
        GitRefParseOutcome::Complete(Some(ProbedGitRef {
            branch: "develop".to_string(),
            commit_sha: sha_dev.to_string(),
            from_head_symref: true,
        }))
    );
}

#[test]
fn build_git_info_refs_and_commit_archive_urls_validate_host_and_sha() {
    let sha = "1111111111111111111111111111111111111111";
    let gh = branch_fallback_repo("HEAD");
    assert_eq!(
        SkillService::build_git_info_refs_url(&gh).unwrap(),
        "https://github.com/acme/skills.git/info/refs?service=git-upload-pack"
    );
    assert_eq!(
        SkillService::build_commit_archive_url(&gh, RepoPlatform::GitHub, sha, false).unwrap(),
        format!("https://github.com/acme/skills/archive/{sha}.zip")
    );
    assert_eq!(
        SkillService::build_commit_archive_url(&gh, RepoPlatform::GitHub, sha, true).unwrap(),
        format!("https://api.github.com/repos/acme/skills/zipball/{sha}")
    );
    assert!(
        SkillService::build_commit_archive_url(&gh, RepoPlatform::GitHub, "not-a-sha", false)
            .is_err()
    );

    let gitlab = gitlab_repo("gitlab.example.com:8443", "group/sub", "skills", "main");
    assert_eq!(
        SkillService::build_git_info_refs_url(&gitlab).unwrap(),
        "https://gitlab.example.com:8443/group/sub/skills.git/info/refs?service=git-upload-pack"
    );
    assert_eq!(
        SkillService::build_commit_archive_url(&gitlab, RepoPlatform::GitLab, sha, false).unwrap(),
        format!("https://gitlab.example.com:8443/api/v4/projects/group%2Fsub%2Fskills/repository/archive.zip?sha={sha}")
    );
    assert!(SkillService::build_git_info_refs_url(&repo("bad owner!", "skills", true)).is_err());
}

#[test]
fn scan_skills_from_archive_reads_only_skill_md_and_respects_nesting_and_symlinks() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default();

        zip.start_file("repo-main/README.md", opts).unwrap();
        zip.write_all(b"ignored").unwrap();

        // 正常技能
        zip.start_file("repo-main/skills/alpha/SKILL.md", opts)
            .unwrap();
        zip.write_all(b"---\nname: Alpha\ndescription: top\n---\n")
            .unwrap();
        // 父目录已有 SKILL.md，子目录里的 SKILL.md 必须被忽略（与 scan_dir_recursive 一致）
        zip.start_file("repo-main/skills/alpha/nested/SKILL.md", opts)
            .unwrap();
        zip.write_all(b"---\nname: Nested\n---\n").unwrap();
        // 同安装名更深路径会被 keep_one_per_install_name 去重
        zip.start_file("repo-main/plugins/p/skills/alpha/SKILL.md", opts)
            .unwrap();
        zip.write_all(b"---\nname: Alpha Dup\n---\n").unwrap();
        // 越界条目必须跳过
        zip.start_file("repo-main/../evil/SKILL.md", opts).unwrap();
        zip.write_all(b"---\nname: Evil\n---\n").unwrap();
        // 指向归档内文件的 symlink SKILL.md
        zip.add_symlink(
            "repo-main/skills/linked/SKILL.md",
            "../alpha/SKILL.md",
            opts,
        )
        .unwrap();
        // 指向技能目录的 symlink（不同安装名），必须照常发现
        zip.add_symlink("repo-main/skills/dir-alias", "alpha", opts)
            .unwrap();
        // 包含自身的目录 symlink 与越出归档根的 symlink 必须跳过
        zip.add_symlink("repo-main/skills/loop", "..", opts)
            .unwrap();
        zip.add_symlink(
            "repo-main/skills/escape/SKILL.md",
            "../../../etc/passwd",
            opts,
        )
        .unwrap();

        zip.finish().unwrap();
    }

    let r = branch_fallback_repo("main");
    let skills =
        SkillService::scan_skills_from_archive(std::io::Cursor::new(buf), &r, RepoPlatform::GitHub)
            .expect("scan archive");

    let dirs: Vec<&str> = skills.iter().map(|s| s.directory.as_str()).collect();
    assert_eq!(
        dirs,
        vec!["skills/alpha", "skills/dir-alias", "skills/linked"]
    );
    assert_eq!(skills[0].name, "Alpha");
    assert_eq!(
        skills[0].readme_url.as_deref(),
        Some("https://github.com/acme/skills/blob/main/skills/alpha/SKILL.md")
    );
    assert_eq!(
        skills[1].readme_url.as_deref(),
        Some("https://github.com/acme/skills/blob/main/skills/dir-alias/SKILL.md")
    );
    assert_eq!(skills[2].name, "Alpha");
}

#[test]
fn scan_skills_from_archive_preserves_chained_file_and_directory_links() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default();
        zip.start_file("repo-main/docs/template.md", opts).unwrap();
        zip.write_all(b"---\nname: Shared\ndescription: linked\n---\n")
            .unwrap();
        zip.start_file("repo-main/skills/base/script.py", opts)
            .unwrap();
        zip.write_all(b"pass\n").unwrap();
        zip.add_symlink("repo-main/docs/shared.md", "template.md", opts)
            .unwrap();
        zip.add_symlink(
            "repo-main/skills/base/SKILL.md",
            "../../docs/shared.md",
            opts,
        )
        .unwrap();
        zip.add_symlink("repo-main/skills/alias", "base", opts)
            .unwrap();
        zip.add_symlink("repo-main/skills/another", "alias", opts)
            .unwrap();
        zip.finish().unwrap();
    }

    let repo = branch_fallback_repo("main");
    let skills = SkillService::scan_skills_from_archive(
        std::io::Cursor::new(&buf),
        &repo,
        RepoPlatform::GitHub,
    )
    .unwrap();
    let dirs: Vec<_> = skills
        .iter()
        .map(|skill| skill.directory.as_str())
        .collect();
    assert_eq!(dirs, ["skills/alias", "skills/another", "skills/base"]);
    assert!(skills.iter().all(|skill| skill.name == "Shared"));

    // 与安装时实际解压并物化链接的结果对照，避免发现列表遗漏可安装的技能。
    let unpacked = tempfile::tempdir().unwrap();
    SkillService::extract_repo_archive(
        SkillService::open_downloaded_archive(std::io::Cursor::new(&buf)).unwrap(),
        unpacked.path(),
    )
    .unwrap();
    let mut extracted = Vec::new();
    SkillService::new()
        .scan_dir_recursive(unpacked.path(), unpacked.path(), &repo, &mut extracted)
        .unwrap();
    SkillService::keep_one_per_install_name(&mut extracted);
    assert_eq!(
        dirs,
        extracted
            .iter()
            .map(|skill| skill.directory.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn scan_skills_from_archive_skips_link_cycles_without_losing_valid_skills() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default();
        zip.start_file("repo-main/a/valid/SKILL.md", opts).unwrap();
        zip.write_all(b"---\nname: Valid\n---\n").unwrap();
        zip.add_symlink("repo-main/b/back", "../a", opts).unwrap();
        zip.add_symlink("repo-main/a/forward", "../b", opts)
            .unwrap();
        zip.add_symlink("repo-main/cycle/SKILL.md", "loop.md", opts)
            .unwrap();
        zip.add_symlink("repo-main/cycle/loop.md", "SKILL.md", opts)
            .unwrap();
        zip.add_symlink("repo-main/escape/SKILL.md", "../outside.md", opts)
            .unwrap();
        zip.add_symlink("repo-main/outside.md", "../secret.md", opts)
            .unwrap();
        zip.finish().unwrap();
    }
    let skills = SkillService::scan_skills_from_archive(
        std::io::Cursor::new(buf),
        &branch_fallback_repo("main"),
        RepoPlatform::GitHub,
    )
    .unwrap();
    assert_eq!(skills.len(), 1);
    assert_eq!(skills[0].directory, "a/valid");
}

#[test]
fn scan_skills_from_archive_bounds_metadata_expanded_through_aliases() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default();
        zip.start_file("repo-main/base/SKILL.md", opts).unwrap();
        zip.write_all(
            format!(
                "---\nname: Base\ndescription: {}\n---\n",
                "x".repeat(100 * 1024)
            )
            .as_bytes(),
        )
        .unwrap();
        for i in 0..90 {
            zip.add_symlink(format!("repo-main/alias{i}"), "base", opts)
                .unwrap();
        }
        zip.finish().unwrap();
    }
    let error = SkillService::scan_skills_from_archive(
        std::io::Cursor::new(buf),
        &branch_fallback_repo("main"),
        RepoPlatform::GitHub,
    )
    .unwrap_err();
    assert!(error.to_string().contains("ARCHIVE_TOO_LARGE"));
}

#[test]
fn scan_skills_from_archive_enforces_cumulative_metadata_budget() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    // 单份 description 约 100 KiB，重复 90 份超过 8 MiB 元数据预算但仍远小于单文件与总解压上限
    let desc = "x".repeat(100 * 1024);
    let body = format!("---\nname: big\ndescription: {desc}\n---\n");
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default();
        for i in 0..90 {
            zip.start_file(format!("repo-main/skills/s{i}/SKILL.md"), opts)
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    let r = branch_fallback_repo("main");
    let err =
        SkillService::scan_skills_from_archive(std::io::Cursor::new(buf), &r, RepoPlatform::GitHub)
            .unwrap_err();
    assert!(
        err.to_string().contains("ARCHIVE_TOO_LARGE"),
        "expected ARCHIVE_TOO_LARGE, got: {err}"
    );
}

#[tokio::test]
async fn persist_resolved_branch_guards_host_branch_and_symref_provenance() {
    let remote = tempfile::tempdir().expect("remote repo");
    write_skill(&remote.path().join("pdf"), "pdf");
    let db = Database::memory().expect("memory db");
    let orig = SkillRepo {
        host: "old.example.com".to_string(),
        owner: "team".to_string(),
        name: "skills".to_string(),
        branch: "HEAD".to_string(),
        enabled: true,
    };
    db.save_skill_repo(&orig).unwrap();

    // 1. 仅走本地回退（非 symref）时不永久改写 HEAD
    let service = SkillService {
        repo_fixture: Some(remote.path().to_path_buf()),
        ..SkillService::new()
    };
    let report = service
        .discover_available_for_db(&db, false)
        .await
        .expect("discover for db");
    assert_eq!(report.skills.len(), 1);
    assert_eq!(db.get_skill_repos().unwrap()[0].branch, "HEAD");

    // 2. 同名仓库已被替换到另一主机时，旧主机的 symref 解析结果不得改写新主机
    let replaced = SkillRepo {
        host: "new.example.com".to_string(),
        ..orig.clone()
    };
    db.save_skill_repo(&replaced).unwrap();
    SkillService::persist_resolved_branch(&db, &orig, "old-default");
    let current = &db.get_skill_repos().unwrap()[0];
    assert_eq!(current.host, "new.example.com");
    assert_eq!(current.branch, "HEAD");

    // 3. 主机、原始哨兵分支与启用状态一致时，回写成功
    SkillService::persist_resolved_branch(&db, &replaced, "develop");
    assert_eq!(db.get_skill_repos().unwrap()[0].branch, "develop");
}

#[test]
#[serial_test::serial]
fn discovery_disk_cache_round_trips_and_scrubs_on_token_change() {
    let _home = temp_home();
    let target = gitlab_repo("git.example.com", "team", "skills", "main");
    let other = branch_fallback_repo("main");
    let sample_skill = DiscoverableSkill {
        key: "team/skills:demo".to_string(),
        name: "demo".to_string(),
        description: "desc".to_string(),
        directory: "demo".to_string(),
        readme_url: None,
        repo_host: "git.example.com".to_string(),
        repo_owner: "team".to_string(),
        repo_name: "skills".to_string(),
        repo_branch: "main".to_string(),
    };

    let writer = SkillService::new();
    let epoch = writer.credential_epoch.load(Ordering::SeqCst);
    writer.store_discovery_cache(
        &target,
        Instant::now(),
        epoch,
        Some("a".repeat(40)),
        "main".to_string(),
        vec![sample_skill.clone()],
        true,
        false,
    );
    writer.store_discovery_cache(
        &other,
        Instant::now(),
        epoch,
        Some("b".repeat(40)),
        "main".to_string(),
        Vec::new(),
        true,
        false,
    );

    // 模拟重启：新实例从磁盘载入缓存，commit_sha 与技能列表保留
    let reader = SkillService::new();
    reader.ensure_discovery_cache_loaded();
    {
        let cache = reader.discovery_cache.lock_recover();
        let loaded = cache
            .get(&SkillService::discovery_cache_key(&target))
            .expect("persisted entry");
        assert_eq!(loaded.commit_sha.as_deref(), Some("a".repeat(40).as_str()));
        assert_eq!(loaded.skills.len(), 1);
        assert_eq!(loaded.skills[0].name, "demo");
    }

    // 旧扫描版本可能遗漏链接技能；即使远端 SHA 未变，下次发现也必须重新扫描。
    let path = SkillService::discovery_cache_path();
    let mut entries: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for entry in &mut entries {
        entry.as_object_mut().unwrap().remove("scan_version");
    }
    fs::write(&path, serde_json::to_vec(&entries).unwrap()).unwrap();
    let reader = SkillService::new();
    reader.ensure_discovery_cache_loaded();
    assert!(reader
        .discovery_cache
        .lock_recover()
        .values()
        .all(|entry| entry.commit_sha.is_none()));

    // 旧版缓存仍须参与令牌清理，不能因版本失效而将私有元数据遗留在磁盘。
    reader.forget_platform("git.example.com");
    let after = SkillService::new();
    after.ensure_discovery_cache_loaded();
    let cache = after.discovery_cache.lock_recover();
    assert!(!cache.contains_key(&SkillService::discovery_cache_key(&target)));
    assert!(cache.contains_key(&SkillService::discovery_cache_key(&other)));
}

/// Web 版：添加仓库时主机名统一成小写再校验入库（上游 `add_skill_repo` 命令里做）。
#[test]
fn add_skill_repo_lowercases_host_and_rejects_bad_coordinates() {
    let db = Arc::new(Database::memory().expect("memory db"));
    let state = crate::store::AppState::new(Arc::clone(&db));
    let mut gitlab = gitlab_repo(" GitLab.Example.com:8443 ", "group/sub", "skills", "main");
    assert!(crate::commands::add_skill_repo_internal(&state, gitlab.clone()).unwrap());
    let repos = db.get_skill_repos().unwrap();
    assert_eq!(repos[0].host, "gitlab.example.com:8443");
    assert_eq!(repos[0].owner, "group/sub");

    gitlab.host = "gitlab.example.com/evil".to_string();
    assert!(crate::commands::add_skill_repo_internal(&state, gitlab).is_err());
    assert_eq!(db.get_skill_repos().unwrap().len(), 1);
}

/// 没开开发者模式时 `create_symlink` 退回目录联接；检测、校验和删除都按 std 把 junction
/// 当符号链接的语义写，这里直接建一个 junction 锁住这些前提。
#[cfg(windows)]
#[test]
fn junction_fallback_is_treated_as_a_managed_link() {
    let temp = tempfile::tempdir().expect("tempdir");
    let ssot_dir = temp.path().join("ssot");
    let source = ssot_dir.join("demo");
    write_skill(&source, "demo");
    let app_dir = temp.path().join("app-skills");
    fs::create_dir_all(&app_dir).unwrap();
    let native = app_dir.join("demo");

    SkillService::create_junction(&source, &native).expect("create junction");

    assert!(SkillService::is_symlink(&native));
    assert!(native.join("SKILL.md").is_file());
    assert!(SkillService::is_symlink_to_ssot(&native, &ssot_dir));
    assert!(matches!(
        SkillService::inspect_pi_skill_destination(&source, &native, "demo", &AppType::Pi),
        Ok(Some(PiSkillDeployment::Symlink { .. }))
    ));

    SkillService::remove_path(&native).expect("remove junction");
    assert!(!native.exists() && !SkillService::is_symlink(&native));
    assert!(
        source.join("SKILL.md").is_file(),
        "removing the junction must not touch the managed copy"
    );

    // 目录名来自技能仓库：cmd 元字符必须按字面落成路径，不能拆出第二条命令；`%` 直接拒绝。
    let probe = "ccswitch-junction-injection-probe";
    let odd_name = format!("a&md {probe}&(1)^");
    let odd_source = ssot_dir.join(&odd_name);
    write_skill(&odd_source, "odd");
    let odd_native = app_dir.join(&odd_name);
    SkillService::create_junction(&odd_source, &odd_native).expect("metacharacters stay literal");
    assert!(SkillService::is_symlink(&odd_native));
    assert!(odd_native.join("SKILL.md").is_file());
    assert!(!std::env::current_dir().unwrap().join(probe).exists());

    let percent_source = ssot_dir.join("%PATH%");
    write_skill(&percent_source, "percent");
    assert!(SkillService::create_junction(&percent_source, &app_dir.join("%PATH%")).is_err());
}

#[cfg(unix)]
#[test]
fn update_skips_external_pi_symlink_instead_of_failing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source = temp.path().join("source");
    let external = temp.path().join("agents-skills").join("test-skill");
    let destination = temp.path().join("pi-skills").join("test-skill");
    write_skill(&source, "managed");
    write_skill(&external, "external");
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&external, &destination).unwrap();

    let pi =
        SkillService::inspect_update_destination(&AppType::Pi, &source, &destination, "test-skill")
            .expect("Pi conflict is skipped, not fatal");
    assert!(pi.is_none());
    // 外部软链原样保留
    assert_eq!(fs::read_link(&destination).unwrap(), external);

    assert!(SkillService::inspect_update_destination(
        &AppType::Mcode,
        &source,
        &destination,
        "test-skill",
    )
    .is_err());
}

/// Web 版：Pi 一类应用目录里的同名真实目录，只有内容与受管副本完全一致才算 CC Switch 的
/// 副本；用户自己的目录更新时 Pi / Omp 跳过，其他应用拒绝，刷新前被改动也拒绝覆盖。
#[test]
fn pi_family_copy_ownership_is_verified_before_overwrite() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source = temp.path().join("ssot").join("demo");
    write_skill(&source, "managed");
    let app_dir = temp.path().join("app-skills");

    let managed_copy = app_dir.join("demo");
    SkillService::copy_dir_recursive(&source, &managed_copy).expect("copy");
    let deployment =
        SkillService::inspect_pi_skill_destination(&source, &managed_copy, "demo", &AppType::Omp)
            .expect("managed copy")
            .expect("deployment");
    assert!(matches!(deployment, PiSkillDeployment::Copy { .. }));

    // 用户在核对之后改了副本：刷新拒绝覆盖，用户的内容原样保留。
    fs::write(managed_copy.join("notes.md"), "mine").unwrap();
    assert!(SkillService::refresh_pi_skill_destination(
        &source,
        &managed_copy,
        "demo",
        &deployment,
        &AppType::Omp,
    )
    .is_err());
    assert!(managed_copy.join("notes.md").is_file());

    let own = temp.path().join("user-skills").join("demo");
    write_skill(&own, "user");
    assert!(
        SkillService::inspect_update_destination(&AppType::Omp, &source, &own, "demo")
            .expect("skipped")
            .is_none()
    );
    assert!(
        SkillService::inspect_update_destination(&AppType::Kimi, &source, &own, "demo").is_err()
    );
    assert!(own.join("SKILL.md").is_file());
    assert!(
        SkillService::inspect_update_destination(&AppType::StepCode, &source, &own, "demo")
            .expect("skipped")
            .is_none()
    );
}

/// 用户自己放进 `~/.stepcode/agent/skills/` 的同名目录：批量同步不删，启用时拒绝覆盖。
#[test]
#[serial_test::serial]
fn stepcode_skills_path_and_safe_sync() {
    let _home = crate::test_support::TestHome::new();
    let _agent = crate::stepcode_config::test_support::TestAgentDir::new();

    let expected_dir =
        crate::stepcode_config::get_stepcode_skills_dir().expect("stepcode skills dir");
    assert_eq!(
        SkillService::get_app_skills_dir(&AppType::StepCode).expect("app skills dir"),
        expected_dir
    );

    let ssot_dir = SkillService::get_ssot_dir().expect("ssot dir");
    write_skill(&ssot_dir.join("demo-skill"), "managed");

    let db = Arc::new(Database::memory().expect("memory db"));
    let mut skill = poisoned_skill("owner/repo:demo", "demo-skill");
    skill.name = "demo".to_string();
    skill.apps = SkillApps::default();
    db.save_skill(&skill).expect("seed skill");
    let enabled = || {
        db.get_installed_skill(&skill.id)
            .unwrap()
            .unwrap()
            .apps
            .stepcode
    };

    let native_path = expected_dir.join("demo-skill");
    write_skill(&native_path, "user custom");
    let own = fs::read_to_string(native_path.join("SKILL.md")).unwrap();
    SkillService::sync_to_app(&db, &AppType::StepCode).expect("unselected native dir preserved");
    assert!(
        SkillService::toggle_app(&db, &skill.id, &AppType::StepCode, true).is_err(),
        "conflicting unmanaged Step Code skill must not be overwritten"
    );
    assert!(!enabled());
    assert_eq!(
        fs::read_to_string(native_path.join("SKILL.md")).unwrap(),
        own
    );

    // 用户挪走自己的目录后，可以正常启用和停用
    fs::remove_dir_all(&native_path).unwrap();
    SkillService::toggle_app(&db, &skill.id, &AppType::StepCode, true)
        .expect("enable stepcode skill");
    assert!(native_path.join("SKILL.md").exists() && enabled());

    SkillService::toggle_app(&db, &skill.id, &AppType::StepCode, false)
        .expect("disable stepcode skill");
    assert!(!native_path.exists() && !SkillService::is_symlink(&native_path));
    assert!(!enabled());
}

#[test]
#[serial_test::serial]
fn agy_skills_dir_honors_override_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _env = crate::test_support::EnvVars::new().set("CC_SWITCH_TEST_HOME", dir.path());
    let custom_root = dir.path().join("custom-gemini");
    let prev = crate::settings::get_settings();
    let mut next = prev.clone();
    next.agy_config_dir = Some(custom_root.to_string_lossy().into_owned());
    crate::settings::update_settings(next).expect("save override");

    let resolved = SkillService::get_app_skills_dir(&AppType::Agy).expect("resolve agy skills dir");
    assert_eq!(resolved, custom_root.join("config").join("skills"));

    crate::settings::update_settings(prev).expect("restore settings");
}
