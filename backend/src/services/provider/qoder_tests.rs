//! Qoder CLI 的用例：上游 `tests/integration/qoder_commands.rs`（04f13831、b1236a1b 终态）改写为
//! Web 的单元测试。用临时目录隔离 HOME（`CC_SWITCH_TEST_HOME`，设置文件也在里面）与
//! `QODER_CONFIG_DIR` / `QODERCN_CONFIG_DIR`（国际版 / 国内版的数据目录）。
//!
//! 与上游的差异：
//! - 上游的提示词用例换版本后调 `PromptService::sync_to_live`，Web 没有这个函数，改为经
//!   `save_settings_internal` 保存新版本，验证 Web 的「换版本重新投影」（MCP / Skills / 提示词）。
//! - 上游的用量用例（本机 HTTP 夹具查用量脚本）未迁，只保留「只存用量脚本不碰 Qoder 的文件」部分。
use super::ProviderService;
use crate::app_config::{AppType, McpServer};
use crate::database::Database;
use crate::prompt::Prompt;
use crate::provider::Provider;
use crate::services::{mcp::McpService, prompt::PromptService, skill::SkillService};
use crate::settings::{AppSettings, QoderEdition};
use crate::store::AppState;
use serde_json::{json, Value};
use serial_test::serial;
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

struct QoderHomes {
    directory: tempfile::TempDir,
    previous: Vec<(&'static str, Option<OsString>)>,
    state: AppState,
}

impl QoderHomes {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let previous = [
            "CC_SWITCH_TEST_HOME",
            "QODER_CONFIG_DIR",
            "QODERCN_CONFIG_DIR",
        ]
        .into_iter()
        .map(|key| (key, std::env::var_os(key)))
        .collect();
        std::env::set_var("CC_SWITCH_TEST_HOME", directory.path().join("home"));
        for (variable, folder) in [("QODER_CONFIG_DIR", "global"), ("QODERCN_CONFIG_DIR", "cn")] {
            let path = directory.path().join(folder);
            fs::create_dir_all(&path).unwrap();
            std::env::set_var(variable, path);
        }
        Self {
            directory,
            previous,
            state: AppState::new(Arc::new(Database::memory().unwrap())),
        }
    }

    fn root(&self, folder: &str) -> PathBuf {
        self.directory.path().join(folder)
    }

    fn settings(&self, folder: &str) -> PathBuf {
        self.root(folder).join("settings.json")
    }
}

impl Drop for QoderHomes {
    fn drop(&mut self) {
        for (key, value) in &self.previous {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn server() -> McpServer {
    serde_json::from_value(json!({"id":"managed","name":"Managed","server":{"command":"node","args":["server.js"]},"apps":{"qoder":true}})).unwrap()
}

/// Qoder 是一个应用，设置里选的版本决定 MCP / Skills / 提示词写进哪个目录。
fn select_edition(edition: QoderEdition) {
    crate::settings::update_settings(AppSettings {
        qoder_edition: Some(edition),
        ..AppSettings::default()
    })
    .unwrap();
}

#[test]
#[serial]
fn qoder_mcp_writes_only_the_selected_edition_and_keeps_native_settings() {
    let homes = QoderHomes::new();
    let state = &homes.state;
    select_edition(QoderEdition::Global);
    let native = json!({"model":{"name":"auto"},"mcpServers":{"native":{"type":"http","url":"https://example.test/mcp","disabled":true,"trust":false}}});
    for folder in ["global", "cn"] {
        fs::write(homes.settings(folder), native.to_string()).unwrap();
    }
    McpService::upsert_server(state, server()).unwrap();
    let global = read(&homes.settings("global"));
    assert_eq!(global["model"], native["model"]);
    assert_eq!(
        global["mcpServers"]["native"],
        native["mcpServers"]["native"]
    );
    assert_eq!(global["mcpServers"]["managed"]["command"], "node");
    assert_eq!(read(&homes.settings("cn")), native);

    McpService::toggle_app(state, "managed", AppType::Qoder, false).unwrap();
    assert!(read(&homes.settings("global"))["mcpServers"]
        .get("managed")
        .is_none());

    select_edition(QoderEdition::Cn);
    McpService::toggle_app(state, "managed", AppType::Qoder, true).unwrap();
    assert_eq!(
        read(&homes.settings("cn"))["mcpServers"]["managed"]["command"],
        "node"
    );
    McpService::delete_server(state, "managed").unwrap();
    for folder in ["global", "cn"] {
        assert_eq!(
            read(&homes.settings(folder))["mcpServers"],
            native["mcpServers"]
        );
    }
    assert!(state.db.get_all_mcp_servers().unwrap().is_empty());
}

#[test]
#[serial]
fn qoder_mcp_failure_rolls_back_and_invalid_cards_are_rejected() {
    let homes = QoderHomes::new();
    let state = &homes.state;
    select_edition(QoderEdition::Global);
    fs::write(homes.settings("global"), "broken JSON").unwrap();
    assert!(McpService::upsert_server(state, server()).is_err());
    assert_eq!(
        fs::read_to_string(homes.settings("global")).unwrap(),
        "broken JSON"
    );
    assert!(state.db.get_all_mcp_servers().unwrap().is_empty());
    let app = AppType::Qoder;
    // 累加式应用：没有「default」可导入
    assert!(!super::live::imports_default_config(&app));
    let provider = Provider::with_id(
        "custom".into(),
        "Custom".into(),
        json!({"apiKey":"test"}),
        None,
    );
    assert!(ProviderService::add(state, app, provider, true).is_err());
}

#[test]
#[serial]
fn qoder_prompt_and_skills_follow_the_selected_edition_after_saving_settings() {
    let homes = QoderHomes::new();
    let state = &homes.state;
    select_edition(QoderEdition::Global);
    let prompt: Prompt = serde_json::from_value(
        json!({"id":"global","name":"Global","content":"Shared instructions","enabled":false}),
    )
    .unwrap();
    PromptService::upsert_prompt(state, AppType::Qoder, "global", prompt).unwrap();
    PromptService::enable_prompt(state, AppType::Qoder, "global").unwrap();
    assert_eq!(
        fs::read_to_string(homes.root("global").join("AGENTS.md")).unwrap(),
        "Shared instructions"
    );
    assert!(!homes.root("cn").join("AGENTS.md").exists());

    let directory = "qoder-managed-skill";
    let ssot = SkillService::get_ssot_dir().unwrap().join(directory);
    fs::create_dir_all(&ssot).unwrap();
    fs::write(
        ssot.join("SKILL.md"),
        "---\nname: managed\ndescription: fixture\n---\nManaged skill",
    )
    .unwrap();
    let skill = serde_json::from_value(json!({"id":"qoder-skill","name":"Managed","description":"fixture","directory":directory,"apps":{},"installedAt":0})).unwrap();
    state.db.save_skill(&skill).unwrap();
    fs::write(homes.settings("global"), json!({"skills":{"disabled":[directory,"unrelated"]},"skillOverrides":{directory:"off","unrelated":"off"},"model":{"name":"auto"}}).to_string()).unwrap();
    SkillService::toggle_app(&state.db, "qoder-skill", &AppType::Qoder, true).unwrap();
    assert_eq!(
        read(&homes.settings("global"))["skills"]["disabled"],
        json!(["unrelated"])
    );
    assert_eq!(
        read(&homes.settings("global"))["skillOverrides"],
        json!({"unrelated":"off"})
    );
    assert!(homes
        .root("global")
        .join("skills")
        .join(directory)
        .join("SKILL.md")
        .exists());
    assert!(!homes.root("cn").join("skills").join(directory).exists());

    // 换版本（经设置保存）后重新投影：提示词与技能写进新版本的目录
    let mut next = crate::settings::get_settings();
    next.qoder_edition = Some(QoderEdition::Cn);
    crate::commands::save_settings_internal(state, next).unwrap();
    assert_eq!(
        fs::read_to_string(homes.root("cn").join("AGENTS.md")).unwrap(),
        "Shared instructions"
    );
    assert!(homes
        .root("cn")
        .join("skills")
        .join(directory)
        .join("SKILL.md")
        .exists());

    // 与 Qoder 无关的原生技能不会被托管同步删掉
    let native = homes.root("cn").join("skills/native-skill");
    fs::create_dir_all(&native).unwrap();
    fs::write(native.join("SKILL.md"), "Native user skill").unwrap();
    assert!(SkillService::resync_all_apps(&state.db)
        .iter()
        .filter(|outcome| outcome.app == "qoder")
        .all(|outcome| outcome.ok));
    assert_eq!(
        fs::read_to_string(native.join("SKILL.md")).unwrap(),
        "Native user skill"
    );
    let stored = state
        .db
        .get_installed_skill("qoder-skill")
        .unwrap()
        .unwrap();
    assert!(stored.apps.qoder);
}

#[test]
#[serial]
fn qoder_usage_metadata_stays_out_of_native_settings() {
    let homes = QoderHomes::new();
    let state = &homes.state;
    select_edition(QoderEdition::Cn);
    let native = json!({"providers":{"native":{"baseUrl":"https://example.test/v1","apiKey":"native-key","model":"model"}},"model":{"name":"native/model"}});
    for folder in ["global", "cn"] {
        fs::write(homes.settings(folder), native.to_string()).unwrap();
    }
    let before = fs::read(homes.settings("cn")).unwrap();
    let script = serde_json::from_value(json!({"enabled":true,"language":"javascript","code":"({request:{url:'{{baseUrl}}/usage',method:'GET',headers:{Authorization:'Bearer {{apiKey}}'}},extractor:function(r){return r}})","autoQueryInterval":15})).unwrap();
    // 打开列表时把 settings.json 里已有的供应商导入成卡片
    let mut card = ProviderService::list(state, AppType::Qoder).unwrap()["native"].clone();
    card.meta.get_or_insert_with(Default::default).usage_script = Some(script);
    ProviderService::update(state, AppType::Qoder, None, card).unwrap();
    // 只存用量脚本不碰 Qoder 的文件
    assert_eq!(fs::read(homes.settings("cn")).unwrap(), before);
    let stored = state
        .db
        .get_provider_by_id("native", &AppType::Qoder)
        .unwrap()
        .unwrap();
    assert!(stored.meta.unwrap().usage_script.unwrap().enabled);
    assert_eq!(stored.settings_config, native["providers"]["native"]);
    assert_eq!(read(&homes.settings("global")), native);
}

#[test]
#[serial]
fn qoder_provider_cards_add_per_edition_and_leave_privacy_alone() {
    let homes = QoderHomes::new();
    let state = &homes.state;
    select_edition(QoderEdition::Global);
    let config = json!({"displayName":"Custom","baseUrl":"https://example.test/v1","apiKey":"test-key","protocol":"anthropic","authType":"api-key","models":[{"model":"custom-model","contextWindow":200000,"maxOutputTokens":8192},{"model":"second"}],"model":"custom-model"});
    let provider = Provider::with_id("custom".into(), "Custom".into(), config.clone(), None);
    assert!(ProviderService::list(state, AppType::Qoder)
        .unwrap()
        .is_empty());
    assert!(
        !homes.settings("global").exists(),
        "reading must not create settings"
    );
    // 「添加」写进国际版，不改默认模型；用户在 Qoder 里的隐私选择不动
    ProviderService::add(state, AppType::Qoder, provider, true).unwrap();
    let global = read(&homes.settings("global"));
    assert_eq!(global["providers"]["custom"], config);
    assert!(global.get("model").is_none());
    assert!(global.get("privacy").is_none());
    assert_eq!(ProviderService::current(state, AppType::Qoder).unwrap(), "");

    // 设为默认：连模型一起选
    ProviderService::set_qoder_default(state, "custom", Some("second")).unwrap();
    assert_eq!(
        read(&homes.settings("global"))["model"]["name"],
        "custom/second"
    );
    assert_eq!(
        ProviderService::current(state, AppType::Qoder).unwrap(),
        "custom"
    );
    // 默认那家不能移除
    assert!(ProviderService::remove_from_live_config(state, AppType::Qoder, "custom").is_err());

    // 国内版共用同一批卡片：切过去后这张在「可添加」，文件里什么都没有
    select_edition(QoderEdition::Cn);
    let cards = ProviderService::list(state, AppType::Qoder).unwrap();
    assert_eq!(
        cards["custom"].meta.as_ref().unwrap().live_config_managed,
        Some(false)
    );
    assert!(!homes.settings("cn").exists());
    ProviderService::add_to_live_config(state, AppType::Qoder, "custom").unwrap();
    let mut settings = read(&homes.settings("cn"));
    assert_eq!(settings["providers"]["custom"], config);
    settings["privacy"]["usageStatisticsEnabled"] = json!(true);
    fs::write(homes.settings("cn"), settings.to_string()).unwrap();
    ProviderService::remove_from_live_config(state, AppType::Qoder, "custom").unwrap();
    let settings = read(&homes.settings("cn"));
    assert!(settings["providers"].get("custom").is_none());
    assert_eq!(settings["privacy"]["usageStatisticsEnabled"], true);
    // 卡片留着，国际版的配置也没动
    assert!(ProviderService::list(state, AppType::Qoder)
        .unwrap()
        .contains_key("custom"));
    assert_eq!(
        read(&homes.settings("global"))["providers"]["custom"],
        config
    );
}

/// 上游 `app_type_parse.rs` 的 Qoder 用例
#[test]
fn qoder_is_one_app_for_both_editions() {
    use std::str::FromStr;
    assert_eq!(AppType::from_str("qoder").unwrap(), AppType::Qoder);
    assert_eq!(AppType::from_str("qodercli").unwrap(), AppType::Qoder);
    assert!(AppType::from_str("qoder-cn").is_err());
    assert_eq!(AppType::Qoder.as_str(), "qoder");
}
