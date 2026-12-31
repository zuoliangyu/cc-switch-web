//! 检测并重启桌面版（Codex / Claude Desktop / Antigravity）。改了客户端配置后要重启才生效。
//!
//! 装没装、装在哪由 [`crate::desktop_app`] 和各应用的配置模块判断；这里管进程：在不在运行、
//! 请它退出、重新打开。找到的安装位置缓存到服务退出，没找到的 30 秒后重新找。只管运行
//! 服务端的这台机器，哪些请求能用见 [`crate::web_desktop_app`]。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::app_config::AppType;
use crate::sync_utils::MutexExt;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod cache;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod launch_env;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod process;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(any(target_os = "macos", target_os = "linux"))]
use unix as platform;
#[cfg(windows)]
use windows as platform;

/// 桌面版能不能重启、在不在运行。和应用页的 [`crate::desktop_app::DesktopAppStatus`]
/// （版本、安装路径）不是一回事。
#[derive(Debug, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopRestartStatus {
    pub(crate) supported: bool,
    pub(crate) installed: bool,
    pub(crate) running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) display_name: Option<String>,
}

fn desktop_app(id: &str) -> Option<AppType> {
    let app = id.parse::<AppType>().ok()?;
    // Grok Build Desktop only needs a restart after its own files changed, which the
    // `grokbuild-desktop-sync` event reports. The spec flag would offer one on every switch.
    (app.spec().desktop_app || app == AppType::GrokBuild).then_some(app)
}

fn display_name(app: &AppType) -> &'static str {
    match app {
        AppType::ClaudeDesktop => "Claude Desktop",
        AppType::Agy => "Antigravity",
        AppType::GrokBuild => "Grok Build Desktop",
        _ => "Codex",
    }
}

/// 正在进行的一次重启；后到的请求等它的结果。
type RestartSlot = OnceLock<Result<(), String>>;

#[derive(Clone, Default)]
pub(crate) struct DesktopApps {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    installations: Arc<Mutex<cache::Installations>>,
    restarts: Arc<Mutex<HashMap<AppType, Arc<RestartSlot>>>>,
}

impl DesktopApps {
    /// 同一个应用同时只重启一次：HTTP 请求可能同时到（两个标签页、连点两下），后到的等同一个
    /// 结果，不会停两次、开两次。上游只有一个窗口，没做这一层。
    fn restart_once(
        &self,
        app: &AppType,
        operation: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let slot = self
            .restarts
            .lock_recover()
            .entry(app.clone())
            .or_default()
            .clone();
        let result = slot.get_or_init(operation).clone();
        let mut restarts = self.restarts.lock_recover();
        if restarts
            .get(app)
            .is_some_and(|current| Arc::ptr_eq(current, &slot))
        {
            restarts.remove(app);
        }
        result
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
impl DesktopApps {
    pub(crate) fn status(
        &self,
        id: &str,
        force_refresh: bool,
    ) -> Result<DesktopRestartStatus, String> {
        let Some(app) = desktop_app(id) else {
            return Ok(DesktopRestartStatus::default());
        };
        // 服务跑在没有桌面的会话里：关得掉也开不回来，按不支持处理。
        if !platform::has_desktop_session() {
            return Ok(DesktopRestartStatus::default());
        }
        let target = self.target(&app, force_refresh)?;
        Ok(DesktopRestartStatus {
            supported: true,
            installed: target.is_some(),
            running: match target.as_deref() {
                Some(target) => platform::is_running(target, &app)?,
                None => false,
            },
            display_name: Some(display_name(&app).to_string()),
        })
    }

    pub(crate) fn restart(&self, id: &str) -> Result<(), String> {
        let app = desktop_app(id).ok_or("Desktop app controls are not supported")?;
        if !platform::has_desktop_session() {
            return Err(
                "CC Switch is not running in a desktop session, so it cannot reopen desktop apps"
                    .into(),
            );
        }
        self.restart_once(&app, || {
            let label = display_name(&app);
            let mut target = self.target(&app, false)?;
            // 更新会换掉 MSIX 包的目录或删掉主程序：停之前先重新找。动作有了副作用就不再重试。
            if target
                .as_deref()
                .is_some_and(|target| !platform::is_current(target, &app))
            {
                target = self.target(&app, true)?;
            }
            let target = target.ok_or_else(|| format!("{label} desktop app is not installed"))?;
            self.perform(&app, &target, || {
                platform::stop(&target, &app, label)?;
                platform::launch(&target, label)
            })
        })
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl DesktopApps {
    pub(crate) fn status(
        &self,
        _id: &str,
        _force_refresh: bool,
    ) -> Result<DesktopRestartStatus, String> {
        Ok(DesktopRestartStatus::default())
    }

    pub(crate) fn restart(&self, _id: &str) -> Result<(), String> {
        Err("Desktop app controls are not supported on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn simultaneous_restarts_of_one_app_run_once_and_share_the_result() {
        let apps = DesktopApps::default();
        let runs = AtomicUsize::new(0);
        let restart = |app: &AppType| {
            apps.restart_once(app, || {
                runs.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(300));
                Err("failed".into())
            })
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(|| restart(&AppType::Codex));
            while runs.load(Ordering::SeqCst) == 0 {
                std::thread::yield_now();
            }
            let second = scope.spawn(|| restart(&AppType::Codex));
            assert_eq!(first.join().unwrap(), Err("failed".into()));
            assert_eq!(second.join().unwrap(), Err("failed".into()));
        });
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // 上一次结束之后再点是新的一次，不沿用旧结果；不同应用互不影响。
        assert_eq!(apps.restart_once(&AppType::Codex, || Ok(())), Ok(()));
        assert!(restart(&AppType::Agy).is_err());
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn only_apps_with_a_restartable_desktop_version_are_accepted() {
        for id in ["codex", "claude-desktop", "agy"] {
            assert!(desktop_app(id).is_some(), "{id}");
        }
        for id in ["claude", "gemini", "opencode", "unknown", ""] {
            assert!(desktop_app(id).is_none(), "{id}");
        }
    }
}
