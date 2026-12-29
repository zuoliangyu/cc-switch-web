//! 应用页的「启用 / 停用」、设置里的功能开关（上游 61868129、e09654c6、6e89f631、fc1db2db、
//! 3ee13f8f）。规则见 [`crate::scope`]，全新安装的初次选择见 [`crate::initial_setup`]。

use crate::app_config::AppType;
use crate::error::AppError;
use crate::scope::Feature;
use crate::services::mcp::McpService;
use crate::services::prompt::PromptService;
use crate::services::skill::SkillService;
use crate::store::AppState;

/// [`set_app_managed_internal`] 做了什么，界面据此提示。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppManagedChange {
    /// 名单有没有变（本来就是这个状态时为 false）
    pub changed: bool,
    /// 停用前把这个应用从路由 / 聚合切回了直连
    pub exited_route_mode: bool,
}

/// 启用或停用一个应用（应用页的开关）。
///
/// 停用：应用从界面和托盘消失，后端不再读写它的客户端文件；库里的数据和客户端文件原样留着。
/// 在路由模式的先切回直连，否则客户端会一直指着本地地址；退不出来就报错、不停用。
///
/// 启用：把客户端里已有的供应商导进来，再把库里的 MCP、Skills 投影过去，补上停用期间错过的
/// 同步（应用里已有的同名 MCP 先认领，不会被删）；提示词以应用里的文件为准。都是尽力而为，
/// 失败只记日志。
pub(crate) async fn set_app_managed_internal(
    state: &AppState,
    app: AppType,
    managed: bool,
) -> Result<AppManagedChange, AppError> {
    if crate::scope::initial_setup_pending() {
        // 还没选过管哪些应用：这时改名单会和初次选择互相覆盖
        crate::scope::require_enabled(&app)?;
    }
    if !managed {
        let (changed, exited_route_mode) =
            crate::mode::controller::stop_managing(state, &app).await?;
        return Ok(AppManagedChange {
            changed,
            exited_route_mode,
        });
    }

    let changed = crate::settings::set_app_managed(&app, true)?;
    if changed {
        let task_state = state.clone();
        let task_app = app.clone();
        run_quietly("导入已有配置", &app, move || {
            import_existing_for_app(&task_state, &task_app)
        })
        .await;
        resume_mcp(state, &app).await;
        let task_state = state.clone();
        let task_app = app.clone();
        run_quietly("恢复 Skills 和提示词", &app, move || {
            resume_skills_and_prompts(&task_state, &task_app)
        })
        .await;
        if app == AppType::Codex {
            // 停用期间后台检查不重写模型目录，这时 Codex 可能升级过
            crate::services::provider::codex_official_models::recheck_bundled();
        }
    }
    Ok(AppManagedChange {
        changed,
        exited_route_mode: false,
    })
}

/// 打开或关掉一项功能（见 [`Feature`]）。返回名单有没有变。
///
/// 关掉只改设置：入口从界面消失，后端不再为它读写文件，已经写进各应用的内容原样留着。路由和
/// 聚合例外：正在用的应用要先退回直连，有一个退不出来就报错、开关不变。
/// 重新打开时补上关着那段时间错过的：MCP、Skills 按库里的开关再写一遍（提示词不写，见下）。
///
/// 与上游不同：库里空着时不自动导入 MCP、提示词，Web 一直由用户在各自的页面点「导入」。
pub(crate) async fn set_feature_enabled_internal(
    state: &AppState,
    feature: Feature,
    enabled: bool,
) -> Result<bool, AppError> {
    if matches!(feature, Feature::Routing | Feature::Stack) {
        return if enabled {
            // 不自动进路由：要用时用户自己去供应商页切
            crate::settings::set_feature_enabled(feature, true)
        } else {
            crate::mode::controller::turn_off_feature(state, feature).await
        };
    }
    let changed = crate::settings::set_feature_enabled(feature, enabled)?;
    if !changed || !enabled {
        return Ok(changed);
    }
    match feature {
        Feature::Mcp => {
            for app in McpService::live_sync_apps() {
                resume_mcp(state, &app).await;
            }
        }
        Feature::Skills => {
            let db = state.db.clone();
            let synced =
                tokio::task::spawn_blocking(move || SkillService::resync_all_apps(&db)).await;
            if let Err(error) = synced {
                log::warn!("打开 Skills 功能：同步任务失败: {error}");
            }
        }
        // 提示词不重写文件：启用的那条以应用里的文件为准（`PromptService::get_prompts` 每次读
        // 列表都把文件里的改动回填进来），关着时手改的内容和开着时手改的一样读回来。
        // 插件和授权中心关着时只隐藏入口；会话列表下次打开时现扫；用量由后台定时同步和用量页
        // 自己补上
        Feature::Prompts
        | Feature::Plugins
        | Feature::Sessions
        | Feature::Auth
        | Feature::Usage
        | Feature::Routing
        | Feature::Stack => {}
    }
    Ok(changed)
}

/// 正在用 CC Switch 管着的应用：在路由模式、有当前供应商，或者添加过供应商。教程默认勾选用：
/// 装在探测不到的地方（服务跑在 Docker 里、WSL、自定义路径）的也不能让用户一路点下去就停用了。
pub(crate) fn apps_in_use_internal(
    db: &crate::database::Database,
) -> Result<Vec<String>, AppError> {
    use crate::mode::current::{is_proxy, provider_for, Purpose};
    use crate::services::provider::official_account_cards::is_generated_card;

    let mut ids = Vec::new();
    for app in crate::scope::enabled_apps() {
        let rows = db.get_provider_rows(&app)?;
        // 按本机账号自动补的官方卡不算用户加的
        let has_own_provider = !rows.unreadable.is_empty()
            || rows
                .readable
                .values()
                .any(|card| !is_generated_card(&app, card));
        let in_use = has_own_provider
            || (!app.spec().additive
                && (is_proxy(&app) || provider_for(db, &app, Purpose::InUse)?.is_some()));
        if in_use {
            ids.push(app.as_str().to_string());
        }
    }
    Ok(ids)
}

async fn run_quietly(what: &str, app: &AppType, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = tokio::task::spawn_blocking(work).await {
        log::warn!("启用 {}：{what}的任务失败: {error}", app.as_str());
    }
}

/// 逐条写 MCP 是「读 → 改 → 写回」，和切换供应商、重新同步用同一把锁。
async fn resume_mcp(state: &AppState, app: &AppType) {
    let guard = state.proxy_service.lock_switch_for_app(app.as_str()).await;
    let task_state = state.clone();
    let task_app = app.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        McpService::resume_for_app(&task_state, &task_app)
    })
    .await;
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => log::warn!("恢复 {} 的 MCP 失败: {error}", app.as_str()),
        Err(error) => log::warn!("恢复 {} 的 MCP 任务失败: {error}", app.as_str()),
    }
}

/// 应用刚启用：把客户端里已有的供应商导进数据库（只读客户端文件）。
fn import_existing_for_app(state: &AppState, app: &AppType) {
    use crate::services::provider;

    let name = app.as_str();
    if provider::should_import_default_config_on_enable(state, app).unwrap_or(false) {
        if let Err(err) = provider::import_default_config(state, app.clone()) {
            log::debug!("启用 {name}：没有可导入的现有配置: {err}");
        }
    }
    if let Some(Err(err)) = provider::import_additive_providers_from_live(state, app) {
        log::warn!("启用 {name}：导入已有供应商失败: {err}");
    }
    if *app == AppType::Dsh {
        if let Err(err) = provider::initialize_dsh_profiles(state) {
            log::warn!("启用 {name}：初始化 profile 失败: {err}");
        }
    }
}

/// 应用刚启用：把库里开着的 Skills 写过去，补上停用期间错过的同步。提示词以应用里的文件
/// 为准，停用期间手改的内容不会被盖掉（见 `PromptService::resume_for_app`）。
fn resume_skills_and_prompts(state: &AppState, app: &AppType) {
    let name = app.as_str();
    if let Err(err) = SkillService::sync_to_app(&state.db, app) {
        log::warn!("启用 {name}：写入 Skills 失败: {err:#}");
    }
    if let Err(err) = PromptService::resume_for_app(state, app.clone()) {
        log::warn!("启用 {name}：恢复提示词失败: {err}");
    }
}

#[cfg(test)]
#[path = "app_scope_tests.rs"]
mod tests;
