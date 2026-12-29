//! 托盘自己的额度缓存与刷新（照上游 `tray.rs` 的 `tray_usage_source` / `usage_view` /
//! `refresh_all_usage_in_tray`）。
//!
//! 只显示、只查各应用**在用的那家**：鼠标移到图标上 / 点图标时后台刷新（10 秒节流），结果按
//! 「哪个账号 / 哪一家」记进内存缓存，`collect` 建模型时从这里取。缓存里存的是查询原样的结果，
//! 写成文字时才按当前语言格式化（改了语言不用重查）。
//!
//! 与上游的差异：上游的缓存（`UsageCache`）主界面卡片查到的也会写进来；Web 的浏览器页面查到的
//! 不经过这份缓存（设计文档第 5 节：第一版不打通，避免改动现有查询链路），托盘只看自己查到的。

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::app_config::AppType;
use crate::provider::{Provider, UsageResult};
use crate::services::subscription::SubscriptionQuota;
use crate::store::AppState;

use super::model::TrayTexts;
use super::quota::{format_script_result, format_subscription_quota, QuotaView};

const TEMPLATE_TYPE_OFFICIAL_SUBSCRIPTION: &str = "official_subscription";
const TEMPLATE_TYPE_GITHUB_COPILOT: &str = "github_copilot";

/// 悬停 / 点击图标触发的刷新，这么久内只查一轮（鼠标反复进出时不打爆接口）。
const MIN_REFRESH_INTERVAL: Duration = Duration::from_secs(10);
/// 托盘替 agy 当前登录的号查额度时，这么久内查过就不再起 agy（`/usage` 要启动 agy，七八秒）。
const AGY_TRAY_QUOTA_REUSE: Duration = Duration::from_secs(5 * 60);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ─── 额度从哪来 ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrayUsageSource {
    /// 授权中心的 ChatGPT 账号（绑了账号的 Codex 官方卡、其他应用里的 Codex OAuth 卡）：按账号取。
    ManagedCodex(String),
    /// 绑了账号的 Claude 官方卡：按绑定的账号取，不读客户端默认登录的应用级缓存。
    ClaudeAccount(String),
    /// 授权中心的 xAI 账号（绑了账号的 Grok 官方卡、xAI OAuth 卡）：按账号取。
    XaiAccount(String),
    /// 绑了授权中心账号的 Antigravity 官方卡：按账号取。
    AgyAccount(String),
    /// 客户端自己登录的官方订阅（应用级）。
    Subscription,
    /// 用量脚本（余额 / 套餐 / Copilot / 自定义脚本）。
    Script,
}

fn trimmed(id: Option<String>) -> Option<String> {
    id.map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

pub(crate) fn managed_codex_account_id(provider: &Provider) -> Option<String> {
    if !crate::proxy::providers::is_codex_official_provider(provider) {
        return None;
    }
    trimmed(
        provider
            .meta
            .as_ref()
            .and_then(|meta| meta.managed_account_id_for("codex_oauth")),
    )
}

/// xAI OAuth 卡的额度属于哪个账号：绑定的账号，没绑时同卡片用授权中心的默认账号。
fn xai_oauth_account_id(provider: &Provider) -> Option<String> {
    if !provider.is_xai_oauth() {
        return None;
    }
    trimmed(
        provider
            .meta
            .as_ref()
            .and_then(|meta| meta.managed_account_id_for("xai_oauth")),
    )
    .or_else(|| {
        crate::proxy::providers::xai_oauth_auth::labels_on_disk(
            &crate::config::get_app_config_dir(),
        )
        .1
    })
}

/// Codex OAuth 卡（Claude Code、Claude Desktop 等经路由用授权中心 ChatGPT 账号的卡）的额度属于
/// 哪个账号：绑定的账号，没绑时同卡片（`CodexOauthQuotaFooter`）用授权中心的默认账号。
fn codex_oauth_account_id(provider: &Provider) -> Option<String> {
    if !provider.is_codex_oauth() {
        return None;
    }
    trimmed(
        provider
            .meta
            .as_ref()
            .and_then(|meta| meta.managed_account_id_for("codex_oauth")),
    )
    .or_else(|| {
        crate::proxy::providers::codex_oauth_auth::labels_on_disk(
            &crate::config::get_app_config_dir(),
        )
        .1
    })
}

/// Claude 官方卡绑了授权中心的账号（同前端 ProviderCard 的 `claudeBoundAccountId`）。
pub(crate) fn claude_bound_account_id(app: &AppType, provider: &Provider) -> Option<String> {
    if *app != AppType::Claude {
        return None;
    }
    trimmed(crate::services::provider::claude_official::bound_account(
        provider,
    ))
}

/// Antigravity 官方卡绑定的授权中心账号；不能切号的平台上没有（同前端 `canSwitchAgyAccount`）。
pub(crate) fn agy_bound_account_id(provider: &Provider) -> Option<String> {
    trimmed(crate::services::provider::agy_direct::bound_account_id(
        provider,
    ))
    .filter(|_| crate::services::agy_account::keychain::supported())
}

/// 别的应用里的 GitHub Copilot 反代卡（Copilot CLI 自己的卡不算）。
pub(crate) fn is_copilot_proxy(app: &AppType, provider: &Provider) -> bool {
    if *app == AppType::Copilot {
        return false;
    }
    provider.is_github_copilot() || usage_template(provider) == Some(TEMPLATE_TYPE_GITHUB_COPILOT)
}

fn usage_template(provider: &Provider) -> Option<&str> {
    provider
        .meta
        .as_ref()
        .and_then(|meta| meta.usage_script.as_ref())
        .and_then(|script| script.template_type.as_deref())
}

fn has_usage_script_enabled(provider: &Provider) -> bool {
    provider
        .meta
        .as_ref()
        .and_then(|meta| meta.usage_script.as_ref())
        .is_some_and(|script| script.enabled)
}

fn provider_uses_official_subscription(provider: &Provider) -> bool {
    // 托管 Codex 账号走按账号的那条，不读 CLI 的应用级订阅缓存。
    if managed_codex_account_id(provider).is_some() {
        return false;
    }
    provider
        .meta
        .as_ref()
        .and_then(|meta| meta.usage_script.as_ref())
        .is_some_and(|script| {
            script.enabled
                && script.template_type.as_deref() == Some(TEMPLATE_TYPE_OFFICIAL_SUBSCRIPTION)
        })
}

/// 这一家的额度从哪查（刷新和显示走同一个判断，同卡片的开关）。
pub(crate) fn tray_usage_source(app: &AppType, provider: &Provider) -> Option<TrayUsageSource> {
    // Antigravity 官方卡（同卡片）：没存过用量配置时默认查官方额度；用户关掉了就不查。绑了号的
    // 按账号取，没绑的跟随 agy 当前登录。
    if *app == AppType::Agy && crate::services::provider::agy_direct::is_official(provider) {
        let enabled = match provider
            .meta
            .as_ref()
            .and_then(|meta| meta.usage_script.as_ref())
        {
            None => true,
            Some(_) => provider_uses_official_subscription(provider),
        };
        if !enabled {
            return None;
        }
        return Some(match agy_bound_account_id(provider) {
            Some(account_id) => TrayUsageSource::AgyAccount(account_id),
            None => TrayUsageSource::Subscription,
        });
    }
    // Copilot 反代卡（任意应用下，含聚合成员）：卡片底部恒显示 Copilot 额度，按 Copilot 路径查。
    if is_copilot_proxy(app, provider) {
        return Some(TrayUsageSource::Script);
    }
    // 绑了托管账号的卡（Codex、Claude 官方、Grok 官方、xAI / Codex OAuth）按账号取额度
    let bound = match app {
        // xAI OAuth 卡在哪个应用下都按 xAI 账号取（同卡片），聚合成员也一样
        _ if provider.is_xai_oauth() => {
            xai_oauth_account_id(provider).map(TrayUsageSource::XaiAccount)
        }
        AppType::Codex => managed_codex_account_id(provider).map(TrayUsageSource::ManagedCodex),
        // 其他应用里的 Codex OAuth 卡（含聚合成员）按 ChatGPT 账号取，同卡片
        _ if provider.is_codex_oauth() => {
            codex_oauth_account_id(provider).map(TrayUsageSource::ManagedCodex)
        }
        AppType::GrokBuild => crate::services::provider::grok_direct::bound_account(provider)
            .map(TrayUsageSource::XaiAccount),
        _ => claude_bound_account_id(app, provider).map(TrayUsageSource::ClaudeAccount),
    };
    if let Some(source) = bound {
        // 同卡片：绑了账号的没保存开关时默认查，用户明确关掉才不查。
        let enabled = provider
            .meta
            .as_ref()
            .and_then(|meta| meta.usage_script.as_ref())
            .map(|script| script.enabled)
            .unwrap_or(true);
        return enabled.then_some(source);
    }
    // Codex OAuth 卡的额度只属于授权中心的 ChatGPT 账号，卡片也没有用量查询入口：一个账号都
    // 没有时不显示，不读所在应用的客户端订阅或脚本缓存。
    if provider.is_codex_oauth() && *app != AppType::Codex {
        return None;
    }
    // xAI OAuth 的额度属于 SuperGrok 账号，不是所在应用的客户端登录：授权中心里一个账号都没有
    // 时退回脚本路径，不读应用级订阅缓存。
    if provider_uses_official_subscription(provider) && !provider.is_xai_oauth() {
        return Some(TrayUsageSource::Subscription);
    }
    (has_usage_script_enabled(provider)
        && (!provider.has_official_category() || provider_uses_official_subscription(provider)))
    .then_some(TrayUsageSource::Script)
}

/// 这一路额度查询打的是不是官方账号的接口。托管 Codex、Claude 账号、客户端订阅都是；
/// 脚本路径里 GitHub Copilot 卡和官方订阅模板也是，其余脚本是第三方余额 / 套餐查询。
fn queries_official_account(source: &TrayUsageSource, provider: &Provider) -> bool {
    match source {
        TrayUsageSource::Script if provider.is_github_copilot() => true,
        TrayUsageSource::Script => usage_template(provider).is_some_and(|template| {
            template == TEMPLATE_TYPE_GITHUB_COPILOT
                || template == TEMPLATE_TYPE_OFFICIAL_SUBSCRIPTION
        }),
        _ => true,
    }
}

/// 托盘自己发起的额度查询能不能查这一家。「额度只手动查询」开着时不替官方账号查（托盘照常
/// 显示上次的缓存）；第三方余额脚本不是官方账号，照常刷新。
pub(crate) fn auto_refresh_allowed(
    source: &TrayUsageSource,
    provider: &Provider,
    official_manual_only: bool,
) -> bool {
    !official_manual_only || !queries_official_account(source, provider)
}

// ─── 缓存 ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CacheKey {
    /// 客户端自己登录的官方订阅（应用级）
    Subscription(AppType),
    /// 某个应用下某一家的用量脚本结果
    Script(AppType, String),
    Codex(String),
    Claude(String),
    Xai(String),
    Agy(String),
}

#[derive(Debug, Clone)]
enum Cached {
    Quota(SubscriptionQuota),
    Script(UsageResult),
}

fn cache_key(app: &AppType, provider_id: &str, source: &TrayUsageSource) -> CacheKey {
    match source {
        TrayUsageSource::ManagedCodex(id) => CacheKey::Codex(id.clone()),
        TrayUsageSource::ClaudeAccount(id) => CacheKey::Claude(id.clone()),
        TrayUsageSource::XaiAccount(id) => CacheKey::Xai(id.clone()),
        TrayUsageSource::AgyAccount(id) => CacheKey::Agy(id.clone()),
        TrayUsageSource::Subscription => CacheKey::Subscription(app.clone()),
        TrayUsageSource::Script => CacheKey::Script(app.clone(), provider_id.to_string()),
    }
}

/// 托盘的额度缓存（内存）。
#[derive(Default)]
pub(crate) struct UsageCache {
    entries: Mutex<HashMap<CacheKey, Cached>>,
}

static CACHE: LazyLock<UsageCache> = LazyLock::new(UsageCache::default);

impl UsageCache {
    fn put(&self, key: CacheKey, value: Cached) {
        lock(&self.entries).insert(key, value);
    }

    #[cfg(test)]
    pub(crate) fn put_quota(
        &self,
        app: &AppType,
        source: &TrayUsageSource,
        quota: SubscriptionQuota,
    ) {
        self.put(cache_key(app, "", source), Cached::Quota(quota));
    }

    #[cfg(test)]
    pub(crate) fn put_script(&self, app: &AppType, provider_id: &str, result: UsageResult) {
        self.put(
            CacheKey::Script(app.clone(), provider_id.to_string()),
            Cached::Script(result),
        );
    }

    fn view(&self, texts: &TrayTexts, key: &CacheKey) -> Option<QuotaView> {
        match lock(&self.entries).get(key)? {
            Cached::Quota(quota) => format_subscription_quota(texts, quota),
            Cached::Script(result) => format_script_result(texts, result),
        }
    }

    fn remove(&self, key: &CacheKey) {
        lock(&self.entries).remove(key);
    }
}

/// 在用的那家的额度。托管账号卡按账号取，缓存缺失时**不能**回落到应用级订阅缓存或供应商级
/// 脚本缓存（上游 #7267）。
pub(crate) fn usage_view(
    cache: &UsageCache,
    texts: &TrayTexts,
    app: &AppType,
    provider: &Provider,
) -> Option<QuotaView> {
    let source = tray_usage_source(app, provider);
    if !matches!(
        source,
        Some(TrayUsageSource::ManagedCodex(_) | TrayUsageSource::Subscription)
    ) {
        // 在用的不是客户端自己的订阅：应用级订阅缓存是别家留下的，不能沿用。
        cache.remove(&CacheKey::Subscription(app.clone()));
    }
    let Some(source) = source else {
        // 脚本关掉 / 删掉了：不再沿用旧结果。
        cache.remove(&CacheKey::Script(app.clone(), provider.id.clone()));
        return None;
    };
    cache.view(texts, &cache_key(app, &provider.id, &source))
}

/// 建模型时用：全局缓存里在用那家的额度。
pub(crate) fn current_view(
    texts: &TrayTexts,
    app: &AppType,
    provider: &Provider,
) -> Option<QuotaView> {
    usage_view(&CACHE, texts, app, provider)
}

// ─── 刷新 ─────────────────────────────────────────────────────────────────────

static LAST_REFRESH: Mutex<Option<Instant>> = Mutex::new(None);

/// 节流：距上次刷新不到 10 秒就跳过。
fn throttle_allows(now: Instant) -> bool {
    let mut last = lock(&LAST_REFRESH);
    if last.is_some_and(|at| now.duration_since(at) < MIN_REFRESH_INTERVAL) {
        return false;
    }
    *last = Some(now);
    true
}

/// 要查的：托盘里列出的、不是累加式的应用，在用的那家，且允许托盘自己查。
fn refresh_targets(state: &AppState) -> Vec<(AppType, String, TrayUsageSource)> {
    let settings = crate::settings::get_settings();
    let manual_only = settings.official_quota_manual_only;
    let mut targets = Vec::new();
    for app in super::collect::shown_tray_apps(&settings) {
        if app.spec().additive {
            continue;
        }
        let current = match crate::mode::current::provider_for(
            &state.db,
            &app,
            crate::mode::current::Purpose::InUse,
        ) {
            Ok(Some(id)) => id,
            Ok(None) => continue,
            Err(error) => {
                log::debug!("[Tray] 读取 {} 当前供应商失败: {error}", app.as_str());
                continue;
            }
        };
        let provider = match state.db.get_provider_by_id(&current, &app) {
            Ok(Some(provider)) => provider,
            Ok(None) => continue,
            Err(error) => {
                log::debug!("[Tray] 读取 {} 当前供应商失败: {error}", app.as_str());
                continue;
            }
        };
        if let Some(source) = tray_usage_source(&app, &provider)
            .filter(|source| auto_refresh_allowed(source, &provider, manual_only))
        {
            targets.push((app, provider.id, source));
        }
    }
    targets
}

/// 查一家；查不到（瞬时失败）时托管账号 / 订阅保留上次的结果，脚本记成失败。
async fn query_one(
    state: &AppState,
    app: AppType,
    provider_id: String,
    source: TrayUsageSource,
) -> Option<(CacheKey, Cached)> {
    let key = cache_key(&app, &provider_id, &source);
    let quota = match source {
        TrayUsageSource::ManagedCodex(account_id) => {
            crate::commands::get_codex_oauth_quota_internal(
                Some(account_id),
                &state.codex_oauth_state,
            )
            .await
        }
        TrayUsageSource::ClaudeAccount(account_id) => {
            crate::commands::get_claude_account_quota_internal(&account_id)
                .await
                .map(|quota| quota.quota)
        }
        TrayUsageSource::XaiAccount(account_id) => {
            crate::commands::get_xai_oauth_quota_internal(Some(account_id), &state.xai_oauth_state)
                .await
        }
        TrayUsageSource::AgyAccount(account_id) => {
            // 只有 agy 现在登着的号会真的起 agy 查；别的号读切走前最后一次的
            crate::commands::agy_quota(
                &crate::commands::agy_account_manager(),
                Some(&account_id),
                AGY_TRAY_QUOTA_REUSE,
                false,
            )
            .await
        }
        TrayUsageSource::Subscription => {
            crate::commands::get_subscription_quota_internal(
                app.as_str().to_string(),
                Some(&state.xai_oauth_state),
                false,
                None,
            )
            .await
        }
        TrayUsageSource::Script => {
            let result = crate::commands::query_provider_usage_internal(
                state,
                &state.copilot_auth_state,
                app.clone(),
                &provider_id,
            )
            .await
            .unwrap_or_else(|error| UsageResult {
                success: false,
                data: None,
                error: Some(error.to_string()),
            });
            return Some((key, Cached::Script(result)));
        }
    };
    match quota {
        Ok(quota) => Some((key, Cached::Quota(quota))),
        Err(error) => {
            log::debug!(
                "[Tray] 刷新 {} 供应商 {provider_id} 的额度失败: {error}",
                app.as_str()
            );
            None
        }
    }
}

/// 并行刷新各应用在用那家的额度，写进托盘缓存。10 秒节流；返回有没有拿到新结果（有就要
/// 改应用行标题）。
pub(crate) async fn refresh_all(state: AppState) -> bool {
    if !throttle_allows(Instant::now()) {
        return false;
    }
    let blocking_state = state.clone();
    let targets = match tokio::task::spawn_blocking(move || refresh_targets(&blocking_state)).await
    {
        Ok(targets) => targets,
        Err(error) => {
            log::debug!("[Tray] 读取要刷新额度的供应商失败: {error}");
            return false;
        }
    };
    let results = futures::future::join_all(
        targets
            .into_iter()
            .map(|(app, provider_id, source)| query_one(&state, app, provider_id, source)),
    )
    .await;
    let mut updated = false;
    for (key, value) in results.into_iter().flatten() {
        CACHE.put(key, value);
        updated = true;
    }
    updated
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
