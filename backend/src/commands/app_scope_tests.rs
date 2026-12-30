//! 应用开关、功能开关的用例（上游 `enable_later_tests` 与 61868129、6e89f631 的控制器用例）。

use std::sync::Arc;

use serde_json::json;
use serial_test::serial;

use super::*;
use crate::database::Database;
use crate::mode::controller::{enter, enter_mode};
use crate::mode::current::is_proxy;
use crate::provider::Provider;
use crate::settings::{apply_initial_setup, feature_disabled, get_settings};
use crate::test_support::TestHome;

fn state() -> AppState {
    AppState::new(Arc::new(Database::memory().unwrap()))
}

fn write(home: &TestHome, path: &str, text: &str) {
    let file = home.path().join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn read(home: &TestHome, path: &str) -> String {
    std::fs::read_to_string(home.path().join(path)).unwrap_or_default()
}

const CLAUDE_SETTINGS: &str = ".claude/settings.json";

fn claude_card(id: &str) -> Provider {
    Provider::with_id(
        id.into(),
        id.to_uppercase(),
        json!({"env": {
            "ANTHROPIC_BASE_URL": format!("https://{id}.example"),
            "ANTHROPIC_AUTH_TOKEN": format!("key-{id}"),
        }}),
        None,
    )
}

/// 一个能进路由的状态：监听随机端口，Claude 直连着 `a`。
async fn claude_state(home: &TestHome) -> AppState {
    let state = state();
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    write(home, CLAUDE_SETTINGS, "{}");
    state
        .db
        .save_provider(&AppType::Claude, &claude_card("a"))
        .unwrap();
    crate::services::provider::ProviderService::switch(&state, AppType::Claude, "a").unwrap();
    state
}

/// 停用：不写它的文件、不删供应商卡；重新启用后都在，停用期间手改的以磁盘为准。
#[tokio::test]
#[serial]
async fn a_disabled_app_is_left_alone_and_comes_back_as_it_was() {
    use crate::services::provider::ProviderService;

    let home = TestHome::new();
    let state = claude_state(&home).await;
    state
        .db
        .save_provider(&AppType::Claude, &claude_card("b"))
        .unwrap();

    let change = set_app_managed_internal(&state, AppType::Claude, false)
        .await
        .unwrap();
    assert_eq!(
        change,
        AppManagedChange {
            changed: true,
            exited_route_mode: false
        }
    );
    // 用户自己改了文件
    let mut live: serde_json::Value = serde_json::from_str(&read(&home, CLAUDE_SETTINGS)).unwrap();
    live["theme"] = json!("by-hand");
    write(&home, CLAUDE_SETTINGS, &live.to_string());
    let by_hand = read(&home, CLAUDE_SETTINGS);

    let error = ProviderService::switch(&state, AppType::Claude, "b").unwrap_err();
    assert!(error.to_string().contains("Claude"), "{error}");
    assert!(ProviderService::update(&state, AppType::Claude, None, claude_card("a")).is_err());
    assert!(ProviderService::delete(&state, AppType::Claude, "b").is_err());
    ProviderService::sync_current_to_live(&state).unwrap();
    assert_eq!(read(&home, CLAUDE_SETTINGS), by_hand);
    assert_eq!(
        ProviderService::list(&state, AppType::Claude)
            .unwrap()
            .len(),
        2
    );

    let change = set_app_managed_internal(&state, AppType::Claude, true)
        .await
        .unwrap();
    assert!(change.changed);
    assert_eq!(read(&home, CLAUDE_SETTINGS), by_hand, "启用时不重写");
    assert_eq!(
        crate::settings::get_current_provider(&AppType::Claude).as_deref(),
        Some("a")
    );
    assert_eq!(
        ProviderService::list(&state, AppType::Claude)
            .unwrap()
            .len(),
        2
    );
    // 恢复后照常能切：只换供应商的字段，停用期间手改的留在文件里
    ProviderService::switch(&state, AppType::Claude, "b").unwrap();
    let live: serde_json::Value = serde_json::from_str(&read(&home, CLAUDE_SETTINGS)).unwrap();
    assert_eq!(live["env"]["ANTHROPIC_AUTH_TOKEN"], "key-b");
    assert_eq!(live["theme"], "by-hand");
}

/// 停用正在走路由的应用：先退回直连。退不出来就报错，应用照旧启用、照旧在路由。
#[tokio::test]
#[serial]
async fn disabling_an_app_in_route_mode_goes_back_to_direct_first() {
    let home = TestHome::new();
    let state = claude_state(&home).await;
    enter(&state, &AppType::Claude, None).await.unwrap();
    let routed = read(&home, CLAUDE_SETTINGS);
    assert!(!routed.contains("https://a.example"), "{routed}");

    // 客户端文件坏了：写不回直连
    write(&home, CLAUDE_SETTINGS, "{ broken");
    assert!(set_app_managed_internal(&state, AppType::Claude, false)
        .await
        .is_err());
    assert_eq!(get_settings().managed_apps, None);
    assert!(is_proxy(&AppType::Claude));
    assert!(state.proxy_service.is_running().await);

    write(&home, CLAUDE_SETTINGS, &routed);
    let change = set_app_managed_internal(&state, AppType::Claude, false)
        .await
        .unwrap();
    assert!(change.changed && change.exited_route_mode);
    assert!(!is_proxy(&AppType::Claude));
    assert!(read(&home, CLAUDE_SETTINGS).contains("https://a.example"));
    assert!(!state.proxy_service.is_running().await);
    // 停用着进不了路由
    assert!(enter(&state, &AppType::Claude, None).await.is_err());
}

/// 关掉路由：在用的应用退回直连、服务停掉，关着时进不了也起不来；有应用退不出来就恢复开关。
#[tokio::test]
#[serial]
async fn turning_routing_off_returns_apps_to_direct_or_puts_the_switch_back() {
    let home = TestHome::new();
    let state = claude_state(&home).await;
    enter(&state, &AppType::Claude, None).await.unwrap();
    let routed = read(&home, CLAUDE_SETTINGS);

    write(&home, CLAUDE_SETTINGS, "{ broken");
    assert!(
        set_feature_enabled_internal(&state, Feature::Routing, false)
            .await
            .is_err()
    );
    assert!(!feature_disabled(Feature::Routing), "退不出来要恢复开关");
    assert!(is_proxy(&AppType::Claude));
    assert!(state.proxy_service.is_running().await);

    write(&home, CLAUDE_SETTINGS, &routed);
    assert!(
        set_feature_enabled_internal(&state, Feature::Routing, false)
            .await
            .unwrap()
    );
    assert!(!is_proxy(&AppType::Claude));
    assert!(read(&home, CLAUDE_SETTINGS).contains("https://a.example"));
    assert!(!state.proxy_service.is_running().await);
    assert!(enter(&state, &AppType::Claude, None).await.is_err());
    assert!(crate::mode::controller::start_service(&state)
        .await
        .is_err());

    // 重新打开只恢复入口，不自动进路由
    assert!(set_feature_enabled_internal(&state, Feature::Routing, true)
        .await
        .unwrap());
    assert!(!is_proxy(&AppType::Claude));
    assert_eq!(get_settings().disabled_features, None);
}

/// 关掉聚合只影响在聚合里的应用；单纯路由的照旧。
#[tokio::test]
#[serial]
async fn turning_aggregation_off_leaves_plain_routing_alone() {
    let home = TestHome::new();
    let state = claude_state(&home).await;
    enter(&state, &AppType::Claude, None).await.unwrap();
    assert!(set_feature_enabled_internal(&state, Feature::Stack, false)
        .await
        .unwrap());
    assert!(is_proxy(&AppType::Claude));
    assert!(state.proxy_service.is_running().await);
    assert!(enter_mode(&state, &AppType::Claude, None, true)
        .await
        .is_err());

    set_feature_enabled_internal(&state, Feature::Stack, true)
        .await
        .unwrap();
    enter_mode(&state, &AppType::Claude, None, true)
        .await
        .unwrap();
    set_feature_enabled_internal(&state, Feature::Stack, false)
        .await
        .unwrap();
    assert!(!is_proxy(&AppType::Claude));
    assert!(read(&home, CLAUDE_SETTINGS).contains("https://a.example"));
    crate::mode::controller::exit_all(&state).await.unwrap();
}

/// 关到一半服务就退出了：下次启动接着退回直连。
#[tokio::test]
#[serial]
async fn startup_finishes_leaving_a_turned_off_mode() {
    let home = TestHome::new();
    let state = claude_state(&home).await;
    enter(&state, &AppType::Claude, None).await.unwrap();
    crate::settings::set_feature_enabled(Feature::Routing, false).unwrap();

    assert!(crate::mode::controller::startup(&state).await.is_empty());
    assert!(!is_proxy(&AppType::Claude));
    assert!(read(&home, CLAUDE_SETTINGS).contains("https://a.example"));
}

/// 侧栏里至少留一个应用：最后一个显示着的停不掉。
#[tokio::test]
#[serial]
async fn the_last_shown_app_cannot_be_disabled() {
    let _home = TestHome::new();
    let state = state();
    apply_initial_setup(Some(&[AppType::Claude]), &[], None).unwrap();
    assert!(set_app_managed_internal(&state, AppType::Claude, false)
        .await
        .is_err());
    assert!(get_settings().manages(&AppType::Claude));
}

/// 全新安装时只选了 Claude Code，别的应用里也已经有用户自己的配置。
fn only_claude_chosen(home: &TestHome) -> AppState {
    for (path, text) in [
        (".codex/auth.json", r#"{"OPENAI_API_KEY":"key-codex"}"#),
        (
            ".codex/config.toml",
            r#"model_provider = "relay"

[model_providers.relay]
name = "relay"
base_url = "https://relay.example/v1"
wire_api = "responses"

[mcp_servers.shared]
command = "npx"

[mcp_servers.own]
command = "own"
"#,
        ),
        (".gemini/.env", "GEMINI_API_KEY=key-gemini\n"),
        (
            ".gemini/settings.json",
            r#"{"mcpServers":{"shared":{"command":"npx"},"own":{"command":"own"}}}"#,
        ),
        (
            ".grok/config.toml",
            "[mcp_servers.shared]\ncommand = \"npx\"\n\n[mcp_servers.own]\ncommand = \"own\"\n",
        ),
        (
            ".config/opencode/opencode.json",
            r#"{"mcp":{"shared":{"type":"local","command":["npx"]},"own":{"type":"local","command":["own"]}}}"#,
        ),
    ] {
        write(home, path, text);
    }
    let state = state();
    apply_initial_setup(Some(&[AppType::Claude]), &[], None).unwrap();
    let mut shared: crate::app_config::McpServer = serde_json::from_value(json!({
        "id": "shared",
        "name": "shared",
        "server": {"type": "stdio", "command": "npx"},
        "apps": {"claude": true, "codex": false, "gemini": false},
    }))
    .unwrap();
    shared.apps.claude = true;
    state.db.save_mcp_server(&shared).unwrap();
    state
}

fn mcp_ids(home: &TestHome, path: &str) -> (bool, bool) {
    let text = read(home, path);
    (text.contains("shared"), text.contains("own"))
}

#[tokio::test]
#[serial]
async fn enabling_an_app_later_keeps_its_own_mcp_servers() {
    let home = TestHome::new();
    let state = only_claude_chosen(&home);

    for (app, path) in [
        (AppType::Codex, ".codex/config.toml"),
        (AppType::Gemini, ".gemini/settings.json"),
        (AppType::GrokBuild, ".grok/config.toml"),
        (AppType::OpenCode, ".config/opencode/opencode.json"),
    ] {
        let name = app.as_str();
        set_app_managed_internal(&state, app.clone(), true)
            .await
            .unwrap();
        assert_eq!(mcp_ids(&home, path), (true, true), "{name}");
        // 以后切换供应商还会再投影一次，同样不能删
        McpService::sync_enabled_for_app(&state, &app).unwrap();
        assert_eq!(mcp_ids(&home, path), (true, true), "{name}");

        let servers = McpService::get_all_servers(&state).unwrap();
        assert!(servers["shared"].apps.is_enabled_for(&app), "{name}");
        // 应用里独有的留给 MCP 页提示导入
        assert!(!servers.contains_key("own"), "{name}");
    }
}

#[tokio::test]
#[serial]
async fn enabling_an_app_later_imports_the_provider_it_uses() {
    let home = TestHome::new();
    let state = only_claude_chosen(&home);
    for (app, key) in [
        (AppType::Codex, "key-codex"),
        (AppType::Gemini, "key-gemini"),
    ] {
        assert!(state.db.get_all_providers(&app).unwrap().is_empty());
        set_app_managed_internal(&state, app.clone(), true)
            .await
            .unwrap();
        let cards = state.db.get_all_providers(&app).unwrap();
        assert_eq!(cards.len(), 1, "{}", app.as_str());
        let imported = cards.values().next().unwrap();
        assert!(imported.settings_config.to_string().contains(key));

        // 停用再启用：已经有当前供应商，不再多导一张
        set_app_managed_internal(&state, app.clone(), false)
            .await
            .unwrap();
        set_app_managed_internal(&state, app.clone(), true)
            .await
            .unwrap();
        assert_eq!(state.db.get_all_providers(&app).unwrap().len(), 1);
    }
}

#[tokio::test]
#[serial]
async fn turning_mcp_back_on_keeps_servers_of_apps_enabled_meanwhile() {
    let home = TestHome::new();
    let state = only_claude_chosen(&home);

    set_feature_enabled_internal(&state, Feature::Mcp, false)
        .await
        .unwrap();
    set_app_managed_internal(&state, AppType::Codex, true)
        .await
        .unwrap();
    let shared = &McpService::get_all_servers(&state).unwrap()["shared"];
    assert!(!shared.apps.codex, "MCP 关着时不认领");

    set_feature_enabled_internal(&state, Feature::Mcp, true)
        .await
        .unwrap();
    assert_eq!(mcp_ids(&home, ".codex/config.toml"), (true, true));
}

/// Copilot 停用着：改「应用到 VS Code」的选项会写 VS Code 的文件，挡下；别的设置照常保存。
#[tokio::test]
#[serial]
async fn vscode_projection_cannot_change_while_copilot_is_disabled() {
    let _home = TestHome::new();
    let state = state();
    set_app_managed_internal(&state, AppType::Copilot, false)
        .await
        .unwrap();

    let mut incoming = crate::commands::get_settings_internal();
    incoming.copilot_vscode.targets = vec!["/nowhere/chatLanguageModels.json".into()];
    let error = crate::commands::save_settings_internal(&state, incoming).unwrap_err();
    assert!(error.contains("Copilot"), "{error}");
    assert!(get_settings().copilot_vscode.targets.is_empty());

    let mut incoming = crate::commands::get_settings_internal();
    incoming.show_provider_search = false;
    crate::commands::save_settings_internal(&state, incoming).unwrap();
    assert!(!get_settings().show_provider_search);
}

/// 教程默认勾选要包含在用的应用：Docker 里探测不到客户端，不能因此停用它们。
#[test]
#[serial]
fn apps_in_use_come_from_the_database_not_from_detection() {
    let _home = TestHome::new();
    let state = state();
    assert!(apps_in_use_internal(&state.db).unwrap().is_empty());

    state
        .db
        .save_provider(&AppType::Codex, &claude_card("codex-card"))
        .unwrap();
    crate::settings::set_current_provider(&AppType::Codex, Some("codex-card")).unwrap();
    // 累加式应用、还没选当前供应商的应用：加过供应商就算在用
    for app in [AppType::OpenCode, AppType::Gemini] {
        state.db.save_provider(&app, &claude_card("mine")).unwrap();
    }
    assert_eq!(
        apps_in_use_internal(&state.db).unwrap(),
        ["codex", "gemini", "opencode"]
    );
}
