//! Web 模式控制：直连指针独立于代理路由，客户端文件与模式一起提交。
//! 所有生命周期入口先拿进程内服务锁，再拿应用切换锁，最后进入写入引擎。
use super::{
    contract, current, operation, stack,
    state::{self, op, Mode, ModeState, PendingTarget, StackRoleBindings, StackState},
};
use std::collections::BTreeMap;

use crate::app_config::AppType;
use crate::claude_desktop_config::{self, DesktopTarget};
use crate::error::AppError;
use crate::live::engine::DeviceStore;
use crate::live::project::agy::{self as agy_project, AgyProjection};
use crate::live::project::claude::{
    direct_patch, proxy_projection, ClaudeProjection, ProxyAuth, StackRoleModel,
    PROXY_TOKEN_PLACEHOLDER,
};
use crate::live::project::gemini::GeminiProjection;
use crate::live::project::grok::GrokProjection;
use crate::provider::Provider;
use crate::services::provider::{
    agy_direct, claude_direct, codex_direct, gemini_direct, grok_direct,
};
use crate::store::AppState;

static SERVICE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub(crate) async fn lock_service() -> tokio::sync::MutexGuard<'static, ()> {
    SERVICE_LOCK.lock().await
}

#[derive(Clone, Copy)]
pub(crate) enum EditorEdits<'a> {
    Claude(
        &'a [crate::services::provider::claude_editor::JsonChange],
        crate::services::provider::claude_editor::ConflictPolicy,
    ),
    Codex(&'a crate::services::provider::editor_toml::TomlEdits),
    Gemini(&'a crate::services::provider::gemini_editor::GeminiEdits),
    Grok(&'a crate::services::provider::editor_toml::TomlEdits),
}

/// 有路由模式的应用（[`AppSpec::route_mode`](crate::app_config::AppSpec::route_mode)）：本地路由的
/// 在前，Claude Desktop、Antigravity 在后（它们经同一个路由服务转发，只是没有故障转移）。
///
/// 只列启用的应用：停用的应用一定在直连（停用前先退出路由，见 [`stop_managing`]；进入路由前
/// 检查启用），启动接上、退出分离、重写契约都不该碰它的文件。
pub(crate) fn route_mode_apps() -> impl Iterator<Item = AppType> {
    let apps = || crate::scope::enabled_apps().filter(|app| app.spec().route_mode);
    apps()
        .filter(|app| app.spec().local_proxy)
        .chain(apps().filter(|app| !app.spec().local_proxy))
}
fn require_app(app: &AppType) -> Result<(), AppError> {
    if app.spec().route_mode {
        Ok(())
    } else {
        Err(AppError::Message(format!(
            "{} 不支持本地路由",
            app.as_str()
        )))
    }
}
fn provider(state: &AppState, app: &AppType, id: &str) -> Result<Provider, AppError> {
    state
        .db
        .get_provider_by_id(id, app)?
        .ok_or_else(|| AppError::Message(format!("供应商 {id} 不存在")))
}
fn stored_mode(app: &AppType) -> Result<ModeState, AppError> {
    state::mode_state(&DeviceStore::for_device(), app.as_str())
}
fn reject_official(app: &AppType, row: &Provider) -> Result<(), AppError> {
    // agy 的官方卡按登录方式认（`agy_direct::is_official`），不只看分类
    let official = match app {
        AppType::Agy => agy_direct::is_official(row),
        _ => row.has_official_category(),
    };
    if official && !crate::services::provider::official_provider_supports_proxy_takeover(app, row) {
        Err(AppError::Message("该官方供应商不支持本地路由".into()))
    } else {
        Ok(())
    }
}

/// 保存路由卡和生成代理契约共用的检查，写全局设置之前就能拒绝。不能路由的有：
/// - 官方登录卡：Google 登录走 agy 自己的内部接口，代理接不了，也不冒充客户端；
/// - 没有 Key 的卡：投影出来就是官方登录；
/// - 带自定义 CA 证书的卡：代理的上游客户端是共用的，没有按供应商加证书的口子，只能直连。
pub(crate) fn validate_agy_route(
    route: &Provider,
    projection: &AgyProjection,
) -> Result<(), AppError> {
    if agy_direct::is_official(route) {
        return Err(AppError::Message(
            "Antigravity 的官方登录不能走路由 (An Antigravity official login cannot be routed)"
                .to_string(),
        ));
    }
    if projection.is_login() {
        return Err(AppError::Message(format!(
            "「{}」没有 API Key，不能走路由 (\"{}\" has no API key and cannot be routed)",
            route.name, route.name
        )));
    }
    if projection.exclusive.contains_key("caCertPath") {
        return Err(AppError::Message(format!(
            "「{}」用了自定义 CA 证书，只能直连 (\"{}\" uses a custom CA certificate and can only connect directly)",
            route.name, route.name
        )));
    }
    Ok(())
}

/// agy 路由那家的代理契约；不能路由的卡在 [`validate_agy_route`] 里拒绝。
fn agy_contract(route: &Provider, proxy_url: &str) -> Result<AgyProjection, AppError> {
    let projection = agy_direct::projection(route)?;
    validate_agy_route(route, &projection)?;
    Ok(AgyProjection::proxy_contract(
        &projection,
        proxy_url,
        PROXY_TOKEN_PLACEHOLDER,
    ))
}
/// 写给客户端的代理地址（客户端地址优先，见 [`crate::services::proxy::client_origin`]）。
fn origin(address: &str, port: u16) -> String {
    crate::services::proxy::client_origin(address, port)
}
fn live_owner(
    state: &AppState,
    app: &AppType,
    mode: &ModeState,
) -> Result<Option<Provider>, AppError> {
    if mode.attached {
        mode.proxy_route
            .as_deref()
            .map(|id| state.db.get_provider_by_id(id, app))
            .transpose()
            .map(Option::flatten)
    } else {
        current::direct_provider(&state.db, app)
    }
}
fn codex_owner<'a>(mode: &'a ModeState, owner: Option<&'a Provider>) -> codex_direct::Owner<'a> {
    match mode.contract.as_ref().filter(|_| mode.attached) {
        Some(contract) => codex_direct::Owner::Contract {
            contract,
            route: owner,
        },
        None => owner.map_or(codex_direct::Owner::None, codex_direct::Owner::Provider),
    }
}
/// 日志里的模式名。
fn mode_label(proxy: bool, stack: bool) -> &'static str {
    match (proxy, stack) {
        (false, _) => "直连",
        (true, false) => "路由",
        (true, true) => "聚合",
    }
}

/// 日志里写没写客户端文件。
fn rewrite_label(rewritten: bool) -> &'static str {
    if rewritten {
        "已重写"
    } else {
        "没变，未重写"
    }
}

/// 只给日志用：读不到 Stack 状态时按没开聚合记。
fn stack_enabled(app: &AppType) -> bool {
    state::stack(&DeviceStore::for_device(), app.as_str()).is_ok_and(|stack| stack.enabled)
}

/// 这次操作实际生效的是什么：在应用切换锁里算出来，不按界面上可能过时的模式推断。客户端
/// 文件有没有改写和代理当场换上游是两回事。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteSwitchResult {
    pub kind: RouteSwitchKind,
    pub client_config_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteSwitchKind {
    /// 直连（或代理模式但没接上）：只记下路由目标，下次接上路由 / 聚合时用。
    Remembered,
    Route,
    Stack,
}

impl RouteSwitchResult {
    fn remembered() -> Self {
        Self {
            kind: RouteSwitchKind::Remembered,
            client_config_changed: false,
        }
    }
}

/// 保存路由契约时不修改直连指针；相同契约仍允许更新实际请求路由。返回有没有改写客户端文件
/// （契约没变时只落定状态，不碰文件）。
async fn write_proxy(
    state: &AppState,
    app: &AppType,
    row: &Provider,
    url: &str,
    op_name: &str,
) -> Result<bool, AppError> {
    write_proxy_with_stack(state, app, row, url, op_name, None).await
}
async fn write_proxy_with_stack(
    state: &AppState,
    app: &AppType,
    row: &Provider,
    url: &str,
    op_name: &str,
    change: Option<StackState>,
) -> Result<bool, AppError> {
    write_proxy_with_edits(state, app, row, url, op_name, change, None).await
}
async fn write_proxy_with_edits(
    state: &AppState,
    app: &AppType,
    row: &Provider,
    url: &str,
    op_name: &str,
    change: Option<StackState>,
    edits: Option<EditorEdits<'_>>,
) -> Result<bool, AppError> {
    reject_official(app, row)?;
    let before = stored_mode(app)?;
    let owner = live_owner(state, app, &before)?;
    let mut stack_state = match change {
        Some(next) => next,
        None => state::stack(&DeviceStore::for_device(), app.as_str())?,
    };
    if stack_state.enabled {
        add_default(app, &mut stack_state, row);
    }
    let pending_mode = |mode| PendingTarget {
        state: Some(mode),
        stack: Some(stack_state.clone()),
        ..PendingTarget::default()
    };
    let members = super::stack::published_members(&state.db, app, &stack_state, Some(&row.id))?;
    let mut after = ModeState {
        mode: Some(Mode::Proxy),
        attached: true,
        proxy_route: Some(row.id.clone()),
        contract: None,
    };
    match app {
        AppType::Claude => {
            let auth = if row.uses_managed_account_auth() {
                ProxyAuth::Managed {
                    auth_token: !row.is_github_copilot()
                        || row
                            .settings_config
                            .pointer("/env/ANTHROPIC_API_KEY")
                            .is_none(),
                }
            } else {
                ProxyAuth::AuthToken
            };
            let (stack_roles, _) = stack::claude_role_models(&members, &stack_state.role_bindings);
            let role_models: BTreeMap<_, _> = stack_roles
                .iter()
                .map(|(role, model)| {
                    (
                        *role,
                        StackRoleModel {
                            id: &model.id,
                            name: &model.name,
                        },
                    )
                })
                .collect();
            let mut projection = proxy_projection(
                &ClaudeProjection::of(&row.settings_config),
                &row.name,
                url,
                auth,
                (!role_models.is_empty()).then_some(&role_models),
            );
            let published = stack::claude_published(&members);
            with_stack_models(&mut projection, &published, &stack_roles);
            if !published.is_empty() {
                // 其余发布模型成员的兼容开关按性质并进契约，见 [`with_member_switches`]
                let others: Vec<_> = members
                    .iter()
                    .filter(|member| !member.route)
                    .map(|member| ClaudeProjection::of(&member.provider.settings_config).exclusive)
                    .collect();
                with_member_switches(&mut projection.exclusive, &others);
            }
            after.contract = Some(contract::claude(&projection));
            if edits.is_none() && before.attached && before.contract == after.contract {
                operation::commit_target(
                    &state.db,
                    &DeviceStore::for_device(),
                    app.as_str(),
                    &pending_mode(after),
                )?;
                return Ok(false);
            }
            let previous = claude_direct::previous_projection(&state.db, owner.as_ref())?;
            let mut patch = direct_patch(previous.as_ref(), &projection);
            crate::services::provider::claude_official::strip_from_patch(&mut patch);
            let mut pending = claude_direct::recorded_target(None, &projection);
            pending.state = Some(after);
            pending.stack = Some(stack_state.clone());
            if let Some(EditorEdits::Claude(changes, on_conflict)) = edits {
                let combined = crate::services::provider::claude_editor::EditorPatch {
                    changes,
                    on_conflict,
                    key_fields: Some(patch),
                };
                operation::AppWrite::begin(&state.db, app.as_str())?.run(
                    op_name,
                    &[operation::FileChange {
                        file: claude_direct::settings_file(),
                        patch: &combined,
                    }],
                    pending,
                )?;
            } else {
                claude_direct::run(&state.db, op_name, Some(&patch), pending)?;
            }
        }
        AppType::Codex => {
            let owner = codex_owner(&before, owner.as_ref());
            let base_url = format!("{url}/v1");
            let target = codex_direct::Target::Proxy {
                route: row,
                base_url: &base_url,
                stack: &members,
            };
            let mut prepared = codex_direct::prepare(state, &owner, &target)?;
            codex_direct::prepare_official_rows(&state.db, &owner, &target, &mut prepared).await?;
            let planned = codex_direct::plan(&state.db, &owner, &target, &prepared)?;
            after.contract = Some(planned.contract.clone());
            // 改用 CC Switch 的目录时契约可能没变，也要重写。
            if edits.is_none()
                && op_name != op::CATALOG
                && before.attached
                && before.contract == after.contract
            {
                operation::commit_target(
                    &state.db,
                    &DeviceStore::for_device(),
                    app.as_str(),
                    &pending_mode(after),
                )?;
                return Ok(false);
            }
            codex_direct::run_with_edits(
                &state.db,
                op_name,
                planned,
                &prepared,
                pending_mode(after),
                match edits {
                    Some(EditorEdits::Codex(edits)) => Some(edits),
                    _ => None,
                },
            )?;
        }
        AppType::Gemini => {
            let projection = GeminiProjection::proxy_contract(
                &gemini_direct::projection(row)?,
                url,
                PROXY_TOKEN_PLACEHOLDER,
            );
            after.contract = Some(contract::gemini(&projection));
            if edits.is_none() && before.attached && before.contract == after.contract {
                operation::commit_target(
                    &state.db,
                    &DeviceStore::for_device(),
                    app.as_str(),
                    &pending_mode(after),
                )?;
                return Ok(false);
            }
            gemini_direct::run_with_edits(
                &state.db,
                op_name,
                Some(&projection),
                pending_mode(after),
                match edits {
                    Some(EditorEdits::Gemini(edits)) => Some(edits),
                    _ => None,
                },
            )?;
        }
        AppType::GrokBuild => {
            let projection = GrokProjection::proxy_contract(
                &grok_direct::projection(row)?,
                &format!("{url}/grokbuild/v1"),
                PROXY_TOKEN_PLACEHOLDER,
            )?;
            after.contract = Some(contract::grok(&projection));
            if edits.is_none() && before.attached && before.contract == after.contract {
                operation::commit_target(
                    &state.db,
                    &DeviceStore::for_device(),
                    app.as_str(),
                    &pending_mode(after),
                )?;
                return Ok(false);
            }
            grok_direct::run(
                &state.db,
                op_name,
                owner.as_ref(),
                Some(&projection),
                pending_mode(after),
                match edits {
                    Some(EditorEdits::Grok(edits)) => Some(edits),
                    _ => None,
                },
                None,
            )?;
        }
        AppType::ClaudeDesktop => {
            // 路由模式写指向本地路由 `/claude-desktop` 的网关 profile，模型列表是路由那家的映射表，
            // 聚合模式再跟上别家发布的模型。契约是 profile 的摘要：换路由时模型列表没变就不重写
            // 文件（Desktop 只在启动时读配置，重写就要重启它）。
            let profile = claude_desktop_config::route_profile(
                &state.db,
                row,
                url,
                &stack::desktop_published(&members),
            )?;
            after.contract = Some(contract::claude_desktop(&profile));
            let unchanged = before.attached && before.contract == after.contract;
            claude_desktop_config::run(
                &state.db,
                op_name,
                (!unchanged).then_some(DesktopTarget::Profile(&profile)),
                pending_mode(after),
            )?;
            return Ok(!unchanged);
        }
        AppType::Agy => {
            // 契约是网关块（代理地址、占位 Key、协议）和 openai 协议下的模型表；聚合模式下 openai
            // 契约再接上其余成员发布的模型（genai 的由代理现场返回）。同协议换路由契约不变，不碰
            // 文件。直连那家带进来的独有字段（`caCertPath`）在接上路由时删掉。
            let route_protocol = agy_project::row_wire_protocol(&row.settings_config);
            let stack_models = stack::agy_published(&members, Some(route_protocol));
            let mut projection = agy_contract(row, url)?;
            projection.append_stack_models(&stack_models);
            after.contract = Some(contract::agy(&projection));
            let unchanged = before.attached && before.contract == after.contract;
            let previous = if before.attached {
                None
            } else {
                owner
                    .as_ref()
                    .and_then(|row| agy_direct::projection(row).ok())
            };
            let patch = agy_project::direct_patch(previous.as_ref(), &projection);
            agy_direct::run(
                &state.db,
                op_name,
                (!unchanged).then_some(&patch as &dyn crate::live::patch::LivePatch),
                pending_mode(after),
            )?;
            return Ok(!unchanged);
        }
        _ => require_app(app)?,
    }
    Ok(true)
}
fn write_direct(state: &AppState, app: &AppType, detach: bool) -> Result<(), AppError> {
    let before = stored_mode(app)?;
    let owner = live_owner(state, app, &before)?;
    let direct = current::direct_provider(&state.db, app)?.filter(|row| {
        !crate::services::proxy::ProxyService::live_has_proxy_placeholder_for_app(
            &state.db,
            app,
            &row.settings_config,
        )
    });
    let after = ModeState {
        mode: Some(if detach { Mode::Proxy } else { Mode::Direct }),
        attached: false,
        contract: None,
        proxy_route: before.proxy_route.clone(),
    };
    let op_name = if detach { op::DETACH } else { op::EXIT };
    if !before.attached {
        return operation::commit_target(
            &state.db,
            &DeviceStore::for_device(),
            app.as_str(),
            &PendingTarget::mode(after),
        );
    }
    match app {
        AppType::Claude => {
            let previous = claude_direct::previous_projection(&state.db, owner.as_ref())?;
            let projection = direct
                .as_ref()
                .map(|p| ClaudeProjection::of(&p.settings_config))
                .unwrap_or_default();
            let mut patch = direct_patch(previous.as_ref(), &projection);
            crate::services::provider::claude_official::strip_from_patch(&mut patch);
            let mut pending = claude_direct::recorded_target(None, &projection);
            pending.state = Some(after);
            // 退出代理（不是退出 CC Switch 时的分离）回到直连的官方卡：和切换一样把它绑的
            // 账号换进 Claude Code 的登录（代理期间可能改过这张卡绑的号）
            let login_target = direct.as_ref().filter(|_| op_name == op::EXIT);
            crate::services::provider::claude_official::with_login_switch(login_target, || {
                claude_direct::run(&state.db, op_name, Some(&patch), pending)
            })?;
        }
        AppType::Codex => {
            let owner = codex_owner(&before, owner.as_ref());
            let write = |row: Option<&Provider>| -> Result<(), AppError> {
                let target = codex_direct::Target::Direct(row);
                let prepared = codex_direct::prepare(state, &owner, &target)?;
                let planned = codex_direct::plan(&state.db, &owner, &target, &prepared)?;
                codex_direct::run(
                    &state.db,
                    op_name,
                    planned,
                    &prepared,
                    PendingTarget::mode(after.clone()),
                )?;
                Ok(())
            };
            if let Err(error) = write(direct.as_ref()) {
                // 已开始发布的操作必须按原 pending 恢复，不能用兜底覆盖。
                if operation::has_pending(app.as_str()) {
                    return Err(error);
                }
                log::warn!("Codex 直连供应商不可用，撤回代理关键字段: {error}");
                write(None)?;
            }
        }
        AppType::Gemini => {
            let projection = direct
                .as_ref()
                .map(gemini_direct::projection)
                .transpose()
                .unwrap_or_else(|error| {
                    log::warn!("Gemini 直连配置不可用: {error}");
                    None
                })
                .unwrap_or_else(GeminiProjection::empty);
            gemini_direct::run(
                &state.db,
                op_name,
                Some(&projection),
                PendingTarget::mode(after),
            )?;
        }
        AppType::GrokBuild => {
            let projection = direct
                .as_ref()
                .map(grok_direct::projection)
                .transpose()
                .unwrap_or_else(|error| {
                    log::warn!("Grok 直连配置不可用: {error}");
                    None
                })
                .unwrap_or(GrokProjection { table: None });
            // 退出路由（不是关服务时的分离）回到直连的官方卡：和切换一样换好 Grok CLI 的登录
            // （路由期间可能改过直连卡或它绑的号）。登录换不了不能让客户端一直指着代理：只写
            // 配置，记日志（上游 77592e14）。
            let login = direct
                .as_ref()
                .filter(|_| op_name == op::EXIT)
                .and_then(|provider| {
                    grok_direct::prepare_login(&state.xai_oauth_state, provider).unwrap_or_else(
                        |error| {
                            log::warn!("退出路由时换 Grok CLI 登录失败，只写回配置: {error}");
                            None
                        },
                    )
                });
            grok_direct::run(
                &state.db,
                op_name,
                owner.as_ref(),
                Some(&projection),
                PendingTarget::mode(after),
                None,
                login.as_ref(),
            )?;
        }
        AppType::ClaudeDesktop => {
            // 直连那家写不进去（模型映射卡、托管账号、配置不全）也不能让 Desktop 一直指着路由：
            // 退回官方。
            let profile =
                claude_desktop_config::direct_target(direct.as_ref()).unwrap_or_else(|error| {
                    log::warn!("写回直连的 Claude Desktop 配置失败，改为官方: {error}");
                    None
                });
            let write = match &profile {
                Some(profile) => DesktopTarget::Profile(profile),
                None => DesktopTarget::Official,
            };
            claude_desktop_config::run(
                &state.db,
                op_name,
                Some(write),
                PendingTarget::mode(after),
            )?;
        }
        AppType::Agy => {
            // 官方卡（或写不出来的卡）投影为空：清掉网关，agy 回到自己的 Google 登录。路由期间
            // 改过直连官方卡绑的号时，这里不换登录，下次在直连下切换时再换。
            let target = direct
                .as_ref()
                .map(agy_direct::projection)
                .transpose()
                .unwrap_or_else(|error| {
                    log::warn!("Antigravity 直连配置不可用，改为官方登录: {error}");
                    None
                })
                .unwrap_or_default();
            let patch = agy_project::direct_patch(None, &target);
            agy_direct::run(
                &state.db,
                op_name,
                Some(&patch as &dyn crate::live::patch::LivePatch),
                PendingTarget::mode(after),
            )?;
        }
        _ => require_app(app)?,
    }
    Ok(())
}
/// 预选代理路由；处于直连时不启动服务，也不改客户端配置。
/// 拿这个应用的切换锁，并先补完上一次没写完的配置文件操作（补不完就什么都不做）。
pub(crate) async fn lock_settled(
    state: &AppState,
    app: &AppType,
) -> Result<tokio::sync::OwnedMutexGuard<()>, AppError> {
    let guard = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    settle_locked(state, app)?;
    Ok(guard)
}

/// [`lock_settled`] 的后半段：调用方已经持有这个应用的切换锁，只补完上一次没做完的写入。
/// Antigravity 的供应商操作锁（`agy_direct::lock_operations`）就是这把切换锁，持有它的路径
/// 用这个，不能再调 [`lock_settled`]（锁不可重入）。
pub(crate) fn settle_locked(state: &AppState, app: &AppType) -> Result<(), AppError> {
    operation::settle(&state.db, app.as_str()).map_err(|error| {
        AppError::localized(
            "mode.unsettled",
            format!(
                "{} 上一次写配置文件的操作没做完，现在也补不完：{error}。本次什么都没做，请排查后重试",
                app.as_str()
            ),
            format!(
                "The previous write to {}'s config files is unfinished and cannot be completed now: {error}. Nothing was done; fix the cause and retry",
                app.as_str()
            ),
        )
    })?;
    Ok(())
}

pub async fn set_route(
    state: &AppState,
    app: &AppType,
    id: &str,
) -> Result<RouteSwitchResult, AppError> {
    let _service = SERVICE_LOCK.lock().await;
    set_route_locked(state, app, id).await
}

/// 指定代理路由（聚合模式下是默认那家）。已经接上路由时当场生效；直连（或代理模式但没接上）
/// 只记下来，下次进入路由 / 聚合模式时用，客户端文件不动。
pub(crate) async fn set_route_locked(
    state: &AppState,
    app: &AppType,
    id: &str,
) -> Result<RouteSwitchResult, AppError> {
    require_app(app)?;
    let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    operation::settle(&state.db, app.as_str())?;
    let row = provider(state, app, id)?;
    switch_route_locked(state, app, &row).await
}

/// [`set_route_locked`] 的后半段：调用方已经持有这个应用的切换锁并补完了上一次的写入。
/// Antigravity 的供应商操作锁就是切换锁（`agy_direct::lock_operations`），持有它的切换路径
/// 用这个，不能再拿一次（锁不可重入）。
pub(crate) async fn switch_route_locked(
    state: &AppState,
    app: &AppType,
    row: &Provider,
) -> Result<RouteSwitchResult, AppError> {
    require_app(app)?;
    let id = row.id.as_str();
    reject_official(app, row)?;
    let mut mode = stored_mode(app)?;
    let previous = mode.proxy_route.clone();
    if mode.is_proxy() && mode.attached {
        let status = state
            .proxy_service
            .get_status()
            .await
            .map_err(AppError::Message)?;
        if !status.running {
            return Err(AppError::Message("路由服务未运行，请先恢复模式".into()));
        }
        let stack = stack_enabled(app);
        let rewritten = write_proxy(
            state,
            app,
            row,
            &origin(&status.address, status.port),
            op::ROUTE,
        )
        .await?;
        // 编辑路由那家之后也走这里重算契约：路由没换、文件也没动的不记。
        if rewritten || previous.as_deref() != Some(id) {
            log::info!(
                "[MODE] {} {}：{}模式路由 {} → {id}，客户端配置{}",
                app.as_str(),
                op::ROUTE,
                mode_label(true, stack),
                previous.as_deref().unwrap_or("（无）"),
                rewrite_label(rewritten)
            );
        }
        Ok(RouteSwitchResult {
            kind: if stack {
                RouteSwitchKind::Stack
            } else {
                RouteSwitchKind::Route
            },
            client_config_changed: rewritten,
        })
    } else {
        if previous.as_deref() == Some(id) {
            return Ok(RouteSwitchResult::remembered());
        }
        mode.mode.get_or_insert(Mode::Direct);
        mode.proxy_route = Some(id.to_string());
        operation::commit_target(
            &state.db,
            &DeviceStore::for_device(),
            app.as_str(),
            &PendingTarget::mode(mode),
        )?;
        log::info!(
            "[MODE] {} 直连模式下记下路由 {} → {id}，下次进入路由 / 聚合模式时用",
            app.as_str(),
            previous.as_deref().unwrap_or("（无）")
        );
        Ok(RouteSwitchResult::remembered())
    }
}
/// 启动成功后才发布客户端契约；发布失败且没有 pending 时恢复服务总开关。
pub async fn enter(state: &AppState, app: &AppType, route: Option<&str>) -> Result<(), AppError> {
    enter_mode(state, app, route, false).await
}
pub async fn enter_mode(
    state: &AppState,
    app: &AppType,
    route: Option<&str>,
    aggregation: bool,
) -> Result<(), AppError> {
    if aggregation && !app.spec().stack {
        return Err(AppError::Message("该应用不支持聚合".into()));
    }
    require_app(app)?;
    let _service = SERVICE_LOCK.lock().await;
    // 拿到锁再看：停用应用、关掉功能时都是先改名单再放锁（或先改开关再等锁），排在后面的
    // 进入请求不会把刚退回直连的应用又接上。
    crate::scope::require_enabled(app)?;
    if aggregation {
        crate::scope::Feature::Stack.require()?;
    } else {
        crate::scope::Feature::Routing.require()?;
    }
    let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    operation::settle(&state.db, app.as_str())?;
    let previous = stored_mode(app)?;
    let id = route
        .map(str::to_string)
        .or(previous.proxy_route.clone())
        .or(current::provider_for(
            &state.db,
            app,
            current::Purpose::Direct,
        )?)
        .ok_or_else(|| AppError::Message("请先选择供应商".into()))?;
    let row = provider(state, app, &id)?;
    reject_official(app, &row)?;
    let mut stack_state = state::stack(&DeviceStore::for_device(), app.as_str())?;
    // 只给日志用
    let was_stack = stack_state.enabled;
    stack_state.enabled = aggregation;
    let running = state.proxy_service.is_running().await;
    let global = state.db.get_global_proxy_config().await?;
    let started = state.proxy_service.start().await;
    let result = match started {
        Ok(info) => {
            write_proxy_with_stack(
                state,
                app,
                &row,
                &origin(&info.address, info.port),
                op::ENTER,
                Some(stack_state),
            )
            .await
        }
        Err(error) => Err(AppError::Message(error)),
    };
    if result.is_err() && !operation::has_pending(app.as_str()) && !running {
        if state.proxy_service.is_running().await {
            state
                .proxy_service
                .stop()
                .await
                .map_err(AppError::Message)?;
        }
        state.db.update_global_proxy_config(global).await?;
    }
    match &result {
        Ok(rewritten) => {
            log::info!(
                "[MODE] {} {}：{} → {}，路由 {id}，客户端配置{}",
                app.as_str(),
                op::ENTER,
                mode_label(previous.is_proxy() && previous.attached, was_stack),
                mode_label(true, aggregation),
                rewrite_label(*rewritten)
            );
            state.mode_startup_errors.write().await.remove(app.as_str());
            spawn_loopback_check(state, app);
        }
        Err(error) => log::error!(
            "[MODE] {} 进入{}模式失败（路由目标 {id}）: {}",
            app.as_str(),
            mode_label(true, aggregation),
            crate::error_for_log(&error.to_string())
        ),
    }
    result.map(|_| ())
}
/// Codex、Grok Build 跟随系统代理发请求，发往本地路由的请求可能被系统代理接走、客户端只看到
/// 空正文 502（见 [`crate::proxy::loopback_probe`]）。手动进入路由后在后台自检一次，不拦进入：
/// 日志里留一笔，并提示界面。Web 的客户端跑在服务端这台机器上，自检代表的就是它们的处境；
/// 服务启动时接上的路由不走这里（界面多半还没连上）。
fn spawn_loopback_check(state: &AppState, app: &AppType) {
    if !matches!(app, AppType::Codex | AppType::GrokBuild) {
        return;
    }
    let service = state.proxy_service.clone();
    let app = app.clone();
    tokio::spawn(async move {
        let Ok((origin, _)) = service.build_proxy_urls().await else {
            return;
        };
        // 客户端地址改成别的机器时，CC Switch 这边走一遍代表不了客户端。
        if !crate::proxy::http_client::is_loopback_url(&origin) {
            return;
        }
        let Some(reason) = crate::proxy::loopback_probe::hijack_reason(&origin).await else {
            return;
        };
        log::warn!(
            "[MODE] {} 的本地路由 {origin} 按系统代理访问回不到 CC Switch（{reason}），\
             客户端的请求可能被系统代理接走",
            app.as_str()
        );
        crate::events::emit(
            "proxy-loopback-hijacked",
            serde_json::json!({ "appType": app.as_str(), "origin": origin }),
        );
    });
}

pub async fn exit(state: &AppState, app: &AppType) -> Result<(), AppError> {
    require_app(app)?;
    let _service = SERVICE_LOCK.lock().await;
    let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    operation::settle(&state.db, app.as_str())?;
    exit_locked(state, app).await
}

/// 停用一个应用：在路由 / 聚合里的先退回直连，再从启用名单里去掉。退不出来就报错、名单不变。
/// 两步在同一次锁里做，中间插不进「又进入路由」。返回 `(名单有没有变, 有没有退出路由)`。
pub(crate) async fn stop_managing(
    state: &AppState,
    app: &AppType,
) -> Result<(bool, bool), AppError> {
    let _service = SERVICE_LOCK.lock().await;
    let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    // 先确认停得掉（侧栏至少留一个应用），再动客户端文件。
    if crate::settings::get_settings()
        .managed_apps_after(app, false)?
        .is_none()
    {
        return Ok((false, false));
    }
    let mut exited = false;
    if app.spec().route_mode {
        operation::settle(&state.db, app.as_str())?;
        let mode = stored_mode(app)?;
        if mode.is_proxy() || mode.attached {
            exit_locked(state, app).await?;
            exited = true;
        }
    }
    Ok((crate::settings::set_app_managed(app, false)?, exited))
}

/// 关掉「路由」或「聚合」功能：正在用的应用先退回直连。返回开关有没有变。
///
/// 先改开关再退出：退出途中别处进不了这两种模式，中途崩了下次启动也会接着退（见
/// [`startup_app`]）。有应用退不出来就把开关改回去，不留下「功能关着、应用还在路由」；没退
/// 出来的应用还指着路由服务，[`exit_locked`] 见还有应用接着就不会停它。
pub async fn turn_off_feature(
    state: &AppState,
    feature: crate::scope::Feature,
) -> Result<bool, AppError> {
    use crate::scope::Feature;

    if !crate::settings::set_feature_enabled(feature, false)? {
        return Ok(false);
    }
    let left = match feature {
        Feature::Routing | Feature::Stack => {
            leave_routing(state, matches!(feature, Feature::Stack)).await
        }
        _ => Ok(()),
    };
    if let Err(error) = left {
        crate::settings::set_feature_enabled(feature, true)?;
        return Err(error);
    }
    Ok(true)
}

/// 在路由里的应用退回直连，已经是直连的不碰文件。`stack_only`：只退聚合的，单纯路由的不动；
/// 否则全部退出，并停掉路由服务。一个退不出来不影响其余的，最后一起报。
async fn leave_routing(state: &AppState, stack_only: bool) -> Result<(), AppError> {
    let _service = SERVICE_LOCK.lock().await;
    let mut errors = Vec::new();
    for app in route_mode_apps() {
        let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
        let result = async {
            operation::settle(&state.db, app.as_str())?;
            let mode = stored_mode(&app)?;
            if !mode.is_proxy() && !mode.attached {
                return Ok(());
            }
            if stack_only && !state::stack(&DeviceStore::for_device(), app.as_str())?.enabled {
                return Ok(());
            }
            exit_locked(state, &app).await
        }
        .await;
        if let Err(error) = result {
            errors.push(format!("{}: {error}", app.as_str()));
        }
    }
    if !errors.is_empty() {
        return Err(AppError::Message(errors.join("; ")));
    }
    if !stack_only && state.proxy_service.is_running().await {
        state
            .proxy_service
            .stop()
            .await
            .map_err(AppError::Message)?;
    }
    Ok(())
}

/// [`exit`] 的后半段：调用方拿着模式服务锁和这个应用的切换锁，并补完了上一次的写入。
async fn exit_locked(state: &AppState, app: &AppType) -> Result<(), AppError> {
    let before = stored_mode(app)?;
    if !before.is_proxy() && !before.attached {
        log::debug!("[MODE] {} 已经是直连，不用退出", app.as_str());
    }
    let was_stack = stack_enabled(app);
    if let Err(error) = write_direct(state, app, false) {
        log::error!(
            "[MODE] {} {} 失败: {}",
            app.as_str(),
            op::EXIT,
            crate::error_for_log(&error.to_string())
        );
        return Err(error);
    }
    if before.is_proxy() || before.attached {
        log::info!(
            "[MODE] {} {}：{} → 直连，客户端配置写回直连供应商 {}",
            app.as_str(),
            op::EXIT,
            mode_label(before.is_proxy(), was_stack),
            current::provider_for(&state.db, app, current::Purpose::Direct)
                .ok()
                .flatten()
                .as_deref()
                .unwrap_or("（无）")
        );
    }
    state.mode_startup_errors.write().await.remove(app.as_str());
    // 没有应用接着路由（含 Claude Desktop 的路由模式）时停掉服务。
    let mut attached = false;
    for app in route_mode_apps() {
        attached |= stored_mode(&app)?.attached;
    }
    if !attached && state.proxy_service.is_running().await {
        state
            .proxy_service
            .stop()
            .await
            .map_err(AppError::Message)?;
    }
    Ok(())
}

/// 代理路由指着的官方账号卡要删了（上游 e34b91cf）：换成本机登录卡 `native`。它不能走路由时
/// 退出代理，并清掉记下的路由。调用方拿着模式服务锁和这个应用的切换锁，并补完了上一次的写入。
pub(crate) async fn replace_removed_account_route_locked(
    state: &AppState,
    app: &AppType,
    native: &Provider,
) -> Result<(), AppError> {
    let routable =
        crate::services::provider::official_provider_supports_proxy_takeover(app, native);
    let mut mode = stored_mode(app)?;
    if mode.is_proxy() {
        if routable {
            return switch_route_locked(state, app, native).await.map(|_| ());
        }
        exit_locked(state, app).await?;
        mode = stored_mode(app)?;
    }
    mode.proxy_route = routable.then(|| native.id.clone());
    operation::commit_target(
        &state.db,
        &DeviceStore::for_device(),
        app.as_str(),
        &PendingTarget::mode(mode),
    )
}

/// 关掉某个功能的兼容开关：任何一家要关，契约就关（值取第一个要关的那家的）。上游不支持的
/// 功能开着会让那家每个请求都报错，关掉对别家只是少一个功能。
const CLAUDE_STACK_ANY_MEMBER_SWITCHES: &[&str] = &[
    "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS",
    "CLAUDE_CODE_DISABLE_ARTIFACT",
    "CLAUDE_CODE_AUTO_MODE_SERVER",
    // Claude Code 2.1.304 起默认开，不写等于开：要关的那家写的 "false" 必须传出去。
    "ENABLE_TOOL_SEARCH",
];

/// 上面这些里写成「关」才是关掉功能的；其余是 `DISABLE_*`，写成「开」才是关掉。
const CLAUDE_STACK_OFF_WHEN_FALSE: &[&str] =
    &["CLAUDE_CODE_AUTO_MODE_SERVER", "ENABLE_TOOL_SEARCH"];

/// 打开某个功能的兼容开关（经网关时默认关）：每一家都开了才开，有一家没开就去掉。
const CLAUDE_STACK_ALL_MEMBER_SWITCHES: &[&str] = &[
    "CLAUDE_CODE_ALWAYS_ENABLE_EFFORT",
    "CLAUDE_CODE_ENABLE_FINE_GRAINED_TOOL_STREAMING",
];

/// 环境变量当开关读：`1` / `true` / `yes` / `on` 为开，`0` / `false` / `no` / `off` / 空为关。
fn env_switch_on(value: &serde_json::Value) -> Option<bool> {
    match value {
        serde_json::Value::Bool(on) => Some(*on),
        serde_json::Value::Number(number) => number.as_f64().map(|n| n != 0.0),
        serde_json::Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// 这一家要的是关掉功能的那一边（见 [`CLAUDE_STACK_OFF_WHEN_FALSE`]）。
fn asks_to_turn_off(key: &str, value: &serde_json::Value) -> bool {
    let on = env_switch_on(value);
    if CLAUDE_STACK_OFF_WHEN_FALSE.contains(&key) {
        on == Some(false)
    } else {
        on == Some(true)
    }
}

/// Stack 模式下其余成员的兼容开关。Claude Code 只有一份 `settings.json`，这些开关在客户端发
/// 请求时生效、代理补不上，只写默认那家的话，选中别家的模型就带着那家不支持的功能出去。按
/// 开关的性质合并（[`CLAUDE_STACK_ANY_MEMBER_SWITCHES`]、[`CLAUDE_STACK_ALL_MEMBER_SWITCHES`]）；
/// `CLAUDE_CODE_EXTRA_BODY`、关思考这类和窗口类的仍只跟默认那家（窗口由 Stack 模型决定）。
fn with_member_switches(
    exclusive: &mut serde_json::Map<String, serde_json::Value>,
    others: &[serde_json::Map<String, serde_json::Value>],
) {
    if others.is_empty() {
        return;
    }
    for key in CLAUDE_STACK_ANY_MEMBER_SWITCHES {
        if exclusive
            .get(*key)
            .is_some_and(|value| asks_to_turn_off(key, value))
        {
            continue;
        }
        if let Some(value) = others
            .iter()
            .filter_map(|member| member.get(*key))
            .find(|value| asks_to_turn_off(key, value))
        {
            exclusive.insert(key.to_string(), value.clone());
        }
    }
    for key in CLAUDE_STACK_ALL_MEMBER_SWITCHES {
        let everyone_on = others
            .iter()
            .all(|member| member.get(*key).and_then(env_switch_on).unwrap_or(false));
        if !everyone_on {
            exclusive.shift_remove(*key);
        }
    }
}

#[cfg(test)]
#[path = "controller_tests.rs"]
pub(crate) mod tests;

/// 缓存里的官方列表比客户端文件新：代理模式重投影当前接入的路由，直连只重写模型目录。
/// 失败时标记放回去，下一个检查点再试。
pub async fn resync_codex_if_behind(state: &AppState) {
    use crate::services::provider::codex_official_models as models;
    // Codex 停用着：标记留着，重新启用后再补写
    if !crate::scope::app_enabled(&AppType::Codex) || !models::take_client_behind() {
        return;
    }
    let result = async {
        let _service = SERVICE_LOCK.lock().await;
        let _app = state.proxy_service.lock_switch_for_app("codex").await;
        operation::settle(&state.db, "codex")?;
        let mode = stored_mode(&AppType::Codex)?;
        if !mode.is_proxy() {
            // 旧版接管还没转成新模式时，盘上的目录归代理那份配置，不按直连那家写。
            let (owned, _) =
                crate::services::provider::proxy_owns_live_config(state, &AppType::Codex);
            if !owned {
                if let Some(row) = current::direct_provider(&state.db, &AppType::Codex)? {
                    codex_direct::refresh_catalog(&state.db, &row)?;
                }
            }
            return Ok::<_, AppError>(());
        }
        if !mode.attached {
            return Ok(());
        }
        let Some(id) = mode.proxy_route else {
            return Ok(());
        };
        let row = provider(state, &AppType::Codex, &id)?;
        let status = state
            .proxy_service
            .get_status()
            .await
            .map_err(AppError::Message)?;
        if !status.running {
            return Err(AppError::Message("路由服务未运行".into()));
        }
        write_proxy(
            state,
            &AppType::Codex,
            &row,
            &origin(&status.address, status.port),
            op::APPLY,
        )
        .await
        .map(|_| ())
    }
    .await;
    if let Err(error) = result {
        models::mark_client_behind();
        log::warn!("Codex 官方模型更新后重写失败，下次重试: {error}");
    }
}

pub async fn check_codex_official_models(state: &AppState) {
    use crate::services::provider::codex_official_models as models;
    let snapshot = state.clone();
    let result = codex_direct::off_runtime(move || -> Result<(), AppError> {
        let mode = stored_mode(&AppType::Codex)?;
        if !mode.is_proxy() || !mode.attached {
            return Ok(());
        }
        let Some(id) = mode.proxy_route.as_deref() else {
            return Ok(());
        };
        let row = provider(&snapshot, &AppType::Codex, id)?;
        let stack = state::stack(&DeviceStore::for_device(), "codex")?;
        let members =
            super::stack::published_members(&snapshot.db, &AppType::Codex, &stack, Some(id))?;
        if !codex_direct::needs_official_rows(&row, &members) {
            return Ok(());
        }
        let owner = codex_owner(&mode, Some(&row));
        let target = codex_direct::Target::Proxy {
            route: &row,
            base_url: "",
            stack: &members,
        };
        let prepared = codex_direct::prepare(&snapshot, &owner, &target)?;
        if let Ok(login) =
            codex_direct::predicted_official_login(&snapshot.db, &owner, &target, &prepared)?
        {
            match models::needs_refresh(&login) {
                Some(version) => {
                    models::refresh(&login, &version).map_err(AppError::Message)?;
                }
                // 条目还新：上次写目录时回落了的话按它重写，不必等过了新鲜期。
                None => models::catch_up_after_fallback(&login),
            }
        }
        Ok(())
    })
    .await;
    if let Err(error) = result.and_then(|r| r) {
        log::debug!("检查 Codex 官方模型列表失败: {error}");
    }
    resync_codex_if_behind(state).await;
}

/// Claude Desktop 的卡要能做路由、映射表要完整，才发布得出模型（做默认时写入也会失败）。
/// 没存映射表、靠默认档位进路由的原生卡不算。
fn check_desktop_member(row: &Provider) -> Result<(), AppError> {
    claude_desktop_config::validate_proxy_provider(row)?;
    claude_desktop_config::configured_proxy_model_routes(row)?;
    Ok(())
}

/// Antigravity 的聚合成员：只能直连的卡（没 Key、自定义 CA）不收；协议要和默认那家相同（一个
/// 网关只讲一种协议，代理不转格式）。`route` 是默认那家的 id。
fn check_agy_member(
    row: &Provider,
    route: Option<&str>,
    read: impl Fn(&str) -> Option<Provider>,
) -> Result<(), AppError> {
    if !agy_direct::can_route(row) {
        return Err(AppError::Message(format!(
            "「{}」只能直连（没有 API Key 或用了自定义 CA 证书），不能加入聚合 (\"{}\" can only connect directly — it has no API key or uses a custom CA certificate — and cannot join the aggregation)",
            row.name, row.name
        )));
    }
    if let Some(route) = route.filter(|route| *route != row.id).and_then(read) {
        if !crate::proxy::provider_router::same_wire_protocol(&AppType::Agy, &route, row) {
            return Err(AppError::Message(format!(
                "「{}」的协议和默认供应商「{}」不同，不能加入聚合 (\"{}\" speaks a different protocol from the default provider \"{}\" and cannot join the aggregation)",
                row.name, route.name, row.name, route.name
            )));
        }
    }
    Ok(())
}

fn add_default(app: &AppType, roster: &mut StackState, row: &Provider) {
    if !app.spec().stack
        || (matches!(app, AppType::Codex) && codex_direct::is_official(row))
        || (matches!(app, AppType::ClaudeDesktop)
            && (row.has_official_category() || check_desktop_member(row).is_err()))
        || (matches!(app, AppType::Agy) && !agy_direct::can_route(row))
    {
        return;
    }
    stack::allocate_key(roster, row);
    if !roster.members.contains(&row.id) {
        roster.members.push(row.id.clone());
    }
}

/// 成员变化与客户端目录一起提交，旧 key 永久保留，不会转给另一家。
pub async fn set_stack_member(
    state: &AppState,
    app: &AppType,
    id: &str,
    present: bool,
) -> Result<(), AppError> {
    if !app.spec().stack {
        return Err(AppError::Message("该应用不支持聚合".into()));
    }
    let _service = SERVICE_LOCK.lock().await;
    let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    operation::settle(&state.db, app.as_str())?;
    set_stack_member_locked(state, app, id, present).await
}

/// [`set_stack_member`] 的后半段：调用方拿着模式服务锁和这个应用的切换锁，并补完了上一次的写入。
pub(crate) async fn set_stack_member_locked(
    state: &AppState,
    app: &AppType,
    id: &str,
    present: bool,
) -> Result<(), AppError> {
    let mode = stored_mode(app)?;
    let mut roster = state::stack(&DeviceStore::for_device(), app.as_str())?;
    if present {
        let row = provider(state, app, id)?;
        if row.has_official_category()
            || (matches!(app, AppType::Codex) && codex_direct::is_official(&row))
            || (matches!(app, AppType::Agy) && agy_direct::is_official(&row))
        {
            return Err(AppError::Message(
                "官方账号可作为默认路由，不能作为聚合成员".into(),
            ));
        }
        match app {
            AppType::Codex => codex_direct::check_stack_member(&row)?,
            AppType::ClaudeDesktop => check_desktop_member(&row)?,
            AppType::Agy => check_agy_member(&row, mode.proxy_route.as_deref(), |id| {
                provider(state, app, id).ok()
            })?,
            _ => {}
        }
        add_default(app, &mut roster, &row);
    } else {
        if mode.is_proxy() && roster.enabled && mode.proxy_route.as_deref() == Some(id) {
            return Err(AppError::Message("请先更换默认供应商，再移除此成员".into()));
        }
        roster.members.retain(|member| member != id);
    }
    publish_stack(state, app, &mode, roster).await
}

/// 保存 Claude 聚合模式的四档绑定；锁内校验候选并与客户端契约一起落定。
pub async fn set_stack_role_bindings(
    state: &AppState,
    app: &AppType,
    bindings: StackRoleBindings,
) -> Result<(), AppError> {
    if !matches!(app, AppType::Claude) {
        return Err(AppError::Message(
            "只有 Claude Code 聚合模式支持档位绑定".into(),
        ));
    }
    let _service = SERVICE_LOCK.lock().await;
    let _app = lock_settled(state, app).await?;
    let mode = stored_mode(app)?;
    let mut roster = state::stack(&DeviceStore::for_device(), app.as_str())?;
    if bindings == roster.role_bindings {
        return Ok(());
    }
    let route = mode.proxy_route.as_deref().filter(|_| mode.is_proxy());
    let members = stack::members(&state.db, app, &roster, route)?;
    for role in stack::CLAUDE_ROLES {
        // 已经失效的旧绑定原样留着不算错：用户可能只改了别的档位。
        if let Some(target) = stack::role_target(&bindings, role) {
            if stack::role_target(&roster.role_bindings, role) != Some(target)
                && stack::claude_role_candidate(&members, target).is_none()
            {
                return Err(AppError::Message(format!(
                    "{role} 档绑定的模型未在当前聚合名单中发布"
                )));
            }
        }
    }
    roster.role_bindings = bindings;
    publish_stack(state, app, &mode, roster).await
}

/// 名单或档位绑定变了：聚合模式且已接入时与客户端契约一起写，否则只记下状态。
async fn publish_stack(
    state: &AppState,
    app: &AppType,
    mode: &ModeState,
    roster: StackState,
) -> Result<(), AppError> {
    if mode.is_proxy() && mode.attached && roster.enabled {
        let id = mode
            .proxy_route
            .as_deref()
            .ok_or_else(|| AppError::Message("尚未设置默认供应商".into()))?;
        let row = provider(state, app, id)?;
        let status = state
            .proxy_service
            .get_status()
            .await
            .map_err(AppError::Message)?;
        if !status.running {
            return Err(AppError::Message("路由服务未运行".into()));
        }
        write_proxy_with_stack(
            state,
            app,
            &row,
            &origin(&status.address, status.port),
            op::STACK,
            Some(roster),
        )
        .await
        .map(|_| ())
    } else {
        operation::commit_target(
            &state.db,
            &DeviceStore::for_device(),
            app.as_str(),
            &PendingTarget {
                stack: Some(roster),
                ..PendingTarget::default()
            },
        )
    }
}

/// 给 Web 的聚合名单与客户端目录提示；供应商展示按名称 A–Z。
///
/// Codex 还带上客户端是否可能缓存旧登录或模型列表（要读进程表，放到阻塞线程池里）。账号与
/// 目录检测都不分模式：切换账号、直连↔路由切换也会让已启动的客户端拿着旧登录或旧目录，同样
/// 要重启。路由那家自己管理目录时，重启也看不到 CC Switch 的目录，已经有 `notice` 说明，不再
/// 查目录。没有目录时（直连、路由那家没配目录）照样查：之前在 CC Switch 的目录时启动的客户端
/// 还拿着它。
pub async fn stack_view(state: &AppState, app: &AppType) -> Result<stack::StackView, AppError> {
    let mode = stored_mode(app)?;
    let roster = state::stack(&DeviceStore::for_device(), app.as_str())?;
    let route = mode.proxy_route.as_deref().filter(|_| mode.is_proxy());
    let members = stack::members(&state.db, app, &roster, route)?;
    let mut view = stack::StackView {
        active: mode.is_proxy() && roster.enabled,
        members: stack::member_views(app, &members),
        ..stack::StackView::default()
    };
    if matches!(app, AppType::Claude) {
        view.role_bindings = Some(stack::claude_current_bindings(
            &members,
            &roster.role_bindings,
        ));
        view.role_defaults = stack::claude_tier_defaults(&members)
            .into_iter()
            .map(|(role, model)| (role, model.name))
            .collect();
        view.role_candidates = members
            .iter()
            .flat_map(|member| {
                stack::claude_models(&member.key, &member.provider)
                    .into_iter()
                    .map(|model| stack::StackRoleCandidate {
                        provider_id: member.provider.id.clone(),
                        provider_name: member.provider.name.clone(),
                        model_id: model.id,
                        name: model.name,
                        display_name: model.display_name,
                    })
            })
            .collect();
        view.role_invalid = stack::claude_role_models(&members, &roster.role_bindings).1;
    }
    if matches!(app, AppType::Codex) {
        if let Some((notice, reasons)) = codex_stack_notice(state, &mode, &roster)? {
            view.notice = Some(notice);
            view.notice_reasons = reasons;
        }
        // 名单里每一家都列上（含路由那家）：切换到聚合的确认框里还能换默认那家，由前端按默认
        // 那家去掉它的 `ccs-*` 模型；官方默认供应商的原生模型保留。
        view.subagent_models = codex_direct::stack_subagent_choices(&members);
        if roster.enabled {
            if let Some(route) = route {
                if let Some(provider) = state.db.get_provider_by_id(route, app)? {
                    view.subagent_models
                        .extend(codex_direct::published_official_subagent_choices(&provider));
                }
            }
        }
        let check_catalog = view.notice != Some("routeOwnsCatalog");
        (view.stale_clients, view.stale_revision) = codex_direct::off_runtime(move || {
            use crate::services::provider::codex_client_catalog;
            let store = DeviceStore::for_device();
            let stale = codex_client_catalog::stale_clients(&store, check_catalog);
            // `stale_clients` 先记下这一代，revision 再读它的开始时间。
            let revision = stale.map(|_| codex_client_catalog::revision(&store));
            (stale, revision)
        })
        .await?;
    }
    Ok(view)
}

/// Codex 在 Stack 模式下有要发布的 Stack 模型，客户端却看不到或看不全：路由那家自己管理模型
/// 目录文件（Stack 模型不发布）；或者官方做默认、最近一次写目录时没拿到官方列表，或者拿到的
/// 列表里没有能选的模型（本机 Codex 太旧）。带上没取到列表的原因码（见
/// [`stack::StackView::notice_reasons`]）。
fn codex_stack_notice(
    state: &AppState,
    mode: &ModeState,
    roster: &StackState,
) -> Result<Option<(&'static str, Vec<&'static str>)>, AppError> {
    use crate::services::provider::codex_official_models::{self as models, NativeSource};
    if !mode.is_proxy() || !mode.attached {
        return Ok(None);
    }
    let Some(route) = mode
        .proxy_route
        .as_deref()
        .map(|id| state.db.get_provider_by_id(id, &AppType::Codex))
        .transpose()?
        .flatten()
    else {
        return Ok(None);
    };
    let published = stack::published_members(&state.db, &AppType::Codex, roster, Some(&route.id))?;
    if published.is_empty() {
        return Ok(None);
    }
    if codex_direct::route_owns_catalog(&route) {
        return Ok(Some(("routeOwnsCatalog", Vec::new())));
    }
    if !codex_direct::is_official(&route) {
        return Ok(None);
    }
    Ok(match models::last_source() {
        None | Some(NativeSource::Fetched) => None,
        source @ Some(NativeSource::Bundled(_)) => {
            Some(("officialModelsBundled", official_models_reasons(source)))
        }
        source @ Some(NativeSource::Unavailable { .. }) => {
            Some(("officialModelsUnavailable", official_models_reasons(source)))
        }
        Some(NativeSource::Outdated) => Some(("officialModelsOutdated", Vec::new())),
    })
}

/// Codex Stack 模式下聚合的模型被路由那家自己的模型目录挡住（`routeOwnsCatalog`，用户在提示
/// 上点了才调）：去掉它行里指向别的文件的 `model_catalog_json`，按当前路由重写，改用 CC Switch
/// 生成的目录。返回之后还剩的提示。
///
/// 先改行再写客户端：写失败时下一次重写按新的行投影，指针照样清掉。
pub async fn adopt_codex_stack_catalog(state: &AppState) -> Result<Option<&'static str>, AppError> {
    let app = AppType::Codex;
    let _service = SERVICE_LOCK.lock().await;
    let _app = lock_settled(state, &app).await?;
    let mode = stored_mode(&app)?;
    if !mode.is_proxy() || !mode.attached {
        return Ok(None);
    }
    let Some(id) = mode.proxy_route.clone() else {
        return Ok(None);
    };
    let mut route = provider(state, &app, &id)?;
    if let Some(settings) = codex_direct::settings_without_row_catalog(&route) {
        state
            .db
            .update_provider_settings_config(&app, &route.id, &settings)?;
        route.settings_config = settings;
    }
    let status = state
        .proxy_service
        .get_status()
        .await
        .map_err(AppError::Message)?;
    if !status.running {
        return Err(AppError::Message("路由服务未运行，请先恢复模式".into()));
    }
    write_proxy(
        state,
        &app,
        &route,
        &origin(&status.address, status.port),
        op::CATALOG,
    )
    .await?;
    let roster = state::stack(&DeviceStore::for_device(), app.as_str())?;
    Ok(codex_stack_notice(state, &stored_mode(&app)?, &roster)?.map(|(notice, _)| notice))
}

/// 聚合设置（经典子 agent 工具、子 agent 模型和推理强度、自动审批模型）变了：Codex 在 Stack
/// 模式下按新的合并目录和 `[agents]` 重写客户端（契约没变就什么都不做）。不在 Stack 模式时
/// 这些设置不起作用，等进 Stack 时自然按设置写。
pub async fn resync_codex_stack_catalog(state: &AppState) -> Result<(), AppError> {
    let app = AppType::Codex;
    let _service = SERVICE_LOCK.lock().await;
    let _app = lock_settled(state, &app).await?;
    if !state::stack(&DeviceStore::for_device(), app.as_str())?.enabled {
        return Ok(());
    }
    reapply_after_save_locked(state, &app, None)
        .await
        .map(|_| ())
}

/// 「暂停使用官方登录」变了：路由 / 聚合模式下按新契约重写 Codex（契约没变就什么都不做）。
/// 直连或没接上代理时这个开关不起作用，等进代理时自然按设置写。
pub async fn resync_codex_proxy(state: &AppState) -> Result<(), AppError> {
    let app = AppType::Codex;
    let _service = SERVICE_LOCK.lock().await;
    let _app = lock_settled(state, &app).await?;
    reapply_after_save_locked(state, &app, None)
        .await
        .map(|_| ())
}

/// 没取到官方模型列表的原因码（见 [`stack::StackView::notice_reasons`]）：先是官方列表的，
/// 两个来源都没取到时再跟自带列表的。
fn official_models_reasons(
    source: Option<crate::services::provider::codex_official_models::NativeSource>,
) -> Vec<&'static str> {
    use crate::services::provider::codex_official_models::NativeSource;
    match source {
        Some(NativeSource::Bundled(official)) => vec![official.code()],
        Some(NativeSource::Unavailable { official, bundled }) => {
            vec![official.code(), bundled.code()]
        }
        Some(NativeSource::Fetched) | Some(NativeSource::Outdated) | None => Vec::new(),
    }
}

const CLAUDE_MAX_CONTEXT_ENV: &str = "CLAUDE_CODE_MAX_CONTEXT_TOKENS";

/// `/model` 选择器的配置（顶层关键字段）。`replaceBuiltInOptions` 让选择器只剩 Default 和
/// 这里列的行：内置的 Opus / Sonnet / Haiku 行可能与聚合模型重复，也会吞掉模型自身的行。
/// 四档别名仍然要写，Default 和 `--model opus` 等调用靠它们。
const CLAUDE_MODEL_PICKER: &str = "modelPicker";

/// 发布了 Stack 模型时：`/model` 换成 Stack 模型列表；`CLAUDE_CODE_MAX_CONTEXT_TOKENS` 改由
/// Stack 模型决定，取非 1M 模型里最小的窗口（等于默认 200K 时不写）。四档别名也写成 Stack id，
/// 同样受 MAX 约束（档位的模型可以不在发布的列表里，一起算）；1M 的 Stack 模型不受 MAX 影响。
/// 没有发布 Stack 模型时契约和原来逐字节一致。
/// 旧契约写过的 `CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY` 是独有字段，下次重写时按记录删。
fn with_stack_models(
    projection: &mut ClaudeProjection,
    stack: &[stack::StackModel],
    stack_roles: &BTreeMap<&'static str, stack::StackModel>,
) {
    if stack.is_empty() {
        return;
    }
    let options: Vec<serde_json::Value> = stack
        .iter()
        .map(|model| {
            serde_json::json!({
                "model": model.id,
                "label": model.display_name,
                "description": model.description,
            })
        })
        .collect();
    projection.top.insert(
        CLAUDE_MODEL_PICKER.to_string(),
        serde_json::json!({ "replaceBuiltInOptions": true, "options": options }),
    );
    projection.exclusive.shift_remove(CLAUDE_MAX_CONTEXT_ENV);
    let smallest = stack
        .iter()
        .chain(stack_roles.values())
        .filter(|model| !model.one_m)
        .map(|model| model.window)
        .min();
    if let Some(window) = smallest.filter(|window| *window != stack::CLAUDE_DEFAULT_WINDOW) {
        projection.exclusive.insert(
            CLAUDE_MAX_CONTEXT_ENV.to_string(),
            serde_json::Value::String(window.to_string()),
        );
    }
}

/// Web 服务正常退出时撤回客户端代理地址，保留代理/聚合模式供下次启动接回。
/// 任一应用撤回失败时保持服务运行，避免留下指向已停止端口的配置。
pub async fn detach_all(state: &AppState) -> Result<(), AppError> {
    let _service = SERVICE_LOCK.lock().await;
    exit_all_locked(state, true).await
}

/// 手动关闭路由：成功撤回所有客户端后才停止服务，模式持久化为直连。
pub async fn exit_all(state: &AppState) -> Result<(), AppError> {
    let _service = SERVICE_LOCK.lock().await;
    exit_all_locked(state, false).await
}

async fn exit_all_locked(state: &AppState, detach: bool) -> Result<(), AppError> {
    let mut errors = Vec::new();
    // Claude Desktop 不分离：它只在启动时读配置，运行中的 Desktop 改了文件也照样连着路由；
    // 分离反而会在 CC Switch 关着时把 Desktop 换成直连那家（映射卡写不进去时是官方登录），
    // 下次打开 CC Switch 又换回来，每次都要重启 Desktop。
    for app in route_mode_apps().filter(|app| !detach || *app != AppType::ClaudeDesktop) {
        let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
        let result = operation::settle(&state.db, app.as_str()).and_then(|_| {
            if stored_mode(&app)?.attached || !detach {
                write_direct(state, &app, detach)
            } else {
                Ok(())
            }
        });
        if let Err(error) = result {
            errors.push(format!("{}: {error}", app.as_str()));
        }
    }
    if !errors.is_empty() {
        return Err(AppError::Message(errors.join("; ")));
    }
    if state.proxy_service.is_running().await {
        state
            .proxy_service
            .stop()
            .await
            .map_err(AppError::Message)?;
    }
    Ok(())
}

/// 模式启动恢复：旧备份只归档，永不以陈旧快照覆盖客户端全局设置。
/// 返回逐应用失败信息供 Web 展示；一个失败不会阻止其它应用恢复。
pub async fn startup(state: &AppState) -> Vec<(String, String)> {
    let mut failures = Vec::new();
    for app in route_mode_apps() {
        let result = startup_app(state, &app).await;
        if let Err(error) = result {
            log::error!("恢复 {} 模式失败: {error}", app.as_str());
            failures.push((app.as_str().to_string(), error.to_string()));
        }
    }
    crate::services::provider::codex_client_catalog::observe(&DeviceStore::for_device());
    *state.mode_startup_errors.write().await = failures.iter().cloned().collect();
    failures
}

async fn startup_app(state: &AppState, app: &AppType) -> Result<(), AppError> {
    operation::settle(&state.db, app.as_str())?;
    let store = DeviceStore::for_device();
    let backup = state.db.get_live_backup(app).await?;
    let mut mode = stored_mode(app)?;
    let placeholder = !mode.attached
        && crate::services::provider::ProviderService::read_live_settings(app.clone()).is_ok_and(
            |live| {
                crate::services::proxy::ProxyService::live_has_proxy_placeholder_for_app(
                    &state.db, app, &live,
                )
            },
        );
    let legacy_enabled = if *app == AppType::ClaudeDesktop {
        // 旧版按卡片决定 Desktop 走不走路由：直连指针是模型映射卡就是在用路由。只在第一次
        // （模式还没有值）时看。
        let card = mode
            .mode
            .is_none()
            .then(|| claude_desktop_config::legacy_mapping_card(&state.db))
            .flatten();
        if let Some(card) = &card {
            adopt_legacy_desktop_card(state, &mut mode, card)?;
        }
        card.is_some()
    } else {
        state.db.get_proxy_flags_sync(&app).0
    };
    let want_proxy = if backup.is_some() || placeholder {
        legacy_enabled
    } else {
        mode.mode.map_or(legacy_enabled, |mode| mode == Mode::Proxy)
    };
    // 功能关着就退回直连：关到一半退出了，或者 settings.json 是从别处拿来的
    let want_proxy = want_proxy
        && crate::scope::Feature::Routing.enabled()
        && (crate::scope::Feature::Stack.enabled()
            || !app.spec().stack
            || !state::stack(&store, app.as_str()).is_ok_and(|stack| stack.enabled));
    if placeholder {
        mode.attached = true;
        operation::commit_target(
            &state.db,
            &store,
            app.as_str(),
            &PendingTarget::mode(mode.clone()),
        )?;
    }
    if want_proxy {
        let aggregation = state::stack(&store, app.as_str())?.enabled;
        if let Err(error) = enter_mode(state, app, mode.proxy_route.as_deref(), aggregation).await {
            if !operation::has_pending(app.as_str()) {
                // 无写入意图时才撤回；已有 pending 保留原目标，由下一次恢复补完。
                let _service = SERVICE_LOCK.lock().await;
                let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
                write_direct(state, app, false)?;
            }
            return Err(error);
        }
    } else if mode.mode != Some(Mode::Direct) || mode.attached {
        exit(state, app).await?;
    }
    if let Some(backup) = backup {
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
        let path = crate::config::get_app_config_dir()
            .join("backups")
            .join("proxy-live-backup")
            .join(format!("{}-{stamp}.json", app.as_str()));
        crate::config::write_json_file_private(
            &path,
            &serde_json::json!({
                "app": app.as_str(), "backedUpAt": backup.backed_up_at,
                "originalConfig": serde_json::from_str::<serde_json::Value>(&backup.original_config).unwrap_or(serde_json::Value::String(backup.original_config)),
            }),
        )?;
        state.db.delete_live_backup(app).await?;
    }
    Ok(())
}

/// 旧版的 Desktop 映射卡拆成新版的三样：旧版给映射卡写的一律是本地路由地址，所以客户端
/// 已经接上（`attached`，接不上退回直连时才会把它写回去）；路由那家是这张卡；直连指针改成
/// 官方卡（映射卡直连写不进去，退出路由时 Desktop 本来就会回到官方，指针要跟着一致）。
/// 指针只改本机记录：`provider_for` 先读它，库里的 `is_current` 会随云同步到别的设备。
/// 先落定模式再改指针：中途崩了，下次启动按已落定的路由模式接上，不会因为指针已经不是
/// 映射卡而认不出旧版状态。
fn adopt_legacy_desktop_card(
    state: &AppState,
    mode: &mut ModeState,
    card: &Provider,
) -> Result<(), AppError> {
    let app = AppType::ClaudeDesktop;
    mode.mode = Some(Mode::Proxy);
    mode.attached = true;
    mode.proxy_route = Some(card.id.clone());
    operation::commit_target(
        &state.db,
        &DeviceStore::for_device(),
        app.as_str(),
        &PendingTarget::mode(mode.clone()),
    )?;
    ensure_desktop_official_row(state)?;
    crate::settings::set_current_provider(
        &app,
        Some(crate::database::CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID),
    )?;
    log::info!(
        "Claude Desktop 旧版映射卡 {} 迁移为路由模式：路由到这张卡，直连指针改为官方",
        card.id
    );
    Ok(())
}

/// Web 不预置官方卡：迁移要把直连指针指到官方卡时，没有就按上游的官方种子补一行（已有的
/// 不动，尊重用户改过的名字和图标）。
fn ensure_desktop_official_row(state: &AppState) -> Result<(), AppError> {
    let id = crate::database::CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID;
    let app = &AppType::ClaudeDesktop;
    if state.db.provider_exists(id, app)? {
        return Ok(());
    }
    let mut official = Provider::with_id(
        id.to_string(),
        "Claude Desktop Official".to_string(),
        serde_json::json!({ "env": {} }),
        Some("https://claude.com/download".to_string()),
    );
    official.category = Some("official".to_string());
    official.icon = Some("claude".to_string());
    official.icon_color = Some("#D97757".to_string());
    official.created_at = Some(chrono::Utc::now().timestamp_millis());
    state.db.save_provider(app, &official)
}

/// 新模式的故障转移只记代理路由；None 表示尚未迁移的旧设备状态。
/// 服务锁使迟到的转移结果在进入聚合或退出代理之后失效；`route_revision` 是请求开始时
/// 取的路由版本号，之后路由 / 模式 / Stack / 故障转移开关变过，或故障转移已关，都不写回，
/// 免得旧请求的结果覆盖手选路由。
pub async fn record_failover(
    db: &crate::database::Database,
    app: &AppType,
    id: &str,
    route_revision: u64,
) -> Result<Option<bool>, AppError> {
    let _service = SERVICE_LOCK.lock().await;
    operation::settle(db, app.as_str())?;
    let mut mode = stored_mode(app)?;
    if mode.mode.is_none() {
        return Ok(None);
    }
    if !mode.is_proxy()
        || !mode.attached
        || mode.proxy_route.as_deref() == Some(id)
        || state::stack(&DeviceStore::for_device(), app.as_str())?.enabled
    {
        return Ok(Some(false));
    }
    if db.route_revision(app) != route_revision
        || !db
            .get_proxy_config_for_app(app)
            .await?
            .auto_failover_enabled
    {
        return Ok(Some(false));
    }
    if !db.provider_exists(id, app)? {
        return Err(AppError::Message(format!("供应商 {id} 不存在")));
    }
    mode.proxy_route = Some(id.to_string());
    let write = operation::AppWrite::begin(db, app.as_str())?;
    write.run(op::ROUTE, &[], PendingTarget::mode(mode))?;
    Ok(Some(true))
}

/// 调用方已持有服务锁和应用切换锁，供应商行已暂存；全局编辑与代理契约同事务发布。
pub(crate) async fn reapply_after_save_locked(
    state: &AppState,
    app: &AppType,
    edits: Option<EditorEdits<'_>>,
) -> Result<bool, AppError> {
    let mode = stored_mode(app)?;
    if !mode.is_proxy() || !mode.attached {
        return Ok(false);
    }
    let id = mode
        .proxy_route
        .as_deref()
        .ok_or_else(|| AppError::Message("代理模式缺少路由".into()))?;
    let row = provider(state, app, id)?;
    let status = state
        .proxy_service
        .get_status()
        .await
        .map_err(AppError::Message)?;
    if !status.running {
        return Err(AppError::Message("路由服务未运行，请先恢复模式".into()));
    }
    write_proxy_with_edits(
        state,
        app,
        &row,
        &origin(&status.address, status.port),
        op::APPLY,
        None,
        edits,
    )
    .await?;
    Ok(true)
}

/// 保存客户端地址（只存在本机 settings.json，不随数据库同步），再按新地址重写接上路由的
/// 客户端，不用重启服务。每次保存都重写一遍：上次重写失败、改好客户端文件后原样再保存就是
/// 重试；契约没变的应用不碰文件。
pub async fn set_proxy_client_host(state: &AppState, host: &str) -> Result<(), AppError> {
    let _service = SERVICE_LOCK.lock().await;
    crate::settings::set_proxy_client_host(host)?;
    let mut failures = Vec::new();
    for app in route_mode_apps() {
        let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
        let result = match operation::settle(&state.db, app.as_str()) {
            Ok(_) => reapply_after_save_locked(state, &app, None)
                .await
                .map(|_| ()),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            failures.push(format!("{}: {error}", app.as_str()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::Message(failures.join("; ")))
    }
}

/// 独立启动服务（尚不接管应用），失败时恢复总开关。
pub async fn start_service(
    state: &AppState,
) -> Result<crate::proxy::types::ProxyServerInfo, AppError> {
    let _service = SERVICE_LOCK.lock().await;
    crate::scope::Feature::Routing.require()?;
    let previous = state.db.get_global_proxy_config().await?;
    match state.proxy_service.start().await {
        Ok(info) => Ok(info),
        Err(error) => {
            state.db.update_global_proxy_config(previous).await?;
            Err(AppError::Message(error))
        }
    }
}

/// 全局设置只改监听与日志；每应用的重试、超时和队列设置保持独立。
/// 重启绑定失败时回滚配置并恢复原服务，客户端地址在绑定成功前不动。
pub async fn configure_service(
    state: &AppState,
    mut config: crate::proxy::types::GlobalProxyConfig,
    restart: bool,
) -> Result<(), AppError> {
    let _service = SERVICE_LOCK.lock().await;
    let previous = state.db.get_global_proxy_config().await?;
    let running = state.proxy_service.is_running().await;
    if restart && !running {
        // 「重启服务」会把没在跑的服务启动起来
        crate::scope::Feature::Routing.require()?;
    }
    config.proxy_enabled = previous.proxy_enabled;
    let old_status = state
        .proxy_service
        .get_status()
        .await
        .map_err(AppError::Message)?;
    let rebind = restart
        || config.listen_address != previous.listen_address
        || config.listen_port != previous.listen_port;
    if running && rebind {
        state
            .proxy_service
            .stop()
            .await
            .map_err(AppError::Message)?;
    }
    if let Err(error) = state.db.update_global_proxy_config(config).await {
        if running && rebind {
            let _ = state.proxy_service.start().await;
        }
        return Err(error);
    }
    if (running && rebind) || (restart && !running) {
        if let Err(error) = state.proxy_service.start().await {
            let mut restore_config = previous.clone();
            if running {
                restore_config.listen_port = old_status.port;
            }
            state.db.update_global_proxy_config(restore_config).await?;
            let restored = if running {
                state.proxy_service.start().await.map(|_| ())
            } else {
                Ok(())
            };
            state.db.update_global_proxy_config(previous).await?;
            return Err(AppError::Message(match restored {
                Ok(()) => format!("新监听地址不可用，已恢复原配置: {error}"),
                Err(restore) => format!("新监听地址不可用: {error}；恢复原服务失败: {restore}"),
            }));
        }
        for app in route_mode_apps() {
            let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
            operation::settle(&state.db, app.as_str())?;
            reapply_after_save_locked(state, &app, None).await?;
        }
    } else if running {
        state
            .proxy_service
            .refresh_runtime_config()
            .await
            .map_err(AppError::Message)?;
    }
    Ok(())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeView {
    pub startup_error: Option<String>,
    pub mode: &'static str,
    pub attached: bool,
    pub direct_provider_id: Option<String>,
    pub route_provider_id: Option<String>,
    pub aggregation: stack::StackView,
    pub eligible_provider_ids: Vec<String>,
}

pub async fn view(state: &AppState, app: &AppType) -> Result<ModeView, AppError> {
    require_app(app)?;
    let _service = SERVICE_LOCK.lock().await;
    let _app = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    operation::settle(&state.db, app.as_str())?;
    let mode = stored_mode(app)?;
    let aggregation = stack_view(state, app).await?;
    Ok(ModeView {
        startup_error: state
            .mode_startup_errors
            .read()
            .await
            .get(app.as_str())
            .cloned(),
        mode: if mode.is_proxy() {
            if aggregation.active {
                "aggregation"
            } else {
                "routing"
            }
        } else {
            "direct"
        },
        attached: mode.attached,
        direct_provider_id: current::provider_for(&state.db, app, current::Purpose::Direct)?,
        route_provider_id: mode.proxy_route,
        aggregation,
        // 只读展示：读不出来的行跳过（上游 fca6b1bb 的只读列表规则）
        eligible_provider_ids: state
            .db
            .get_provider_rows(app)?
            .into_readable("模式可选供应商")
            .values()
            .filter(|row| reject_official(app, row).is_ok())
            .map(|row| row.id.clone())
            .collect(),
    })
}

#[cfg(test)]
mod official_models_reason_tests {
    use super::official_models_reasons;
    use crate::services::provider::codex_official_models::{
        BundledSkip, NativeSource, OfficialSkip,
    };

    /// 提示里列出没取到官方列表的原因：回落到自带列表时只有官方的，都没取到时再跟自带的。
    #[test]
    fn notice_reasons_follow_the_last_source() {
        assert!(official_models_reasons(None).is_empty());
        assert!(official_models_reasons(Some(NativeSource::Fetched)).is_empty());
        assert_eq!(
            official_models_reasons(Some(NativeSource::Bundled(OfficialSkip::LoginStale))),
            vec!["loginStale"]
        );
        assert_eq!(
            official_models_reasons(Some(NativeSource::Unavailable {
                official: OfficialSkip::NoLogin,
                bundled: BundledSkip::NoCli,
            })),
            vec!["noLogin", "noCli"]
        );
    }
}

#[cfg(test)]
mod member_switch_tests {
    use super::with_member_switches;
    use serde_json::{json, Map, Value};

    fn env(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn stack_turns_off_a_feature_when_any_member_needs_it_off() {
        let mut exclusive = Map::new();
        let atlas = env(json!({
            "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS": "1",
            "CLAUDE_CODE_AUTO_MODE_SERVER": "0",
            "CLAUDE_CODE_EXTRA_BODY": "{\"x\":1}",
            "CLAUDE_CODE_DISABLE_THINKING": "1"
        }));
        with_member_switches(&mut exclusive, &[atlas]);
        assert_eq!(exclusive["CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS"], "1");
        assert_eq!(exclusive["CLAUDE_CODE_AUTO_MODE_SERVER"], "0");
        // 请求体附加、关思考只跟默认那家，不并进来。
        assert!(exclusive.get("CLAUDE_CODE_EXTRA_BODY").is_none());
        assert!(exclusive.get("CLAUDE_CODE_DISABLE_THINKING").is_none());
    }

    #[test]
    fn stack_does_not_take_a_member_switch_that_keeps_the_feature_on() {
        let mut exclusive = Map::new();
        let other = env(json!({
            "CLAUDE_CODE_AUTO_MODE_SERVER": "1",
            "CLAUDE_CODE_DISABLE_ARTIFACT": "0"
        }));
        with_member_switches(&mut exclusive, &[other]);
        assert!(exclusive.get("CLAUDE_CODE_AUTO_MODE_SERVER").is_none());
        assert!(exclusive.get("CLAUDE_CODE_DISABLE_ARTIFACT").is_none());
    }

    #[test]
    fn stack_keeps_a_feature_on_only_when_every_member_turns_it_on() {
        const EFFORT: &str = "CLAUDE_CODE_ALWAYS_ENABLE_EFFORT";
        let route = env(json!({ EFFORT: "1" }));
        let with = env(json!({ EFFORT: "true" }));
        let without = env(json!({}));

        let mut exclusive = route.clone();
        with_member_switches(&mut exclusive, &[with.clone()]);
        assert_eq!(exclusive[EFFORT], "1");

        let mut exclusive = route.clone();
        with_member_switches(&mut exclusive, &[with, without]);
        assert!(exclusive.get(EFFORT).is_none());

        // 没有其他成员（路由模式）时只保留默认那家的开关
        let mut exclusive = route;
        with_member_switches(&mut exclusive, &[]);
        assert_eq!(exclusive[EFFORT], "1");
    }

    /// Tool Search 默认开，不写等于开：有一家写了 "false" 就要写 "false"，不能删键（#9442）。
    #[test]
    fn stack_turns_off_tool_search_when_any_member_does() {
        let off = env(json!({ "ENABLE_TOOL_SEARCH": "false" }));
        let on = env(json!({ "ENABLE_TOOL_SEARCH": "true" }));
        let unset = Map::new();
        let tool_search = |route: &Map<String, Value>, others: &[Map<String, Value>]| {
            let mut exclusive = route.clone();
            with_member_switches(&mut exclusive, others);
            exclusive.get("ENABLE_TOOL_SEARCH").cloned()
        };

        // 默认那家要关、别家要关，都算；默认那家写了 "true" 也让步。
        assert_eq!(tool_search(&off, &[unset.clone()]), Some(json!("false")));
        assert_eq!(
            tool_search(&unset, &[on.clone(), off.clone()]),
            Some(json!("false"))
        );
        assert_eq!(tool_search(&on, &[off]), Some(json!("false")));
        // 没有哪家要关：只看默认那家自己写没写。
        assert_eq!(tool_search(&on, &[unset.clone()]), Some(json!("true")));
        assert_eq!(tool_search(&unset, &[on]), None);
    }
}
