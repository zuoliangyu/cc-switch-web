use super::*;
use crate::database::Database;
use crate::proxy::provider_router::ProviderRouter;
use crate::settings::{get_settings, update_settings, AppSettings};
use serde_json::{json, Value};
use serial_test::serial;
use std::{ffi::OsString, sync::Arc};

/// 启动、退出、重写路由按这个顺序处理各应用：本地路由的在前（含 Antigravity），Claude Desktop
/// 在最后。
#[test]
fn route_mode_apps_keep_desktop_last() {
    assert_eq!(
        route_mode_apps().collect::<Vec<_>>(),
        [
            AppType::Claude,
            AppType::Codex,
            AppType::Gemini,
            AppType::GrokBuild,
            AppType::Agy,
            AppType::ClaudeDesktop,
        ]
    );
}

/// 按用户协议官方订阅不能加入路由；没 Key、自定义 CA 的卡只能直连（上游 620a5488）。
#[test]
fn agy_contract_rejects_cards_that_can_only_connect_directly() {
    let mut official =
        Provider::with_id("google".into(), "Google".into(), json!({"env": {}}), None);
    official.category = Some("official".into());
    let keyless = Provider::with_id(
        "keyless".into(),
        "Keyless".into(),
        json!({"env": {"GOOGLE_GEMINI_BASE_URL": "https://relay.test"}}),
        None,
    );
    let custom_ca = Provider::with_id(
        "ca".into(),
        "CA".into(),
        json!({"env": {"GEMINI_API_KEY": "k"}, "gateway": {"caCertPath": "/etc/ca.pem"}}),
        None,
    );
    let relay = Provider::with_id(
        "relay".into(),
        "Relay".into(),
        json!({"env": {"GEMINI_API_KEY": "k", "GOOGLE_GEMINI_BASE_URL": "https://relay.test"}}),
        None,
    );
    for card in [&official, &keyless, &custom_ca] {
        assert!(
            agy_contract(card, "http://127.0.0.1:1").is_err(),
            "{}",
            card.id
        );
        assert!(!agy_direct::can_route(card), "{}", card.id);
        assert!(
            check_agy_member(card, None, |_| None).is_err(),
            "{}",
            card.id
        );
    }
    let contract = agy_contract(&relay, "http://127.0.0.1:1").unwrap();
    assert_eq!(contract.top["gateway"]["apiKey"], PROXY_TOKEN_PLACEHOLDER);
    assert!(agy_direct::can_route(&relay));
    // 聚合成员要和默认那家同协议
    let openai = Provider::with_id(
        "deepseek".into(),
        "DeepSeek".into(),
        json!({"env": {"GEMINI_API_KEY": "k"}, "gateway": {"wireProtocol": "openai"}}),
        None,
    );
    assert!(check_agy_member(&relay, Some("relay"), |_| None).is_ok());
    assert!(check_agy_member(&openai, Some("relay"), |_| Some(relay.clone())).is_err());
}

/// agy 路由模式（上游 620a5488 的集成用例按 Web 改写）：进入后网关指向本地路由、Key 是占位符、
/// genai 不写模型表；同协议换路由不碰文件、直连指针不动；不能路由的卡进不去；退出写回直连那家。
#[tokio::test]
#[serial]
async fn agy_route_mode_points_the_gateway_at_the_router_and_back() {
    use crate::services::provider::ProviderService;
    let f = Fixture::new();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    let app = AppType::Agy;
    let card = |id: &str, settings: Value| Provider::with_id(id.into(), id.into(), settings, None);
    for (id, settings) in [
        (
            "a",
            json!({"env": {"GEMINI_API_KEY": "a-key", "GOOGLE_GEMINI_BASE_URL": "https://a.example"}}),
        ),
        (
            "b",
            json!({"env": {"GEMINI_API_KEY": "b-key", "GOOGLE_GEMINI_BASE_URL": "https://b.example"}}),
        ),
        (
            "keyless",
            json!({"env": {"GOOGLE_GEMINI_BASE_URL": "https://k.example"}}),
        ),
    ] {
        state.db.save_provider(&app, &card(id, settings)).unwrap();
    }
    ProviderService::switch(state, app.clone(), "a").unwrap();
    let path = crate::agy_config::gateway_config_path();
    let read = || -> Value { crate::config::read_json_file(&path).unwrap() };
    assert_eq!(read()["gateway"]["apiKey"], "a-key");

    assert!(enter(state, &app, Some("keyless")).await.is_err());
    enter(state, &app, Some("b")).await.unwrap();
    let live = read();
    assert_eq!(live["gateway"]["apiKey"], PROXY_TOKEN_PLACEHOLDER);
    assert!(live["gateway"]["url"].as_str().unwrap().ends_with("/agy"));
    assert_eq!(live["gateway"]["wireProtocol"], "genai");
    assert!(live.get("models").is_none());

    // 同协议换路由：契约没变，文件不动，直连指针仍是 a
    let before = std::fs::read(&path).unwrap();
    let switched = ProviderService::switch(state, app.clone(), "a").unwrap();
    assert_eq!(
        switched.route.map(|route| route.client_config_changed),
        Some(false)
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(current::mode_state(&app).proxy_route.as_deref(), Some("a"));
    assert!(ProviderService::switch(state, app.clone(), "keyless").is_err());

    exit(state, &app).await.unwrap();
    let live = read();
    assert_eq!(live["gateway"]["apiKey"], "a-key");
    assert_eq!(live["gateway"]["url"], "https://a.example");
    assert!(!current::is_proxy(&app));
}

/// 等切换锁期间目标卡被编辑过：进入路由和换路由都按锁到手后的新内容写契约。
#[tokio::test]
#[serial]
async fn explicit_routes_read_the_provider_after_waiting_for_the_switch_lock() {
    let f = Fixture::new();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    let app = AppType::Agy;
    let card = |id: &str, model: &str| {
        Provider::with_id(
            id.into(),
            id.into(),
            json!({
                "env": {"GEMINI_API_KEY": "fixture", "GOOGLE_GEMINI_BASE_URL": "https://relay.test"},
                "gateway": {"wireProtocol": "openai", "models": [model]}
            }),
            None,
        )
    };
    for (id, model) in [("a", "old-a"), ("b", "old-b")] {
        state.db.save_provider(&app, &card(id, model)).unwrap();
    }
    let model = || {
        let live: Value =
            crate::config::read_json_file(&crate::agy_config::gateway_config_path()).unwrap();
        live["models"]["list"][0]["modelId"].clone()
    };

    // 持锁发起操作，等它卡在锁上再改卡，不靠 sleep 猜时序
    let guard = lock_settled(state, &app).await.unwrap();
    let mut entering = std::pin::pin!(enter(state, &app, Some("a")));
    assert!(futures::poll!(&mut entering).is_pending());
    state.db.save_provider(&app, &card("a", "new-a")).unwrap();
    drop(guard);
    entering.await.unwrap();
    let entered = model();

    let guard = lock_settled(state, &app).await.unwrap();
    let mut switching = std::pin::pin!(set_route(state, &app, "b"));
    assert!(futures::poll!(&mut switching).is_pending());
    state.db.save_provider(&app, &card("b", "new-b")).unwrap();
    drop(guard);
    switching.await.unwrap();
    let switched = model();
    exit(state, &app).await.unwrap();
    assert_eq!([entered, switched], [json!("new-a"), json!("new-b")]);
}

/// 聚合模式下经本地路由取一次模型列表：默认那家回 `upstream_list`，成员填了 `member_models`。
/// 返回写进 config.json 的契约和 agy 读到的列表（上游 `agy_stack_discovery` 按 Web 改写）。
async fn agy_stack_discovery(
    gateway: Value,
    member_models: &[&str],
    endpoint: &str,
    upstream_list: Value,
) -> (Value, Value) {
    let f = Fixture::new();
    let state = &f.state;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_address = "127.0.0.1".into();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();

    let path = endpoint.split('?').next().unwrap().to_string();
    let upstream = axum::Router::new().route(
        &path,
        axum::routing::get(move || {
            let list = upstream_list.clone();
            async move { axum::Json(list) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let app = AppType::Agy;
    let protocol = gateway["wireProtocol"].clone();
    for (id, key, url, gateway) in [
        ("relay-a", "key-a", format!("http://{addr}"), gateway),
        (
            "relay-b",
            "key-b",
            "http://127.0.0.1:9".to_string(),
            json!({"wireProtocol": protocol, "models": member_models}),
        ),
    ] {
        let settings = json!({
            "env": {"GEMINI_API_KEY": key, "GOOGLE_GEMINI_BASE_URL": url},
            "gateway": gateway,
        });
        let card = Provider::with_id(id.into(), id.into(), settings, None);
        state.db.save_provider(&app, &card).unwrap();
    }
    enter_mode(state, &app, Some("relay-a"), true)
        .await
        .unwrap();
    set_stack_member(state, &app, "relay-b", true)
        .await
        .unwrap();

    let contract = crate::config::read_json_file(&crate::agy_config::gateway_config_path());
    let port = state.proxy_service.get_status().await.unwrap().port;
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(format!("http://127.0.0.1:{port}/agy{endpoint}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let list = response.json().await.unwrap();
    exit(state, &app).await.unwrap();
    server.abort();
    (contract.unwrap(), list)
}

#[tokio::test]
#[serial]
async fn agy_stack_discovery_adds_members_to_the_upstream_list() {
    let (_, list) = agy_stack_discovery(
        json!({"wireProtocol": "genai"}),
        &["model-b"],
        "/v1beta/models?pageSize=1000",
        json!({"models": [{"name": "models/model-a"}]}),
    )
    .await;
    let names: Vec<_> = list["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|model| model["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["models/model-a", "models/ccs-relay-b--model-b"]);

    let upstream = json!({"id": "model-a", "object": "model", "owned_by": "relay-a"});
    let member = json!({"id": "ccs-relay-b--model-b", "object": "model"});
    let (contract, list) = agy_stack_discovery(
        json!({"wireProtocol": "openai"}),
        &["model-b"],
        "/v1/models",
        json!({"object": "list", "data": [upstream], "has_more": false}),
    )
    .await;
    assert!(contract.get("models").is_none(), "agy must use discovery");
    assert_eq!(
        list,
        json!({"object": "list", "data": [upstream, member], "has_more": false})
    );

    // 只填了空白 ID 不算有模型表；上游一个模型都没有时仍给出成员的
    let (contract, list) = agy_stack_discovery(
        json!({"wireProtocol": "openai", "models": [" "]}),
        &["model-b"],
        "/v1/models",
        json!({"object": "list", "data": []}),
    )
    .await;
    assert!(contract.get("models").is_none());
    assert_eq!(list, json!({"object": "list", "data": [member]}));
}

#[tokio::test]
#[serial]
async fn agy_v1_models_passes_through_outside_openai_member_discovery() {
    let upstream = json!({"data": [{"id": "upstream-only"}], "extra": true});
    let member: &[&str] = &["model-b"];
    for (gateway, models) in [
        (json!({"wireProtocol": "genai"}), member),
        (json!({"wireProtocol": "openai"}), &[]),
        (
            json!({"wireProtocol": "openai", "models": ["saved"]}),
            member,
        ),
    ] {
        let (_, list) = agy_stack_discovery(gateway, models, "/v1/models", upstream.clone()).await;
        assert_eq!(list, upstream);
    }
}

pub(crate) struct Fixture {
    pub(crate) state: AppState,
    previous_home: Option<OsString>,
    previous_settings: AppSettings,
    _dir: tempfile::TempDir,
}

impl Fixture {
    pub(crate) fn new() -> Self {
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

fn row(id: &str) -> Provider {
    Provider::with_id(
        id.into(),
        id.into(),
        json!({"env":{"ANTHROPIC_AUTH_TOKEN":format!("{id}-key"),"ANTHROPIC_BASE_URL":format!("https://{id}.example"),"ANTHROPIC_MODEL":"claude-sonnet-4-6"}}),
        None,
    )
}
fn setup() -> Fixture {
    let f = Fixture::new();
    for id in ["a", "b"] {
        f.state
            .db
            .save_provider(&AppType::Claude, &row(id))
            .unwrap();
    }
    claude_direct::switch_to(&f.state.db, None, &row("a")).unwrap();
    f.state
        .db
        .set_proxy_flags_sync(&AppType::Claude, false, false)
        .unwrap();
    f
}
#[tokio::test]
#[serial]
async fn route_selection_and_request_routing_leave_direct_pointer_untouched() {
    let f = setup();
    let state = &f.state;
    let path = crate::config::get_claude_settings_path();
    let before = std::fs::read(&path).unwrap();
    set_route(state, &AppType::Claude, "b").await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!state.proxy_service.is_running().await);
    write_proxy(
        state,
        &AppType::Claude,
        &row("b"),
        "http://127.0.0.1:15721",
        op::ENTER,
    )
    .await
    .unwrap();
    assert_eq!(
        current::provider_for(&state.db, &AppType::Claude, current::Purpose::Direct)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    assert_eq!(
        current::provider_for(&state.db, &AppType::Claude, current::Purpose::InUse)
            .unwrap()
            .as_deref(),
        Some("b")
    );
    let router = ProviderRouter::new(state.db.clone());
    assert_eq!(
        router.select_providers(&AppType::Claude).await.unwrap()[0].id,
        "b"
    );
    write_direct(state, &AppType::Claude, false).unwrap();
    let live: Value = crate::config::read_json_file(&path).unwrap();
    assert_eq!(live["env"]["ANTHROPIC_AUTH_TOKEN"], "a-key");
    assert_eq!(
        stored_mode(&AppType::Claude)
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("b")
    );
    assert_eq!(
        router.select_providers(&AppType::Claude).await.unwrap()[0].id,
        "a"
    );
}
#[tokio::test]
#[serial]
async fn interrupted_mode_publish_recovers_files_and_route_together() {
    let f = setup();
    let state = &f.state;
    operation::failpoint::crash_at(Some("published:0"));
    assert!(write_proxy(
        state,
        &AppType::Claude,
        &row("b"),
        "http://127.0.0.1:15721",
        op::ENTER
    )
    .await
    .is_err());
    assert!(operation::has_pending("claude"));
    operation::failpoint::crash_at(None);
    operation::settle(&state.db, "claude").unwrap();
    let mode = stored_mode(&AppType::Claude).unwrap();
    assert!(mode.is_proxy() && mode.attached);
    assert_eq!(mode.proxy_route.as_deref(), Some("b"));
    assert_eq!(
        current::provider_for(&state.db, &AppType::Claude, current::Purpose::Direct)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    assert!(current::is_referenced(&state.db, &AppType::Claude, "a").unwrap());
    assert!(current::is_referenced(&state.db, &AppType::Claude, "b").unwrap());
}
#[tokio::test]
#[serial]
async fn bind_failure_preserves_client_and_restores_global_enable_flag() {
    let f = setup();
    let state = &f.state;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_address = "127.0.0.1".into();
    global.listen_port = listener.local_addr().unwrap().port();
    global.proxy_enabled = false;
    state.db.update_global_proxy_config(global).await.unwrap();
    let before = std::fs::read(crate::config::get_claude_settings_path()).unwrap();
    assert!(enter(state, &AppType::Claude, Some("b")).await.is_err());
    assert!(!state.proxy_service.is_running().await);
    assert!(
        !state
            .db
            .get_global_proxy_config()
            .await
            .unwrap()
            .proxy_enabled
    );
    assert!(!stored_mode(&AppType::Claude).unwrap().is_proxy());
    assert_eq!(
        std::fs::read(crate::config::get_claude_settings_path()).unwrap(),
        before
    );
}
#[tokio::test]
#[serial]
async fn entering_and_exiting_service_restores_direct_selection() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("b")).await.unwrap();
    assert!(state.proxy_service.is_running().await);
    let status = state.proxy_service.get_status().await.unwrap();
    assert_ne!(status.port, 0);
    set_route(state, &AppType::Claude, "a").await.unwrap();
    assert_eq!(
        stored_mode(&AppType::Claude)
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("a")
    );
    exit(state, &AppType::Claude).await.unwrap();
    assert!(!state.proxy_service.is_running().await);
    assert_eq!(
        current::provider_for(&state.db, &AppType::Claude, current::Purpose::Direct)
            .unwrap()
            .as_deref(),
        Some("a")
    );
}

#[tokio::test]
#[serial]
async fn aggregation_members_and_defaults_commit_with_client_and_keep_keys() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter_mode(state, &AppType::Claude, Some("b"), true)
        .await
        .unwrap();
    let live: Value =
        serde_json::from_slice(&std::fs::read(crate::config::get_claude_settings_path()).unwrap())
            .unwrap();
    assert_eq!(
        live["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"],
        "ccs-claude-b--claude-sonnet-4-6"
    );
    set_stack_member(state, &AppType::Claude, "a", true)
        .await
        .unwrap();
    let roster = state::stack(&DeviceStore::for_device(), "claude").unwrap();
    let key = roster.key_of("a").unwrap().to_string();
    let view = stack_view(state, &AppType::Claude).await.unwrap();
    assert!(view.active);
    assert_eq!(
        view.members
            .iter()
            .map(|m| m.provider_id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert!(set_stack_member(state, &AppType::Claude, "b", false)
        .await
        .is_err());
    set_stack_member(state, &AppType::Claude, "a", false)
        .await
        .unwrap();
    assert_eq!(
        state::stack(&DeviceStore::for_device(), "claude")
            .unwrap()
            .key_of("a"),
        Some(key.as_str())
    );
    set_stack_member(state, &AppType::Claude, "a", true)
        .await
        .unwrap();
    set_route(state, &AppType::Claude, "a").await.unwrap();
    assert_eq!(
        current::provider_for(&state.db, &AppType::Claude, current::Purpose::Direct)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    exit(state, &AppType::Claude).await.unwrap();
    assert!(!stack_view(state, &AppType::Claude).await.unwrap().active);
    assert_eq!(
        state::stack(&DeviceStore::for_device(), "claude")
            .unwrap()
            .members
            .len(),
        2
    );
}

#[tokio::test]
#[serial]
async fn codex_aggregation_publishes_each_model_and_sinks_window_per_provider() {
    let f = Fixture::new();
    let state = &f.state;
    for (id, window) in [("a", 128000), ("b", 256000)] {
        let row = Provider::with_id(
            id.into(),
            id.into(),
            json!({"auth":{"OPENAI_API_KEY":"test-key"},"config":format!("model_provider = \"{id}\"\nmodel = \"{id}-model\"\nmodel_context_window = {window}\n[model_providers.{id}]\nbase_url = \"https://{id}.example/v1\"\nwire_api = \"responses\"\n")}),
            None,
        );
        state.db.save_provider(&AppType::Codex, &row).unwrap();
    }
    let a = provider(state, &AppType::Codex, "a").unwrap();
    codex_direct::write_direct(state, None, &a, true, None).unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter_mode(state, &AppType::Codex, Some("a"), true)
        .await
        .unwrap();
    set_stack_member(state, &AppType::Codex, "b", true)
        .await
        .unwrap();
    let catalog: Value = serde_json::from_slice(
        &std::fs::read(crate::codex_config::get_codex_model_catalog_path()).unwrap(),
    )
    .unwrap();
    assert_eq!(catalog["models"][0]["slug"], "a-model");
    assert_eq!(catalog["models"][0]["context_window"], 128000);
    assert_eq!(catalog["models"][1]["slug"], "ccs-b/b-model");
    assert_eq!(catalog["models"][1]["context_window"], 256000);
    let config = codex_direct::read_config_text()
        .unwrap()
        .parse::<toml_edit::DocumentMut>()
        .unwrap();
    assert!(config.get("model_context_window").is_none());
    exit(state, &AppType::Codex).await.unwrap();
    let config = codex_direct::read_config_text()
        .unwrap()
        .parse::<toml_edit::DocumentMut>()
        .unwrap();
    assert_eq!(config["model_context_window"].as_integer(), Some(128000));
}

/// Claude Code 四档绑定的用例（上游 53b32e78、cb338c4b）。
mod stack_role_bindings {
    use super::*;
    use crate::mode::state::{StackRoleBindings, StackRoleTarget};
    use crate::services::provider::ProviderService;

    const SONNET_A: &str = "ccs-claude-a--claude-sonnet-4-6";
    const KIMI: &str = "ccs-claude-kimi--kimi-k3";
    const ZHIPU: &str = "ccs-claude-zhipu--glm-5.2[1m]";

    fn card(id: &str, extra: Value) -> Provider {
        let mut card = row(id);
        for (key, value) in extra.as_object().unwrap() {
            card.settings_config["env"][key] = value.clone();
        }
        card
    }

    async fn fixture(rows: &[Provider]) -> Fixture {
        let f = Fixture::new();
        for card in rows {
            f.state.db.save_provider(&AppType::Claude, card).unwrap();
        }
        claude_direct::switch_to(&f.state.db, None, &rows[0]).unwrap();
        f.state
            .db
            .set_proxy_flags_sync(&AppType::Claude, false, false)
            .unwrap();
        let mut global = f.state.db.get_global_proxy_config().await.unwrap();
        global.listen_port = 0;
        f.state.db.update_global_proxy_config(global).await.unwrap();
        f
    }

    fn rows() -> [Provider; 3] {
        [
            row("a"),
            card(
                "kimi",
                json!({ "ANTHROPIC_MODEL": "kimi-k3", "CLAUDE_CODE_MAX_CONTEXT_TOKENS": "128000" }),
            ),
            card("zhipu", json!({ "ANTHROPIC_MODEL": "glm-5.2[1M]" })),
        ]
    }

    fn target(provider_id: &str, model_id: &str) -> Option<StackRoleTarget> {
        Some(StackRoleTarget {
            provider_id: provider_id.into(),
            model_id: model_id.into(),
        })
    }

    fn live() -> Value {
        crate::config::read_json_file(&crate::config::get_claude_settings_path()).unwrap()
    }

    fn env(key: &str) -> Value {
        live()["env"][key].clone()
    }

    fn tier(role: &str) -> Value {
        env(&format!("ANTHROPIC_DEFAULT_{role}_MODEL"))
    }

    async fn enter_stack(state: &AppState, id: &str) {
        enter_mode(state, &AppType::Claude, Some(id), true)
            .await
            .unwrap();
    }

    async fn member(state: &AppState, id: &str, present: bool) {
        set_stack_member(state, &AppType::Claude, id, present)
            .await
            .unwrap();
    }

    async fn bind(state: &AppState, bindings: &StackRoleBindings) {
        set_stack_role_bindings(state, &AppType::Claude, bindings.clone())
            .await
            .unwrap();
    }

    async fn claude_view(state: &AppState) -> stack::StackView {
        stack_view(state, &AppType::Claude).await.unwrap()
    }

    fn saved() -> StackRoleBindings {
        state::stack(&DeviceStore::for_device(), "claude")
            .unwrap()
            .role_bindings
    }

    #[tokio::test]
    #[serial]
    async fn bindings_follow_selected_members_and_fall_back_safely() {
        let f = fixture(&rows()).await;
        let state = &f.state;
        enter_stack(state, "a").await;
        member(state, "kimi", true).await;
        member(state, "zhipu", true).await;

        let selected = StackRoleBindings {
            haiku: target("zhipu", ZHIPU),
            opus: target("kimi", KIMI),
            ..Default::default()
        };
        bind(state, &selected).await;
        // haiku 档也带 1M 标记：Stack id 不是 claude- 开头，不带标记会按 200K 算。
        assert_eq!(tier("HAIKU"), ZHIPU);
        assert_eq!(env("ANTHROPIC_DEFAULT_HAIKU_MODEL_NAME"), "glm-5.2");
        assert_eq!(tier("OPUS"), KIMI);
        assert_eq!(tier("SONNET"), SONNET_A);
        assert_eq!(tier("FABLE"), SONNET_A);
        assert_eq!(claude_view(state).await.role_bindings, Some(selected));

        member(state, "kimi", false).await;
        assert_eq!(claude_view(state).await.role_invalid, vec!["opus"]);
        assert_eq!(tier("OPUS"), SONNET_A);
        assert_eq!(tier("HAIKU"), ZHIPU);
        member(state, "kimi", true).await;
        assert!(claude_view(state).await.role_invalid.is_empty());
        assert_eq!(tier("OPUS"), KIMI);

        // 更换默认供应商只影响未绑定的档位，显式绑定保持目标。
        ProviderService::switch(state, AppType::Claude, "zhipu").unwrap();
        assert_eq!(tier("OPUS"), KIMI);
        assert_eq!(tier("SONNET"), ZHIPU);
        exit(state, &AppType::Claude).await.unwrap();
    }

    #[tokio::test]
    #[serial]
    async fn unbound_tiers_use_the_defaults_mapping_even_outside_its_list() {
        let mut z = card(
            "z",
            json!({
                "ANTHROPIC_MODEL": "big[1m]",
                "ANTHROPIC_DEFAULT_OPUS_MODEL": "big[1m]",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL": "small",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL_NAME": "Small",
                "CLAUDE_CODE_MAX_CONTEXT_TOKENS": "128000"
            }),
        );
        z.meta.get_or_insert_with(Default::default).stack_models =
            serde_json::from_value(json!([{ "model": "big", "oneM": true }])).unwrap();
        let [a, kimi, _] = rows();
        let f = fixture(&[z, a, kimi]).await;
        let state = &f.state;
        enter_stack(state, "z").await;

        let options = live()["modelPicker"]["options"].clone();
        assert_eq!(options.as_array().unwrap().len(), 1);
        assert_eq!(options[0]["model"], "ccs-claude-z--big[1m]");
        assert_eq!(tier("HAIKU"), "ccs-claude-z--small");
        assert_eq!(env("ANTHROPIC_DEFAULT_HAIKU_MODEL_NAME"), "Small");
        assert_eq!(tier("OPUS"), "ccs-claude-z--big[1m]");
        // 「聚合设置」里显示的默认模型就是实际写进去的。
        assert_eq!(
            serde_json::to_value(claude_view(state).await.role_defaults).unwrap(),
            json!({ "haiku": "Small", "sonnet": "big", "opus": "big", "fable": "big" })
        );
        // 列表里只有 1M 模型，窗口也要按没列出来的 haiku 写。
        assert_eq!(env(CLAUDE_MAX_CONTEXT_ENV), "128000");
        let resolved = stack::resolve(
            &state.db,
            &DeviceStore::for_device(),
            &AppType::Claude,
            "ccs-claude-z--small",
        )
        .unwrap();
        let stack::Resolved::Hit(hit) = resolved else {
            panic!("expected a hit, got {resolved:?}");
        };
        assert_eq!(
            (hit.provider.id.as_str(), hit.upstream_model.as_str()),
            ("z", "small")
        );

        // 绑定优先；绑定失效时回到这一档的映射，不是列表的第一个。
        member(state, "kimi", true).await;
        let bound = StackRoleBindings {
            haiku: target("kimi", KIMI),
            ..Default::default()
        };
        bind(state, &bound).await;
        assert_eq!(tier("HAIKU"), KIMI);
        member(state, "kimi", false).await;
        assert_eq!(tier("HAIKU"), "ccs-claude-z--small");
        exit(state, &AppType::Claude).await.unwrap();
    }

    #[tokio::test]
    #[serial]
    async fn a_renamed_model_keeps_its_invalid_binding_while_other_roles_can_change() {
        let f = fixture(&rows()).await;
        let state = &f.state;
        enter_stack(state, "a").await;
        member(state, "kimi", true).await;
        let bound = StackRoleBindings {
            opus: target("kimi", KIMI),
            ..Default::default()
        };
        bind(state, &bound).await;

        let mut kimi = provider(state, &AppType::Claude, "kimi").unwrap();
        kimi.settings_config["env"]["ANTHROPIC_MODEL"] = json!("kimi-k4");
        ProviderService::update(state, AppType::Claude, None, kimi).unwrap();
        assert_eq!(claude_view(state).await.role_invalid, vec!["opus"]);
        assert_eq!(tier("OPUS"), SONNET_A);

        let next = StackRoleBindings {
            sonnet: target("kimi", "ccs-claude-kimi--kimi-k4"),
            ..bound
        };
        bind(state, &next).await;
        let view = claude_view(state).await;
        assert_eq!(view.role_bindings, Some(next));
        assert_eq!(view.role_invalid, vec!["opus"]);
        assert_eq!(tier("SONNET"), "ccs-claude-kimi--kimi-k4");
        exit(state, &AppType::Claude).await.unwrap();
    }

    #[tokio::test]
    #[serial]
    async fn toggling_one_m_on_a_bound_model_keeps_the_binding() {
        let f = fixture(&rows()).await;
        let state = &f.state;
        enter_stack(state, "a").await;
        member(state, "kimi", true).await;
        let bound = StackRoleBindings {
            opus: target("kimi", KIMI),
            ..Default::default()
        };
        bind(state, &bound).await;

        for (model, id) in [
            ("kimi-k3[1M]", "ccs-claude-kimi--kimi-k3[1m]"),
            ("kimi-k3", KIMI),
        ] {
            let mut kimi = provider(state, &AppType::Claude, "kimi").unwrap();
            // 保存时主模型会补进各档，取消 1M 要一起改
            for key in [
                "ANTHROPIC_MODEL",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
            ] {
                kimi.settings_config["env"][key] = json!(model);
            }
            ProviderService::update(state, AppType::Claude, None, kimi).unwrap();
            assert_eq!(tier("OPUS"), id);
            let view = claude_view(state).await;
            assert!(view.role_invalid.is_empty());
            assert_eq!(view.role_bindings.unwrap().opus.unwrap().model_id, id);
        }
        exit(state, &AppType::Claude).await.unwrap();
    }

    #[tokio::test]
    #[serial]
    async fn bindings_reject_unpublished_models_and_apply_only_in_stack_mode() {
        let f = fixture(&rows()).await;
        let state = &f.state;
        let bound = StackRoleBindings {
            opus: target("kimi", KIMI),
            ..Default::default()
        };
        assert!(
            set_stack_role_bindings(state, &AppType::Claude, bound.clone())
                .await
                .is_err()
        );
        assert!(saved().is_empty());
        assert!(
            set_stack_role_bindings(state, &AppType::Codex, bound.clone())
                .await
                .is_err()
        );

        member(state, "kimi", true).await;
        bind(state, &bound).await;
        assert_eq!(saved(), bound);
        enter_mode(state, &AppType::Claude, Some("a"), false)
            .await
            .unwrap();
        assert!(!tier("OPUS").as_str().unwrap().starts_with("ccs-claude-"));
        enter_stack(state, "a").await;
        assert_eq!(tier("OPUS"), KIMI);

        let mapped = live();
        let mismatched = StackRoleBindings {
            opus: target("a", KIMI),
            ..Default::default()
        };
        assert!(set_stack_role_bindings(state, &AppType::Claude, mismatched)
            .await
            .is_err());
        assert_eq!(live(), mapped);
        assert_eq!(saved(), bound);
        exit(state, &AppType::Claude).await.unwrap();
    }
}

#[tokio::test]
#[serial]
async fn unchanged_route_contract_does_not_read_or_rewrite_client_file() {
    let f = setup();
    let state = &f.state;
    // 名字也一样：`/model` 的说明带供应商名，名字不同契约就不同（上游 2e2a59cc）。
    let mut b = row("b");
    b.name = "a".into();
    state.db.save_provider(&AppType::Claude, &b).unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("a")).await.unwrap();
    let path = crate::config::get_claude_settings_path();
    std::fs::write(&path, b"incomplete user edit").unwrap();
    set_route(state, &AppType::Claude, "b").await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"incomplete user edit");
    assert_eq!(
        stored_mode(&AppType::Claude)
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("b")
    );
    std::fs::write(path, b"{}").unwrap();
    exit(state, &AppType::Claude).await.unwrap();
}

#[tokio::test]
#[serial]
async fn detach_and_startup_restore_aggregation_without_changing_direct() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter_mode(state, &AppType::Claude, Some("b"), true)
        .await
        .unwrap();
    set_stack_member(state, &AppType::Claude, "a", true)
        .await
        .unwrap();
    detach_all(state).await.unwrap();
    let mode = stored_mode(&AppType::Claude).unwrap();
    assert!(mode.is_proxy());
    assert!(!mode.attached);
    assert!(!state.proxy_service.is_running().await);
    assert!(startup(state).await.is_empty());
    assert!(stored_mode(&AppType::Claude).unwrap().attached);
    assert!(stack_view(state, &AppType::Claude).await.unwrap().active);
    assert_eq!(
        current::provider_for(&state.db, &AppType::Claude, current::Purpose::Direct)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    exit(state, &AppType::Claude).await.unwrap();
}

#[tokio::test]
#[serial]
async fn startup_failure_is_visible_until_mode_is_successfully_restored() {
    let f = setup();
    let state = &f.state;
    let occupied = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state
        .db
        .update_global_proxy_config(global.clone())
        .await
        .unwrap();
    enter(state, &AppType::Claude, Some("b")).await.unwrap();
    detach_all(state).await.unwrap();
    global.listen_port = occupied.local_addr().unwrap().port();
    state
        .db
        .update_global_proxy_config(global.clone())
        .await
        .unwrap();
    assert!(!startup(state).await.is_empty());
    let view = view(state, &AppType::Claude).await.unwrap();
    assert!(view.startup_error.is_some());
    assert!(!view.attached);
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("b")).await.unwrap();
    assert!(super::view(state, &AppType::Claude)
        .await
        .unwrap()
        .startup_error
        .is_none());
    exit(state, &AppType::Claude).await.unwrap();
}

#[tokio::test]
#[serial]
async fn failover_updates_route_only_and_late_results_cannot_replace_aggregation_default() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("a")).await.unwrap();
    let app = AppType::Claude;
    let mut config = state.db.get_proxy_config_for_app(&app).await.unwrap();
    config.auto_failover_enabled = true;
    state.db.update_proxy_config_for_app(config).await.unwrap();
    let revision = state.db.route_revision(&app);
    let manager = crate::proxy::failover_switch::FailoverSwitchManager::new(state.db.clone());
    assert!(manager
        .try_switch("claude", "b", "b", revision)
        .await
        .unwrap());
    assert_eq!(
        state
            .db
            .get_current_provider(&AppType::Claude)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    assert_eq!(
        stored_mode(&AppType::Claude)
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("b")
    );
    assert!(
        crate::services::provider::ProviderService::delete(state, AppType::Claude, "b").is_err()
    );
    enter_mode(state, &AppType::Claude, Some("a"), true)
        .await
        .unwrap();
    let revision = state.db.route_revision(&app);
    assert!(!manager
        .try_switch("claude", "b", "b", revision)
        .await
        .unwrap());
    assert_eq!(
        stored_mode(&AppType::Claude)
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("a")
    );
    exit(state, &AppType::Claude).await.unwrap();
    let revision = state.db.route_revision(&app);
    assert!(!manager
        .try_switch("claude", "b", "b", revision)
        .await
        .unwrap());
}

/// 上游 e8eb86d3：请求开始后路由被手动改过、或故障转移被关掉，旧请求的故障转移结果
/// 不再覆盖手选路由；新请求（新版本号、故障转移开着）仍能写回。
#[tokio::test]
#[serial]
async fn stale_failover_results_cannot_override_a_manual_route_or_a_disabled_toggle() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    let app = AppType::Claude;
    state.db.save_provider(&app, &row("c")).unwrap();
    enter(state, &app, Some("a")).await.unwrap();
    let mut config = state.db.get_proxy_config_for_app(&app).await.unwrap();
    config.auto_failover_enabled = true;
    state.db.update_proxy_config_for_app(config).await.unwrap();
    let manager = crate::proxy::failover_switch::FailoverSwitchManager::new(state.db.clone());
    let route = || stored_mode(&AppType::Claude).unwrap().proxy_route;

    // 旧请求开始之后手动换了路由：它的结果作废，路由保持手选的那家
    let stale = state.db.route_revision(&app);
    set_route(state, &app, "c").await.unwrap();
    let before = state.db.route_revision(&app);
    assert_ne!(before, stale);
    assert_eq!(route().as_deref(), Some("c"));
    assert!(!manager.try_switch("claude", "b", "b", stale).await.unwrap());
    assert_eq!(route().as_deref(), Some("c"));

    // 关掉故障转移：开关变化本身让版本号前进，旧结果作废；新取的版本号也因开关已关而不写回
    let mut config = state.db.get_proxy_config_for_app(&app).await.unwrap();
    config.auto_failover_enabled = false;
    state.db.update_proxy_config_for_app(config).await.unwrap();
    assert_ne!(state.db.route_revision(&app), before);
    assert!(!manager
        .try_switch("claude", "b", "b", before)
        .await
        .unwrap());
    let current = state.db.route_revision(&app);
    assert!(!manager
        .try_switch("claude", "b", "b", current)
        .await
        .unwrap());
    assert_eq!(route().as_deref(), Some("c"));

    // 重新打开后，新请求的结果照常写回
    let mut config = state.db.get_proxy_config_for_app(&app).await.unwrap();
    config.auto_failover_enabled = true;
    state.db.update_proxy_config_for_app(config).await.unwrap();
    let fresh = state.db.route_revision(&app);
    assert!(manager.try_switch("claude", "b", "b", fresh).await.unwrap());
    assert_eq!(route().as_deref(), Some("b"));
    exit(state, &app).await.unwrap();
}

#[tokio::test]
#[serial]
async fn editing_aggregation_route_commits_global_edits_and_contract_together() {
    use crate::services::provider::{
        claude_editor::{ConflictPolicy, EditorSave},
        ProviderService,
    };
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter_mode(state, &AppType::Claude, Some("b"), true)
        .await
        .unwrap();
    let before = provider(state, &AppType::Claude, "b").unwrap();
    let base = ProviderService::claude_editor_view(state, &before.settings_config)
        .unwrap()
        .settings;
    let mut changed = before.clone();
    changed.settings_config = base.clone();
    changed.settings_config["env"]["ANTHROPIC_MODEL"] = json!("new-model");
    changed.settings_config["theme"] = json!("mine");
    let path = crate::config::get_claude_settings_path();
    let mut external: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    external["theme"] = json!("theirs");
    std::fs::write(&path, serde_json::to_vec(&external).unwrap()).unwrap();
    let mode_before = stored_mode(&AppType::Claude).unwrap();
    let err = ProviderService::save_claude(
        state,
        changed.clone(),
        Some(EditorSave {
            base: base.clone(),
            on_conflict: ConflictPolicy::Refuse,
        }),
        false,
    )
    .unwrap_err();
    assert!(err.to_string().contains("LIVE_EDIT_CONFLICT"));
    assert_eq!(
        provider(state, &AppType::Claude, "b")
            .unwrap()
            .settings_config,
        before.settings_config
    );
    assert_eq!(stored_mode(&AppType::Claude).unwrap(), mode_before);
    ProviderService::save_claude(
        state,
        changed,
        Some(EditorSave {
            base,
            on_conflict: ConflictPolicy::KeepMine,
        }),
        false,
    )
    .unwrap();
    let live: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(live["theme"], "mine");
    assert_eq!(
        live["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"],
        "ccs-claude-b--new-model"
    );
    // 聚合模型经 `/model` 菜单列出，不再打开网关模型发现（上游 9ec89fe8）。
    assert!(live["env"]
        .get("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY")
        .is_none());
    assert_eq!(live["modelPicker"]["replaceBuiltInOptions"], true);
    assert_eq!(
        live["modelPicker"]["options"][0]["model"],
        "ccs-claude-b--new-model"
    );
    assert_eq!(
        state
            .db
            .get_current_provider(&AppType::Claude)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    assert!(state
        .db
        .get_live_backup(&AppType::Claude)
        .await
        .unwrap()
        .is_none());
    exit(state, &AppType::Claude).await.unwrap();
}

#[tokio::test]
#[serial]
async fn provider_switch_in_proxy_mode_changes_route_without_replacing_direct() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("a")).await.unwrap();
    crate::services::provider::ProviderService::switch(state, AppType::Claude, "b").unwrap();
    assert_eq!(
        stored_mode(&AppType::Claude)
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("b")
    );
    assert_eq!(
        state
            .db
            .get_current_provider(&AppType::Claude)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    exit(state, &AppType::Claude).await.unwrap();
}

/// 代理模式下不能切到官方供应商：经代理访问官方 API 可能导致账号被封。拒绝时路由和
/// 客户端文件都保持原样（迁自上游 eaa1fffa）。
#[tokio::test]
#[serial]
async fn proxy_mode_refuses_an_official_provider_and_keeps_the_route() {
    let f = setup();
    let state = &f.state;
    let mut official = row("official");
    official.category = Some("official".to_string());
    state.db.save_provider(&AppType::Claude, &official).unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("a")).await.unwrap();
    crate::services::provider::claude_direct::settle_tombstones();
    let path = crate::config::get_claude_settings_path();
    let before = std::fs::read(&path).unwrap();

    let err =
        crate::services::provider::ProviderService::switch(state, AppType::Claude, "official")
            .expect_err("an official provider is refused in proxy mode");

    // Web 的路由模式由模式控制器拒绝（`该官方供应商不支持本地路由`），上游是
    // `switch.official_blocked_by_proxy`；要守的是拒绝本身和路由、文件不变。
    assert!(err.to_string().contains("官方供应商"), "{err:?}");
    assert_eq!(
        stored_mode(&AppType::Claude)
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("a")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    exit(state, &AppType::Claude).await.unwrap();
}

#[tokio::test]
#[serial]
async fn codex_member_editor_conflict_keeps_catalog_and_success_republishes_member() {
    use crate::services::provider::{
        claude_editor::{ConflictPolicy, EditorSave},
        ProviderService,
    };
    let f = Fixture::new();
    let state = &f.state;
    for id in ["a", "b"] {
        let row = Provider::with_id(
            id.into(),
            id.into(),
            json!({"auth":{"OPENAI_API_KEY":"test-key"}, "config":format!("model_provider = '{id}'\nmodel = '{id}-model'\n[model_providers.{id}]\nbase_url = 'https://{id}.example/v1'\nwire_api = 'responses'\n")}),
            None,
        );
        state.db.save_provider(&AppType::Codex, &row).unwrap();
    }
    let a = provider(state, &AppType::Codex, "a").unwrap();
    codex_direct::write_direct(state, None, &a, true, None).unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter_mode(state, &AppType::Codex, Some("a"), true)
        .await
        .unwrap();
    set_stack_member(state, &AppType::Codex, "b", true)
        .await
        .unwrap();
    let old = provider(state, &AppType::Codex, "b").unwrap();
    let base = ProviderService::codex_editor_view(state, &old.settings_config, None)
        .unwrap()
        .settings;
    let mut edited = old.clone();
    edited.settings_config = base.clone();
    edited.settings_config["config"] = json!(format!(
        "personality = 'mine'\n{}",
        base["config"].as_str().unwrap().replace("b-model", "b-new")
    ));
    let config_path = crate::codex_config::get_codex_config_path();
    let external = format!(
        "personality = 'theirs'\n{}",
        std::fs::read_to_string(&config_path).unwrap()
    );
    std::fs::write(&config_path, &external).unwrap();
    let catalog_path = crate::codex_config::get_codex_model_catalog_path();
    let old_catalog = std::fs::read(&catalog_path).unwrap();
    assert!(ProviderService::save_codex(
        state,
        edited.clone(),
        Some(EditorSave {
            base: base.clone(),
            on_conflict: ConflictPolicy::Refuse
        }),
        false
    )
    .unwrap_err()
    .to_string()
    .contains("LIVE_EDIT_CONFLICT"));
    assert_eq!(std::fs::read(&catalog_path).unwrap(), old_catalog);
    assert_eq!(std::fs::read_to_string(&config_path).unwrap(), external);
    assert_eq!(
        provider(state, &AppType::Codex, "b")
            .unwrap()
            .settings_config,
        old.settings_config
    );
    ProviderService::save_codex(
        state,
        edited,
        Some(EditorSave {
            base,
            on_conflict: ConflictPolicy::KeepMine,
        }),
        false,
    )
    .unwrap();
    let catalog: Value = serde_json::from_slice(&std::fs::read(&catalog_path).unwrap()).unwrap();
    assert!(catalog["models"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["slug"] == "ccs-b/b-new"));
    assert!(std::fs::read_to_string(config_path)
        .unwrap()
        .contains("personality = 'mine'"));
    ProviderService::sync_current_provider_for_app(state, AppType::Codex).unwrap();
    assert!(state
        .db
        .get_live_backup(&AppType::Codex)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        state
            .db
            .get_current_provider(&AppType::Codex)
            .unwrap()
            .as_deref(),
        Some("a")
    );
    exit(state, &AppType::Codex).await.unwrap();
}

#[tokio::test]
#[serial]
async fn gemini_and_grok_editors_keep_proxy_contract_while_updating_globals() {
    use crate::services::provider::{
        claude_editor::{ConflictPolicy, EditorSave},
        ProviderService,
    };
    let f = Fixture::new();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    for app in [AppType::Gemini, AppType::GrokBuild] {
        for id in ["a", "b"] {
            let settings = if app == AppType::Gemini {
                json!({"env":{"GEMINI_API_KEY":format!("{id}-key"),"GOOGLE_GEMINI_BASE_URL":format!("https://{id}.example")},"config":{"model":{"name":"gemini-test"}}})
            } else {
                json!({"config":format!("[models]\ndefault = '{id}'\n[model.{id}]\nmodel = 'grok-4.5'\nbase_url = 'https://{id}.example/v1'\napi_key = '{id}-key'\nname = '{id}'\napi_backend = 'responses'\ncontext_window = 500000\n")})
            };
            state
                .db
                .save_provider(
                    &app,
                    &Provider::with_id(id.into(), id.into(), settings, None),
                )
                .unwrap();
        }
        ProviderService::switch(state, app.clone(), "a").unwrap();
        enter(state, &app, Some("b")).await.unwrap();
        let mut edited = provider(state, &app, "b").unwrap();
        let base = if app == AppType::Gemini {
            ProviderService::gemini_editor_view(state, &edited.settings_config, None)
                .unwrap()
                .settings
        } else {
            ProviderService::grok_editor_view(state, &edited.settings_config, None)
                .unwrap()
                .settings
        };
        edited.settings_config = base.clone();
        if app == AppType::Gemini {
            edited.settings_config["config"]["ui"] = json!({"theme":"mine"});
            edited.settings_config["config"]["model"]["name"] = json!("gemini-new");
            ProviderService::save_gemini(
                state,
                edited,
                Some(EditorSave {
                    base,
                    on_conflict: ConflictPolicy::Refuse,
                }),
                false,
            )
            .unwrap();
            let live: Value =
                crate::config::read_json_file(&crate::gemini_config::get_gemini_settings_path())
                    .unwrap();
            assert_eq!(live["ui"]["theme"], "mine");
            assert_eq!(live["model"]["name"], "gemini-new");
            assert!(
                std::fs::read_to_string(crate::gemini_config::get_gemini_env_path())
                    .unwrap()
                    .contains(PROXY_TOKEN_PLACEHOLDER)
            );
        } else {
            edited.settings_config["config"] = json!(format!(
                "personality = 'mine'\n{}",
                base["config"]
                    .as_str()
                    .unwrap()
                    .replace("grok-4.5", "grok-new")
            ));
            ProviderService::save_grok(
                state,
                edited,
                Some(EditorSave {
                    base,
                    on_conflict: ConflictPolicy::Refuse,
                }),
                false,
            )
            .unwrap();
            let live = std::fs::read_to_string(crate::grok_config::get_grok_config_path()).unwrap();
            assert!(live.contains("personality = 'mine'"));
            assert!(live.contains(PROXY_TOKEN_PLACEHOLDER));
            assert!(live.contains("grok-new"));
        }
        ProviderService::sync_current_provider_for_app(state, app.clone()).unwrap();
        assert_eq!(ProviderService::current(state, app.clone()).unwrap(), "b");
        assert_eq!(
            state.db.get_current_provider(&app).unwrap().as_deref(),
            Some("a")
        );
        assert!(state.db.get_live_backup(&app).await.unwrap().is_none());
        exit(state, &app).await.unwrap();
    }
}

#[tokio::test]
#[serial]
async fn service_restart_failure_restores_listener_and_preserves_per_app_config() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("b")).await.unwrap();
    let previous = state.proxy_service.get_status().await.unwrap();
    let client_before = std::fs::read(crate::config::get_claude_settings_path()).unwrap();
    let mut per_app = state
        .db
        .get_proxy_config_for_app(&AppType::Claude)
        .await
        .unwrap();
    per_app.max_retries = 7;
    per_app.streaming_idle_timeout = 239;
    state.db.update_proxy_config_for_app(per_app).await.unwrap();
    let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut proposed = state.db.get_global_proxy_config().await.unwrap();
    proposed.listen_address = "127.0.0.1".into();
    proposed.listen_port = blocker.local_addr().unwrap().port();
    assert!(configure_service(state, proposed, true)
        .await
        .unwrap_err()
        .to_string()
        .contains("已恢复原配置"));
    let restored = state.proxy_service.get_status().await.unwrap();
    assert!(restored.running);
    assert_eq!(restored.port, previous.port);
    assert_eq!(
        std::fs::read(crate::config::get_claude_settings_path()).unwrap(),
        client_before
    );
    let per_app = state
        .db
        .get_proxy_config_for_app(&AppType::Claude)
        .await
        .unwrap();
    assert_eq!(per_app.max_retries, 7);
    assert_eq!(per_app.streaming_idle_timeout, 239);
    let global = state.db.get_global_proxy_config().await.unwrap();
    assert_eq!(global.listen_port, 0);
    configure_service(state, global, true).await.unwrap();
    assert!(state.proxy_service.is_running().await);
    let live: Value =
        crate::config::read_json_file(&crate::config::get_claude_settings_path()).unwrap();
    let status = state.proxy_service.get_status().await.unwrap();
    assert_eq!(
        live["env"]["ANTHROPIC_BASE_URL"],
        origin(&status.address, status.port)
    );
    let view = view(state, &AppType::Claude).await.unwrap();
    assert_eq!(view.mode, "routing");
    assert_eq!(view.direct_provider_id.as_deref(), Some("a"));
    assert_eq!(view.route_provider_id.as_deref(), Some("b"));
    exit_all(state).await.unwrap();
    assert!(!state.proxy_service.is_running().await);
    assert_eq!(view_for_test(state).await, "direct");
}

async fn view_for_test(state: &AppState) -> &'static str {
    view(state, &AppType::Claude).await.unwrap().mode
}

#[tokio::test]
#[serial]
async fn official_codex_routing_keeps_history_bucket_and_detects_only_our_proxy() {
    use crate::services::provider::{codex_official_models as models, ProviderService};
    struct ResetModels;
    impl Drop for ResetModels {
        fn drop(&mut self) {
            models::reset_test_env();
        }
    }
    let _reset = ResetModels;
    models::set_test_env(models::Env {
        codex_version: Box::new(|| None),
        fetch: Box::new(|_, _, _| panic!("no external model requests in this test")),
        bundled: Box::new(|| Err(models::BundledSkip::NoCli)),
        keychain: Box::new(|| crate::services::subscription::CodexKeychainLogin::Missing),
        now: Box::new(|| 0),
    });
    for unified in [false, true] {
        let f = Fixture::new();
        let state = &f.state;
        let mut settings = get_settings();
        settings.unify_codex_session_history = unified;
        update_settings(settings).unwrap();
        let mut global = state.db.get_global_proxy_config().await.unwrap();
        global.listen_port = 0;
        state.db.update_global_proxy_config(global).await.unwrap();
        let mut official = Provider::with_id(
            "official".into(),
            "OpenAI".into(),
            json!({"auth":{},"config":"model = 'gpt-5.4'\n"}),
            None,
        );
        official.category = Some("official".into());
        state.db.save_provider(&AppType::Codex, &official).unwrap();
        ProviderService::switch(state, AppType::Codex, "official").unwrap();
        let path = crate::codex_config::get_codex_config_path();
        let selector = || {
            let text = std::fs::read_to_string(&path).unwrap();
            let doc: toml::Table = toml::from_str(&text).unwrap();
            doc.get("model_provider")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        };
        let bucket = selector();
        assert_eq!(
            bucket.as_deref(),
            if unified { Some("custom") } else { None }
        );
        enter(state, &AppType::Codex, Some("official"))
            .await
            .unwrap();
        assert_eq!(selector(), bucket);
        assert!(state
            .proxy_service
            .detect_takeover_in_live_config_for_app(&AppType::Codex));
        exit(state, &AppType::Codex).await.unwrap();
        assert_eq!(selector(), bucket);
        assert!(!state
            .proxy_service
            .detect_takeover_in_live_config_for_app(&AppType::Codex));
        let mut global = state.db.get_global_proxy_config().await.unwrap();
        global.listen_port = 15721;
        state.db.update_global_proxy_config(global).await.unwrap();
        for (url, expected) in [
            ("http://127.0.0.1:15721/v1", true),
            ("http://127.0.0.1:10531/v1", false),
        ] {
            assert_eq!(
                codex_direct::routes_official_to_proxy(
                    &state.db,
                    &format!("openai_base_url = '{url}'\n")
                ),
                expected
            );
        }
    }
}

fn codex_login_on_disk() -> Option<Value> {
    std::fs::read(crate::codex_config::get_codex_auth_path())
        .ok()
        .map(|bytes| serde_json::from_slice(&bytes).unwrap())
}

fn chatgpt_login(account: &str) -> Value {
    json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "tokens": {
            "id_token": crate::codex_config::test_codex_id_token(&format!("user-{account}")),
            "access_token": format!("access-{account}"),
            "refresh_token": format!("refresh-{account}"),
            "account_id": account,
        }
    })
}

/// 直连指针在第三方卡上：退出 CC Switch 的分离不暂存登录，重启接上后登录还在；真正退出
/// 路由仍按保留登录开关走。Codex 桌面版续会话要 ChatGPT 登录（上游 6c36d68a，#8431）。
#[tokio::test]
#[serial]
async fn codex_detaching_and_attaching_keep_the_login_next_to_a_third_party_route() {
    let f = Fixture::new();
    let state = &f.state;
    let mut settings = get_settings();
    settings.preserve_codex_official_auth_on_switch = false;
    update_settings(settings).unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();

    let row = Provider::with_id(
        "a".into(),
        "a".into(),
        json!({"auth":{"OPENAI_API_KEY":"test-key"},"config":"model_provider = \"a\"\nmodel = \"a-model\"\n[model_providers.a]\nbase_url = \"https://a.example/v1\"\nwire_api = \"responses\"\n"}),
        None,
    );
    state.db.save_provider(&AppType::Codex, &row).unwrap();
    // 直连到第三方前 auth.json 里的登录被暂存走（保留开关关着）。
    let path = crate::codex_config::get_codex_auth_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, chatgpt_login("acct").to_string()).unwrap();
    codex_direct::write_direct(state, None, &row, true, None).unwrap();
    assert_eq!(
        codex_login_on_disk(),
        None,
        "stashed next to a third-party card"
    );

    // 进入代理：把最近暂存的登录还回去。
    enter(state, &AppType::Codex, Some("a")).await.unwrap();
    assert_eq!(codex_login_on_disk(), Some(chatgpt_login("acct")));

    detach_all(state).await.unwrap();
    assert!(!stored_mode(&AppType::Codex).unwrap().attached);
    assert_eq!(
        codex_login_on_disk(),
        Some(chatgpt_login("acct")),
        "detaching keeps the login"
    );
    assert!(startup(state).await.is_empty());
    assert!(stored_mode(&AppType::Codex).unwrap().attached);
    assert_eq!(codex_login_on_disk(), Some(chatgpt_login("acct")));

    // 只还一次：在 Codex 里登出后重新接上，不会又被登上。
    std::fs::remove_file(&path).unwrap();
    detach_all(state).await.unwrap();
    assert!(startup(state).await.is_empty());
    assert_eq!(codex_login_on_disk(), None, "logging out sticks");

    std::fs::write(&path, chatgpt_login("acct").to_string()).unwrap();
    exit(state, &AppType::Codex).await.unwrap();
    assert_eq!(
        codex_login_on_disk(),
        None,
        "a real exit follows the setting"
    );
}

/// 本机有 ChatGPT 登录时第三方路由也写成内置 openai（和官方路由同一个会话组，Codex 0.167
/// 起 provider 不一致的会话只读），第三方的 Key 不进客户端文件；没有登录就退回 custom 表
/// （上游 905c9148）。
#[tokio::test]
#[serial]
async fn codex_third_party_route_uses_the_built_in_openai_bucket_while_logged_in() {
    let f = Fixture::new();
    let state = &f.state;
    let mut settings = get_settings();
    settings.preserve_codex_official_auth_on_switch = true;
    update_settings(settings).unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    let a = codex_native_row("a", "", "");
    let b = codex_native_row("b", "", "");
    state.db.save_provider(&AppType::Codex, &a).unwrap();
    state.db.save_provider(&AppType::Codex, &b).unwrap();
    let auth_path = crate::codex_config::get_codex_auth_path();
    std::fs::create_dir_all(auth_path.parent().unwrap()).unwrap();
    std::fs::write(&auth_path, chatgpt_login("acct").to_string()).unwrap();
    codex_direct::write_direct(state, None, &a, true, None).unwrap();

    enter(state, &AppType::Codex, Some("a")).await.unwrap();
    let text = codex_direct::read_config_text().unwrap();
    let doc = codex_doc();
    assert!(doc.get("model_provider").is_none(), "{text}");
    assert!(
        doc["openai_base_url"]
            .as_str()
            .is_some_and(|url| url.starts_with("http://127.0.0.1:")),
        "{text}"
    );
    assert!(!text.contains("test-key"), "{text}");
    assert_eq!(codex_login_on_disk(), Some(chatgpt_login("acct")));

    // 在 Codex 里登出后换路由：内置 openai 没有登录会卡在登录页，退回 custom 表。
    std::fs::remove_file(&auth_path).unwrap();
    set_route(state, &AppType::Codex, "b").await.unwrap();
    let text = codex_direct::read_config_text().unwrap();
    let doc = codex_doc();
    assert_eq!(doc["model_provider"].as_str(), Some("custom"), "{text}");
    assert!(doc.get("openai_base_url").is_none(), "{text}");
    assert_eq!(
        doc["model_providers"]["custom"]["requires_openai_auth"].as_bool(),
        Some(false),
        "{text}"
    );
    assert_eq!(
        doc["model_providers"]["custom"]["experimental_bearer_token"].as_str(),
        Some(PROXY_TOKEN_PLACEHOLDER)
    );
    exit(state, &AppType::Codex).await.unwrap();
}

/// 有登录也仍写 custom 表的两种情况：统一会话历史开着（本来全在 custom 组），行里写了
/// 内置 openai 表达不了的客户端设置（流空闲超时等，Codex 只认 provider 表上的）。
#[tokio::test]
#[serial]
async fn codex_third_party_route_keeps_the_custom_table_when_openai_cannot_carry_it() {
    for (unified, table_extra) in [(true, ""), (false, "stream_idle_timeout_ms = 900000\n")] {
        let f = Fixture::new();
        let state = &f.state;
        let mut settings = get_settings();
        settings.preserve_codex_official_auth_on_switch = true;
        settings.unify_codex_session_history = unified;
        update_settings(settings).unwrap();
        let mut global = state.db.get_global_proxy_config().await.unwrap();
        global.listen_port = 0;
        state.db.update_global_proxy_config(global).await.unwrap();
        let row = codex_native_row("a", "", table_extra);
        state.db.save_provider(&AppType::Codex, &row).unwrap();
        let auth_path = crate::codex_config::get_codex_auth_path();
        std::fs::create_dir_all(auth_path.parent().unwrap()).unwrap();
        std::fs::write(&auth_path, chatgpt_login("acct").to_string()).unwrap();
        codex_direct::write_direct(state, None, &row, true, None).unwrap();

        enter(state, &AppType::Codex, Some("a")).await.unwrap();
        let text = codex_direct::read_config_text().unwrap();
        let doc = codex_doc();
        assert_eq!(
            doc.get("model_provider").and_then(|v| v.as_str()),
            Some("custom"),
            "unified={unified}: {text}"
        );
        assert!(doc.get("openai_base_url").is_none(), "{text}");
        let table = &doc["model_providers"]["custom"];
        assert_eq!(
            table["requires_openai_auth"].as_bool(),
            Some(true),
            "{text}"
        );
        if !table_extra.is_empty() {
            assert_eq!(table["stream_idle_timeout_ms"].as_integer(), Some(900000));
        }
        exit(state, &AppType::Codex).await.unwrap();
    }
}

/// 暂停使用官方登录：官方路由和第三方路由都写成不要求登录的 custom 表（Codex 不按官方
/// 额度锁发送键），登录留在 auth.json；关掉后回到内置 openai 的写法（上游 b0e452ff）。
#[tokio::test]
#[serial]
async fn codex_paused_official_login_writes_a_login_free_custom_table() {
    let f = Fixture::new();
    let state = &f.state;
    let set_paused = |paused: bool| {
        let mut settings = get_settings();
        settings.preserve_codex_official_auth_on_switch = true;
        settings.codex_proxy_without_official_login = paused;
        update_settings(settings).unwrap();
    };
    set_paused(false);
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    let mut official = Provider::with_id(
        "official".into(),
        "OpenAI".into(),
        json!({"auth":{},"config":"model = 'gpt-5.4'\n"}),
        None,
    );
    official.category = Some("official".into());
    state.db.save_provider(&AppType::Codex, &official).unwrap();
    state
        .db
        .save_provider(&AppType::Codex, &codex_native_row("a", "", ""))
        .unwrap();
    let auth_path = crate::codex_config::get_codex_auth_path();
    std::fs::create_dir_all(auth_path.parent().unwrap()).unwrap();
    std::fs::write(&auth_path, chatgpt_login("acct").to_string()).unwrap();
    crate::services::provider::ProviderService::switch(state, AppType::Codex, "official").unwrap();
    enter(state, &AppType::Codex, Some("official"))
        .await
        .unwrap();
    assert!(
        codex_doc().get("openai_base_url").is_some(),
        "{}",
        codex_direct::read_config_text().unwrap()
    );

    set_paused(true);
    resync_codex_proxy(state).await.expect("pause");
    for route in ["official", "a"] {
        if route == "a" {
            set_route(state, &AppType::Codex, "a").await.unwrap();
        }
        let text = codex_direct::read_config_text().unwrap();
        let doc = codex_doc();
        assert_eq!(
            doc["model_provider"].as_str(),
            Some("custom"),
            "{route}: {text}"
        );
        assert!(doc.get("openai_base_url").is_none(), "{text}");
        let table = &doc["model_providers"]["custom"];
        assert_ne!(
            table
                .get("requires_openai_auth")
                .and_then(|value| value.as_bool()),
            Some(true),
            "{route}: {text}"
        );
        assert_eq!(
            table["experimental_bearer_token"].as_str(),
            Some(PROXY_TOKEN_PLACEHOLDER)
        );
        assert_eq!(codex_login_on_disk(), Some(chatgpt_login("acct")));
    }

    set_paused(false);
    resync_codex_proxy(state).await.expect("resume");
    let doc = codex_doc();
    assert!(doc.get("model_provider").is_none(), "{doc}");
    assert!(doc.get("openai_base_url").is_some(), "{doc}");
    exit(state, &AppType::Codex).await.unwrap();
}

/// CC Switch 建的第三方卡（预设、表单、深链接都写成 custom）。
fn codex_native_row(id: &str, extra: &str, table_extra: &str) -> Provider {
    Provider::with_id(
        id.into(),
        id.into(),
        json!({"auth":{"OPENAI_API_KEY":"test-key"},"config":format!("model_provider = \"custom\"\nmodel = \"{id}-model\"\n{extra}[model_providers.custom]\nname = \"{id}\"\nbase_url = \"https://{id}.example/v1\"\nwire_api = \"responses\"\n{table_extra}")}),
        None,
    )
}

/// 一家路由 + 一家 Stack 成员的 Codex 聚合，监听端口随机。
async fn codex_stack_fixture(route: Provider) -> Fixture {
    let f = Fixture::new();
    let state = &f.state;
    state.db.save_provider(&AppType::Codex, &route).unwrap();
    state
        .db
        .save_provider(&AppType::Codex, &codex_native_row("b", "", ""))
        .unwrap();
    codex_direct::write_direct(state, None, &route, true, None).unwrap();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    f
}

fn codex_doc() -> toml_edit::DocumentMut {
    codex_direct::read_config_text()
        .unwrap()
        .parse::<toml_edit::DocumentMut>()
        .unwrap()
}

fn codex_catalog_rows() -> Vec<Value> {
    serde_json::from_slice::<Value>(
        &std::fs::read(crate::codex_config::get_codex_model_catalog_path()).unwrap(),
    )
    .unwrap()["models"]
        .as_array()
        .unwrap()
        .clone()
}

fn agents_of(doc: &toml_edit::DocumentMut) -> (Option<String>, Option<String>, Option<i64>) {
    let text = |key: &str| {
        doc.get("agents")
            .and_then(|agents| agents.get(key))
            .and_then(|item| item.as_str())
            .map(str::to_string)
    };
    (
        text("default_subagent_model"),
        text("default_subagent_reasoning_effort"),
        doc.get("agents")
            .and_then(|agents| agents.get("max_threads"))
            .and_then(|item| item.as_integer()),
    )
}

/// 子代理模型：路由模式照写路由那家的；聚合模式不写行里的（子代理跟随主模型），改写聚合
/// 设置里选的、按合并目录校验过的那个，`[agents]` 里用户自己的设置不动。经典子 agent 工具
/// 默认开，自动审批模型写进合并目录的每一行；设置变了立即重写，退出后恢复路由那家的。
#[tokio::test]
#[serial]
async fn codex_stack_settings_drive_subagents_classic_tools_and_auto_review() {
    let route = codex_native_row(
        "a",
        "[agents]\ndefault_subagent_model = \"a-mini\"\ndefault_subagent_reasoning_effort = \"low\"\n",
        "",
    );
    let f = codex_stack_fixture(route).await;
    let state = &f.state;
    // 用户自己写在 live 里的 [agents] 设置。
    let mut doc = codex_doc();
    doc["agents"]["max_threads"] = toml_edit::value(4);
    std::fs::write(
        crate::codex_config::get_codex_config_path(),
        doc.to_string(),
    )
    .unwrap();
    let routed = (Some("a-mini".to_string()), Some("low".to_string()), Some(4));

    enter(state, &AppType::Codex, Some("a")).await.unwrap();
    assert_eq!(agents_of(&codex_doc()), routed);
    exit(state, &AppType::Codex).await.unwrap();

    enter_mode(state, &AppType::Codex, Some("a"), true)
        .await
        .unwrap();
    set_stack_member(state, &AppType::Codex, "b", true)
        .await
        .unwrap();
    assert_eq!(agents_of(&codex_doc()), (None, None, Some(4)));
    // 经典子 agent 工具默认开：每一行都写 v1。
    let rows = codex_catalog_rows();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["multi_agent_version"] == "v1"));

    // 子代理下拉列出 Stack 成员发布的模型。
    let view = stack_view(state, &AppType::Codex).await.unwrap();
    let choice = view
        .subagent_models
        .iter()
        .find(|model| model.id == "ccs-b/b-model")
        .expect("member model offered");
    let effort = choice.efforts.first().cloned();

    let before = get_settings();
    let mut settings = before.clone();
    settings.codex_stack_classic_tools = false;
    settings.codex_stack_subagent_model = Some("ccs-b/b-model".into());
    settings.codex_stack_subagent_reasoning_effort = effort.clone().or(Some("high".into()));
    settings.codex_stack_auto_review_model = Some("ccs-b/b-model".into());
    update_settings(settings).unwrap();
    crate::commands::resync_codex_stack_settings(state, &before)
        .await
        .unwrap();
    let (model, written_effort, threads) = agents_of(&codex_doc());
    assert_eq!(model.as_deref(), Some("ccs-b/b-model"));
    assert_eq!(written_effort, effort, "只写这个模型支持的档位");
    assert_eq!(threads, Some(4));
    let rows = codex_catalog_rows();
    assert!(rows.iter().all(|row| row["multi_agent_version"] != "v1"));
    assert!(rows
        .iter()
        .all(|row| row["auto_review_model_override"] == "ccs-b/b-model"));

    // 不在合并目录里的模型不写：子代理跟随主模型，审批用 Codex 的默认。
    let before = get_settings();
    let mut settings = before.clone();
    settings.codex_stack_subagent_model = Some("ccs-gone/x".into());
    settings.codex_stack_auto_review_model = Some("ccs-gone/x".into());
    update_settings(settings).unwrap();
    crate::commands::resync_codex_stack_settings(state, &before)
        .await
        .unwrap();
    assert_eq!(agents_of(&codex_doc()), (None, None, Some(4)));
    assert!(codex_catalog_rows()
        .iter()
        .all(|row| row.get("auto_review_model_override").is_none()));

    exit(state, &AppType::Codex).await.unwrap();
    assert_eq!(agents_of(&codex_doc()), routed);
}

/// 官方默认供应商的原生模型可以当子代理（上游 #8776）；默认换成第三方后，同名的第三方模型
/// 不能顶替，选择本身留着，换回官方后重新生效。
#[tokio::test]
#[serial]
async fn codex_stack_subagents_can_use_the_official_default_provider() {
    use crate::services::provider::codex_official_models as models;
    use crate::services::subscription::CodexKeychainLogin;
    struct ResetModels;
    impl Drop for ResetModels {
        fn drop(&mut self) {
            models::reset_test_env();
        }
    }
    let _reset = ResetModels;
    models::set_test_env(models::Env {
        codex_version: Box::new(|| Some("0.174.0".into())),
        fetch: Box::new(|_, _, _| models::Fetch::Models {
            models: vec![json!({
                "slug": "gpt-6-sol",
                "display_name": "GPT-6 Sol",
                "priority": 1,
                "visibility": "list",
                "model_messages": { "instructions_template": "T" },
                "supports_reasoning_summaries": true,
                "supports_parallel_tool_calls": true,
                "supported_reasoning_levels": [{ "effort": "high" }],
            })],
            etag: None,
        }),
        bundled: Box::new(|| Err(models::BundledSkip::NoCli)),
        keychain: Box::new(|| CodexKeychainLogin::Missing),
        now: Box::new(|| 1_800_000_000),
    });

    let mut relay = codex_native_row("relay", "", "");
    relay.settings_config["modelCatalog"] = json!({ "models": [{ "model": "gpt-6-sol" }] });
    let f = codex_stack_fixture(relay).await;
    let state = &f.state;
    let mut login = chatgpt_login("ws");
    login["last_refresh"] = json!(chrono::Utc::now().to_rfc3339());
    std::fs::write(
        crate::codex_config::get_codex_auth_path(),
        login.to_string(),
    )
    .unwrap();
    let mut official = Provider::with_id(
        "official".into(),
        "OpenAI".into(),
        json!({"auth":{},"config":""}),
        None,
    );
    official.category = Some("official".into());
    state.db.save_provider(&AppType::Codex, &official).unwrap();
    crate::services::provider::ProviderService::switch(state, AppType::Codex, "official").unwrap();

    enter_mode(state, &AppType::Codex, Some("official"), true)
        .await
        .unwrap();
    set_stack_member(state, &AppType::Codex, "b", true)
        .await
        .unwrap();
    let choices = stack_view(state, &AppType::Codex)
        .await
        .unwrap()
        .subagent_models;
    let choice = choices
        .iter()
        .find(|model| model.id == "gpt-6-sol")
        .expect("official native model offered");
    assert_eq!(choice.provider_id, "official");
    assert_eq!(choice.efforts, ["high"]);

    let select = |model: &str| {
        let before = get_settings();
        let mut settings = before.clone();
        settings.codex_stack_subagent_model = Some(model.into());
        settings.codex_stack_subagent_reasoning_effort = Some("high".into());
        update_settings(settings).unwrap();
        before
    };
    let written = (Some("gpt-6-sol".to_string()), Some("high".to_string()));
    let subagent = || {
        let (model, effort, _) = agents_of(&codex_doc());
        (model, effort)
    };
    let before = select("gpt-6-sol");
    crate::commands::resync_codex_stack_settings(state, &before)
        .await
        .unwrap();
    assert_eq!(subagent(), written);
    let before = select("missing-official-model");
    crate::commands::resync_codex_stack_settings(state, &before)
        .await
        .unwrap();
    assert_eq!(subagent(), (None, None));

    let before = select("gpt-6-sol");
    crate::commands::resync_codex_stack_settings(state, &before)
        .await
        .unwrap();
    enter_mode(state, &AppType::Codex, Some("relay"), true)
        .await
        .unwrap();
    assert!(codex_catalog_rows()
        .iter()
        .any(|row| row["slug"] == "gpt-6-sol"));
    assert!(stack_view(state, &AppType::Codex)
        .await
        .unwrap()
        .subagent_models
        .iter()
        .all(|model| model.id.starts_with("ccs-")));
    assert_eq!(subagent(), (None, None));
    assert_eq!(crate::settings::codex_stack_subagent(), written);

    enter_mode(state, &AppType::Codex, Some("official"), true)
        .await
        .unwrap();
    assert_eq!(subagent(), written);
    exit(state, &AppType::Codex).await.unwrap();
}

/// 提示上的「改用 CC Switch 的模型目录」：去掉路由那家行里指向别的文件的指针，换上合并目录，
/// 不再提示；行里其余内容原样。手写进 live 的指针是关键字段，进代理时就清掉。
#[tokio::test]
#[serial]
async fn codex_adopting_the_catalog_drops_the_route_rows_own_pointer() {
    let route = codex_native_row(
        "a",
        "model_catalog_json = \"/opt/team/models.json\"\nmodel_verbosity = \"high\"\n",
        "",
    );
    let f = codex_stack_fixture(route).await;
    let state = &f.state;
    enter_mode(state, &AppType::Codex, Some("a"), true)
        .await
        .unwrap();
    set_stack_member(state, &AppType::Codex, "b", true)
        .await
        .unwrap();
    assert_eq!(
        codex_doc()["model_catalog_json"].as_str(),
        Some("/opt/team/models.json")
    );
    assert_eq!(
        stack_view(state, &AppType::Codex).await.unwrap().notice,
        Some("routeOwnsCatalog")
    );

    assert_eq!(adopt_codex_stack_catalog(state).await.unwrap(), None);
    let row = provider(state, &AppType::Codex, "a").unwrap();
    let row_config = row.settings_config["config"].as_str().unwrap();
    assert!(
        !row_config.contains("model_catalog_json") && row_config.contains("model_verbosity"),
        "{row_config}"
    );
    // cc-switch 接管指针时写绝对路径（严格重读的 Codex 只认绝对形态）；服务跑在容器里时
    // 仍写裸文件名，期望值走同一个判断。
    let catalog_path = crate::codex_config::get_codex_model_catalog_path();
    assert_eq!(
        codex_doc()["model_catalog_json"].as_str(),
        Some(
            crate::live::project::codex::catalog_pointer_value(catalog_path.parent().unwrap())
                .as_str()
        )
    );
    assert!(codex_catalog_rows()
        .iter()
        .any(|row| row["slug"] == "ccs-b/b-model"));
    assert_eq!(
        stack_view(state, &AppType::Codex).await.unwrap().notice,
        None
    );
    exit(state, &AppType::Codex).await.unwrap();

    // 手写进 config.toml 的指针挡不住聚合：进代理时按关键字段清掉。
    let text = codex_direct::read_config_text().unwrap();
    std::fs::write(
        crate::codex_config::get_codex_config_path(),
        format!("model_catalog_json = \"/work/mine.json\"\n{text}"),
    )
    .unwrap();
    enter(state, &AppType::Codex, Some("a")).await.unwrap();
    assert!(codex_doc().get("model_catalog_json").is_none());
    exit(state, &AppType::Codex).await.unwrap();
}

/// 用户自己起的 id 只用于直连：路由和聚合照旧写 CC Switch 的路由，用户那张表原样留着；
/// 退出后选路回到用户的 id，custom 表不留代理以外的真实 Key（上游 3a6a0ab6d）。
#[tokio::test]
#[serial]
async fn codex_user_chosen_id_survives_routing_and_aggregation() {
    for stack in [false, true] {
        let mine = Provider::with_id(
            "a".into(),
            "a".into(),
            json!({"auth":{"OPENAI_API_KEY":"sk-mine"},"config":"model_provider = \"mine\"\nmodel = \"a-model\"\n[model_providers.mine]\nname = \"Mine\"\nbase_url = \"https://mine.example/v1\"\nwire_api = \"responses\"\nhttp_headers = { X-Mine = \"1\" }\n"}),
            None,
        );
        let f = codex_stack_fixture(mine).await;
        let state = &f.state;
        let direct = codex_doc();
        assert_eq!(direct["model_provider"].as_str(), Some("mine"));

        enter_mode(state, &AppType::Codex, Some("a"), stack)
            .await
            .unwrap();
        if stack {
            set_stack_member(state, &AppType::Codex, "b", true)
                .await
                .unwrap();
        }
        let doc = codex_doc();
        assert_eq!(doc["model_provider"].as_str(), Some("custom"), "{doc}");
        assert_eq!(
            doc["model_providers"]["custom"]["experimental_bearer_token"].as_str(),
            Some(PROXY_TOKEN_PLACEHOLDER)
        );
        assert_eq!(
            doc["model_providers"]["mine"]["base_url"].as_str(),
            Some("https://mine.example/v1"),
            "sessions recorded under the user's id still resume: {doc}"
        );

        exit(state, &AppType::Codex).await.unwrap();
        let doc = codex_doc();
        assert_eq!(doc["model_provider"].as_str(), Some("mine"), "{doc}");
        assert_eq!(
            doc["model_providers"]["mine"].to_string(),
            direct["model_providers"]["mine"].to_string()
        );
        assert_eq!(
            doc["model_providers"]["custom"]["experimental_bearer_token"].as_str(),
            Some(PROXY_TOKEN_PLACEHOLDER)
        );
    }
}

// ---- 第三方卡片的 GPT 行：本机 Codex 升级后重写目录（上游 #10608） ----

fn seed_codex(config: &str, login: Option<&Value>) {
    let path = crate::codex_config::get_codex_config_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, config).unwrap();
    if let Some(login) = login {
        std::fs::write(
            crate::codex_config::get_codex_auth_path(),
            login.to_string(),
        )
        .unwrap();
    }
}

async fn use_random_proxy_port(state: &AppState) {
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
}

/// 用户自己的权限、沙盒、MCP、项目等设置：切换、路由、分离、重启、保存、中断恢复都不改，
/// 供应商行里旧版回填的同名设置也不写进去（上游 ec229fe02）。
#[tokio::test]
#[serial]
async fn codex_permission_policies_survive_switch_save_restart_and_recovery() {
    use crate::services::provider::claude_editor::{ConflictPolicy, EditorSave};
    use crate::services::provider::ProviderService;
    for (sandbox, approval) in [
        ("danger-full-access", "never"),
        ("workspace-write", "on-request"),
        ("read-only", "never"),
    ] {
        let f = Fixture::new();
        let state = &f.state;
        use_random_proxy_port(state).await;
        seed_codex(
            &format!(
                "sandbox_mode = \"{sandbox}\"\napproval_policy = \"{approval}\"\napprovals_reviewer = \"user\"\n\n[sandbox_workspace_write]\nnetwork_access = true\n[permissions.work.network]\nenabled = true\n[features]\nmemories = false\n[mcp_servers.fs]\ncommand = \"fs-server\"\n[plugins.\"example@test\"]\nenabled = true\n[marketplaces.test]\nsource = \"local\"\n[desktop]\nmac-menu-bar-enabled = false\n[windows]\nsandbox = \"elevated\"\n[projects.'E:\\工作台']\ntrust_level = \"trusted\"\n"
            ),
            None,
        );
        let before = codex_doc();
        let check = |stage: &str| {
            let after = codex_doc();
            for key in [
                "sandbox_mode",
                "approval_policy",
                "approvals_reviewer",
                "sandbox_workspace_write",
                "permissions",
                "projects",
                "mcp_servers",
                "features",
                "plugins",
                "marketplaces",
                "desktop",
                "windows",
            ] {
                assert_eq!(
                    after.get(key).map(ToString::to_string),
                    before.get(key).map(ToString::to_string),
                    "{sandbox}: {stage}: {key}"
                );
            }
        };
        let stale = "sandbox_mode = \"danger-full-access\"\napproval_policy = \"never\"\n";
        for id in ["a", "b"] {
            state
                .db
                .save_provider(&AppType::Codex, &codex_native_row(id, stale, ""))
                .unwrap();
        }
        ProviderService::switch(state, AppType::Codex, "a").unwrap();
        ProviderService::switch(state, AppType::Codex, "b").unwrap();
        check("direct switch");
        enter(state, &AppType::Codex, Some("b")).await.unwrap();
        check("enter routing");
        detach_all(state).await.unwrap();
        check("detach on exit");
        assert!(startup(state).await.is_empty());
        check("reattach on startup");
        exit(state, &AppType::Codex).await.unwrap();
        check("leave routing");
        enter_mode(state, &AppType::Codex, Some("b"), true)
            .await
            .unwrap();
        check("enter aggregation");
        exit(state, &AppType::Codex).await.unwrap();
        check("leave aggregation");

        let mut row = state
            .db
            .get_provider_by_id("b", &AppType::Codex)
            .unwrap()
            .unwrap();
        let view = ProviderService::codex_editor_view_with_meta(
            state,
            Some("b"),
            &row.settings_config,
            None,
            row.meta.as_ref(),
        )
        .unwrap();
        row.name = "renamed without changing configuration".into();
        row.settings_config = view.settings.clone();
        let saved_before = codex_direct::read_config_text().unwrap();
        ProviderService::save_codex(
            state,
            row,
            Some(EditorSave {
                base: view.settings,
                on_conflict: ConflictPolicy::Refuse,
            }),
            false,
        )
        .unwrap();
        check("editor save");
        assert_eq!(
            codex_direct::read_config_text().unwrap(),
            saved_before,
            "没改配置的保存不改文件"
        );

        crate::mode::operation::failpoint::crash_at(Some("published:0"));
        let interrupted = ProviderService::switch(state, AppType::Codex, "a");
        crate::mode::operation::failpoint::crash_at(None);
        assert!(interrupted.is_err());
        crate::mode::operation::recover_on_startup(&state.db);
        check("interrupted switch recovery");
    }
}

/// 官方卡里改的 WebSocket 偏好存进行：重新打开、切走再切回、进出路由和聚合之后都还在；代理
/// 接管时恒走 HTTP（上游 ec229fe02、6c791142c）。
#[tokio::test]
#[serial]
async fn codex_official_editor_keeps_transport_preference_after_switching_and_routing() {
    use crate::services::provider::claude_editor::{ConflictPolicy, EditorSave};
    use crate::services::provider::ProviderService;
    let _codex = FakeCodex::install(None);
    for supports_websockets in [false, true] {
        let f = Fixture::new();
        let state = &f.state;
        let mut settings = get_settings();
        settings.preserve_codex_official_auth_on_switch = true;
        settings.unify_codex_session_history = true;
        update_settings(settings).unwrap();
        use_random_proxy_port(state).await;
        seed_codex(
            "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n\n[mcp_servers.fs]\ncommand = \"fs-server\"\n",
            Some(&chatgpt_login("acct")),
        );
        let mut official = Provider::with_id(
            "official".into(),
            "OpenAI".into(),
            json!({ "auth": {}, "config": "" }),
            None,
        );
        official.category = Some("official".into());
        for card in [&official, &codex_native_row("relay", "", "")] {
            state.db.save_provider(&AppType::Codex, card).unwrap();
        }
        ProviderService::switch(state, AppType::Codex, "official").unwrap();

        let open = || {
            let row = state
                .db
                .get_provider_by_id("official", &AppType::Codex)
                .unwrap()
                .unwrap();
            let view = ProviderService::codex_editor_view_with_meta(
                state,
                Some("official"),
                &row.settings_config,
                Some("official"),
                row.meta.as_ref(),
            )
            .unwrap();
            (row, view.settings)
        };
        let (mut row, base) = open();
        let mut edited: toml_edit::DocumentMut = base["config"].as_str().unwrap().parse().unwrap();
        edited["model_providers"]["custom"]["supports_websockets"] =
            toml_edit::value(supports_websockets);
        row.settings_config = base.clone();
        row.settings_config["config"] = json!(edited.to_string());
        ProviderService::save_codex(
            state,
            row,
            Some(EditorSave {
                base,
                on_conflict: ConflictPolicy::Refuse,
            }),
            false,
        )
        .unwrap();

        let websockets = || {
            codex_doc()["model_providers"]["custom"]
                .get("supports_websockets")
                .and_then(toml_edit::Item::as_bool)
        };
        let assert_preference = |stage: &str| {
            assert_eq!(websockets(), Some(supports_websockets), "{stage}");
            let doc = codex_doc();
            assert_eq!(doc["approval_policy"].as_str(), Some("never"), "{stage}");
            assert_eq!(
                doc["sandbox_mode"].as_str(),
                Some("danger-full-access"),
                "{stage}"
            );
            assert!(doc["mcp_servers"].get("fs").is_some(), "{stage}");
        };
        assert_preference("save");
        let shown: toml::Table = toml::from_str(open().1["config"].as_str().unwrap()).unwrap();
        assert_eq!(
            shown["model_providers"]["custom"]["supports_websockets"].as_bool(),
            Some(supports_websockets)
        );

        ProviderService::switch(state, AppType::Codex, "relay").unwrap();
        ProviderService::switch(state, AppType::Codex, "official").unwrap();
        assert_preference("switch away and back");
        for stack in [false, true] {
            enter_mode(state, &AppType::Codex, Some("official"), stack)
                .await
                .unwrap();
            assert_eq!(
                websockets(),
                Some(false),
                "stack={stack}: 本地路由恒走 HTTP，不看直连的偏好"
            );
            exit(state, &AppType::Codex).await.unwrap();
            assert_preference("leave the proxy");
        }
    }
}

/// 换上「本机 Codex 自带的列表」（`None`：读不到），不联网、不跑本机 Codex；结束时还原。
struct FakeCodex;

impl FakeCodex {
    fn install(bundled: Option<&[(&str, i64)]>) -> Self {
        use crate::services::provider::codex_official_models as models;
        let bundled = bundled.map(models::testing::native_models);
        models::set_test_env(models::Env {
            codex_version: Box::new(|| None),
            fetch: Box::new(|_, _, _| panic!("no external model requests in this test")),
            bundled: Box::new(move || bundled.clone().ok_or(models::BundledSkip::NoCli)),
            keychain: Box::new(|| crate::services::subscription::CodexKeychainLogin::Missing),
            now: Box::new(|| 0),
        });
        Self
    }
}

impl Drop for FakeCodex {
    fn drop(&mut self) {
        use crate::services::provider::codex_official_models as models;
        models::reset_test_env();
        models::take_client_behind();
        crate::codex_config::clear_codex_bundled_models();
    }
}

const OLD_CODEX: &[(&str, i64)] = &[("gpt-5.5", 12)];
const NEW_CODEX: &[(&str, i64)] = &[("gpt-6.3-astra", 1), ("gpt-5.5", 12)];

/// CC Switch 启动后的第一次检查，升级 Codex 后的那次也一样。
async fn recheck_codex(state: &AppState) {
    crate::services::provider::codex_official_models::reload_bundled().await;
    check_codex_official_models(state).await;
}

fn codex_gpt_relay(id: &str) -> Provider {
    let mut row = codex_native_row(id, "", "");
    row.settings_config["modelCatalog"] = json!({ "models": [{ "model": "gpt-6.3-astra" }] });
    row.meta = Some(crate::provider::ProviderMeta {
        api_format: Some("openai_responses".to_string()),
        ..Default::default()
    });
    row
}

/// 目录里的第一行是不是照搬官方条目（通用模板没有 `comp_hash`）。
fn mirrors_official() -> bool {
    codex_catalog_rows()[0]["comp_hash"] == "3000"
}

fn codex_catalog_bytes() -> Vec<u8> {
    std::fs::read(crate::codex_config::get_codex_model_catalog_path()).unwrap()
}

#[tokio::test]
#[serial]
async fn codex_direct_catalog_follows_an_upgraded_codex() {
    use crate::codex_config::{get_codex_config_path, replace_codex_bundled_models};
    use crate::services::provider::{codex_official_models::testing, ProviderService};
    let f = Fixture::new();
    let state = &f.state;
    let relay = codex_gpt_relay("relay");
    state.db.save_provider(&AppType::Codex, &relay).unwrap();
    let _reset = FakeCodex::install(Some(OLD_CODEX));
    replace_codex_bundled_models(testing::native_models(OLD_CODEX));
    ProviderService::switch(state, AppType::Codex, "relay").unwrap();
    assert!(
        !mirrors_official(),
        "this Codex does not know the model yet"
    );

    // 用户在 Codex 里换了模型；列表没变时什么都不写。
    let config = codex_direct::read_config_text()
        .unwrap()
        .replace("relay-model", "picked-in-codex");
    assert!(config.contains("picked-in-codex"));
    std::fs::write(get_codex_config_path(), &config).unwrap();
    let before = codex_catalog_bytes();
    recheck_codex(state).await;
    assert_eq!(codex_catalog_bytes(), before);

    // 读不到列表：保留原来的，不退回更差的目录。
    let _unreadable = FakeCodex::install(None);
    recheck_codex(state).await;
    assert_eq!(codex_catalog_bytes(), before);

    // Codex 升级了：不用重启 CC Switch、不用重新切换，只换目录文件。
    let _upgraded = FakeCodex::install(Some(NEW_CODEX));
    recheck_codex(state).await;
    assert!(mirrors_official());
    assert_eq!(
        codex_direct::read_config_text().unwrap(),
        config,
        "config.toml is left alone"
    );

    // 之后又读不到了：已经换上的目录留着。
    let upgraded = codex_catalog_bytes();
    let _unreadable = FakeCodex::install(None);
    recheck_codex(state).await;
    assert_eq!(codex_catalog_bytes(), upgraded);
}

/// CC Switch 没开的时候 Codex 升级了：直连启动不写客户端文件，第一次检查补上。
#[tokio::test]
#[serial]
async fn codex_direct_catalog_is_checked_after_startup() {
    use crate::codex_config::{get_codex_config_path, replace_codex_bundled_models};
    use crate::services::provider::{codex_official_models::testing, ProviderService};
    let f = Fixture::new();
    let state = &f.state;
    let relay = codex_gpt_relay("relay");
    state.db.save_provider(&AppType::Codex, &relay).unwrap();
    // 这个线程还没读到过列表：和刚启动的进程一样，切换写的是通用模板。
    let _reset = FakeCodex::install(Some(NEW_CODEX));
    ProviderService::switch(state, AppType::Codex, "relay").unwrap();
    startup(state).await;
    assert!(!mirrors_official());
    recheck_codex(state).await;
    assert!(mirrors_official());

    // 用户把目录指针换成自己的文件：不再碰 CC Switch 的目录。
    let own = codex_direct::read_config_text()
        .unwrap()
        .replace("cc-switch-model-catalog.json", "my-catalog.json");
    assert!(own.contains("my-catalog.json"));
    std::fs::write(get_codex_config_path(), &own).unwrap();
    let before = codex_catalog_bytes();
    replace_codex_bundled_models(testing::native_models(OLD_CODEX));
    recheck_codex(state).await;
    assert_eq!(codex_catalog_bytes(), before);
    assert_eq!(codex_direct::read_config_text().unwrap(), own);
}

#[tokio::test]
#[serial]
async fn codex_proxy_catalog_follows_an_upgraded_codex() {
    use crate::codex_config::replace_codex_bundled_models;
    use crate::services::provider::codex_official_models::testing;
    let f = codex_stack_fixture(codex_gpt_relay("relay")).await;
    let state = &f.state;
    let _reset = FakeCodex::install(Some(OLD_CODEX));
    replace_codex_bundled_models(testing::native_models(OLD_CODEX));
    enter(state, &AppType::Codex, Some("relay")).await.unwrap();
    assert!(!mirrors_official());

    let _upgraded = FakeCodex::install(Some(NEW_CODEX));
    recheck_codex(state).await;
    assert!(mirrors_official());
    assert!(stored_mode(&AppType::Codex).unwrap().attached);
    exit(state, &AppType::Codex).await.unwrap();
}

/// 代理路由表由 CC Switch 生成，但压缩偏好（含「OpenAI」名字开关）和 Codex 自己的重试、流空闲
/// 超时跟着路由那家走（#8339、#8265）；换到没有这些键的一家时一起去掉。
#[tokio::test]
#[serial]
async fn codex_proxy_route_table_keeps_compaction_and_retry_keys() {
    let mut route = codex_native_row(
        "a",
        "",
        "stream_max_retries = 50\nstream_idle_timeout_ms = 600000\n[model_providers.custom.capabilities]\nremote_compaction = false\n",
    );
    let config = route.settings_config["config"]
        .as_str()
        .unwrap()
        .replace("name = \"a\"", "name = \"OpenAI\"");
    route.settings_config["config"] = json!(config);
    let f = codex_stack_fixture(route).await;
    let state = &f.state;
    enter(state, &AppType::Codex, Some("a")).await.unwrap();
    let doc = codex_doc();
    let proxy = &doc["model_providers"]["custom"];
    assert_eq!(proxy["name"].as_str(), Some("OpenAI"));
    assert_eq!(
        proxy["capabilities"]["remote_compaction"].as_bool(),
        Some(false)
    );
    assert_eq!(proxy["stream_max_retries"].as_integer(), Some(50));
    assert_eq!(proxy["stream_idle_timeout_ms"].as_integer(), Some(600000));

    set_route(state, &AppType::Codex, "b").await.unwrap();
    let doc = codex_doc();
    let proxy = &doc["model_providers"]["custom"];
    assert_ne!(proxy["name"].as_str(), Some("OpenAI"));
    assert!(proxy.get("capabilities").is_none());
    assert!(proxy.get("stream_max_retries").is_none());
    assert!(proxy.get("stream_idle_timeout_ms").is_none());
    exit(state, &AppType::Codex).await.unwrap();
}

/// 旧的 OpenCode Go 卡片把凭据存在 `ANTHROPIC_API_KEY`（上游跳要 x-api-key）：路由模式的本地
/// 占位符只能写 `ANTHROPIC_AUTH_TOKEN`，残留的 `ANTHROPIC_API_KEY` 一并清掉，否则 Claude Code
/// 弹自定义 key 确认框，默认拒绝后就是未登录会话（上游 686ba51e）。
#[tokio::test]
#[serial]
async fn claude_route_keeps_api_key_rows_off_the_local_hop() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    let go = Provider::with_id(
        "go".into(),
        "OpenCode Go".into(),
        json!({"env":{"ANTHROPIC_BASE_URL":"https://opencode.ai/zen/go","ANTHROPIC_API_KEY":"sk-go"}}),
        None,
    );
    state.db.save_provider(&AppType::Claude, &go).unwrap();
    enter(state, &AppType::Claude, Some("go")).await.unwrap();
    let live: Value =
        serde_json::from_slice(&std::fs::read(crate::config::get_claude_settings_path()).unwrap())
            .unwrap();
    assert_eq!(live["env"]["ANTHROPIC_AUTH_TOKEN"], PROXY_TOKEN_PLACEHOLDER);
    assert!(live["env"].get("ANTHROPIC_API_KEY").is_none(), "{live}");
    exit(state, &AppType::Claude).await.unwrap();
}

// ── 路由切换结果（上游 5cc94b8d）：按应用切换锁里实际生效的模式给出，不按界面上看的标签页 ──

#[test]
fn route_switch_results_serialize_the_renderer_contract() {
    for (kind, name) in [
        (RouteSwitchKind::Remembered, "remembered"),
        (RouteSwitchKind::Route, "route"),
        (RouteSwitchKind::Stack, "stack"),
    ] {
        for changed in [false, true] {
            let result = RouteSwitchResult {
                kind: kind.clone(),
                client_config_changed: changed,
            };
            assert_eq!(
                serde_json::to_value(result).unwrap(),
                json!({ "kind": name, "clientConfigChanged": changed })
            );
        }
    }
    // 直连切换的结果照旧只有 warnings。
    assert_eq!(
        serde_json::to_value(crate::services::provider::SwitchResult::default()).unwrap(),
        json!({ "warnings": [] })
    );
}

#[tokio::test]
#[serial]
async fn route_switch_results_follow_the_applied_mode() {
    let f = setup();
    let state = &f.state;
    // c 和 a 同名：`/model` 的说明带供应商名，其余字段走本地路由，契约和 a 一样。
    let mut c = row("c");
    c.name = "a".into();
    state.db.save_provider(&AppType::Claude, &c).unwrap();
    let path = crate::config::get_claude_settings_path();
    let unchanged = std::fs::read(&path).unwrap();
    for _ in 0..2 {
        assert_eq!(
            set_route(state, &AppType::Claude, "b").await.unwrap(),
            RouteSwitchResult {
                kind: RouteSwitchKind::Remembered,
                client_config_changed: false,
            }
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), unchanged);
    assert!(!current::is_proxy(&AppType::Claude));

    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("a")).await.unwrap();
    assert_eq!(
        set_route(state, &AppType::Claude, "c").await.unwrap(),
        RouteSwitchResult {
            kind: RouteSwitchKind::Route,
            client_config_changed: false,
        }
    );
    assert_eq!(
        set_route(state, &AppType::Claude, "b").await.unwrap(),
        RouteSwitchResult {
            kind: RouteSwitchKind::Route,
            client_config_changed: true,
        }
    );
    let result =
        crate::services::provider::ProviderService::switch(state, AppType::Claude, "a").unwrap();
    assert_eq!(
        result.route,
        Some(RouteSwitchResult {
            kind: RouteSwitchKind::Route,
            client_config_changed: true,
        })
    );

    enter_mode(state, &AppType::Claude, None, true)
        .await
        .unwrap();
    let result =
        crate::services::provider::ProviderService::switch(state, AppType::Claude, "b").unwrap();
    assert_eq!(result.route.unwrap().kind, RouteSwitchKind::Stack);

    exit(state, &AppType::Claude).await.unwrap();
    let result =
        crate::services::provider::ProviderService::switch(state, AppType::Claude, "b").unwrap();
    assert!(result.route.is_none());
}

/// 客户端地址存在本机 settings.json，不进会同步的库；保存时重写接上路由的客户端，第一次重写
/// 失败后改好客户端文件、原样再保存一次就是重试（上游 f88068b9）。
#[tokio::test]
#[serial]
async fn saving_the_client_host_rewrites_routed_clients_and_retries_on_the_same_value() {
    let f = setup();
    let state = &f.state;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    enter(state, &AppType::Claude, Some("b")).await.unwrap();
    let path = crate::config::get_claude_settings_path();
    let routed = std::fs::read_to_string(&path).unwrap();
    assert!(routed.contains("http://127.0.0.1:"), "{routed}");

    std::fs::write(&path, "not json").unwrap();
    set_proxy_client_host(state, " 172.25.144.1 ")
        .await
        .expect_err("claude settings unreadable");
    assert_eq!(
        crate::settings::get_proxy_client_host().as_deref(),
        Some("172.25.144.1")
    );

    std::fs::write(&path, &routed).unwrap();
    set_proxy_client_host(state, "172.25.144.1")
        .await
        .expect("retry the same save");
    let settings = std::fs::read_to_string(&path).unwrap();
    assert!(settings.contains("http://172.25.144.1:"), "{settings}");
    // Codex 休眠表、Claude Desktop 网关这些不经运行中服务的地址也按它生成。
    assert_eq!(
        crate::services::proxy::client_origin("0.0.0.0", 15721),
        "http://172.25.144.1:15721"
    );

    set_proxy_client_host(state, "")
        .await
        .expect("clear the client host");
    assert_eq!(crate::settings::get_proxy_client_host(), None);
    let settings = std::fs::read_to_string(&path).unwrap();
    assert!(settings.contains("http://127.0.0.1:"), "{settings}");
    exit(state, &AppType::Claude).await.unwrap();
}
