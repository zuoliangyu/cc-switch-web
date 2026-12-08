use super::{import_opencode_providers_from_live, ProviderService};
use crate::app_config::AppType;
use crate::database::Database;
use crate::opencode_config;
use crate::provider::Provider;
use crate::settings::{get_settings, update_settings, AppSettings};
use crate::store::AppState;
use crate::test_support::EnvVars;
use serde_json::json;
use serial_test::serial;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

struct Fixture {
    previous_settings: AppSettings,
    _env: EnvVars,
    config_path: PathBuf,
    state: AppState,
    _dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let env = EnvVars::new()
            .set("CC_SWITCH_TEST_HOME", dir.path())
            .set("OPENCODE_DB", dir.path().join("opencode.db"));
        let previous_settings = get_settings();
        let config_dir = dir.path().join("opencode");
        fs::create_dir_all(&config_dir).unwrap();
        update_settings(AppSettings {
            opencode_config_dir: Some(config_dir.to_string_lossy().into_owned()),
            ..Default::default()
        })
        .unwrap();
        Self {
            previous_settings,
            _env: env,
            config_path: config_dir.join("opencode.json"),
            state: AppState::new(Arc::new(Database::memory().unwrap())),
            _dir: dir,
        }
    }

    fn imported(&self) -> Provider {
        self.state
            .db
            .get_provider_by_id("opencode-go", &AppType::OpenCode)
            .unwrap()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Restore the cached settings while writes still target the temporary home.
        update_settings(self.previous_settings.clone()).unwrap();
    }
}

const KEY_ONLY_CONFIG: &str = r#"{
  // Keep this comment and the user's formatting during import.
  "provider": {"opencode-go": {"options": {"apiKey": "{env:OPENCODE_API_KEY}"}}}
}"#;

#[test]
#[serial]
fn opencode_builtin_import_is_read_only_and_existing_override_is_editable() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();
    let original_permissions = fs::metadata(&fixture.config_path).unwrap().permissions();
    let mut read_only = original_permissions.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&fixture.config_path, read_only).unwrap();

    let imported = import_opencode_providers_from_live(&fixture.state);
    fs::set_permissions(&fixture.config_path, original_permissions).unwrap();
    assert_eq!(imported.unwrap(), 1);
    assert_eq!(
        import_opencode_providers_from_live(&fixture.state).unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(&fixture.config_path).unwrap(),
        KEY_ONLY_CONFIG
    );

    let mut provider = fixture.imported();
    assert!(provider.settings_config.get("npm").is_none());
    assert!(provider.settings_config["options"].get("baseURL").is_none());
    provider.settings_config["options"]["apiKey"] = json!("edited-test-key");
    ProviderService::update(&fixture.state, AppType::OpenCode, None, provider).unwrap();
    let saved = opencode_config::get_providers().unwrap();
    assert_eq!(saved["opencode-go"]["options"]["apiKey"], "edited-test-key");
    assert!(saved["opencode-go"].get("npm").is_none());
    assert!(saved["opencode-go"]["options"].get("baseURL").is_none());
}

#[test]
#[serial]
fn opencode_builtin_partial_model_override_can_omit_display_name() {
    let fixture = Fixture::new();
    opencode_config::set_provider(
        "opencode-go",
        json!({"models": {"glm-5": {"limit": {"context": 100000, "output": 10000}}}}),
    )
    .unwrap();
    assert_eq!(
        import_opencode_providers_from_live(&fixture.state).unwrap(),
        1
    );
    let mut provider = fixture.imported();
    assert!(provider.settings_config["models"]["glm-5"]
        .get("name")
        .is_none());
    provider.settings_config["options"]["apiKey"] = json!("edited-test-key");
    ProviderService::update(&fixture.state, AppType::OpenCode, None, provider).unwrap();
    let saved = opencode_config::get_providers().unwrap();
    assert!(saved["opencode-go"]["models"]["glm-5"]
        .get("name")
        .is_none());
    assert_eq!(
        saved["opencode-go"]["models"]["glm-5"]["limit"]["context"],
        100000
    );
}

/// Web 写 live 时对缺 `npm` / `options` 的配置只记日志、不报错（上游会报错），这里改用
/// 坏掉的 opencode.json 让写入失败，验证同一条回滚语义。
#[test]
#[serial]
fn opencode_failed_update_keeps_previous_provider() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();
    import_opencode_providers_from_live(&fixture.state).unwrap();
    let before = fixture.imported();
    fs::write(&fixture.config_path, "{broken").unwrap();
    let live_before = fs::read(&fixture.config_path).unwrap();

    let mut edited = before.clone();
    edited.name = "Failed edit".into();
    edited.settings_config["options"]["apiKey"] = json!("edited-key");
    ProviderService::update(&fixture.state, AppType::OpenCode, None, edited).unwrap_err();

    assert_eq!(fs::read(&fixture.config_path).unwrap(), live_before);
    let restored = fixture.imported();
    assert_eq!(restored.name, before.name);
    assert_eq!(restored.settings_config, before.settings_config);
}

/// 并发交错回归：A 读到旧快照、存进无效配置后，B 的有效更新先完成落库并写进 live；
/// A 的 live 写入此刻才失败。回滚必须放弃——当前行已不是 A 刚写入的行，恢复旧快照会
/// 覆盖 B 已成功的编辑（OpenCode 没有切换锁，后端允许这种交错）。
#[test]
#[serial]
fn opencode_failed_update_skips_rollback_when_row_changed_concurrently() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();
    import_opencode_providers_from_live(&fixture.state).unwrap();
    let snapshot = fixture.imported();

    // A：读到旧快照后，先把无效配置写进行（live 写入将在校验阶段失败）。
    let mut invalid = snapshot.clone();
    invalid.name = "A edit".into();
    invalid.settings_config = json!({"models": []});
    fixture
        .state
        .db
        .save_provider(&AppType::OpenCode, &invalid)
        .unwrap();
    let written = fixture
        .state
        .db
        .get_provider_by_id("opencode-go", &AppType::OpenCode)
        .unwrap();

    // B：并发更新先完成，有效配置已落库并写进 live。
    let mut valid_b = snapshot.clone();
    valid_b.name = "B edit".into();
    valid_b.settings_config = json!({
        "npm": "@ai-sdk/openai-compatible",
        "models": {"glm-5": {"name": "GLM 5"}},
    });
    let b_settings = valid_b.settings_config.clone();
    ProviderService::update(&fixture.state, AppType::OpenCode, None, valid_b).unwrap();

    let rolled_back = ProviderService::rollback_failed_update_row(
        &fixture.state,
        written.as_ref(),
        Some(&snapshot),
        "opencode-go",
    )
    .unwrap();
    assert!(!rolled_back);
    let current = fixture.imported();
    assert_eq!(current.name, "B edit");
    assert_eq!(current.settings_config, b_settings);
}

/// 没有并发写入时，失败回滚仍恢复旧快照（原有语义不回退）。
#[test]
#[serial]
fn opencode_failed_update_still_restores_row_without_concurrent_write() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();
    import_opencode_providers_from_live(&fixture.state).unwrap();
    let snapshot = fixture.imported();

    let mut invalid = snapshot.clone();
    invalid.name = "A edit".into();
    invalid.settings_config = json!({"models": []});
    fixture
        .state
        .db
        .save_provider(&AppType::OpenCode, &invalid)
        .unwrap();
    let written = fixture
        .state
        .db
        .get_provider_by_id("opencode-go", &AppType::OpenCode)
        .unwrap();

    let rolled_back = ProviderService::rollback_failed_update_row(
        &fixture.state,
        written.as_ref(),
        Some(&snapshot),
        "opencode-go",
    )
    .unwrap();
    assert!(rolled_back);
    let restored = fixture.imported();
    assert_eq!(restored.name, snapshot.name);
    assert_eq!(restored.settings_config, snapshot.settings_config);
}

/// 并发交错回归：本次是新建托管行（existing 为 None），回滚是删行；删前该行已被并发
/// 写入改成别人的内容时，不能误删。
#[test]
#[serial]
fn opencode_failed_create_skips_delete_when_row_changed_concurrently() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();

    // A：新建行（live 写入即将失败），行此前不存在。
    let created = Provider::with_id(
        "opencode-go".into(),
        "opencode-go".into(),
        json!({"models": []}),
        None,
    );
    fixture
        .state
        .db
        .save_provider(&AppType::OpenCode, &created)
        .unwrap();
    let written = fixture
        .state
        .db
        .get_provider_by_id("opencode-go", &AppType::OpenCode)
        .unwrap();

    // B：并发把这行改成了自己的内容。
    let mut concurrent = created.clone();
    concurrent.name = "B wins".into();
    concurrent.settings_config =
        json!({"npm": "@ai-sdk/openai-compatible", "models": {"glm-5": {}}});
    fixture
        .state
        .db
        .save_provider(&AppType::OpenCode, &concurrent)
        .unwrap();

    let rolled_back = ProviderService::rollback_failed_update_row(
        &fixture.state,
        written.as_ref(),
        None,
        "opencode-go",
    )
    .unwrap();
    assert!(!rolled_back);
    let current = fixture.imported();
    assert_eq!(current.name, "B wins");
}

/// 没有并发写入时，新建托管行失败仍删掉自己刚建的行（原有语义不回退）。
#[test]
#[serial]
fn opencode_failed_create_still_deletes_own_row() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();
    let created = Provider::with_id(
        "opencode-go".into(),
        "opencode-go".into(),
        json!({"models": []}),
        None,
    );
    fixture
        .state
        .db
        .save_provider(&AppType::OpenCode, &created)
        .unwrap();
    let written = fixture
        .state
        .db
        .get_provider_by_id("opencode-go", &AppType::OpenCode)
        .unwrap();

    let rolled_back = ProviderService::rollback_failed_update_row(
        &fixture.state,
        written.as_ref(),
        None,
        "opencode-go",
    )
    .unwrap();
    assert!(rolled_back);
    assert!(fixture
        .state
        .db
        .get_provider_by_id("opencode-go", &AppType::OpenCode)
        .unwrap()
        .is_none());
}

#[test]
#[serial]
fn opencode_builtin_incomplete_copies_cannot_be_added_to_live() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();
    for (index, config) in [
        json!({"options": {"apiKey": "test-key"}}),
        json!({"npm": "@ai-sdk/openai-compatible", "models": {}}),
        json!({"models": {"glm-5": {"name": "GLM 5"}}}),
        json!({"npm": "  ", "models": {"glm-5": {"name": "GLM 5"}}}),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("opencode-go-copy-{index}");
        let provider = Provider::with_id(id.clone(), id.clone(), config, None);
        ProviderService::add(&fixture.state, AppType::OpenCode, provider, false).unwrap();
        let error = ProviderService::switch(&fixture.state, AppType::OpenCode, &id).unwrap_err();
        assert!(error.to_string().contains("npm"));
        assert_eq!(
            fs::read_to_string(&fixture.config_path).unwrap(),
            KEY_ONLY_CONFIG
        );
        let saved = fixture
            .state
            .db
            .get_provider_by_id(&id, &AppType::OpenCode)
            .unwrap()
            .unwrap();
        assert_eq!(saved.meta.unwrap().live_config_managed, Some(false));
    }

    let complete = Provider::with_id(
        "custom-copy".into(),
        "Complete copy".into(),
        json!({"npm": "@ai-sdk/openai-compatible", "models": {"glm-5": {"name": "GLM 5"}}}),
        None,
    );
    ProviderService::add(&fixture.state, AppType::OpenCode, complete, false).unwrap();
    ProviderService::switch(&fixture.state, AppType::OpenCode, "custom-copy").unwrap();
    assert!(opencode_config::get_providers()
        .unwrap()
        .contains_key("custom-copy"));
}

#[test]
#[serial]
fn opencode_builtin_removed_override_cannot_reuse_live_membership() {
    let fixture = Fixture::new();
    fs::write(&fixture.config_path, KEY_ONLY_CONFIG).unwrap();
    import_opencode_providers_from_live(&fixture.state).unwrap();
    opencode_config::remove_provider("opencode-go").unwrap();
    let previous = fs::read(&fixture.config_path).unwrap();
    let error =
        ProviderService::switch(&fixture.state, AppType::OpenCode, "opencode-go").unwrap_err();
    assert!(error.to_string().contains("npm"));
    assert_eq!(fs::read(&fixture.config_path).unwrap(), previous);
}

#[test]
#[serial]
fn opencode_builtin_credential_only_import_does_not_create_config() {
    let fixture = Fixture::new();
    let db_path = fixture._dir.path().join("opencode.db");
    let db = rusqlite::Connection::open(&db_path).unwrap();
    db.execute_batch(
        "CREATE TABLE credential (id TEXT, integration_id TEXT, label TEXT, value TEXT,
            connector_id TEXT, active INTEGER, time_created INTEGER);
         INSERT INTO credential VALUES ('go', 'opencode-go', 'default',
            '{\"type\":\"key\",\"key\":\"credential-test-key\"}', NULL, 1, 1);",
    )
    .unwrap();
    drop(db);
    let original_db = fs::read(&db_path).unwrap();
    assert_eq!(
        import_opencode_providers_from_live(&fixture.state).unwrap(),
        0
    );
    assert!(!fixture.config_path.exists());
    assert!(fixture
        .state
        .db
        .get_all_providers(&AppType::OpenCode)
        .unwrap()
        .is_empty());
    assert_eq!(fs::read(&db_path).unwrap(), original_db);
}

#[cfg(unix)]
#[test]
#[serial]
fn opencode_builtin_import_preserves_symlink() {
    let fixture = Fixture::new();
    let target = fixture.config_path.with_file_name("dotfiles.json");
    fs::write(&target, KEY_ONLY_CONFIG).unwrap();
    std::os::unix::fs::symlink(&target, &fixture.config_path).unwrap();
    assert_eq!(
        import_opencode_providers_from_live(&fixture.state).unwrap(),
        1
    );
    assert!(fs::symlink_metadata(&fixture.config_path)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read_to_string(target).unwrap(), KEY_ONLY_CONFIG);
}

#[test]
#[serial]
fn opencode_jsonc_provider_and_mcp_workflows_preserve_comments() {
    let fixture = Fixture::new();
    let path = fixture.config_path.with_extension("jsonc");
    let other = r#"{"provider":{"ignored":{"options":{"apiKey":"json-only"}}},"mcp":{"ignored":{"type":"local","command":["ignored"]}}}"#;
    fs::write(&fixture.config_path, other).unwrap();
    let source = r#"{
  /* 用户配置 */
  "model": "keep-this", // 默认模型
  "provider": {"opencode-go": {"options": {"apiKey": "old"}}},
  "mcp": {"existing": {"type": "local", "command": ["npx", "old"], "enabled": true}},
}"#;
    fs::write(&path, source).unwrap();
    assert_eq!(
        import_opencode_providers_from_live(&fixture.state).unwrap(),
        1
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    let mut provider = fixture.imported();
    provider.settings_config["options"]["apiKey"] = json!("updated");
    ProviderService::update(&fixture.state, AppType::OpenCode, None, provider).unwrap();
    let added = Provider::with_id(
        "custom".into(),
        "Custom".into(),
        json!({
            "npm":"@ai-sdk/openai-compatible", "models":{"test":{"name":"Test"}}
        }),
        None,
    );
    ProviderService::add(&fixture.state, AppType::OpenCode, added, false).unwrap();
    ProviderService::switch(&fixture.state, AppType::OpenCode, "custom").unwrap();
    assert!(opencode_config::get_providers()
        .unwrap()
        .contains_key("custom"));
    assert_eq!(
        opencode_config::get_providers().unwrap()["opencode-go"]["options"]["apiKey"],
        "updated"
    );
    ProviderService::remove_from_live_config(&fixture.state, AppType::OpenCode, "custom").unwrap();
    ProviderService::delete(&fixture.state, AppType::OpenCode, "opencode-go").unwrap();
    assert!(opencode_config::get_providers().unwrap().is_empty());

    let mut config = crate::mcp::ImportedMcpServers::new();
    let before_import = fs::read(&path).unwrap();
    assert_eq!(crate::mcp::import_from_opencode(&mut config).unwrap(), 1);
    assert_eq!(fs::read(&path).unwrap(), before_import);
    assert_eq!(config["existing"].server["command"], "npx");
    for (id, spec) in [
        ("existing", json!({"command":"npx","args":["updated"]})),
        (
            "added",
            json!({"type":"http","url":"https://example.com/mcp"}),
        ),
    ] {
        crate::mcp::sync_single_server_to_opencode(id, &spec).unwrap();
    }
    let servers = opencode_config::get_mcp_servers().unwrap();
    assert_eq!(servers["existing"]["command"], json!(["npx", "updated"]));
    assert_eq!(servers["added"]["type"], "remote");
    for id in ["existing", "added"] {
        crate::mcp::remove_server_from_opencode(id).unwrap();
    }
    assert!(opencode_config::get_mcp_servers().unwrap().is_empty());
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("/* 用户配置 */"));
    assert!(saved.contains("\"model\": \"keep-this\", // 默认模型"));
    assert_eq!(fs::read_to_string(&fixture.config_path).unwrap(), other);
}

#[test]
#[serial]
fn opencode_jsonc_omo_registration_removal_and_failure_rollback() {
    use crate::services::omo::{OmoService, STANDARD};
    let fixture = Fixture::new();
    let path = fixture.config_path.with_extension("jsonc");
    let other = "{\"plugin\":[\"ignored\"]}";
    fs::write(&fixture.config_path, other).unwrap();
    let source = "{/* OpenCode 注释 */\"model\":\"keep\",\"plugin\":[\"unrelated\"]}";
    fs::write(&path, source).unwrap();
    let unified = fixture._dir.path().join(".omo/omo.jsonc");
    fs::create_dir_all(unified.parent().unwrap()).unwrap();
    let original_omo = "{/* OMO 注释 */\"[codex]\":{\"agents\":{}},\"_migrations\":[\"keep\"]}";
    fs::write(&unified, original_omo).unwrap();
    OmoService::write_config_to_file(&fixture.state, &STANDARD).unwrap();
    assert_eq!(
        opencode_config::read_opencode_config().unwrap()["plugin"],
        json!(["unrelated", "oh-my-openagent@latest"])
    );
    assert!(fs::read_to_string(&path)
        .unwrap()
        .contains("/* OpenCode 注释 */"));
    assert!(fs::read_to_string(&unified)
        .unwrap()
        .contains("/* OMO 注释 */"));
    OmoService::delete_config_file(&STANDARD).unwrap();
    assert_eq!(
        opencode_config::read_opencode_config().unwrap()["plugin"],
        json!(["unrelated"])
    );
    let omo: serde_json::Value = json5::from_str(&fs::read_to_string(&unified).unwrap()).unwrap();
    assert!(omo.get("[opencode]").is_none());
    assert_eq!(omo["_migrations"], json!(["keep"]));

    // Plugin sync failure must restore the exact OMO bytes for both enable and disable.
    for original in [
        original_omo,
        "{/*keep*/\"[opencode]\":{\"agents\":{\"old\":{}}},\"[codex]\":{}}",
    ] {
        fs::write(&unified, original).unwrap();
        fs::write(&path, "{broken").unwrap();
        assert!(OmoService::write_config_to_file(&fixture.state, &STANDARD).is_err());
        assert_eq!(fs::read_to_string(&unified).unwrap(), original);
        assert!(OmoService::delete_config_file(&STANDARD).is_err());
        assert_eq!(fs::read_to_string(&unified).unwrap(), original);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
    }
    assert_eq!(fs::read_to_string(&fixture.config_path).unwrap(), other);
}

/// 上游 bd3d3880：启用 OMO 后删不掉 OMO Slim 的配置时，切换本身成功，但要带一条警告。
#[test]
#[serial]
fn switching_omo_variant_warns_when_the_other_variant_config_cannot_be_removed() {
    use crate::services::omo::SLIM;
    let fixture = Fixture::new();
    // 另一个变体的配置位置被一个目录占着，删不掉。
    let other = fixture
        .config_path
        .parent()
        .unwrap()
        .join(SLIM.preferred_filename);
    fs::create_dir_all(other.join("blocker")).unwrap();
    let mut provider = Provider::with_id(
        "omo-a".to_string(),
        "Provider omo-a".to_string(),
        json!({
            "agents": { "writer": { "model": "gpt-4o-mini" } },
            "categories": { "default": ["writer"] },
            "otherFields": { "theme": "dark" }
        }),
        None,
    );
    provider.category = Some("omo".to_string());
    ProviderService::add(&fixture.state, AppType::OpenCode, provider, false).unwrap();

    let result = ProviderService::switch(&fixture.state, AppType::OpenCode, "omo-a")
        .expect("enabling the variant itself succeeded");

    assert_eq!(result.warnings, vec!["omo_variant_cleanup_failed:omo-a"]);
}

/// 上游 3002f088：删除当前 OMO 供应商时先删 live 配置，删不掉就连记录一起保留。
#[test]
#[serial]
fn deleting_current_omo_provider_keeps_the_row_when_config_removal_fails() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    let provider = opencode_omo_provider("omo-current", "omo");
    state
        .db
        .save_provider(&AppType::OpenCode, &provider)
        .unwrap();
    state
        .db
        .set_omo_provider_current(&AppType::OpenCode, &provider.id, "omo")
        .unwrap();

    // 坏掉的 opencode.json 让删除 OMO 配置时同步 plugin 失败。
    fs::write(&fixture.config_path, "{broken").unwrap();

    ProviderService::delete(state, AppType::OpenCode, &provider.id)
        .expect_err("delete should fail when the OMO config cannot be removed");

    assert!(
        state
            .db
            .get_provider_by_id(&provider.id, &AppType::OpenCode)
            .unwrap()
            .is_some(),
        "row must survive a failed config removal"
    );
    assert!(state
        .db
        .is_omo_provider_current(&AppType::OpenCode, &provider.id, "omo")
        .unwrap());
}

/// 上游 9d2914ee：移除 / 停用当前 OMO 配置时删不掉 live，当前指针保持不变。
#[test]
#[serial]
fn removing_or_disabling_current_omo_keeps_it_current_when_config_removal_fails() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    let provider = opencode_omo_provider("omo-current", "omo");
    state
        .db
        .save_provider(&AppType::OpenCode, &provider)
        .unwrap();
    state
        .db
        .set_omo_provider_current(&AppType::OpenCode, &provider.id, "omo")
        .unwrap();

    fs::write(&fixture.config_path, "{broken").unwrap();

    ProviderService::remove_from_live_config(state, AppType::OpenCode, &provider.id)
        .expect_err("remove should fail when the OMO config cannot be removed");
    assert!(state
        .db
        .is_omo_provider_current(&AppType::OpenCode, &provider.id, "omo")
        .unwrap());

    crate::services::omo::OmoService::disable_current(state, &crate::services::omo::STANDARD)
        .expect_err("disable should fail when the OMO config cannot be removed");
    assert!(state
        .db
        .is_omo_provider_current(&AppType::OpenCode, &provider.id, "omo")
        .unwrap());
}

/// 上游 09850601：切换 OMO 时写配置失败，两类当前指针还原成切换前的样子。
#[test]
#[serial]
fn switching_omo_keeps_the_previous_current_when_writing_its_config_fails() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    for (id, category) in [("omo-a", "omo"), ("omo-b", "omo"), ("slim-a", "omo-slim")] {
        ProviderService::add(
            state,
            AppType::OpenCode,
            opencode_omo_provider(id, category),
            false,
        )
        .unwrap();
    }
    let is_current = |id: &str, category: &str| {
        state
            .db
            .is_omo_provider_current(&AppType::OpenCode, id, category)
            .unwrap()
    };

    ProviderService::switch(state, AppType::OpenCode, "omo-a").unwrap();
    // 坏掉的 opencode.json 让写 OMO 配置时同步 plugin 失败。
    let valid = fs::read_to_string(&fixture.config_path).unwrap();
    fs::write(&fixture.config_path, "{broken").unwrap();

    ProviderService::switch(state, AppType::OpenCode, "omo-b")
        .expect_err("switch should fail when the OMO config cannot be written");
    assert!(is_current("omo-a", "omo"));
    assert!(!is_current("omo-b", "omo"));

    // 从 Slim 切到 OMO 失败：Slim 仍是当前，OMO 一类没有当前项。
    fs::write(&fixture.config_path, &valid).unwrap();
    ProviderService::switch(state, AppType::OpenCode, "slim-a").unwrap();
    fs::write(&fixture.config_path, "{broken").unwrap();

    ProviderService::switch(state, AppType::OpenCode, "omo-b")
        .expect_err("switch should fail when the OMO config cannot be written");
    assert!(is_current("slim-a", "omo-slim"));
    assert!(!is_current("omo-a", "omo"));
    assert!(!is_current("omo-b", "omo"));
}

#[test]
#[serial]
fn opencode_raw_fields_survive_import_edit_and_full_config_write() {
    let fixture = Fixture::new();
    let config = json!({
        "npm": "@ai-sdk/openai-compatible",
        "api": "https://api.example.com/v1",
        "env": ["EXAMPLE_API_KEY"],
        "whitelist": ["gpt-4o"],
        "options": {"apiKey": "test-key"},
        "models": {"gpt-4o": {"name":"GPT-4o", "limit": {
            "input":120000, "context":128000, "output":8000
        }}}
    });
    opencode_config::set_provider("raw", config.clone()).unwrap();
    assert_eq!(
        import_opencode_providers_from_live(&fixture.state).unwrap(),
        1
    );
    let mut saved = fixture
        .state
        .db
        .get_provider_by_id("raw", &AppType::OpenCode)
        .unwrap()
        .unwrap();
    assert_eq!(saved.settings_config, config);
    saved.settings_config["options"]["apiKey"] = json!("updated-key");
    let expected = saved.settings_config.clone();
    ProviderService::update(&fixture.state, AppType::OpenCode, None, saved.clone()).unwrap();
    assert_eq!(opencode_config::get_providers().unwrap()["raw"], expected);
    saved.settings_config =
        json!({"$schema":"https://opencode.ai/config.json", "provider":{"raw":expected}});
    super::live::write_live_snapshot(&AppType::OpenCode, &saved).unwrap();
    assert_eq!(opencode_config::get_providers().unwrap()["raw"], expected);
}

// 以下三条迁自上游 b989bd6e：全量 / 单应用同步时某家写失败要点名上报，其余照写。

fn opencode_provider(id: &str) -> Provider {
    let mut provider = Provider::with_id(
        id.to_string(),
        format!("Provider {id}"),
        json!({
            "npm": "@ai-sdk/openai-compatible",
            "name": format!("Provider {id}"),
            "options": {
                "baseURL": "https://api.example.com/v1",
                "apiKey": "test-key"
            },
            "models": { "gpt-4o": { "name": "GPT-4o" } }
        }),
        None,
    );
    provider.category = Some("custom".to_string());
    provider.sort_index = Some(0);
    provider
}

/// 一个新 OpenCode 标识缺 npm/models：在新机器上导入备份时 live 里没有同名条目，写不进去。
fn opencode_row_without_definition(id: &str) -> Provider {
    let mut provider = opencode_provider(id);
    provider.settings_config = json!({
        "name": format!("Provider {id}"),
        "options": {"baseURL": "https://api.example.com/v1", "apiKey": "test-key"}
    });
    provider
}

fn opencode_omo_provider(id: &str, category: &str) -> Provider {
    let mut settings = json!({
        "agents": { "writer": { "model": "gpt-4o-mini" } },
        "otherFields": { "theme": "dark" }
    });
    if category == "omo" {
        settings["categories"] = json!({ "default": ["writer"] });
    }
    let mut provider = Provider::with_id(id.to_string(), format!("Provider {id}"), settings, None);
    provider.category = Some(category.to_string());
    provider
}

#[test]
#[serial]
fn full_live_sync_reports_failed_additive_provider_and_still_writes_the_rest() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    // 排序在前的那家写失败，后面那家照样要写进 live。
    let bad = opencode_row_without_definition("a-bad");
    let mut good = opencode_provider("z-good");
    good.sort_index = Some(1);
    state.db.save_provider(&AppType::OpenCode, &bad).unwrap();
    state.db.save_provider(&AppType::OpenCode, &good).unwrap();

    let error = ProviderService::sync_current_to_live(state)
        .expect_err("a provider that could not be written must not be reported as synced")
        .to_string();
    assert!(error.contains("provider/opencode"), "{error}");
    assert!(error.contains("a-bad"), "{error}");
    assert!(!error.contains("z-good"), "{error}");

    let live = opencode_config::get_providers().unwrap();
    assert!(live.contains_key("z-good"), "{live:?}");
    assert!(!live.contains_key("a-bad"), "{live:?}");
}

#[test]
#[serial]
fn additive_app_sync_reports_failed_provider_and_still_projects_mcp() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    state
        .db
        .save_provider(
            &AppType::OpenCode,
            &opencode_row_without_definition("a-bad"),
        )
        .unwrap();
    state
        .db
        .save_mcp_server(&crate::app_config::McpServer {
            id: "ctx".into(),
            name: "ctx".into(),
            server: json!({"type": "stdio", "command": "ctx-server"}),
            apps: crate::app_config::McpApps {
                opencode: true,
                ..Default::default()
            },
            description: None,
            homepage: None,
            docs: None,
            tags: vec![],
        })
        .unwrap();

    let error = ProviderService::sync_current_provider_for_app(state, AppType::OpenCode)
        .expect_err("failed provider must be reported")
        .to_string();
    assert!(error.contains("a-bad"), "{error}");
    assert!(
        opencode_config::get_mcp_servers()
            .unwrap()
            .contains_key("ctx"),
        "MCP must still be projected after a provider failure"
    );
}

#[test]
#[serial]
fn syncing_opencode_succeeds_with_omo_presets_and_leaves_them_out_of_opencode_json() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    // OMO / OMO Slim 预设由 OmoService 写自己的文件，不进 opencode.json；
    // 导入的不带 meta，在界面里添加的带 live_config_managed = true。
    let omo = opencode_omo_provider("omo-imported", "omo");
    let mut slim = opencode_omo_provider("omo-slim-added", "omo-slim");
    slim.meta = Some(crate::provider::ProviderMeta {
        live_config_managed: Some(true),
        ..Default::default()
    });
    let good = opencode_provider("z-good");
    for provider in [&omo, &slim, &good] {
        state
            .db
            .save_provider(&AppType::OpenCode, provider)
            .unwrap();
    }

    ProviderService::sync_current_provider_for_app(state, AppType::OpenCode)
        .expect("OMO presets are not opencode.json providers");

    let live = opencode_config::get_providers().unwrap();
    assert!(live.contains_key("z-good"), "{live:?}");
    assert!(!live.contains_key("omo-imported"), "{live:?}");
    assert!(!live.contains_key("omo-slim-added"), "{live:?}");
}

// 以下两条迁自上游 eaa1fffa（补切换副作用的用例）。

#[test]
#[serial]
fn switching_an_omo_provider_makes_it_the_current_one_of_its_variant() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    for id in ["omo-a", "omo-b"] {
        ProviderService::add(
            state,
            AppType::OpenCode,
            opencode_omo_provider(id, "omo"),
            false,
        )
        .unwrap();
    }
    let is_current = |id: &str| {
        state
            .db
            .is_omo_provider_current(&AppType::OpenCode, id, "omo")
            .unwrap()
    };

    ProviderService::switch(state, AppType::OpenCode, "omo-a").unwrap();
    assert!(is_current("omo-a"));

    ProviderService::switch(state, AppType::OpenCode, "omo-b").unwrap();
    assert!(is_current("omo-b"));
    assert!(!is_current("omo-a"));
}

/// Hermes 是累加式应用：切换不覆盖 live，而是把顶层 `model:` 指向这家和它声明的第一个
/// 模型，否则 Hermes 仍按原来的 `model.provider` 发请求。
#[test]
#[serial]
fn switching_hermes_points_the_model_section_at_the_new_provider() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    let mut provider = Provider::with_id(
        "hermes-b".to_string(),
        "Provider hermes-b".to_string(),
        json!({
            "name": "Provider hermes-b",
            "api": "openai-chat",
            "base_url": "https://api.example.com/v1",
            "api_key": "test-key",
            "models": [{ "id": "model-b" }]
        }),
        None,
    );
    provider.category = Some("custom".to_string());
    ProviderService::add(state, AppType::Hermes, provider, true).unwrap();

    ProviderService::switch(state, AppType::Hermes, "hermes-b").unwrap();

    let model = crate::hermes_config::get_model_config()
        .unwrap()
        .expect("model section written");
    assert_eq!(model.provider.as_deref(), Some("hermes-b"));
    assert_eq!(model.default.as_deref(), Some("model-b"));
}
