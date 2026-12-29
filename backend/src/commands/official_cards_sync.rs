//! 官方账号变了之后同步供应商卡，并通知页面和托盘（上游 e34b91cf 的同名模块）。
//! Web 用服务端事件代替 Tauri 事件，前端监听 [`EVENT_OFFICIAL_CARDS_UPDATED`]。

use crate::app_config::AppType;
use crate::commands::workbuddy_account::run_workbuddy;
use crate::services::provider::official_account_cards::{
    auth_provider_for_app, ensure_agy_native_login_card, reconcile_agy_official_current,
    release_hidden_current, saved_accounts, sync_app_cards, OfficialAccountEntry, SavedAccounts,
    OFFICIAL_CARD_APPS,
};
use crate::store::AppState;

/// 某个应用的官方账号卡变了：`{ appType }`。
pub(crate) const EVENT_OFFICIAL_CARDS_UPDATED: &str = "official-account-cards-updated";

pub(crate) fn emit_official_cards_updated(app: &AppType) {
    crate::events::emit(
        EVENT_OFFICIAL_CARDS_UPDATED,
        serde_json::json!({ "appType": app.as_str() }),
    );
    // GET 请求和启动时的同步不会触发托盘的「写接口成功后刷新」
    #[cfg(any(windows, target_os = "macos"))]
    crate::tray::notify_changed();
}

/// 读账号、补卡、收拾直连指针，返回账号列表和改了几处。
///
/// 读账号和删账号用同一把切换锁：删号之前取的旧列表不会在删完之后又把卡建回来。
/// 出错时按「列表不完整」返回，调用方就不会隐藏任何卡。
pub(crate) async fn sync_saved_accounts(
    state: &AppState,
    app: &AppType,
    adopt_unbound: bool,
) -> (SavedAccounts, usize) {
    if auth_provider_for_app(app).is_none() {
        return (SavedAccounts::default(), 0);
    }
    let guard = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    let accounts = collect_saved_accounts(state, app).await;
    // Antigravity 停用着就不对齐直连指针：对齐要读它的客户端文件
    let agy_current = (*app == AppType::Agy && crate::scope::app_enabled(app))
        .then(|| crate::commands::agy_account_manager().last_known_current())
        .flatten();
    let db = state.db.clone();
    let app = app.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let changed =
            sync_cards_for_accounts(&db, &app, &accounts, agy_current.as_deref(), adopt_unbound);
        (app, accounts, changed)
    })
    .await;
    match result {
        Ok((_, accounts, Ok(changed))) => (accounts, changed),
        Ok((app, _, Err(error))) => {
            log::warn!("[OfficialAccountCards] 同步 {app} 官方账号卡片失败: {error}");
            (SavedAccounts::default(), 0)
        }
        Err(error) => {
            log::warn!("[OfficialAccountCards] 同步官方账号卡片任务失败: {error}");
            (SavedAccounts::default(), 0)
        }
    }
}

/// [`sync_saved_accounts`] 里改库的部分。调用方拿着这个应用的切换锁。
pub(crate) fn sync_cards_for_accounts(
    db: &crate::database::Database,
    app: &AppType,
    accounts: &SavedAccounts,
    agy_current_account_id: Option<&str>,
    adopt_unbound: bool,
) -> Result<usize, crate::error::AppError> {
    let mut changed = sync_app_cards(db, app, &accounts.entries)?;
    changed += usize::from(release_hidden_current(db, app, accounts)?);
    if *app == AppType::Agy {
        changed += usize::from(ensure_agy_native_login_card(db, |id| {
            accounts.may_be_local(id)
        })?);
        changed += usize::from(reconcile_agy_official_current(
            db,
            agy_current_account_id,
            None,
            adopt_unbound,
        )?);
    }
    Ok(changed)
}

/// 同步并通知。`account_changed`：用户刚登录或收录了账号——卡没变也要通知（登录状态变了），
/// Antigravity 也可以从本机登录卡换到这个账号的卡。
pub(crate) async fn sync_official_cards_and_emit(
    state: &AppState,
    app: &AppType,
    account_changed: bool,
) {
    let (_, changed) = sync_saved_accounts(state, app, account_changed).await;
    if changed > 0 || account_changed {
        emit_official_cards_updated(app);
    }
}

/// 授权中心里这个应用的账号。列表完不完整见 [`saved_accounts`]。
pub(crate) async fn collect_saved_accounts(state: &AppState, app: &AppType) -> SavedAccounts {
    let entry = |id: String, login: String| OfficialAccountEntry { id, login };
    let entries: Vec<OfficialAccountEntry> = match app {
        AppType::Claude => crate::commands::claude_account_manager()
            .list()
            .await
            .into_iter()
            .map(|account| entry(account.id.clone(), account.label()))
            .collect(),
        AppType::Codex => state
            .codex_oauth_state
            .read()
            .await
            .list_accounts()
            .await
            .into_iter()
            .map(|account| entry(account.id, account.login))
            .collect(),
        AppType::GrokBuild => state
            .xai_oauth_state
            .read()
            .await
            .list_accounts()
            .await
            .into_iter()
            .map(|account| entry(account.id, account.login))
            .collect(),
        AppType::Copilot => state
            .copilot_auth_state
            .read()
            .await
            .list_accounts()
            .await
            .into_iter()
            .map(|account| entry(account.id, account.login))
            .collect(),
        AppType::Agy => crate::commands::agy_account_manager()
            .list()
            .await
            .into_iter()
            .map(|account| entry(account.id.clone(), account.label()))
            .collect(),
        AppType::WorkBuddy => match run_workbuddy(|manager| Ok(manager.list())).await {
            Ok(accounts) => accounts
                .into_iter()
                .map(|account| entry(account.id.clone(), account.label()))
                .collect(),
            Err(error) => {
                log::warn!("[OfficialAccountCards] 读取 WorkBuddy 账号失败: {error}");
                return SavedAccounts::default();
            }
        },
        AppType::Codebuddy => crate::commands::codebuddy_account_manager()
            .list()
            .await
            .into_iter()
            .map(|account| entry(account.id.clone(), account.label()))
            .collect(),
        AppType::StepCode => crate::commands::stepcode_account_manager()
            .list_accounts()
            .await
            .into_iter()
            .map(|account| entry(account.id, account.login))
            .collect(),
        _ => return SavedAccounts::default(),
    };
    saved_accounts(&crate::config::get_app_config_dir(), app, entries)
}

/// 启动后给本机账号补缺的卡。已有的卡、名字和绑定都不动。
pub(crate) async fn sync_all_official_account_cards_on_startup(state: AppState) {
    // Antigravity 当前登的是哪个号要读一次钥匙串才知道；没有收录过账号、或它停用着就不读
    let agy = crate::commands::agy_account_manager();
    if crate::scope::app_enabled(&AppType::Agy)
        && agy.last_known_current().is_none()
        && !agy.list().await.is_empty()
    {
        let _ = agy.current_login_snapshot().await;
    }
    for (app, _) in OFFICIAL_CARD_APPS {
        sync_official_cards_and_emit(&state, app, false).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::test_support::TestHome;
    use std::sync::Arc;

    /// 等着切换锁的同步，读到的是删号之后的列表：不会把刚删的卡建回来。
    #[tokio::test]
    #[serial_test::serial]
    async fn pending_sync_reads_accounts_after_removal_releases_the_switch_lock() {
        let _home = TestHome::new();
        let state = AppState::new(Arc::new(Database::memory().unwrap()));
        state
            .codex_oauth_state
            .read()
            .await
            .add_test_account_with_user_identity("gone", "token", "user")
            .await
            .unwrap();
        let guard = state.proxy_service.lock_switch_for_app("codex").await;
        let sync = sync_saved_accounts(&state, &AppType::Codex, false);
        futures::pin_mut!(sync);
        assert!(futures::poll!(sync.as_mut()).is_pending());
        state
            .codex_oauth_state
            .read()
            .await
            .remove_account("gone")
            .await
            .unwrap();
        drop(guard);
        let (accounts, changed) = sync.await;
        assert!(accounts.entries.is_empty());
        assert_eq!(changed, 0);
        assert!(state
            .db
            .get_all_providers(&AppType::Codex)
            .unwrap()
            .is_empty());
    }
}
