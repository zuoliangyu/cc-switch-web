//! 官方账号卡的用例：前半是升级老用户的数据，后半移植自上游 e34b91cf。

use std::sync::Arc;

use serial_test::serial;

use super::*;
use crate::commands::sync_cards_for_accounts;
use crate::database::is_official_account_card_id;
use crate::services::provider::ProviderService;
use crate::test_support::TestHome;

fn test_state() -> (TestHome, AppState) {
    let home = TestHome::new();
    crate::settings::reload_settings().unwrap();
    let state = AppState::new(Arc::new(Database::memory().unwrap()));
    (home, state)
}

fn entry(id: &str, login: &str) -> OfficialAccountEntry {
    OfficialAccountEntry {
        id: id.to_string(),
        login: login.to_string(),
    }
}

fn saved(entries: &[OfficialAccountEntry]) -> SavedAccounts {
    SavedAccounts {
        entries: entries.to_vec(),
        complete: true,
    }
}

/// 用户自己加的官方卡，可以手动绑一个账号。
fn user_card(app: &AppType, id: &str, account: Option<&str>) -> Provider {
    let account = account.map(|id| entry(id, id));
    let mut card = build_official_card(app, id.to_string(), account.as_ref(), Some(0), 1);
    card.name = format!("我的 {id}");
    card.notes = Some("备注".into());
    card
}

fn agy_relay() -> Provider {
    Provider::with_id(
        "relay".into(),
        "Relay".into(),
        json!({"env":{"GEMINI_API_KEY":"fixture","GOOGLE_GEMINI_BASE_URL":"https://example.test"},"config":{}}),
        None,
    )
}

fn set_current(state: &AppState, app: &AppType, id: &str) {
    state.db.set_current_provider(app, id).unwrap();
    crate::settings::set_current_provider(app, Some(id)).unwrap();
}

fn direct(state: &AppState, app: &AppType) -> Option<String> {
    current::provider_for(&state.db, app, current::Purpose::Direct).unwrap()
}

/// 库里的全部行，按内容比较（确认一个字段都没动）。
fn rows(state: &AppState, app: &AppType) -> std::collections::BTreeMap<String, Value> {
    state
        .db
        .get_all_providers(app)
        .unwrap()
        .into_iter()
        .map(|(id, card)| (id, serde_json::to_value(card).unwrap()))
        .collect()
}

// ─── 升级老用户的数据 ─────────────────────────────────────────────────────────

/// 没存过账号：不建卡，不动已有的卡和当前供应商。
#[test]
#[serial]
fn upgrade_without_accounts_changes_nothing() {
    let (_home, state) = test_state();
    for (app, _) in OFFICIAL_CARD_APPS {
        let card = user_card(app, "mine", None);
        state.db.save_provider(app, &card).unwrap();
        set_current(&state, app, "mine");
        let before = rows(&state, app);
        assert_eq!(
            sync_cards_for_accounts(&state.db, app, &saved(&[]), None, false).unwrap(),
            0,
            "{app}"
        );
        assert_eq!(rows(&state, app), before, "{app}");
        assert_eq!(direct(&state, app).as_deref(), Some("mine"), "{app}");
    }
}

/// 一个 / 多个账号：只补缺的卡。已有的卡一个字段都不变，当前供应商不变；再启动一次什么都不做。
#[test]
#[serial]
fn upgrade_adds_missing_cards_and_keeps_existing_rows_and_current() {
    let (_home, state) = test_state();
    let accounts = [
        entry("manual", "manual@example.com"),
        entry("a", "a@example.com"),
        entry("b", "b@example.com"),
    ];
    for (app, _) in OFFICIAL_CARD_APPS {
        // 手动绑过号的卡（在用），和一张没绑号的旧官方卡
        state
            .db
            .save_provider(app, &user_card(app, "mine", Some("manual")))
            .unwrap();
        state
            .db
            .save_provider(app, &user_card(app, "legacy", None))
            .unwrap();
        set_current(&state, app, "mine");
        let before = rows(&state, app);

        // 只有手动绑过的那个账号：不重复建卡
        assert_eq!(
            sync_cards_for_accounts(&state.db, app, &saved(&accounts[..1]), None, false).unwrap(),
            0,
            "{app}"
        );
        assert_eq!(rows(&state, app), before, "{app}");

        assert_eq!(
            sync_cards_for_accounts(&state.db, app, &saved(&accounts), None, false).unwrap(),
            2,
            "{app}"
        );
        let after = rows(&state, app);
        assert_eq!(after.len(), 4, "{app}");
        for (id, row) in &before {
            assert_eq!(after.get(id), Some(row), "{app}/{id}");
        }
        assert_eq!(direct(&state, app).as_deref(), Some("mine"), "{app}");

        // 第二次启动
        assert_eq!(
            sync_cards_for_accounts(&state.db, app, &saved(&accounts), None, false).unwrap(),
            0,
            "{app}"
        );
        assert_eq!(rows(&state, app), after, "{app}");
        assert_eq!(direct(&state, app).as_deref(), Some("mine"), "{app}");
    }
}

/// 当前卡绑的账号已不在这台电脑：指针移到本机登录卡，那张卡和客户端登录文件都不动。
#[test]
#[serial]
fn upgrade_with_missing_current_account_moves_only_the_pointer() {
    let (_home, state) = test_state();
    let app = AppType::Codex;
    state
        .db
        .save_provider(&app, &user_card(&app, "mine", Some("gone")))
        .unwrap();
    set_current(&state, &app, "mine");
    let auth = crate::codex_config::get_codex_auth_path();
    std::fs::create_dir_all(auth.parent().unwrap()).unwrap();
    std::fs::write(&auth, r#"{"tokens":{"access_token":"native"}}"#).unwrap();
    let before = rows(&state, &app);

    assert_eq!(
        sync_cards_for_accounts(&state.db, &app, &saved(&[]), None, false).unwrap(),
        1
    );
    let native = direct(&state, &app).unwrap();
    assert_eq!(native, "codex-official");
    let after = rows(&state, &app);
    assert_eq!(after.get("mine"), before.get("mine"));
    assert_eq!(
        std::fs::read_to_string(&auth).unwrap(),
        r#"{"tokens":{"access_token":"native"}}"#
    );

    assert_eq!(
        sync_cards_for_accounts(&state.db, &app, &saved(&[]), None, false).unwrap(),
        0
    );
    assert_eq!(rows(&state, &app), after);
    assert_eq!(direct(&state, &app), Some(native));
}

/// 账号表读不出来：不隐藏卡、不动指针；认得出的账号照样补卡。
#[test]
#[serial]
fn unreadable_account_store_never_hides_or_moves_cards() {
    let (_home, state) = test_state();
    let data_dir = tempfile::tempdir().unwrap();
    for (app, _) in OFFICIAL_CARD_APPS {
        let store = data_dir.path().join(store_filename(app).unwrap());
        state
            .db
            .save_provider(app, &user_card(app, "mine", Some("unknown")))
            .unwrap();
        set_current(&state, app, "mine");

        // 坏文件；缺 accounts 的旧格式
        for content in ["{ broken", r#"{"token":"legacy"}"#] {
            std::fs::write(&store, content).unwrap();
            let accounts = saved_accounts(data_dir.path(), app, Vec::new());
            assert!(!accounts.complete, "{app}: {content}");
            assert_eq!(
                sync_cards_for_accounts(&state.db, app, &accounts, None, false).unwrap(),
                0,
                "{app}"
            );
            assert_eq!(direct(&state, app).as_deref(), Some("mine"), "{app}");
            let mut visible = state.db.get_all_providers(app).unwrap();
            retain_local_accounts(&mut visible, app, None, |id| accounts.may_be_local(id));
            assert!(visible.contains_key("mine"), "{app}");
        }

        // 坏文件被改名保留，新表还是空的
        std::fs::remove_file(&store).unwrap();
        let aside = data_dir
            .path()
            .join(format!("{}.unreadable-1", store_filename(app).unwrap()));
        std::fs::write(&aside, "{ broken").unwrap();
        assert_eq!(account_ids_on_disk(data_dir.path(), app), None, "{app}");

        // 之后又登录过账号：以新表为准
        std::fs::write(&store, r#"{"accounts":{"new":{}}}"#).unwrap();
        let accounts = saved_accounts(data_dir.path(), app, vec![entry("new", "New")]);
        assert!(accounts.complete, "{app}");
        assert!(!accounts.may_be_local("unknown"), "{app}");

        // 磁盘上有、管理器没认出来的账号：不算完整
        std::fs::write(&store, r#"{"accounts":{"new":{},"other":{}}}"#).unwrap();
        let accounts = saved_accounts(data_dir.path(), app, vec![entry("new", "New")]);
        assert!(!accounts.complete, "{app}");
        assert!(accounts.may_be_local("other"), "{app}");

        // 什么都没有：确实没有账号
        std::fs::remove_file(&store).unwrap();
        std::fs::remove_file(&aside).unwrap();
        assert!(
            saved_accounts(data_dir.path(), app, Vec::new()).complete,
            "{app}"
        );
    }
}

/// 代理路由正指着的卡，账号不在本机也不隐藏；有没做完的写入时不动指针。
#[test]
#[serial]
fn card_in_use_stays_visible() {
    let (_home, state) = test_state();
    let app = AppType::Claude;
    state
        .db
        .save_provider(&app, &user_card(&app, "mine", Some("gone")))
        .unwrap();
    let mut visible = state.db.get_all_providers(&app).unwrap();
    retain_local_accounts(&mut visible, &app, Some("mine"), |_| false);
    assert!(visible.contains_key("mine"));
    retain_local_accounts(&mut visible, &app, None, |_| false);
    assert!(visible.is_empty());
}

/// 旧卡没排过序时，新卡不写排序号，不会插到旧卡前面；排过序的接在最后。
#[test]
#[serial]
fn new_cards_go_after_existing_ones() {
    let (_home, state) = test_state();
    let app = AppType::Codex;
    let mut old = user_card(&app, "old", None);
    old.sort_index = None;
    state.db.save_provider(&app, &old).unwrap();
    sync_app_cards(&state.db, &app, &[entry("a", "A")]).unwrap();
    let id = official_account_card_id(&app, "a");
    let card = state.db.get_provider_by_id(&id, &app).unwrap().unwrap();
    assert_eq!(card.sort_index, None);

    let app = AppType::Claude;
    let mut old = user_card(&app, "old", None);
    old.sort_index = Some(4);
    state.db.save_provider(&app, &old).unwrap();
    sync_app_cards(&state.db, &app, &[entry("a", "A")]).unwrap();
    let id = official_account_card_id(&app, "a");
    let card = state.db.get_provider_by_id(&id, &app).unwrap().unwrap();
    assert_eq!(card.sort_index, Some(5));
}

/// 绑过账号的卡不能改绑、解绑；升级前没绑过的旧卡可以绑一次。
#[test]
fn official_binding_is_written_once() {
    for (app, _) in OFFICIAL_CARD_APPS {
        let bound = user_card(app, "card", Some("a"));
        let other = user_card(app, "card", Some("b"));
        let unbound = user_card(app, "card", None);
        assert!(ensure_official_binding_unchanged(app, None, &bound).is_ok());
        assert!(ensure_official_binding_unchanged(app, Some(&bound), &bound).is_ok());
        assert!(ensure_official_binding_unchanged(app, Some(&unbound), &bound).is_ok());
        for incoming in [&other, &unbound] {
            assert!(
                ensure_official_binding_unchanged(app, Some(&bound), incoming).is_err(),
                "{app}"
            );
        }
    }
}

/// 自动补的卡不算用户加的供应商（不挡「导入现有配置」），用户自己加的官方卡仍然算。
#[test]
fn only_generated_cards_are_ignored_by_import() {
    for (app, _) in OFFICIAL_CARD_APPS {
        let account = entry("a", "A");
        let id = official_account_card_id(app, "a");
        assert!(is_generated_card(
            app,
            &build_official_card(app, id, Some(&account), None, 0)
        ));
        assert!(!is_generated_card(app, &user_card(app, "mine", Some("a"))));
    }
    assert!(is_generated_card(
        &AppType::Agy,
        &user_card(&AppType::Agy, AGY_NATIVE_CARD_ID, None)
    ));
    assert!(!is_generated_card(
        &AppType::Claude,
        &user_card(&AppType::Claude, "claude-official", None)
    ));
}

/// 只有自动补的卡时，仍能把客户端现有配置导入成一张卡；导入后不会再导一次。
#[test]
#[serial]
fn existing_config_can_still_be_imported_next_to_generated_cards() {
    let (_home, state) = test_state();
    let app = AppType::Claude;
    sync_app_cards(&state.db, &app, &[entry("a", "A")]).unwrap();
    crate::config::write_json_file(
        &crate::config::get_claude_settings_path(),
        &json!({"env": {
            "ANTHROPIC_BASE_URL": "https://relay.example",
            "ANTHROPIC_AUTH_TOKEN": "fixture"
        }}),
    )
    .unwrap();
    assert!(ProviderService::import_default_config(&state, app.clone()).unwrap());
    assert_eq!(state.db.get_all_providers(&app).unwrap().len(), 2);
    assert!(!ProviderService::import_default_config(&state, app.clone()).unwrap());
    assert_eq!(state.db.get_all_providers(&app).unwrap().len(), 2);
}

/// 路由模式下删掉路由正用着的账号：直连指针和路由都移到本机登录卡，旧聚合名单里的也去掉，
/// 然后才删账号和卡；别的账号的卡、绑着别的设备账号的卡都不动。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn removing_an_account_moves_pointer_route_and_stack_before_deleting_its_cards() {
    let (_home, state) = test_state();
    let app = AppType::Codex;
    let mut global = state.db.get_global_proxy_config().await.unwrap();
    global.listen_port = 0;
    state.db.update_global_proxy_config(global).await.unwrap();
    for (id, user) in [("a", "user-a"), ("b", "user-b")] {
        state
            .codex_oauth_state
            .read()
            .await
            .add_test_account_with_user_identity(id, "access", user)
            .await
            .unwrap();
    }
    sync_app_cards(&state.db, &app, &[entry("a", "A"), entry("b", "B")]).unwrap();
    let a = official_account_card_id(&app, "a");
    let b = official_account_card_id(&app, "b");
    let foreign = user_card(&app, "foreign", Some("other-device"));
    state.db.save_provider(&app, &foreign).unwrap();
    ProviderService::switch(&state, app.clone(), &a).unwrap();
    crate::mode::controller::enter(&state, &app, Some(&a))
        .await
        .unwrap();
    let store = DeviceStore::for_device();
    mode::update(&store, |live| {
        live.apps
            .entry(app.as_str().into())
            .or_default()
            .stack
            .members = vec![a.clone(), "relay".into()];
    })
    .unwrap();

    // 路由模式下改名、备注：保存会重写接入，同样要在 `block_on` 里预检账号的登录
    let mut renamed = state.db.get_provider_by_id(&a, &app).unwrap().unwrap();
    renamed.name = "改过的名字".into();
    let (saving, card) = (state.clone(), renamed.clone());
    tokio::task::spawn_blocking(move || ProviderService::save_codex(&saving, card, None, false))
        .await
        .unwrap()
        .unwrap();
    let saved = state.db.get_provider_by_id(&a, &app).unwrap().unwrap();
    assert_eq!(saved.name, renamed.name);
    assert_eq!(
        bound_official_account_id(&app, &saved).as_deref(),
        Some("a")
    );

    crate::commands::auth_remove_account_internal(&state, "codex_oauth", "a")
        .await
        .unwrap();

    assert_eq!(direct(&state, &app).as_deref(), Some("codex-official"));
    assert_eq!(
        mode::mode_state(&store, app.as_str())
            .unwrap()
            .proxy_route
            .as_deref(),
        Some("codex-official")
    );
    assert_eq!(
        mode::stack(&store, app.as_str()).unwrap().members,
        ["relay"]
    );
    let cards = state.db.get_all_providers(&app).unwrap();
    assert!(!cards.contains_key(&a));
    assert!(cards.contains_key(&b));
    assert_eq!(
        bound_official_account_id(&app, &cards["foreign"]).as_deref(),
        Some("other-device")
    );
    // 已经不在本机的号再删一次：报错，什么都不动
    crate::commands::auth_remove_account_internal(&state, "codex_oauth", "a")
        .await
        .unwrap_err();
    crate::mode::controller::exit(&state, &app).await.unwrap();
}

// ─── 移植自上游 ───────────────────────────────────────────────────────────────

#[test]
#[serial]
fn sync_creates_one_card_per_saved_account_across_all_supported_apps() {
    let (_home, state) = test_state();
    let accounts = [
        entry("acct-1", "alice@example.com"),
        entry("acct-2", "bob@example.com"),
    ];
    for (app, auth_provider) in OFFICIAL_CARD_APPS {
        assert_eq!(sync_app_cards(&state.db, app, &accounts).unwrap(), 2);
        assert_eq!(auth_provider_for_app(app), Some(*auth_provider));
        assert_eq!(app_for_auth_provider(auth_provider).as_ref(), Some(app));

        let providers = state.db.get_all_providers(app).unwrap();
        assert_eq!(providers.len(), 2);
        let id = official_account_card_id(app, "acct-1");
        assert!(is_official_account_card_id(app, &id));
        let card = &providers[&id];
        assert_eq!(card.category.as_deref(), Some("official"));
        assert!(card.name.contains("alice@example.com"), "{}", card.name);
        assert_eq!(
            bound_official_account_id(app, card).as_deref(),
            Some("acct-1")
        );
        if *app == AppType::Agy {
            let usage = card.meta.as_ref().unwrap().usage_script.as_ref().unwrap();
            assert!(usage.enabled);
            assert_eq!(
                usage.template_type.as_deref(),
                Some("official_subscription")
            );
        }
    }
}

#[test]
#[serial]
fn account_cards_cannot_be_deleted_through_provider_service() {
    let (_home, state) = test_state();
    for (app, _) in OFFICIAL_CARD_APPS {
        sync_app_cards(&state.db, app, &[entry("local", "Local")]).unwrap();
        let id = official_account_card_id(app, "local");
        let error = ProviderService::delete(&state, app.clone(), &id).unwrap_err();
        assert!(error.to_string().contains("授权中心"), "{app}: {error}");
        assert!(state.db.get_provider_by_id(&id, app).unwrap().is_some());
    }
}

/// 上游 #10539：只有第三方 Antigravity 卡时没有路回到 Google 登录。
#[test]
#[serial]
fn agy_native_login_card_is_added_only_when_no_visible_official_card_exists() {
    let (_home, state) = test_state();
    let app = AppType::Agy;
    let local = |id: &str| id == "alice";
    assert!(!ensure_agy_native_login_card(&state.db, local).unwrap());
    assert!(state.db.get_all_providers(&app).unwrap().is_empty());

    state.db.save_provider(&app, &agy_relay()).unwrap();
    // 账号在别的电脑上的卡是隐藏的，不算退路
    sync_app_cards(&state.db, &app, &[entry("elsewhere", "Elsewhere")]).unwrap();
    assert!(ensure_agy_native_login_card(&state.db, local).unwrap());
    let native = state
        .db
        .get_provider_by_id(AGY_NATIVE_CARD_ID, &app)
        .unwrap()
        .unwrap();
    assert_eq!(bound_official_account_id(&app, &native), None);
    assert!(!ensure_agy_native_login_card(&state.db, local).unwrap());
    assert_eq!(state.db.get_all_providers(&app).unwrap().len(), 3);

    let other = Database::memory().unwrap();
    other.save_provider(&app, &agy_relay()).unwrap();
    sync_app_cards(&other, &app, &[entry("alice", "Alice")]).unwrap();
    assert!(!ensure_agy_native_login_card(&other, local).unwrap());
    assert_eq!(other.get_all_providers(&app).unwrap().len(), 2);
}

#[test]
#[serial]
fn explicit_agy_removal_moves_current_to_native_and_keeps_other_accounts() {
    let (_home, state) = test_state();
    let app = AppType::Agy;
    sync_app_cards(
        &state.db,
        &app,
        &[entry("alice", "Alice"), entry("bob", "Bob")],
    )
    .unwrap();
    let alice = official_account_card_id(&app, "alice");
    set_current(&state, &app, &alice);
    let removed = prepare_account_card_removal(&state, &app, "alice").unwrap();
    assert_eq!(removed, [alice.as_str()]);
    assert_eq!(direct(&state, &app).as_deref(), Some(AGY_NATIVE_CARD_ID));
    state.db.delete_provider_rows(&app, &removed).unwrap();
    assert!(state.db.provider_exists(AGY_NATIVE_CARD_ID, &app).unwrap());
    assert!(state
        .db
        .provider_exists(&official_account_card_id(&app, "bob"), &app)
        .unwrap());
    assert!(!state.db.provider_exists(&alice, &app).unwrap());
}

#[test]
#[serial]
fn hidden_current_card_falls_back_to_native_login_without_touching_the_card() {
    let (_home, state) = test_state();
    let accounts = [entry("kept", "Kept"), entry("gone", "Gone")];
    let kept_only = saved(&accounts[..1]);
    for (app, _) in OFFICIAL_CARD_APPS {
        sync_app_cards(&state.db, app, &accounts).unwrap();
        let gone = official_account_card_id(app, "gone");
        set_current(&state, app, &gone);
        let before = rows(&state, app);

        let moved = release_hidden_current(&state.db, app, &kept_only).unwrap();
        if app.spec().additive {
            assert!(!moved, "{app}: 累加式应用没有指针");
            continue;
        }
        assert!(moved, "{app}");
        let current = direct(&state, app).unwrap();
        let card = state.db.get_provider_by_id(&current, app).unwrap().unwrap();
        assert!(is_official_for_app(app, &card), "{app}");
        assert_eq!(bound_official_account_id(app, &card), None, "{app}");
        assert_eq!(rows(&state, app).get(&gone), before.get(&gone), "{app}");

        // 再来一次不动；当前卡的账号在本机时也不动
        assert!(!release_hidden_current(&state.db, app, &kept_only).unwrap());
        let local = official_account_card_id(app, "kept");
        set_current(&state, app, &local);
        assert!(!release_hidden_current(&state.db, app, &kept_only).unwrap());
        assert_eq!(direct(&state, app), Some(local));
    }
}

#[test]
#[serial]
fn cloud_sync_round_trip_keeps_account_identity_edits_and_endpoints() {
    let (_home, state) = test_state();
    let app = AppType::Codex;
    let accounts = [entry("account", "Account")];
    sync_app_cards(&state.db, &app, &accounts).unwrap();
    let id = official_account_card_id(&app, "account");
    let mut card = state.db.get_provider_by_id(&id, &app).unwrap().unwrap();
    card.name = "Personal mirror".into();
    card.notes = Some("Shared metadata".into());
    state.db.save_provider(&app, &card).unwrap();
    state
        .db
        .add_custom_endpoint(&app, &id, "https://mirror.example/v1")
        .unwrap();

    let remote = Database::memory().unwrap();
    remote
        .import_sql_string_for_sync(&state.db.export_sql_string_for_sync().unwrap())
        .unwrap();
    let mut visible = remote.get_all_providers(&app).unwrap();
    assert_eq!(visible[&id].name, card.name);
    assert_eq!(
        bound_official_account_id(&app, &visible[&id]).as_deref(),
        Some("account")
    );
    retain_local_accounts(&mut visible, &app, None, |_| false);
    assert!(visible.is_empty(), "别的电脑的账号卡留在库里，但不显示");

    state
        .db
        .import_sql_string_for_sync(&remote.export_sql_string_for_sync().unwrap())
        .unwrap();
    assert_eq!(sync_app_cards(&state.db, &app, &accounts).unwrap(), 0);
    let restored = state.db.get_all_providers(&app).unwrap();
    assert_eq!(restored[&id].name, card.name);
    assert_eq!(restored[&id].notes, card.notes);
    assert_eq!(
        restored[&id].meta.as_ref().unwrap().custom_endpoints.len(),
        1
    );
}

#[test]
#[serial]
fn reconcile_agy_official_current_aligns_only_in_direct_non_gateway_mode() {
    let (_home, state) = test_state();
    let app = AppType::Agy;
    let accounts = [entry("alice", "Alice"), entry("bob", "Bob")];
    sync_app_cards(&state.db, &app, &accounts).unwrap();
    let alice = official_account_card_id(&app, "alice");
    let bob = official_account_card_id(&app, "bob");
    let store = DeviceStore::for_device();
    let align = |account: Option<&str>, preferred: Option<&str>, adopt: bool| {
        reconcile_agy_official_current(&state.db, account, preferred, adopt).unwrap()
    };
    let point_to = |id: &str| commit_pointer(&state.db, &app, id).unwrap();

    // 不知道当前账号：不动
    assert!(!align(None, None, false));
    assert_eq!(direct(&state, &app), None);
    // 没有指针、指针悬空、在外面换了账号：对齐
    assert!(align(Some("alice"), None, false));
    assert_eq!(direct(&state, &app).as_deref(), Some(alice.as_str()));
    point_to("deleted-card");
    assert!(align(Some("alice"), None, false));
    assert!(align(Some("bob"), None, false));
    assert_eq!(direct(&state, &app).as_deref(), Some(bob.as_str()));

    // 同一个账号有两张卡时优先选指定的
    let custom = user_card(&app, "custom-alice", Some("alice"));
    state.db.save_provider(&app, &custom).unwrap();
    assert!(align(Some("alice"), Some("custom-alice"), false));
    assert_eq!(direct(&state, &app).as_deref(), Some("custom-alice"));

    // 未绑账号的本机登录卡：平时刷新不动
    let native = user_card(&app, AGY_NATIVE_CARD_ID, None);
    state.db.save_provider(&app, &native).unwrap();
    point_to(AGY_NATIVE_CARD_ID);
    assert!(!align(Some("alice"), None, false));
    assert!(!sync_agy_official_current_for_account(&state, "bob", None).unwrap());
    assert_eq!(direct(&state, &app).as_deref(), Some(AGY_NATIVE_CARD_ID));

    // 网关开着：用户刚收录也不动
    let gateway = crate::agy_config::gateway_config_path();
    std::fs::create_dir_all(gateway.parent().unwrap()).unwrap();
    std::fs::write(&gateway, r#"{"gateway":{"enabled":true}}"#).unwrap();
    assert!(!align(Some("bob"), None, true));
    std::fs::write(&gateway, r#"{"gateway":{"enabled":false}}"#).unwrap();

    // 用户刚登录或收录：从本机登录卡换过去
    assert!(align(Some("alice"), None, true));
    assert_eq!(direct(&state, &app).as_deref(), Some(alice.as_str()));

    // 代理模式：不动
    mode::update(&store, |live| {
        let entry = live.apps.entry(app.as_str().into()).or_default();
        entry.mode = Some(mode::Mode::Proxy);
        entry.attached = true;
        entry.proxy_route = Some(alice.clone());
    })
    .unwrap();
    assert!(!align(Some("bob"), None, true));
    mode::update(&store, |live| {
        live.apps.remove(app.as_str());
    })
    .unwrap();

    // 第三方卡在用：不动
    state.db.save_provider(&app, &agy_relay()).unwrap();
    point_to("relay");
    assert!(!align(Some("bob"), None, true));
    assert_eq!(direct(&state, &app).as_deref(), Some("relay"));
}
