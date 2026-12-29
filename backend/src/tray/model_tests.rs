//! 菜单模型的用例（照上游 `src-tauri/src/tray/tests.rs` 测菜单模型那一层迁来，去掉轻量模式、
//! 装更新等 Web 没有的部分）。

use super::*;
use crate::tray::quota::{tier_line, QuotaFailure};

fn en() -> TrayTexts {
    TrayTexts::from_language(Some("en"))
}

fn zh() -> TrayTexts {
    TrayTexts::from_language(Some("zh"))
}

fn ja() -> TrayTexts {
    TrayTexts::from_language(Some("ja"))
}

fn entry(id: &str, name: &str) -> ProviderEntry {
    ProviderEntry {
        id: id.to_string(),
        name: name.to_string(),
        hint: None,
        needs_routing: false,
        official: false,
        blocked_from_routing: false,
        opens_app: false,
    }
}

fn snapshot(app: AppType, mode: TrayMode, providers: Vec<ProviderEntry>) -> AppSnapshot {
    AppSnapshot {
        app,
        mode,
        current_id: providers.first().map(|p| p.id.clone()),
        providers,
        queue: Vec::new(),
        stack_members: Vec::new(),
        added: None,
        quota: None,
        service_down: false,
        needs_attention: false,
        profiles: None,
    }
}

fn now() -> chrono::DateTime<chrono::Local> {
    chrono::Local::now()
}

fn model(apps: &[AppSnapshot]) -> Vec<TrayEntry> {
    build_menu_model(&zh(), &MenuStatus::default(), apps, now())
}

fn model_with(problems: &[TrayProblem], apps: &[AppSnapshot]) -> Vec<TrayEntry> {
    let status = MenuStatus {
        problems: problems.to_vec(),
        ..Default::default()
    };
    build_menu_model(&zh(), &status, apps, now())
}

fn text_of(entry: &TrayEntry) -> String {
    match entry {
        TrayEntry::Item { text, .. }
        | TrayEntry::Check { text, .. }
        | TrayEntry::Submenu { text, .. } => text.clone(),
        TrayEntry::Separator => "---".to_string(),
    }
}

fn texts_of(entries: &[TrayEntry]) -> Vec<String> {
    entries.iter().map(text_of).collect()
}

fn children_of(menu: &[TrayEntry], app: &AppType) -> Vec<TrayEntry> {
    menu.iter()
        .find_map(|entry| match entry {
            TrayEntry::Submenu {
                app: Some(a),
                children,
                ..
            } if a == app => Some(children.clone()),
            _ => None,
        })
        .expect("submenu")
}

#[test]
fn texts_follow_interface_language_and_default_to_chinese() {
    assert_eq!(TrayTexts::from_language(None).quit, "退出");
    assert_eq!(zh().quit, "退出");
    assert_eq!(en().quit, "Quit");
    assert_eq!(TrayTexts::from_language(Some("en-US")).quit, "Quit");
    assert_eq!(ja().quit, "終了");
    // 不认识的语言退回中文
    assert_eq!(TrayTexts::from_language(Some("de")).quit, "退出");
    for texts in [zh(), en(), ja()] {
        assert_ne!(texts.quit, texts.quit_stops_routing);
        assert!(texts.quit_stops_routing.starts_with(texts.quit));
        assert!(texts.header_stack_default.contains("{name}"));
        assert!(texts.added_count.contains("{count}"));
        assert!(texts.open_app_page.contains("{app}"));
    }
}

#[test]
fn mode_names_follow_the_v7_terms_in_every_language() {
    let zh = zh();
    assert_eq!((zh.mode_route, zh.mode_stack), ("路由", "聚合"));
    let en = en();
    assert_eq!((en.mode_route, en.mode_stack), ("Routing", "Aggregation"));
    let ja = ja();
    assert_eq!((ja.mode_route, ja.mode_stack), ("ルーティング", "集約"));
}

#[test]
fn app_names_match_the_sidebar() {
    let names: Vec<&str> = AppType::ALL.iter().map(app_display_name).collect();
    assert_eq!(
        names,
        [
            "Claude Code",
            "Claude Desktop",
            "Codex",
            "Gemini CLI",
            "Grok Build",
            "OpenCode",
            "OpenClaw",
            "Hermes",
            "Pi",
            "MiniMax Code",
            "Kimi Code",
            "DeepSeek Harness",
            "Antigravity",
            "Oh My Pi",
            "Copilot CLI",
            "WorkBuddy",
            "CodeBuddy CLI",
            "ZCode",
            "Qoder CLI",
            "Step Code",
        ]
    );
}

#[test]
fn top_level_order_is_open_apps_quit() {
    let apps = [
        snapshot(
            AppType::Claude,
            TrayMode::Direct,
            vec![entry("kimi", "Kimi For Coding")],
        ),
        snapshot(AppType::GrokBuild, TrayMode::Direct, vec![]),
    ];
    let menu = model(&apps);
    assert_eq!(
        texts_of(&menu),
        [
            "在浏览器中打开 CC Switch",
            "---",
            "Claude Code · Kimi For Coding",
            "Grok Build · 添加供应商…",
            "---",
            "退出",
        ]
    );
    assert!(matches!(&menu[0], TrayEntry::Item { id, .. } if id == SHOW_MAIN_ID));
    assert!(matches!(&menu[3], TrayEntry::Item { id, .. } if id == "nav:add:grokbuild"));
    assert!(matches!(&menu[5], TrayEntry::Item { id, .. } if id == QUIT_ID));
}

#[test]
fn without_apps_the_menu_is_open_and_quit() {
    assert_eq!(
        texts_of(&model(&[])),
        ["在浏览器中打开 CC Switch", "---", "退出"]
    );
}

#[test]
fn direct_submenu_sends_needs_routing_providers_to_the_app_page() {
    let mut copilot = entry("copilot", "GitHub Copilot");
    copilot.needs_routing = true;
    let app = snapshot(
        AppType::Claude,
        TrayMode::Direct,
        vec![entry("kimi", "Kimi For Coding"), copilot],
    );
    let children = children_of(&model(&[app]), &AppType::Claude);
    assert_eq!(
        texts_of(&children),
        [
            "直连",
            "Kimi For Coding",
            "GitHub Copilot（需要路由）…",
            "---",
            "打开 Claude Code 页面"
        ]
    );
    assert!(matches!(
        &children[0],
        TrayEntry::Item { enabled: false, .. }
    ));
    assert!(matches!(
        &children[1],
        TrayEntry::Check { id, checked: true, enabled: true, .. } if id == "prov:claude:kimi"
    ));
    assert!(matches!(
        &children[2],
        TrayEntry::Item { id, enabled: true, .. } if id == "nav:needs:claude:copilot"
    ));
    assert!(matches!(&children[4], TrayEntry::Item { id, .. } if id == "nav:app:claude"));
}

#[test]
fn agy_direct_submenu_has_the_direct_header() {
    let app = snapshot(
        AppType::Agy,
        TrayMode::Direct,
        vec![
            entry("google", "Google Official"),
            entry("packy", "PackyCode"),
        ],
    );
    let children = children_of(&model(&[app]), &AppType::Agy);
    assert_eq!(
        texts_of(&children),
        [
            "直连",
            "Google Official",
            "PackyCode",
            "---",
            "打开 Antigravity 页面"
        ]
    );
}

/// 路由模式下官方卡写「官方订阅不经过路由」，只能直连的第三方卡写「只能直连」。
#[test]
fn agy_route_submenu_explains_why_cards_cannot_route() {
    let mut official = entry("google", "Google Official");
    official.official = true;
    official.blocked_from_routing = true;
    let mut custom_ca = entry("ca", "Corp Gateway");
    custom_ca.blocked_from_routing = true;
    let app = snapshot(
        AppType::Agy,
        TrayMode::Route,
        vec![entry("packy", "PackyCode"), official, custom_ca],
    );
    let children = children_of(&model(&[app]), &AppType::Agy);
    let texts = texts_of(&children);
    assert!(
        texts.contains(&"Google Official（官方订阅不经过路由）".to_string()),
        "{texts:?}"
    );
    assert!(
        texts.contains(&"Corp Gateway（只能直连）".to_string()),
        "{texts:?}"
    );
}

#[test]
fn route_submenu_disables_official_plans_with_the_reason() {
    let mut official = entry("xai", "xAI Official");
    official.official = true;
    official.blocked_from_routing = true;
    let app = snapshot(
        AppType::GrokBuild,
        TrayMode::Route,
        vec![entry("or", "OpenRouter"), official],
    );
    let menu = model(&[app]);
    assert_eq!(text_of(&menu[2]), "Grok Build · 路由 · OpenRouter");
    let children = children_of(&menu, &AppType::GrokBuild);
    assert_eq!(text_of(&children[0]), "路由");
    assert!(
        matches!(&children[2], TrayEntry::Item { enabled: false, text, .. }
        if text == "xAI Official（官方订阅不经过路由）")
    );
}

#[test]
fn failover_submenu_is_read_only_and_lists_only_the_queue() {
    let mut app = snapshot(
        AppType::Claude,
        TrayMode::Failover,
        vec![
            entry("a", "DeepSeek"),
            entry("b", "智谱 GLM Coding Plan"),
            entry("c", "OpenRouter"),
        ],
    );
    app.queue = vec!["a".to_string(), "b".to_string()];
    let children = children_of(&model(&[app]), &AppType::Claude);
    assert_eq!(
        texts_of(&children),
        [
            "路由 · 故障转移开启中",
            "按队列自动选择，要调整请到应用页",
            "1. DeepSeek",
            "2. 智谱 GLM Coding Plan",
            "---",
            "打开 Claude Code 页面"
        ]
    );
    for row in &children[1..4] {
        assert!(
            matches!(
                row,
                TrayEntry::Item { enabled: false, .. } | TrayEntry::Check { enabled: false, .. }
            ),
            "{row:?}"
        );
    }
    assert!(matches!(
        &children[2],
        TrayEntry::Check { checked: true, .. }
    ));
}

#[test]
fn stack_submenu_lists_members_and_the_codex_official_card() {
    let mut official = entry("official", "OpenAI Official");
    official.official = true;
    let mut app = snapshot(
        AppType::Codex,
        TrayMode::Stack,
        vec![
            entry("deepseek", "DeepSeek"),
            entry("kimi", "Kimi For Coding"),
            entry("other", "Not In Stack"),
            official,
        ],
    );
    app.stack_members = vec!["deepseek".to_string(), "kimi".to_string()];
    let menu = model(&[app]);
    assert_eq!(text_of(&menu[2]), "Codex · 聚合 · DeepSeek");
    let children = children_of(&menu, &AppType::Codex);
    assert_eq!(
        texts_of(&children),
        [
            "聚合 · 默认 DeepSeek",
            "DeepSeek",
            "Kimi For Coding",
            "OpenAI Official",
            "---",
            "打开 Codex 页面"
        ]
    );
}

#[test]
fn desktop_uses_the_same_mode_rows_as_the_routing_apps() {
    let mut mapping = entry("kimi", "Kimi For Coding");
    mapping.needs_routing = true;
    let mut official = entry("official", "Claude Desktop Official");
    official.official = true;
    official.blocked_from_routing = true;
    let direct = snapshot(
        AppType::ClaudeDesktop,
        TrayMode::Direct,
        vec![mapping.clone(), official.clone()],
    );
    let children = children_of(&model(&[direct]), &AppType::ClaudeDesktop);
    // 直连下要经路由的卡点了去应用页弹「需要路由」，不直接切。
    assert!(
        matches!(&children[1], TrayEntry::Item { id, .. } if id == "nav:needs:claude-desktop:kimi")
    );

    let mut routed = snapshot(
        AppType::ClaudeDesktop,
        TrayMode::Route,
        vec![mapping, official],
    );
    routed.current_id = Some("kimi".to_string());
    let menu = model(&[routed]);
    assert_eq!(text_of(&menu[2]), "Claude Desktop · 路由 · Kimi For Coding");
    let children = children_of(&menu, &AppType::ClaudeDesktop);
    assert!(
        matches!(&children[1], TrayEntry::Check { id, checked: true, .. } if id == "prov:claude-desktop:kimi")
    );
}

#[test]
fn needs_attention_takes_the_end_of_the_app_row() {
    let mut app = snapshot(
        AppType::Codex,
        TrayMode::Direct,
        vec![entry("deepseek", "DeepSeek")],
    );
    app.needs_attention = true;
    assert_eq!(app_row_title(&zh(), &app), "Codex · DeepSeek · 需要处理");
}

#[test]
fn projects_live_inside_the_app_submenu() {
    let mut app = snapshot(
        AppType::Codex,
        TrayMode::Direct,
        vec![entry("deepseek", "DeepSeek")],
    );
    app.profiles = Some(ProfileSection {
        scope: "codex",
        items: vec![
            ("p1".to_string(), "个人项目".to_string()),
            ("p2".to_string(), "公司项目".to_string()),
        ],
        current: Some("p2".to_string()),
    });
    let children = children_of(&model(&[app]), &AppType::Codex);
    assert_eq!(
        texts_of(&children),
        [
            "直连",
            "DeepSeek",
            "---",
            "项目",
            "不使用项目",
            "个人项目",
            "公司项目",
            "---",
            "打开 Codex 页面"
        ]
    );
    assert!(
        matches!(&children[4], TrayEntry::Check { id, checked: false, .. } if id == "profile_none_codex")
    );
    assert!(
        matches!(&children[6], TrayEntry::Check { id, checked: true, .. } if id == "profile_codex_p2")
    );
}

#[test]
fn long_and_duplicate_names_stay_readable() {
    let long = "An Extremely Long Provider Name That Keeps Going On";
    let mut first = entry("a", "OpenAI Official");
    first.hint = Some("me@example.com".to_string());
    let second = entry("b", "OpenAI Official");
    let third = entry("c", long);
    let names = display_names(&[&first, &second, &third]);
    assert_eq!(names[0], "OpenAI Official · me@example.com");
    assert_eq!(names[1], "OpenAI Official #2");
    assert_eq!(names[2].chars().count(), MAX_NAME_CHARS);
    assert!(names[2].ends_with('…'));
}

#[test]
fn stack_header_falls_back_to_the_generic_word_without_a_default() {
    let mut app = snapshot(
        AppType::Claude,
        TrayMode::Stack,
        vec![entry("deepseek", "DeepSeek")],
    );
    app.current_id = None;
    app.stack_members = vec!["deepseek".to_string()];
    let children = children_of(&model(std::slice::from_ref(&app)), &AppType::Claude);
    assert_eq!(text_of(&children[0]), "聚合 · 默认供应商");
    app.current_id = Some("deepseek".to_string());
    let menu = build_menu_model(&en(), &MenuStatus::default(), &[app], now());
    let children = children_of(&menu, &AppType::Claude);
    assert_eq!(text_of(&children[0]), "Aggregation · Default: DeepSeek");
}

#[test]
fn quit_says_routing_stops_only_while_it_is_in_use() {
    let quit_text = |texts: &TrayTexts, routing: bool| {
        let status = MenuStatus {
            routing_in_use: routing,
            ..Default::default()
        };
        let menu = build_menu_model(texts, &status, &[], now());
        match menu.last() {
            Some(TrayEntry::Item { id, text, .. }) if id == QUIT_ID => text.clone(),
            other => panic!("last entry is not quit: {other:?}"),
        }
    };
    assert_eq!(quit_text(&zh(), false), "退出");
    assert_eq!(quit_text(&zh(), true), "退出（会停止路由）");
    assert_eq!(quit_text(&en(), true), "Quit (stops routing)");
    assert_eq!(quit_text(&ja(), true), "終了（ルーティングが停止します）");
}

fn additive(added: Option<Vec<&str>>) -> AppSnapshot {
    let mut snapshot = snapshot(
        AppType::OpenCode,
        TrayMode::Additive,
        vec![entry("a", "Alpha"), entry("b", "Beta")],
    );
    snapshot.current_id = None;
    snapshot.added = added.map(|ids| ids.into_iter().map(str::to_string).collect());
    snapshot
}

#[test]
fn additive_rows_check_what_is_added_and_click_to_add() {
    let snapshot = additive(Some(vec!["a"]));
    assert_eq!(app_row_title(&zh(), &snapshot), "OpenCode · 已添加 1 家");
    assert_eq!(
        provider_rows(&zh(), &snapshot),
        vec![
            TrayEntry::check("prov:opencode:a", "Alpha", true, true),
            TrayEntry::check("prov:opencode:b", "Beta", true, false),
        ]
    );
    // 没有路由模式的累加式应用：子菜单标题是「点一家添加到配置」
    assert_eq!(
        text_of(&app_children(&zh(), &snapshot, now())[0]),
        "点一家添加到配置"
    );
}

#[test]
fn additive_rows_cannot_be_clicked_when_the_config_is_unreadable() {
    let snapshot = additive(None);
    assert_eq!(app_row_title(&zh(), &snapshot), "OpenCode · 读不到配置文件");
    assert_eq!(
        provider_rows(&zh(), &snapshot),
        vec![
            TrayEntry::label("info:opencode:blocked:a", "Alpha"),
            TrayEntry::label("info:opencode:blocked:b", "Beta"),
        ]
    );
}

#[test]
fn login_cards_in_additive_apps_open_the_app_page() {
    let mut login = entry("login", "Official");
    login.opens_app = true;
    let mut snapshot = snapshot(
        AppType::Copilot,
        TrayMode::Additive,
        vec![login, entry("custom", "Custom")],
    );
    snapshot.added = Some(vec!["custom".into()]);
    let rows = provider_rows(&en(), &snapshot);
    let card_id = "nav:app:copilot:card:login";
    assert_eq!(rows[0], TrayEntry::item(card_id, "Official"));
    assert_eq!(
        parse_action(card_id),
        Some(TrayAction::Open(TrayNavigation::app(&AppType::Copilot)))
    );
    assert_eq!(
        rows[1],
        TrayEntry::check("prov:copilot:custom", "Custom", true, true)
    );
    snapshot.added = None;
    assert_eq!(provider_rows(&en(), &snapshot)[0], rows[0]);
}

#[test]
fn nav_ids_parse_into_navigation_requests() {
    assert_eq!(
        parse_nav_id("nav:needs:claude:pkg:with:colons"),
        Some(TrayNavigation {
            app: Some("claude".to_string()),
            intent: Some("needsRoute"),
            provider_id: Some("pkg:with:colons".to_string()),
            ..Default::default()
        })
    );
    assert_eq!(
        parse_nav_id("nav:app:claude-desktop:quota"),
        Some(TrayNavigation::app(&AppType::ClaudeDesktop))
    );
    assert_eq!(
        parse_nav_id("nav:add:grokbuild"),
        Some(TrayNavigation {
            app: Some("grokbuild".to_string()),
            intent: Some("add"),
            ..Default::default()
        })
    );
    assert_eq!(
        parse_nav_id("nav:settings:routing"),
        Some(TrayNavigation {
            section: Some("routing".to_string()),
            ..Default::default()
        })
    );
    assert_eq!(parse_nav_id("nav:settings:"), None);
    assert_eq!(parse_nav_id("nav:main"), Some(TrayNavigation::default()));
    assert_eq!(parse_nav_id("nav:needs:claude"), None);
    assert_eq!(parse_nav_id("nav:app:nope"), None);
    assert_eq!(parse_nav_id("prov:claude:x"), None);
}

#[test]
fn navigation_urls_carry_the_app_and_intent() {
    let base = "http://127.0.0.1:8890/";
    assert_eq!(TrayNavigation::default().url(base), base);
    assert_eq!(
        TrayNavigation::app(&AppType::ClaudeDesktop).url(base),
        "http://127.0.0.1:8890/?app=claude-desktop"
    );
    assert_eq!(
        parse_nav_id("nav:add:codex").unwrap().url(base),
        "http://127.0.0.1:8890/?app=codex&intent=add"
    );
    // 供应商 id 里的特殊字符要编码
    assert_eq!(
        TrayNavigation::needs_route(&AppType::Claude, "a b&c").url(base),
        "http://127.0.0.1:8890/?app=claude&intent=needsRoute&providerId=a+b%26c"
    );
    assert_eq!(
        TrayNavigation::app(&AppType::Codex).url("http://[::1]:3000/"),
        "http://[::1]:3000/?app=codex"
    );
    // 问题区「路由服务没在运行」去设置的本地路由分组
    assert_eq!(
        parse_nav_id("nav:settings:routing").unwrap().url(base),
        "http://127.0.0.1:8890/?section=routing"
    );
}

#[test]
fn menu_ids_parse_into_actions() {
    assert_eq!(
        parse_action(SHOW_MAIN_ID),
        Some(TrayAction::Open(TrayNavigation::default()))
    );
    assert_eq!(parse_action(QUIT_ID), Some(TrayAction::Quit));
    assert_eq!(
        parse_action("prov:claude-desktop:id:with:colons"),
        Some(TrayAction::Provider {
            app: AppType::ClaudeDesktop,
            provider_id: "id:with:colons".to_string(),
        })
    );
    assert_eq!(parse_action("prov:nope:x"), None);
    assert_eq!(parse_action("prov:claude:"), None);
    assert_eq!(
        parse_action("profile_none_claude-desktop"),
        Some(TrayAction::Profile {
            scope: "claude-desktop".to_string(),
            profile_id: None,
        })
    );
    assert_eq!(
        parse_action("profile_codex_5f0c-uuid"),
        Some(TrayAction::Profile {
            scope: "codex".to_string(),
            profile_id: Some("5f0c-uuid".to_string()),
        })
    );
    // 说明行、子菜单标题不是动作
    assert_eq!(parse_action("info:codex:header"), None);
    assert_eq!(parse_action("submenu_codex"), None);
}

/// 模型里产出的每个可点 id 都能解析成动作（别让一行写错 id 的菜单点了没反应）。
#[test]
fn every_enabled_entry_in_the_model_is_an_action() {
    let mut copilot = entry("copilot", "GitHub Copilot");
    copilot.needs_routing = true;
    let mut direct = snapshot(
        AppType::Claude,
        TrayMode::Direct,
        vec![entry("kimi", "Kimi"), copilot],
    );
    direct.profiles = Some(ProfileSection {
        scope: "claude",
        items: vec![("p1".to_string(), "P".to_string())],
        current: None,
    });
    let apps = [
        direct,
        additive(Some(vec!["a"])),
        snapshot(AppType::Gemini, TrayMode::Direct, vec![]),
    ];
    fn walk(entries: &[TrayEntry]) {
        for entry in entries {
            match entry {
                TrayEntry::Item {
                    id, enabled: true, ..
                }
                | TrayEntry::Check {
                    id, enabled: true, ..
                } => assert!(parse_action(id).is_some(), "{id}"),
                TrayEntry::Submenu { children, .. } => walk(children),
                _ => {}
            }
        }
    }
    walk(&model(&apps));
    // 问题行、「还有 N 个」、额度说明行也都能点
    let mut quota_app = snapshot(AppType::Codex, TrayMode::Direct, vec![entry("a", "A")]);
    quota_app.quota = Some(QuotaView::Failed(QuotaFailure::Other));
    walk(&model_with(&all_problems(), &[quota_app]));
}

fn all_problems() -> Vec<TrayProblem> {
    vec![
        TrayProblem::QuitFailed {
            reason: "claude: busy".to_string(),
        },
        TrayProblem::ServiceDown { port: 15721 },
        TrayProblem::AttachFailed {
            app: AppType::Claude,
            stack: false,
        },
        TrayProblem::SwitchFailed {
            app: AppType::Codex,
            reason: "config.toml 格式有误".to_string(),
        },
    ]
}

// ─── 问题区 / 反馈行 / 额度标题（照上游 `tray/tests.rs` 迁来）───

#[test]
fn service_down_shows_the_problem_row_and_needs_attention_instead_of_quota() {
    let mut mapping = entry("kimi", "Kimi For Coding");
    mapping.needs_routing = true;
    let mut desktop = snapshot(AppType::ClaudeDesktop, TrayMode::Route, vec![mapping]);
    desktop.service_down = true;
    desktop.quota = Some(QuotaView::Lines(vec![tier_line(
        &zh(),
        zh().tier_weekly,
        20.0,
        None,
    )]));
    let mut apps = [desktop];
    let problems = [TrayProblem::ServiceDown { port: 15721 }];
    mark_attention(&mut apps, &problems);
    let menu = model_with(&problems, &apps);
    assert_eq!(text_of(&menu[0]), "路由服务没在运行（端口 15721）");
    assert!(
        matches!(&menu[0], TrayEntry::Item { id, enabled: true, .. } if id == "nav:settings:routing")
    );
    assert_eq!(text_of(&menu[1]), "---");
    assert_eq!(text_of(&menu[2]), "在浏览器中打开 CC Switch");
    assert_eq!(
        text_of(&menu[4]),
        "Claude Desktop · 路由 · Kimi For Coding · 需要处理"
    );
    // 子菜单和其他路由应用一样以模式标题开头，服务没在跑由顶部问题区说。
    let children = children_of(&menu, &AppType::ClaudeDesktop);
    assert_eq!(text_of(&children[0]), "路由");
}

#[test]
fn problem_area_keeps_two_rows_then_says_how_many_more() {
    let problems = &all_problems()[1..];
    let menu = model_with(problems, &[]);
    assert_eq!(
        texts_of(&menu[..4]),
        [
            "路由服务没在运行（端口 15721）",
            "Claude Code：上次的路由没能接上，已回到直连",
            "还有 1 个问题，打开 CC Switch 查看",
            "---"
        ]
    );
    assert!(matches!(&menu[2], TrayEntry::Item { id, .. } if id == "nav:main"));
    let switch = model_with(&problems[2..], &[]);
    assert_eq!(
        text_of(&switch[0]),
        "Codex 没切换成功：config.toml 格式有误"
    );
    assert!(matches!(&switch[0], TrayEntry::Item { id, .. } if id == "nav:app:codex:failed"));
    // 退出失败（Web 独有）：点了回首页
    let quit = model_with(&all_problems()[..1], &[]);
    assert_eq!(text_of(&quit[0]), "退出失败：claude: busy");
    assert!(matches!(&quit[0], TrayEntry::Item { id, enabled: true, .. } if id == "nav:main"));
    // 原因太长时截断
    let long = model_with(
        &[TrayProblem::SwitchFailed {
            app: AppType::Codex,
            reason: "x".repeat(500),
        }],
        &[],
    );
    assert!(text_of(&long[0]).chars().count() < 80);
}

#[test]
fn problem_rows_name_the_app_they_belong_to() {
    assert_eq!(
        problem_row_app("nav:app:codex:failed"),
        Some(AppType::Codex)
    );
    assert_eq!(
        problem_row_app("nav:app:claude-desktop:attach"),
        Some(AppType::ClaudeDesktop)
    );
    // 额度说明行、打开应用页不算处理问题
    assert_eq!(problem_row_app("nav:app:codex:quota"), None);
    assert_eq!(problem_row_app("nav:app:codex"), None);
    assert_eq!(problem_row_app("nav:app:nope:failed"), None);
}

#[test]
fn problem_texts_in_english_and_japanese() {
    let attach = TrayProblem::AttachFailed {
        app: AppType::Codex,
        stack: true,
    };
    assert_eq!(
        problem_text(&en(), &attach),
        "Codex: Aggregation couldn't reconnect at startup; back to direct"
    );
    assert_eq!(
        problem_text(&ja(), &attach),
        "Codex：前回の集約に再接続できず、直接接続に戻りました"
    );
    let quit = TrayProblem::QuitFailed {
        reason: "boom".to_string(),
    };
    assert_eq!(problem_text(&en(), &quit), "Couldn't quit: boom");
    assert_eq!(problem_text(&ja(), &quit), "終了できませんでした：boom");
}

#[test]
fn quota_title_and_almost_out_suffix_on_the_app_row() {
    let mut app = snapshot(
        AppType::Claude,
        TrayMode::Direct,
        vec![entry("official", "Claude Official")],
    );
    app.quota = Some(QuotaView::Lines(vec![
        tier_line(&zh(), zh().tier_five_hour, 31.0, None),
        tier_line(&zh(), zh().tier_weekly, 95.0, None),
    ]));
    assert_eq!(
        app_row_title(&zh(), &app),
        "Claude Code · Claude Official · 5 小时剩余 69% · 每周剩余 5% · 快用完"
    );
    // 查询失败：标题不写额度，子菜单里写原因（可点，打开应用页）
    app.quota = Some(QuotaView::Failed(QuotaFailure::LoginExpired));
    assert_eq!(app_row_title(&zh(), &app), "Claude Code · Claude Official");
    let children = children_of(&model(&[app]), &AppType::Claude);
    assert!(children.contains(&TrayEntry::item(
        "nav:app:claude:quota",
        "额度查询失败：登录已过期"
    )));
}

#[test]
fn feedback_only_for_switches_that_need_a_client_restart() {
    let name = || "DeepSeek".to_string();
    for app in [AppType::Codex, AppType::Gemini, AppType::GrokBuild] {
        assert_eq!(
            switch_feedback(&app, TrayMode::Direct, name()),
            Some(TrayFeedback::Switched {
                app: app.clone(),
                name: name()
            })
        );
        // 路由 / 故障转移换一家立即生效。
        assert_eq!(switch_feedback(&app, TrayMode::Route, name()), None);
        assert_eq!(switch_feedback(&app, TrayMode::Failover, name()), None);
    }
    assert_eq!(
        switch_feedback(&AppType::Claude, TrayMode::Direct, name()),
        None
    );
    // Desktop 只在启动时读配置：直连、路由换一家都要重启。
    for mode in [TrayMode::Direct, TrayMode::Route] {
        assert!(matches!(
            switch_feedback(&AppType::ClaudeDesktop, mode, name()),
            Some(TrayFeedback::Switched { .. })
        ));
    }
    for app in [AppType::Claude, AppType::Codex] {
        assert!(matches!(
            switch_feedback(&app, TrayMode::Stack, name()),
            Some(TrayFeedback::StackDefault { .. })
        ));
    }
    assert!(matches!(
        switch_feedback(&AppType::OpenCode, TrayMode::Additive, name()),
        Some(TrayFeedback::Added { .. })
    ));
}

#[test]
fn agy_switch_feedback_says_the_desktop_app_needs_a_restart() {
    let feedback =
        switch_feedback(&AppType::Agy, TrayMode::Direct, "Relay".to_string()).expect("feedback");
    assert_eq!(
        feedback_text(&zh(), &feedback),
        "Antigravity 已切换到 Relay，重启 Antigravity 后生效"
    );
}

#[test]
fn feedback_row_is_a_grey_line_after_the_problems() {
    let status = MenuStatus {
        problems: vec![TrayProblem::ServiceDown { port: 15721 }],
        feedback: Some(TrayFeedback::Switched {
            app: AppType::Codex,
            name: "DeepSeek".to_string(),
        }),
        routing_in_use: false,
    };
    let menu = build_menu_model(&zh(), &status, &[], now());
    assert_eq!(
        texts_of(&menu[..4]),
        [
            "路由服务没在运行（端口 15721）",
            "Codex 已切换到 DeepSeek，重启 Codex 后生效",
            "---",
            "在浏览器中打开 CC Switch",
        ]
    );
    assert!(matches!(&menu[1], TrayEntry::Item { enabled: false, .. }));

    let only_feedback = MenuStatus {
        feedback: Some(TrayFeedback::StackDefault {
            app: AppType::Codex,
            name: "Kimi For Coding".to_string(),
        }),
        ..Default::default()
    };
    let menu = build_menu_model(&zh(), &only_feedback, &[], now());
    assert_eq!(
        texts_of(&menu[..3]),
        [
            "Codex 的默认供应商改为 Kimi For Coding，重启 Codex 后生效",
            "---",
            "在浏览器中打开 CC Switch",
        ]
    );
    assert_eq!(
        feedback_text(
            &zh(),
            &TrayFeedback::ProfileApplied {
                app: AppType::Claude,
                name: "公司项目".to_string()
            }
        ),
        "已把项目「公司项目」用到 Claude Code"
    );
    assert_eq!(
        feedback_text(
            &en(),
            &TrayFeedback::Switched {
                app: AppType::ClaudeDesktop,
                name: "DeepSeek".to_string()
            }
        ),
        "Claude Desktop switched to DeepSeek. Restart Claude Desktop to apply"
    );
    assert_eq!(
        feedback_text(
            &ja(),
            &TrayFeedback::Added {
                app: AppType::OpenCode,
                name: "DeepSeek".to_string()
            }
        ),
        "DeepSeek を OpenCode に追加しました"
    );
}

#[test]
fn tooltip_names_the_first_problem_and_is_plain_otherwise() {
    assert_eq!(tray_tooltip(&zh(), &[]), "CC Switch");
    let problems = [
        TrayProblem::ServiceDown { port: 15721 },
        TrayProblem::SwitchFailed {
            app: AppType::Codex,
            reason: "boom".to_string(),
        },
    ];
    assert_eq!(
        tray_tooltip(&zh(), &problems),
        "CC Switch · 需要处理：路由服务没在运行（端口 15721）"
    );
    let long = [TrayProblem::SwitchFailed {
        app: AppType::Codex,
        reason: "x".repeat(500),
    }];
    assert!(tray_tooltip(&en(), &long).chars().count() <= MAX_TOOLTIP_CHARS);
    let indicator = tray_indicator(&zh(), &problems);
    assert!(indicator.has_dot);
    assert!(!tray_indicator(&zh(), &[]).has_dot);
}

#[test]
fn indicator_update_skips_initial_default_tooltip_and_tracks_problem_transitions() {
    let mut applied: Option<(bool, String)> = None;

    // 启动首轮无问题：建图标时已设默认提示，不重复调用 set_icon / set_tooltip
    assert_eq!(
        plan_indicator_update(&mut applied, false, DEFAULT_TRAY_TOOLTIP.to_string(), true),
        (false, false)
    );
    assert_eq!(applied, Some((false, DEFAULT_TRAY_TOOLTIP.to_string())));

    // 同一状态再次同步：完全跳过
    assert_eq!(
        plan_indicator_update(&mut applied, false, DEFAULT_TRAY_TOOLTIP.to_string(), true),
        (false, false)
    );

    // 出现问题：图标和提示都需要更新
    let problem_tip = "CC Switch · 需要处理：路由服务没在运行".to_string();
    assert_eq!(
        plan_indicator_update(&mut applied, true, problem_tip.clone(), true),
        (true, true)
    );
    assert_eq!(applied, Some((true, problem_tip.clone())));

    // 问题恢复：图标和提示都需要恢复
    assert_eq!(
        plan_indicator_update(&mut applied, false, DEFAULT_TRAY_TOOLTIP.to_string(), true),
        (true, true)
    );

    // macOS 禁用提示时只更新图标圆点
    let mut mac_applied: Option<(bool, String)> = None;
    assert_eq!(
        plan_indicator_update(&mut mac_applied, false, String::new(), false),
        (false, false)
    );
    assert_eq!(
        plan_indicator_update(&mut mac_applied, true, String::new(), false),
        (true, false)
    );
}

#[test]
fn quota_updates_change_only_the_app_row_titles() {
    let mut app = snapshot(AppType::Codex, TrayMode::Direct, vec![entry("a", "A")]);
    let before = TrayModel {
        entries: model(std::slice::from_ref(&app)),
        indicator: tray_indicator(&zh(), &[]),
    };
    app.quota = Some(QuotaView::Lines(vec![tier_line(
        &zh(),
        zh().tier_five_hour,
        10.0,
        None,
    )]));
    let after = TrayModel {
        entries: model(std::slice::from_ref(&app)),
        indicator: tray_indicator(&zh(), &[]),
    };
    assert_ne!(before, after);
    assert!(same_except_titles(&before, &after));
    assert_eq!(
        app_titles(&after.entries),
        [(AppType::Codex, "Codex · A · 5 小时剩余 90%".to_string())]
    );
    // 额度快用完且知道重置时间：多一行说明，就不只是标题变了
    let later = (now() + chrono::Duration::days(3)).to_rfc3339();
    app.quota = Some(QuotaView::Lines(vec![tier_line(
        &zh(),
        zh().tier_weekly,
        95.0,
        Some(later),
    )]));
    let with_note = TrayModel {
        entries: model(std::slice::from_ref(&app)),
        indicator: tray_indicator(&zh(), &[]),
    };
    assert!(!same_except_titles(&before, &with_note));
}
