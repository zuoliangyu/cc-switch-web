//! 取快照：在 tokio 侧（阻塞线程池里）用 Web 的服务层 / DAO 读出各应用的供应商、当前项、
//! 模式、累加式成员与项目，交给 [`super::model::build_menu_model`]。照上游 `collect_*` 移植。
//!
//! 与上游的差异：同名卡的区分词只认备注、Claude 官方卡绑定的账号与官网域名（Web 没有上游
//! Codex / Copilot / xAI / Antigravity 的磁盘账号表读法）；额度、问题区属于 T3。

use std::collections::HashMap;

use indexmap::IndexMap;

use crate::app_config::AppType;
use crate::error::AppError;
use crate::provider::Provider;
use crate::provider_kind::ProviderKind;
use crate::settings::{AppSettings, VisibleApps};
use crate::store::AppState;

use super::model::{
    build_menu_model, truncate_chars, AppSnapshot, MenuStatus, ProfileSection, ProviderEntry,
    TrayEntry, TrayMode, TrayTexts,
};

// ─── 显示哪些应用 ──────────────────────────────────────────────────────────────

/// 应用页 / 侧栏的顺序（同前端 `orderAppIds`、上游 `AppType::ordered`）：存过的顺序在前，
/// 没排过的应用跟在默认顺序里它前一个应用之后。
fn ordered_apps(saved: Option<&[String]>) -> Vec<AppType> {
    let mut ordered: Vec<AppType> = Vec::with_capacity(AppType::ALL.len());
    for id in saved.unwrap_or_default() {
        if let Some(app) = AppType::ALL.iter().find(|app| app.as_str() == id) {
            if !ordered.contains(app) {
                ordered.push(app.clone());
            }
        }
    }
    for (index, app) in AppType::ALL.iter().enumerate() {
        if ordered.contains(app) {
            continue;
        }
        let at = AppType::ALL[..index]
            .iter()
            .rev()
            .find_map(|prev| ordered.iter().position(|o| o == prev))
            .map_or(0, |pos| pos + 1);
        ordered.insert(at, app.clone());
    }
    ordered
}

fn is_visible(visible: &VisibleApps, app: &AppType) -> bool {
    match app {
        AppType::Claude => visible.claude,
        AppType::ClaudeDesktop => visible.claude_desktop,
        AppType::Codex => visible.codex,
        AppType::Gemini => visible.gemini,
        AppType::GrokBuild => visible.grokbuild,
        AppType::OpenCode => visible.opencode,
        AppType::OpenClaw => visible.openclaw,
        AppType::Hermes => visible.hermes,
        AppType::Pi => visible.pi,
        AppType::Mcode => visible.mcode,
        AppType::Kimi => visible.kimi,
        AppType::Dsh => visible.dsh,
        AppType::Agy => visible.agy,
        AppType::Omp => visible.omp,
        AppType::Copilot => visible.copilot,
        AppType::WorkBuddy => visible.workbuddy,
        AppType::Codebuddy => visible.codebuddy,
        AppType::ZCode => visible.zcode,
        AppType::Qoder => visible.qoder,
    }
}

/// 托盘实际显示的应用：应用页里没隐藏的，按应用页排的顺序（上游 `shown_tray_apps`）。
/// Web 独有的「统一供应商」不是应用，不进托盘。
pub(crate) fn shown_tray_apps(settings: &AppSettings) -> Vec<AppType> {
    let visible = settings.visible_apps.clone().unwrap_or_default();
    ordered_apps(settings.app_order.as_deref())
        .into_iter()
        .filter(|app| is_visible(&visible, app))
        .collect()
}

// ─── 「需要路由」判定（镜像前端 `providerNeedsRouting`）──────────────────────────

/// 官方账号卡（同前端 `isOfficialAccount`）：Codex 早期绑定托管账号的官方卡没有 category，按身份认。
fn is_official_account(app: &AppType, provider: &Provider) -> bool {
    provider.has_official_category()
        || (*app == AppType::Codex && crate::proxy::providers::is_codex_official_provider(provider))
}

/// 官方订阅不经过路由（Codex 官方卡除外）：路由 / 聚合下不能选。
pub(crate) fn blocked_from_routing(app: &AppType, provider: &Provider) -> bool {
    if *app == AppType::Agy {
        return !crate::services::provider::agy_direct::can_route(provider);
    }
    is_official_account(app, provider)
        && !crate::services::provider::official_provider_supports_proxy_takeover(app, provider)
}

/// Codex / Grok Build 配置里当前供应商的 `wire_api`；TOML 读不懂时退回唯一的一条赋值。
fn codex_wire_api(config_text: &str) -> Option<String> {
    if let Ok(doc) = config_text.parse::<toml::Value>() {
        return crate::codex_config::active_provider_str(&doc, "wire_api").map(str::to_string);
    }
    let mut found = config_text.lines().filter_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "wire_api").then(|| {
            value
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .to_string()
        })
    });
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// 这家在这个应用下必须经过路由服务才能用（直连写进去也用不了）。和前端
/// `providerNeedsRouting`（`src/utils/providerCapabilities.ts`）、`claude_desktop_config::needs_routing`
/// 是同一条规则，改一边要改另一边。
pub(crate) fn provider_needs_routing(app: &AppType, provider: &Provider) -> bool {
    if is_official_account(app, provider) {
        return false;
    }
    let meta = provider.meta.as_ref();
    let managed_oauth = ProviderKind::declared(provider).is_some();
    let full_url = meta.and_then(|meta| meta.is_full_url) == Some(true);
    let api_format = meta
        .and_then(|meta| meta.api_format.as_deref())
        .filter(|fmt| !fmt.is_empty());
    match app {
        AppType::ClaudeDesktop => {
            managed_oauth
                || meta
                    .and_then(|meta| meta.claude_desktop_mode.as_ref())
                    .is_some_and(|mode| *mode == crate::provider::ClaudeDesktopMode::Proxy)
        }
        AppType::Claude => {
            managed_oauth || full_url || api_format.is_some_and(|f| f != "anthropic")
        }
        AppType::Codex | AppType::GrokBuild => {
            managed_oauth
                || full_url
                || matches!(api_format, Some("openai_chat" | "anthropic"))
                || provider
                    .settings_config
                    .get("config")
                    .and_then(|config| config.as_str())
                    .and_then(codex_wire_api)
                    .is_some_and(|wire_api| {
                        crate::codex_config::is_chat_wire_api(&wire_api)
                            || crate::codex_config::is_anthropic_wire_api(&wire_api)
                    })
        }
        _ => false,
    }
}

// ─── 供应商行 ─────────────────────────────────────────────────────────────────

/// 对供应商列表排序：sort_index → created_at → name（同供应商页）。
fn sort_providers(providers: &IndexMap<String, Provider>) -> Vec<(&String, &Provider)> {
    let mut sorted: Vec<_> = providers.iter().collect();
    sorted.sort_by(|(_, a), (_, b)| {
        match (a.sort_index, b.sort_index) {
            (Some(idx_a), Some(idx_b)) => return idx_a.cmp(&idx_b),
            (Some(_), None) => return std::cmp::Ordering::Less,
            (None, Some(_)) => return std::cmp::Ordering::Greater,
            _ => {}
        }

        match (a.created_at, b.created_at) {
            (Some(time_a), Some(time_b)) => return time_a.cmp(&time_b),
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            _ => {}
        }

        a.name.cmp(&b.name)
    });
    sorted
}

/// 同名卡的区分词要用的账号显示名（授权中心的 Claude 账号，key → 显示名）。
#[derive(Debug, Default)]
pub(crate) struct TrayAccountLabels {
    claude: HashMap<String, String>,
}

impl TrayAccountLabels {
    fn load_from_disk(data_dir: &std::path::Path) -> Self {
        Self {
            claude: crate::services::claude_account::labels_on_disk(data_dir),
        }
    }
}

/// 副标题：备注 > 绑定的官方账号（同界面卡片） > 官网域名。
fn provider_hint(
    app: &AppType,
    provider: &Provider,
    accounts: &TrayAccountLabels,
) -> Option<String> {
    if let Some(notes) = provider
        .notes
        .as_deref()
        .and_then(|notes| notes.lines().next())
        .map(str::trim)
        .filter(|notes| !notes.is_empty())
    {
        return Some(truncate_chars(notes, 24));
    }
    if *app == AppType::Claude {
        if let Some(label) = crate::services::provider::claude_official::bound_account(provider)
            .and_then(|id| accounts.claude.get(id.trim()))
            .map(|label| label.trim())
            .filter(|label| !label.is_empty())
        {
            return Some(label.to_string());
        }
    }
    let url = provider.website_url.as_deref()?.trim();
    let host = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()?
        .trim();
    (!host.is_empty()).then(|| host.to_string())
}

/// 官方登录卡 / 启动卡：换号要到应用页操作，不能写进累加式模型配置。
pub(crate) fn provider_opens_app(app: &AppType, provider: &Provider) -> bool {
    match app {
        AppType::Copilot => {
            provider.has_official_category()
                || !crate::copilot_config::is_byok_settings(&provider.settings_config)
        }
        AppType::WorkBuddy => crate::workbuddy_config::is_official_provider(provider),
        AppType::Codebuddy => crate::codebuddy_config::is_official_provider(provider),
        AppType::Qoder => crate::services::provider::qoder::is_official(provider),
        _ => false,
    }
}

pub(crate) fn provider_entry(
    app: &AppType,
    provider: &Provider,
    accounts: &TrayAccountLabels,
) -> ProviderEntry {
    ProviderEntry {
        id: provider.id.clone(),
        name: provider.name.clone(),
        hint: provider_hint(app, provider, accounts),
        needs_routing: provider_needs_routing(app, provider),
        official: is_official_account(app, provider),
        blocked_from_routing: blocked_from_routing(app, provider),
        opens_app: provider_opens_app(app, provider),
    }
}

/// 累加式应用已写进配置的那几家，和界面 `isInConfig` 同一口径（OMO / OMO Slim 看当前启用的
/// 那家）。读不到客户端配置时为 `None`，不让一份坏配置把整个托盘带崩。
pub(crate) fn added_provider_ids(
    db: &crate::database::Database,
    app: &AppType,
    rows: &IndexMap<String, Provider>,
) -> Option<Vec<String>> {
    let live: Result<Vec<String>, AppError> = match app {
        AppType::OpenCode => crate::opencode_config::get_providers().and_then(|providers| {
            let mut ids = Vec::new();
            for (id, provider) in rows {
                let added = match provider.category.as_deref() {
                    Some(category @ ("omo" | "omo-slim")) => {
                        db.is_omo_provider_current(app, id, category)?
                    }
                    _ => providers.contains_key(id),
                };
                if added {
                    ids.push(id.clone());
                }
            }
            Ok(ids)
        }),
        AppType::OpenClaw => crate::openclaw_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        AppType::Hermes => crate::hermes_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        AppType::Pi => crate::pi_config::read_pi_native_providers()
            .map(|providers| providers.keys().cloned().collect()),
        AppType::Omp => {
            crate::omp_config::get_providers().map(|providers| providers.keys().cloned().collect())
        }
        AppType::ZCode => crate::zcode_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        // 原生配置应用（MiniMax Code、Kimi、DeepSeek Harness、Copilot、WorkBuddy、CodeBuddy、
        // Qoder）：同 Web 界面，看写入时一起提交的 `liveConfigManaged` 标记，不读客户端文件。
        _ => Ok(rows
            .values()
            .filter(|provider| {
                provider
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.live_config_managed)
                    == Some(true)
            })
            .map(|provider| provider.id.clone())
            .collect()),
    };
    match live {
        // 配置里可能有没导入的；官方登录卡不作为模型写入，也不计入已添加数量。
        Ok(ids) => Some(
            ids.into_iter()
                .filter(|id| {
                    rows.get(id)
                        .is_some_and(|row| !provider_opens_app(app, row))
                })
                .collect(),
        ),
        Err(e) => {
            // 每次重建都会读，不打 warn。
            log::debug!("[Tray] 读取 {} 配置失败: {e}", app.as_str());
            None
        }
    }
}

/// Qoder：另一个版本收录的账号卡不显示（同供应商页的 `qoder::list`，但不回写数据库）。
fn without_hidden_qoder_accounts(
    mut rows: IndexMap<String, Provider>,
) -> IndexMap<String, Provider> {
    use crate::services::provider::qoder;
    let visible: Vec<String> =
        crate::qoder_accounts::saved_accounts(crate::qoder_config::current_edition())
            .map(|(accounts, _)| {
                accounts
                    .iter()
                    .map(|account| qoder::official_card_id(&account.id))
                    .collect()
            })
            .unwrap_or_default();
    rows.retain(|id, provider| !qoder::is_official(provider) || visible.contains(id));
    rows
}

// ─── 模式与快照 ───────────────────────────────────────────────────────────────

pub(crate) fn tray_mode(state: &AppState, app: &AppType) -> TrayMode {
    if app.spec().additive {
        return TrayMode::Additive;
    }
    if !crate::mode::current::is_proxy(app) {
        return TrayMode::Direct;
    }
    if crate::mode::stack::stack_mode_now(app) {
        return TrayMode::Stack;
    }
    let (_, auto_failover) = state.db.get_proxy_flags_sync(app);
    if auto_failover {
        TrayMode::Failover
    } else {
        TrayMode::Route
    }
}

/// 项目分组：Claude Code、Claude Desktop、Codex 各一组。
fn profile_scope_for(app: &AppType) -> Option<crate::services::profile::ProfileScope> {
    crate::services::profile::ProfileScope::ALL
        .into_iter()
        .find(|scope| scope.apps().contains(app))
}

pub(crate) fn collect_app_snapshot(
    state: &AppState,
    settings: &AppSettings,
    app: &AppType,
    profiles: &[crate::database::Profile],
    accounts: &TrayAccountLabels,
) -> Result<AppSnapshot, AppError> {
    // 读不出来的行不进托盘（没有能切换的内容），也不拖垮整个菜单。
    let rows = state.db.get_provider_rows(app)?.readable;
    let rows = if *app == AppType::Qoder {
        without_hidden_qoder_accounts(rows)
    } else {
        rows
    };
    let providers: Vec<ProviderEntry> = sort_providers(&rows)
        .into_iter()
        .map(|(_, provider)| provider_entry(app, provider, accounts))
        .collect();
    let mode = tray_mode(state, app);
    // 代理模式下是代理路由到的那家（含故障转移切过去的）；累加式应用没有唯一「在用的那家」。
    let current_id = if mode == TrayMode::Additive {
        None
    } else {
        crate::mode::current::provider_for(&state.db, app, crate::mode::current::Purpose::InUse)?
            .filter(|id| {
                let readable = rows.contains_key(id);
                if !readable {
                    log::warn!(
                        "[Tray] {} 正在用的 {id} 读不出来，托盘按没有当前供应商显示",
                        app.as_str()
                    );
                }
                readable
            })
    };
    let added = if mode == TrayMode::Additive {
        added_provider_ids(&state.db, app, &rows)
    } else {
        None
    };
    let queue = if mode == TrayMode::Failover {
        state
            .db
            .get_failover_queue(app)?
            .into_iter()
            .map(|item| item.provider_id)
            .filter(|id| rows.contains_key(id))
            .collect()
    } else {
        Vec::new()
    };
    let stack_members = if mode == TrayMode::Stack {
        crate::mode::state::stack(
            &crate::live::engine::DeviceStore::for_device(),
            app.as_str(),
        )?
        .members
    } else {
        Vec::new()
    };
    let profiles = profile_scope_for(app)
        .filter(|_| settings.show_profile_switcher && !profiles.is_empty())
        .map(|scope| -> Result<ProfileSection, AppError> {
            Ok(ProfileSection {
                scope: scope.as_str(),
                items: profiles
                    .iter()
                    .map(|profile| (profile.id.clone(), profile.name.clone()))
                    .collect(),
                current: state
                    .db
                    .get_current_profile_id(scope.as_str())?
                    .filter(|id| !id.is_empty()),
            })
        })
        .transpose()?;

    Ok(AppSnapshot {
        app: app.clone(),
        mode,
        providers,
        current_id,
        queue,
        stack_members,
        added,
        needs_attention: false,
        profiles,
    })
}

/// 退出会让它们断开的情况：路由服务在跑，且有应用在路由 / 聚合模式（含 Claude Desktop，
/// 隐藏的应用也算）。
fn any_app_routing() -> bool {
    AppType::ALL
        .iter()
        .any(|app| app.spec().route_mode && crate::mode::current::is_proxy(app))
}

/// 读状态 → 菜单模型。会读数据库和客户端配置文件，在阻塞线程池里调；`service_running` 由
/// 调用方先在异步侧取好。一个应用读失败只跳过这个应用（记警告），不拖垮整个菜单。
pub(crate) fn collect_model(state: &AppState, service_running: bool) -> Vec<TrayEntry> {
    let settings = crate::settings::get_settings();
    let texts = TrayTexts::from_language(settings.language.as_deref());
    let profiles = if settings.show_profile_switcher {
        state.db.get_all_profiles().unwrap_or_else(|error| {
            log::warn!("[Tray] 读取项目列表失败: {error}");
            Vec::new()
        })
    } else {
        Vec::new()
    };
    let accounts = TrayAccountLabels::load_from_disk(&crate::config::get_app_config_dir());
    let snapshots: Vec<AppSnapshot> = shown_tray_apps(&settings)
        .iter()
        .filter_map(|app| {
            collect_app_snapshot(state, &settings, app, &profiles, &accounts)
                .map_err(|error| {
                    log::warn!("[Tray] 读取 {} 失败，托盘先不列: {error}", app.as_str())
                })
                .ok()
        })
        .collect();
    let status = MenuStatus {
        routing_in_use: service_running && any_app_routing(),
    };
    build_menu_model(&texts, &status, &snapshots)
}

#[cfg(test)]
#[path = "collect_tests.rs"]
mod tests;
