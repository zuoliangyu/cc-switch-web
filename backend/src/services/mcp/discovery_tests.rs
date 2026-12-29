//! 本机 MCP 发现与勾选导入（上游 75272b3ff 的集成用例，Web 改成 crate 内用例；
//! Web 没有 Hermes 的 MCP 同步，来源是 16 个）。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::sync::Arc;

use serde_json::json;
use serial_test::serial;

use crate::app_config::McpServer;
use crate::database::Database;
use crate::services::mcp::{McpDiscoveryResult, McpService};
use crate::store::AppState;
use crate::test_support::{EnvVars, TestHome};

const CLAUDE: &str = ".claude.json";
const CODEX: &str = ".codex/config.toml";
const GEMINI: &str = ".gemini/settings.json";
const GROK: &str = ".grok/config.toml";
const OPENCODE: &str = ".config/opencode/opencode.json";
const MCODE: &str = ".minimax/mcp.json";
const PI: &str = ".pi/agent/mcp.json";
const KIMI: &str = ".kimi-code/mcp.json";
const AGY: &str = ".gemini/config/mcp_config.json";
const OMP: &str = ".omp/agent/mcp.json";
const DSH: &str = ".dsh/profiles/web/cordis.patch.yml";
const COPILOT: &str = ".copilot/mcp-config.json";
const WORKBUDDY: &str = ".workbuddy/mcp.json";
const CODEBUDDY: &str = ".codebuddy/.mcp.json";
const ZCODE: &str = ".zcode/cli/config.json";
const QODER: &str = ".qoder/settings.json";

const SOURCES: [&str; 16] = [
    CLAUDE, CODEX, GEMINI, GROK, OPENCODE, MCODE, PI, KIMI, AGY, OMP, DSH, COPILOT, WORKBUDDY,
    CODEBUDDY, ZCODE, QODER,
];

struct Fixture {
    // 先还原环境变量，再由 TestHome 还原主目录并重读设置
    _env: EnvVars,
    home: TestHome,
    state: AppState,
}

impl Fixture {
    fn new() -> Self {
        let home = TestHome::new();
        // 继承来的工具目录变量会把读取引到真实配置，一律清掉或指到临时目录
        let mut env = EnvVars::new();
        for var in [
            "CODEBUDDY_CONFIG_DIR",
            "DSH_HOME",
            "KIMI_CODE_HOME",
            "MINIMAX_DATA_DIR",
            "MAVIS_DATA_DIR",
            "PI_CODING_AGENT_DIR",
            "PI_CONFIG_DIR",
            "OMP_PROFILE",
            "PI_PROFILE",
        ] {
            env = env.remove(var);
        }
        let env = env
            .set("QODER_CONFIG_DIR", home.path().join(".qoder"))
            .set("COPILOT_HOME", home.path().join(".copilot"))
            .set("WORKBUDDY_CONFIG_DIR", home.path().join(".workbuddy"))
            .remove("WORKBUDDY_AI_CONFIG_DIR");
        crate::settings::update_settings(crate::settings::AppSettings {
            qoder_edition: Some(crate::qoder_config::QoderEdition::Global),
            // 没选版本时 WorkBuddy 跟界面语言走，英文环境的 CI 会去读 `.workbuddy-ai`（上游 f6e583cc）
            workbuddy_edition: Some(crate::workbuddy_config::WorkBuddyEdition::Cn),
            ..Default::default()
        })
        .unwrap();
        let state = AppState::new(Arc::new(Database::memory().unwrap()));
        Self {
            _env: env,
            home,
            state,
        }
    }

    fn write(&self, source: &str, contents: &str) {
        let path = self.home.path().join(source);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn snapshots(&self) -> BTreeMap<&'static str, Option<Vec<u8>>> {
        SOURCES
            .into_iter()
            .map(|source| (source, fs::read(self.home.path().join(source)).ok()))
            .collect()
    }

    fn scan(&self) -> McpDiscoveryResult {
        McpService::scan_unmanaged(&self.state).unwrap()
    }

    fn save(&self, server: serde_json::Value) -> McpServer {
        let server: McpServer = serde_json::from_value(server).unwrap();
        self.state.db.save_mcp_server(&server).unwrap();
        server
    }
}

/// 发现结果里的名字，按页面收到的 JSON 读
fn ids(result: &McpDiscoveryResult) -> Vec<String> {
    serde_json::to_value(result).unwrap()["servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|server| server["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[serial]
fn discovery_deduplicates_sixteen_apps_is_read_only_and_import_keeps_flat_ids() {
    let fixture = Fixture::new();
    let managed = fixture.save(json!({
        "id":"managed", "name":"Keep my name", "server":{"command":"original"},
        "apps":{"codex":true}
    }));
    fixture.write(
        CLAUDE,
        r#"{"mcpServers":{"managed":{"command":"node"},"shared":{"command":"node"}}}"#,
    );
    fixture.write(CODEX, "[mcp_servers.shared]\ncommand = 'node'\n");
    fixture.write(GEMINI, r#"{"mcpServers":{"shared":{"command":"node"}}}"#);
    fixture.write(GROK, "[mcp_servers.shared]\ncommand = 'node'\n");
    fixture.write(
        OPENCODE,
        r#"{"mcp":{"shared":{"type":"local","command":["node"]}}}"#,
    );
    fixture.write(
        MCODE,
        r#"{"mcpServers":{"shared":{"command":"node"},"mini-disabled":{"command":"node","enabled":false}}}"#,
    );
    fixture.write(
        PI,
        r#"{"mcpServers":{"shared":{"command":"node"},"pi-disabled":{"command":"node","enabled":false}}}"#,
    );
    fixture.write(KIMI, r#"{"mcpServers":{"kimi-only":{"command":"node"}}}"#);
    fixture.write(AGY, r#"{"mcpServers":{"agy-only":{"command":"node"}}}"#);
    fixture.write(OMP, r#"{"mcpServers":{"omp-only":{"command":"node"}}}"#);
    fixture.write(DSH, "- id: dsh-only\n  name: '@deepseek-ai/dsh-mcp-client'\n  config: {serverName: dsh-only, transport: stdio, command: node}\n");
    fixture.write(
        COPILOT,
        r#"{"mcpServers":{"copilot-only":{"type":"local","command":"node","tools":["*"]}}}"#,
    );
    fixture.write(
        WORKBUDDY,
        r#"{"mcpServers":{"workbuddy-only":{"command":"node","disabled":true},"connector":{"command":"node","managedBy":"connector"}}}"#,
    );
    fixture.write(
        CODEBUDDY,
        r#"{"mcpServers":{"codebuddy-only":{"command":"node"}}}"#,
    );
    fixture.write(
        ZCODE,
        r#"{"mcp":{"servers":{"zcode-only":{"type":"stdio","command":"node"}}}}"#,
    );
    fixture.write(
        QODER,
        r#"{"mcpServers":{"shared":{"command":"node"},"qoder-disabled":{"command":"node","disabled":true}}}"#,
    );
    let before = fixture.snapshots();
    let rows_before =
        serde_json::to_value(fixture.state.db.get_all_mcp_servers().unwrap()).unwrap();

    for _ in 0..2 {
        let discovery = fixture.scan();
        assert_eq!(
            ids(&discovery),
            [
                "agy-only",
                "codebuddy-only",
                "copilot-only",
                "dsh-only",
                "kimi-only",
                "mini-disabled",
                "omp-only",
                "pi-disabled",
                "qoder-disabled",
                "shared",
                "workbuddy-only",
                "zcode-only",
            ]
        );
        let shared = discovery.servers.iter().find(|s| s.id == "shared").unwrap();
        assert_eq!(
            shared.apps,
            [
                "claude",
                "codex",
                "gemini",
                "grokbuild",
                "opencode",
                "mcode",
                "pi",
                "qoder"
            ]
        );
        assert!(
            discovery.failed_apps.is_empty(),
            "{:?}",
            discovery.failed_apps
        );
        assert_eq!(
            serde_json::to_value(fixture.state.db.get_all_mcp_servers().unwrap()).unwrap(),
            rows_before
        );
        assert_eq!(fixture.snapshots(), before);
    }

    assert_eq!(
        McpService::import_from_all_apps(&fixture.state).unwrap(),
        12
    );
    let servers = fixture.state.db.get_all_mcp_servers().unwrap();
    assert_eq!(servers.len(), 13);
    assert!(servers["codebuddy-only"].apps.codebuddy);
    assert!(servers["zcode-only"].apps.zcode);
    assert_eq!(servers["managed"].name, "Keep my name");
    assert_eq!(servers["managed"].server, managed.server);
    assert!(servers["copilot-only"].apps.copilot);
    assert!(!servers["workbuddy-only"].apps.workbuddy);
    assert!(!servers.contains_key("connector"));
    assert!(!servers["pi-disabled"].apps.pi);
    assert!(!servers["mini-disabled"].apps.mcode);
    assert!(!servers["qoder-disabled"].apps.qoder);
    let shared = &servers["shared"].apps;
    assert!(shared.claude && shared.codex && shared.gemini && shared.grokbuild);
    assert!(shared.opencode && shared.pi && shared.mcode && shared.qoder);
    assert!(fixture.scan().servers.is_empty());
    assert_eq!(fixture.snapshots(), before);
}

#[test]
#[serial]
fn discovery_reports_a_broken_source_without_hiding_others_or_returning_secrets() {
    let fixture = Fixture::new();
    fixture.write(CODEX, "[broken\nsecret = 'DO_NOT_RETURN_SECRET'\n");
    fixture.write(
        GEMINI,
        r#"{"mcpServers":{"valid":{"command":"node","env":{"API_KEY":"DO_NOT_RETURN_SECRET"}}}}"#,
    );
    let before = fixture.snapshots();
    let response = serde_json::to_value(fixture.scan()).unwrap();
    assert_eq!(
        response,
        json!({"servers":[{"id":"valid","apps":["gemini"]}],"failedApps":["codex"]})
    );
    assert!(fixture.state.db.get_all_mcp_servers().unwrap().is_empty());
    assert_eq!(fixture.snapshots(), before);
}

#[test]
#[serial]
fn discovery_treats_missing_sources_as_empty_and_ignores_invalid_entries() {
    let fixture = Fixture::new();
    let before = fixture.snapshots();
    let result = fixture.scan();
    assert!(result.servers.is_empty());
    assert!(result.failed_apps.is_empty());
    assert_eq!(fixture.snapshots(), before);
    fixture.write(
        MCODE,
        r#"{"mcpServers":{"invalid":{"env":{"API_KEY":"unused"}}}}"#,
    );
    fixture.write(PI, r#"{"mcpServers":{"invalid":{"command":17}}}"#);
    fixture.write(QODER, r#"{"mcpServers":{"invalid":{"command":17}}}"#);
    let result = fixture.scan();
    assert!(result.servers.is_empty());
    assert!(result.failed_apps.is_empty());
}

#[test]
#[serial]
fn discovery_skips_unreadable_managed_ids_without_hiding_new_native_entries() {
    let fixture = Fixture::new();
    fixture.save(json!({
        "id":"broken", "name":"Broken", "server":{"command":"node"}, "apps":{}
    }));
    let invalid = r#"{"command":"#;
    fixture
        .state
        .db
        .conn
        .lock()
        .unwrap()
        .execute(
            "UPDATE mcp_servers SET server_config = ?1 WHERE id = 'broken'",
            [invalid],
        )
        .unwrap();
    fixture.write(
        CLAUDE,
        r#"{"mcpServers":{"broken":{"command":"node"},"new":{"command":"node"}}}"#,
    );
    fixture.write(
        QODER,
        r#"{"mcpServers":{"broken":{"command":"node"},"qoder-only":{"command":"node"}}}"#,
    );
    let before = fixture.snapshots();
    let result = fixture.scan();
    assert_eq!(ids(&result), ["new", "qoder-only"]);
    assert!(result.failed_apps.is_empty());
    assert_eq!(McpService::import_from_all_apps(&fixture.state).unwrap(), 2);
    assert!(fixture.scan().servers.is_empty());
    let rows = fixture.state.db.get_mcp_server_rows().unwrap();
    assert!(rows.readable.contains_key("new"));
    assert!(rows.readable["qoder-only"].apps.qoder);
    assert_eq!(rows.unreadable.len(), 1);
    assert_eq!(rows.unreadable[0].id, "broken");
    let raw: String = fixture
        .state
        .db
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT server_config FROM mcp_servers WHERE id = 'broken'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(raw, invalid);
    assert_eq!(fixture.snapshots(), before);
}

/// Pi 不收的条目（SSE、非法名、只差 - / _ 的重名）不提示，免得导入跳过后提示永远消不掉
#[test]
#[serial]
fn discovery_applies_pi_import_rules() {
    let fixture = Fixture::new();
    fixture.write(
        PI,
        r#"{"mcpServers":{
            "sse":{"type":"sse","url":"https://example.com/sse"},
            "bad name":{"command":"node"},
            "same-name":{"command":"node"},
            "same_name":{"command":"node"},
            "pi-ok":{"command":"node"}
        }}"#,
    );
    assert_eq!(ids(&fixture.scan()), ["pi-ok"]);
    // Pi 会跳过并报告其余条目，但能导入的那条入库后提示归零
    assert!(McpService::import_from_all_apps(&fixture.state).is_err());
    assert!(
        fixture.state.db.get_all_mcp_servers().unwrap()["pi-ok"]
            .apps
            .pi
    );
    assert!(fixture.scan().servers.is_empty());
}

/// 勾选导入只动勾上的名字：没勾的留在原生文件里继续提示，已管理的同名也不顺带勾上应用
#[test]
#[serial]
fn selected_import_only_touches_chosen_ids() {
    let fixture = Fixture::new();
    fixture.save(json!({
        "id":"managed", "name":"managed", "server":{"command":"node"}, "apps":{"codex":true}
    }));
    fixture.write(
        CLAUDE,
        r#"{"mcpServers":{"managed":{"command":"node"},"keep":{"command":"node"},"skip":{"command":"node"}}}"#,
    );
    fixture.write(CODEX, "[mcp_servers.keep]\ncommand = 'node'\n");
    fixture.write(PI, r#"{"mcpServers":{"skip":{"command":"node"}}}"#);
    fixture.write(
        QODER,
        r#"{"mcpServers":{"keep":{"type":"stdio","command":"node"},"qoder-skip":{"command":"node"}}}"#,
    );
    let before = fixture.snapshots();

    let selection: HashSet<String> = ["keep".to_string()].into();
    assert_eq!(
        McpService::import_selected(&fixture.state, Some(&selection)).unwrap(),
        1
    );
    let servers = fixture.state.db.get_all_mcp_servers().unwrap();
    assert_eq!(servers.len(), 2);
    let keep = &servers["keep"].apps;
    assert!(keep.claude && keep.codex && keep.qoder);
    assert!(!servers["managed"].apps.claude);
    assert_eq!(ids(&fixture.scan()), ["qoder-skip", "skip"]);
    assert_eq!(fixture.snapshots(), before);
}
