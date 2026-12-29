//! Codex runtime integration, always isolated in a temporary home.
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

/// CC Switch 建的第三方卡（预设、表单都写成 custom）。
fn row(id: &str) -> Provider {
    provider(
        id,
        json!({"auth":{"OPENAI_API_KEY":format!("{id}-key")},"config":format!("model = '{id}'\nmodel_provider = 'custom'\n[model_providers.custom]\nbase_url = 'https://{id}.example/v1'\nwire_api = 'responses'\n")}),
    )
}

/// 用户自己写的卡：选路用自己起的 id `mine`。
const MINE: &str = "model_provider = \"mine\"\nmodel = \"gpt-mine\"\n\n[model_providers.mine]\nname = \"Mine\"\nbase_url = \"https://mine.example/v1\"\nwire_api = \"responses\"\nexperimental_bearer_token = \"sk-mine\"\nstream_max_retries = 7\n";

fn mine_row() -> Provider {
    Provider::with_id(
        "default".into(),
        "default".into(),
        json!({ "auth": {}, "config": MINE }),
        None,
    )
}

fn live_doc() -> toml::Table {
    toml::from_str(&live_text()).unwrap()
}
fn seed(text: &str) {
    let path = crate::codex_config::get_codex_config_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}
fn live_text() -> String {
    std::fs::read_to_string(crate::codex_config::get_codex_config_path()).unwrap()
}

#[test]
#[serial]
fn add_editor_keeps_live_exclusive_fields_changed_after_opening() {
    let f = Fixture::new();
    seed("model_context_window = 12345\napproval_policy = 'on-request'\n");
    f.state
        .db
        .save_provider(&AppType::Codex, &row("a"))
        .unwrap();
    ProviderService::switch(&f.state, AppType::Codex, "a").unwrap();
    let base = ProviderService::codex_editor_view(
        &f.state,
        &json!({"auth":{},"config":""}),
        Some("official"),
    )
    .unwrap()
    .settings;
    let mut added = row("b");
    added.settings_config["config"] = json!(format!(
        "model_context_window = 12345\n{}",
        added.settings_config["config"].as_str().unwrap()
    ));
    seed(&live_text().replace("12345", "54321"));
    ProviderService::save_codex(
        &f.state,
        added,
        Some(EditorSave {
            base,
            on_conflict: ConflictPolicy::Refuse,
        }),
        true,
    )
    .unwrap();
    let saved = f
        .state
        .db
        .get_provider_by_id("b", &AppType::Codex)
        .unwrap()
        .unwrap();
    assert!(!saved.settings_config["config"]
        .as_str()
        .unwrap()
        .contains("model_context_window"));
    assert!(live_text().contains("54321"));
    ProviderService::switch(&f.state, AppType::Codex, "b").unwrap();
    assert!(live_text().contains("54321"));
}

#[test]
#[serial]
fn keyless_editor_drafts_save_but_cannot_replace_live_credentials() {
    let f = Fixture::new();
    seed("approval_policy = 'on-request'\n");
    let draft = provider(
        "draft",
        json!({"auth":{"OPENAI_API_KEY":""},"config":
        "model_provider = 'custom'\n[model_providers.custom]\nbase_url = 'https://example.invalid/v1'\nrequires_openai_auth = true\n"}),
    );
    let view = ProviderService::codex_editor_view(&f.state, &draft.settings_config, None).unwrap();
    assert_eq!(view.settings["auth"]["OPENAI_API_KEY"], "");
    let before = live_text();
    assert!(ProviderService::save_codex(&f.state, draft.clone(), None, true).is_err());
    assert!(f
        .state
        .db
        .get_provider_by_id("draft", &AppType::Codex)
        .unwrap()
        .is_none());
    assert_eq!(live_text(), before);
    f.state
        .db
        .save_provider(&AppType::Codex, &row("a"))
        .unwrap();
    ProviderService::switch(&f.state, AppType::Codex, "a").unwrap();
    ProviderService::save_codex(&f.state, draft.clone(), None, true).unwrap();
    let before = live_text();
    assert!(ProviderService::switch(&f.state, AppType::Codex, "draft").is_err());
    let mut current = draft;
    current.id = "a".into();
    assert!(ProviderService::save_codex(&f.state, current, None, false).is_err());
    assert_eq!(live_text(), before);
    assert_eq!(
        f.state
            .db
            .get_provider_by_id("a", &AppType::Codex)
            .unwrap()
            .unwrap()
            .settings_config,
        row("a").settings_config
    );
}
#[test]
#[serial]
fn switches_keep_global_comments_and_user_tables_without_backfill() {
    let f = Fixture::new();
    let state = &f.state;
    seed("# user\napproval_policy = 'on-request' # keep\n[mcp_servers.local]\ncommand = 'local'\n[model_providers.mine]\nbase_url = 'https://mine.example'\n");
    for id in ["a", "b"] {
        state.db.save_provider(&AppType::Codex, &row(id)).unwrap();
    }
    ProviderService::switch(state, AppType::Codex, "a").unwrap();
    ProviderService::switch(state, AppType::Codex, "b").unwrap();
    let text = live_text();
    assert!(text.contains("approval_policy = 'on-request' # keep"));
    assert!(text.contains("[model_providers.mine]"));
    assert!(text.contains("[mcp_servers.local]"));
    assert!(text.contains("b-key"));
    assert!(!text.contains("a-key"));
    assert_eq!(
        state
            .db
            .get_provider_by_id("a", &AppType::Codex)
            .unwrap()
            .unwrap()
            .settings_config,
        row("a").settings_config
    );
}

/// 用户自己起的 id 和它的表切换时原样保留；只清 CC Switch 能认出是自己写的表；切回用户的
/// id 时 custom 表改成休眠形态，不留上一家的真实 Key（上游 3a6a0ab6d）。
#[test]
#[serial]
fn codex_switch_keeps_tables_cc_switch_cannot_prove_it_wrote() {
    let f = Fixture::new();
    let state = &f.state;
    seed(&format!(
        "{MINE}\n[model_providers.cc-switch]\nname = \"Custom\"\nbase_url = \"https://legacy.example/v1\"\nexperimental_bearer_token = \"sk-legacy\"\n\n[model_providers.deepseek]\nname = \"deepseek\"\nbase_url = \"http://127.0.0.1:15721/v1\"\nexperimental_bearer_token = \"PROXY_MANAGED\"\n\n[model_providers.ollama_local]\nname = \"Ollama\"\nbase_url = \"http://localhost:11434/v1\"\n"
    ));
    let legacy = provider(
        "legacy",
        json!({
            "auth": { "OPENAI_API_KEY": "sk-legacy" },
            "config": "model = \"gpt-legacy\"\nopenai_base_url = \"https://legacy.example/v1\"\n",
        }),
    );
    for card in [mine_row(), row("b"), legacy] {
        state.db.save_provider(&AppType::Codex, &card).unwrap();
    }

    ProviderService::switch(state, AppType::Codex, "default").unwrap();
    let doc = live_doc();
    assert_eq!(doc["model_provider"].as_str(), Some("mine"));
    assert_eq!(
        doc["model_providers"]["mine"]["base_url"].as_str(),
        Some("https://mine.example/v1")
    );
    assert!(doc["model_providers"].get("custom").is_none());

    ProviderService::switch(state, AppType::Codex, "b").unwrap();
    let text = live_text();
    let doc = live_doc();
    assert_eq!(doc["model_provider"].as_str(), Some("custom"));
    let providers = doc["model_providers"].as_table().unwrap();
    assert_eq!(
        providers["mine"]["base_url"].as_str(),
        Some("https://mine.example/v1"),
        "sessions recorded under the user's id still resume: {text}"
    );
    assert_eq!(
        providers["mine"]["stream_max_retries"].as_integer(),
        Some(7)
    );
    assert!(!providers.contains_key("cc-switch"), "{text}");
    assert!(!providers.contains_key("deepseek"), "{text}");
    assert!(providers.contains_key("ollama_local"), "{text}");

    ProviderService::switch(state, AppType::Codex, "default").unwrap();
    let text = live_text();
    let doc = live_doc();
    assert_eq!(doc["model_provider"].as_str(), Some("mine"));
    assert_eq!(
        doc["model_providers"]["custom"]["experimental_bearer_token"].as_str(),
        Some("PROXY_MANAGED")
    );
    assert!(!text.contains("b-key"), "{text}");
}

/// 服务每次启动都跑的归桶迁移：用户自己的 id（live、供应商行、会话）一个字节都不动，
/// 旧版预设的 id 照旧归到 custom。
#[test]
#[serial]
fn startup_migrations_leave_user_chosen_ids_alone() {
    let f = Fixture::new();
    let state = &f.state;
    seed(MINE);
    let legacy = provider(
        "legacy",
        json!({"auth":{"OPENAI_API_KEY":"k"},"config":"model_provider = \"aihubmix\"\n[model_providers.aihubmix]\nbase_url = \"https://aihubmix.example/v1\"\n"}),
    );
    for card in [mine_row(), legacy] {
        state.db.save_provider(&AppType::Codex, &card).unwrap();
    }
    let sessions = crate::codex_config::get_codex_config_dir().join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let session = |id: &str| {
        format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"s-{id}\",\"model_provider\":\"{id}\"}}}}\n")
    };
    for id in ["mine", "aihubmix"] {
        std::fs::write(sessions.join(format!("{id}.jsonl")), session(id)).unwrap();
    }

    // 每次启动都跑一遍。
    for _ in 0..2 {
        crate::codex_history_migration::maybe_migrate_codex_third_party_history_provider_bucket()
            .unwrap();
        crate::codex_history_migration::maybe_migrate_codex_provider_template_bucket(&state.db)
            .unwrap();
    }

    assert_eq!(live_text(), MINE);
    assert_eq!(
        std::fs::read_to_string(sessions.join("mine.jsonl")).unwrap(),
        session("mine")
    );
    assert!(std::fs::read_to_string(sessions.join("aihubmix.jsonl"))
        .unwrap()
        .contains("\"model_provider\":\"custom\""));
    let config_of = |id: &str| {
        state
            .db
            .get_provider_by_id(id, &AppType::Codex)
            .unwrap()
            .unwrap()
            .settings_config["config"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(config_of("default"), MINE);
    assert!(config_of("legacy").contains("model_provider = \"custom\""));
}

/// 项目配置来回切换：用户自己的 id 原样写回，另一边的 CC Switch 卡仍是 custom。
#[tokio::test]
#[serial]
async fn project_profiles_restore_user_chosen_ids() {
    use crate::services::profile::{ProfileScope, ProfileService};
    let f = Fixture::new();
    let state = &f.state;
    seed(MINE);
    for card in [mine_row(), row("b")] {
        state.db.save_provider(&AppType::Codex, &card).unwrap();
    }
    ProviderService::switch(state, AppType::Codex, "default").unwrap();
    let mine = ProfileService::create(state, "mine", ProfileScope::Codex).unwrap();
    ProviderService::switch(state, AppType::Codex, "b").unwrap();
    let other = ProfileService::create(state, "other", ProfileScope::Codex).unwrap();

    ProfileService::apply(state, &mine.id, ProfileScope::Codex)
        .await
        .unwrap();
    let doc = live_doc();
    assert_eq!(doc["model_provider"].as_str(), Some("mine"));
    assert_eq!(
        doc["model_providers"]["mine"]["base_url"].as_str(),
        Some("https://mine.example/v1")
    );
    assert!(!live_text().contains("b-key"), "{}", live_text());

    ProfileService::apply(state, &other.id, ProfileScope::Codex)
        .await
        .unwrap();
    let doc = live_doc();
    assert_eq!(doc["model_provider"].as_str(), Some("custom"));
    assert!(doc["model_providers"].get("mine").is_some());
}

/// 编辑器显示和存回的都是用户自己的 id，直接保存不改名；当前这张卡改了地址，live 跟着改。
#[test]
#[serial]
fn editor_keeps_a_user_chosen_id_in_the_row_and_live() {
    let f = Fixture::new();
    let state = &f.state;
    seed("approval_policy = \"never\"\n");
    let mut card = mine_row();
    card.settings_config = json!({
        "auth": { "OPENAI_API_KEY": "sk-mine" },
        "config": MINE.replace("experimental_bearer_token = \"sk-mine\"\n", ""),
    });
    state.db.save_provider(&AppType::Codex, &card).unwrap();
    ProviderService::switch(state, AppType::Codex, "default").unwrap();

    let view = ProviderService::codex_editor_view(state, &card.settings_config, None).unwrap();
    let shown = view.settings["config"].as_str().unwrap();
    assert!(shown.contains("model_provider = \"mine\""), "{shown}");
    assert!(
        !shown.contains("sk-mine"),
        "the key has its own box: {shown}"
    );

    let mut edited = card.clone();
    edited.settings_config = view.settings.clone();
    edited.settings_config["config"] =
        Value::String(shown.replace("https://mine.example/v1", "https://mine-2.example/v1"));
    ProviderService::save_codex(
        state,
        edited,
        Some(EditorSave {
            base: view.settings,
            on_conflict: ConflictPolicy::Refuse,
        }),
        false,
    )
    .unwrap();

    let saved = state
        .db
        .get_provider_by_id("default", &AppType::Codex)
        .unwrap()
        .unwrap();
    let saved: toml::Table =
        toml::from_str(saved.settings_config["config"].as_str().unwrap()).unwrap();
    for doc in [&saved, &live_doc()] {
        assert_eq!(doc["model_provider"].as_str(), Some("mine"));
        assert_eq!(
            doc["model_providers"]["mine"]["base_url"].as_str(),
            Some("https://mine-2.example/v1")
        );
        assert!(doc["model_providers"].get("custom").is_none());
    }
    assert_eq!(live_doc()["approval_policy"].as_str(), Some("never"));
}

#[test]
#[serial]
fn direct_responses_switch_writes_catalog_and_keeps_upstream_url() {
    let f = Fixture::new();
    seed("approval_policy = 'on-request'\n");
    let direct = provider(
        "direct",
        json!({
            "auth": {"OPENAI_API_KEY": "test-key"},
            "config": "model = 'mimo-v2.5-pro'\nmodel_provider = 'direct'\n[model_providers.direct]\nbase_url = 'https://direct.example/v1'\nwire_api = 'responses'\n",
            "modelCatalog": {"models": [{
                "model": "mimo-v2.5-pro",
                "displayName": "MiMo",
                "contextWindow": 262144
            }]}
        }),
    );
    f.state.db.save_provider(&AppType::Codex, &direct).unwrap();
    ProviderService::switch(&f.state, AppType::Codex, "direct").unwrap();

    let config: toml::Value = toml::from_str(&live_text()).unwrap();
    assert_eq!(config["model"].as_str(), Some("mimo-v2.5-pro"));
    assert_eq!(config["approval_policy"].as_str(), Some("on-request"));
    let route = &config["model_providers"][config["model_provider"].as_str().unwrap()];
    assert_eq!(
        route["base_url"].as_str(),
        Some("https://direct.example/v1")
    );
    assert_eq!(route["wire_api"].as_str(), Some("responses"));
    // Codex 按 config.toml 所在目录解析相对引用。
    let catalog_path = crate::codex_config::get_codex_config_path()
        .parent()
        .unwrap()
        .join(config["model_catalog_json"].as_str().unwrap());
    assert!(catalog_path
        .canonicalize()
        .unwrap()
        .starts_with(f._dir.path().canonicalize().unwrap()));
    let catalog: Value = serde_json::from_slice(&std::fs::read(catalog_path).unwrap()).unwrap();
    assert_eq!(catalog["models"][0]["slug"], "mimo-v2.5-pro");
    assert_eq!(catalog["models"][0]["display_name"], "MiMo");
    assert_eq!(catalog["models"][0]["context_window"], 262144);
}

#[test]
#[serial]
fn corrupt_login_stash_refuses_without_changing_files_or_pointer() {
    let f = Fixture::new();
    let state = &f.state;
    seed("model = 'original'\n");
    state.db.save_provider(&AppType::Codex, &row("a")).unwrap();
    let path =
        crate::live::engine::DeviceStore::for_device().file(super::codex_login::STASH_FILENAME);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{broken").unwrap();
    assert!(ProviderService::switch(state, AppType::Codex, "a")
        .unwrap_err()
        .to_string()
        .contains("登录暂存"));
    assert_eq!(live_text(), "model = 'original'\n");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "{broken");
    assert!(state
        .db
        .get_current_provider(&AppType::Codex)
        .unwrap()
        .is_none());
}
#[test]
#[serial]
fn native_login_stashes_and_restores_in_same_operation() {
    let f = Fixture::new();
    let state = &f.state;
    let mut settings = get_settings();
    settings.preserve_codex_official_auth_on_switch = false;
    update_settings(settings).unwrap();
    seed("approval_policy = 'on-request'\n");
    let login = json!({"auth_mode":"chatgpt","tokens":{"id_token":crate::codex_config::test_codex_id_token("native"),"access_token":"native-access","refresh_token":"native-refresh","account_id":"workspace"}});
    crate::config::write_json_file_private(&crate::codex_config::get_codex_auth_path(), &login)
        .unwrap();
    state.db.save_provider(&AppType::Codex, &row("a")).unwrap();
    let mut official = provider("official", json!({"auth":{},"config":""}));
    official.category = Some("official".into());
    state.db.save_provider(&AppType::Codex, &official).unwrap();
    ProviderService::switch(state, AppType::Codex, "a").unwrap();
    assert!(!crate::codex_config::get_codex_auth_path().exists());
    ProviderService::switch(state, AppType::Codex, "official").unwrap();
    assert_eq!(
        crate::config::read_json_file::<Value>(&crate::codex_config::get_codex_auth_path())
            .unwrap(),
        login
    );
}

/// #10195（上游 4c3aab4c）：`codex login --with-api-key` 的登录导入成非官方的 `default` 行。
/// 它的 Key 是用户自己的登录，不是第三方路由写进去的：第一次切到中转时要暂存（保留开关打开时
/// 原地保留），切回官方卡时还回来。
fn seed_api_key_login_and_switch_to_relay(state: &AppState, preserve: bool) {
    let mut settings = get_settings();
    settings.preserve_codex_official_auth_on_switch = preserve;
    update_settings(settings).unwrap();
    seed("model = \"gpt-5.4\"\n");
    crate::config::write_json_file_private(
        &crate::codex_config::get_codex_auth_path(),
        &json!({ "OPENAI_API_KEY": "sk-user-own-login" }),
    )
    .unwrap();

    assert!(ProviderService::import_default_config(state, AppType::Codex).unwrap());
    let imported = state
        .db
        .get_provider_by_id("default", &AppType::Codex)
        .unwrap()
        .expect("default row imported");
    assert_eq!(imported.category.as_deref(), Some("custom"));

    let relay = Provider::with_id(
        "relay".to_string(),
        "Relay".to_string(),
        json!({
            "auth": {"OPENAI_API_KEY": "sk-relay"},
            "config": "model_provider = \"relay\"\nmodel = \"gpt-5.4\"\n\n[model_providers.relay]\nname = \"Relay\"\nbase_url = \"https://relay.example/v1\"\nwire_api = \"responses\"\n"
        }),
        None,
    );
    state.db.save_provider(&AppType::Codex, &relay).unwrap();
    let mut official = provider("official-provider", json!({ "auth": {}, "config": "" }));
    official.category = Some("official".into());
    state.db.save_provider(&AppType::Codex, &official).unwrap();

    ProviderService::switch(state, AppType::Codex, "relay").unwrap();
}

fn live_codex_api_key() -> Option<String> {
    let path = crate::codex_config::get_codex_auth_path();
    if !path.exists() {
        return None;
    }
    let auth: Value = crate::config::read_json_file(&path).unwrap();
    auth.get("OPENAI_API_KEY")
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[test]
#[serial]
fn codex_api_key_login_is_stashed_and_restored() {
    let f = Fixture::new();
    seed_api_key_login_and_switch_to_relay(&f.state, false);
    assert_eq!(
        live_codex_api_key(),
        None,
        "preservation off: no auth.json next to the third-party route"
    );

    ProviderService::switch(&f.state, AppType::Codex, "official-provider").unwrap();
    assert_eq!(
        live_codex_api_key().as_deref(),
        Some("sk-user-own-login"),
        "the stashed API-key login comes back on the official card"
    );
}

#[test]
#[serial]
fn codex_api_key_login_survives_relay_switch_with_preservation() {
    let f = Fixture::new();
    seed_api_key_login_and_switch_to_relay(&f.state, true);
    assert_eq!(
        live_codex_api_key().as_deref(),
        Some("sk-user-own-login"),
        "preservation on: the user's own login stays in place"
    );
}

/// 用顶层 `openai_base_url` 改道内置 provider 的旧行也是第三方路由：旧版把它的 Key 写进了
/// auth.json，那是残留，不是用户的登录。
#[test]
#[serial]
fn switch_codex_official_clears_legacy_reroute_residue() {
    let f = Fixture::new();
    let state = &f.state;
    let mut settings = get_settings();
    settings.preserve_codex_official_auth_on_switch = false;
    update_settings(settings).unwrap();
    let legacy_config = "model = \"gpt-5.4\"\nopenai_base_url = \"https://relay.example/v1\"\n";
    seed(legacy_config);
    crate::config::write_json_file_private(
        &crate::codex_config::get_codex_auth_path(),
        &json!({ "OPENAI_API_KEY": "legacy-key" }),
    )
    .unwrap();
    let legacy = provider(
        "legacy",
        json!({
            "auth": {"OPENAI_API_KEY": "legacy-key"},
            "config": legacy_config
        }),
    );
    state.db.save_provider(&AppType::Codex, &legacy).unwrap();
    state
        .db
        .set_current_provider(&AppType::Codex, "legacy")
        .unwrap();
    let mut official = provider("official-provider", json!({ "auth": {}, "config": "" }));
    official.category = Some("official".into());
    state.db.save_provider(&AppType::Codex, &official).unwrap();

    ProviderService::switch(state, AppType::Codex, "official-provider").unwrap();
    assert_eq!(
        live_codex_api_key(),
        None,
        "the legacy relay key must not be kept as the official login"
    );
}
/// 当前是直连第三方时关掉「非接管切换时保留官方登录」：立即把官方登录暂存走、
/// `requires_openai_auth` 改成 false，不必先切回官方卡再切回来（上游 f6423b5d，#9367）。
#[test]
#[serial]
fn turning_off_login_preservation_reapplies_the_current_third_party_codex_provider() {
    let f = Fixture::new();
    let state = &f.state;
    let mut settings = get_settings();
    settings.preserve_codex_official_auth_on_switch = true;
    update_settings(settings).unwrap();
    seed("model = 'gpt-5.4'\n");
    let login = json!({"auth_mode":"chatgpt","OPENAI_API_KEY":null,"tokens":{"id_token":crate::codex_config::test_codex_id_token("native"),"access_token":"oauth-token","refresh_token":"native-refresh","account_id":"acct-1"}});
    crate::config::write_json_file_private(&crate::codex_config::get_codex_auth_path(), &login)
        .unwrap();
    state
        .db
        .save_provider(&AppType::Codex, &row("third-party"))
        .unwrap();
    ProviderService::switch(state, AppType::Codex, "third-party").unwrap();

    let requires_openai_auth = || {
        let doc: toml::Value = toml::from_str(&live_text()).unwrap();
        doc.get("model_providers")
            .and_then(|v| v.get("custom"))
            .and_then(|v| v.get("requires_openai_auth"))
            .and_then(|v| v.as_bool())
    };
    assert_eq!(requires_openai_auth(), Some(true));
    assert!(crate::codex_config::get_codex_auth_path().exists());

    update_settings(AppSettings::default()).unwrap();
    let reapplied = super::reapply_current_codex_third_party_live(state).unwrap();

    assert!(
        reapplied,
        "the current direct third-party provider is rewritten"
    );
    assert_eq!(requires_openai_auth(), Some(false));
    assert!(
        !crate::codex_config::get_codex_auth_path().exists(),
        "the official login is stashed away instead of staying next to the third-party route"
    );
}
#[test]
#[serial]
fn interrupted_publish_recovers_all_files_and_pointer() {
    let f = Fixture::new();
    let state = &f.state;
    seed("approval_policy = 'on-request'\n");
    state.db.save_provider(&AppType::Codex, &row("a")).unwrap();
    crate::mode::operation::failpoint::crash_at(Some("published:0"));
    assert!(ProviderService::switch(state, AppType::Codex, "a").is_err());
    assert!(crate::mode::operation::has_pending("codex"));
    crate::mode::operation::failpoint::crash_at(None);
    assert_eq!(
        ProviderService::current(state, AppType::Codex).unwrap(),
        "a"
    );
    assert!(live_text().contains("a-key"));
    assert!(!crate::mode::operation::has_pending("codex"));
}
#[test]
#[serial]
fn inactive_editor_global_changes_detect_conflict_and_restore_row() {
    let f = Fixture::new();
    let state = &f.state;
    seed("approval_policy = 'on-request'\n");
    for id in ["a", "b"] {
        state.db.save_provider(&AppType::Codex, &row(id)).unwrap();
    }
    ProviderService::switch(state, AppType::Codex, "a").unwrap();
    let view = ProviderService::codex_editor_view(state, &row("b").settings_config, None).unwrap();
    seed(&live_text().replace("'on-request'", "'never'"));
    let mut edited = row("b");
    edited.settings_config = view.settings.clone();
    edited.settings_config["config"] = Value::String(
        view.settings["config"]
            .as_str()
            .unwrap()
            .replace("'on-request'", "'untrusted'"),
    );
    let error = ProviderService::save_codex(
        state,
        edited.clone(),
        Some(EditorSave {
            base: view.settings.clone(),
            on_conflict: ConflictPolicy::Refuse,
        }),
        false,
    )
    .unwrap_err();
    assert!(error.to_string().contains("LIVE_EDIT_CONFLICT"));
    assert_eq!(
        state
            .db
            .get_provider_by_id("b", &AppType::Codex)
            .unwrap()
            .unwrap()
            .settings_config,
        row("b").settings_config
    );
    ProviderService::save_codex(
        state,
        edited,
        Some(EditorSave {
            base: view.settings,
            on_conflict: ConflictPolicy::KeepMine,
        }),
        false,
    )
    .unwrap();
    assert!(live_text().contains("untrusted"));
    assert!(live_text().contains("a-key"));
    assert!(!live_text().contains("b-key"));
}

#[test]
#[serial]
fn takeover_preserves_inline_route_and_live_globals() {
    let f = Fixture::new();
    seed("approval_policy = 'on-request'\n");
    super::codex_direct::apply_takeover_settings(&f.state.db, &json!({"config":"model_provider = 'custom'\nmodel_providers = { custom = { base_url = 'http://127.0.0.1:15721/v1', experimental_bearer_token = 'PROXY_MANAGED', wire_api = 'responses', requires_openai_auth = false } }\n"})).unwrap();
    let doc: toml::Value = toml::from_str(&live_text()).unwrap();
    assert_eq!(
        doc["model_providers"]["custom"]["experimental_bearer_token"].as_str(),
        Some("PROXY_MANAGED")
    );
    assert_eq!(doc["approval_policy"].as_str(), Some("on-request"));
}
#[test]
#[serial]
fn editing_auth_store_uses_the_new_store_mode_for_login_stamp() {
    let f = Fixture::new();
    let state = &f.state;
    let mut settings = get_settings();
    settings.preserve_codex_official_auth_on_switch = true;
    update_settings(settings).unwrap();
    seed("cli_auth_credentials_store = 'file'\n");
    crate::config::write_json_file_private(
        &crate::codex_config::get_codex_auth_path(),
        &json!({"auth_mode":"chatgpt","tokens":{"refresh_token":"native"}}),
    )
    .unwrap();
    ProviderService::add(state, AppType::Codex, row("a"), true).unwrap();
    let view = ProviderService::codex_editor_view(state, &row("a").settings_config, None).unwrap();
    let mut edited = row("a");
    edited.settings_config = view.settings.clone();
    edited.settings_config["config"] = Value::String(
        view.settings["config"]
            .as_str()
            .unwrap()
            .replace("'file'", "'ephemeral'"),
    );
    ProviderService::save_codex(
        state,
        edited,
        Some(EditorSave {
            base: view.settings,
            on_conflict: ConflictPolicy::Refuse,
        }),
        false,
    )
    .unwrap();
    let doc: toml::Value = toml::from_str(&live_text()).unwrap();
    assert_eq!(
        doc["model_providers"]["custom"]["requires_openai_auth"].as_bool(),
        Some(false)
    );
    assert!(crate::codex_config::get_codex_auth_path().exists());
}

/// Codex 官方卡的编辑器：auth.json 框显示盘上真实的登录（Codex 轮换过 token，行里旧版
/// 回填的快照早就对不上了）；不改直接保存，行里原来的 auth 不变、盘上的登录也不动（上游 2c2d6c43）。
#[test]
#[serial]
fn codex_editor_official_auth_shows_disk_login_and_keeps_row_auth() {
    let f = Fixture::new();
    let login = |access: &str| {
        json!({
            "auth_mode": "chatgpt",
            "OPENAI_API_KEY": null,
            "tokens": {
                "access_token": access,
                "refresh_token": format!("{access}-refresh"),
                "account_id": "acct-official"
            }
        })
    };
    seed("");
    let auth_path = crate::codex_config::get_codex_auth_path();
    std::fs::write(&auth_path, login("fresh").to_string()).unwrap();

    for (id, stored_auth) in [("codex-official", login("stale")), ("follow", json!({}))] {
        let mut official = Provider::with_id(
            id.into(),
            id.into(),
            json!({ "auth": stored_auth.clone(), "config": "" }),
            None,
        );
        official.category = Some("official".into());
        f.state
            .db
            .save_provider(&AppType::Codex, &official)
            .unwrap();

        let view = ProviderService::codex_editor_view(
            &f.state,
            &official.settings_config,
            Some("official"),
        )
        .unwrap();
        assert_eq!(
            view.settings.pointer("/auth/tokens/access_token"),
            Some(&json!("fresh")),
            "{id}: the auth.json box shows the login on disk, not the row snapshot"
        );

        let mut edited = official.clone();
        edited.settings_config = view.settings.clone();
        ProviderService::save_codex(
            &f.state,
            edited,
            Some(EditorSave {
                base: view.settings.clone(),
                on_conflict: ConflictPolicy::Refuse,
            }),
            false,
        )
        .unwrap();

        let saved = f
            .state
            .db
            .get_provider_by_id(id, &AppType::Codex)
            .unwrap()
            .unwrap();
        assert_eq!(
            saved.settings_config.get("auth"),
            Some(&stored_auth),
            "{id}: an untouched auth box must not capture the disk login into the row"
        );
        let on_disk: Value =
            serde_json::from_str(&std::fs::read_to_string(&auth_path).unwrap()).unwrap();
        assert_eq!(
            on_disk,
            login("fresh"),
            "{id}: saving leaves auth.json alone"
        );
    }
}
