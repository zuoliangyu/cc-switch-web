//! Antigravity 的切换：第三方卡写成 Enterprise Gateway（`~/.gemini/config/config.json` 顶层的
//! `gateway` / `models`），官方卡清掉网关块回到 agy 自己的 Google 登录。CLI 和桌面版读同一个
//! 文件，桌面版只在启动时读，切换后要重启。规则同 Claude Code：只替换关键字段和独有字段，
//! 文件里其余内容（插件、sidecars、用户设置）不碰，不回填（见 `live::project::agy`）。
//!
//! 「打开终端」仍然可用：当前卡直接跟随文件，非当前的 Key 卡经环境变量按字段覆盖文件。

use serde_json::{json, Value};

use crate::agy_config;
use crate::app_config::AppType;
use crate::database::Database;
use crate::error::AppError;
use crate::live::engine::LiveFile;
use crate::live::patch::LivePatch;
use crate::live::project::agy::{
    direct_patch, AgyProjection, EFFORT_LEVELS, WIRE_GENAI, WIRE_OPENAI,
};
use crate::mode::operation::{AppWrite, FileChange, OperationReport};
use crate::mode::state::{op, PendingTarget};
use crate::provider::Provider;
use crate::services::agy_account::AgyAccountManager;
use crate::store::AppState;

use super::agy_editor::{self, AgyEdits, ConfigWrite};
use super::claude_editor::EditorSave;
use super::official_account_cards::{self, OfficialAccountEntry};
use super::{ProviderService, SwitchResult};

fn app() -> &'static str {
    AppType::Agy.as_str()
}

/// `~/.gemini/config/config.json`。网关块里有 Key，按 0600 写（agy 自己也是 0600）。
pub(crate) fn config_file() -> LiveFile {
    LiveFile::private(agy_config::gateway_config_path())
}

/// 与切换、列表刷新互斥（上游 `lock_native_provider_operations`）。
fn lock_operations(state: &AppState) -> tokio::sync::OwnedMutexGuard<()> {
    futures::executor::block_on(state.proxy_service.lock_switch_for_app(app()))
}

pub(crate) fn is_official(provider: &Provider) -> bool {
    // Provider names are user editable and must never silently select OAuth.
    provider.has_official_category()
        || provider
            .meta
            .as_ref()
            .and_then(|meta| meta.partner_promotion_key.as_deref())
            == Some("google-official")
}

pub(crate) fn bound_account_id(provider: &Provider) -> Option<String> {
    if !is_official(provider) {
        return None;
    }
    provider
        .meta
        .as_ref()?
        .managed_account_id_for("agy_oauth")
        .filter(|id| !id.trim().is_empty())
}

/// 保存卡片。存的是当前卡时按新行重新投影 `config.json`（官方卡换了绑定账号时先换登录）；
/// 还没有当前卡时（第一张卡）把它设成当前，和 Claude Code 新增第一个供应商一样。非当前卡
/// 只存行，不碰文件和登录。换登录或写文件失败时把这一行恢复成保存前的样子（新卡则删掉）。
///
/// `editor` 有值时（编辑器底部显示了 `config.json`）先拆开：行去掉显示用的 `config.json`，
/// 用户改过的全局设置写进 live；是当前卡时和关键字段在同一次写入里提交。
pub(crate) fn save_from_editor(
    state: &AppState,
    accounts: &AgyAccountManager,
    provider: Provider,
    editor: Option<EditorSave>,
) -> Result<bool, AppError> {
    let card = provider.clone();
    let saved = save_row(state, accounts, provider, editor)?;
    if !is_official(&card) {
        let entries = futures::executor::block_on(accounts.list())
            .into_iter()
            .map(|account| OfficialAccountEntry {
                login: account.label(),
                id: account.id,
            })
            .collect();
        let local = official_account_cards::saved_accounts(
            &crate::config::get_app_config_dir(),
            &AppType::Agy,
            entries,
        );
        let _guard = lock_operations(state);
        ensure_way_back(state, &card, |id| local.may_be_local(id));
    }
    Ok(saved)
}

/// 存了第三方卡之后备好回官方的那张卡（上游 #10539）。补卡失败不影响这次保存，下次刷新列表再补。
/// 调用方拿着 agy 的切换锁。
pub(super) fn ensure_way_back(state: &AppState, saved: &Provider, is_local: impl Fn(&str) -> bool) {
    if is_official(saved) {
        return;
    }
    if let Err(error) = official_account_cards::ensure_agy_native_login_card(&state.db, is_local) {
        log::warn!("[AgyDirect] 补本机登录官方卡失败: {error}");
    }
}

fn save_row(
    state: &AppState,
    accounts: &AgyAccountManager,
    mut provider: Provider,
    editor: Option<EditorSave>,
) -> Result<bool, AppError> {
    let app = AppType::Agy;
    let edits = match editor {
        Some(editor) => {
            let plan =
                agy_editor::plan_save(&provider.settings_config, &editor.base, editor.on_conflict)?;
            provider.settings_config = plan.row_settings;
            plan.edits
        }
        None => {
            provider.settings_config = agy_editor::strip_live_config(&provider.settings_config);
            AgyEdits::default()
        }
    };
    let _guard = lock_operations(state);
    ProviderService::validate_provider_settings(&app, &provider)?;
    // 写文件前先校验，不合法的行连库都不进。
    let projected = projection(&provider)?;
    let previous = state.db.get_provider_by_id(&provider.id, &app)?;
    official_account_cards::ensure_official_binding_unchanged(&app, previous.as_ref(), &provider)?;
    let binding_changed =
        bound_account_id(&provider) != previous.as_ref().and_then(bound_account_id);
    // 上面的原生锁就是切换锁，这里只补完上一次没做完的写入。补完可能改变直连指针，所以要在
    // 判断这张卡是不是当前卡之前做，免得改旧卡时把新卡的网关盖掉。
    crate::mode::controller::settle_locked(state, &app)?;
    let current =
        crate::mode::current::provider_for(&state.db, &app, crate::mode::current::Purpose::Direct)?;
    let is_current = current.as_deref() == Some(provider.id.as_str());
    // 路由模式下 config.json 是代理契约：直连投影不能写进去。只存行、写全局设置；这张卡是路由
    // 那家时按新行重算契约（契约没变就不碰文件）。直连那张官方卡换了绑定账号照样换登录：
    // 网关在用时登录不生效，退出路由后就是它。
    if crate::mode::current::is_proxy(&app) {
        // 路由那家改成不能路由的样子时先拒绝，不要等编辑器的全局设置写进去了才失败。
        if let Err(error) = crate::mode::controller::validate_agy_route(&provider, &projected) {
            let mode = crate::mode::current::mode_state(&app);
            if mode.attached && mode.proxy_route.as_deref() == Some(provider.id.as_str()) {
                return Err(error);
            }
        }
        state.db.save_provider(&app, &provider)?;
        let written = (|| {
            if binding_changed && is_current {
                futures::executor::block_on(switch_to_bound_account(accounts, &provider))?;
            }
            write_edits(&state.db, &edits)?;
            // 按新行重算契约（路由那家或聚合成员改了才会变；契约没变不碰文件）
            futures::executor::block_on(crate::mode::controller::reapply_after_save_locked(
                state, &app, None,
            ))
            .map(|_| ())
        })();
        return keep_row_if_written(state, &provider.id, previous.as_ref(), written);
    }
    if !is_current && current.is_some() {
        state.db.save_provider(&app, &provider)?;
        let written = write_edits(&state.db, &edits);
        return keep_row_if_written(state, &provider.id, previous.as_ref(), written);
    }

    state.db.save_provider(&app, &provider)?;
    let written = (|| {
        if binding_changed {
            futures::executor::block_on(switch_to_bound_account(accounts, &provider))?;
        }
        if is_current {
            write_with_edits(&state.db, previous.as_ref(), &provider, None, &edits)?;
        } else {
            write_with_edits(&state.db, None, &provider, Some(&provider.id), &edits)?;
        }
        Ok::<(), AppError>(())
    })();
    keep_row_if_written(state, &provider.id, previous.as_ref(), written)
}

/// 写文件（或换登录）失败时把这一行恢复成保存前的样子（新卡则删掉），不留下与 live
/// 不一致的行（上游 `ProviderService::keep_row_if_written`）。文件已经开始发布、只是没落定的
/// 不恢复：下次操作或启动时会补完到新行。恢复不了时连同原因一起报错，新内容仍在库里。
fn keep_row_if_written(
    state: &AppState,
    id: &str,
    previous: Option<&Provider>,
    written: Result<(), AppError>,
) -> Result<bool, AppError> {
    let Err(error) = written else {
        return Ok(true);
    };
    let app = AppType::Agy;
    let store = crate::live::engine::DeviceStore::for_device();
    if matches!(
        crate::mode::operation::pending_published(&store, app.as_str()),
        Ok(Some(true))
    ) {
        return Err(error);
    }
    let rollback = match previous {
        Some(previous) => state.db.save_provider(&app, previous),
        None => state.db.delete_provider(&app, id),
    };
    let Err(rollback) = rollback else {
        return Err(error);
    };
    log::error!("恢复 agy 供应商 '{id}' 失败: {rollback}");
    Err(AppError::localized(
        "agy.save.rollback_failed",
        format!("保存失败：{error}。恢复保存前的内容也失败了：{rollback}。这张卡里现在是新内容，但没有写进 Antigravity 的配置，请排查后重新保存"),
        format!("Save failed: {error}. Restoring the previous card also failed: {rollback}. The card now holds the new content, but it was not written to Antigravity's config. Fix the cause and save again."),
    ))
}

/// 切到 `id`（供应商列表的「启用」）。官方卡绑了授权中心账号时，先换 agy 的登录（`accounts`
/// 为 `None` 的调用方只换文件）：登录换不过去就整个不切，指针和文件都不动。调用方持有
/// agy 的切换锁。
pub(crate) fn switch(
    state: &AppState,
    accounts: Option<&AgyAccountManager>,
    id: &str,
) -> Result<SwitchResult, AppError> {
    let app = AppType::Agy;
    let target = state
        .db
        .get_provider_by_id(id, &app)?
        .ok_or_else(|| AppError::Message(format!("供应商 {id} 不存在")))?;
    projection(&target)?;
    // 切换和进入 / 退出路由都会改 config.json 和指针：调用方持有的原生锁就是这个应用的切换锁
    // （不可重入，不能再拿），补完上一次没做完的写入之后再读模式（同 `ProviderService::switch`）。
    crate::mode::controller::settle_locked(state, &app)?;
    if crate::mode::current::is_proxy(&app) {
        return switch_route(state, &target);
    }
    if let Some(accounts) = accounts {
        futures::executor::block_on(switch_to_bound_account(accounts, &target))?;
    }
    let previous =
        crate::mode::current::provider_for(&state.db, &app, crate::mode::current::Purpose::Direct)?
            .filter(|current| current != id)
            .map(|current| state.db.get_provider_by_id(&current, &app))
            .transpose()
            .unwrap_or_else(|error| {
                // 上一家读不出来就和它不在库里一样处理：只少删它带进来的独有字段。
                log::warn!("读取 Antigravity 当前供应商失败，按没有上一家处理: {error}");
                None
            })
            .flatten();
    log::info!(
        "[SWITCH] agy 直连：{} → {id}，写 config.json",
        previous.as_ref().map_or("（无）", |row| row.id.as_str())
    );
    switch_to(&state.db, previous.as_ref().or(Some(&target)), &target)?;
    Ok(SwitchResult::default())
}

/// 不换登录的切换（`ProviderService::switch`、深链等）：拿着 agy 的切换锁只换文件。
pub(crate) fn switch_without_login(state: &AppState, id: &str) -> Result<SwitchResult, AppError> {
    let _guard = lock_operations(state);
    switch(state, None, id)
}

/// 路由模式下的「切换」：只换路由，直连指针和登录都不动。契约没变（同协议，openai 下模型表
/// 也一样）就不碰 config.json，CLI 和正在跑的桌面版下一个请求就发往新的那家。调用方持有
/// 这个应用的切换锁。
fn switch_route(state: &AppState, target: &Provider) -> Result<SwitchResult, AppError> {
    let app = AppType::Agy;
    if is_official(target) {
        return Err(AppError::localized(
            "switch.official_blocked_by_proxy",
            "路由模式下不能切换到官方供应商，使用代理访问官方 API 可能导致账号被封禁。请先退出路由模式，或选择第三方供应商。",
            "Cannot switch to an official provider in routing mode. Using a proxy with official APIs may cause account bans.",
        ));
    }
    log::info!(
        "[SWITCH] agy 路由模式：路由 {} → {}",
        crate::mode::current::mode_state(&app)
            .proxy_route
            .as_deref()
            .unwrap_or("（无）"),
        target.id
    );
    let route = futures::executor::block_on(crate::mode::controller::switch_route_locked(
        state, &app, target,
    ))?;
    Ok(SwitchResult {
        route: Some(route),
        ..Default::default()
    })
}

/// 命令层的切换：拿着 agy 的切换锁，官方卡先换授权中心绑定的账号。
pub(crate) fn switch_with_login(
    state: &AppState,
    accounts: &AgyAccountManager,
    id: &str,
) -> Result<SwitchResult, AppError> {
    crate::scope::require_enabled(&AppType::Agy)?;
    let _guard = lock_operations(state);
    switch(state, Some(accounts), id)
}

/// 授权中心切号：换 agy 的登录，同时切到这个账号的官方卡，退掉可能开着的第三方网关——只换
/// 登录、网关还开着的话，agy 照样走网关。路由 / 聚合模式下报错，什么都不改。返回当前供应商有没有
/// 跟着变。
pub(crate) fn switch_account(
    state: &AppState,
    accounts: &AgyAccountManager,
    account_id: &str,
) -> Result<bool, AppError> {
    let app = AppType::Agy;
    // 停用着的应用不换登录
    crate::scope::require_enabled(&app)?;
    let _guard = lock_operations(state);
    crate::mode::controller::settle_locked(state, &app)?;
    if crate::mode::current::is_proxy(&app) {
        return Err(switch_blocked_by_proxy());
    }
    let current = crate::mode::current::direct_provider(&state.db, &app)?;
    let current_id = current.as_ref().map(|card| card.id.clone());
    let gateway_enabled = agy_config::live_gateway_enabled();
    if current.as_ref().and_then(bound_account_id).as_deref() != Some(account_id) || gateway_enabled
    {
        let mut providers = state
            .db
            .get_provider_rows(&app)?
            .into_readable("切换 Antigravity 登录");
        if let Some(target) = providers
            .values()
            .find(|provider| bound_account_id(provider).as_deref() == Some(account_id))
        {
            switch(state, Some(accounts), &target.id)?;
            return Ok(current_id.as_deref() != Some(target.id.as_str()));
        }
        // 这个账号还没有卡，但在用第三方卡（或网关开着）：切到未绑账号的本机登录卡来退掉网关
        if gateway_enabled || current.as_ref().is_some_and(|card| !is_official(card)) {
            // 先换登录再建卡：账号不存在、换不过去时不留下新卡
            futures::executor::block_on(accounts.switch_to(account_id))?;
            let native =
                official_account_cards::native_login_card(&state.db, &app, &mut providers)?;
            switch(state, None, &native.id)?;
            return Ok(current_id.as_deref() != Some(native.id.as_str()));
        }
    }
    futures::executor::block_on(accounts.switch_to(account_id))?;
    Ok(false)
}

fn switch_blocked_by_proxy() -> AppError {
    let stacked =
        crate::mode::state::stack_mode(&crate::live::engine::DeviceStore::for_device(), app())
            .unwrap_or(false);
    if stacked {
        AppError::localized(
            "agy.account.blocked_by_proxy",
            "Antigravity 当前处于聚合模式，请先退出聚合模式后再切换官方账号。",
            "Antigravity is currently in aggregation mode. Exit aggregation mode before switching official accounts.",
        )
    } else {
        AppError::localized(
            "agy.account.blocked_by_proxy",
            "Antigravity 当前处于路由模式，请先退出路由模式后再切换官方账号。",
            "Antigravity is currently in routing mode. Exit routing mode before switching official accounts.",
        )
    }
}

/// 这张卡能不能当路由目标：官方登录、没填 Key、用了自定义 CA 证书的都只能直连（代理连上游
/// 不带用户的 CA；拒绝的原因见 `mode::controller::agy_contract`）。托盘据此把卡置灰。
pub(crate) fn can_route(provider: &Provider) -> bool {
    !is_official(provider)
        && projection(provider).is_ok_and(|projection| {
            !projection.is_login() && !projection.exclusive.contains_key("caCertPath")
        })
}

/// 供应商行投影成要写的网关设置。写之前校验，校验不过什么都不写。
pub(crate) fn projection(provider: &Provider) -> Result<AgyProjection, AppError> {
    projection_of(&provider.settings_config, is_official(provider))
}

/// 同 [`projection`]，给还没成为 `Provider` 的行（编辑器预览）用。
pub(crate) fn projection_of(row: &Value, official: bool) -> Result<AgyProjection, AppError> {
    let settings = live_settings_of(row, official)?;
    Ok(AgyProjection::of(&settings, official))
}

/// 切到 `target`：同一个操作里写 `config.json`、改指针。`prev` 是 live 现在对应的那家
/// （直连指针那家），用来删它带进来的独有字段。
pub(crate) fn switch_to(
    db: &Database,
    prev: Option<&Provider>,
    target: &Provider,
) -> Result<OperationReport, AppError> {
    write(db, prev, target, Some(&target.id), None)
}

/// 把当前供应商重新投影到 `config.json`，不改指针。`prev` 是编辑前的那一版行。
pub(crate) fn reapply(
    db: &Database,
    prev: Option<&Provider>,
    target: &Provider,
) -> Result<OperationReport, AppError> {
    write(db, prev, target, None, None)
}

/// 编辑器保存：`edits`（`config.json` 里的全局设置）和 `target` 的关键字段在同一次写入里
/// 提交。`pointer` 为新增第一张卡时设成当前。
pub(crate) fn write_with_edits(
    db: &Database,
    prev: Option<&Provider>,
    target: &Provider,
    pointer: Option<&str>,
    edits: &AgyEdits,
) -> Result<OperationReport, AppError> {
    write(db, prev, target, pointer, Some(edits))
}

/// 编辑器保存了非当前的卡：只把全局设置写进 `config.json`，关键字段不动。
pub(crate) fn write_edits(db: &Database, edits: &AgyEdits) -> Result<(), AppError> {
    if edits.is_empty() {
        return Ok(());
    }
    let patch = ConfigWrite {
        edits: Some(edits),
        key_fields: None,
    };
    run(db, op::APPLY, Some(&patch), PendingTarget::pointer(None))?;
    Ok(())
}

fn write(
    db: &Database,
    prev: Option<&Provider>,
    target: &Provider,
    pointer: Option<&str>,
    edits: Option<&AgyEdits>,
) -> Result<OperationReport, AppError> {
    let target = projection(target)?;
    let prev = prev.and_then(|prev| projection(prev).ok());
    let key_fields = direct_patch(prev.as_ref(), &target);
    let edits = edits.filter(|edits| !edits.is_empty());
    // 官方登录又没有文件时（没装过桌面版、没配过 MCP）不为了「什么都不写」建一个空文件。
    let untouched = target.is_login()
        && target.exclusive.is_empty()
        && edits.is_none()
        && !config_file().path.exists();
    let patch = ConfigWrite {
        edits,
        key_fields: Some(&key_fields),
    };
    run(
        db,
        if pointer.is_some() {
            op::SWITCH
        } else {
            op::APPLY
        },
        (!untouched).then_some(&patch as &dyn LivePatch),
        PendingTarget::pointer(pointer.map(str::to_string)),
    )
}

/// 用 `patch` 改写 `config.json`，和 `target` 在同一个操作里提交；`patch` 为空时只落定
/// 状态、不读也不写文件。
pub(crate) fn run(
    db: &Database,
    op: &str,
    patch: Option<&dyn LivePatch>,
    target: PendingTarget,
) -> Result<OperationReport, AppError> {
    let write = AppWrite::begin(db, app())?;
    let changes: Vec<FileChange<'_>> = patch
        .into_iter()
        .map(|patch| FileChange {
            file: config_file(),
            patch,
        })
        .collect();
    write.run(op, &changes, target)
}

/// 用授权中心的同一套切换逻辑，写入并核对 agy 的实际登录。没绑账号、或这个平台不能切号时
/// 什么都不做（跟着 agy 当前的登录走）。
pub(crate) async fn switch_to_bound_account(
    accounts: &AgyAccountManager,
    provider: &Provider,
) -> Result<(), AppError> {
    let Some(account_id) = bound_account_id(provider) else {
        return Ok(());
    };
    if !accounts.switchable() {
        log::info!("[AgyAccount] 这个平台不能切号，忽略卡片绑定的账号");
        return Ok(());
    }
    if !accounts
        .list()
        .await
        .iter()
        .any(|account| account.id == account_id)
    {
        return Err(AppError::localized(
            "agy.account.bound_missing",
            format!(
                "「{}」绑定的 Antigravity 账号不在这台电脑的授权中心里：请先在授权中心添加它，或切换到其他账号的卡",
                provider.name
            ),
            format!(
                "The Antigravity account bound to \"{}\" is not in this computer's Auth Center. Add it there, or switch to another account's card.",
                provider.name
            ),
        ));
    }
    accounts.switch_to(&account_id).await
}

fn live_settings(provider: &Provider) -> Result<Value, AppError> {
    live_settings_of(&provider.settings_config, is_official(provider))
}

fn live_settings_of(row: &Value, official: bool) -> Result<Value, AppError> {
    crate::gemini_config::validate_gemini_settings(row)?;
    let mut settings = row.clone();
    if official {
        if let Some(env) = settings.get_mut("env").and_then(Value::as_object_mut) {
            env.remove("GEMINI_API_KEY");
            env.remove("GOOGLE_GEMINI_BASE_URL");
        } else {
            settings
                .as_object_mut()
                .map(|obj| obj.insert("env".to_string(), json!({})));
        }
    }
    for value in [
        settings.pointer("/env/GEMINI_API_KEY"),
        settings.pointer("/env/GOOGLE_GEMINI_BASE_URL"),
        settings.pointer("/config/model/name"),
        settings.pointer("/env/GEMINI_MODEL"),
    ]
    .into_iter()
    .flatten()
    {
        if !value.is_null() && !value.is_string() {
            return Err(AppError::Config(
                "Antigravity credentials, endpoint and model must be strings".into(),
            ));
        }
        if value
            .as_str()
            .is_some_and(|text| text.chars().any(char::is_control))
        {
            return Err(AppError::Config(
                "Antigravity credentials, endpoint and model must be single-line values".into(),
            ));
        }
    }
    // A model-only environment still uses native login. Gemini CLI's generic
    // validator treats any nonempty env as API authentication, which rejects
    // GEMINI_MODEL written by the shared editor when no key is needed.
    let has_key = settings["env"]["GEMINI_API_KEY"]
        .as_str()
        .is_some_and(|value| !value.trim().is_empty());
    let has_endpoint = settings["env"]["GOOGLE_GEMINI_BASE_URL"]
        .as_str()
        .is_some_and(|value| !value.trim().is_empty());
    if has_endpoint && !has_key {
        return Err(AppError::localized(
            "gemini.validation.missing_api_key",
            "Gemini 配置缺少必需字段: GEMINI_API_KEY",
            "Gemini config missing required field: GEMINI_API_KEY",
        ));
    }
    validate_gateway_options(settings.get("gateway"), has_endpoint)?;
    Ok(settings)
}

/// 行里 `gateway` 选项的形状：都是单行字符串（模型是字符串数组，请求头是字符串到字符串的
/// 对象）。agy 只认 `genai` / `openai`；OpenAI 协议必须填地址，Google 的默认地址不是
/// Chat Completions。
pub(crate) fn validate_gateway_options(
    options: Option<&Value>,
    has_endpoint: bool,
) -> Result<(), AppError> {
    let invalid = |what: &str| {
        AppError::localized(
            "agy.gateway.invalid",
            format!("Antigravity 网关设置无效：{what}"),
            format!("Invalid Antigravity gateway settings: {what}"),
        )
    };
    let Some(options) = options.filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let options = options
        .as_object()
        .ok_or_else(|| invalid("gateway must be an object"))?;
    let single_line = |value: &Value, what: &str| match value {
        Value::Null => Ok(()),
        Value::String(text) if !text.chars().any(char::is_control) => Ok(()),
        _ => Err(invalid(what)),
    };
    for key in ["wireProtocol", "defaultModel", "caCertPath"] {
        if let Some(value) = options.get(key) {
            single_line(value, key)?;
        }
    }
    match options
        .get("wireProtocol")
        .and_then(Value::as_str)
        .map(str::trim)
    {
        None | Some("") | Some(WIRE_GENAI) => {}
        Some(WIRE_OPENAI) if has_endpoint => {}
        Some(WIRE_OPENAI) => return Err(invalid("the OpenAI protocol needs an endpoint URL")),
        Some(_) => return Err(invalid("wireProtocol must be genai or openai")),
    }
    match options.get("models") {
        None | Some(Value::Null) => {}
        Some(Value::Array(models)) => {
            for model in models {
                if !model.is_string() {
                    return Err(invalid("models must be strings"));
                }
                single_line(model, "models")?;
            }
        }
        Some(_) => return Err(invalid("models must be a list")),
    }
    validate_model_options(options.get("modelOptions"))?;
    match options.get("customHeaders") {
        None | Some(Value::Null) => {}
        Some(Value::Object(headers)) => {
            for (name, value) in headers {
                if name.chars().any(|c| c.is_control() || c == ':') || !value.is_string() {
                    return Err(invalid("customHeaders"));
                }
                single_line(value, "customHeaders")?;
            }
        }
        Some(_) => return Err(invalid("customHeaders must be an object")),
    }
    Ok(())
}

/// agy 收到的输出上限超过上下文的一半时，每次对话都报 `maxMessageTokens must be positive`
/// （实测 agy 1.5.20：64000 / 32000 能用，48000 / 32000 不行）；只给输出上限也一样报错。
const AGY_MIN_CONTEXT_TO_OUTPUT_RATIO: u64 = 2;

/// 行里 `gateway.modelOptions`：模型 ID → agy `models.list[]` 条目上的选项。
fn validate_model_options(value: Option<&Value>) -> Result<(), AppError> {
    let invalid = |model: &str, zh: &str, en: &str| {
        AppError::localized(
            "agy.gateway.model_options",
            format!("Antigravity 模型 {model}：{zh}"),
            format!("Antigravity model {model}: {en}"),
        )
    };
    let Some(all) = value.filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let Some(all) = all.as_object() else {
        return Err(invalid(
            "",
            "模型选项格式不对",
            "model options must be an object",
        ));
    };
    for (model, options) in all {
        let Some(options) = options.as_object() else {
            return Err(invalid(
                model,
                "模型选项格式不对",
                "options must be an object",
            ));
        };
        match options.get("displayName") {
            None | Some(Value::Null) => {}
            Some(Value::String(name)) if !name.chars().any(char::is_control) => {}
            Some(_) => return Err(invalid(model, "显示名无效", "invalid display name")),
        }
        let limit = |key: &str, zh: &str, en: &str| match options.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => match value.as_u64().filter(|value| *value > 0) {
                Some(value) => Ok(Some(value)),
                None => Err(invalid(model, zh, en)),
            },
        };
        let context = limit(
            "maxTokens",
            "上下文窗口要填正整数",
            "the context window must be a positive integer",
        )?;
        let output = limit(
            "maxOutputTokens",
            "输出上限要填正整数",
            "the output limit must be a positive integer",
        )?;
        if let Some(output) = output {
            match context {
                None => {
                    return Err(invalid(
                        model,
                        "填了输出上限也要填上下文窗口，agy 只收输出上限会报错",
                        "set the context window too; agy fails with an output limit alone",
                    ))
                }
                Some(context) if context < output.saturating_mul(AGY_MIN_CONTEXT_TO_OUTPUT_RATIO) => {
                    return Err(invalid(
                        model,
                        "上下文窗口至少要是输出上限的 2 倍，否则 agy 每次对话都会报错",
                        "the context window must be at least twice the output limit, or every agy turn fails",
                    ))
                }
                Some(_) => {}
            }
        }
        match options.get("supportsThinking") {
            None | Some(Value::Null) | Some(Value::Bool(_)) => {}
            Some(_) => {
                return Err(invalid(
                    model,
                    "思考强度开关格式不对",
                    "supportsThinking must be a boolean",
                ))
            }
        }
        match options.get("supportsImages") {
            None | Some(Value::Null) | Some(Value::Bool(_)) => {}
            Some(_) => {
                return Err(invalid(
                    model,
                    "图片输入开关格式不对",
                    "supportsImages must be a boolean",
                ))
            }
        }
        // 推理强度变体在路由模式下发布，直连只有 Gemini 4 用得上；当前协议或模型用不到的档位
        // （如 genai 的 max）发布时跳过，
        // 不在这里拦，换协议不会让已存的卡存不进去。
        let levels_ok = match options.get("effortVariants") {
            None | Some(Value::Null) => true,
            Some(Value::Array(levels)) => levels.iter().all(|level| {
                level
                    .as_str()
                    .is_some_and(|level| EFFORT_LEVELS.contains(&level))
            }),
            Some(_) => false,
        };
        let default_ok = match options.get("defaultEffort") {
            None | Some(Value::Null) => true,
            Some(level) => level
                .as_str()
                .is_some_and(|level| EFFORT_LEVELS.contains(&level)),
        };
        if !levels_ok || !default_ok {
            return Err(invalid(
                model,
                "推理强度档位只能是 low、medium、high、xhigh、max",
                "effort variants must be low, medium, high, xhigh or max",
            ));
        }
    }
    Ok(())
}

/// 在终端里启动这张卡要用的参数；Key 卡会先建好它的私有目录（带它自己的网关）。
///
/// 官方卡跑原生 `agy`：启用的是第三方卡时 `config.json` 开着网关，原生 `agy` 走的是网关，
/// 网关和 Google 登录又互斥，没法只给这一个终端关掉网关，所以要先启用这张官方卡。
pub(crate) fn terminal_launch(provider: &Provider) -> Result<agy_config::AgyLaunch, AppError> {
    let settings = live_settings(provider)?;
    let launch = agy_config::prepare_launch(&provider.id, &settings)?;
    if !launch.key_mode && agy_config::live_gateway_enabled() {
        return Err(AppError::localized(
            "agy.terminal.gateway_active",
            format!(
                "现在启用的是第三方卡，直接运行 agy 会走它的网关：要用官方登录，请先启用「{}」",
                provider.name
            ),
            format!(
                "A third-party card is in use, so agy runs through its gateway. Use \"{}\" first to run agy with your Google sign-in.",
                provider.name
            ),
        ));
    }
    Ok(launch)
}

/// 会话页的恢复命令如果指向某张 Key 卡的私有目录，返回那张卡和会话 ID，好按「打开终端」
/// 的方式补上 Key 再恢复。认不出（官方登录会话、卡已删除）时返回 `None`，照原命令执行。
pub(crate) fn key_resume_target(
    db: &Database,
    command: &str,
) -> Result<Option<(Provider, String)>, AppError> {
    for provider in db
        .get_provider_rows(&AppType::Agy)?
        .into_readable("识别会话恢复命令")
        .into_values()
    {
        let dir = agy_config::key_profile_dir(&provider.id);
        let prefix = agy_config::resume_command(Some(&dir), "");
        let Some(id) = command.strip_prefix(&prefix) else {
            continue;
        };
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Ok(Some((provider, id.to_string())));
        }
    }
    Ok(None)
}

/// 启动时调用：撤掉 #8268 测试版装的包装脚本、`env` 文件和 shell PATH 片段，以及它写进
/// 真实 `settings.json` 的 `modelProvider`，让直接敲 `agy` 回到官方登录。模型不动。没有旧
/// 现场时什么都不做。
// Web 从未安装过 #8268 测试版的 agy 启动器（那是桌面端测试版），启动时不调用这段清理。
#[allow(dead_code)]
pub(crate) fn migrate_legacy_launcher(db: &Database) -> Result<(), AppError> {
    if agy_config::remove_legacy_launcher()? {
        agy_config::release_model_provider(db)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn provider(name: &str) -> Provider {
        Provider::with_id(
            "test".into(),
            name.into(),
            json!({"env":{"GEMINI_API_KEY":"fixture","GOOGLE_GEMINI_BASE_URL":"https://example.test"},"config":{"model":{"name":"test-model"}}}),
            None,
        )
    }

    fn check_save_after_interrupted_switch(id: &str, expected_url: &str) {
        use crate::mode::current::{provider_for, Purpose};
        use crate::mode::operation::{failpoint, has_pending};
        use crate::test_support::TestHome;
        use std::sync::Arc;

        let home = TestHome::new();
        let accounts = AgyAccountManager::new(home.path().to_path_buf());
        let state = AppState::new(Arc::new(Database::memory().unwrap()));
        let db = &state.db;
        let app = AppType::Agy;
        for name in ["a", "b"] {
            let mut row = provider(name);
            row.id = name.into();
            row.settings_config["env"]["GOOGLE_GEMINI_BASE_URL"] =
                json!(format!("https://{name}.test"));
            db.save_provider(&app, &row).unwrap();
        }
        let direct = || provider_for(db, &app, Purpose::Direct).unwrap();
        let config = || crate::config::read_json_file::<Value>(&config_file().path).unwrap();
        let stored = || db.get_provider_by_id(id, &app).unwrap().unwrap();

        // A → B 已经写完 config.json，直连指针还在 A。
        switch_with_login(&state, &accounts, "a").unwrap();
        failpoint::crash_at(Some("published:0"));
        let interrupted = switch_with_login(&state, &accounts, "b");
        failpoint::crash_at(None);
        assert!(interrupted.is_err());
        let before = config();
        assert_eq!(before["gateway"]["url"], "https://b.test");
        assert_eq!(direct().as_deref(), Some("a"));

        let mut edited = stored();
        let original = edited.settings_config.clone();
        edited.settings_config["env"]["GOOGLE_GEMINI_BASE_URL"] = json!("https://edited.test");
        let save = || save_from_editor(&state, &accounts, edited.clone(), None);
        failpoint::crash_at(Some("recover:target"));
        let refused = save();
        failpoint::crash_at(None);
        assert!(refused.is_err());
        assert!(has_pending(app.as_str()));
        assert_eq!(stored().settings_config, original);
        assert_eq!(config(), before);
        assert_eq!(direct().as_deref(), Some("a"));

        save().unwrap();
        assert!(!has_pending(app.as_str()));
        assert_eq!(direct().as_deref(), Some("b"));
        assert_eq!(stored().settings_config, edited.settings_config);
        assert_eq!(config()["gateway"]["url"], expected_url);
    }

    #[test]
    #[serial_test::serial]
    fn editing_the_previous_card_after_recovery_preserves_the_gateway() {
        check_save_after_interrupted_switch("a", "https://b.test");
    }

    #[test]
    #[serial_test::serial]
    fn editing_the_recovered_card_updates_the_gateway() {
        check_save_after_interrupted_switch("b", "https://edited.test");
    }

    /// 当前卡 `test` 已写进 config.json，再编辑它；返回编辑后的行。
    fn edited_current_card(state: &AppState, before: &str) -> Provider {
        let app = AppType::Agy;
        let mut row = provider("relay");
        state.db.save_provider(&app, &row).unwrap();
        state.db.set_current_provider(&app, &row.id).unwrap();
        crate::settings::set_current_provider(&app, Some(&row.id)).unwrap();
        let path = config_file().path;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, before).unwrap();
        row.settings_config["env"]["GOOGLE_GEMINI_BASE_URL"] = json!("https://edited.test");
        row
    }

    fn block_first_write_backup() {
        let dir = crate::live::engine::DeviceStore::for_device().first_write_backup_dir();
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::fs::write(dir, "blocked").unwrap();
    }

    #[test]
    #[serial_test::serial]
    fn backup_failure_rolls_back_the_edited_current_row() {
        let home = crate::test_support::TestHome::new();
        let state = AppState::new(std::sync::Arc::new(Database::memory().unwrap()));
        let accounts = AgyAccountManager::new(home.path().to_path_buf());
        let app = AppType::Agy;
        let before = r#"{"gateway":{"url":"https://example.test"}}"#;
        let row = edited_current_card(&state, before);
        block_first_write_backup();

        save_row(&state, &accounts, row, None).unwrap_err();
        assert!(!crate::mode::operation::has_pending(app.as_str()));
        assert_eq!(std::fs::read_to_string(config_file().path).unwrap(), before);
        let stored = state.db.get_provider_by_id("test", &app).unwrap().unwrap();
        assert_eq!(
            stored.settings_config["env"]["GOOGLE_GEMINI_BASE_URL"],
            "https://example.test"
        );
    }

    /// 已经换进文件、只差落定状态：下次操作会补完到新行，不能把行恢复成旧的。
    #[test]
    #[serial_test::serial]
    fn a_published_save_keeps_the_new_row_for_roll_forward() {
        let home = crate::test_support::TestHome::new();
        let state = AppState::new(std::sync::Arc::new(Database::memory().unwrap()));
        let accounts = AgyAccountManager::new(home.path().to_path_buf());
        let app = AppType::Agy;
        let row = edited_current_card(&state, r#"{"gateway":{"url":"https://example.test"}}"#);

        crate::mode::operation::failpoint::crash_at(Some("published:0"));
        let result = save_row(&state, &accounts, row, None);
        crate::mode::operation::failpoint::crash_at(None);
        assert!(result.is_err());
        crate::mode::operation::settle(&state.db, app.as_str()).unwrap();
        let config: Value = crate::config::read_json_file(&config_file().path).unwrap();
        assert_eq!(config["gateway"]["url"], "https://edited.test");
        let stored = state.db.get_provider_by_id("test", &app).unwrap().unwrap();
        assert_eq!(
            stored.settings_config["env"]["GOOGLE_GEMINI_BASE_URL"],
            "https://edited.test"
        );
    }

    /// 恢复原来的行也失败时要说出来，不能只报写文件的错。
    #[test]
    #[serial_test::serial]
    fn a_failed_rollback_is_reported_with_the_original_error() {
        let _home = crate::test_support::TestHome::new();
        let state = AppState::new(std::sync::Arc::new(Database::memory().unwrap()));
        state
            .db
            .conn
            .lock()
            .unwrap()
            .execute_batch("PRAGMA query_only = ON")
            .unwrap();
        let error = keep_row_if_written(
            &state,
            "test",
            Some(&provider("relay")),
            Err(AppError::Message("disk full".into())),
        )
        .unwrap_err();
        assert!(matches!(
            &error,
            AppError::Localized { key, .. } if *key == "agy.save.rollback_failed"
        ));
        assert!(error.to_string().contains("disk full"), "{error}");
    }

    #[test]
    #[serial_test::serial]
    fn rejected_route_edits_leave_global_settings_untouched() {
        use crate::live::engine::DeviceStore;
        use crate::mode::state::{self, Mode};
        let home = crate::test_support::TestHome::new();
        let state = AppState::new(std::sync::Arc::new(Database::memory().unwrap()));
        let accounts = AgyAccountManager::new(home.path().to_path_buf());
        let app = AppType::Agy;
        let mut row = provider("relay");
        state.db.save_provider(&app, &row).unwrap();
        state::update(&DeviceStore::for_device(), |live| {
            let mode = live.apps.entry("agy".into()).or_default();
            mode.mode = Some(Mode::Proxy);
            mode.attached = true;
            mode.proxy_route = Some(row.id.clone());
        })
        .unwrap();
        let path = config_file().path;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = r#"{"userSettings":{"theme":"dark"}}"#;
        std::fs::write(&path, before).unwrap();
        let base = agy_editor::view(&state, &row.settings_config, None)
            .unwrap()
            .settings;
        row.settings_config = base.clone();
        row.settings_config["gateway"]["caCertPath"] = json!("/fixture/ca.pem");
        row.settings_config["liveConfig"]["userSettings"]["theme"] = json!("light");
        let editor = Some(EditorSave {
            base,
            on_conflict: Default::default(),
        });

        let err = save_row(&state, &accounts, row.clone(), editor).unwrap_err();
        assert!(err.to_string().contains("CA"), "{err}");
        let stored = state.db.get_provider_by_id(&row.id, &app).unwrap().unwrap();
        assert!(can_route(&stored));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn agy_provider_names_do_not_override_credentials() {
        let row = provider("Google API key");
        assert!(!is_official(&row));
        assert_eq!(
            live_settings(&row).unwrap()["env"]["GEMINI_API_KEY"],
            "fixture"
        );
        let mut official = row;
        official.category = Some("official".into());
        let config = live_settings(&official).unwrap();
        assert!(config["env"].get("GEMINI_API_KEY").is_none());
        assert!(config["env"].get("GOOGLE_GEMINI_BASE_URL").is_none());
        assert_eq!(config["config"]["model"]["name"], "test-model");
    }
    #[test]
    fn agy_model_only_login_does_not_require_api_key() {
        let mut row = provider("Imported login");
        row.settings_config["env"] = json!({"GEMINI_MODEL":"gemini-3.8-flash-low"});
        assert!(live_settings(&row).is_ok());
    }

    #[test]
    fn agy_endpoint_requires_a_nonempty_key() {
        for key in [Value::Null, json!(""), json!("   ")] {
            let mut row = provider("Relay");
            row.settings_config["env"]["GEMINI_API_KEY"] = key;
            assert!(live_settings(&row).is_err());
        }
    }

    #[test]
    fn agy_key_can_use_the_default_google_endpoint() {
        let mut row = provider("Google API key");
        row.settings_config["env"] = json!({"GEMINI_API_KEY":"fixture"});
        assert!(live_settings(&row).is_ok());
    }

    #[test]
    fn agy_rejects_non_string_credentials_before_writing() {
        let mut row = provider("Relay");
        row.settings_config["env"]["GEMINI_API_KEY"] = json!(123);
        assert!(live_settings(&row).is_err());
    }

    #[test]
    fn agy_model_options_need_a_context_twice_the_output_limit() {
        let check = |options: Value| {
            let mut row = provider("Relay");
            row.settings_config["env"] =
                json!({"GEMINI_API_KEY": "fixture", "GOOGLE_GEMINI_BASE_URL": "https://r.test"});
            row.settings_config["gateway"] =
                json!({"models": ["m"], "modelOptions": {"m": options}});
            live_settings(&row).is_ok()
        };
        assert!(check(json!({"displayName": "M", "supportsThinking": true})));
        assert!(check(json!({"maxTokens": 64000, "maxOutputTokens": 32000})));
        assert!(check(json!({"maxTokens": 30000})));
        assert!(!check(json!({"maxOutputTokens": 32000})));
        assert!(!check(
            json!({"maxTokens": 48000, "maxOutputTokens": 32000})
        ));
        assert!(!check(json!({"maxTokens": 0})));
        assert!(!check(json!({"maxTokens": "200000"})));
        assert!(!check(json!({"displayName": "a\nb"})));
        assert!(!check(json!({"supportsThinking": "yes"})));
        assert!(check(json!({"supportsImages": true})));
        assert!(!check(json!({"supportsImages": "yes"})));
        assert!(check(json!({"effortVariants": ["low", "max"]})));
        assert!(!check(json!({"effortVariants": ["ultra"]})));
        assert!(check(
            json!({"effortVariants": ["low"], "defaultEffort": "low"})
        ));
        assert!(!check(json!({"defaultEffort": "ultra"})));
        assert!(!check(json!({"effortVariants": "high"})));
        assert!(!check(json!("m")));
    }

    #[test]
    fn agy_invalid_credentials_fail_before_writing() {
        let mut row = provider("Relay");
        row.settings_config["env"]["GEMINI_API_KEY"] = json!("bad\nkey");
        assert!(live_settings(&row).is_err());
    }

    /// 上游的切换集成用例在 `agy_config::integration_tests`（只在 Unix 上跑，要查 0600 权限）；
    /// Web 另在所有平台上走一遍：首卡设为当前、切到 Key 卡只换网关块、当前卡禁删、切回官方卡
    /// 清网关、已启用的网关导入为默认卡、编辑器保存非当前卡只写全局设置。
    #[test]
    #[serial_test::serial]
    fn gateway_switch_flow_on_every_platform() {
        use crate::mode::current::{provider_for, Purpose};
        use crate::services::provider::ProviderService;
        use std::sync::Arc;

        let _home = crate::test_support::TestHome::new();
        let read = || -> Value {
            serde_json::from_slice(&std::fs::read(agy_config::gateway_config_path()).unwrap())
                .unwrap()
        };
        std::fs::create_dir_all(agy_config::customizations_dir()).unwrap();
        std::fs::write(
            agy_config::gateway_config_path(),
            r#"{"plugins":{"a":1},"userSettings":{"enableAdc":true}}"#,
        )
        .unwrap();
        let db = Arc::new(Database::memory().unwrap());
        let state = AppState::new(db.clone());
        let mut login = Provider::with_id("login".into(), "login".into(), json!({}), None);
        login.category = Some("official".into());
        let mut relay = provider("relay");
        relay.id = "relay".into();
        relay.settings_config["gateway"] =
            json!({"wireProtocol": "openai", "models": ["m1", "m2"], "defaultModel": "m2"});

        assert!(ProviderService::add(&state, AppType::Agy, login.clone(), false).unwrap());
        assert!(ProviderService::add(&state, AppType::Agy, relay.clone(), false).unwrap());
        assert_eq!(
            provider_for(&db, &AppType::Agy, Purpose::Direct).unwrap(),
            Some("login".into())
        );
        assert!(read().get("gateway").is_none());

        ProviderService::switch(&state, AppType::Agy, "relay").unwrap();
        let live = read();
        assert_eq!(live["plugins"], json!({"a": 1}));
        assert_eq!(live["userSettings"], json!({"enableAdc": true}));
        assert_eq!(live["gateway"]["url"], "https://example.test");
        assert_eq!(live["gateway"]["apiKey"], "fixture");
        assert_eq!(live["gateway"]["wireProtocol"], "openai");
        assert_eq!(live["models"]["defaultModelId"], "m2");
        assert!(agy_config::live_gateway_enabled());
        assert!(ProviderService::delete(&state, AppType::Agy, "relay").is_err());

        // 导入：把 live 现在的网关读回成第三方卡（库是新的）。
        let fresh = AppState::new(Arc::new(Database::memory().unwrap()));
        assert!(ProviderService::import_default_config(&fresh, AppType::Agy).unwrap());
        let imported = fresh
            .db
            .get_provider_by_id("default", &AppType::Agy)
            .unwrap()
            .unwrap();
        assert_eq!(imported.category.as_deref(), Some("custom"));
        assert_eq!(
            imported.settings_config["gateway"]["models"],
            json!(["m1", "m2"])
        );

        // 编辑器保存非当前卡：行照存，全局设置写进 live，网关块不动。
        let base = json!({"env": {}, "liveConfig": read()});
        let mut edited_live = read();
        edited_live["userSettings"]["enableAdc"] = json!(false);
        let mut edited = login.clone();
        edited.settings_config = json!({"liveConfig": edited_live});
        ProviderService::save_agy(
            &state,
            edited,
            Some(super::super::claude_editor::EditorSave {
                base,
                on_conflict: Default::default(),
            }),
            false,
        )
        .unwrap();
        let live = read();
        assert_eq!(live["userSettings"]["enableAdc"], false);
        assert_eq!(live["gateway"]["apiKey"], "fixture");

        ProviderService::switch(&state, AppType::Agy, "login").unwrap();
        assert_eq!(
            read(),
            json!({"plugins":{"a":1},"userSettings":{"enableAdc":false}})
        );
        assert!(!agy_config::live_gateway_enabled());
        ProviderService::delete(&state, AppType::Agy, "relay").unwrap();
    }
}
