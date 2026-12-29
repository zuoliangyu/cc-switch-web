//! 「当前供应商」有两个：直连指针和代理路由，互相独立。
//!
//! 请求与界面逐步迁移到 [`provider_for`]，并说明读它做什么。直接读直连指针
//! （`settings::get_effective_current_provider`、`Database::get_current_provider`）
//! 仅表示直连目标；旧 Web 控制器在切换到新模式前保留兼容读取。

use crate::app_config::AppType;
use crate::database::Database;
use crate::error::AppError;
use crate::live::engine::DeviceStore;
use crate::provider::Provider;

use super::state::{self, ModeState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// 直连指针：直连模式下写进客户端文件的那家，代理模式下退出代理时写回它。
    Direct,
    /// 请求实际发往的那家：代理模式下是代理路由，直连模式下是直连指针。界面上的
    /// 「当前」、用量、测速、项目快照都按它。
    InUse,
}

/// 这个应用的模式状态；没有路由模式的应用恒为直连。
pub fn mode_state(app: &AppType) -> ModeState {
    if !app.spec().route_mode {
        return ModeState::default();
    }
    state::mode_state(&DeviceStore::for_device(), app.as_str()).unwrap_or_else(|err| {
        log::warn!("读取 {} 的模式状态失败，按直连处理: {err}", app.as_str());
        ModeState::default()
    })
}

pub fn is_proxy(app: &AppType) -> bool {
    mode_state(app).is_proxy()
}

pub fn provider_for(
    db: &Database,
    app: &AppType,
    purpose: Purpose,
) -> Result<Option<String>, AppError> {
    if purpose == Purpose::InUse {
        if let Some(route) = proxy_route_id(db, app)? {
            return Ok(Some(route));
        }
    }
    crate::settings::get_effective_current_provider(db, app)
}

/// 正在用的那一行（见 [`Purpose::InUse`]）。
pub fn provider_in_use(db: &Database, app: &AppType) -> Result<Option<Provider>, AppError> {
    match proxy_route_id(db, app)? {
        Some(route) => db.get_provider_by_id(&route, app),
        None => direct_provider(db, app),
    }
}

/// 路由用的「正在用的那家」和故障转移队列。故障转移开着时两者在同一个读快照里取（上游
/// #10185）：外部改过的当前那家（比如换成 Codex 官方账号）和队列不会一新一旧。
pub(crate) fn routing_providers(
    db: &Database,
    app: &AppType,
    auto_failover_enabled: bool,
) -> Result<(Option<Provider>, Vec<Provider>), AppError> {
    if !auto_failover_enabled {
        // 读当前指针出错时退回库里的 `is_current`（Web 原有行为）
        let current_id = provider_for(db, app, Purpose::InUse)
            .ok()
            .flatten()
            .or_else(|| db.get_current_provider(app).ok().flatten());
        let current = match current_id {
            Some(id) => db.get_provider_by_id(&id, app)?,
            None => None,
        };
        return Ok((current, Vec::new()));
    }

    let mode = mode_state(app);
    let proxy_id = if mode.is_proxy() {
        mode.proxy_route
    } else {
        None
    };
    db.get_failover_route(app, proxy_id, local_direct_pointer(app))
}

/// 设备本地记录的直连指针。路由在数据库快照内校验它（不存在时回落到库里的 `is_current`）。
pub fn local_direct_pointer(app: &AppType) -> Option<String> {
    crate::settings::get_current_provider(app)
}

/// 正在用的那家的 id（同 [`provider_for`] 的 `InUse`），只看本机记录、不查数据库：给已经
/// 拿着连接锁的会话导入用，再取锁会死锁。
pub(crate) fn id_in_use(app: &AppType) -> Option<String> {
    let mode = mode_state(app);
    if mode.is_proxy() && mode.proxy_route.is_some() {
        return mode.proxy_route;
    }
    local_direct_pointer(app)
}

/// 代理模式下代理路由那一家的 id；不在代理模式、或者路由那家在库里不存在（按直连处理）
/// 时为 `None`。只看在不在、不解析那一行：它读不出来时指针照样指着它。
fn proxy_route_id(db: &Database, app: &AppType) -> Result<Option<String>, AppError> {
    let mode = mode_state(app);
    if !mode.is_proxy() {
        return Ok(None);
    }
    let Some(route) = mode.proxy_route else {
        return Ok(None);
    };
    if db.provider_exists(&route, app)? {
        return Ok(Some(route));
    }
    log::warn!(
        "{} 的代理路由 {route} 在数据库中不存在，按直连指针处理",
        app.as_str()
    );
    Ok(None)
}

/// 直连指针指向的那一行。
pub fn direct_provider(db: &Database, app: &AppType) -> Result<Option<Provider>, AppError> {
    match provider_for(db, app, Purpose::Direct)? {
        Some(id) => db.get_provider_by_id(&id, app),
        None => Ok(None),
    }
}

/// 删除前检查：直连指针（同 [`provider_for`] 的 `Direct`）或代理路由指着它，就算正在用。
///
/// 和界面上禁用删除的判断是同一个集合。不再单独看 DB 的 `is_current`：本地记录有效时
/// 它只是回退值，可能停在别的卡上，单独看它会让一张界面上可删的卡点了删除却被拒绝。
pub fn is_referenced(db: &Database, app: &AppType, id: &str) -> Result<bool, AppError> {
    if provider_for(db, app, Purpose::Direct)?.as_deref() == Some(id) {
        return Ok(true);
    }
    Ok(mode_state(app).routes_to(id))
}
