use super::*;

#[tokio::test]
#[serial_test::serial]
async fn resource_resync_http_reports_failures_and_preserves_unmanaged_files() {
    let fixture = crate::mode::controller::tests::Fixture::new();
    let state = Arc::new(fixture.state.clone());
    let skill_dir =
        crate::services::skill::SkillService::get_app_skills_dir(&AppType::OpenClaw).unwrap();
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(skill_dir.join("owned.txt"), "keep").unwrap();
    let web = WebApiState {
        app_state: state.clone(),
        copilot_auth_state: state.copilot_auth_state.clone(),
        codex_oauth_state: state.codex_oauth_state.clone(),
        xai_oauth_state: state.xai_oauth_state.clone(),
        access_key: WebAccessKey::new(None).unwrap(),
    };
    let app = Router::new()
        .route("/mcp", post(resync_mcp))
        .route("/skills", post(resync_skills))
        .route("/paths", get(skill_storage_paths))
        .route("/scan", get(last_session_scan))
        .with_state(web);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for app in ["unknown", "openclaw", "claude-desktop"] {
        let response = client
            .post(format!("{url}/mcp"))
            .json(&json!({"apps":[app]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
    let outcome: Value = client
        .post(format!("{url}/mcp"))
        .json(&json!({"apps":["claude","claude"]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(outcome.as_array().unwrap().len(), 1);
    assert_eq!(outcome[0]["app"], "claude");
    assert_eq!(outcome[0]["ok"], true);
    let skills: Value = client
        .post(format!("{url}/skills"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(skills
        .as_array()
        .unwrap()
        .iter()
        .all(|o| o["app"] != "openclaw" && o["ok"] == true));
    assert_eq!(
        std::fs::read_to_string(skill_dir.join("owned.txt")).unwrap(),
        "keep"
    );
    let paths: Value = client
        .get(format!("{url}/paths"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(paths["ccSwitch"].as_str().unwrap().ends_with("skills"));
    crate::services::session_usage::sync_all_unlocked(&state.db);
    let scanned: Option<i64> = client
        .get(format!("{url}/scan"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(scanned.is_some_and(|value| value > 0));
    server.abort();
}

#[tokio::test]
#[serial_test::serial]
async fn discovery_missing_and_restore_routes_answer_like_the_page_expects() {
    let home = crate::test_support::TempUserHome::new();
    crate::settings::update_settings(crate::settings::AppSettings::default()).unwrap();
    let state = Arc::new(AppState::new(Arc::new(Database::init().unwrap())));
    std::fs::write(
        home.path().join(".claude.json"),
        r#"{"mcpServers":{"keep":{"command":"node"},"skip":{"command":"node"}}}"#,
    )
    .unwrap();
    let web = WebApiState {
        app_state: state.clone(),
        copilot_auth_state: state.copilot_auth_state.clone(),
        codex_oauth_state: state.codex_oauth_state.clone(),
        xai_oauth_state: state.xai_oauth_state.clone(),
        access_key: WebAccessKey::new(None).unwrap(),
    };
    let app = Router::new()
        .route("/mcp/unmanaged", get(scan_unmanaged_mcp_servers))
        .route("/mcp/import", post(import_mcp_from_apps))
        .route("/skills/missing", get(missing_skills))
        .route("/skills/missing/remove", post(remove_missing_skills))
        .route("/skills/updates", post(check_skill_updates))
        .route("/backups/:filename/restore", post(restore_db_backup))
        .with_state(web);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let get_json = |path: &str| {
        let request = client.get(format!("{url}{path}"));
        async move { request.send().await.unwrap().json::<Value>().await.unwrap() }
    };

    let found = get_json("/mcp/unmanaged").await;
    let ids: Vec<&str> = found["servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|server| server["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["keep", "skip"]);

    // 勾选范围解析不了时要报错，不能变成导入全部
    let invalid = client
        .post(format!("{url}/mcp/import"))
        .body(r#"{"ids":"keep"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    assert!(state.db.get_all_mcp_servers().unwrap().is_empty());
    let imported: usize = client
        .post(format!("{url}/mcp/import"))
        .json(&json!({"ids":["keep"]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(imported, 1);
    assert!(!state.db.get_all_mcp_servers().unwrap().contains_key("skip"));

    let skill: crate::app_config::InstalledSkill = serde_json::from_value(json!({
        "id":"local:gone", "name":"gone", "directory":"gone", "apps":{}, "installedAt":0
    }))
    .unwrap();
    state.db.save_skill(&skill).unwrap();
    assert_eq!(get_json("/skills/missing").await, json!(["local:gone"]));
    let removed: Value = client
        .post(format!("{url}/skills/missing/remove"))
        .json(&json!({"ids":["local:gone"]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(removed, json!(["local:gone"]));
    assert_eq!(get_json("/skills/missing").await, json!([]));

    // 本地没有仓库 Skill：带不带 ids 都能答，不联网
    for body in [json!({}), json!({"ids":["local:gone"]})] {
        let checked: Value = client
            .post(format!("{url}/skills/updates"))
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(checked, json!({"updates":[],"failures":[]}));
    }

    let backup = state.db.backup_database_file().unwrap().unwrap();
    let filename = backup.file_name().unwrap().to_string_lossy().into_owned();
    let restored: Value = client
        .post(format!("{url}/backups/{filename}/restore"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!restored["backupId"].as_str().unwrap().is_empty());
    assert!(restored.as_object().unwrap().contains_key("warning"));
    server.abort();
}

/// 升级前备份失败时的启动报错：写明原因、文件位置和跳过备份的办法，库原样不动。
#[test]
#[serial_test::serial]
fn startup_error_explains_a_failed_pre_migration_backup() {
    let home = crate::test_support::TempUserHome::new();
    let env = crate::database::UPGRADE_WITHOUT_BACKUP_ENV;
    let _env = crate::test_support::EnvVars::new().remove(env);
    let data_dir = crate::config::get_app_config_dir();
    assert!(data_dir.starts_with(home.path()));
    drop(Database::init().unwrap());
    let db_path = data_dir.join("cc-switch.db");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA user_version=27;")
            .unwrap();
    }
    let original = std::fs::read(&db_path).unwrap();
    // 备份目录的位置上是个普通文件，备份必然失败
    let backups = data_dir.join("backups");
    let _ = std::fs::remove_dir_all(&backups);
    std::fs::write(&backups, b"not a directory").unwrap();

    let message = open_database().err().expect("startup must stop");
    assert!(message.contains(&format!("{env}=1")), "{message}");
    assert!(
        message.contains(&db_path.display().to_string()),
        "{message}"
    );
    assert_eq!(std::fs::read(&db_path).unwrap(), original);
}

#[tokio::test]
#[serial_test::serial]
async fn omp_api_key_reference_reports_keys_omp_would_resolve() {
    let _fixture = crate::mode::controller::tests::Fixture::new();
    let probe = |value: &str| {
        omp_api_key_is_reference(Json(OmpApiKeyReferenceRequest {
            value: value.to_string(),
        }))
    };
    let previous = std::env::var_os("ccswitch_link_probe_secret");
    std::env::set_var("ccswitch_link_probe_secret", "real-secret");
    let resolved = probe("ccswitch_link_probe_secret").await.ok().unwrap().0;
    match previous {
        Some(value) => std::env::set_var("ccswitch_link_probe_secret", value),
        None => std::env::remove_var("ccswitch_link_probe_secret"),
    }
    assert!(resolved, "omp 会把环境里的值发到链接给的地址");
    assert!(probe("!printf secret").await.ok().unwrap().0);
    assert!(!probe("sk-literal-key").await.ok().unwrap().0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial_test::serial]
async fn profile_and_universal_mutations_wait_for_their_serial_locks() {
    let fixture = crate::mode::controller::tests::Fixture::new();
    let state = Arc::new(fixture.state.clone());
    let web = WebApiState {
        app_state: state.clone(),
        copilot_auth_state: state.copilot_auth_state.clone(),
        codex_oauth_state: state.codex_oauth_state.clone(),
        xai_oauth_state: state.xai_oauth_state.clone(),
        access_key: WebAccessKey::new(None).unwrap(),
    };

    // 非法参数不用等锁就拒绝
    let held = PROFILE_LOCK.lock().await;
    let rejected = create_profile(
        State(web.clone()),
        Json(CreateProfileRequest {
            name: "x".into(),
            scope: "not-a-scope".into(),
        }),
    )
    .await;
    assert!(rejected.is_err());

    let create = tokio::spawn(create_profile(
        State(web.clone()),
        Json(CreateProfileRequest {
            name: "Serial".into(),
            scope: "claude".into(),
        }),
    ));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!create.is_finished(), "项目写入要等前一个写入结束");
    drop(held);
    let created = create.await.unwrap().ok().unwrap().0;
    assert_eq!(created.name, "Serial");

    let held = UNIVERSAL_LOCK.lock().await;
    let delete = tokio::spawn(delete_universal_provider(
        State(web.clone()),
        Path("missing".to_string()),
    ));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!delete.is_finished(), "统一供应商写入要等前一个写入结束");
    drop(held);
    let _ = delete.await.unwrap();
}

/// 检查更新失败是 GitHub 那边的问题：限流回 503 带 Retry-After，其他回 502，都不是 500
#[test]
fn latest_release_errors_map_to_gateway_statuses() {
    use crate::commands::ReleaseCheckError;

    let limited = latest_release_error_response(ReleaseCheckError::RateLimited {
        retry_after_secs: 120,
    });
    assert_eq!(limited.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(limited.headers()[axum::http::header::RETRY_AFTER], "120");

    let upstream =
        latest_release_error_response(ReleaseCheckError::Upstream("HTTP 404".to_string()));
    assert_eq!(upstream.status(), StatusCode::BAD_GATEWAY);
    assert!(upstream
        .headers()
        .get(axum::http::header::RETRY_AFTER)
        .is_none());
}
