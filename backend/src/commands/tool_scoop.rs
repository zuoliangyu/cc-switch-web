//! scoop 渠道的升级命令：`scoop install -g` 装的应用在全局根目录，要带 `-g`，还要管理员
//! 权限。`.shim` 的解析见 `tool_lifecycle_command.rs`。
#[cfg(target_os = "windows")]
use super::{scoop_shim_app, sibling_bin_with_ext, win_quote_path_for_batch};

/// scoop app 名白名单 `[A-Za-z0-9._-]+`，另外挡掉含 `..` 和以 `-` 开头的。
///
/// app 名是从用户可写目录里的 `.shim` 读出来的，会原样拼进命令行；scoop 自己的 app 名只会
/// 用这些字符，出现别的就说明这份 `.shim` 不是 scoop 写的。
#[cfg(any(target_os = "windows", test))]
fn is_scoop_app_name(app: &str) -> bool {
    !app.is_empty()
        && !app.contains("..")
        && !app.starts_with('-')
        && app
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// 归一成可比较的写法：去引号和空白、统一成 `/`、去末尾的 `/`、小写。
#[cfg(any(target_os = "windows", test))]
fn normalize_dir(path: &str) -> String {
    path.trim()
        .trim_matches('"')
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// `<root>\shims` 的 root 是不是 scoop 的全局根目录：`SCOOP_GLOBAL`，没设就是
/// `%ProgramData%\scoop`。`scoop update <app>` 只查用户自己的根目录，全局装的会报没安装。
///
/// 没有读 scoop 自己 config.json 里的 `GLOBAL_PATH`，用它改过全局目录的认不出来。
#[cfg(any(target_os = "windows", test))]
fn scoop_shims_is_global(
    shims_dir: &str,
    scoop_global: Option<&str>,
    program_data: Option<&str>,
) -> bool {
    let non_blank = |value: Option<&str>| {
        value
            .map(normalize_dir)
            .filter(|value| !value.trim().is_empty())
    };
    let global_root = non_blank(scoop_global).unwrap_or_else(|| {
        let base = non_blank(program_data).unwrap_or_else(|| "c:/programdata".to_owned());
        format!("{base}/scoop")
    });
    normalize_dir(shims_dir)
        .rsplit_once('/')
        .is_some_and(|(root, _)| root == global_root)
}

#[cfg(target_os = "windows")]
fn env_dir(key: &str) -> Option<String> {
    std::env::var_os(key).map(|value| value.to_string_lossy().into_owned())
}

#[cfg(target_os = "windows")]
fn scoop_shim_root_is_global(bin_path: &str) -> bool {
    std::path::Path::new(bin_path).parent().is_some_and(|dir| {
        scoop_shims_is_global(
            &dir.to_string_lossy(),
            env_dir("SCOOP_GLOBAL").as_deref(),
            env_dir("ProgramData").as_deref(),
        )
    })
}

/// 用户自己那份 scoop 的启动脚本。全局根目录的 shims 里只有各应用的 shim，没有 scoop 本体。
/// `SCOOP` 设了就只认它，指向的目录里没有 `scoop.cmd` 时返回 None，不改用默认位置。
#[cfg(target_os = "windows")]
fn scoop_cmd_from_local_root(scoop: Option<&str>, user_profile: Option<&str>) -> Option<String> {
    let non_blank = |value: Option<&str>| {
        value
            .map(|value| value.trim().trim_end_matches(['\\', '/']).to_owned())
            .filter(|value| !value.is_empty())
    };
    let root = match non_blank(scoop) {
        Some(root) => root,
        None => format!("{}\\scoop", non_blank(user_profile)?),
    };
    let launcher = format!("{root}\\shims\\scoop.cmd");
    std::path::Path::new(&launcher)
        .is_file()
        .then_some(launcher)
}

/// scoop 渠道的升级命令：`<shims>/scoop.cmd update [-g] <app>`。用绝对路径而非裸 `scoop`——
/// 服务进程的 PATH 不保证含 scoop shims。app 名不合白名单、`scoop.cmd` 不在（自定义 root
/// 没装 scoop 本体等）时返回 None，由上层给出 unmanaged 提示，绝不回 npm。
#[cfg(target_os = "windows")]
pub(super) fn scoop_update_command(bin_path: &str, app: &str) -> Option<String> {
    if !is_scoop_app_name(app) {
        return None;
    }
    let (scoop, flag) = if scoop_shim_root_is_global(bin_path) {
        (
            scoop_cmd_from_local_root(
                env_dir("SCOOP").as_deref(),
                env_dir("USERPROFILE").as_deref(),
            )?,
            " -g",
        )
    } else {
        (
            sibling_bin_with_ext(bin_path, "scoop", &["cmd", "exe"])?,
            "",
        )
    };
    Some(format!(
        "{} update{flag} {app}",
        win_quote_path_for_batch(&scoop)
    ))
}

/// 当前进程是否拿着已启用的管理员组令牌。未提升的进程里这个组是「仅拒绝」，返回 false；
/// 查不出来也按没有权限处理。
#[cfg(target_os = "windows")]
pub(super) fn process_elevated() -> bool {
    use windows_sys::Win32::Security::{
        CheckTokenMembership, CreateWellKnownSid, WinBuiltinAdministratorsSid,
        SECURITY_MAX_SID_SIZE,
    };

    // 按 u32 对齐的栈上缓冲区，SID 里有 u32 字段。
    let mut sid = [0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
    let mut sid_len = std::mem::size_of_val(&sid) as u32;
    let mut member = 0;
    // SAFETY: 缓冲区和长度都是本地变量，长度与缓冲区一致；空令牌表示当前线程的有效令牌。
    unsafe {
        let sid = sid.as_mut_ptr().cast();
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            std::ptr::null_mut(),
            sid,
            &mut sid_len,
        ) != 0
            && CheckTokenMembership(std::ptr::null_mut(), sid, &mut member) != 0
            && member != 0
    }
}

/// 全局安装、又没有管理员权限时，返回要给用户看的原因，调用方据此不执行命令。
///
/// 不能等执行完看退出码：scoop 这时只打印一句提示，`scoop.cmd` 仍返回 0，看起来像升级成功。
/// `elevated` 由调用方传入，用例不必真的提权。
#[cfg(target_os = "windows")]
pub(super) fn scoop_global_update_denied(
    bin_path: &str,
    elevated: impl Fn() -> bool,
) -> Option<String> {
    let app = scoop_shim_app(bin_path).filter(|app| is_scoop_app_name(app))?;
    if !scoop_shim_root_is_global(bin_path) || elevated() {
        return None;
    }
    Some(format!(
        "Updating the global Scoop app {app} needs administrator rights, and CC Switch is not running as administrator, so nothing was changed. Run this in an administrator terminal: scoop update -g {app}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_root_follows_scoop_global_then_program_data() {
        let default = Some(r"C:\ProgramData");
        for (shims, scoop_global, program_data, expected) in [
            (r"C:\ProgramData\scoop\shims", None, default, true),
            (r"D:\global\scoop\shims", None, Some(r"D:\global\"), true),
            // 用户自己的根目录、自定义位置都不算全局
            (r"D:\home\scoop\shims", None, default, false),
            (r"D:\apps\Scoop\shims", None, default, false),
            // SCOOP_GLOBAL 设了就顶替默认位置
            (
                r"D:\scoop-global\shims",
                Some(r"D:\scoop-global"),
                default,
                true,
            ),
            (
                r"C:\ProgramData\scoop\shims",
                Some(r"D:\scoop-global"),
                default,
                false,
            ),
            // 大小写、分隔符、末尾斜杠、引号不影响
            ("c:/PROGRAMDATA/Scoop/shims/", None, default, true),
            (
                r"C:\ProgramData\scoop\shims",
                Some("\"C:\\ProgramData\\scoop\" "),
                None,
                true,
            ),
            // 变量缺失或空白时按默认位置
            (r"C:\ProgramData\scoop\shims", None, None, true),
            (r"C:\ProgramData\scoop\shims", Some("  "), default, true),
            ("shims", None, default, false),
            ("", None, default, false),
        ] {
            assert_eq!(
                scoop_shims_is_global(shims, scoop_global, program_data),
                expected,
                "{shims} {scoop_global:?} {program_data:?}"
            );
        }
    }

    #[test]
    fn app_name_whitelist() {
        for app in ["claude-code", "oh-my-pi", "opencode2", "node.js", "a_b-c.1"] {
            assert!(is_scoop_app_name(app), "{app}");
        }
        for app in [
            "", " ", "a b", "a&b", "a;b", "$app", "a\"b", "a'b", "..", "a..b", "中文", "a/b",
            "a\\b", "a|b", "a>b", "a<b", "a%b", "a^b", "-g", "a\nb",
        ] {
            assert!(!is_scoop_app_name(app), "{app:?}");
        }
    }

    #[cfg(target_os = "windows")]
    mod windows {
        use super::super::super::{
            anchored_command_from_paths, checked_windows_update_command, infer_install_source,
            resolve_update_command, ToolInstallation, UpdateCommand,
        };
        use super::*;
        use crate::test_support::EnvVars;
        use std::path::Path;

        struct Layout {
            _global: tempfile::TempDir,
            _local: tempfile::TempDir,
            launcher: String,
            scoop: String,
            _env: EnvVars,
        }

        fn write_shim(root: &Path, app: &str) -> String {
            let shims = root.join("shims");
            std::fs::create_dir_all(&shims).unwrap();
            let launcher = shims.join("claude.exe");
            std::fs::write(&launcher, b"MZ\x90\x00").unwrap();
            // 旁边有 npm 也不能改用 npm 升级
            std::fs::write(shims.join("npm.cmd"), "").unwrap();
            let target = root.join("apps").join(app).join("current/claude.exe");
            std::fs::write(
                shims.join("claude.shim"),
                format!("path = \"{}\"\r\n", target.display()),
            )
            .unwrap();
            launcher.to_string_lossy().into_owned()
        }

        /// 真实的全局布局：全局 shims 里没有 `scoop.cmd`，scoop 本体只在用户自己的根目录。
        fn global_layout() -> Layout {
            let global = tempfile::tempdir().unwrap();
            let local = tempfile::tempdir().unwrap();
            let launcher = write_shim(global.path(), "claude-code");
            let scoop = local.path().join("shims").join("scoop.cmd");
            std::fs::create_dir_all(scoop.parent().unwrap()).unwrap();
            std::fs::write(&scoop, "").unwrap();
            let env = EnvVars::new()
                .set("SCOOP", local.path())
                .set("SCOOP_GLOBAL", global.path());
            Layout {
                launcher,
                scoop: scoop.to_string_lossy().into_owned(),
                _global: global,
                _local: local,
                _env: env,
            }
        }

        fn install(path: &str) -> ToolInstallation {
            ToolInstallation {
                path: path.to_string(),
                version: Some("1.0.0".to_string()),
                runnable: true,
                error: None,
                exited_with_error: false,
                source: infer_install_source(Path::new(path)).to_string(),
                is_path_default: true,
                real: Path::new(path).to_path_buf(),
            }
        }

        #[test]
        #[serial_test::serial]
        fn global_install_updates_with_the_local_launcher_and_global_flag() {
            let layout = global_layout();
            let expected = format!(
                "{} update -g claude-code",
                win_quote_path_for_batch(&layout.scoop)
            );
            assert_eq!(
                anchored_command_from_paths("claude", &layout.launcher, &layout.launcher)
                    .as_deref(),
                Some(expected.as_str())
            );
            assert_eq!(
                resolve_update_command("claude", &[install(&layout.launcher)]),
                UpdateCommand::Anchored(expected)
            );
        }

        #[test]
        #[serial_test::serial]
        fn global_update_is_refused_without_administrator_rights() {
            let layout = global_layout();
            let installs = [install(&layout.launcher)];
            let error =
                checked_windows_update_command("claude", &installs, None, || false).unwrap_err();
            assert!(error.contains("administrator rights"), "{error}");
            assert!(error.contains("scoop update -g claude-code"), "{error}");
            assert_eq!(
                checked_windows_update_command("claude", &installs, None, || true),
                Ok(format!(
                    "{} update -g claude-code",
                    win_quote_path_for_batch(&layout.scoop)
                ))
            );
        }

        #[test]
        #[serial_test::serial]
        fn local_install_needs_no_administrator_rights() {
            let root = tempfile::tempdir().unwrap();
            let _env = EnvVars::new().remove("SCOOP_GLOBAL");
            let launcher = write_shim(root.path(), "claude-code");
            let scoop = root.path().join("shims").join("scoop.cmd");
            std::fs::write(&scoop, "").unwrap();
            assert_eq!(
                checked_windows_update_command("claude", &[install(&launcher)], None, || false),
                Ok(format!(
                    "{} update claude-code",
                    win_quote_path_for_batch(&scoop.to_string_lossy())
                ))
            );
        }

        #[test]
        fn local_root_launcher_prefers_scoop_env_and_never_falls_back() {
            let write = |root: &Path| {
                let cmd = root.join("shims").join("scoop.cmd");
                std::fs::create_dir_all(cmd.parent().unwrap()).unwrap();
                std::fs::write(&cmd, "").unwrap();
                cmd.to_string_lossy().into_owned()
            };
            let scoop_dir = tempfile::tempdir().unwrap();
            let home = tempfile::tempdir().unwrap();
            let empty = tempfile::tempdir().unwrap();
            let scoop_cmd = write(scoop_dir.path());
            let home_cmd = write(&home.path().join("scoop"));
            let scoop_root = scoop_dir.path().to_string_lossy();
            let home_root = home.path().to_string_lossy();

            assert_eq!(
                scoop_cmd_from_local_root(Some(&scoop_root), Some(&home_root)),
                Some(scoop_cmd)
            );
            for blank in [None, Some(""), Some("  ")] {
                assert_eq!(
                    scoop_cmd_from_local_root(blank, Some(&home_root)).as_ref(),
                    Some(&home_cmd),
                    "{blank:?}"
                );
            }
            assert_eq!(
                scoop_cmd_from_local_root(Some(&empty.path().to_string_lossy()), Some(&home_root)),
                None
            );
            assert_eq!(scoop_cmd_from_local_root(None, None), None);
        }

        #[test]
        #[serial_test::serial]
        fn shim_with_unsafe_app_name_stays_unmanaged() {
            let _env = EnvVars::new().remove("SCOOP_GLOBAL");
            for app in ["claude code", "a&b", "a;b", "$x", "a'b", "a%b", "中文"] {
                let root = tempfile::tempdir().unwrap();
                let launcher = write_shim(root.path(), app);
                std::fs::write(root.path().join("shims").join("scoop.cmd"), "").unwrap();
                for tool in ["claude", "codex"] {
                    assert_eq!(
                        resolve_update_command(tool, &[install(&launcher)]),
                        UpdateCommand::Unmanaged,
                        "{app} {tool}"
                    );
                }
            }
        }
    }
}
