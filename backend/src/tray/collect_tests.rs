//! 取快照的用例：内存数据库 + 临时数据目录（照上游 `tray/tests.rs` 测快照那一层迁来）。

use std::sync::Arc;

use super::*;
use crate::settings::VisibleApps;
use crate::test_support::TestHome;
use crate::tray::model::TrayEntry;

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

/// 账号不在这台电脑上的官方卡不进托盘；正在用的那张、没绑账号的卡、以及账号表读不准时都照常显示。
#[test]
#[serial_test::serial]
fn official_cards_of_accounts_on_other_devices_stay_out_of_the_tray() {
    let _home = TestHome::new();
    let state = state();
    let app = AppType::Claude;
    for (id, account) in [
        ("native", None),
        ("local", Some("here")),
        ("foreign", Some("elsewhere")),
        ("in-use", Some("elsewhere")),
    ] {
        let mut card = Provider::with_id(id.into(), id.into(), serde_json::json!({}), None);
        card.category = Some("official".into());
        card.meta = account.map(|account| {
            serde_json::from_value(serde_json::json!({"authBinding": {
                "source": "managed_account",
                "authProvider": "claude_official",
                "accountId": account,
            }}))
            .unwrap()
        });
        state.db.save_provider(&app, &card).unwrap();
    }
    state.db.set_current_provider(&app, "in-use").unwrap();
    crate::settings::set_current_provider(&app, Some("in-use")).unwrap();

    let shown = |local: Option<HashSet<String>>| {
        let accounts = TrayAccountLabels {
            local_accounts: HashMap::from([(app.clone(), local)]),
            ..Default::default()
        };
        let snapshot =
            collect_app_snapshot(&state, &AppSettings::default(), &app, &[], &accounts).unwrap();
        let mut ids: Vec<String> = snapshot
            .providers
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(
        shown(Some(HashSet::from(["here".to_string()]))),
        ["in-use", "local", "native"]
    );
    assert_eq!(shown(None), ["foreign", "in-use", "local", "native"]);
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
            AppType::StepCode,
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
    // Codex / Grok Build 的 Gemini Native 上游也要经路由转换，写在 meta 或配置里都算
    let gemini = provider(
        serde_json::json!({"apiFormat": "gemini_native"}),
        serde_json::json!({}),
    );
    let codex_gemini = provider(
        serde_json::json!({}),
        serde_json::json!({"config": "model_provider = \"x\"\n[model_providers.x]\nwire_api = \"gemini_native\"\n"}),
    );
    assert!(provider_needs_routing(&AppType::Codex, &gemini));
    assert!(provider_needs_routing(&AppType::GrokBuild, &gemini));
    assert!(provider_needs_routing(&AppType::Codex, &codex_gemini));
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
        AppType::Codebuddy,
    ] {
        assert_eq!(
            added_provider_ids(&db, &app, &rows),
            Some(vec!["in".to_string()]),
            "{app:?}"
        );
    }
}

/// 上游 06984b52 的同名用例：两个版本共用卡片，「已添加」看当前版本的 models.json。
#[test]
#[serial_test::serial]
fn workbuddy_membership_reads_current_editions_models_json_and_excludes_official() {
    use crate::workbuddy_config::WorkBuddyEdition;

    let home = TestHome::new();
    let _env = crate::test_support::EnvVars::new()
        .remove("WORKBUDDY_CONFIG_DIR")
        .remove("WORKBUDDY_AI_CONFIG_DIR");
    let db = crate::database::Database::memory().unwrap();
    let mut rows = IndexMap::new();
    for (id, managed) in [("wb-cn", false), ("wb-ai", true), ("wb-official", true)] {
        let mut row = provider(
            serde_json::json!({ "liveConfigManaged": managed }),
            serde_json::json!({}),
        );
        row.id = id.to_string();
        if id == "wb-official" {
            row.category = Some("official".into());
        }
        rows.insert(id.to_string(), row);
    }
    let models = |dir: &str, owner: &str| {
        let path = home.path().join(dir).join("models.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            serde_json::json!({
                "models": [{ "id": "m", "ccSwitchProviderId": owner, "url": "https://a.test" }]
            })
            .to_string(),
        )
        .unwrap();
        path
    };
    models(".workbuddy", "wb-cn");
    let ai_models = models(".workbuddy-ai", "wb-ai");

    for (edition, expected) in [
        (WorkBuddyEdition::Cn, "wb-cn"),
        (WorkBuddyEdition::Global, "wb-ai"),
    ] {
        crate::settings::update_settings(crate::settings::AppSettings {
            workbuddy_edition: Some(edition),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            added_provider_ids(&db, &AppType::WorkBuddy, &rows),
            Some(vec![expected.to_string()])
        );
    }

    std::fs::write(&ai_models, "{broken").unwrap();
    assert_eq!(added_provider_ids(&db, &AppType::WorkBuddy, &rows), None);
}

#[test]
#[serial_test::serial]
fn official_cards_in_additive_apps_open_the_app_and_are_not_counted_as_models() {
    // WorkBuddy 要读 models.json，不能读到真实目录
    let _home = TestHome::new();
    let _env = crate::test_support::EnvVars::new()
        .remove("WORKBUDDY_CONFIG_DIR")
        .remove("WORKBUDDY_AI_CONFIG_DIR");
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

/// 官方登录卡点了去应用页，不当成一家模型去添加。
#[test]
#[serial_test::serial]
fn stepcode_official_card_opens_app_instead_of_adding_a_model() {
    let _home = TestHome::new();
    let _agent = crate::stepcode_config::test_support::TestAgentDir::new();
    let app = AppType::StepCode;
    let mut official = provider(serde_json::json!({}), serde_json::json!({}));
    official.id = "step-login".into();
    official.category = Some("official".into());
    let rows = [(official.id.clone(), official.clone())]
        .into_iter()
        .collect();
    let db = crate::database::Database::memory().unwrap();
    assert_eq!(added_provider_ids(&db, &app, &rows), Some(vec![]));
    assert!(provider_entry(&app, &official, &TrayAccountLabels::default()).opens_app);
}

/// 绑定的账号不在这台电脑上的官方卡不进托盘。
#[test]
#[serial_test::serial]
fn stepcode_bound_official_cards_follow_local_accounts_in_tray_snapshot() {
    let _home = TestHome::new();
    let _agent = crate::stepcode_config::test_support::TestAgentDir::new();
    let state = state();
    let app = AppType::StepCode;
    for (id, account_id) in [
        ("step-saved", "acct-saved"),
        ("step-missing", "acct-missing"),
    ] {
        let mut card = provider(
            serde_json::json!({"authBinding": {
                "source": "managed_account",
                "authProvider": "stepcode_oauth",
                "accountId": account_id
            }}),
            serde_json::json!({}),
        );
        card.id = id.into();
        card.category = Some("official".into());
        state.db.save_provider(&app, &card).unwrap();
    }

    let data_dir = crate::config::get_app_config_dir();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(
        data_dir.join("stepcode_accounts.json"),
        serde_json::json!({
            "version": 1,
            "accounts": {
                "acct-saved": {
                    "id": "acct-saved",
                    "profile": "step_plan",
                    "login": "saved@step.test",
                    "auth_entry": {"type": "oauth"},
                    "authenticated_at": 100
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let accounts = TrayAccountLabels::load_from_disk(&data_dir, Default::default());
    let snapshot =
        collect_app_snapshot(&state, &AppSettings::default(), &app, &[], &accounts).unwrap();
    let ids: Vec<_> = snapshot.providers.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["step-saved"]);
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
            "zcode": false, "qoder": false, "stepcode": false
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

    let entries = collect_model(&state, CollectInputs::default()).entries;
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

#[test]
#[serial_test::serial]
fn collect_model_reports_service_down_and_startup_failures() {
    let _home = TestHome::new();
    let state = state();
    save(&state, &AppType::Claude, "glm", "GLM");
    save(&state, &AppType::Codex, "deepseek", "DeepSeek");
    crate::settings::set_current_provider(&AppType::Claude, Some("glm")).unwrap();
    crate::settings::set_current_provider(&AppType::Codex, Some("deepseek")).unwrap();
    let only_claude_and_codex: VisibleApps = serde_json::from_value(serde_json::json!({
        "claude": true, "claude-desktop": false, "codex": true, "gemini": false,
        "grokbuild": false, "opencode": false, "openclaw": false, "hermes": false,
        "pi": false, "mcode": false, "kimi": false, "agy": false, "omp": false,
        "dsh": false, "copilot": false, "workbuddy": false, "codebuddy": false,
        "zcode": false, "qoder": false, "stepcode": false
    }))
    .unwrap();
    crate::settings::update_settings(AppSettings {
        visible_apps: Some(only_claude_and_codex),
        language: Some("zh".into()),
        ..crate::settings::get_settings()
    })
    .unwrap();
    // Claude Code 在路由，但路由服务没在跑；Codex 启动时没接上路由、已回到直连
    crate::mode::state::update(&crate::live::engine::DeviceStore::for_device(), |live| {
        let claude = live.apps.entry("claude".to_string()).or_default();
        claude.mode = Some(crate::mode::state::Mode::Proxy);
        claude.proxy_route = Some("glm".to_string());
    })
    .unwrap();

    let model = collect_model(
        &state,
        CollectInputs {
            service_running: false,
            startup_failures: vec!["codex".to_string()],
            ..Default::default()
        },
    );
    let texts: Vec<String> = model
        .entries
        .iter()
        .take(3)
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
            "路由服务没在运行（端口 15721）",
            "Codex：上次的路由没能接上，已回到直连",
            "---"
        ]
    );
    assert!(model.indicator.has_dot);
    assert_eq!(
        model.indicator.tooltip,
        "CC Switch · 需要处理：路由服务没在运行（端口 15721）"
    );
    let titles = crate::tray::model::app_titles(&model.entries);
    assert!(titles.contains(&(
        AppType::Claude,
        "Claude Code · 路由 · GLM · 需要处理".to_string()
    )));
    assert!(titles.contains(&(AppType::Codex, "Codex · DeepSeek · 需要处理".to_string())));

    // 路由服务在跑、Codex 的问题处理过了：没有问题、没有圆点
    crate::tray::status::clear_app_problems(&AppType::Codex);
    let calm = collect_model(
        &state,
        CollectInputs {
            service_running: true,
            startup_failures: vec!["codex".to_string()],
            ..Default::default()
        },
    );
    assert!(!calm.indicator.has_dot);
    assert_eq!(calm.indicator.tooltip, "CC Switch");

    crate::settings::set_current_provider(&AppType::Claude, None).unwrap();
    crate::settings::set_current_provider(&AppType::Codex, None).unwrap();
}

// ─── 同名卡的区分词：托管账号名（照上游 `tray/tests.rs` 迁来）───

fn bound_card(
    id: &str,
    settings: serde_json::Value,
    auth_provider: &str,
    account_id: Option<&str>,
) -> Provider {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": id,
        "settingsConfig": settings,
        "category": "official",
        "meta": {
            "authBinding": account_id.map(|id| serde_json::json!({
                "source": "managed_account",
                "authProvider": auth_provider,
                "accountId": id
            }))
        }
    }))
    .unwrap()
}

#[test]
fn claude_bound_card_hint_shows_account_unless_noted() {
    let accounts = TrayAccountLabels {
        claude: HashMap::from([("acct-1".to_string(), "me@example.com".to_string())]),
        ..Default::default()
    };
    let claude = |account| {
        bound_card(
            "claude",
            serde_json::json!({"env": {}}),
            "claude_official",
            account,
        )
    };
    let mut provider = claude(Some("acct-1"));
    provider.website_url = Some("https://www.anthropic.com".to_string());
    assert_eq!(
        provider_hint(&AppType::Claude, &provider, &accounts).as_deref(),
        Some("me@example.com")
    );
    provider.notes = Some("Work".to_string());
    assert_eq!(
        provider_hint(&AppType::Claude, &provider, &accounts).as_deref(),
        Some("Work")
    );
    // 账号不在这台电脑上：退回官网域名
    let mut missing = claude(Some("acct-2"));
    missing.website_url = Some("https://www.anthropic.com".to_string());
    assert_eq!(
        provider_hint(&AppType::Claude, &missing, &accounts).as_deref(),
        Some("www.anthropic.com")
    );
}

#[test]
fn grok_official_card_hint_shows_only_its_bound_account() {
    let accounts = TrayAccountLabels {
        xai: ManagedAccountLabels::from_parts((
            HashMap::from([
                ("xai-default".to_string(), "default@x.ai".to_string()),
                ("user-1".to_string(), "bound@x.ai".to_string()),
            ]),
            Some("xai-default".to_string()),
        )),
        ..Default::default()
    };
    let grok = |account| {
        let mut provider = bound_card(
            "grok",
            serde_json::json!({"config": ""}),
            "xai_oauth",
            account,
        );
        provider.website_url = Some("https://x.ai/grok".to_string());
        provider
    };
    let mut bound = grok(Some(" user-1 "));
    assert_eq!(
        provider_hint(&AppType::GrokBuild, &bound, &accounts).as_deref(),
        Some("bound@x.ai")
    );
    bound.notes = Some("Personal".to_string());
    assert_eq!(
        provider_hint(&AppType::GrokBuild, &bound, &accounts).as_deref(),
        Some("Personal")
    );
    // 绑定的账号已删除、或没绑账号（跟随 Grok CLI 登录）：不回落授权中心默认账号
    for provider in [grok(Some("deleted")), grok(None)] {
        assert_eq!(
            provider_hint(&AppType::GrokBuild, &provider, &accounts).as_deref(),
            Some("x.ai")
        );
    }
}

#[test]
fn agy_official_card_hint_shows_only_its_bound_account() {
    let accounts = TrayAccountLabels {
        agy: HashMap::from([("acct-1".to_string(), "me@gmail.test".to_string())]),
        ..Default::default()
    };
    let agy = |account| {
        let mut provider = bound_card(
            "agy",
            serde_json::json!({"env": {}, "config": {}}),
            "agy_oauth",
            account,
        );
        provider.website_url = Some("https://antigravity.google".to_string());
        provider
    };
    assert_eq!(
        provider_hint(&AppType::Agy, &agy(Some("acct-1")), &accounts).as_deref(),
        Some("me@gmail.test")
    );
    // 没绑号的跟随 agy 当前登录，绑的号不在本机：都退回官网域名
    for provider in [agy(None), agy(Some("gone"))] {
        assert_eq!(
            provider_hint(&AppType::Agy, &provider, &accounts).as_deref(),
            Some("antigravity.google")
        );
    }
}

#[test]
fn managed_oauth_card_hints_show_account_instead_of_website() {
    let accounts = TrayAccountLabels {
        codex: ManagedAccountLabels::from_parts((
            HashMap::from([
                (
                    "codex-default".to_string(),
                    "default@openai.test".to_string(),
                ),
                ("codex-work".to_string(), "work@openai.test".to_string()),
            ]),
            Some("codex-default".to_string()),
        )),
        copilot: ManagedAccountLabels::from_parts((
            HashMap::from([
                ("gh-1".to_string(), "octocat".to_string()),
                ("gh-2".to_string(), "hubot".to_string()),
            ]),
            Some("gh-1".to_string()),
        )),
        xai: ManagedAccountLabels::from_parts((
            HashMap::from([
                ("xai-1".to_string(), "grok@x.ai".to_string()),
                ("xai-2".to_string(), "work@x.ai".to_string()),
            ]),
            Some("xai-1".to_string()),
        )),
        ..Default::default()
    };

    // Codex 官方卡：绑了托管账号就显示账号，缺失不回落默认账号，手动备注优先
    let codex = |account| {
        let mut provider = bound_card(
            "codex",
            serde_json::json!({"auth": {}, "config": ""}),
            "codex_oauth",
            account,
        );
        provider.website_url = Some("https://chatgpt.com/codex".to_string());
        provider
    };
    let mut codex_bound = codex(Some("codex-work"));
    assert_eq!(
        provider_hint(&AppType::Codex, &codex_bound, &accounts).as_deref(),
        Some("work@openai.test")
    );
    codex_bound.notes = Some("Personal".to_string());
    assert_eq!(
        provider_hint(&AppType::Codex, &codex_bound, &accounts).as_deref(),
        Some("Personal")
    );
    assert_eq!(
        provider_hint(&AppType::Codex, &codex(Some("deleted")), &accounts).as_deref(),
        Some("chatgpt.com")
    );
    // Codex 官方卡未绑账号（CLI 原生登录），即便 preset 带 providerType=codex_oauth 也不回落默认托管账号
    let mut codex_native = codex(None);
    codex_native.meta.as_mut().unwrap().provider_type = Some("codex_oauth".to_string());
    assert_eq!(
        provider_hint(&AppType::Codex, &codex_native, &accounts).as_deref(),
        Some("chatgpt.com")
    );

    // Claude / Claude Desktop 里的 Codex OAuth 反代卡：绑定用绑定账号，未绑定回落默认账号，缺失不回落
    let codex_proxy = |account_id: Option<&str>| -> Provider {
        serde_json::from_value(serde_json::json!({
            "id": "claude-codex",
            "name": "Codex",
            "websiteUrl": "https://openai.com/chatgpt/pricing",
            "settingsConfig": {
                "env": { "ANTHROPIC_BASE_URL": "https://chatgpt.com/backend-api/codex" }
            },
            "meta": {
                "providerType": "codex_oauth",
                "authBinding": account_id.map(|id| serde_json::json!({
                    "source": "managed_account",
                    "authProvider": "codex_oauth",
                    "accountId": id
                }))
            }
        }))
        .unwrap()
    };
    assert_eq!(
        provider_hint(&AppType::Claude, &codex_proxy(None), &accounts).as_deref(),
        Some("default@openai.test")
    );
    assert_eq!(
        provider_hint(
            &AppType::ClaudeDesktop,
            &codex_proxy(Some("codex-work")),
            &accounts
        )
        .as_deref(),
        Some("work@openai.test")
    );
    assert_eq!(
        provider_hint(&AppType::Claude, &codex_proxy(Some("deleted")), &accounts).as_deref(),
        Some("openai.com")
    );

    // GitHub Copilot 反代卡：支持未绑定默认、authBinding、旧 githubAccountId 与旧 templateType
    let copilot_proxy = |meta: serde_json::Value| -> Provider {
        serde_json::from_value(serde_json::json!({
            "id": "claude-copilot",
            "name": "GitHub Copilot",
            "websiteUrl": "https://github.com/features/copilot",
            "settingsConfig": { "env": {} },
            "meta": meta
        }))
        .unwrap()
    };
    assert_eq!(
        provider_hint(
            &AppType::Claude,
            &copilot_proxy(serde_json::json!({ "providerType": "github_copilot" })),
            &accounts
        )
        .as_deref(),
        Some("octocat")
    );
    assert_eq!(
        provider_hint(
            &AppType::Codex,
            &copilot_proxy(serde_json::json!({
                "providerType": "github_copilot",
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "github_copilot",
                    "accountId": "gh-2"
                }
            })),
            &accounts
        )
        .as_deref(),
        Some("hubot")
    );
    assert_eq!(
        provider_hint(
            &AppType::Claude,
            &copilot_proxy(serde_json::json!({
                "usage_script": {
                    "enabled": true,
                    "language": "javascript",
                    "code": "",
                    "templateType": "github_copilot"
                },
                "githubAccountId": "gh-2"
            })),
            &accounts
        )
        .as_deref(),
        Some("hubot")
    );
    assert_eq!(
        provider_hint(
            &AppType::Claude,
            &copilot_proxy(serde_json::json!({
                "providerType": "github_copilot",
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "github_copilot",
                    "accountId": "deleted"
                }
            })),
            &accounts
        )
        .as_deref(),
        Some("github.com")
    );

    // xAI OAuth 反代卡
    let xai_proxy = |account_id: Option<&str>| -> Provider {
        serde_json::from_value(serde_json::json!({
            "id": "claude-xai",
            "name": "xAI (Grok)",
            "websiteUrl": "https://x.ai/grok",
            "settingsConfig": { "env": {} },
            "meta": {
                "providerType": "xai_oauth",
                "authBinding": account_id.map(|id| serde_json::json!({
                    "source": "managed_account",
                    "authProvider": "xai_oauth",
                    "accountId": id
                }))
            }
        }))
        .unwrap()
    };
    assert_eq!(
        provider_hint(&AppType::Claude, &xai_proxy(None), &accounts).as_deref(),
        Some("grok@x.ai")
    );
    assert_eq!(
        provider_hint(&AppType::GrokBuild, &xai_proxy(Some("xai-2")), &accounts).as_deref(),
        Some("work@x.ai")
    );
    assert_eq!(
        provider_hint(&AppType::Claude, &xai_proxy(Some("deleted")), &accounts).as_deref(),
        Some("x.ai")
    );
}

#[test]
fn tray_account_labels_load_from_disk_reads_all_managed_stores() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("codex_oauth_auth.json"),
        serde_json::json!({
            "version": 2,
            "default_account_id": "cx-1",
            "accounts": {
                "cx-1": {
                    "account_id": "cx-1",
                    "email": "alice@openai.test",
                    "refresh_token": "rt",
                    "authenticated_at": 100
                },
                "cx-2": {
                    "account_id": "cx-2",
                    "chatgpt_account_id": "ws-2",
                    "refresh_token": "rt2",
                    "authenticated_at": 200
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("copilot_auth.json"),
        serde_json::json!({
            "version": 3,
            "default_account_id": "42",
            "accounts": {
                "42": {
                    "github_token": "ghu_x",
                    "user": { "login": "octocat", "id": 42 },
                    "authenticated_at": 100
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("xai_oauth_auth.json"),
        serde_json::json!({
            "version": 1,
            "accounts": {
                "x1": {
                    "account_id": "x1",
                    "login": "grok@x.ai",
                    "refresh_token": "rt",
                    "authenticated_at": 100
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let agy = HashMap::from([("g1".to_string(), "me@gmail.test".to_string())]);
    let loaded = TrayAccountLabels::load_from_disk(dir.path(), agy);
    assert_eq!(loaded.codex.resolve(None, true), Some("alice@openai.test"));
    assert_eq!(
        loaded.codex.resolve(Some("cx-2"), false),
        Some("ChatGPT (ws-2)")
    );
    assert_eq!(loaded.copilot.resolve(None, true), Some("octocat"));
    assert_eq!(loaded.xai.resolve(None, true), Some("grok@x.ai"));
    assert_eq!(
        loaded.agy.get("g1").map(String::as_str),
        Some("me@gmail.test")
    );

    // 没有账号文件时都是空的
    let empty =
        TrayAccountLabels::load_from_disk(tempfile::tempdir().unwrap().path(), HashMap::new());
    assert_eq!(empty.codex.resolve(None, true), None);
    assert_eq!(empty.copilot.resolve(None, true), None);
}
