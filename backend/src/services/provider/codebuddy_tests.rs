//! 上游 tests/integration/codebuddy_commands.rs 的 CodeBuddy 用例（e6fd4acc），改为 Web 的单元测试：
//! 用临时目录隔离 HOME 与 `CODEBUDDY_CONFIG_DIR`（CodeBuddy 的数据目录）。
use super::ProviderService;
use crate::app_config::{AppType, McpApps, McpServer};
use crate::database::Database;
use crate::prompt::Prompt;
use crate::provider::Provider;
use crate::services::{mcp::McpService, prompt::PromptService};
use crate::store::AppState;
use serde_json::{json, Value};
use serial_test::serial;
use std::{ffi::OsString, fs, path::PathBuf, sync::Arc};

/// Points CodeBuddy at a private directory through `CODEBUDDY_CONFIG_DIR`.
struct CodebuddyHome {
    directory: tempfile::TempDir,
    previous_env: Vec<(&'static str, Option<OsString>)>,
    state: AppState,
}

impl CodebuddyHome {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let previous_env = ["CC_SWITCH_TEST_HOME", "CODEBUDDY_CONFIG_DIR"]
            .into_iter()
            .map(|key| (key, std::env::var_os(key)))
            .collect();
        std::env::set_var("CC_SWITCH_TEST_HOME", directory.path().join("home"));
        let data = directory.path().join("codebuddy");
        fs::create_dir_all(&data).unwrap();
        std::env::set_var("CODEBUDDY_CONFIG_DIR", &data);
        Self {
            directory,
            previous_env,
            state: AppState::new(Arc::new(Database::memory().unwrap())),
        }
    }

    fn dir(&self) -> PathBuf {
        self.directory.path().join("codebuddy")
    }

    fn models(&self) -> PathBuf {
        self.dir().join("models.json")
    }

    fn read_models(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.models()).unwrap()).unwrap()
    }

    fn ids(&self) -> Vec<String> {
        self.read_models()["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|model| model["id"].as_str().unwrap().to_string())
            .collect()
    }
}

impl Drop for CodebuddyHome {
    fn drop(&mut self) {
        for (key, value) in &self.previous_env {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn provider(id: &str) -> Provider {
    Provider::with_id(
        id.into(),
        id.into(),
        json!({
            "name": id,
            "vendor": "Example",
            "url": "https://api.example.com/v1/chat/completions",
            "apiKey": "test-key",
            "supportsToolCall": true
        }),
        None,
    )
}

#[test]
#[serial]
fn codebuddy_provider_lifecycle_preserves_native_models() {
    let home = CodebuddyHome::new();
    let state = &home.state;
    fs::write(
        home.models(),
        r#"{"models":[{"id":"native","name":"Native","url":"https://native.example/v1/chat/completions"}],"availableModels":["native"]}"#,
    )
    .unwrap();

    // Native entries are imported into the list and marked as present in live.
    let listed = ProviderService::list(state, AppType::Codebuddy).unwrap();
    assert_eq!(listed["native"].name, "Native");
    assert_eq!(
        listed["native"].meta.as_ref().unwrap().live_config_managed,
        Some(true)
    );
    assert!(ProviderService::current(state, AppType::Codebuddy)
        .unwrap()
        .is_empty());

    // Saved without touching models.json, then added to live.
    ProviderService::add(state, AppType::Codebuddy, provider("cc-model"), false).unwrap();
    assert_eq!(home.ids(), ["native"]);
    ProviderService::switch(state, AppType::Codebuddy, "cc-model").unwrap();
    assert_eq!(home.ids(), ["native", "cc-model"]);
    let models = home.read_models();
    assert_eq!(models["availableModels"], json!(["native", "cc-model"]));
    assert_eq!(models["models"][1]["apiKey"], "test-key");

    // Duplicate keys are rejected, whether in the DB or only in models.json.
    assert!(ProviderService::add(state, AppType::Codebuddy, provider("cc-model"), true).is_err());
    assert!(ProviderService::add(state, AppType::Codebuddy, provider("native"), true).is_err());

    // Editing rewrites only this entry.
    let mut edited = provider("cc-model");
    edited.settings_config["name"] = json!("Renamed");
    ProviderService::update(state, AppType::Codebuddy, None, edited).unwrap();
    let models = home.read_models();
    assert_eq!(models["models"][1]["name"], "Renamed");
    assert_eq!(models["models"][0]["name"], "Native");

    // An invalid endpoint never reaches the file.
    let mut invalid = provider("cc-model");
    invalid.settings_config["url"] = json!("not a url");
    assert!(ProviderService::update(state, AppType::Codebuddy, None, invalid).is_err());
    assert_eq!(home.read_models()["models"][1]["name"], "Renamed");

    // The default model in settings.json is protected from removal.
    fs::write(home.dir().join("settings.json"), r#"{"model":"cc-model"}"#).unwrap();
    assert!(
        ProviderService::remove_from_live_config(state, AppType::Codebuddy, "cc-model").is_err()
    );
    fs::write(home.dir().join("settings.json"), "{}").unwrap();

    ProviderService::remove_from_live_config(state, AppType::Codebuddy, "cc-model").unwrap();
    assert_eq!(home.ids(), ["native"]);
    assert_eq!(
        state
            .db
            .get_provider_by_id("cc-model", &AppType::Codebuddy)
            .unwrap()
            .unwrap()
            .meta
            .unwrap()
            .live_config_managed,
        Some(false)
    );

    ProviderService::switch(state, AppType::Codebuddy, "cc-model").unwrap();
    ProviderService::delete(state, AppType::Codebuddy, "cc-model").unwrap();
    assert_eq!(home.ids(), ["native"]);
    assert!(state
        .db
        .get_provider_by_id("cc-model", &AppType::Codebuddy)
        .unwrap()
        .is_none());

    // Adding straight to live creates the entry in one step.
    ProviderService::add(state, AppType::Codebuddy, provider("direct"), true).unwrap();
    assert_eq!(home.ids(), ["native", "direct"]);
}

fn official_card(id: &str, account_id: &str) -> Provider {
    let mut card = Provider::with_id(id.into(), "Official".into(), json!({}), None);
    card.category = Some("official".into());
    card.meta = Some(
        serde_json::from_value(json!({
            "authBinding": {
                "source": "managed_account",
                "authProvider": "codebuddy_oauth",
                "accountId": account_id
            }
        }))
        .unwrap(),
    );
    card
}

#[test]
#[serial]
fn codebuddy_official_cards_never_touch_models_json() {
    let home = CodebuddyHome::new();
    let state = &home.state;
    let original = r#"{"models":[{"id":"native","name":"Native","url":"https://native.example/v1/chat/completions"}],"availableModels":["native"]}"#;
    fs::write(home.models(), original).unwrap();

    // Added with the default "add to live": saved, but models.json is untouched and the
    // card is not marked as present in live.
    ProviderService::add(
        state,
        AppType::Codebuddy,
        official_card("codebuddy-official-a", "u1@codebuddy.ai"),
        true,
    )
    .unwrap();
    assert_eq!(fs::read_to_string(home.models()).unwrap(), original);
    let saved = state
        .db
        .get_provider_by_id("codebuddy-official-a", &AppType::Codebuddy)
        .unwrap()
        .unwrap();
    assert_eq!(
        saved.meta.as_ref().unwrap().live_config_managed,
        Some(false)
    );

    // Several official cards can coexist, each bound to its own account.
    ProviderService::add(
        state,
        AppType::Codebuddy,
        official_card("codebuddy-official-b", "u2@codebuddy.cn"),
        true,
    )
    .unwrap();

    // Listing keeps them out of live; editing does not write either, and rebinding is refused.
    let listed = ProviderService::list(state, AppType::Codebuddy).unwrap();
    assert_eq!(
        listed["codebuddy-official-a"]
            .meta
            .as_ref()
            .unwrap()
            .live_config_managed,
        Some(false)
    );
    let mut edited = official_card("codebuddy-official-a", "u1@codebuddy.ai");
    edited.name = "Renamed".into();
    ProviderService::update(state, AppType::Codebuddy, None, edited).unwrap();
    assert_eq!(fs::read_to_string(home.models()).unwrap(), original);
    let rebound = official_card("codebuddy-official-a", "u3@codebuddy.ai");
    assert!(ProviderService::update(state, AppType::Codebuddy, None, rebound).is_err());
    assert_eq!(fs::read_to_string(home.models()).unwrap(), original);

    // "Add" / "remove" for models do not apply to official cards; a full live sync skips them.
    assert!(ProviderService::switch(state, AppType::Codebuddy, "codebuddy-official-a").is_err());
    assert!(ProviderService::remove_from_live_config(
        state,
        AppType::Codebuddy,
        "codebuddy-official-a"
    )
    .is_err());
    ProviderService::sync_current_to_live(state).unwrap();
    assert_eq!(fs::read_to_string(home.models()).unwrap(), original);

    // Bound cards are only removed together with the account, from the Auth Center.
    let error =
        ProviderService::delete(state, AppType::Codebuddy, "codebuddy-official-a").unwrap_err();
    assert!(error.to_string().contains("授权中心"), "{error}");
    assert!(state
        .db
        .get_provider_by_id("codebuddy-official-a", &AppType::Codebuddy)
        .unwrap()
        .is_some());
    assert_eq!(fs::read_to_string(home.models()).unwrap(), original);
}

#[test]
#[serial]
fn codebuddy_add_creates_models_json_when_missing() {
    let home = CodebuddyHome::new();
    assert!(!home.models().exists());
    ProviderService::add(&home.state, AppType::Codebuddy, provider("fresh"), true).unwrap();
    assert_eq!(home.ids(), ["fresh"]);
}

/// 上游还先测了首启从 CODEBUDDY.md 导入提示词；Web 没有首启提示词导入，这里只测启用才写文件。
#[test]
#[serial]
fn codebuddy_prompts_write_global_codebuddy_md() {
    let home = CodebuddyHome::new();
    let state = &home.state;
    let path = home.dir().join("CODEBUDDY.md");
    fs::write(&path, "existing instructions\n").unwrap();

    let prompt: Prompt = serde_json::from_value(
        json!({"id":"rules","name":"Rules","content":"Always answer in Chinese.","enabled":false}),
    )
    .unwrap();
    PromptService::upsert_prompt(state, AppType::Codebuddy, "rules", prompt).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "existing instructions\n"
    );
    PromptService::enable_prompt(state, AppType::Codebuddy, "rules").unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "Always answer in Chinese."
    );
}

#[test]
#[serial]
fn codebuddy_mcp_writes_the_file_codebuddy_reads_and_round_trips() {
    let home = CodebuddyHome::new();
    let state = &home.state;
    // Only the deprecated file exists: CodeBuddy reads it, so CC Switch must write it
    // instead of creating a .mcp.json that would shadow the user's servers.
    let legacy = home.dir().join("mcp.json");
    fs::write(
        &legacy,
        json!({"mcpServers": {"mine": {"type": "stdio", "command": "node"}}}).to_string(),
    )
    .unwrap();
    let server = McpServer {
        id: "test".into(),
        name: "Test".into(),
        server: json!({"type":"http","url":"https://example.com/mcp"}),
        apps: McpApps {
            codebuddy: true,
            ..Default::default()
        },
        description: None,
        homepage: None,
        docs: None,
        tags: vec![],
    };
    McpService::upsert_server(state, server).unwrap();
    assert!(!home.dir().join(".mcp.json").exists());
    let value: Value = serde_json::from_slice(&fs::read(&legacy).unwrap()).unwrap();
    assert_eq!(value["mcpServers"]["test"]["type"], "http");
    assert_eq!(value["mcpServers"]["mine"]["command"], "node");

    McpService::toggle_app(state, "test", AppType::Codebuddy, false).unwrap();
    let value: Value = serde_json::from_slice(&fs::read(&legacy).unwrap()).unwrap();
    assert!(value["mcpServers"].get("test").is_none());
    assert!(
        !state.db.get_all_mcp_servers().unwrap()["test"]
            .apps
            .codebuddy
    );

    // Import picks up the user's own server.
    McpService::import_from_all_apps(state).unwrap();
    let servers = state.db.get_all_mcp_servers().unwrap();
    assert!(servers["mine"].apps.codebuddy);
    assert_eq!(servers["mine"].server["type"], "stdio");
}
