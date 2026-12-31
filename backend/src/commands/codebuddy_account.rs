//! CodeBuddy 官方账号的状态与专用操作（列号、删号走授权中心的通用 `auth_*` 接口；
//! 切号由供应商列表里官方登录卡的「添加」发起，见 [`codebuddy_account_switch_provider_internal`]；
//! 授权中心账号「⋯」里的切号走通用的 `auth_set_default_account`，两边落到同一个 `switch_to`）。
//!
//! Web 版不经 Tauri State：管理器是进程级单例（[`codebuddy_account_manager`]），由 web_server
//! 路由调用。账号副本、CodeBuddy 凭据文件、登录用的终端都在服务端这台机器上。

use std::sync::{Arc, LazyLock};

use crate::app_config::AppType;
use crate::commands::auth::{map_codebuddy_account, ManagedAuthAccount};
use crate::error::AppError;
use crate::services::codebuddy_account::{
    CodebuddyAccountManager, CodebuddyLiveSummary, CodebuddyQuota,
};
use crate::store::AppState;

static CODEBUDDY_ACCOUNT_MANAGER: LazyLock<Arc<CodebuddyAccountManager>> = LazyLock::new(|| {
    let manager = Arc::new(CodebuddyAccountManager::new(
        crate::config::get_app_config_dir(),
    ));
    // 上次退出时终端登录还没登完：删掉 CC Switch 写的登出标记，恢复原来的登录。
    // 桌面端在启动时做；Web 在第一次用到管理器时做（之前没人读写 CodeBuddy 的凭据文件）。
    let recover = manager.clone();
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            match recover.recover_stale_marker().await {
                Ok(true) => log::info!("[CodebuddyAccount] 已恢复上次未完成登录前的登录"),
                Ok(false) => {}
                Err(error) => {
                    log::warn!("[CodebuddyAccount] 恢复上次登录前的登出标记失败: {error}")
                }
            }
        });
    }
    manager
});

/// CodeBuddy 官方账号管理器（与桌面端一样全进程一份）。
pub(crate) fn codebuddy_account_manager() -> Arc<CodebuddyAccountManager> {
    CODEBUDDY_ACCOUNT_MANAGER.clone()
}

/// 服务端启动时调用一次：提前建好管理器，顺带恢复上次没登完的终端登录。
pub(crate) fn init_codebuddy_account_manager() {
    let _ = codebuddy_account_manager();
}

/// 终端里跑的命令：没登录时 CLI 直接进登录界面。用解析出的绝对路径，绕开终端 PATH 里
/// 已失效的版本管理器 shim。
fn login_command(program: &std::path::Path) -> String {
    login_command_for(Some(program))
}

#[cfg(target_os = "windows")]
fn login_command_for(program: Option<&std::path::Path>) -> String {
    match program {
        Some(path) => format!("call \"{}\"", path.display()),
        None => "call codebuddy".into(),
    }
}

#[cfg(not(target_os = "windows"))]
fn login_command_for(program: Option<&std::path::Path>) -> String {
    // 单引号包住，内部的单引号按 '\'' 转义
    fn quote(value: &std::path::Path) -> String {
        format!("'{}'", value.display().to_string().replace('\'', "'\\''"))
    }
    match program {
        // `codebuddy` 是 `#!/usr/bin/env node` 脚本：把它所在目录（同一个 Node 安装的 bin）
        // 放到 PATH 最前，`node` 也不会再落到失效的 shim 上
        Some(path) => match path.parent() {
            Some(dir) => format!("PATH={}:\"$PATH\" {}", quote(dir), quote(path)),
            None => quote(path),
        },
        None => "codebuddy".into(),
    }
}

/// 服务端没装 WorkBuddy Code（例如 Docker 镜像里不带）时的提示：直接说清楚，而不是打开一个
/// 报「找不到命令」的终端。
fn codebuddy_not_installed() -> String {
    "服务端没有找到 WorkBuddy Code（codebuddy）：请先在运行 CC Switch 的这台机器上安装 CodeBuddy（npm i -g @tencent-ai/codebuddy-code）再添加账号（Docker 镜像里不带）。\
     / WorkBuddy Code (codebuddy) was not found on the server. Install CodeBuddy (npm i -g @tencent-ai/codebuddy-code) on the machine running CC Switch before adding an account (the Docker image does not include it)."
        .to_string()
}

/// 在服务端这台机器上打开首选终端运行 `codebuddy`，让用户在里面登录。
/// 终端走「打开终端」同一套实现（`misc::launch_terminal_command_internal`）。
pub(crate) async fn open_codebuddy_login_terminal() -> Result<(), String> {
    tokio::task::spawn_blocking(|| {
        let program = super::tool_management::tool_discovery::locate_cli_for_terminal("codebuddy")
            .ok_or_else(codebuddy_not_installed)?;
        crate::commands::launch_terminal_command_internal(login_command(&program), None, None)
            .map(|_| ())
    })
    .await
    .map_err(|e| format!("launch task join error: {e}"))?
}

#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    use super::login_command_for;
    use std::path::Path;

    #[test]
    fn codebuddy_login_command_quotes_the_resolved_path() {
        assert_eq!(login_command_for(None), "codebuddy");
        assert_eq!(
            login_command_for(Some(Path::new("/opt/node/bin/codebuddy"))),
            "PATH='/opt/node/bin':\"$PATH\" '/opt/node/bin/codebuddy'"
        );
        assert_eq!(
            login_command_for(Some(Path::new("/tmp/it's/codebuddy"))),
            "PATH='/tmp/it'\\''s':\"$PATH\" '/tmp/it'\\''s/codebuddy'"
        );
    }
}

#[cfg(all(test, target_os = "windows"))]
mod windows_tests {
    use super::login_command_for;
    use std::path::Path;

    #[test]
    fn codebuddy_login_command_calls_the_resolved_path() {
        assert_eq!(login_command_for(None), "call codebuddy");
        assert_eq!(
            login_command_for(Some(Path::new(r"C:\nodejs\codebuddy.cmd"))),
            "call \"C:\\nodejs\\codebuddy.cmd\""
        );
    }
}

/// 「应用」页的 CodeBuddy 行：服务端这台机器上有没有 CodeBuddy 的 models.json / settings.json
/// （与上游 `get_config_status` 的 CodeBuddy 分支一样按配置文件判断）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct CodebuddyConfigStatus {
    pub exists: bool,
    pub path: String,
}

pub(crate) fn codebuddy_config_status_internal() -> CodebuddyConfigStatus {
    CodebuddyConfigStatus {
        exists: crate::codebuddy_config::config_path().exists()
            || crate::codebuddy_config::settings_path().exists(),
        path: crate::codebuddy_config::data_dir()
            .to_string_lossy()
            .into_owned(),
    }
}

/// CodeBuddy 凭据文件现在的状态：没登录 / 已登出 / 登着已收录或未收录的号 / 格式认不出。
pub(crate) async fn codebuddy_account_live_internal() -> Result<CodebuddyLiveSummary, String> {
    codebuddy_account_manager()
        .live_summary()
        .await
        .map_err(|e| e.to_string())
}

/// 收录 CodeBuddy 当前登录的账号（已收录就更新副本）。
pub(crate) async fn codebuddy_account_import_current_internal() -> Result<ManagedAuthAccount, String>
{
    let account = codebuddy_account_manager()
        .import_current()
        .await
        .map_err(|e| e.to_string())?;
    // 刚收录的就是 CodeBuddy 现在登着的号
    let current = Some(account.id.clone());
    Ok(map_codebuddy_account(account, current.as_deref()))
}

/// 登录等待中「重新打开终端」：只再开一个终端，不重置这次登录。
pub(crate) async fn codebuddy_account_open_login_terminal_internal() -> Result<(), String> {
    open_codebuddy_login_terminal().await
}

/// 官方登录卡绑定的账号；不是官方卡、没绑账号时说清楚原因。
fn official_card_account_id(provider: &crate::provider::Provider) -> Result<String, AppError> {
    if !crate::codebuddy_config::is_official_provider(provider) {
        return Err(AppError::localized(
            "codebuddy.official.not_official",
            "这张卡不是 WorkBuddy Code 官方登录卡",
            "This card is not a WorkBuddy Code official sign-in card",
        ));
    }
    crate::codebuddy_config::official_account_id(provider).ok_or_else(|| {
        AppError::localized(
            "codebuddy.official.unbound",
            "这张卡还没有选择 WorkBuddy Code 账号，请编辑卡片选择一个",
            "This card has no WorkBuddy Code account yet; edit it and choose one",
        )
    })
}

/// 供应商列表里官方登录卡的「添加」：把 CodeBuddy 的全局登录换成卡片绑定的账号，这张卡
/// 就成了「已添加」，原来那张自动回到「可添加」（切号的锁、吸收、原子写、读回核对都在
/// `switch_to` 里）。返回切到的账号 ID。
pub(crate) async fn codebuddy_account_switch_provider_internal(
    app_state: &AppState,
    provider_id: String,
) -> Result<String, String> {
    let provider = app_state
        .db
        .get_provider_by_id(&provider_id, &AppType::Codebuddy)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("供应商 {provider_id} 不存在"))?;
    let account_id = official_card_account_id(&provider).map_err(|e| e.to_string())?;
    codebuddy_account_manager()
        .switch_to(&account_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(account_id)
}

/// 授权中心账号行的套餐与积分：用这个账号副本里的令牌只读查询，不切号、不续期。
/// 5 分钟内重复查询走缓存，`force` 为 true（手动刷新）时跳过缓存。
pub(crate) async fn codebuddy_account_quota_internal(
    account_id: String,
    lang: Option<String>,
    force: Option<bool>,
) -> Result<CodebuddyQuota, String> {
    codebuddy_account_manager()
        .quota(
            &account_id,
            lang.as_deref().unwrap_or("zh"),
            force.unwrap_or(false),
        )
        .await
        .map_err(|e| e.to_string())
}
