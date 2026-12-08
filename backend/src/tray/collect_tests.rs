//! 取快照的用例：内存数据库 + 临时数据目录（照上游 `tray/tests.rs` 测快照那一层迁来）。

use std::sync::Arc;

use super::*;
use crate::test_support::TestHome;

fn state() -> AppState {
    AppState::new(Arc::new(crate::database::Database::memory().unwrap()))
}

fn save(state: &AppState, app: &AppType, id: &str, name: &str) -> Provider {
    let provider = Provider::with_id(id.into(), name.into(), serde_json::json!({"env": {}}), None);
    state.db.save_provider(app, &provider).unwrap();
    provider
}

fn break_row(state: &AppState, app: &str, id: &str) {
    state
        .db
        .conn
        .lock()
        .unwrap()
        .execute(
            "UPDATE providers SET meta = '{' WHERE app_type = ?1 AND id = ?2",
            [app, id],
        )
        .unwrap();
}

fn provider(meta: serde_json::Value, settings: serde_json::Value) -> Provider {
    let mut provider = Provider::with_id("test".into(), "Test".into(), settings, None);
    provider.meta = Some(serde_json::from_value(meta).unwrap());
    provider
}

#[test]
fn shown_tray_apps_follow_app_page_order_and_visibility() {
    let settings = AppSettings {
        app_order: Some(
            ["opencode", "agy", "codex", "claude"]
                .map(String::from)
                .to_vec(),
        ),
        visible_apps: Some(VisibleApps {
            claude_desktop: false,
            gemini: false,
            ..Default::default()
        }),
        ..Default::default()
    };
    // 全部应用（含累加式）都按 appOrder 进托盘；隐藏的不列；没排过的应用跟在默认顺序里
    // 它们前一个应用之后
    assert_eq!(
        shown_tray_apps(&settings),
        vec![
            AppType::OpenCode,
            AppType::OpenClaw,
            AppType::Hermes,
            AppType::Pi,
            AppType::Mcode,
            AppType::Kimi,
            AppType::Dsh,
            AppType::Agy,
            AppType::Omp,
            AppType::Copilot,
            AppType::WorkBuddy,
            AppType::Codebuddy,
            AppType::ZCode,
            AppType::Qoder,
            AppType::Codex,
            AppType::GrokBuild,
            AppType::Claude,
        ]
    );
    assert_eq!(
        shown_tray_apps(&AppSettings::default()),
        AppType::ALL.to_vec()
    );
}

#[test]
fn codex_wire_api_falls_back_to_a_single_assignment_when_toml_is_broken() {
    assert_eq!(
        codex_wire_api("wire_api = \"chat\"\nbroken = [").as_deref(),
        Some("chat")
    );
    assert_eq!(
        codex_wire_api("wire_api = \"chat\"\nwire_api = \"responses\"\nx = ["),
        None
    );
}

#[test]
fn needs_routing_mirrors_the_frontend_rule() {
    let plain = provider(serde_json::json!({}), serde_json::json!({}));
    let chat = provider(
        serde_json::json!({"apiFormat": "openai_chat"}),
        serde_json::json!({}),
    );
    let anthropic = provider(
        serde_json::json!({"apiFormat": "anthropic"}),
        serde_json::json!({}),
    );
    let managed = provider(
        serde_json::json!({"providerType": "github_copilot"}),
        serde_json::json!({}),
    );
    let mut official = managed.clone();
    official.category = Some("official".into());
    assert!(!provider_needs_routing(&AppType::Claude, &plain));
    assert!(provider_needs_routing(&AppType::Claude, &chat));
    assert!(!provider_needs_routing(&AppType::Claude, &anthropic));
    assert!(provider_needs_routing(&AppType::Codex, &anthropic));
    assert!(provider_needs_routing(&AppType::Claude, &managed));
    assert!(provider_needs_routing(&AppType::ClaudeDesktop, &managed));
    // 官方卡不算；没有路由模式规则的应用不算
    assert!(!provider_needs_routing(&AppType::Claude, &official));
    assert!(!provider_needs_routing(&AppType::Gemini, &chat));
    // Codex：配置里当前供应商用 chat 协议
    let codex_chat = provider(
        serde_json::json!({}),
        serde_json::json!({"config": "model_provider = \"x\"\n[model_providers.x]\nwire_api = \"chat\"\n"}),
    );
    assert!(provider_needs_routing(&AppType::Codex, &codex_chat));
    // 官方卡不经过路由（Codex 官方卡除外）
    assert!(blocked_from_routing(&AppType::Claude, &official));
    assert!(!blocked_from_routing(&AppType::Claude, &plain));
}

#[test]
fn managed_flag_decides_what_is_added_for_apps_without_a_live_read() {
    let db = crate::database::Database::memory().unwrap();
    let row = |id: &str, managed: serde_json::Value| {
        let mut row = provider(
            serde_json::json!({ "liveConfigManaged": managed }),
            serde_json::json!({}),
        );
        row.id = id.to_string();
        (id.to_string(), row)
    };
    let rows: IndexMap<String, Provider> = [
        row("in", serde_json::json!(true)),
        row("out", serde_json::json!(false)),
    ]
    .into_iter()
    .collect();

    for app in [
        AppType::Mcode,
        AppType::Kimi,
        AppType::Dsh,
        AppType::WorkBuddy,
        AppType::Codebuddy,
    ] {
        assert_eq!(
            added_provider_ids(&db, &app, &rows),
            Some(vec!["in".to_string()]),
            "{app:?}"
        );
    }
}

#[test]
fn official_cards_in_additive_apps_open_the_app_and_are_not_counted_as_models() {
    let db = crate::database::Database::memory().unwrap();
    for app in [AppType::Copilot, AppType::WorkBuddy, AppType::Codebuddy] {
        let mut official = provider(
            serde_json::json!({"liveConfigManaged": true}),
            serde_json::json!({}),
        );
        official.id = "login".into();
        official.name = "Official".into();
        official.category = Some("official".into());
        let rows = [(official.id.clone(), official.clone())]
            .into_iter()
            .collect();
        assert_eq!(
            added_provider_ids(&db, &app, &rows),
            Some(vec![]),
            "{app:?}"
        );
        let login = provider_entry(&app, &official, &TrayAccountLabels::default());
        assert!(login.opens_app, "{app:?}");
    }
    // 旧的 Copilot 登录卡没有显式的 official 分类也算
    assert!(provider_opens_app(
        &AppType::Copilot,
        &provider(serde_json::json!({}), serde_json::json!({}))
    ));
    assert!(!provider_opens_app(
        &AppType::Copilot,
        &provider(
            serde_json::json!({}),
            serde_json::json!({"provider": {"type": "openai", "baseUrl": "https://example.com"}, "models": []}),
        )
    ));
}

#[test]
fn hints_prefer_notes_then_the_website_host() {
    let mut row = provider(serde_json::json!({}), serde_json::json!({}));
    row.website_url = Some("https://api.example.com/v1?x=1".into());
    let accounts = TrayAccountLabels::default();
    assert_eq!(
        provider_hint(&AppType::Claude, &row, &accounts).as_deref(),
        Some("api.example.com")
    );
    row.notes = Some("  work key\nsecond line".into());
    assert_eq!(
        provider_hint(&AppType::Claude, &row, &accounts).as_deref(),
        Some("work key")
    );
}

#[test]
#[serial_test::serial]
fn an_unreadable_provider_is_left_out_of_the_tray_instead_of_breaking_it() {
    let _home = TestHome::new();
    let state = state();
    save(&state, &AppType::Codex, "good", "good");
    save(&state, &AppType::Codex, "broken", "broken");
    break_row(&state, "codex", "broken");

    let snapshot = collect_app_snapshot(
        &state,
        &AppSettings::default(),
        &AppType::Codex,
        &[],
        &TrayAccountLabels::default(),
    )
    .expect("the tray still builds");
    let ids: Vec<&str> = snapshot.providers.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["good"]);
}

#[test]
#[serial_test::serial]
fn the_tray_still_builds_when_the_provider_in_use_is_unreadable() {
    let _home = TestHome::new();
    let state = state();
    save(&state, &AppType::Codex, "good", "good");
    save(&state, &AppType::Codex, "broken", "broken");
    break_row(&state, "codex", "broken");
    let snapshot = || {
        collect_app_snapshot(
            &state,
            &AppSettings::default(),
            &AppType::Codex,
            &[],
            &TrayAccountLabels::default(),
        )
        .expect("the tray still builds")
    };

    // 直连指针指着读不出来的那行：按没有当前供应商显示，其余照常列出。
    crate::settings::set_current_provider(&AppType::Codex, Some("broken")).unwrap();
    let direct = snapshot();
    assert_eq!(direct.mode, TrayMode::Direct);
    assert_eq!(direct.current_id, None);
    let ids: Vec<&str> = direct.providers.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["good"]);

    // 代理路由指着它也一样。
    crate::mode::state::update(&crate::live::engine::DeviceStore::for_device(), |live| {
        let codex = live.apps.entry("codex".to_string()).or_default();
        codex.mode = Some(crate::mode::state::Mode::Proxy);
        codex.proxy_route = Some("broken".to_string());
    })
    .unwrap();
    crate::settings::set_current_provider(&AppType::Codex, Some("good")).unwrap();
    let routed = snapshot();
    assert_eq!(routed.mode, TrayMode::Route);
    assert_eq!(routed.current_id, None);

    crate::settings::set_current_provider(&AppType::Codex, None).unwrap();
}

#[test]
#[serial_test::serial]
fn collect_model_lists_visible_apps_with_their_current_provider_and_projects() {
    let _home = TestHome::new();
    let state = state();
    save(&state, &AppType::Claude, "kimi", "Kimi For Coding");
    save(&state, &AppType::Claude, "glm", "GLM");
    crate::settings::set_current_provider(&AppType::Claude, Some("glm")).unwrap();
    state
        .db
        .save_profile(&crate::database::Profile {
            id: "p1".into(),
            name: "公司项目".into(),
            payload: "{}".into(),
            sort_order: None,
            created_at: None,
            updated_at: None,
        })
        .unwrap();
    // 只显示 Claude Code 和 Gemini CLI，打开项目切换
    let only = |claude: bool, gemini: bool| VisibleApps {
        claude,
        gemini,
        ..serde_json::from_value(serde_json::json!({
            "claude": false, "claude-desktop": false, "codex": false, "gemini": false,
            "grokbuild": false, "opencode": false, "openclaw": false, "hermes": false,
            "pi": false, "mcode": false, "kimi": false, "agy": false, "omp": false,
            "dsh": false, "copilot": false, "workbuddy": false, "codebuddy": false,
            "zcode": false, "qoder": false
        }))
        .unwrap()
    };
    crate::settings::update_settings(AppSettings {
        visible_apps: Some(only(true, true)),
        show_profile_switcher: true,
        language: Some("zh".into()),
        ..crate::settings::get_settings()
    })
    .unwrap();

    let entries = collect_model(&state, false);
    let texts: Vec<String> = entries
        .iter()
        .map(|entry| match entry {
            TrayEntry::Item { text, .. }
            | TrayEntry::Check { text, .. }
            | TrayEntry::Submenu { text, .. } => text.clone(),
            TrayEntry::Separator => "---".into(),
        })
        .collect();
    assert_eq!(
        texts,
        [
            "在浏览器中打开 CC Switch",
            "---",
            "Claude Code · GLM",
            "Gemini CLI · 添加供应商…",
            "---",
            "退出",
        ]
    );
    let TrayEntry::Submenu { children, .. } = &entries[2] else {
        panic!("Claude Code row is a submenu: {:?}", entries[2]);
    };
    // 排序：没有 sort_index / created_at 时按名字
    assert!(children.contains(&TrayEntry::check("prov:claude:glm", "GLM", true, true)));
    assert!(children.contains(&TrayEntry::check(
        "prov:claude:kimi",
        "Kimi For Coding",
        true,
        false
    )));
    assert!(children.contains(&TrayEntry::check(
        "profile_claude_p1",
        "公司项目",
        true,
        false
    )));
    assert!(children.contains(&TrayEntry::check(
        "profile_none_claude",
        "不使用项目",
        true,
        true
    )));

    // 路由服务没在跑时「退出」不写会停止路由
    assert!(matches!(entries.last(), Some(TrayEntry::Item { text, .. }) if text == "退出"));
    crate::settings::set_current_provider(&AppType::Claude, None).unwrap();
}
