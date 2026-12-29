//! Windows 静默安装 / 升级时给 `curl.exe` 用的临时 `CURL_HOME`。
//!
//! 系统自带的 curl 走 Schannel，证书吊销服务器连不上（代理、防火墙）时会以
//! `CRYPT_E_REVOCATION_OFFLINE` 失败。这里在安装脚本的临时目录写一份带
//! `ssl-revoke-best-effort` 的配置，只对这次子进程生效；用户原有的 curlrc 内容照抄，
//! 用户自己配过吊销选项、或原文件读不了时不插手。
use super::tool_lifecycle_command::scoop_target_path_from_shim_text;
use super::windows_shell_compatible_path;
use std::path::{Path, PathBuf};

fn curlrc_sets_revocation_option(contents: &str) -> bool {
    let contents = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    contents.lines().any(|line| {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return false;
        }
        let token = trimmed.strip_prefix("--").unwrap_or(trimmed);
        let option = token
            .split(|c: char| c.is_ascii_whitespace() || c == '=' || c == ':')
            .next()
            .unwrap_or("");
        matches!(
            option,
            "ssl-revoke-best-effort"
                | "no-ssl-revoke-best-effort"
                | "ssl-no-revoke"
                | "no-ssl-no-revoke"
        )
    })
}

fn push_dot_and_underscore_curlrc(candidates: &mut Vec<PathBuf>, dir: &Path) {
    candidates.push(dir.join(".curlrc"));
    candidates.push(dir.join("_curlrc"));
}

fn push_unique_dir(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
    if !dirs.contains(&dir) {
        dirs.push(dir);
    }
}

fn scoop_shim_target_dir(shim_path: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(shim_path).ok()?;
    let target = scoop_target_path_from_shim_text(&text)?;
    let target_path = Path::new(&target);
    let resolved = if target_path.is_absolute() {
        target_path.to_path_buf()
    } else {
        shim_path.parent()?.join(target_path)
    };
    resolved
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(windows_shell_compatible_path)
}

fn find_curl_exe_dirs_in_path(path_env: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for dir in std::env::split_paths(path_env) {
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join("curl.exe");
        if candidate.is_file() {
            // Scoop 的 shim 会启动 `.shim` 指向的真身，真身读的是自己目录里的 curlrc，
            // 所以真身目录排在 shim 目录前面。
            if let Some(shim_dir) = scoop_shim_target_dir(&dir.join("curl.shim")) {
                push_unique_dir(&mut dirs, shim_dir);
            }
            push_unique_dir(&mut dirs, dir.clone());
            if let Ok(real) = candidate.canonicalize() {
                if let Some(real_dir) = real.parent() {
                    push_unique_dir(&mut dirs, windows_shell_compatible_path(real_dir));
                }
            }
            break;
        }
    }
    dirs
}

/// 按 curl 在 Windows 上的查找顺序（`tool_findfile.c`）列出候选：
/// `CURL_HOME`（`.curlrc` / `_curlrc`）→ `XDG_CONFIG_HOME`（`curlrc`，不带点）→ `HOME` →
/// `USERPROFILE` → `APPDATA` → `USERPROFILE\Application Data` →
/// `HOME\.config\curlrc`（没设 `XDG_CONFIG_HOME` 时）→ `curl.exe` 所在目录。
fn build_windows_curlrc_candidates(
    curl_home: Option<&Path>,
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
    userprofile: Option<&Path>,
    appdata: Option<&Path>,
    curl_exe_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = curl_home {
        push_dot_and_underscore_curlrc(&mut candidates, dir);
    }
    if let Some(dir) = xdg_config_home {
        candidates.push(dir.join("curlrc"));
    }
    for dir in [home, userprofile, appdata].into_iter().flatten() {
        push_dot_and_underscore_curlrc(&mut candidates, dir);
    }
    if let Some(dir) = userprofile {
        push_dot_and_underscore_curlrc(&mut candidates, &dir.join("Application Data"));
    }
    if xdg_config_home.is_none() {
        if let Some(dir) = home {
            candidates.push(dir.join(".config").join("curlrc"));
        }
    }
    for dir in curl_exe_dirs {
        push_dot_and_underscore_curlrc(&mut candidates, dir);
    }
    candidates
}

fn find_existing_windows_curlrc(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

/// 在 `script_dir` 写好 curlrc；返回 `None` 表示不该改这次的 curl 行为。
fn prepare_windows_curl_home(script_dir: &Path, candidates: &[PathBuf]) -> Option<PathBuf> {
    let content = if let Some(existing) = find_existing_windows_curlrc(candidates) {
        let raw = std::fs::read_to_string(&existing).ok()?;
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        if curlrc_sets_revocation_option(raw) {
            return None;
        }
        if raw.is_empty() || raw.ends_with('\n') {
            format!("{raw}ssl-revoke-best-effort\n")
        } else {
            format!("{raw}\nssl-revoke-best-effort\n")
        }
    } else {
        "ssl-revoke-best-effort\n".to_string()
    };

    for name in ["_curlrc", ".curlrc"] {
        std::fs::write(script_dir.join(name), content.as_bytes()).ok()?;
    }
    Some(script_dir.to_path_buf())
}

#[cfg(target_os = "windows")]
fn windows_curlrc_candidates(effective_path: &str) -> Vec<PathBuf> {
    let env_dir = |key: &str| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let mut curl_exe_dirs = find_curl_exe_dirs_in_path(effective_path);
    if curl_exe_dirs.is_empty() {
        let system32 = super::windows_system_executable("");
        if system32.join("curl.exe").is_file() {
            curl_exe_dirs.push(system32);
        }
    }
    build_windows_curlrc_candidates(
        env_dir("CURL_HOME").as_deref(),
        env_dir("XDG_CONFIG_HOME").as_deref(),
        env_dir("HOME").as_deref(),
        env_dir("USERPROFILE").as_deref(),
        env_dir("APPDATA").as_deref(),
        &curl_exe_dirs,
    )
}

/// `curl.exe` 用 ANSI 接口打开 `CURL_HOME`，路径里有非 ASCII 字符（中文用户名）时读不到
/// 配置。能取到 8.3 短路径就换成短路径。
#[cfg(target_os = "windows")]
fn windows_curl_home_path(path: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    let compatible = windows_shell_compatible_path(path);
    if compatible.to_string_lossy().is_ascii() {
        return compatible;
    }
    let wide: Vec<u16> = compatible
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let needed = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if needed == 0 {
        return compatible;
    }
    let mut buf = vec![0u16; needed as usize];
    let written = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), needed) };
    if written == 0 || written >= needed {
        return compatible;
    }
    PathBuf::from(std::ffi::OsString::from_wide(&buf[..written as usize]))
}

#[cfg(target_os = "windows")]
pub(super) fn apply_windows_curl_revocation_env(
    cmd: &mut std::process::Command,
    script_dir: &Path,
    effective_path: &str,
) {
    let resolved_home = windows_curl_home_path(script_dir);
    if !resolved_home.to_string_lossy().is_ascii() {
        return;
    }
    let candidates = windows_curlrc_candidates(effective_path);
    if prepare_windows_curl_home(script_dir, &candidates).is_some() {
        cmd.env("CURL_HOME", resolved_home);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(root: &Path, name: &str) -> PathBuf {
        let path = root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn read(path: PathBuf) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn revocation_options_are_recognized_in_every_spelling() {
        assert!(!curlrc_sets_revocation_option(
            "# ssl-no-revoke\nproxy = http://127.0.0.1:7890\n"
        ));
        for text in [
            "ssl-revoke-best-effort\n",
            "  --no-ssl-revoke-best-effort\n",
            "ssl-no-revoke\n",
            "--no-ssl-no-revoke\n",
            "\u{feff}ssl-no-revoke\n",
        ] {
            assert!(curlrc_sets_revocation_option(text), "{text:?}");
        }
    }

    #[test]
    fn curl_home_keeps_user_curlrc_and_respects_explicit_choice() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();

        // 没有任何 curlrc
        let empty_home = dir(root, "empty_home");
        let script = dir(root, "script_fresh");
        let candidates =
            build_windows_curlrc_candidates(None, None, None, Some(&empty_home), None, &[]);
        assert_eq!(
            prepare_windows_curl_home(&script, &candidates),
            Some(script.clone())
        );
        for name in ["_curlrc", ".curlrc"] {
            assert_eq!(read(script.join(name)), "ssl-revoke-best-effort\n");
        }

        // 用户已有 curlrc：原内容保留，末尾补一行；用户那份不改
        let user_home = dir(root, "user_home");
        let script = dir(root, "script_merge");
        let original = "\u{feff}# custom\nconnect-timeout = 20";
        std::fs::write(user_home.join("_curlrc"), original).unwrap();
        let candidates =
            build_windows_curlrc_candidates(None, None, None, Some(&user_home), None, &[]);
        assert!(prepare_windows_curl_home(&script, &candidates).is_some());
        assert_eq!(
            read(script.join("_curlrc")),
            "# custom\nconnect-timeout = 20\nssl-revoke-best-effort\n"
        );
        assert_eq!(read(user_home.join("_curlrc")), original);

        // 用户自己配过吊销选项：不插手
        let explicit = dir(root, "explicit_home");
        let script = dir(root, "script_skip");
        std::fs::write(explicit.join(".curlrc"), "no-ssl-revoke-best-effort\n").unwrap();
        let candidates =
            build_windows_curlrc_candidates(Some(&explicit), None, None, None, None, &[]);
        assert_eq!(prepare_windows_curl_home(&script, &candidates), None);
        assert!(!script.join("_curlrc").exists());
    }

    #[test]
    fn curlrc_lookup_follows_curl_order() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();

        // XDG_CONFIG_HOME 只认不带点的 curlrc
        let xdg = dir(root, "xdg");
        std::fs::write(xdg.join(".curlrc"), "proxy = http://ignored:1\n").unwrap();
        std::fs::write(xdg.join("_curlrc"), "proxy = http://ignored:2\n").unwrap();
        let candidates = build_windows_curlrc_candidates(None, Some(&xdg), None, None, None, &[]);
        assert_eq!(find_existing_windows_curlrc(&candidates), None);
        std::fs::write(xdg.join("curlrc"), "proxy = http://127.0.0.1:7890\n").unwrap();
        assert_eq!(
            find_existing_windows_curlrc(&candidates),
            Some(xdg.join("curlrc"))
        );

        // 没设 XDG_CONFIG_HOME 时，HOME/.config/curlrc 排在 USERPROFILE 之后
        let home = dir(root, "home");
        let home_config = dir(&home, ".config").join("curlrc");
        let userprofile = dir(root, "userprofile");
        std::fs::write(&home_config, "proxy = http://home-cfg\n").unwrap();
        let candidates =
            build_windows_curlrc_candidates(None, None, Some(&home), Some(&userprofile), None, &[]);
        assert_eq!(find_existing_windows_curlrc(&candidates), Some(home_config));
        std::fs::write(userprofile.join("_curlrc"), "proxy = http://up\n").unwrap();
        assert_eq!(
            find_existing_windows_curlrc(&candidates),
            Some(userprofile.join("_curlrc"))
        );
    }

    #[test]
    fn curlrc_next_to_curl_exe_is_found_and_scoop_target_wins_over_shim_dir() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();

        // PATH 里的空段和相对路径跳过
        let curl_bin = dir(root, "curl_bin");
        std::fs::write(curl_bin.join("curl.exe"), b"").unwrap();
        std::fs::write(curl_bin.join("_curlrc"), "proxy = http://127.0.0.1:9999\n").unwrap();
        let path = std::env::join_paths([Path::new(""), Path::new("."), &curl_bin]).unwrap();
        let dirs = find_curl_exe_dirs_in_path(&path.to_string_lossy());
        assert_eq!(
            find_existing_windows_curlrc(&build_windows_curlrc_candidates(
                None, None, None, None, None, &dirs
            )),
            Some(curl_bin.join("_curlrc"))
        );

        // 旧版 Scoop 写的 .shim 带 BOM；两边都有 curlrc 时用真身目录那份
        let shims = dir(root, "scoop_shims");
        let real = dir(root, "scoop_curl_bin");
        std::fs::write(shims.join("curl.exe"), b"").unwrap();
        std::fs::write(
            shims.join("curl.shim"),
            format!("\u{feff}path = \"{}\"\r\n", real.join("curl.exe").display()),
        )
        .unwrap();
        std::fs::write(shims.join("_curlrc"), "proxy = http://shim-dir\n").unwrap();
        std::fs::write(real.join("_curlrc"), "proxy = http://scoop-curl\n").unwrap();
        let dirs = find_curl_exe_dirs_in_path(&shims.to_string_lossy());
        assert_eq!(dirs.first(), Some(&real));
        assert_eq!(
            find_existing_windows_curlrc(&build_windows_curlrc_candidates(
                None, None, None, None, None, &dirs
            )),
            Some(real.join("_curlrc"))
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn non_ascii_curl_home_resolves_to_the_same_directory() {
        let root = tempfile::tempdir().unwrap();
        let unicode = dir(root.path(), "cc_switch_测试_curl");
        let resolved = windows_curl_home_path(&unicode);
        assert_eq!(
            resolved.canonicalize().unwrap(),
            unicode.canonicalize().unwrap()
        );
    }
}
