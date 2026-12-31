//! Grok Build Desktop 的主机操作。账号快照由本机管理器保管，API 只返回显示信息。
use std::sync::{Arc, OnceLock};

use axum::extract::State;
use axum::http::{request::Parts, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app_config::AppType;
use crate::commands::grokbuild_desktop_account as commands;
use crate::provider::Provider;
use crate::services::grokbuild_desktop_account::{
    self as desktop, DesktopSyncNotice, GrokBuildDesktopAccountManager,
};
use crate::store::AppState;

pub(crate) fn accounts() -> &'static Arc<GrokBuildDesktopAccountManager> {
    static MANAGER: OnceLock<Arc<GrokBuildDesktopAccountManager>> = OnceLock::new();
    MANAGER.get_or_init(|| {
        Arc::new(GrokBuildDesktopAccountManager::new(
            crate::config::get_app_config_dir(),
        ))
    })
}

pub(crate) fn card(state: &AppState, id: &str) -> Option<Provider> {
    state
        .db
        .get_provider_by_id(id, &AppType::GrokBuild)
        .unwrap_or_else(|error| {
            log::warn!("读取 Grok Build 卡片失败，跳过桌面端同步: {error}");
            None
        })
}

fn current_card(state: &AppState) -> Option<Provider> {
    let app = AppType::GrokBuild;
    let id =
        crate::mode::current::provider_for(&state.db, &app, crate::mode::current::Purpose::InUse)
            .unwrap_or_else(|error| {
            log::warn!("读取 Grok Build 当前卡片失败: {error}");
            None
        })?;
    card(state, &id)
        .filter(|target| !(crate::mode::current::is_proxy(&app) && target.has_official_category()))
}

fn notify(notice: Option<DesktopSyncNotice>) -> bool {
    if let Some(notice) = notice {
        crate::events::emit("grokbuild-desktop-sync", json!(notice));
        return false;
    }
    true
}

pub(crate) fn after_switch(state: &AppState, id: &str) {
    // 新增但未切换时不能把这张卡写到桌面端，路由中的官方卡也不能接管桌面端。
    if let Some(target) = current_card(state).filter(|target| target.id == id) {
        notify(desktop::sync_after_switch(&target, accounts()));
    }
}

pub(crate) fn after_edit(state: &AppState, previous: Option<Provider>, next_id: Option<&str>) {
    let next = next_id.and_then(|id| card(state, id));
    let current = current_card(state);
    let active = next
        .as_ref()
        .filter(|next| current.as_ref().is_some_and(|c| c.id == next.id));
    match (previous.as_ref(), active) {
        (Some(old), Some(target)) => {
            notify(desktop::sync_after_save(old, target, accounts()));
        }
        (Some(old), None) => {
            notify(desktop::sync_after_idle_card_change(
                old,
                next.as_ref(),
                current.as_ref(),
                accounts(),
            ));
        }
        (None, Some(target)) => {
            notify(desktop::sync_after_switch(target, accounts()));
        }
        (None, None) => {}
    }
}

pub(crate) async fn after_mode(state: &AppState, app: &AppType) {
    if *app != AppType::GrokBuild {
        return;
    }
    let state = state.clone();
    if let Err(error) = tokio::task::spawn_blocking(move || {
        if let Some(target) = current_card(&state) {
            notify(desktop::sync_after_mode_change(&target, accounts()));
        }
    })
    .await
    {
        log::warn!("切换模式后同步 Grok Build Desktop 失败: {error}");
    }
}

pub(crate) async fn reconcile_usage() {
    if let Err(error) =
        tokio::task::spawn_blocking(crate::grok_desktop_usage::reconcile_logged).await
    {
        log::warn!("更新 Grok Build Desktop 用量 hook 失败: {error}");
    }
}

pub(crate) fn router<S: Clone + Send + Sync + 'static>(state: AppState) -> Router<S> {
    Router::new()
        .route("/api/grokbuild/desktop/status", get(status))
        .route("/api/grokbuild/desktop/live-state", get(live_state))
        .route("/api/grokbuild/desktop/usage", get(usage).put(set_usage))
        .route("/api/grokbuild/desktop/import-current", post(import))
        .route("/api/grokbuild/desktop/prepare-new-login", post(prepare))
        .route("/api/grokbuild/desktop/open-app", post(open))
        .route("/api/grokbuild/desktop/retry-sync", post(retry))
        .with_state(state)
}

type Error = (StatusCode, Json<Value>);
fn error(message: impl ToString) -> Error {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": message.to_string()})),
    )
}

fn require_enabled() -> Result<(), Error> {
    crate::scope::require_enabled(&AppType::GrokBuild).map_err(error)
}

async fn status() -> Result<Json<crate::grok_desktop::GrokBuildDesktopStatus>, Error> {
    tokio::task::spawn_blocking(crate::grok_desktop::desktop_status)
        .await
        .map(Json)
        .map_err(error)
}

async fn live_state() -> Result<Json<desktop::GrokBuildDesktopLiveState>, Error> {
    require_enabled()?;
    commands::grokbuild_desktop_account_live_state()
        .await
        .map(Json)
        .map_err(error)
}

async fn import() -> Result<Json<commands::GrokBuildDesktopImportResult>, Error> {
    require_enabled()?;
    commands::grokbuild_desktop_account_import_current()
        .await
        .map(Json)
        .map_err(error)
}

async fn prepare() -> Result<Json<Value>, Error> {
    require_enabled()?;
    commands::grokbuild_desktop_account_prepare_new_login()
        .await
        .map(|account| Json(json!(account)))
        .map_err(error)
}

async fn open(parts: Parts) -> Result<Json<()>, Error> {
    if !crate::web_desktop_app::is_local(&parts) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error": "请在运行服务的本机打开 Grok Build Desktop"})),
        ));
    }
    require_enabled()?;
    commands::grokbuild_desktop_account_open_app()
        .await
        .map(Json)
        .map_err(error)
}

async fn retry(State(state): State<AppState>) -> Result<Json<bool>, Error> {
    require_enabled()?;
    tokio::task::spawn_blocking(move || {
        current_card(&state)
            .filter(desktop::follows_card)
            .is_some_and(|card| notify(desktop::sync_after_switch(&card, accounts())))
    })
    .await
    .map(Json)
    .map_err(error)
}

async fn usage() -> Result<Json<crate::grok_desktop_usage::GrokDesktopUsageStatus>, Error> {
    tokio::task::spawn_blocking(crate::grok_desktop_usage::status)
        .await
        .map(Json)
        .map_err(error)
}

#[derive(serde::Deserialize)]
struct Toggle {
    enabled: bool,
}

async fn set_usage(Json(toggle): Json<Toggle>) -> Result<Json<()>, Error> {
    if toggle.enabled {
        crate::scope::Feature::Usage
            .require_for(&AppType::GrokBuild)
            .map_err(error)?;
    }
    tokio::task::spawn_blocking(move || crate::grok_desktop_usage::set_enabled(toggle.enabled))
        .await
        .map_err(error)?
        .map(Json)
        .map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestHome;
    use std::fs;

    #[tokio::test]
    #[serial_test::serial]
    async fn desktop_usage_is_opt_in_and_keeps_other_hooks() {
        let home = TestHome::new();
        fs::create_dir_all(home.path().join(".grok/build-desktop")).unwrap();
        let hooks = home.path().join(".cursor/hooks.json");
        fs::create_dir_all(hooks.parent().unwrap()).unwrap();
        let existing = json!({"version":1,"hooks":{"stop":[
            {"command":"./notify.sh"},
            {"command":"~/.cc-switch/hooks/cc-switch-grok-desktop-usage.sh"}
        ]}});
        fs::write(&hooks, existing.to_string()).unwrap();

        let state = AppState::new(Arc::new(crate::database::Database::memory().unwrap()));
        let app: Router = router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/api/grokbuild/desktop",
            listener.local_addr().unwrap()
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let usage = format!("{url}/usage");
        reconcile_usage().await;
        let status: Value = client
            .get(&usage)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            status,
            json!({"enabled":false, "available":true, "blocked":false})
        );
        assert_eq!(fs::read_to_string(&hooks).unwrap(), existing.to_string());
        // 没有 ConnectInfo 时不能代客户端启动主机上的桌面应用。
        assert_eq!(
            client
                .post(format!("{url}/open-app"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );

        let toggle = |enabled: bool| client.put(&usage).json(&json!({"enabled":enabled})).send();
        let entries = || serde_json::from_slice::<Value>(&fs::read(&hooks).unwrap()).unwrap();
        let stale_settings = crate::settings::get_settings();
        assert!(toggle(true).await.unwrap().status().is_success());
        crate::settings::update_settings_from_frontend(stale_settings).unwrap();
        assert!(crate::settings::get_settings().grok_desktop_usage);
        assert_eq!(entries()["hooks"]["stop"].as_array().unwrap().len(), 3);
        {
            let _off = crate::scope::disable_features_for_test(&[crate::scope::Feature::Usage]);
            crate::grok_desktop_usage::reconcile_logged();
            assert_eq!(entries(), existing);
        }
        reconcile_usage().await;
        assert_eq!(entries()["hooks"]["stop"].as_array().unwrap().len(), 3);
        assert!(toggle(false).await.unwrap().status().is_success());
        assert_eq!(entries(), existing);
        fs::write(&hooks, "{broken").unwrap();
        assert!(!toggle(true).await.unwrap().status().is_success());
        assert!(!crate::settings::get_settings().grok_desktop_usage);
        assert_eq!(fs::read_to_string(hooks).unwrap(), "{broken");
        server.abort();
    }
}
