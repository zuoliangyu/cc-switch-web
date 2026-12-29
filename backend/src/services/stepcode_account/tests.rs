use super::*;
use crate::stepcode_config::{get_stepcode_config_path, test_support::TestAgentDir};
use crate::test_support::EnvVars;
use serial_test::serial;
use std::fs;

/// 隔离的 Step Code 目录，登录相关的环境变量也清掉。
struct NativeDir {
    _env: EnvVars,
    _agent: TestAgentDir,
}

impl NativeDir {
    fn new() -> Self {
        Self {
            _env: EnvVars::new()
                .remove("STEPCODE_AUTH_PATH")
                .remove("STEPCODE_LOGIN_STATE_PATH"),
            _agent: TestAgentDir::new(),
        }
    }
}

async fn finish_test_login(
    manager: &StepCodeAccountManager,
    uid: &str,
    key: &str,
) -> Result<StepCodeAccount, AppError> {
    let flow = PendingFlow {
        poll_token: "test-token".into(),
        profile: PROFILE_CN,
        auth_base_url: AUTH_BASE_CN,
        expires_at: now_secs() + 60,
    };
    manager
        .pending
        .lock()
        .await
        .insert(uid.into(), flow.clone());
    let payload = json!({"uid": uid, "credential": {"api_key": key}});
    manager.finish_login(uid, &flow, &payload).await
}

#[tokio::test]
#[serial]
async fn rejected_key_blocks_switch_until_credentials_change() {
    let _native = NativeDir::new();
    let dir = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    let id = finish_test_login(&manager, "user", "old").await.unwrap().id;
    let rejected = SubscriptionQuota::error("stepcode", CredentialStatus::Expired, "401");
    manager.record_quota(&id, "old", &rejected).await.unwrap();

    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    assert!(manager.status().await.unwrap().accounts[0].requires_reauth);
    assert!(manager.switch_with_models(&id, &[]).await.is_err());
    assert!(!get_stepcode_auth_path().unwrap().exists());
    finish_test_login(&manager, "user", "new").await.unwrap();
    manager.record_quota(&id, "old", &rejected).await.unwrap();
    assert!(!manager.status().await.unwrap().accounts[0].requires_reauth);
    manager.switch_with_models(&id, &[]).await.unwrap();
    manager.record_quota(&id, "new", &rejected).await.unwrap();
    assert!(manager.import_current().await.unwrap().requires_reauth);
    let mut native = manager.list_accounts().await[0].auth_entry.clone();
    native["access"] = json!("rotated");
    write_private_json_line(&get_stepcode_auth_path().unwrap(), &json!({"step": native})).unwrap();
    assert!(!manager.status().await.unwrap().accounts[0].requires_reauth);
}

#[tokio::test]
#[serial]
async fn native_platform_and_unknown_credentials_are_protected() {
    let _native = NativeDir::new();
    let dir = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    let auth = get_stepcode_auth_path().unwrap();
    let login = get_stepcode_login_state_path().unwrap();
    let config = get_stepcode_config_path().unwrap();
    let native_login = br#"{"accessToken":"native"}"#;
    let native_config = b"defaultProvider = \"custom\"\ndefaultModel = \"custom-model\"\n";
    fs::write(&login, native_login).unwrap();
    fs::write(&config, native_config).unwrap();

    for (n, (entry, status)) in [
        (
            json!({"type":"oauth", "profile":"platform_cn", "access":"native"}),
            StepCodeLiveStatus::Platform,
        ),
        (
            json!({"type":"oauth", "profile":"platform_oversea", "access":"native"}),
            StepCodeLiveStatus::Platform,
        ),
        (
            json!({"type":"api_key", "key":"native"}),
            StepCodeLiveStatus::Platform,
        ),
        (
            json!({"type":"future", "key":"native"}),
            StepCodeLiveStatus::Invalid,
        ),
        (
            json!({"type":"oauth", "profile":42, "access":"native"}),
            StepCodeLiveStatus::Invalid,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let native_auth = serde_json::to_vec(&json!({"step": entry})).unwrap();
        fs::write(&auth, &native_auth).unwrap();
        assert_eq!(manager.live_summary().await.unwrap().status, status);
        assert!(manager.import_current().await.is_err());

        let added = finish_test_login(&manager, &format!("new-{n}"), "fresh")
            .await
            .unwrap();
        assert!(manager.switch_with_models(&added.id, &[]).await.is_err());
        assert_eq!(fs::read(&auth).unwrap(), native_auth);
        assert_eq!(fs::read(&login).unwrap(), native_login);
        assert_eq!(fs::read(&config).unwrap(), native_config);
    }
    assert_eq!(manager.list_accounts().await.len(), 5);

    for raw in ["null", "{"] {
        fs::write(&auth, raw).unwrap();
        assert_eq!(
            manager.live_summary().await.unwrap().status,
            StepCodeLiveStatus::Invalid
        );
        assert!(manager
            .switch_with_models("new-0@step_plan", &[])
            .await
            .is_err());
        assert_eq!(fs::read_to_string(&auth).unwrap(), raw);
    }
}

/// 当前登录还没收进列表：切换前要拒绝，凭据和默认设置原样；收录之后才能切走，再切回来仍是它。
#[tokio::test]
#[serial]
async fn an_unsaved_current_login_is_never_lost_by_switching() {
    let _native = NativeDir::new();
    let dir = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    let auth = get_stepcode_auth_path().unwrap();
    let config = get_stepcode_config_path().unwrap();
    let native = json!({
        "step": {"type":"oauth", "uid":"mine", "profile": PROFILE_CN, "access":"mine-key"},
        "other": {"type":"api_key", "key":"fixture"}
    });
    write_private_json_line(&auth, &native).unwrap();
    fs::write(&config, "defaultProvider = \"custom\"\n").unwrap();
    let before = fs::read(&auth).unwrap();
    let other = finish_test_login(&manager, "other", "other-key")
        .await
        .unwrap();

    assert!(manager.switch_with_models(&other.id, &[]).await.is_err());
    assert_eq!(fs::read(&auth).unwrap(), before);
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        "defaultProvider = \"custom\"\n"
    );

    let mine = manager.import_current().await.unwrap();
    manager.switch_with_models(&other.id, &[]).await.unwrap();
    let live = read_auth_file(&auth).unwrap();
    assert_eq!(live["step"]["access"], "other-key");
    assert_eq!(live["other"], native["other"], "别家的凭据不动");
    manager.switch_with_models(&mine.id, &[]).await.unwrap();
    assert_eq!(read_auth_file(&auth).unwrap()["step"], native["step"]);
}

#[tokio::test]
#[serial]
async fn login_only_refreshes_the_matching_current_account_and_keeps_model_defaults() {
    let _native = NativeDir::new();
    let dir = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    let auth = get_stepcode_auth_path().unwrap();
    let login = get_stepcode_login_state_path().unwrap();
    let config = get_stepcode_config_path().unwrap();
    let first = finish_test_login(&manager, "first", "old-first")
        .await
        .unwrap();
    assert!(!auth.exists());
    assert!(!config.exists());
    manager.switch_with_models(&first.id, &[]).await.unwrap();
    let native_auth = fs::read(&auth).unwrap();
    let native_config = b"defaultProvider = \"custom\"\ndefaultModel = \"custom-model\"\n";
    fs::write(&config, native_config).unwrap();

    let second = finish_test_login(&manager, "second", "old-second")
        .await
        .unwrap();
    let updated = finish_test_login(&manager, "second", "new-second")
        .await
        .unwrap();
    assert_eq!(updated.id, second.id);
    assert_eq!(fs::read(&auth).unwrap(), native_auth);
    assert_eq!(fs::read(&config).unwrap(), native_config);

    let stored_path = dir.path().join(STORE_FILENAME);
    let stored_before = fs::read(&stored_path).unwrap();
    let lock = acquire_config_lock(&login).unwrap();
    assert!(finish_test_login(&manager, "first", "new-first")
        .await
        .is_err());
    assert_eq!(fs::read(&stored_path).unwrap(), stored_before);
    assert_eq!(fs::read(&auth).unwrap(), native_auth);
    drop(lock);

    fs::remove_file(&stored_path).unwrap();
    fs::create_dir(&stored_path).unwrap();
    assert!(finish_test_login(&manager, "first", "new-first")
        .await
        .is_err());
    assert_eq!(fs::read(&auth).unwrap(), native_auth);
    assert_eq!(
        manager.store.lock().await.accounts[&first.id].auth_entry["access"],
        "old-first"
    );
    fs::remove_dir(&stored_path).unwrap();

    let updated = finish_test_login(&manager, "first", "new-first")
        .await
        .unwrap();
    assert_eq!(updated.id, first.id);
    assert_eq!(
        read_auth_file(&auth).unwrap()["step"]["access"],
        "new-first"
    );
    assert_eq!(fs::read(&config).unwrap(), native_config);
    let stored: StoreFile = serde_json::from_slice(&fs::read(stored_path).unwrap()).unwrap();
    assert_eq!(stored.accounts[&first.id].auth_entry["access"], "new-first");
    assert_eq!(
        stored.accounts[&second.id].auth_entry["access"],
        "new-second"
    );
}

#[tokio::test]
#[serial]
async fn failed_account_writes_leave_memory_unchanged_and_can_be_retried() {
    let _native = NativeDir::new();
    let dir = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    let stored = dir.path().join(STORE_FILENAME);
    let auth = get_stepcode_auth_path().unwrap();
    let write_live = |value: &str| {
        write_private_json_line(
            &auth,
            &json!({
                "step": {"type":"oauth", "profile": PROFILE_CN, "uid":"first", "access": value}
            }),
        )
        .unwrap();
    };
    write_live("initial");
    fs::create_dir(&stored).unwrap();
    assert!(manager.import_current().await.is_err());
    assert!(manager.list_accounts().await.is_empty());
    fs::remove_dir(&stored).unwrap();
    let account = manager.import_current().await.unwrap();

    fs::remove_file(&stored).unwrap();
    fs::create_dir(&stored).unwrap();
    write_live("refreshed");
    assert!(manager.status().await.is_err());
    assert!(manager.remove_account(&account.id).await.is_err());
    assert_eq!(
        manager.list_accounts().await[0].auth_entry["access"],
        "initial"
    );
    fs::remove_dir(&stored).unwrap();
    manager.status().await.unwrap();
    let reloaded = StepCodeAccountManager::new(dir.path().to_path_buf());
    assert_eq!(
        reloaded.list_accounts().await[0].auth_entry["access"],
        "refreshed"
    );
    manager.remove_account(&account.id).await.unwrap();
    assert!(manager.list_accounts().await.is_empty());
}

#[test]
#[serial]
fn failed_activation_restores_native_credentials() {
    let _native = NativeDir::new();
    let auth = get_stepcode_auth_path().unwrap();
    let login = get_stepcode_login_state_path().unwrap();
    let config = get_stepcode_config_path().unwrap();
    let old_auth = br#"{"step":{"type":"oauth","access":"old"}}"#;
    let old_login = br#"{"accessToken":"old"}"#;
    fs::write(&auth, old_auth).unwrap();
    fs::write(&login, old_login).unwrap();
    fs::write(&config, "defaultProvider = \"custom\"\n").unwrap();
    let lock = config.with_extension("toml.lock");
    fs::create_dir(&lock).unwrap();

    let mut account =
        build_ready_account(&json!({"credential": {"api_key": "new"}}), PROFILE_CN).unwrap();
    let new_login = json!({"accessToken": "new"});
    let mut store = StoreFile::default();
    assert!(activate_native_step_auth(&account, &store, &[]).is_err());
    assert_eq!(fs::read(&auth).unwrap(), old_auth);
    assert_eq!(fs::read(&login).unwrap(), old_login);
    let old = parse_live_entry(&json!({"type": "oauth", "access": "old"})).unwrap();
    store.accounts.insert(old.id.clone(), old);
    store.accounts.insert(account.id.clone(), account.clone());
    for state in [Some(&new_login), None] {
        account.login_state = state.cloned();
        assert!(activate_native_step_auth(&account, &store, &[]).is_err());
        assert_eq!(fs::read(&auth).unwrap(), old_auth);
        assert_eq!(fs::read(&login).unwrap(), old_login);
    }
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        "defaultProvider = \"custom\"\n"
    );

    fs::remove_dir(&lock).unwrap();
    account.login_state = Some(new_login);
    let native_lock = acquire_config_lock(&login).unwrap();
    assert!(activate_native_step_auth(&account, &store, &[]).is_err());
    assert_eq!(fs::read(&auth).unwrap(), old_auth);
    assert_eq!(fs::read(&login).unwrap(), old_login);
    drop(native_lock);
    activate_native_step_auth(&account, &store, &[]).unwrap();
    assert!(fs::read_to_string(&auth).unwrap().contains("\"new\""));
    assert!(fs::read_to_string(&login).unwrap().contains("\"new\""));
    // 供应商和默认模型一起写
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        "defaultProvider = \"step\"\ndefaultModel = \"step-3.7-flash\"\n"
    );
}

#[tokio::test]
#[serial]
async fn late_ready_response_cannot_finish_cancelled_or_expired_login() {
    let _native = NativeDir::new();
    let dir = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    let flow = PendingFlow {
        poll_token: "test-token".into(),
        profile: PROFILE_CN,
        auth_base_url: AUTH_BASE_CN,
        expires_at: now_secs() + 60,
    };
    let payload = json!({"credential": {"api_key": "test-key"}});

    manager
        .pending
        .lock()
        .await
        .insert("cancelled".into(), flow.clone());
    assert!(manager.cancel_login("cancelled").await);
    assert!(manager
        .finish_login("cancelled", &flow, &payload)
        .await
        .is_err());
    // 取消后再来问直接报「已结束」，不会再发请求
    assert!(manager.poll_login("cancelled").await.is_err());

    let expired = PendingFlow {
        expires_at: now_secs(),
        ..flow
    };
    manager
        .pending
        .lock()
        .await
        .insert("expired".into(), expired.clone());
    assert!(manager
        .finish_login("expired", &expired, &payload)
        .await
        .is_err());
    assert!(manager.poll_login("expired").await.is_err());
    assert!(manager.pending.lock().await.is_empty());
    assert!(manager.list_accounts().await.is_empty());
    assert!(!dir.path().join(STORE_FILENAME).exists());
}

#[tokio::test]
#[serial]
async fn first_signin_refreshes_only_the_matching_native_account_and_survives_sync() {
    let _native = NativeDir::new();
    let data = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(data.path().to_owned());
    let auth = get_stepcode_auth_path().unwrap();
    let login = get_stepcode_login_state_path().unwrap();
    let config = get_stepcode_config_path().unwrap();
    let defaults = b"defaultProvider = \"custom\"\ndefaultModel = \"model-a\"\n";
    fs::write(&config, defaults).unwrap();
    let native = |profile| {
        json!({
            "step": {"type":"oauth", "uid":"same", "profile":profile, "access":"old"},
            "custom": {"type":"api_key", "key":"fixture"}
        })
    };
    write_private_json_line(&auth, &native(PROFILE_CN)).unwrap();
    fs::write(&login, br#"{"accessToken":"old"}"#).unwrap();
    assert_eq!(
        manager.live_summary().await.unwrap().status,
        StepCodeLiveStatus::Uncollected
    );
    let fresh = finish_test_login(&manager, "same", "fresh").await.unwrap();
    let updated = read_auth_file(&auth).unwrap();
    assert_eq!(updated["step"], fresh.auth_entry);
    assert_eq!(updated["custom"], native(PROFILE_CN)["custom"]);
    assert!(!login.exists());
    assert_eq!(fs::read(&config).unwrap(), defaults);
    let status = manager.status().await.unwrap();
    assert_eq!(status.current_account_id, Some(fresh.id));
    assert_eq!(status.accounts[0].auth_entry["access"], "fresh");
    let reloaded = StepCodeAccountManager::new(data.path().to_owned());
    assert_eq!(
        reloaded.list_accounts().await[0].auth_entry,
        fresh.auth_entry
    );

    write_private_json_line(&auth, &native(PROFILE_OVERSEA)).unwrap();
    finish_test_login(&reloaded, "same", "next").await.unwrap();
    assert_eq!(
        read_auth_file(&auth).unwrap()["step"],
        native(PROFILE_OVERSEA)["step"]
    );
}

/// 返回给界面的结构、`Debug` 输出里都没有凭据；账号表是 0600。
#[tokio::test]
#[serial]
async fn credentials_never_reach_the_frontend_or_debug_output() {
    let _native = NativeDir::new();
    let dir = tempfile::tempdir().unwrap();
    let manager = StepCodeAccountManager::new(dir.path().to_path_buf());
    let flow = PendingFlow {
        poll_token: "secret-poll".into(),
        profile: PROFILE_CN,
        auth_base_url: AUTH_BASE_CN,
        expires_at: now_secs() + 60,
    };
    manager
        .pending
        .lock()
        .await
        .insert("flow".into(), flow.clone());
    let payload = json!({"uid": "user", "credential": {
        "api_key": "secret-key",
        "login": {"access_token": "secret-access", "refresh_token": "secret-refresh",
                  "device_id": "secret-device", "app_id": "app"}
    }});
    let account = manager.finish_login("flow", &flow, &payload).await.unwrap();
    manager.switch_with_models(&account.id, &[]).await.unwrap();

    let mapped = crate::commands::map_stepcode_account(account.clone(), Some(&account.id));
    let shown = [
        serde_json::to_string(&mapped).unwrap(),
        serde_json::to_string(&manager.live_summary().await.unwrap()).unwrap(),
        format!("{account:?}"),
        format!("{:?}", manager.status().await.unwrap()),
    ]
    .join("\n");
    assert!(shown.contains("user"));
    assert!(!shown.contains("secret-"), "{shown}");

    let stored = dir.path().join(STORE_FILENAME);
    assert!(fs::read_to_string(&stored).unwrap().contains("secret-key"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [stored, get_stepcode_auth_path().unwrap()] {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
