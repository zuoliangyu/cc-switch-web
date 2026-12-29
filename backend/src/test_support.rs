//! Helpers shared by unit tests.

use std::ffi::{OsStr, OsString};
use std::path::Path;

/// Process environment changes that last as long as the guard. On drop every
/// variable goes back to what it was before (set again, or removed if it was
/// unset), last change first.
#[must_use]
pub(crate) struct EnvVars(Vec<(&'static str, Option<OsString>)>);

impl EnvVars {
    pub(crate) fn new() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn set(mut self, key: &'static str, value: impl AsRef<OsStr>) -> Self {
        self.0.push((key, std::env::var_os(key)));
        std::env::set_var(key, value);
        self
    }

    pub(crate) fn remove(mut self, key: &'static str) -> Self {
        self.0.push((key, std::env::var_os(key)));
        std::env::remove_var(key);
        self
    }

    /// 有些路径不跟着主目录走，直接读这几个环境变量（Claude Desktop 的配置目录在 Windows 上读
    /// `LOCALAPPDATA`、Linux 上读 `XDG_CONFIG_HOME`）。只换主目录的话，用例会写到用户真实的配置里。
    /// `dirs::data_local_dir()` 一类在 Windows 上走系统接口、不看环境变量，这里隔离不了。
    pub(crate) fn app_dirs_under(self, home: &Path) -> Self {
        self.set("LOCALAPPDATA", home.join("AppData").join("Local"))
            .set("APPDATA", home.join("AppData").join("Roaming"))
            .set("XDG_CONFIG_HOME", home.join(".config"))
    }
}

impl Drop for EnvVars {
    fn drop(&mut self) {
        for (key, previous) in self.0.drain(..).rev() {
            match previous {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

/// A temporary directory as `CC_SWITCH_TEST_HOME`, with the per-user app
/// directories (`LOCALAPPDATA`, `APPDATA`, `XDG_CONFIG_HOME`) inside it and
/// settings reloaded from it. On drop the previous home comes back and settings
/// are reloaded again.
pub(crate) struct TestHome {
    env: Option<EnvVars>,
    dir: tempfile::TempDir,
}

impl TestHome {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().expect("create test home");
        let env = EnvVars::new()
            .set("CC_SWITCH_TEST_HOME", dir.path())
            .app_dirs_under(dir.path());
        crate::settings::reload_settings().expect("reload settings for test home");
        Self {
            env: Some(env),
            dir,
        }
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for TestHome {
    fn drop(&mut self) {
        drop(self.env.take());
        let _ = crate::settings::reload_settings();
    }
}

/// A temporary directory as `HOME`, `USERPROFILE` and `CC_SWITCH_TEST_HOME`, with
/// the per-user app directories inside it. All of them come back on drop.
/// Settings are not reloaded.
pub(crate) struct TempUserHome {
    _env: EnvVars,
    dir: tempfile::TempDir,
}

impl TempUserHome {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().expect("create temp user home");
        let env = EnvVars::new()
            .set("HOME", dir.path())
            .set("USERPROFILE", dir.path())
            .set("CC_SWITCH_TEST_HOME", dir.path())
            .app_dirs_under(dir.path());
        Self { _env: env, dir }
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// 用例写文件前的最后一道检查：目标在这台电脑真实的用户目录里（系统临时目录除外）就让用例失败，
/// 不写。漏了隔离的用例会在这里报错，而不是改掉用户正在用的配置。
///
/// 只管经过 `config::stage_write` 的写入（各应用的客户端配置都走它），直接调 `std::fs` 的管不到。
pub(crate) fn assert_not_real_user_file(path: &Path) {
    if let Some(home) = dirs::home_dir() {
        assert!(
            !is_real_user_file(path, &home, &std::env::temp_dir()),
            "用例没有隔离，差点写到真实的用户目录：{}",
            path.display()
        );
    }
}

fn is_real_user_file(path: &Path, home: &Path, temp: &Path) -> bool {
    // `home` 在 Windows 上取自系统接口，改环境变量不影响它；默认的临时目录也在它下面
    path.starts_with(home)
        && !path.starts_with(temp)
        && !path.starts_with(home.join("AppData").join("Local").join("Temp"))
}

/// Whether some file directly inside `dir` holds exactly `bytes`. Used to check that
/// data a user could still recover by hand was kept rather than overwritten.
pub(crate) fn dir_holds_file_with(dir: &Path, bytes: &[u8]) -> bool {
    std::fs::read_dir(dir)
        .expect("read dir")
        .flatten()
        .filter(|entry| entry.path().is_file())
        .any(|entry| std::fs::read(entry.path()).is_ok_and(|content| content == bytes))
}

mod tests {
    use super::{EnvVars, TempUserHome, TestHome};
    use std::path::Path;

    /// Claude Desktop 的配置、配置库和 VS Code（Copilot）读的 `APPDATA` 都落在临时目录里。
    /// 从前只换主目录，用例把测试内容写进了用户真实的 `Claude-3p\configLibrary`。
    fn assert_app_dirs_are_inside(home: &Path) {
        for path in [
            crate::claude_desktop_config::get_config_library_path().unwrap(),
            crate::claude_desktop_config::get_default_config_library_path().unwrap(),
        ] {
            assert!(path.starts_with(home), "{} 不在临时目录里", path.display());
        }
        let live = crate::claude_desktop_config::client_config_files();
        assert!(!live.is_empty());
        for path in live {
            assert!(path.starts_with(home), "{} 不在临时目录里", path.display());
        }
        for key in ["LOCALAPPDATA", "APPDATA", "XDG_CONFIG_HOME"] {
            let dir = std::env::var_os(key).expect(key);
            assert!(Path::new(&dir).starts_with(home), "{key} 不在临时目录里");
        }
    }

    #[test]
    #[serial_test::serial]
    fn test_homes_keep_claude_desktop_paths_inside_the_temporary_directory() {
        let before = std::env::var_os("LOCALAPPDATA");
        {
            let home = TestHome::new();
            assert_app_dirs_are_inside(home.path());
        }
        assert_eq!(std::env::var_os("LOCALAPPDATA"), before);
        {
            let _settings = TestHome::new();
            let home = TempUserHome::new();
            assert_app_dirs_are_inside(home.path());
        }
        assert_eq!(std::env::var_os("LOCALAPPDATA"), before);
    }

    // Each test below uses its own variable names, so they need no #[serial].

    #[test]
    fn writes_into_the_real_user_directory_are_refused() {
        let home = Path::new("/users/someone");
        let temp = Path::new("/users/someone/tmp");
        let real = |path: &str| super::is_real_user_file(Path::new(path), home, temp);
        assert!(real("/users/someone/.claude/settings.json"));
        assert!(real("/users/someone/AppData/Local/Claude-3p/config.json"));
        assert!(!real("/users/someone/tmp/.abc/settings.json"));
        assert!(!real("/users/someone/AppData/Local/Temp/.abc/a.json"));
        assert!(!real("/users/someone-else/a.json"));
    }

    /// 父目录不存在，检查失效时写入也只会报错，不会留下文件。
    #[test]
    fn the_shared_writer_checks_before_touching_the_disk() {
        let Some(home) = dirs::home_dir() else {
            return;
        };
        // 有的环境（容器）把主目录设在临时目录里，那里本来就允许写
        let path = home.join("cc-switch-test-guard").join("a.json");
        if !super::is_real_user_file(&path, &home, &std::env::temp_dir()) {
            return;
        }
        let result = std::panic::catch_unwind(|| crate::config::atomic_write(&path, b"{}"));
        assert!(result.is_err());
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn env_vars_restores_set_values_and_removes_new_ones() {
        std::env::set_var("CCS_ENV_VARS_TEST_SET", "before");
        std::env::set_var("CCS_ENV_VARS_TEST_REMOVED", "kept");
        std::env::remove_var("CCS_ENV_VARS_TEST_UNSET");
        let env = EnvVars::new()
            .set("CCS_ENV_VARS_TEST_SET", "during")
            .set("CCS_ENV_VARS_TEST_UNSET", "during")
            .remove("CCS_ENV_VARS_TEST_REMOVED");
        assert_eq!(
            std::env::var("CCS_ENV_VARS_TEST_SET").as_deref(),
            Ok("during")
        );
        assert_eq!(
            std::env::var("CCS_ENV_VARS_TEST_UNSET").as_deref(),
            Ok("during")
        );
        assert!(std::env::var_os("CCS_ENV_VARS_TEST_REMOVED").is_none());

        drop(env);
        assert_eq!(
            std::env::var("CCS_ENV_VARS_TEST_SET").as_deref(),
            Ok("before")
        );
        assert!(std::env::var_os("CCS_ENV_VARS_TEST_UNSET").is_none());
        assert_eq!(
            std::env::var("CCS_ENV_VARS_TEST_REMOVED").as_deref(),
            Ok("kept")
        );
    }

    #[test]
    fn env_vars_setting_one_variable_twice_restores_the_original() {
        std::env::set_var("CCS_ENV_VARS_TEST_TWICE", "original");
        let env = EnvVars::new()
            .set("CCS_ENV_VARS_TEST_TWICE", "first")
            .set("CCS_ENV_VARS_TEST_TWICE", "second");
        assert_eq!(
            std::env::var("CCS_ENV_VARS_TEST_TWICE").as_deref(),
            Ok("second")
        );

        drop(env);
        assert_eq!(
            std::env::var("CCS_ENV_VARS_TEST_TWICE").as_deref(),
            Ok("original")
        );
    }
}
