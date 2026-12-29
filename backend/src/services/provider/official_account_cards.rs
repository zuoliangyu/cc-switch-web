//! 官方账号独立成卡（上游 e34b91cf 等）：授权中心里每个已保存的官方账号，在对应应用的供应商页
//! 各有一张卡。
//!
//! 支持的应用见 [`OFFICIAL_CARD_APPS`]。Kimi 的原生配置本来就一个账号一张卡，DeepSeek Harness
//! 只有一个原生账号，都不走这里。
//!
//! 和上游不同的地方（都是为了不动老用户的数据）：
//! - 账号表读不全时（文件损坏、被改名保留、Copilot 旧格式待迁移）只补认得出的卡，不隐藏卡、
//!   不移动直连指针：「列表里没有」这时不等于「账号被删了」，见 [`account_ids_on_disk`]。
//! - 刷新列表时不补写客户端文件：有没做完的写入就先不动指针。
//! - 正在用的卡（代理路由还指着它）不隐藏。
//! - 已有的卡没排过序时，新卡也不写排序号，免得插到它们前面。

use std::collections::HashSet;
use std::path::Path;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::app_config::AppType;
use crate::database::{official_seed_for_app, Database, OFFICIAL_ACCOUNT_CARD_INFIX};
use crate::error::AppError;
use crate::live::engine::DeviceStore;
use crate::mode::{current, operation, state as mode};
use crate::provider::{AuthBinding, AuthBindingSource, Provider, ProviderMeta, UsageScript};
use crate::store::AppState;

use super::{agy_direct, claude_official, codex_direct, copilot_direct, grok_direct};

/// Antigravity 没有官方种子，未绑号的「本机登录」官方卡用这个固定 ID。
const AGY_NATIVE_CARD_ID: &str = "agy-official";

/// 应用 → 授权中心里对应的官方账号类别。
pub(crate) const OFFICIAL_CARD_APPS: &[(AppType, &str)] = &[
    (AppType::Claude, claude_official::AUTH_PROVIDER),
    (AppType::Codex, "codex_oauth"),
    (AppType::GrokBuild, "xai_oauth"),
    (AppType::Agy, "agy_oauth"),
    (AppType::Copilot, copilot_direct::ACCOUNT_AUTH_PROVIDER),
    (AppType::WorkBuddy, "workbuddy_account"),
    (AppType::Codebuddy, "codebuddy_oauth"),
    (
        AppType::StepCode,
        crate::stepcode_config::OFFICIAL_AUTH_PROVIDER,
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfficialAccountEntry {
    pub id: String,
    pub login: String,
}

/// 这台电脑上保存的官方账号。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SavedAccounts {
    pub entries: Vec<OfficialAccountEntry>,
    /// 列表完整：不在 `entries` 里的账号确实不在这台电脑上。为假时只知道 `entries` 里的在，
    /// 别的说不准，不能据此隐藏卡或移动指针。
    pub complete: bool,
}

impl SavedAccounts {
    /// 这个账号在这台电脑上；列表不完整时按「在」处理。
    pub(crate) fn may_be_local(&self, account_id: &str) -> bool {
        !self.complete
            || self
                .entries
                .iter()
                .any(|account| account.id.trim() == account_id)
    }
}

pub(crate) fn auth_provider_for_app(app: &AppType) -> Option<&'static str> {
    OFFICIAL_CARD_APPS
        .iter()
        .find(|(candidate, _)| candidate == app)
        .map(|(_, provider)| *provider)
}

/// [`auth_provider_for_app`] 的反查。
pub(crate) fn app_for_auth_provider(auth_provider: &str) -> Option<AppType> {
    OFFICIAL_CARD_APPS
        .iter()
        .find(|(_, provider)| *provider == auth_provider)
        .map(|(app, _)| app.clone())
}

// ─── 账号表读得全不全 ─────────────────────────────────────────────────────────

fn store_filename(app: &AppType) -> Option<&'static str> {
    Some(match app {
        AppType::Claude => crate::services::claude_account::STORE_FILENAME,
        AppType::Codex => "codex_oauth_auth.json",
        AppType::GrokBuild => "xai_oauth_auth.json",
        AppType::Agy => crate::services::agy_account::STORE_FILENAME,
        AppType::Copilot => "copilot_auth.json",
        AppType::WorkBuddy => crate::services::workbuddy_account::STORE_FILENAME,
        AppType::Codebuddy => crate::services::codebuddy_account::STORE_FILENAME,
        AppType::StepCode => crate::services::stepcode_account::STORE_FILENAME,
        _ => return None,
    })
}

/// 磁盘上的账号表里有哪些账号；说不准时为 `None`。
///
/// 账号管理器读文件失败时都按空表继续（Codex / Copilot / xAI 只记警告；其余的把坏文件改名成
/// `<文件名>.unreadable-<毫秒>` 留着），内存里看不出「没有账号」和「没读出来」的区别，所以
/// 另外看文件：
/// - 没有文件（或表是空的）、也没有改名保留的坏文件：确实没有账号；
/// - 读不了、解析不了、没有 `accounts`（含 Copilot 待迁移的旧格式）：说不准；
/// - 表是空的，但旁边有改名保留的坏文件：说不准。之后又登录过账号（表不空了）就以新表为准，
///   不然那个坏文件会让早就不在的账号卡一直显示着。
///
/// 只看账号 ID，不读凭据内容。
pub(crate) fn account_ids_on_disk(data_dir: &Path, app: &AppType) -> Option<HashSet<String>> {
    #[derive(Deserialize)]
    struct StoreIds {
        accounts: std::collections::HashMap<String, serde::de::IgnoredAny>,
    }

    let filename = store_filename(app)?;
    let ids: HashSet<String> = match std::fs::read(data_dir.join(filename)) {
        Ok(bytes) => serde_json::from_slice::<StoreIds>(&bytes)
            .ok()?
            .accounts
            .into_keys()
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => HashSet::new(),
        Err(_) => return None,
    };
    (!ids.is_empty() || !has_set_aside_store(data_dir, filename)).then_some(ids)
}

/// 有没有 `config::load_json_or_set_aside` 改名保留的坏文件。目录列不出来时按有处理
/// （目录不存在除外：那就是还没存过任何东西）。
fn has_set_aside_store(data_dir: &Path, filename: &str) -> bool {
    let prefix = format!("{filename}.unreadable-");
    match std::fs::read_dir(data_dir) {
        Ok(entries) => entries
            .into_iter()
            .any(|entry| entry.is_ok_and(|e| e.file_name().to_string_lossy().starts_with(&prefix))),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

/// 管理器给出的账号，加上「列表完不完整」：磁盘上的账号管理器都认得才算完整。
pub(crate) fn saved_accounts(
    data_dir: &Path,
    app: &AppType,
    entries: Vec<OfficialAccountEntry>,
) -> SavedAccounts {
    let complete = account_ids_on_disk(data_dir, app).is_some_and(|ids| {
        ids.iter()
            .all(|id| entries.iter().any(|entry| entry.id == *id))
    });
    if !complete {
        // 每次刷新列表都会走到，管理器加载失败时已经打过警告
        log::debug!("[OfficialAccountCards] {app} 的账号列表读不完整，不隐藏卡片、不改当前供应商");
    }
    SavedAccounts { entries, complete }
}

// ─── 卡片身份 ─────────────────────────────────────────────────────────────────

/// 自动建的账号卡的固定 ID：同一个账号在每台电脑上都一样，云同步后不会重复。
pub(crate) fn official_account_card_id(app: &AppType, account_id: &str) -> String {
    let digest = Sha256::digest(account_id.trim().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{}{OFFICIAL_ACCOUNT_CARD_INFIX}{hex}", app.as_str())
}

pub(crate) fn is_official_for_app(app: &AppType, provider: &Provider) -> bool {
    match app {
        AppType::Claude => claude_official::is_official(provider),
        AppType::Codex => codex_direct::is_official(provider),
        AppType::GrokBuild => grok_direct::is_official(provider),
        AppType::Agy => agy_direct::is_official(provider),
        AppType::Copilot => copilot_direct::is_official(provider),
        AppType::WorkBuddy => crate::workbuddy_config::is_official_provider(provider),
        AppType::Codebuddy => crate::codebuddy_config::is_official_provider(provider),
        AppType::StepCode => crate::stepcode_config::is_official_provider(provider),
        _ => false,
    }
}

/// 官方卡绑定的授权中心账号；没绑、绑的是空串、或不是官方卡时为 `None`。
pub(crate) fn bound_official_account_id(app: &AppType, provider: &Provider) -> Option<String> {
    let auth_provider = auth_provider_for_app(app)?;
    if !is_official_for_app(app, provider) {
        return None;
    }
    provider
        .meta
        .as_ref()?
        .managed_account_id_for(auth_provider)
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

/// 这一行是 CC Switch 自己补的官方卡，不是用户加的供应商：从客户端导入现有配置时不能因为有它
/// 就跳过。`claude-official`、`codex-official` 这类 ID 用户从预设添加时也会用到，仍算用户的。
pub(crate) fn is_generated_card(app: &AppType, provider: &Provider) -> bool {
    is_official_for_app(app, provider)
        && (crate::database::is_official_account_card_id(app, &provider.id)
            || (*app == AppType::Agy && provider.id == AGY_NATIVE_CARD_ID))
}

/// 已绑账号的官方卡不能改绑、解绑，也不能改成别的卡；升级前没绑账号的旧卡可以绑一次。
pub(crate) fn ensure_official_binding_unchanged(
    app: &AppType,
    existing: Option<&Provider>,
    incoming: &Provider,
) -> Result<(), AppError> {
    let Some(bound) = existing.and_then(|existing| bound_official_account_id(app, existing)) else {
        return Ok(());
    };
    if bound_official_account_id(app, incoming).as_deref() == Some(bound.as_str()) {
        return Ok(());
    }
    Err(AppError::localized(
        "provider.official.bindingImmutable",
        "官方登录卡片不支持切换账号，请在授权中心管理账号",
        "To switch accounts, select another official account card or manage accounts in the Authorization Center",
    ))
}

pub(crate) fn ensure_card_deletable(app: &AppType, provider: &Provider) -> Result<(), AppError> {
    if bound_official_account_id(app, provider).is_some() {
        return Err(AppError::localized(
            "provider.official.managedInAuthCenter",
            "官方账号卡在授权中心添加和删除",
            "Add and delete official accounts in the Authorization Center",
        ));
    }
    Ok(())
}

// ─── 建卡 ─────────────────────────────────────────────────────────────────────

fn native_card_id(app: &AppType) -> &'static str {
    official_seed_for_app(app).map_or(AGY_NATIVE_CARD_ID, |seed| seed.id)
}

fn build_official_card(
    app: &AppType,
    card_id: String,
    account: Option<&OfficialAccountEntry>,
    sort_index: Option<usize>,
    created_at: i64,
) -> Provider {
    let login = account
        .map(|account| match account.login.trim() {
            "" => account.id.trim(),
            login => login,
        })
        .unwrap_or_default();
    let suffix = account.map(|_| format!(" ({login})")).unwrap_or_default();

    // Antigravity 和 Gemini 用同一家的配置格式与图标
    let seed = official_seed_for_app(match app {
        AppType::Agy => &AppType::Gemini,
        other => other,
    });
    let mut provider = match (app, seed) {
        (AppType::Copilot, _) => {
            let mut card = Provider::with_id(
                card_id,
                format!("GitHub Copilot{suffix}"),
                json!({ "env": {} }),
                Some("https://github.com/features/copilot/cli".to_string()),
            );
            card.icon = Some("githubcopilot".to_string());
            card.icon_color = Some("currentColor".to_string());
            card
        }
        (AppType::WorkBuddy, _) => {
            let mut card = Provider::with_id(card_id, login.to_string(), json!({}), None);
            card.icon = Some("workbuddy".to_string());
            card
        }
        (AppType::Codebuddy, _) => {
            let mut card = Provider::with_id(
                card_id,
                login.to_string(),
                json!({}),
                Some("https://www.codebuddy.ai".to_string()),
            );
            card.icon = Some("codebuddy".to_string());
            card
        }
        (AppType::StepCode, _) => {
            let mut card = Provider::with_id(
                card_id,
                login.to_string(),
                json!({}),
                Some("https://platform.stepfun.com".to_string()),
            );
            card.icon = Some("stepfun".to_string());
            card
        }
        (_, Some(seed)) => {
            let name = if *app == AppType::Agy {
                "Antigravity"
            } else {
                seed.name
            };
            let settings: Value =
                serde_json::from_str(seed.settings_config_json).expect("valid official seed JSON");
            let mut card = Provider::with_id(
                card_id,
                format!("{name}{suffix}"),
                settings,
                Some(seed.website_url.to_string()),
            );
            card.icon = Some(seed.icon.to_string());
            card.icon_color = Some(seed.icon_color.to_string());
            card
        }
        _ => unreachable!("unsupported app in build_official_card"),
    };

    provider.category = Some("official".to_string());
    provider.sort_index = sort_index;
    provider.created_at = Some(created_at);
    provider.meta = Some(ProviderMeta {
        common_config_enabled: matches!(app, AppType::Claude | AppType::Codex).then_some(true),
        usage_script: (*app == AppType::Agy).then(|| UsageScript {
            enabled: true,
            language: "javascript".to_string(),
            code: String::new(),
            timeout: None,
            api_key: None,
            base_url: None,
            access_token: None,
            user_id: None,
            template_type: Some("official_subscription".to_string()),
            coding_plan_provider: None,
            auto_query_interval: None,
        }),
        live_config_managed: app.spec().additive.then_some(false),
        auth_binding: account.map(|account| AuthBinding {
            source: AuthBindingSource::ManagedAccount,
            auth_provider: auth_provider_for_app(app).map(str::to_owned),
            account_id: Some(account.id.trim().to_string()),
        }),
        ..Default::default()
    });
    provider
}

/// 给还没有卡的账号各补一张，返回补了几张。已有的卡（含用户改过名、备注、手动绑定的）一律
/// 不动；读不出来的行只占住它的 ID。调用方从读账号到建卡都要拿着这个应用的切换锁。
pub(crate) fn sync_app_cards(
    db: &Database,
    app: &AppType,
    accounts: &[OfficialAccountEntry],
) -> Result<usize, AppError> {
    if accounts.is_empty() || auth_provider_for_app(app).is_none() {
        return Ok(0);
    }
    let rows = db.get_provider_rows(app)?;
    let mut covered: HashSet<String> = rows
        .readable
        .values()
        .filter_map(|provider| bound_official_account_id(app, provider))
        .collect();
    let mut taken: HashSet<String> = rows.readable.keys().cloned().collect();
    taken.extend(rows.unreadable.into_iter().map(|entry| entry.id));

    let now = chrono::Utc::now().timestamp_millis();
    let mut created = 0usize;
    for account in accounts {
        let account_id = account.id.trim();
        let card_id = official_account_card_id(app, account_id);
        if account_id.is_empty() || covered.contains(account_id) || taken.contains(&card_id) {
            continue;
        }
        let card = build_official_card(
            app,
            card_id.clone(),
            Some(account),
            db.next_sort_index_for_app(app)?,
            // 一起补的几张按账号顺序排
            now + created as i64,
        );
        db.save_provider(app, &card)?;
        covered.insert(account_id.to_string());
        taken.insert(card_id);
        created += 1;
    }
    Ok(created)
}

/// 这个应用未绑账号的「本机登录」官方卡，没有就建一张。
pub(crate) fn native_login_card(
    db: &Database,
    app: &AppType,
    providers: &mut IndexMap<String, Provider>,
) -> Result<Provider, AppError> {
    let native_id = native_card_id(app);
    if let Some(card) = providers
        .get(native_id)
        .into_iter()
        .chain(providers.values())
        .find(|card| {
            is_official_for_app(app, card)
                && bound_official_account_id(app, card).is_none()
                && (*app != AppType::Codex
                    || crate::proxy::providers::is_codex_official_provider(card))
        })
    {
        return Ok(card.clone());
    }
    let id = if db.provider_exists(native_id, app)? {
        uuid::Uuid::new_v4().to_string()
    } else {
        native_id.to_owned()
    };
    let card = build_official_card(
        app,
        id,
        None,
        db.next_sort_index_for_app(app)?,
        chrono::Utc::now().timestamp_millis(),
    );
    db.save_provider(app, &card)?;
    providers.insert(card.id.clone(), card.clone());
    Ok(card)
}

/// Antigravity 的第三方卡在用时，`config.json` 里的网关让 agy 不登录 Google，授权中心也就加不了
/// 账号，没有账号卡可以切回去（上游 #10539）。所以有第三方卡、又没有看得见的官方卡时，补一张
/// 未绑账号的本机登录卡当退路。`is_local`：绑定的账号在不在这台电脑上（不在的卡是隐藏的）。
/// 调用方拿着 agy 的切换锁。返回有没有补。
pub(crate) fn ensure_agy_native_login_card(
    db: &Database,
    is_local: impl Fn(&str) -> bool,
) -> Result<bool, AppError> {
    let app = AppType::Agy;
    let rows = db.get_provider_rows(&app)?;
    // 有读不出来的行：说不准它是不是官方卡，不补
    if !rows.unreadable.is_empty() {
        return Ok(false);
    }
    let mut providers = rows.readable;
    let has_visible_official = providers.values().any(|card| {
        agy_direct::is_official(card)
            && bound_official_account_id(&app, card).is_none_or(|id| is_local(&id))
    });
    let has_third_party = providers
        .values()
        .any(|card| !agy_direct::is_official(card));
    if has_visible_official || !has_third_party {
        return Ok(false);
    }
    let card = native_login_card(db, &app, &mut providers)?;
    log::info!(
        "[OfficialAccountCards] Antigravity 只有第三方卡，补一张本机登录官方卡 {}",
        card.id
    );
    Ok(true)
}

// ─── 直连指针 ─────────────────────────────────────────────────────────────────

/// 直连指针指着的卡，绑的账号已经不在这台电脑上：这张卡会被隐藏，页面上就没有「当前」了。把
/// 指针移到本机登录卡。不改写客户端文件——隐藏的也是官方卡，客户端本来就在用自己的登录。
///
/// 账号列表不完整、或有没做完的写入时什么都不做。返回指针有没有动。
pub(crate) fn release_hidden_current(
    db: &Database,
    app: &AppType,
    accounts: &SavedAccounts,
) -> Result<bool, AppError> {
    if !accounts.complete
        || app.spec().additive
        || auth_provider_for_app(app).is_none()
        || operation::has_pending(app.as_str())
    {
        return Ok(false);
    }
    let Some(direct) = current::provider_for(db, app, current::Purpose::Direct)? else {
        return Ok(false);
    };
    let mut providers = db.get_provider_rows(app)?.readable;
    let hidden = providers
        .get(&direct)
        .and_then(|card| bound_official_account_id(app, card))
        .is_some_and(|account_id| !accounts.may_be_local(&account_id));
    if !hidden {
        return Ok(false);
    }
    let native = native_login_card(db, app, &mut providers)?;
    commit_pointer(db, app, &native.id)?;
    log::info!(
        "[OfficialAccountCards] {app} 当前卡 {direct} 绑定的账号已不在本机，改指向 {}",
        native.id
    );
    Ok(true)
}

/// 只改直连指针，不写客户端文件。
fn commit_pointer(db: &Database, app: &AppType, id: &str) -> Result<(), AppError> {
    operation::commit_target(
        db,
        &DeviceStore::for_device(),
        app.as_str(),
        &mode::PendingTarget::pointer(Some(id.to_string())),
    )
}

/// 把 Antigravity 的直连指针对齐到 agy 当前登录的账号对应的卡（只改指针）。
///
/// - 没有指针、或指针指着别的账号的卡：对齐；
/// - 指着未绑账号的本机登录卡：只有 `adopt_unbound`（用户刚登录或刚收录）时才动，平时刷新
///   不改掉用户特意选的它；
/// - 路由模式、第三方网关在用、指着第三方卡、不知道当前账号、有没做完的写入：不动。
///
/// `preferred_card_id` 是绑了这个账号的卡时优先选它（从某张卡打开终端），否则先选自动建的那张。
/// 调用方拿着 agy 的切换锁。返回指针有没有变。
pub(crate) fn reconcile_agy_official_current(
    db: &Database,
    current_account_id: Option<&str>,
    preferred_card_id: Option<&str>,
    adopt_unbound: bool,
) -> Result<bool, AppError> {
    let app = AppType::Agy;
    let Some(account_id) = current_account_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Ok(false);
    };
    if operation::has_pending(app.as_str())
        || current::is_proxy(&app)
        || crate::agy_config::live_gateway_enabled()
    {
        return Ok(false);
    }
    let rows = db.get_provider_rows(&app)?;
    let direct_id = current::provider_for(db, &app, current::Purpose::Direct)?;
    // 当前卡读不出来：不知道它是什么，不替用户换掉
    if rows
        .unreadable
        .iter()
        .any(|entry| Some(&entry.id) == direct_id.as_ref())
    {
        return Ok(false);
    }
    let providers = rows.readable;
    if let Some(card) = direct_id.as_deref().and_then(|id| providers.get(id)) {
        if !agy_direct::is_official(card) {
            return Ok(false);
        }
        match bound_official_account_id(&app, card) {
            Some(bound)
                if bound == account_id
                    && preferred_card_id.is_none_or(|preferred| preferred == card.id) =>
            {
                return Ok(false);
            }
            None if !adopt_unbound => return Ok(false),
            _ => {}
        }
    }
    let matches_account =
        |card: &&Provider| bound_official_account_id(&app, card).as_deref() == Some(account_id);
    let Some(target) = preferred_card_id
        .and_then(|id| providers.get(id))
        .filter(matches_account)
        .or_else(|| {
            providers
                .get(&official_account_card_id(&app, account_id))
                .filter(matches_account)
        })
        .or_else(|| providers.values().find(matches_account))
    else {
        return Ok(false);
    };
    if direct_id.as_deref() == Some(target.id.as_str()) {
        return Ok(false);
    }
    commit_pointer(db, &app, &target.id)?;
    log::info!(
        "[OfficialAccountCards] Antigravity 直连指针对齐到当前登录账号的卡 {}",
        target.id
    );
    Ok(true)
}

/// 拿 agy 的切换锁再对齐（会阻塞，在阻塞线程里调）。不动用户特意选的本机登录卡。
pub(crate) fn sync_agy_official_current_for_account(
    state: &AppState,
    account_id: &str,
    preferred_card_id: Option<&str>,
) -> Result<bool, AppError> {
    let _guard = futures::executor::block_on(
        state
            .proxy_service
            .lock_switch_for_app(AppType::Agy.as_str()),
    );
    reconcile_agy_official_current(&state.db, Some(account_id), preferred_card_id, false)
}

// ─── 删账号、隐藏 ─────────────────────────────────────────────────────────────

/// 删账号之前：把指着它的卡的直连指针、代理路由移到本机登录卡，再让这些卡退出聚合名单。返回
/// 账号删掉后要一起删的卡。
///
/// 会写客户端文件（切到本机登录卡），在阻塞线程里调。调用方按「模式服务锁 → 应用切换锁」的
/// 顺序拿着两把锁，直到账号和这些行都删完。
pub(crate) fn prepare_account_card_removal(
    state: &AppState,
    app: &AppType,
    account_id: &str,
) -> Result<Vec<String>, AppError> {
    let db = &state.db;
    let mut providers = db.get_provider_rows(app)?.readable;
    let removed: Vec<String> = providers
        .values()
        .filter(|card| bound_official_account_id(app, card).as_deref() == Some(account_id))
        .map(|card| card.id.clone())
        .collect();
    if removed.is_empty() || app.spec().additive {
        return Ok(removed);
    }

    let store = DeviceStore::for_device();
    let direct = current::provider_for(db, app, current::Purpose::Direct)?;
    let mode = mode::mode_state(&store, app.as_str())?;
    let replace_direct = direct.as_ref().is_some_and(|id| removed.contains(id));
    let replace_route = mode
        .proxy_route
        .as_ref()
        .is_some_and(|id| removed.contains(id));
    if replace_direct || replace_route {
        let native = native_login_card(db, app, &mut providers)?;
        if replace_direct {
            if mode.is_proxy() && mode.attached {
                // 客户端文件归代理：只改退出代理后回到哪张卡
                commit_pointer(db, app, &native.id)?;
            } else if *app == AppType::Agy {
                let previous = direct.as_ref().and_then(|id| providers.get(id));
                agy_direct::switch_to(db, previous, &native)?;
            } else {
                super::ProviderService::switch_normal(state, app.clone(), &native.id, &providers)?;
            }
        }
        if replace_route {
            futures::executor::block_on(
                crate::mode::controller::replace_removed_account_route_locked(state, app, &native),
            )?;
        }
    }
    let stack = mode::stack(&store, app.as_str())?;
    for id in removed.iter().filter(|id| stack.is_member(id)) {
        futures::executor::block_on(crate::mode::controller::set_stack_member_locked(
            state, app, id, false,
        ))?;
    }
    Ok(removed)
}

/// 隐藏绑定的账号不在这台电脑上的官方卡（行还在库里，照常云同步）。没绑账号的卡不受影响；
/// 正在用的那张（`in_use`）也不隐藏。
pub(crate) fn retain_local_accounts(
    providers: &mut IndexMap<String, Provider>,
    app: &AppType,
    in_use: Option<&str>,
    is_local: impl Fn(&str) -> bool,
) {
    providers.retain(|id, provider| {
        in_use == Some(id.as_str())
            || bound_official_account_id(app, provider).is_none_or(|account| is_local(&account))
    });
}

#[cfg(test)]
#[path = "official_account_cards_tests.rs"]
mod tests;
