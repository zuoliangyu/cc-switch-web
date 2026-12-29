//! 取快照：在 tokio 侧（阻塞线程池里）用 Web 的服务层 / DAO 读出各应用的供应商、当前项、
//! 模式、累加式成员、项目、额度（托盘缓存）与问题区，交给 [`super::model::build_menu_model`]。
//! 照上游 `collect_*` 移植。

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use crate::app_config::AppType;
use crate::error::AppError;
use crate::provider::Provider;
use crate::provider_kind::ProviderKind;
use crate::settings::{AppSettings, VisibleApps};
use crate::store::AppState;

use super::model::{
    build_menu_model, mark_attention, tray_indicator, truncate_chars, AppSnapshot, MenuStatus,
    ProfileSection, ProviderEntry, TrayMode, TrayModel, TrayTexts,
};
use super::usage::{
    agy_bound_account_id, claude_bound_account_id, is_copilot_proxy, managed_codex_account_id,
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
        AppType::StepCode => visible.stepcode,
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
                || matches!(
                    api_format,
                    Some("openai_chat" | "anthropic" | "gemini_native")
                )
                || provider
                    .settings_config
                    .get("config")
                    .and_then(|config| config.as_str())
                    .and_then(codex_wire_api)
                    .is_some_and(|wire_api| {
                        crate::codex_config::is_chat_wire_api(&wire_api)
                            || crate::codex_config::is_anthropic_wire_api(&wire_api)
                            || crate::codex_config::is_gemini_native_wire_api(&wire_api)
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

/// 授权中心某一类托管账号的显示名和默认账号。
#[derive(Debug, Default)]
pub(crate) struct ManagedAccountLabels {
    labels: HashMap<String, String>,
    default_id: Option<String>,
}

impl ManagedAccountLabels {
    pub(crate) fn from_parts(
        (labels, default_id): (HashMap<String, String>, Option<String>),
    ) -> Self {
        Self { labels, default_id }
    }

    /// 查显式绑定的账号；未显式绑定且允许回落时用默认账号。显式绑定的账号不存在时不回落默认
    /// 账号，避免错标成别人的账号。
    pub(crate) fn resolve(&self, bound_id: Option<&str>, allow_default: bool) -> Option<&str> {
        let target = match bound_id {
            Some(id) => Some(id),
            None if allow_default => self.default_id.as_deref(),
            None => None,
        }?;
        self.labels
            .get(target)
            .map(String::as_str)
            .map(str::trim)
            .filter(|label| !label.is_empty())
    }
}

/// 同名卡的区分词要用的账号显示名（授权中心的各类账号）。
#[derive(Debug, Default)]
pub(crate) struct TrayAccountLabels {
    pub(crate) claude: HashMap<String, String>,
    pub(crate) codex: ManagedAccountLabels,
    pub(crate) copilot: ManagedAccountLabels,
    pub(crate) xai: ManagedAccountLabels,
    /// 授权中心的 Antigravity 账号（内存里的账号表，不碰钥匙串；调用方在异步侧取好）
    pub(crate) agy: HashMap<String, String>,
    /// 有官方账号卡的应用 → 这台电脑上有哪些账号。没列的应用、以及账号表读不准（`None`）的
    /// 都不隐藏卡
    pub(crate) local_accounts: HashMap<AppType, Option<HashSet<String>>>,
}

impl TrayAccountLabels {
    pub(crate) fn load_from_disk(data_dir: &std::path::Path, agy: HashMap<String, String>) -> Self {
        use crate::proxy::providers::{codex_oauth_auth, copilot_auth, xai_oauth_auth};
        use crate::services::provider::official_account_cards::{
            account_ids_on_disk, OFFICIAL_CARD_APPS,
        };
        Self {
            claude: crate::services::claude_account::labels_on_disk(data_dir),
            codex: ManagedAccountLabels::from_parts(codex_oauth_auth::labels_on_disk(data_dir)),
            copilot: ManagedAccountLabels::from_parts(copilot_auth::labels_on_disk(data_dir)),
            xai: ManagedAccountLabels::from_parts(xai_oauth_auth::labels_on_disk(data_dir)),
            agy,
            local_accounts: OFFICIAL_CARD_APPS
                .iter()
                .map(|(app, _)| (app.clone(), account_ids_on_disk(data_dir, app)))
                .collect(),
        }
    }

    /// 这个账号在这台电脑上；说不准时按「在」处理。
    fn may_be_local(&self, app: &AppType, account_id: &str) -> bool {
        match self.local_accounts.get(app) {
            Some(Some(ids)) => ids.contains(account_id),
            _ => true,
        }
    }
}

fn trimmed_managed_account_id(provider: &Provider, auth_provider: &str) -> Option<String> {
    provider
        .meta
        .as_ref()
        .and_then(|meta| meta.managed_account_id_for(auth_provider))
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

/// 绑定或默认使用的官方托管账号显示名（同界面卡片副标题口径，上游 `provider_account_label`）。
fn provider_account_label(
    app: &AppType,
    provider: &Provider,
    accounts: &TrayAccountLabels,
) -> Option<String> {
    if let Some(id) = claude_bound_account_id(app, provider) {
        return accounts
            .claude
            .get(&id)
            .map(|label| label.trim())
            .filter(|label| !label.is_empty())
            .map(str::to_string);
    }
    if *app == AppType::Codex {
        // Codex 官方卡只在显式绑定托管账号时显示该账号；未绑定的是 Codex CLI 原生登录，
        // 不能回落到授权中心默认账号（预设里 providerType 同样带 codex_oauth）。
        if let Some(id) = managed_codex_account_id(provider) {
            return accounts.codex.resolve(Some(&id), false).map(str::to_string);
        }
    } else if provider.is_codex_oauth() {
        let bound = trimmed_managed_account_id(provider, "codex_oauth");
        return accounts
            .codex
            .resolve(bound.as_deref(), true)
            .map(str::to_string);
    }
    if *app == AppType::GrokBuild {
        // Grok 官方卡只在绑了授权中心 xAI 账号时显示该账号；未绑定的跟随 Grok CLI 自己的登录。
        if let Some(id) = crate::services::provider::grok_direct::bound_account(provider) {
            return accounts.xai.resolve(Some(&id), false).map(str::to_string);
        }
    }
    if *app == AppType::Agy {
        // 只在绑了号时显示该号；没绑的跟随 agy 当前登录，不猜是哪个号
        if let Some(id) = agy_bound_account_id(provider) {
            return accounts.agy.get(&id).cloned();
        }
    }
    if is_copilot_proxy(app, provider) {
        let bound = trimmed_managed_account_id(provider, "github_copilot");
        return accounts
            .copilot
            .resolve(bound.as_deref(), true)
            .map(str::to_string);
    }
    if provider.is_xai_oauth() {
        let bound = trimmed_managed_account_id(provider, "xai_oauth");
        return accounts
            .xai
            .resolve(bound.as_deref(), true)
            .map(str::to_string);
    }
    None
}

/// 副标题：备注 > 托管官方账号（同界面卡片） > 官网域名。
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
    if let Some(label) = provider_account_label(app, provider, accounts) {
        return Some(label);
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
        AppType::StepCode => crate::stepcode_config::is_official_provider(provider),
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
        AppType::StepCode => crate::stepcode_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        AppType::ZCode => crate::zcode_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        // 两个版本共用卡片，按当前版本的 models.json 现算（上游 06984b52）；官方登录卡在下面排除
        AppType::WorkBuddy => crate::workbuddy_config::get_providers()
            .map(|providers| providers.keys().cloned().collect()),
        // 原生配置应用（MiniMax Code、Kimi、DeepSeek Harness、Copilot、CodeBuddy、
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
    let mut rows = if *app == AppType::Qoder {
        without_hidden_qoder_accounts(rows)
    } else {
        rows
    };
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
    // 账号不在这台电脑上的官方卡不显示，正在用的那张除外（同供应商页）
    crate::services::provider::official_account_cards::retain_local_accounts(
        &mut rows,
        app,
        current_id.as_deref(),
        |id| accounts.may_be_local(app, id),
    );
    let providers: Vec<ProviderEntry> = sort_providers(&rows)
        .into_iter()
        .map(|(_, provider)| provider_entry(app, provider, accounts))
        .collect();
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
    // 在用那家的额度：只看托盘自己的缓存（悬停 / 点击图标时刷新）。
    let quota = current_id.as_deref().and_then(|id| {
        super::usage::current_view(&TrayTexts::for_settings(settings), app, rows.get(id)?)
    });

    Ok(AppSnapshot {
        app: app.clone(),
        mode,
        providers,
        current_id,
        queue,
        stack_members,
        added,
        quota,
        service_down: false,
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

/// 建模型要的、得在异步侧先取好的状态。
#[derive(Debug, Default)]
pub(crate) struct CollectInputs {
    /// 路由服务在不在跑。
    pub service_running: bool,
    /// Web 记下的启动时没接上路由的应用（`AppState::mode_startup_errors` 的键）。
    pub startup_failures: Vec<String>,
    /// 授权中心的 Antigravity 账号显示名（内存账号表）。
    pub agy_labels: HashMap<String, String>,
}

/// 读状态 → 菜单模型与图标状态。会读数据库和客户端配置文件，在阻塞线程池里调。一个应用读
/// 失败只跳过这个应用（记警告），不拖垮整个菜单。
pub(crate) fn collect_model(state: &AppState, inputs: CollectInputs) -> TrayModel {
    let settings = crate::settings::get_settings();
    let texts = TrayTexts::for_settings(&settings);
    let profiles = if settings.show_profile_switcher {
        state.db.get_all_profiles().unwrap_or_else(|error| {
            log::warn!("[Tray] 读取项目列表失败: {error}");
            Vec::new()
        })
    } else {
        Vec::new()
    };
    let accounts =
        TrayAccountLabels::load_from_disk(&crate::config::get_app_config_dir(), inputs.agy_labels);
    let mut snapshots: Vec<AppSnapshot> = shown_tray_apps(&settings)
        .iter()
        .filter_map(|app| {
            collect_app_snapshot(state, &settings, app, &profiles, &accounts)
                .map_err(|error| {
                    log::warn!("[Tray] 读取 {} 失败，托盘先不列: {error}", app.as_str())
                })
                .ok()
        })
        .collect();
    // 关闭途中（撤回客户端后停掉路由服务）不报「路由服务没在运行」
    let service_missing = !inputs.service_running && !super::status::quitting();
    for snapshot in &mut snapshots {
        snapshot.service_down = service_missing && snapshot.uses_service();
    }

    let port = snapshots
        .iter()
        .any(|snapshot| snapshot.service_down)
        .then(|| {
            state
                .db
                .get_global_proxy_config_sync()
                .map(|config| config.listen_port)
                .unwrap_or(15721)
        });
    let visible: Vec<(AppType, bool)> = snapshots
        .iter()
        .map(|snapshot| (snapshot.app.clone(), snapshot.mode == TrayMode::Direct))
        .collect();
    let store = crate::live::engine::DeviceStore::for_device();
    let startup_failures: Vec<(AppType, bool)> = inputs
        .startup_failures
        .iter()
        .filter_map(|app| app.parse::<AppType>().ok())
        .map(|app| {
            let stack = crate::mode::state::stack(&store, app.as_str())
                .map(|stack| stack.enabled)
                .unwrap_or(false);
            (app, stack)
        })
        .collect();
    let problems = super::status::collect_problems(port, &visible, &startup_failures);
    mark_attention(&mut snapshots, &problems);

    let status = MenuStatus {
        problems,
        feedback: super::status::current_feedback(),
        routing_in_use: inputs.service_running && any_app_routing(),
    };
    TrayModel {
        entries: build_menu_model(&texts, &status, &snapshots, chrono::Local::now()),
        indicator: tray_indicator(&texts, &status.problems),
    }
}

#[cfg(test)]
#[path = "collect_tests.rs"]
mod tests;
