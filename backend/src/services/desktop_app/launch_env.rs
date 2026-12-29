//! 从服务端打开桌面程序时，不把 cc-switch-web 自己的环境变量带过去。
//!
//! 服务端常从终端、开机自启或 `cargo run` 启动，环境里有访问密钥、只给服务端用的代理和 Rust
//! 变量；桌面程序会继承它们，再传给自己跑的命令。

use std::ffi::OsStr;
use std::process::Command;

/// 只给服务端用的代理设置。
const PROXY_VARS: &[&str] = &["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"];

/// `cargo run` / `cargo test` 注入的变量和 Rust 日志开关。`CARGO_HOME`、`RUSTUP_HOME` 等是用户
/// 自己的设置，桌面程序里跑的命令要用，不动。
const RUST_VARS: &[&str] = &[
    "CARGO",
    "CARGO_CRATE_NAME",
    "CARGO_MANIFEST_DIR",
    "CARGO_MANIFEST_PATH",
    "CARGO_PRIMARY_PACKAGE",
    "CARGO_TARGET_TMPDIR",
    "RUST_BACKTRACE",
    "RUST_LOG",
    "RUST_RECURSION_COUNT",
    "RUSTUP_TOOLCHAIN",
];

fn is_proxy_var(name: &str) -> bool {
    PROXY_VARS.iter().any(|var| name.eq_ignore_ascii_case(var))
}

fn belongs_to_server(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    is_proxy_var(&name)
        || RUST_VARS.contains(&name.as_str())
        || ["CC_SWITCH_", "CARGO_PKG_", "CARGO_BIN_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        // 从 Electron 程序的内置终端启动服务时可能带着：会让桌面版以 Node 方式运行，窗口打不开
        || name == "ELECTRON_RUN_AS_NODE"
}

pub(super) fn scrub(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        scrub_var(command, &name, user_wide_value);
    }
}

fn scrub_var(command: &mut Command, name: &OsStr, user_wide: impl Fn(&str) -> Option<String>) {
    let Some(text) = name.to_str().filter(|text| belongs_to_server(text)) else {
        return;
    };
    // 用户给整个系统设了代理时，桌面版平时从开始菜单打开就带着它，重启后不能丢
    match is_proxy_var(text).then(|| user_wide(text)).flatten() {
        Some(value) => command.env(name, value),
        None => command.env_remove(name),
    };
}

/// Windows「环境变量」设置里的值（用户的优先于系统的）。
#[cfg(windows)]
fn user_wide_value(name: &str) -> Option<String> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    [
        (HKEY_CURRENT_USER, "Environment"),
        (
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
    ]
    .into_iter()
    .find_map(|(hive, subkey)| {
        RegKey::predef(hive)
            .open_subkey(subkey)
            .ok()?
            .get_value::<String, _>(name)
            .ok()
    })
}

/// 其他系统分不清代理是给整个桌面设的还是只给服务端设的，一律不带。
#[cfg(not(windows))]
fn user_wide_value(_name: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_variables_are_removed_and_user_variables_kept() {
        for name in [
            "CC_SWITCH_WEB_ACCESS_KEY",
            "CC_SWITCH_TEST_HOME",
            "HTTPS_PROXY",
            "https_proxy",
            "no_proxy",
            "CARGO",
            "CARGO_MANIFEST_DIR",
            "CARGO_PKG_NAME",
            "RUST_LOG",
            "ELECTRON_RUN_AS_NODE",
        ] {
            assert!(belongs_to_server(name), "{name}");
        }
        for name in [
            "PATH",
            "HOME",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "CODEX_HOME",
            "DISPLAY",
        ] {
            assert!(!belongs_to_server(name), "{name}");
        }
    }

    #[test]
    fn system_wide_proxy_survives_but_the_access_key_never_does() {
        let user_wide = |_: &str| Some("http://system:1".to_string());
        let mut command = Command::new("unused");
        scrub_var(&mut command, OsStr::new("HTTPS_PROXY"), user_wide);
        scrub_var(
            &mut command,
            OsStr::new("CC_SWITCH_WEB_ACCESS_KEY"),
            user_wide,
        );
        scrub_var(&mut command, OsStr::new("ALL_PROXY"), |_| None);
        scrub_var(&mut command, OsStr::new("PATH"), user_wide);
        let changes: Vec<_> = command
            .get_envs()
            .map(|(name, value)| (name.to_str().unwrap(), value.and_then(OsStr::to_str)))
            .collect();
        assert_eq!(
            changes,
            [
                ("ALL_PROXY", None),
                ("CC_SWITCH_WEB_ACCESS_KEY", None),
                ("HTTPS_PROXY", Some("http://system:1")),
            ]
        );
    }
}
