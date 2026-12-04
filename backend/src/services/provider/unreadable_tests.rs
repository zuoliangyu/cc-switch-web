//! 库里存的 JSON 读不出来的供应商行（上游 fca6b1bb 的三条用例，夹具换成 Web 的 `TestHome`）。

use super::{usage, ProviderService};
use crate::app_config::AppType;
use crate::database::Database;
use crate::provider::{Provider, ProviderMeta};
use crate::store::AppState;
use crate::test_support::{EnvVars, TestHome};
use serde_json::{json, Value};
use serial_test::serial;
use std::sync::Arc;

fn with_test_home<T>(test: impl FnOnce(&AppState) -> T) -> T {
    let _env = EnvVars::new()
        .remove("MINIMAX_DATA_DIR")
        .remove("MAVIS_DATA_DIR");
    let _home = TestHome::new();
    let state = AppState::new(Arc::new(Database::memory().expect("in-memory database")));
    test(&state)
}

fn codex_settings(base_url: &str, api_key: &str) -> Value {
    json!({
        "auth": {
            "OPENAI_API_KEY": api_key
        },
        "config": format!(
            "model_provider = \"custom\"\n\
             [model_providers.custom]\n\
             name = \"custom\"\n\
             base_url = \"{base_url}\"\n\
             wire_api = \"chat\"\n"
        )
    })
}

fn break_stored_settings(state: &AppState, app: &str, id: &str) -> String {
    let conn = state.db.conn.lock().unwrap();
    conn.execute(
        "UPDATE providers SET settings_config = '{\"env\":' WHERE app_type = ?1 AND id = ?2",
        [app, id],
    )
    .unwrap();
    conn.query_row(
        "SELECT settings_config || '|' || meta || '|' || is_current FROM providers WHERE app_type = ?1 AND id = ?2",
        [app, id],
        |row| row.get(0),
    )
    .unwrap()
}

fn stored_row(state: &AppState, app: &str, id: &str) -> Option<String> {
    use rusqlite::OptionalExtension;
    state
        .db
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT settings_config || '|' || meta || '|' || is_current FROM providers WHERE app_type = ?1 AND id = ?2",
            [app, id],
            |row| row.get(0),
        )
        .optional()
        .unwrap()
}

#[test]
#[serial]
fn an_unreadable_provider_is_listed_apart_left_untouched_and_can_only_be_deleted() {
    with_test_home(|state| {
        for id in ["good", "broken"] {
            let mut provider = Provider::with_id(
                id.into(),
                format!("{id} name"),
                json!({"npm": "@ai-sdk/openai-compatible", "options": {"baseURL": format!("https://{id}.example")}}),
                None,
            );
            provider.category = Some("custom".into());
            state
                .db
                .save_provider(&AppType::OpenCode, &provider)
                .unwrap();
        }
        let stored = break_stored_settings(state, "opencode", "broken");

        let listed = ProviderService::list(state, AppType::OpenCode).expect("list still loads");
        assert_eq!(listed.keys().collect::<Vec<_>>(), ["good"]);
        let unreadable = ProviderService::list_unreadable(state, AppType::OpenCode).unwrap();
        assert_eq!(unreadable.len(), 1);
        assert_eq!(
            (unreadable[0].id.as_str(), unreadable[0].name.as_str()),
            ("broken", "broken name")
        );
        assert!(
            unreadable[0].error.contains("settings_config"),
            "{}",
            unreadable[0].error
        );

        // 不能切换、编辑；这些失败都不改库里的字节。
        assert!(ProviderService::switch(state, AppType::OpenCode, "broken").is_err());
        let mut edited = listed["good"].clone();
        edited.id = "broken".into();
        assert!(ProviderService::update(state, AppType::OpenCode, None, edited).is_err());
        assert_eq!(stored_row(state, "opencode", "broken"), Some(stored));

        ProviderService::delete(state, AppType::OpenCode, "broken").expect("delete is allowed");
        assert_eq!(stored_row(state, "opencode", "broken"), None);
        assert!(ProviderService::list_unreadable(state, AppType::OpenCode)
            .unwrap()
            .is_empty());
        assert!(stored_row(state, "opencode", "good").is_some());
    });
}

#[test]
#[serial]
fn listing_a_native_app_never_overwrites_an_unreadable_row_with_its_native_entry() {
    with_test_home(|state| {
        let config = json!({
            "name": "Relay", "kind": "custom", "enabled": true, "api": "openai-completions",
            "options": {"baseURL": "https://relay.example/v1", "apiKey": "sk-test"},
            "models": {"m": {"name": "m"}}
        });
        state
            .db
            .save_provider(
                &AppType::Mcode,
                &Provider::with_id("relay".into(), "Relay".into(), config.clone(), None),
            )
            .unwrap();
        let stored = break_stored_settings(state, "mcode", "relay");
        // MCode 自己的配置里有同 id 的条目：合并时会把它当成「库里没有」补存。
        std::fs::create_dir_all(crate::mcode_config::config_path().parent().unwrap()).unwrap();
        crate::mcode_config::set_provider("relay", config).unwrap();

        let listed = ProviderService::list(state, AppType::Mcode).expect("list still loads");
        assert!(listed.is_empty(), "{:?}", listed.keys());
        assert_eq!(stored_row(state, "mcode", "relay"), Some(stored));
        assert_eq!(
            ProviderService::list_unreadable(state, AppType::Mcode)
                .unwrap()
                .len(),
            1
        );
    });
}

#[test]
#[serial]
fn an_unreadable_row_only_fails_what_reads_that_row() {
    with_test_home(|state| {
        for id in ["good", "broken"] {
            let mut provider = Provider::with_id(
                id.into(),
                format!("{id} name"),
                codex_settings(&format!("https://{id}.example/v1"), &format!("sk-{id}")),
                None,
            );
            provider.category = Some("custom".into());
            provider.meta = Some(ProviderMeta::default());
            state.db.save_provider(&AppType::Codex, &provider).unwrap();
        }
        state
            .db
            .add_custom_endpoint(&AppType::Codex, "good", "https://mirror.example/v1")
            .unwrap();
        ProviderService::switch(state, AppType::Codex, "broken").unwrap();
        let stored = break_stored_settings(state, "codex", "broken");

        // 指针照样指着读不出来的那行：解析当前供应商不报错，删除按「正在使用」拒绝。
        assert_eq!(
            ProviderService::current(state, AppType::Codex).unwrap(),
            "broken"
        );
        let refused = ProviderService::delete(state, AppType::Codex, "broken")
            .unwrap_err()
            .to_string();
        assert!(refused.contains("正在使用"), "{refused}");

        // 只读另一行的操作不受影响；读这一行的点名报错。
        let endpoints = ProviderService::get_custom_endpoints(state, AppType::Codex, "good")
            .expect("endpoints of another row");
        assert_eq!(endpoints.len(), 1);
        let error = ProviderService::get_custom_endpoints(state, AppType::Codex, "broken")
            .unwrap_err()
            .to_string();
        assert!(error.contains("broken"), "{error}");
        for (id, names_broken) in [("good", false), ("broken", true)] {
            let error = futures::executor::block_on(usage::query_usage(state, AppType::Codex, id))
                .unwrap_err()
                .to_string();
            assert_eq!(error.contains("broken"), names_broken, "{id}: {error}");
        }

        // 从读不出来的那家切走可以（之后才能删它），它的字节不变。
        ProviderService::switch(state, AppType::Codex, "good").expect("switch away");
        assert_eq!(
            ProviderService::current(state, AppType::Codex).unwrap(),
            "good"
        );
        // 只有 is_current（最后一段）跟着指针变，存的 JSON 不动。
        let json_part = |row: &str| row.rsplit_once('|').unwrap().0.to_string();
        assert_eq!(
            stored_row(state, "codex", "broken").map(|row| json_part(&row)),
            Some(json_part(&stored))
        );
        ProviderService::delete(state, AppType::Codex, "broken").expect("delete once unused");
    });
}
