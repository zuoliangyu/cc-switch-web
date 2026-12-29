//! Windows 上找工具、跑安装脚本用的 PATH：补齐进程环境里缺的注册表变量，规范化并去重
//! 各段路径，必要时把目录联接换成它指向的真实目录。注册表只读。
use std::path::{Path, PathBuf};

#[cfg(target_os = "windows")]
use super::{expand_env_chars, fnm_default_alias_dir_candidates};

/// 用户级与机器级环境变量的注册表键，只读打开。
#[cfg(target_os = "windows")]
pub(super) struct WindowsRegistryEnv {
    user: Option<winreg::RegKey>,
    machine: Option<winreg::RegKey>,
}

#[cfg(target_os = "windows")]
impl WindowsRegistryEnv {
    pub(super) fn open() -> Self {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        use winreg::RegKey;

        Self {
            user: RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey("Environment")
                .ok(),
            machine: RegKey::predef(HKEY_LOCAL_MACHINE)
                .open_subkey("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment")
                .ok(),
        }
    }

    fn user_value(&self, name: &str) -> Option<String> {
        self.user.as_ref()?.get_value(name).ok()
    }

    fn machine_value(&self, name: &str) -> Option<String> {
        self.machine.as_ref()?.get_value(name).ok()
    }

    /// 进程环境里有就用它，没有再依次看用户级、机器级；空白值视为没有。
    pub(super) fn var_os(&self, name: &str) -> Option<std::ffi::OsString> {
        pick_env_value(
            std::env::var_os(name),
            || self.user_value(name),
            || self.machine_value(name),
            expand_env_chars,
        )
    }
}

#[cfg(any(target_os = "windows", test))]
fn pick_env_value(
    process: Option<std::ffi::OsString>,
    user: impl FnOnce() -> Option<String>,
    machine: impl FnOnce() -> Option<String>,
    expand: impl Fn(&str) -> String,
) -> Option<std::ffi::OsString> {
    let expanded = |raw: Option<String>| {
        raw.map(|raw| expand(&raw))
            .filter(|value| !value.trim().is_empty())
            .map(std::ffi::OsString::from)
    };
    process
        .filter(|value| !value.to_string_lossy().trim().is_empty())
        .or_else(|| expanded(user()))
        .or_else(|| expanded(machine()))
}

/// The "effective PATH" used for CLI detection and lifecycle commands. On Windows
/// the inherited process PATH can be incomplete — most notably after an in-app self-update,
/// where the MSI/WiX-auto-launched process inherits only the machine-level PATH
/// and drops the user-level PATH (see #6061). Any CLI installed in a user-PATH
/// location (winget Claude `%LOCALAPPDATA%\Programs\claude`, the standalone
/// Codex installer `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin`, a custom npm
/// prefix `D:\npm-global`, …) then reads as "not installed".
///
/// Reconstruct the effective PATH by merging the process PATH with the machine
/// and user registry PATH values (`REG_EXPAND_SZ` expanded), so detection sees
/// the same installations a freshly logged-in shell would — regardless of how
/// the current process was launched. Process entries are kept first (a runtime
/// override wins); registry entries fill whatever the process is missing;
/// duplicates are removed. fnm 的默认 Node 别名目录排在最后。
///
/// See `env_checker::check_system_env` for the same set of registry keys.
#[cfg(target_os = "windows")]
pub(crate) fn effective_path_string() -> String {
    let registry = WindowsRegistryEnv::open();
    let process = std::env::var_os("PATH")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let expanded = |raw: Option<String>| raw.map(|raw| expand_env_chars(&raw)).unwrap_or_default();
    compose_effective_path(
        &process,
        &expanded(registry.user_value("Path")),
        &expanded(registry.machine_value("Path")),
        fnm_default_alias_dir_candidates(
            registry.var_os("FNM_DIR"),
            &crate::config::get_home_dir(),
            dirs::data_dir(),
        ),
        is_redirection_trust_enforced(),
    )
}

#[cfg(target_os = "windows")]
fn compose_effective_path(
    process: &str,
    user: &str,
    machine: &str,
    fnm_candidates: Vec<PathBuf>,
    redirection_guard: bool,
) -> String {
    let fnm = collect_existing_fnm_dirs_with(fnm_candidates, redirection_guard, |dir| dir.is_dir());
    let merged = merge_path_segments_win(&[process, user, machine, &fnm]);
    if redirection_guard {
        expand_reparse_path_segments_win(&merged)
    } else {
        merged
    }
}

/// 本进程是否受 RedirectionGuard（`ProcessRedirectionTrustPolicy`）限制。msiexec 拉起的
/// 进程会继承它，之后凡是普通用户建的目录联接都打不开（错误 448），nvm、fnm 的当前版本
/// 目录就会被看成不存在。
#[cfg(target_os = "windows")]
pub(super) fn is_redirection_trust_enforced() -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessMitigationPolicy, ProcessRedirectionTrustPolicy,
    };

    // PROCESS_MITIGATION_REDIRECTION_TRUST_POLICY 就是一个 DWORD，最低位是
    // EnforceRedirectionTrustPolicy。
    let mut flags = 0u32;
    // SAFETY: 缓冲区是本地的 u32，长度与传入的大小一致；伪句柄不用关闭。
    let ok = unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            ProcessRedirectionTrustPolicy,
            (&mut flags as *mut u32).cast(),
            std::mem::size_of::<u32>(),
        )
    };
    ok != 0 && flags & 1 != 0
}

#[cfg(target_os = "windows")]
fn collect_existing_fnm_dirs_with(
    candidates: Vec<PathBuf>,
    redirection_guard: bool,
    is_dir: impl Fn(&Path) -> bool,
) -> String {
    candidates
        .into_iter()
        .filter(|dir| {
            if redirection_guard {
                resolve_windows_reparse_path(dir)
                    .as_deref()
                    .map_or_else(|| is_dir(dir), &is_dir)
            } else {
                is_dir(dir)
            }
        })
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(";")
}

/// 返回规范化后的一段路径（去引号、合并重复的反斜杠）和用来去重的键（不分大小写、
/// 不计末尾反斜杠）。
#[cfg(any(target_os = "windows", test))]
fn normalize_windows_path_segment(raw: &str) -> Option<(String, String)> {
    let mut s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s = s[1..s.len() - 1].trim();
    }
    if s.is_empty() {
        return None;
    }

    let has_unc_prefix = s.starts_with(r"\\");
    let rest = if has_unc_prefix {
        s.trim_start_matches('\\')
    } else {
        s
    };
    let mut collapsed = String::with_capacity(s.len());
    if has_unc_prefix {
        collapsed.push_str(r"\\");
    }
    let mut prev_slash = false;
    for ch in rest.chars() {
        if ch == '\\' {
            if !prev_slash {
                collapsed.push('\\');
            }
            prev_slash = true;
        } else {
            collapsed.push(ch);
            prev_slash = false;
        }
    }

    let is_drive_root = collapsed.len() == 3
        && collapsed.as_bytes()[0].is_ascii_alphabetic()
        && collapsed.as_bytes()[1] == b':'
        && collapsed.ends_with('\\');
    let dedup = if is_drive_root || collapsed == r"\\" || collapsed == r"\" {
        collapsed.as_str()
    } else {
        collapsed.trim_end_matches('\\')
    };
    let key = dedup.to_ascii_lowercase();
    Some((collapsed, key))
}

/// Merge several Windows PATH strings (`;`-separated) in order, keeping only
/// the first occurrence of each segment (case-insensitive). Process segments
/// come first to respect runtime overrides, followed by user- and
/// machine-level registry segments.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn merge_path_segments_win(parts: &[&str]) -> String {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut merged: Vec<String> = Vec::new();
    for part in parts {
        for seg in part.split(';') {
            let Some((normalized, key)) = normalize_windows_path_segment(seg) else {
                continue;
            };
            if seen.insert(key) {
                merged.push(normalized);
            }
        }
    }
    merged.join(";")
}

/// 把每段 PATH 里的目录联接 / 符号链接换成真实目录，排在原来那段前面。
///
/// 逐级用 `symlink_metadata` + `read_link` 读（打开的是链接本身，不穿过它），所以进程受
/// RedirectionGuard 限制时也能解析；`std::fs::canonicalize` 那时会失败（#8891）。
#[cfg(target_os = "windows")]
fn expand_reparse_path_segments_win(path_list: &str) -> String {
    expand_reparse_path_segments_win_with(path_list, resolve_windows_reparse_path)
}

#[cfg(target_os = "windows")]
fn expand_reparse_path_segments_win_with(
    path_list: &str,
    resolve: impl Fn(&Path) -> Option<PathBuf>,
) -> String {
    let mut expanded: Vec<String> = Vec::new();
    for seg in path_list.split(';') {
        let Some((segment, _)) = normalize_windows_path_segment(seg) else {
            continue;
        };
        if let Some(resolved) = resolve(Path::new(&segment)) {
            let resolved = resolved.to_string_lossy().into_owned();
            if !resolved.is_empty() {
                expanded.push(resolved);
            }
        }
        expanded.push(segment);
    }
    let refs: Vec<&str> = expanded.iter().map(String::as_str).collect();
    merge_path_segments_win(&refs)
}

#[cfg(target_os = "windows")]
fn resolve_windows_reparse_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    use std::path::Component;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const MAX_REPARSE_HOPS: usize = 16;

    let mut current = path.to_path_buf();
    let mut saw_reparse = false;

    for _ in 0..MAX_REPARSE_HOPS {
        let mut rebuilt = PathBuf::new();
        let mut redirected = false;

        let mut components = current.components();
        while let Some(component) = components.next() {
            match component {
                Component::Prefix(prefix) => rebuilt.push(prefix.as_os_str()),
                Component::RootDir => rebuilt.push(component.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    rebuilt.pop();
                }
                Component::Normal(part) => {
                    rebuilt.push(part);
                    let Ok(meta) = std::fs::symlink_metadata(&rebuilt) else {
                        rebuilt.extend(components);
                        break;
                    };
                    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
                        && !meta.file_type().is_symlink()
                    {
                        continue;
                    }
                    let Some(target) = std::fs::read_link(&rebuilt)
                        .ok()
                        .and_then(|raw| normalize_windows_reparse_target(&raw))
                    else {
                        continue;
                    };
                    if target.is_absolute() {
                        rebuilt = target;
                    } else {
                        rebuilt.pop();
                        rebuilt.push(target);
                    }
                    rebuilt.extend(components);
                    redirected = true;
                    saw_reparse = true;
                    break;
                }
            }
        }

        current = rebuilt;
        if !redirected {
            break;
        }
    }

    (saw_reparse
        && !current
            .to_string_lossy()
            .eq_ignore_ascii_case(&path.to_string_lossy()))
    .then_some(current)
}

/// 去掉 `\\?\`（`canonicalize` 加的）和 `\??\`（重解析点里存的）前缀；盘符和 UNC 以外的
/// 写法（如 `\\?\Volume{…}`）去掉就找不到了，原样返回。
#[cfg(any(target_os = "windows", test))]
fn strip_windows_reparse_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\??\UNC\"))
    {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(local) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix(r"\??\"))
    {
        let bytes = local.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            PathBuf::from(local)
        } else {
            path.to_path_buf()
        }
    } else {
        path.to_path_buf()
    }
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_reparse_target(raw_target: &Path) -> Option<PathBuf> {
    let normalized = strip_windows_reparse_prefix(raw_target);
    let raw = normalized.to_string_lossy();
    if raw.starts_with(r"\\?\") || raw.starts_with(r"\??\") {
        return None;
    }
    Some(normalized)
}

/// Convert a canonicalized Windows path back to the form accepted by shell
/// commands. `std::fs::canonicalize` prefixes local paths with `\\?\` (and UNC
/// paths with `\\?\UNC\`), but `cmd.exe` cannot `call` a batch file through
/// those verbatim paths and reports "The system cannot find the path
/// specified." Direct Win32 executable launches accept the prefix; batch
/// scripts do not.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_shell_compatible_path(path: &Path) -> PathBuf {
    strip_windows_reparse_prefix(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_value_prefers_process_then_user_then_machine_and_skips_blank() {
        let expand = |raw: &str| raw.replace("%ROOT%", r"D:\root");
        let pick = |process: Option<&str>, user: Option<&str>, machine: Option<&str>| {
            pick_env_value(
                process.map(Into::into),
                || user.map(str::to_owned),
                || machine.map(str::to_owned),
                expand,
            )
            .map(|value| value.to_string_lossy().into_owned())
        };

        assert_eq!(
            pick(Some(r"C:\p"), Some(r"C:\u"), Some(r"C:\m")).as_deref(),
            Some(r"C:\p")
        );
        assert_eq!(
            pick(None, Some(r"%ROOT%\nvm"), Some(r"C:\m")).as_deref(),
            Some(r"D:\root\nvm")
        );
        assert_eq!(
            pick(Some("  "), Some(""), Some(r"C:\m")).as_deref(),
            Some(r"C:\m")
        );
        assert_eq!(pick(None, Some(" "), None), None);
    }

    #[test]
    fn merge_path_segments_win_normalizes_and_deduplicates() {
        assert_eq!(
            merge_path_segments_win(&[r"C:\a;C:\B;%SystemRoot%\system32", r"C:\b;C:\a", "",]),
            r"C:\a;C:\B;%SystemRoot%\system32"
        );
        assert_eq!(
            merge_path_segments_win(&[
                r#" "D:\apps\Author Software\nvm\\.nodejs" ; C:\tools\ ; \\server\share\\bin "#,
                r"c:\tools;d:\apps\author software\nvm\.nodejs;C:\;c:\",
            ]),
            r"D:\apps\Author Software\nvm\.nodejs;C:\tools\;\\server\share\bin;C:\"
        );
    }

    #[test]
    fn reparse_prefix_is_stripped_only_for_drive_and_unc_paths() {
        for volume in [
            r"\\?\Volume{12345678-1234-1234-1234-1234567890ab}\",
            r"\??\Volume{12345678-1234-1234-1234-1234567890ab}\",
        ] {
            assert_eq!(
                strip_windows_reparse_prefix(Path::new(volume)),
                PathBuf::from(volume)
            );
            assert_eq!(normalize_windows_reparse_target(Path::new(volume)), None);
        }
        for (raw, expected) in [
            (r"\??\C:\nvm\v22", r"C:\nvm\v22"),
            (r"\??\UNC\server\share\node", r"\\server\share\node"),
            (r"..\v22", r"..\v22"),
        ] {
            assert_eq!(
                normalize_windows_reparse_target(Path::new(raw)),
                Some(PathBuf::from(expected))
            );
        }
    }

    #[cfg(target_os = "windows")]
    mod windows {
        use super::*;
        use std::os::windows::process::CommandExt;

        fn junction(link: &Path, target: &Path) {
            let status = std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .creation_flags(super::super::super::CREATE_NO_WINDOW)
                .status()
                .expect("mklink /J should execute");
            assert!(status.success(), "mklink /J failed: {status}");
        }

        fn same_path(left: &Path, right: &Path) -> bool {
            left.to_string_lossy()
                .eq_ignore_ascii_case(&right.to_string_lossy())
        }

        #[test]
        fn expand_reparse_prepends_resolved_targets_and_dedupes() {
            let expanded = expand_reparse_path_segments_win_with(
                r"C:\Tools;C:\nvm\.nodejs;C:\Windows\system32;C:\nvm\.shim",
                |path| {
                    (path == Path::new(r"C:\nvm\.nodejs")).then(|| PathBuf::from(r"C:\nvm\.shim"))
                },
            );
            assert_eq!(
                expanded,
                r"C:\Tools;C:\nvm\.shim;C:\nvm\.nodejs;C:\Windows\system32"
            );
        }

        #[test]
        fn resolve_reparse_dereferences_junction_and_nested_bin() {
            let dir = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(dir.path()).unwrap();
            let root = windows_shell_compatible_path(&root);
            let real_root = root.join("real_shim");
            let real_bin = real_root.join("bin");
            std::fs::create_dir_all(&real_bin).unwrap();
            let link = root.join(".nodejs");
            junction(&link, &real_root);

            assert!(same_path(
                &resolve_windows_reparse_path(&link).unwrap(),
                &real_root
            ));
            assert!(same_path(
                &resolve_windows_reparse_path(&link.join("bin")).unwrap(),
                &real_bin
            ));
            // 普通目录和不存在的路径不改写。
            assert_eq!(resolve_windows_reparse_path(&real_bin), None);
            assert_eq!(resolve_windows_reparse_path(&root.join("missing")), None);

            let expanded = expand_reparse_path_segments_win(&format!(
                r"{}\\.nodejs;{}",
                root.display(),
                real_bin.display()
            ));
            let segments: Vec<_> = expanded.split(';').collect();
            assert_eq!(segments.len(), 3, "{expanded}");
            assert!(same_path(Path::new(segments[0]), &real_root), "{expanded}");
        }

        #[test]
        fn effective_path_expands_junctions_only_under_redirection_guard() {
            use windows_sys::Win32::System::Threading::{
                ProcessRedirectionTrustPolicy, SetProcessMitigationPolicy,
            };

            const CHILD: &str = "CC_SWITCH_TEST_REDIRECTION_GUARD_DIR";
            const NAME: &str = "commands::tool_management::tool_windows_path::tests::windows::effective_path_expands_junctions_only_under_redirection_guard";

            let check = |root: &Path, guard: bool| {
                let path_link = root.join("path_link");
                let path_real = root.join("path_real");
                let fnm_link = root.join("fnm_default");
                let fnm_real = root.join("fnm_real");
                let effective = compose_effective_path(
                    &path_link.to_string_lossy(),
                    "",
                    "",
                    vec![fnm_link.clone()],
                    guard,
                );
                let position = |path: &Path| {
                    effective
                        .split(';')
                        .position(|segment| same_path(Path::new(segment), path))
                };
                let links = (position(&path_link), position(&fnm_link));
                assert!(links.0.is_some() && links.1.is_some(), "{effective}");
                if guard {
                    assert!(position(&path_real).unwrap() < links.0.unwrap());
                    assert!(position(&fnm_real).unwrap() < links.1.unwrap());
                } else {
                    assert!(position(&path_real).is_none() && position(&fnm_real).is_none());
                }
            };

            // 策略一旦打开就关不掉，只能在子进程里开。
            if let Some(root) = std::env::var_os(CHILD) {
                let flags = 1u32;
                // SAFETY: 传入本地 u32 的地址，长度一致。
                let ok = unsafe {
                    SetProcessMitigationPolicy(
                        ProcessRedirectionTrustPolicy,
                        (&flags as *const u32).cast(),
                        std::mem::size_of::<u32>(),
                    )
                };
                assert!(ok != 0, "{}", std::io::Error::last_os_error());
                assert!(is_redirection_trust_enforced());
                check(Path::new(&root), true);
                return;
            }

            let dir = tempfile::tempdir().unwrap();
            let root = windows_shell_compatible_path(&std::fs::canonicalize(dir.path()).unwrap());
            for (link, real) in [("path_link", "path_real"), ("fnm_default", "fnm_real")] {
                std::fs::create_dir(root.join(real)).unwrap();
                junction(&root.join(link), &root.join(real));
            }
            check(&root, false);

            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME, "--nocapture"])
                .env(CHILD, &root)
                .creation_flags(super::super::super::CREATE_NO_WINDOW)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        }

        #[test]
        fn fnm_junction_is_kept_when_the_guard_hides_it() {
            let dir = tempfile::tempdir().unwrap();
            let root = windows_shell_compatible_path(&std::fs::canonicalize(dir.path()).unwrap());
            let real = root.join("real");
            std::fs::create_dir(&real).unwrap();
            let link = root.join("default");
            junction(&link, &real);
            let blocked = |path: &Path| path != link && path.is_dir();
            assert_eq!(
                collect_existing_fnm_dirs_with(vec![link.clone()], false, blocked),
                ""
            );
            assert_eq!(
                collect_existing_fnm_dirs_with(vec![link.clone()], true, blocked),
                link.to_string_lossy()
            );
        }
    }
}
