//! WorkBuddy 官方账号的状态与专用操作。列表、切换、删除走授权中心的通用 `auth_*` 接口
//! （provider id `workbuddy_account`），这里只放 WorkBuddy 特有的：收录当前登录、准备登录
//! 另一个账号、查运行状态、打开 WorkBuddy。另有自定义模型表单用的 models.json 占用查询。
//!
//! Web 版不经 Tauri State：管理器是进程级单例（[`workbuddy_account_manager`]），由 web_server
//! 路由调用。账号快照、WorkBuddy 数据目录都在服务端这台机器上。

use std::sync::{Arc, LazyLock};

use crate::commands::auth::{map_workbuddy_account, ManagedAuthAccount};
use crate::error::AppError;
use crate::services::workbuddy_account::{
    WorkBuddyAccountManager, WorkBuddyEdition, WorkBuddyLiveState, WorkBuddyQuota,
};

static WORKBUDDY_ACCOUNT_MANAGER: LazyLock<Arc<WorkBuddyAccountManager>> = LazyLock::new(|| {
    Arc::new(WorkBuddyAccountManager::new(
        crate::config::get_app_config_dir(),
    ))
});

/// WorkBuddy 官方账号管理器（与桌面端一样全进程一份）。
pub(crate) fn workbuddy_account_manager() -> Arc<WorkBuddyAccountManager> {
    WORKBUDDY_ACCOUNT_MANAGER.clone()
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkBuddyImportResult {
    pub account: ManagedAuthAccount,
    pub created: bool,
}

/// 账号管理器全是同步文件操作（外加 `ps` 之类的子进程），放到阻塞线程池里跑。
pub(crate) async fn run_workbuddy<T: Send + 'static>(
    job: impl FnOnce(&WorkBuddyAccountManager) -> Result<T, AppError> + Send + 'static,
) -> Result<T, String> {
    let manager = workbuddy_account_manager();
    tokio::task::spawn_blocking(move || job(&manager))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

/// 「应用」页的 WorkBuddy 行：服务端这台机器上有没有当前版本 WorkBuddy 的数据（models.json 或
/// 它自己建的文件，和上游 `get_config_status` 的 WorkBuddy 分支一样）。应用本体装没装由
/// `is_desktop_app_installed` 查。
#[derive(Debug, Clone, serde::Serialize)]
pub struct WorkBuddyConfigStatus {
    pub exists: bool,
    pub path: String,
}

/// `edition` 不传就是当前选中的版本；应用页的安装弹窗会按弹窗里选的版本查。
pub(crate) fn workbuddy_config_status_internal(
    edition: Option<WorkBuddyEdition>,
) -> WorkBuddyConfigStatus {
    let directory = crate::workbuddy_config::data_dir_for(
        edition.unwrap_or_else(crate::workbuddy_config::current_edition),
    );
    WorkBuddyConfigStatus {
        exists: directory.join("models.json").exists()
            || crate::workbuddy_config::dir_has_workbuddy_data(&directory),
        path: directory.to_string_lossy().into_owned(),
    }
}

/// models.json 里已有的模型 id 及归属：WorkBuddy 里一个模型 id 只能属于一张卡，
/// 添加 / 编辑表单据此跳过或标出被别人占用的 id。
pub(crate) async fn workbuddy_model_owners_internal(
) -> Result<Vec<crate::workbuddy_config::WorkBuddyModelOwner>, String> {
    tokio::task::spawn_blocking(crate::workbuddy_config::model_owners)
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

pub(crate) async fn workbuddy_account_live_state_internal() -> Result<WorkBuddyLiveState, String> {
    let edition = crate::workbuddy_config::current_edition();
    run_workbuddy(move |manager| Ok(manager.live_state_for(edition))).await
}

/// 收录 WorkBuddy / WorkBuddy AI 当前登录的账号（已收录的就更新副本）。不传版本就是当前选中的。
pub(crate) async fn workbuddy_account_import_current_internal(
    edition: Option<WorkBuddyEdition>,
) -> Result<WorkBuddyImportResult, String> {
    let edition = edition.unwrap_or_else(crate::workbuddy_config::current_edition);
    run_workbuddy(move |manager| {
        let outcome = manager.import_current_edition(edition)?;
        let current = manager.status_for(edition)?.current_account_id;
        Ok(WorkBuddyImportResult {
            account: map_workbuddy_account(outcome.account, current.as_deref()),
            created: outcome.created,
        })
    })
    .await
}

/// 收录当前账号后在本机写登出标记，WorkBuddy 下次打开停在登录页（不调用服务端登出）。
/// 传了 `reauth_account_id` 就是「重新登录」这个账号：之后登回它时替换它的旧快照，
/// 结果经 `workbuddy_account_live_state` 的 `reauth` 报一次。
pub(crate) async fn workbuddy_account_prepare_new_login_internal(
    reauth_account_id: Option<String>,
    edition: Option<WorkBuddyEdition>,
) -> Result<Option<ManagedAuthAccount>, String> {
    let edition = edition.unwrap_or_else(crate::workbuddy_config::current_edition);
    run_workbuddy(move |manager| {
        // 重新登录按账号自己的版本处理，与页面选的版本无关
        let captured = match reauth_account_id.as_deref() {
            Some(account_id) => manager.prepare_reauth(account_id)?,
            None => manager.prepare_new_login_edition(edition)?,
        };
        Ok(captured.map(|account| map_workbuddy_account(account, None)))
    })
    .await
}

/// 在服务端这台机器上打开 WorkBuddy / WorkBuddy AI 桌面端（让用户在里面登录）。
pub(crate) async fn workbuddy_account_open_app_internal(
    edition: Option<WorkBuddyEdition>,
) -> Result<(), String> {
    let edition = edition.unwrap_or_else(crate::workbuddy_config::current_edition);
    tokio::task::spawn_blocking(move || open_workbuddy_edition(edition))
        .await
        .map_err(|error| error.to_string())?
}

fn open_workbuddy_edition(edition: WorkBuddyEdition) -> Result<(), String> {
    if try_open_workbuddy_edition(edition) {
        return Ok(());
    }
    log::warn!("[WorkBuddyAccount] 没能自动打开桌面端（版本: {edition:?}）");
    let app_name = edition.display_name();
    Err(AppError::localized(
        "workbuddy.account.open_failed",
        format!("没能打开 {app_name}，请手动打开。"),
        format!("Couldn't open {app_name}. Open it manually."),
    )
    .to_string())
}

fn try_open_workbuddy_edition(edition: WorkBuddyEdition) -> bool {
    #[cfg(target_os = "macos")]
    {
        let opened = |args: &[&str]| {
            std::process::Command::new("open")
                .args(args)
                .stdin(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        };
        opened(&["-b", edition.mac_bundle_id()])
            || edition
                .mac_app_names()
                .iter()
                .any(|app_name| opened(&["-a", app_name]))
    }
    #[cfg(windows)]
    {
        crate::workbuddy_config::find_windows_exe(edition).is_some_and(|exe| {
            std::process::Command::new(exe)
                .stdin(std::process::Stdio::null())
                .spawn()
                .is_ok()
        })
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let opened = |bin: &std::ffi::OsStr| {
            std::process::Command::new(bin)
                .stdin(std::process::Stdio::null())
                .spawn()
                .is_ok()
        };
        crate::workbuddy_config::find_linux_bin(edition).is_some_and(|bin| opened(bin.as_os_str()))
            || edition
                .linux_bin_names()
                .iter()
                .any(|bin| opened(std::ffi::OsStr::new(bin)))
    }
}

/// 这个 WorkBuddy 账号的套餐与积分。只有 WorkBuddy 正在运行、且它就是当前登着的号时才经
/// WorkBuddy 的本地 IPC 只读查一次（5 分钟内走缓存，`force` 跳过）；其他情况给上次缓存的结果
/// 和没刷新的原因。
pub(crate) async fn workbuddy_account_quota_internal(
    account_id: String,
    force: Option<bool>,
) -> Result<WorkBuddyQuota, String> {
    crate::services::workbuddy_account::account_quota(
        workbuddy_account_manager(),
        account_id,
        force.unwrap_or(false),
    )
    .await
    .map_err(|error| error.to_string())
}
