//! 托盘点击的动作（在 tokio 侧执行）：切换供应商、累加式添加、项目切换。照上游
//! `handle_provider_click` / `add_provider_from_tray` / `handle_profile_tray_event` 移植；
//! 成功后发和对应 HTTP 接口同名的事件，开着的浏览器页面经 SSE 刷新，要重启客户端才生效的记一条
//! 反馈行；失败记进问题区（[`super::status`]）。

use crate::app_config::AppType;
use crate::error::AppError;
use crate::services::profile::{ProfileScope, ProfileService};
use crate::services::provider::ProviderService;
use crate::store::AppState;

use super::collect::{added_provider_ids, provider_needs_routing, provider_opens_app, tray_mode};
use super::model::{switch_feedback, TrayAction, TrayFeedback, TrayMode, TrayNavigation};
use super::status;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClickOutcome {
    /// 切过去了 / 加进配置了；`mode` 是点击时的模式，决定要不要出反馈行。
    Switched { mode: TrayMode, name: String },
    /// 已经在用 / 已添加 / 故障转移开着（只读）：什么都不做。
    Unchanged,
    /// 直连下点了需要路由的那家：不直接切，打开应用页弹「需要路由」。
    NeedsRoute,
}

/// 点一家供应商。切换照旧走命令层（`switch_provider_by_name_internal`：里面先拿切换锁再看
/// 模式；agy 先换授权中心绑定的登录）。不先关掉自动故障转移；点已勾着的那家不再写一次客户端文件。
pub(crate) fn handle_provider_click(
    state: &AppState,
    app: &AppType,
    provider_id: &str,
) -> Result<ClickOutcome, AppError> {
    let mode = tray_mode(state, app);
    if mode == TrayMode::Additive {
        return add_provider_from_tray(state, app, provider_id);
    }
    let current =
        crate::mode::current::provider_for(&state.db, app, crate::mode::current::Purpose::InUse)?;
    if current.as_deref() == Some(provider_id) {
        return Ok(ClickOutcome::Unchanged);
    }
    if mode == TrayMode::Failover {
        log::info!("[Tray] {} 的故障转移开着，托盘只读，不切换", app.as_str());
        return Ok(ClickOutcome::Unchanged);
    }
    let provider = state
        .db
        .get_provider_by_id(provider_id, app)?
        .ok_or_else(|| AppError::Message(format!("供应商 {provider_id} 不存在")))?;
    if mode == TrayMode::Direct && provider_needs_routing(app, &provider) {
        return Ok(ClickOutcome::NeedsRoute);
    }
    let result = crate::commands::switch_provider_by_name_internal(
        state,
        app.as_str().to_string(),
        provider_id.to_string(),
    )
    .map_err(AppError::Message)?;
    for warning in &result.warnings {
        log::warn!("[Tray] 切换 {} 到 {provider_id}: {warning}", app.as_str());
    }
    Ok(ClickOutcome::Switched {
        mode,
        name: provider.name,
    })
}

/// 累加式应用点一家：和界面的「添加 / 启用」同一条路（Kimi、Copilot、Qoder 的添加不改默认
/// 模型，走 `add_to_live_config`；其他走切换）。托盘只加不减：移除要确认，默认那家还不能
/// 移除，这些都留在界面里。
fn add_provider_from_tray(
    state: &AppState,
    app: &AppType,
    provider_id: &str,
) -> Result<ClickOutcome, AppError> {
    let rows = state.db.get_provider_rows(app)?.readable;
    let provider = rows
        .get(provider_id)
        .ok_or_else(|| AppError::Message(format!("供应商 {provider_id} 不存在")))?;
    if provider_opens_app(app, provider) {
        return Ok(ClickOutcome::Unchanged);
    }
    let addable = added_provider_ids(&state.db, app, &rows)
        .is_some_and(|added| !added.iter().any(|id| id == provider_id));
    if !addable {
        return Ok(ClickOutcome::Unchanged);
    }
    if matches!(app, AppType::Kimi | AppType::Copilot | AppType::Qoder) {
        ProviderService::add_to_live_config(state, app.clone(), provider_id)?;
    } else {
        ProviderService::switch(state, app.clone(), provider_id)?;
    }
    Ok(ClickOutcome::Switched {
        mode: TrayMode::Additive,
        name: provider.name.clone(),
    })
}

/// 在默认浏览器里打开（可带应用页与意图）。服务还没绑定好时什么都不做。
pub(crate) fn open_in_browser(navigation: &TrayNavigation) {
    match crate::local_browser_url() {
        Some(base) => {
            let url = navigation.url(&base);
            if let Err(error) = open::that_detached(&url) {
                log::warn!("[Tray] 打开浏览器失败: {url}: {error}");
            }
        }
        None => log::info!("[Tray] 服务还没启动好，稍后再试"),
    }
}

/// 执行一个要动数据的托盘动作（供应商 / 项目）。在浏览器中打开、退出由主线程直接做。
pub(crate) async fn run(state: AppState, action: TrayAction) {
    match action {
        TrayAction::Provider { app, provider_id } => {
            log::info!("[Tray] 托盘切换 {} 到 {provider_id}", app.as_str());
            let blocking_state = state.clone();
            let (blocking_app, blocking_id) = (app.clone(), provider_id.clone());
            let outcome = tokio::task::spawn_blocking(move || {
                handle_provider_click(&blocking_state, &blocking_app, &blocking_id)
            })
            .await
            .map_err(|e| AppError::Message(format!("托盘切换任务失败: {e}")))
            .and_then(|result| result);
            match outcome {
                // 同 HTTP 切换接口：别的标签页靠这条推送刷新当前供应商与累加式的「已添加」
                Ok(ClickOutcome::Switched { mode, name }) => {
                    status::clear_app_problems(&app);
                    if let Some(feedback) = switch_feedback(&app, mode, name) {
                        status::record_feedback(feedback);
                    }
                    crate::web_server::emit_provider_changed(app.as_str(), &provider_id, "tray")
                }
                Ok(ClickOutcome::NeedsRoute) => {
                    open_in_browser(&TrayNavigation::needs_route(&app, &provider_id))
                }
                Ok(ClickOutcome::Unchanged) => {}
                Err(error) => {
                    log::error!("[Tray] 托盘切换 {} 失败: {error}", app.as_str());
                    status::record_switch_failure(&app, error.to_string());
                }
            }
        }
        TrayAction::Profile { scope, profile_id } => {
            let scope = match ProfileScope::parse(&scope) {
                Ok(scope) => scope,
                Err(error) => {
                    log::error!("[Tray] 未知的项目分组: {error}");
                    return;
                }
            };
            // 与浏览器里的项目写入同一把锁，否则那边 apply 收尾写指针会把这里的改动盖掉。
            let _serial = crate::web_server::PROFILE_LOCK.lock().await;
            match profile_id {
                // 「不使用项目」：只清这个分组的当前项目标记，不动配置
                None => match state.db.set_current_profile_id(scope.as_str(), None) {
                    Ok(()) => crate::events::emit(
                        "profile-applied",
                        serde_json::json!({ "profileId": null, "scope": scope.as_str() }),
                    ),
                    Err(error) => log::error!("[Tray] 清除当前项目失败: {error}"),
                },
                Some(profile_id) => {
                    log::info!("[Tray] 应用项目 {profile_id}（{} 组）", scope.as_str());
                    match ProfileService::apply(&state, &profile_id, scope).await {
                        Ok(warnings) => {
                            for warning in &warnings {
                                log::warn!("[Tray] 应用项目 {profile_id}: {warning}");
                            }
                            for app in scope.apps() {
                                status::clear_app_problems(app);
                            }
                            // 应用项目会同时改供应商、MCP、Skills、提示词，值得说一声。
                            let name = state
                                .db
                                .get_profile(&profile_id)
                                .ok()
                                .flatten()
                                .map(|profile| profile.name);
                            if let (Some(name), Some(app)) = (name, scope.apps().first()) {
                                status::record_feedback(TrayFeedback::ProfileApplied {
                                    app: app.clone(),
                                    name,
                                });
                            }
                            crate::web_server::emit_profile_apply_events(
                                &state,
                                &profile_id,
                                scope,
                            );
                        }
                        Err(error) => {
                            log::error!("[Tray] 应用项目 {profile_id} 失败: {error}");
                            if let Some(app) = scope.apps().first() {
                                status::record_switch_failure(app, error.to_string());
                            }
                        }
                    }
                }
            }
        }
        TrayAction::Open(_) | TrayAction::Quit => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::provider::Provider;
    use crate::test_support::TestHome;

    fn state() -> AppState {
        AppState::new(Arc::new(crate::database::Database::memory().unwrap()))
    }

    #[test]
    #[serial_test::serial]
    fn clicking_the_provider_in_use_changes_nothing() {
        let _home = TestHome::new();
        let state = state();
        let provider =
            Provider::with_id("a".into(), "A".into(), serde_json::json!({"env": {}}), None);
        state.db.save_provider(&AppType::Claude, &provider).unwrap();
        crate::settings::set_current_provider(&AppType::Claude, Some("a")).unwrap();
        assert_eq!(
            handle_provider_click(&state, &AppType::Claude, "a").unwrap(),
            ClickOutcome::Unchanged
        );
        crate::settings::set_current_provider(&AppType::Claude, None).unwrap();
    }

    #[test]
    #[serial_test::serial]
    fn direct_mode_sends_providers_that_need_routing_to_the_browser() {
        let _home = TestHome::new();
        let state = state();
        let mut chat = Provider::with_id(
            "chat".into(),
            "Chat".into(),
            serde_json::json!({"env": {}}),
            None,
        );
        chat.meta =
            Some(serde_json::from_value(serde_json::json!({"apiFormat": "openai_chat"})).unwrap());
        state.db.save_provider(&AppType::Claude, &chat).unwrap();
        assert_eq!(
            handle_provider_click(&state, &AppType::Claude, "chat").unwrap(),
            ClickOutcome::NeedsRoute
        );
    }

    #[test]
    #[serial_test::serial]
    fn additive_login_cards_and_unknown_rows_are_not_added() {
        let _home = TestHome::new();
        let state = state();
        let mut login = Provider::with_id(
            "login".into(),
            "Official".into(),
            serde_json::json!({}),
            None,
        );
        login.category = Some("official".into());
        state.db.save_provider(&AppType::Copilot, &login).unwrap();
        assert_eq!(
            handle_provider_click(&state, &AppType::Copilot, "login").unwrap(),
            ClickOutcome::Unchanged
        );
        assert!(handle_provider_click(&state, &AppType::Copilot, "missing").is_err());
    }
}
