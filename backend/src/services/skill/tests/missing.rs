//! 主副本在 CC Switch 之外被删掉的 Skill（上游 3332f2938 / #2279）。

use super::*;

/// 只有真的缺文件的记录会被列出和移除。
#[test]
#[serial]
fn missing_skills_are_listed_and_only_their_records_are_removed() {
    let _home = temp_home();
    let db = Arc::new(Database::memory().unwrap());
    let ssot = SkillService::get_ssot_dir().unwrap();

    let kept = poisoned_skill("owner/repo:kept", "kept");
    let gone = poisoned_skill("owner/repo:gone", "gone");
    // 目录名非法的旧记录不参与，仍由普通卸载处理
    let invalid = poisoned_skill("owner/repo:hidden", ".hidden");
    for skill in [&kept, &gone, &invalid] {
        db.save_skill(skill).unwrap();
    }
    write_skill(&ssot.join("kept"), "kept");

    assert_eq!(SkillService::list_missing(&db).unwrap(), [gone.id.clone()]);

    let ids = [
        kept.id.clone(),
        gone.id.clone(),
        invalid.id.clone(),
        "owner/repo:unknown".to_string(),
    ];
    assert_eq!(
        SkillService::remove_missing(&db, &ids).unwrap(),
        [gone.id.clone()]
    );
    assert!(db.get_installed_skill(&gone.id).unwrap().is_none());
    assert!(db.get_installed_skill(&kept.id).unwrap().is_some());
    assert!(db.get_installed_skill(&invalid.id).unwrap().is_some());
    assert!(ssot.join("kept").join("SKILL.md").exists());
    assert!(SkillService::list_missing(&db).unwrap().is_empty());
}

/// 数据目录改过但还没重启：数据库仍是旧目录里的，不能拿新目录判断缺失。
#[test]
#[serial]
fn missing_skills_are_not_reported_while_the_database_is_from_another_directory() {
    let home = temp_home();
    let skill = poisoned_skill("owner/repo:skill", "test-skill");
    let ids = std::slice::from_ref(&skill.id);
    let open_in = |dir: &Path| {
        fs::create_dir_all(dir).unwrap();
        let db = Database::memory().unwrap();
        let mut on_disk = rusqlite::Connection::open(dir.join("cc-switch.db")).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            rusqlite::backup::Backup::new(&conn, &mut on_disk)
                .unwrap()
                .run_to_completion(100, Duration::ZERO, None)
                .unwrap();
        }
        *db.conn.lock().unwrap() = on_disk;
        let db = Arc::new(db);
        db.save_skill(&skill).unwrap();
        db
    };

    let elsewhere = open_in(&home.path().join("old-config-dir"));
    assert!(SkillService::list_missing(&elsewhere).unwrap().is_empty());
    assert!(SkillService::remove_missing(&elsewhere, ids)
        .unwrap()
        .is_empty());
    assert!(elsewhere.get_installed_skill(&skill.id).unwrap().is_some());

    let current = open_in(&crate::config::get_app_config_dir());
    assert_eq!(SkillService::list_missing(&current).unwrap(), ids);
}

/// 没有主副本可比对，应用目录里的真实目录可能是用户自己的：全部保留，也不因此拒绝移除。
#[test]
#[serial]
fn removing_missing_skills_keeps_real_directories_in_apps() {
    let _home = temp_home();
    let _pi_dir = crate::pi_config::test_support::TestAgentDir::new();
    let db = Arc::new(Database::memory().unwrap());
    let mut skill = poisoned_skill("owner/repo:skill", "test-skill");
    let apps = [AppType::Claude, AppType::Agy, AppType::Pi];
    let native = |app: &AppType| {
        SkillService::get_app_skills_dir(app)
            .unwrap()
            .join("test-skill")
    };
    for app in &apps {
        skill.apps.set_enabled_for(app, true);
        write_skill(&native(app), "mine");
    }
    db.save_skill(&skill).unwrap();

    let removed = SkillService::remove_missing(&db, std::slice::from_ref(&skill.id)).unwrap();

    assert_eq!(removed, [skill.id.clone()]);
    for app in &apps {
        assert!(
            native(app).join("SKILL.md").exists(),
            "{app:?} copy must be kept"
        );
    }
}

#[test]
#[serial]
fn removing_missing_skills_cleans_only_links_to_the_main_copy() {
    let home = temp_home();
    let db = Arc::new(Database::memory().unwrap());
    let skill = poisoned_skill("owner/repo:skill", "test-skill");
    db.save_skill(&skill).unwrap();
    let source = SkillService::get_ssot_dir().unwrap().join("test-skill");
    let elsewhere = home.path().join("elsewhere");
    let link = |app: &AppType, target: &Path| {
        let native = SkillService::get_app_skills_dir(app)
            .unwrap()
            .join("test-skill");
        fs::create_dir_all(target).unwrap();
        fs::create_dir_all(native.parent().unwrap()).unwrap();
        SkillService::create_symlink(target, &native).unwrap();
        native
    };
    let managed = link(&AppType::Claude, &source);
    let foreign = link(&AppType::Codex, &elsewhere);
    fs::remove_dir_all(&source).unwrap();

    let removed = SkillService::remove_missing(&db, std::slice::from_ref(&skill.id)).unwrap();

    assert_eq!(removed, [skill.id.clone()]);
    assert!(!SkillService::is_symlink(&managed));
    assert!(SkillService::is_symlink(&foreign));
}
