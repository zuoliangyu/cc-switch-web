//! Grok runtime integration, always isolated in a temporary home.
use super::claude_editor::{ConflictPolicy, EditorSave};
use super::ProviderService;
use crate::app_config::AppType;
use crate::database::Database;
use crate::provider::{Provider, ProviderMeta};
use crate::settings::{get_settings, update_settings, AppSettings};
use crate::store::AppState;
use serde_json::{json, Value};
use serial_test::serial;
use std::{ffi::OsString, sync::Arc};

struct Fixture {
    state: AppState,
    previous_home: Option<OsString>,
    previous_settings: AppSettings,
    _dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let previous_home = std::env::var_os("CC_SWITCH_TEST_HOME");
        std::env::set_var("CC_SWITCH_TEST_HOME", dir.path());
        let previous_settings = get_settings();
        update_settings(AppSettings::default()).unwrap();
        Self {
            state: AppState::new(Arc::new(Database::memory().unwrap())),
            previous_home,
            previous_settings,
            _dir: dir,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        crate::mode::operation::failpoint::crash_at(None);
        // 在临时 HOME 内恢复缓存，避免恢复 settings 时写入真实目录。
        update_settings(self.previous_settings.clone()).unwrap();
        match &self.previous_home {
            Some(home) => std::env::set_var("CC_SWITCH_TEST_HOME", home),
            None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
        }
    }
}

fn provider(id: &str, settings: Value) -> Provider {
    let mut provider = Provider::with_id(id.into(), id.into(), settings, None);
    provider.meta = Some(ProviderMeta {
        common_config_enabled: Some(true),
        ..Default::default()
    });
    provider
}

fn row(id: &str) -> Provider {
    provider(
        id,
        json!({"config":format!("[models]\ndefault = \"{id}\"\n[model.{id}]\nmodel = \"grok-4.5\"\nbase_url = \"https://{id}.example/v1\"\nname = \"{id}\"\napi_key = \"{id}-key\"\napi_backend = \"responses\"\ncontext_window = 500000\n")}),
    )
}
fn live_text() -> String {
    std::fs::read_to_string(crate::grok_config::get_grok_config_path()).unwrap()
}
fn seed(text: &str) {
    let path = crate::grok_config::get_grok_config_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
#[serial]
fn written_table_is_removed_even_after_cli_default_changes_and_other_tables_survive() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    let globals = "# user settings\n[ui]\ntheme = 'dark' # keep\n[model.mine]\nmodel = 'mine'\n[mcp_servers.local]\ncommand = 'local'\n";
    seed(globals);
    for id in ["a", "b"] {
        state
            .db
            .save_provider(&AppType::GrokBuild, &row(id))
            .unwrap();
    }
    ProviderService::switch(state, AppType::GrokBuild, "a").unwrap();
    seed(&live_text().replace("default = \"a\"", "default = \"builtin\""));
    ProviderService::switch(state, AppType::GrokBuild, "b").unwrap();
    assert!(!live_text().contains("[model.a]"));
    assert!(!live_text().contains("a-key"));
    assert!(live_text().contains("[model.b]"));
    assert!(live_text().contains("theme = 'dark' # keep"));
    assert!(live_text().contains("[model.mine]"));
    let mut official = provider("official", json!({"config":""}));
    official.category = Some("official".into());
    state
        .db
        .save_provider(&AppType::GrokBuild, &official)
        .unwrap();
    ProviderService::switch(state, AppType::GrokBuild, "official").unwrap();
    assert!(!live_text().contains("b-key"));
    assert!(live_text().contains("[model.mine]"));
    assert!(live_text().contains("[mcp_servers.local]"));
}

#[test]
#[serial]
fn interrupted_write_recovers_pointer_and_table_record() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    seed("# keep\n");
    crate::mode::operation::failpoint::crash_at(Some("published:0"));
    assert!(ProviderService::add(state, AppType::GrokBuild, row("a"), true).is_err());
    crate::mode::operation::failpoint::crash_at(None);
    assert_eq!(
        ProviderService::current(state, AppType::GrokBuild).unwrap(),
        "a"
    );
    assert_eq!(
        super::grok_direct::retired_tables(&crate::live::engine::DeviceStore::for_device(), None)
            .unwrap(),
        vec!["a"]
    );
    seed("[broken");
    let before_row = state
        .db
        .get_provider_by_id("a", &AppType::GrokBuild)
        .unwrap()
        .unwrap();
    let mut updated = before_row.clone();
    updated.name = "new-name".into();
    assert!(ProviderService::update(state, AppType::GrokBuild, None, updated).is_err());
    assert_eq!(
        state
            .db
            .get_provider_by_id("a", &AppType::GrokBuild)
            .unwrap()
            .unwrap()
            .name,
        before_row.name
    );
    assert_eq!(live_text(), "[broken");
}

#[test]
#[serial]
fn new_editor_baseline_does_not_claim_a_users_unselected_model_table() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    seed("[model.mine]\nmodel = 'user-model'\n[ui]\ntheme = 'dark'\n");
    let base = ProviderService::grok_editor_view(state, &json!({"config":""}), Some("official"))
        .unwrap()
        .settings;
    let mut edited = row("a");
    edited.settings_config["config"] = json!(format!(
        "{}\n{}",
        base["config"]
            .as_str()
            .unwrap()
            .replace("user-model", "user-edit"),
        edited.settings_config["config"].as_str().unwrap()
    ));
    ProviderService::save_grok(
        state,
        edited,
        Some(EditorSave {
            base,
            on_conflict: ConflictPolicy::Refuse,
        }),
        true,
    )
    .unwrap();
    assert!(live_text().contains("user-edit"));
    let stored = state
        .db
        .get_provider_by_id("a", &AppType::GrokBuild)
        .unwrap()
        .unwrap();
    assert!(!stored.settings_config["config"]
        .as_str()
        .unwrap()
        .contains("model.mine"));
}

// 上游 77592e14 的 4 条 Grok 官方卡绑号集成用例（`tests/integration/provider_service.rs`），
// 改写为 lib 内用例：临时 HOME 换成本文件的 `Fixture`，编辑器入口用 Web 的
// `grok_editor_view` / `save_grok`。

fn grok_official(id: &str, account: Option<&str>) -> Provider {
    let mut provider = Provider::with_id(
        id.to_string(),
        "Grok Official".to_string(),
        json!({ "config": "" }),
        None,
    );
    provider.category = Some("official".to_string());
    if let Some(account) = account {
        provider.meta = Some(
            serde_json::from_value(json!({
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "xai_oauth",
                    "accountId": account
                }
            }))
            .expect("meta"),
        );
    }
    provider
}

/// 写一份 Grok CLI 登录的是 `user` 的 `auth.json`，返回路径和内容
fn write_grok_auth(user: &str) -> (std::path::PathBuf, Vec<u8>) {
    let auth_path = crate::grok_auth::auth_path();
    std::fs::create_dir_all(auth_path.parent().unwrap()).unwrap();
    let auth = serde_json::to_vec_pretty(&json!({
        (crate::grok_auth::oidc_scope()): { "user_id": user, "key": "at", "refresh_token": "rt" }
    }))
    .unwrap();
    std::fs::write(&auth_path, &auth).unwrap();
    (auth_path, auth)
}

/// 写登录暂存，返回路径
fn write_grok_stash(stash: Value) -> std::path::PathBuf {
    let stash_path = crate::grok_auth::stash_path();
    std::fs::create_dir_all(stash_path.parent().unwrap()).unwrap();
    std::fs::write(&stash_path, serde_json::to_vec(&stash).unwrap()).unwrap();
    stash_path
}

/// 上游 0f72ad485（#7724）：用户手写的 config.toml（这台设备没有 CC Switch 的写入记录，指针就在
/// 官方卡上）切到官方不得清空文件，只拿走 `models.default`，用户的表和其余内容原样保留。
#[test]
#[serial]
fn grok_switch_to_official_keeps_user_content_without_a_write_record() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    seed("# mine\n[ui]\ntheme = \"dark\"\n\n[models]\ndefault = \"mine\"\nweb_search = \"grok-4.6\"\n\n[model.mine]\nmodel = \"m\"\nname = \"Mine\"\n\n[mcp_servers.fs]\ncommand = \"fs\"\n");
    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &grok_official("grokbuild-official", None),
        )
        .expect("save");

    ProviderService::switch(state, AppType::GrokBuild, "grokbuild-official").expect("official");

    let text = live_text();
    assert!(
        text.starts_with("# mine\n[ui]\ntheme = \"dark\"\n"),
        "user content before the model tables must survive: {text}"
    );
    let doc: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(doc["model"]["mine"]["model"].as_str(), Some("m"), "{text}");
    assert_eq!(
        doc["models"]["web_search"].as_str(),
        Some("grok-4.6"),
        "{text}"
    );
    assert!(doc["models"].get("default").is_none(), "{text}");
    assert!(text.contains("[mcp_servers.fs]"), "{text}");
}

/// 上游 0f72ad485（#7724）：live 已经是官方态时，切到官方对文件零改动。
#[test]
#[serial]
fn grok_switch_to_official_leaves_an_already_official_live_untouched() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    let user_live = "# mine\n[ui]\ntheme = \"dark\"\n\n[mcp_servers.fs]\ncommand = \"fs\"\n";
    seed(user_live);
    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &grok_official("grokbuild-official", None),
        )
        .expect("save");

    ProviderService::switch(state, AppType::GrokBuild, "grokbuild-official").expect("official");

    assert_eq!(live_text(), user_live);
}

/// 官方卡编辑器的后端契约（上游 0f72ad485）：显示的是「切到官方之后」的 live 投影，不带
/// `models.default`；改的全局设置写进 live，行仍是空快照。
#[test]
#[serial]
fn grok_official_editor_shows_live_without_the_default_and_saves_globals() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    seed("# mine\n[ui]\ntheme = \"dark\"\n\n[models]\ndefault = \"mine\"\n\n[model.mine]\nmodel = \"m\"\nname = \"Mine\"\n");
    let official = grok_official("grokbuild-official", None);
    state
        .db
        .save_provider(&AppType::GrokBuild, &official)
        .expect("save");

    let base =
        ProviderService::grok_editor_view(state, &official.settings_config, Some("official"))
            .expect("editor view")
            .settings;
    let shown = base["config"].as_str().expect("config text").to_string();
    assert!(
        shown.starts_with("# mine\n[ui]\ntheme = \"dark\"\n"),
        "{shown}"
    );
    assert!(shown.contains("[model.mine]"), "{shown}");
    assert!(!shown.contains("default"), "{shown}");

    let mut edited = official.clone();
    edited.settings_config["config"] =
        json!(shown.replace("theme = \"dark\"", "theme = \"light\""));
    ProviderService::save_grok(
        state,
        edited,
        Some(EditorSave {
            base,
            on_conflict: ConflictPolicy::Refuse,
        }),
        false,
    )
    .expect("save official card");
    assert!(live_text().contains("theme = \"light\""), "{}", live_text());
    assert!(live_text().contains("[model.mine]"), "{}", live_text());
    let stored = state
        .db
        .get_provider_by_id("grokbuild-official", &AppType::GrokBuild)
        .unwrap()
        .unwrap();
    assert_eq!(stored.settings_config, json!({ "config": "" }));
}

/// 切回「跟随 Grok CLI 登录」时，CLI 已经是原来的号：只删登录暂存，不动 auth.json。
#[test]
#[serial]
fn grok_follow_cli_card_drops_the_stash_when_cli_is_already_back() {
    let fixture = Fixture::new();
    let state = &fixture.state;

    let (auth_path, auth) = write_grok_auth("native-user");
    let stash_path =
        write_grok_stash(json!({"version": 1, "user_id": "native-user", "file_existed": true}));

    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &grok_official("grokbuild-official", None),
        )
        .expect("save");
    ProviderService::switch(state, AppType::GrokBuild, "grokbuild-official").expect("switch");

    assert!(!stash_path.exists(), "stash should be consumed");
    assert_eq!(std::fs::read(&auth_path).unwrap(), auth);
}

/// 绑了账号的卡，Grok CLI 登录的已经是这个号：不写 auth.json，也不建暂存。
#[test]
#[serial]
fn grok_bound_card_leaves_auth_alone_when_cli_already_uses_the_account() {
    let fixture = Fixture::new();
    let state = &fixture.state;

    let (auth_path, auth) = write_grok_auth("user-a");

    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &grok_official("grok-a", Some("user-a")),
        )
        .expect("save");
    ProviderService::switch(state, AppType::GrokBuild, "grok-a").expect("switch");

    assert_eq!(std::fs::read(&auth_path).unwrap(), auth);
    assert!(!crate::grok_auth::stash_path().exists());
}

/// 第三方卡和没有暂存的「跟随 Grok CLI 登录」卡都不碰 auth.json。
#[test]
#[serial]
fn grok_unbound_and_third_party_cards_do_not_touch_auth() {
    let fixture = Fixture::new();
    let state = &fixture.state;

    let (auth_path, auth) = write_grok_auth("someone");

    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &grok_official("grokbuild-official", None),
        )
        .expect("save official");
    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &Provider::with_id(
                "grok-relay".to_string(),
                "Relay".to_string(),
                json!({ "config": "[models]\ndefault = \"grok-4.5\"\n\n[model.\"grok-4.5\"]\nmodel = \"grok-4.5\"\nbase_url = \"https://relay.example/v1\"\nname = \"Relay\"\napi_key = \"xai-relay\"\napi_backend = \"responses\"\ncontext_window = 500000\n" }),
                None,
            ),
        )
        .expect("save relay");

    ProviderService::switch(state, AppType::GrokBuild, "grok-relay").expect("relay");
    assert_eq!(std::fs::read(&auth_path).unwrap(), auth);
    ProviderService::switch(state, AppType::GrokBuild, "grokbuild-official").expect("official");
    assert_eq!(std::fs::read(&auth_path).unwrap(), auth);
}

/// 绑了 xAI 账号的 Grok 官方卡不能在编辑器里解绑：报错，Grok CLI 的登录和暂存都不动。
/// 切回本机登录卡时才按暂存还原（原来没登录，就删掉托管账号那一条，其余键不动）。
#[test]
#[serial]
fn grok_editor_refuses_unbinding_and_the_native_card_restores_cli_login() {
    let fixture = Fixture::new();
    let state = &fixture.state;

    // 托管账号 user-a 的登录（没有 refresh token，不用联网收进授权中心）
    let (auth_path, _) = write_grok_auth("user-a");
    std::fs::write(
        &auth_path,
        serde_json::to_vec_pretty(&json!({
            "other": { "keep": true },
            (crate::grok_auth::oidc_scope()): { "user_id": "user-a", "key": "at" }
        }))
        .unwrap(),
    )
    .unwrap();
    let stash_path = write_grok_stash(json!({"version": 1, "user_id": null, "file_existed": true}));

    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &grok_official("grok-a", Some("user-a")),
        )
        .expect("save");
    ProviderService::switch(state, AppType::GrokBuild, "grok-a").expect("switch");
    assert!(stash_path.exists(), "the bound card keeps the stash");

    let row = state
        .db
        .get_provider_by_id("grok-a", &AppType::GrokBuild)
        .expect("read provider")
        .expect("provider exists");
    let view = ProviderService::grok_editor_view(state, &row.settings_config, Some("official"))
        .expect("editor view");
    let mut provider = row.clone();
    provider.meta = None;
    provider.settings_config = view.settings.clone();
    let auth_before = std::fs::read(&auth_path).unwrap();
    ProviderService::save_grok(
        state,
        provider,
        Some(EditorSave {
            base: view.settings,
            on_conflict: ConflictPolicy::Refuse,
        }),
        false,
    )
    .expect_err("a bound card cannot be unbound");
    assert_eq!(std::fs::read(&auth_path).unwrap(), auth_before);
    assert!(stash_path.exists());

    state
        .db
        .save_provider(
            &AppType::GrokBuild,
            &grok_official("grokbuild-official", None),
        )
        .expect("save native card");
    ProviderService::switch(state, AppType::GrokBuild, "grokbuild-official").expect("native");
    let auth: Value = serde_json::from_slice(&std::fs::read(&auth_path).unwrap()).unwrap();
    assert_eq!(auth, json!({ "other": { "keep": true } }));
    assert!(!stash_path.exists(), "stash should be consumed");
}
