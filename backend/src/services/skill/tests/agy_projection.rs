//! Antigravity 的 Skills 部署（上游 c2825a3cb、b82ef6082，以 d1278dbf6 为终态）。
//! 上游用例走 `update_managed_skill_files`，Web 没有它，改走真实的 `update_skill`。

use super::*;
use tempfile::tempdir;

struct SyncMethodGuard {
    previous: AppSettings,
}

impl SyncMethodGuard {
    /// 调用方必须先建好 [`temp_home`]，设置才不会写进真实目录。
    fn set(method: SyncMethod) -> Self {
        let previous = crate::settings::get_settings();
        let mut next = previous.clone();
        next.skill_sync_method = method;
        update_settings(next).expect("set test skill sync method");
        Self { previous }
    }
}

impl Drop for SyncMethodGuard {
    fn drop(&mut self) {
        let _ = update_settings(self.previous.clone());
    }
}

fn agy_native(directory: &str) -> PathBuf {
    let dir = SkillService::get_app_skills_dir(&AppType::Agy).unwrap();
    fs::create_dir_all(&dir).unwrap();
    dir.join(directory)
}

fn ssot(directory: &str) -> PathBuf {
    SkillService::get_ssot_dir().unwrap().join(directory)
}

fn is_real_dir(path: &Path) -> bool {
    path.is_dir() && !SkillService::is_symlink(path)
}

fn save_agy_skill(db: &Arc<Database>, directory: &str, from_repo: bool) -> InstalledSkill {
    let mut skill = poisoned_skill(&format!("owner/repo:{directory}"), directory);
    if from_repo {
        skill.repo_owner = Some("owner".to_string());
        skill.repo_name = Some("repo".to_string());
        skill.repo_branch = Some("main".to_string());
    }
    skill.apps.agy = true;
    db.save_skill(&skill).unwrap();
    skill
}

/// 用夹具目录当远端仓库，走真实的更新流程。
async fn update_from(db: &Arc<Database>, remote: &Path, skill: &InstalledSkill) {
    SkillService {
        repo_fixture: Some(remote.to_path_buf()),
        ..SkillService::new()
    }
    .update_skill(db, &skill.id)
    .await
    .expect("update skill");
}

#[test]
#[serial]
fn agy_sync_uses_real_directory_copy_under_auto_and_copy() {
    for method in [SyncMethod::Auto, SyncMethod::Copy] {
        let _home = temp_home();
        let _sync_method = SyncMethodGuard::set(method);
        write_skill(&ssot("demo-skill"), "demo");

        SkillService::sync_to_app_dir("demo-skill", &AppType::Agy).expect("agy sync");
        let native = agy_native("demo-skill");
        assert!(
            is_real_dir(&native),
            "must be a real directory under {method:?}"
        );
        assert_eq!(
            fs::read(native.join("SKILL.md")).unwrap(),
            fs::read(ssot("demo-skill").join("SKILL.md")).unwrap()
        );

        // 其他应用在 Auto 下仍是链接（Windows 上可能是目录联接）
        if method == SyncMethod::Auto {
            SkillService::sync_to_app_dir("demo-skill", &AppType::Claude).expect("claude sync");
            let claude = SkillService::get_app_skills_dir(&AppType::Claude)
                .unwrap()
                .join("demo-skill");
            assert!(SkillService::is_symlink(&claude));
        }
    }
}

#[tokio::test]
#[serial]
async fn agy_explicit_symlink_method_links_and_survives_startup_repair() {
    let _home = temp_home();
    let db = Arc::new(Database::memory().unwrap());
    let skill = save_agy_skill(&db, "demo-skill", true);
    write_skill(&ssot("demo-skill"), "demo");
    let native = agy_native("demo-skill");

    // 先在默认的 Auto 下落成副本
    {
        let _sync_method = SyncMethodGuard::set(SyncMethod::Auto);
        SkillService::sync_to_app_dir("demo-skill", &AppType::Agy).unwrap();
        assert!(is_real_dir(&native));
    }

    let _sync_method = SyncMethodGuard::set(SyncMethod::Symlink);

    // 重新同步把没改过的副本换成链接
    SkillService::sync_to_app_dir("demo-skill", &AppType::Agy).unwrap();
    assert!(SkillService::is_symlink(&native));

    // 启动修复不能把它换回副本
    assert_eq!(SkillService::repair_agy_skill_links(&db).unwrap(), 0);
    assert!(SkillService::is_symlink(&native));

    // 更新 Skill 后仍是链接，读到的是新内容
    let remote = tempdir().unwrap();
    write_skill(&remote.path().join("demo-skill"), "updated");
    update_from(&db, remote.path(), &skill).await;
    assert!(SkillService::is_symlink(&native));
    assert!(fs::read_to_string(native.join("SKILL.md"))
        .unwrap()
        .contains("name: updated"));
}

#[test]
#[serial]
fn agy_explicit_symlink_method_keeps_edited_copy() {
    let _home = temp_home();
    let _sync_method = SyncMethodGuard::set(SyncMethod::Symlink);
    write_skill(&ssot("demo-skill"), "demo");
    let native = agy_native("demo-skill");
    write_skill(&native, "edited-in-agy");
    let edited = fs::read(native.join("SKILL.md")).unwrap();

    SkillService::sync_to_app_dir("demo-skill", &AppType::Agy)
        .expect_err("edited copy must not be replaced by a link");
    assert!(!SkillService::is_symlink(&native));
    assert_eq!(fs::read(native.join("SKILL.md")).unwrap(), edited);
}

#[test]
#[serial]
fn agy_repair_replaces_managed_link_and_keeps_foreign_link() {
    let home = temp_home();
    let _sync_method = SyncMethodGuard::set(SyncMethod::Auto);
    let db = Arc::new(Database::memory().unwrap());
    save_agy_skill(&db, "managed-skill", false);
    save_agy_skill(&db, "foreign-skill", false);
    write_skill(&ssot("managed-skill"), "managed");
    write_skill(&ssot("foreign-skill"), "managed-different");
    let external = home.path().join("external-foreign-skill");
    write_skill(&external, "external");
    let external_bytes = fs::read(external.join("SKILL.md")).unwrap();

    let managed = agy_native("managed-skill");
    let foreign = agy_native("foreign-skill");
    SkillService::create_symlink(&ssot("managed-skill"), &managed).unwrap();
    SkillService::create_symlink(&external, &foreign).unwrap();

    assert_eq!(SkillService::repair_agy_skill_links(&db).unwrap(), 1);
    assert!(is_real_dir(&managed));
    assert_eq!(
        fs::read(managed.join("SKILL.md")).unwrap(),
        fs::read(ssot("managed-skill").join("SKILL.md")).unwrap()
    );
    // 换掉的只是链接，主副本还在
    assert!(ssot("managed-skill").join("SKILL.md").is_file());
    // 指向外部的链接（用户自己建的）不得被覆盖或修改源文件
    assert!(SkillService::is_symlink(&foreign));
    assert_eq!(fs::read(external.join("SKILL.md")).unwrap(), external_bytes);
    // 再次执行应幂等返回 0
    assert_eq!(SkillService::repair_agy_skill_links(&db).unwrap(), 0);
}

#[tokio::test]
#[serial]
async fn agy_refresh_and_update_convert_legacy_link_to_copy() {
    let _home = temp_home();
    let _sync_method = SyncMethodGuard::set(SyncMethod::Auto);
    let db = Arc::new(Database::memory().unwrap());

    // 刷新链接部署后转为真实目录
    write_skill(&ssot("refresh-skill"), "v1");
    let native = agy_native("refresh-skill");
    SkillService::create_symlink(&ssot("refresh-skill"), &native).unwrap();
    let deployment = SkillService::inspect_pi_skill_destination(
        &ssot("refresh-skill"),
        &native,
        "refresh-skill",
        &AppType::Agy,
    )
    .unwrap()
    .expect("link deployment detected");
    assert!(matches!(deployment, PiSkillDeployment::Symlink { .. }));
    SkillService::refresh_pi_skill_destination(
        &ssot("refresh-skill"),
        &native,
        "refresh-skill",
        &deployment,
        &AppType::Agy,
    )
    .expect("refresh converts the link to a copy");
    assert!(is_real_dir(&native));

    // 更新时，存量链接和缺失的目标都落为真实目录
    let remote = tempdir().unwrap();
    for (directory, linked) in [("update-skill", true), ("missing-native", false)] {
        let skill = save_agy_skill(&db, directory, true);
        write_skill(&ssot(directory), "old");
        write_skill(&remote.path().join(directory), "new");
        let native = agy_native(directory);
        if linked {
            SkillService::create_symlink(&ssot(directory), &native).unwrap();
        }
        update_from(&db, remote.path(), &skill).await;
        assert!(is_real_dir(&native), "{directory}");
        assert!(fs::read_to_string(native.join("SKILL.md"))
            .unwrap()
            .contains("name: new"));
        assert!(ssot(directory).join("SKILL.md").is_file());
    }
}

#[test]
#[serial]
fn agy_import_replaces_existing_link_with_copy() {
    let home = temp_home();
    let _sync_method = SyncMethodGuard::set(SyncMethod::Auto);
    let db = Arc::new(Database::memory().unwrap());

    // 指向外部目录的链接
    let external = home.path().join("external-skill");
    write_skill(&external, "external");
    let external_bytes = fs::read(external.join("SKILL.md")).unwrap();
    let native_ext = agy_native("ext-skill");
    SkillService::create_symlink(&external, &native_ext).unwrap();
    // 已经指向主副本的链接
    write_skill(&ssot("alias-skill"), "aliased");
    let native_alias = agy_native("alias-skill");
    SkillService::create_symlink(&ssot("alias-skill"), &native_alias).unwrap();

    let select = |directory: &str| ImportSkillSelection {
        directory: directory.into(),
        apps: SkillApps::only(&AppType::Agy),
    };
    let imported =
        SkillService::import_from_apps(&db, vec![select("ext-skill"), select("alias-skill")])
            .expect("import AGY links");
    assert_eq!(imported.len(), 2);

    assert!(is_real_dir(&native_ext));
    assert_eq!(
        fs::read(native_ext.join("SKILL.md")).unwrap(),
        external_bytes
    );
    assert_eq!(fs::read(external.join("SKILL.md")).unwrap(), external_bytes);
    assert!(is_real_dir(&native_alias));
    assert!(ssot("alias-skill").join("SKILL.md").is_file());

    // 导入后可以关掉，外部源不动
    SkillService::toggle_app(&db, &imported[0].id, &AppType::Agy, false).unwrap();
    assert!(!native_ext.exists());
    assert_eq!(fs::read(external.join("SKILL.md")).unwrap(), external_bytes);
}

/// Web 补充：链接内容和已有主副本不同，不替换，也不记启用。
#[test]
#[serial]
fn agy_import_keeps_a_link_whose_content_differs_from_the_managed_copy() {
    let home = temp_home();
    let db = Arc::new(Database::memory().unwrap());
    let external = home.path().join("external-skill");
    write_skill(&external, "external");
    write_skill(&ssot("demo-skill"), "managed");
    let native = agy_native("demo-skill");
    SkillService::create_symlink(&external, &native).unwrap();

    SkillService::import_from_apps(
        &db,
        vec![ImportSkillSelection {
            directory: "demo-skill".into(),
            apps: SkillApps::only(&AppType::Agy),
        }],
    )
    .expect_err("the conflict is reported");
    assert!(SkillService::is_symlink(&native));
    assert!(external.join("SKILL.md").is_file());
    assert!(db
        .get_all_installed_skills()
        .unwrap()
        .values()
        .all(|skill| !skill.apps.agy));
}

#[tokio::test]
#[serial]
async fn copy_deployment_tolerates_python_bytecode_cache_on_resync_update_and_disable() {
    let _home = temp_home();
    let _sync_method = SyncMethodGuard::set(SyncMethod::Copy);
    let db = Arc::new(Database::memory().unwrap());
    let skill = save_agy_skill(&db, "py-skill", true);
    let write_version = |dir: &Path, name: &str| {
        write_skill(dir, name);
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("scripts/helper.py"), format!("NAME = '{name}'\n")).unwrap();
    };
    write_version(&ssot("py-skill"), "py-v1");
    SkillService::sync_to_app_dir("py-skill", &AppType::Agy).expect("initial copy sync");
    let native = agy_native("py-skill");
    // 模拟在副本里运行 Python 模块后产生的字节码缓存
    let run_python = || {
        let pycache = native.join("scripts/__pycache__");
        fs::create_dir_all(&pycache).unwrap();
        fs::write(pycache.join("helper.cpython-311.pyc"), b"pycache").unwrap();
        fs::write(native.join("scripts/helper.pyc"), b"standalone").unwrap();
    };

    run_python();
    let failed = SkillService::sync_to_app_unlocked(&db, &AppType::Agy).unwrap();
    assert!(failed.is_empty(), "resync with pycache must succeed");

    run_python();
    let remote = tempdir().unwrap();
    write_version(&remote.path().join("py-skill"), "py-v2");
    update_from(&db, remote.path(), &skill).await;
    assert_eq!(
        fs::read_to_string(native.join("scripts/helper.py")).unwrap(),
        "NAME = 'py-v2'\n"
    );

    run_python();
    SkillService::toggle_app(&db, &skill.id, &AppType::Agy, false)
        .expect("disable with pycache must succeed");
    assert!(!native.exists());
    assert!(!db.get_installed_skill(&skill.id).unwrap().unwrap().apps.agy);
    assert!(ssot("py-skill").join("SKILL.md").is_file());
}

#[test]
fn deployment_hash_protects_user_files_dirs_and_symlinks_around_pycache() {
    let temp = tempdir().expect("tempdir");
    let source = temp.path().join("source");
    let dest = temp.path().join("dest");
    write_skill(&source, "py");
    fs::create_dir_all(source.join("scripts")).unwrap();
    fs::write(source.join("scripts/helper.py"), "print('ok')\n").unwrap();
    SkillService::copy_dir_recursive(&source, &dest).unwrap();

    let scripts = dest.join("scripts");
    let pycache = scripts.join("__pycache__");
    fs::create_dir_all(&pycache).unwrap();
    fs::write(pycache.join("helper.cpython-311.pyc"), b"pyc-bytes").unwrap();
    fs::write(scripts.join("helper.pyc"), b"pyc-bytes").unwrap();
    let inspect =
        || SkillService::inspect_pi_skill_destination(&source, &dest, "py-skill", &AppType::Agy);

    // 纯字节码缓存被容忍
    assert!(matches!(
        inspect(),
        Ok(Some(PiSkillDeployment::Copy { .. }))
    ));

    // `__pycache__` 里混入用户文件、子目录，或目录叫 `*.pyc`、隐藏文件、空目录：都要保护
    let user_note = pycache.join("notes.txt");
    let hidden = dest.join(".local");
    for file in [&user_note, &hidden] {
        fs::write(file, "user").unwrap();
        assert!(inspect().is_err(), "{} must be protected", file.display());
        fs::remove_file(file).unwrap();
    }
    for dir in [
        pycache.join("nested"),
        scripts.join("fake.pyc"),
        dest.join("user-empty"),
    ] {
        fs::create_dir_all(&dir).unwrap();
        assert!(inspect().is_err(), "{} must be protected", dir.display());
        fs::remove_dir_all(&dir).unwrap();
    }

    // 名为 `__pycache__` 或 `*.pyc` 的链接也要保护
    let external = temp.path().join("external-target");
    fs::create_dir_all(&external).unwrap();
    fs::remove_dir_all(&pycache).unwrap();
    for link in [pycache.clone(), scripts.join("evil.pyc")] {
        SkillService::create_symlink(&external, &link).unwrap();
        assert!(inspect().is_err(), "{} must be protected", link.display());
        SkillService::remove_path(&link).unwrap();
    }
    assert!(inspect().is_ok());
}
