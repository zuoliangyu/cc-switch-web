//! 「打开终端」在 macOS / Linux 上经用户自己的 shell 启动供应商命令（对应上游
//! `terminal_launch.rs` 的 shell 部分）：读到用户的 PATH，也能展开 alias 与 function。
//!
//! 这里只拼命令和选参数，不启动进程；Windows 不用这一层，只在测试里编译到。
#![cfg_attr(windows, allow(dead_code))]

use std::path::Path;

/// 环境变量先以这个前缀的名字读进来，再由用户 shell 里的命令换成原名：rc 文件在中间执行，
/// 直接用原名会被 rc 里的 export 覆盖。
const LAUNCH_ENV_PREFIX: &str = "CC_SWITCH_LAUNCH_ENV_";

/// 启动脚本切好的工作目录。rc 文件可能自己 `cd`，所以用户 shell 里要再切回来。
const LAUNCH_CWD_VAR: &str = "CC_SWITCH_LAUNCH_CWD";

/// 只给这一次启动的环境变量；`None` 表示清掉。
pub(super) type LaunchEnv<'a> = &'a [(&'static str, Option<String>)];

fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

fn shell_name(shell: &str) -> &str {
    shell.rsplit('/').next().unwrap_or(shell)
}

fn fallback_user_shell() -> &'static str {
    if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/bash"
    }
}

fn valid_user_shell_path(shell: &str) -> bool {
    shell.starts_with('/')
        && matches!(shell_name(shell), "sh" | "bash" | "zsh" | "fish" | "dash")
        && !shell.chars().any(char::is_control)
        && super::misc::is_executable_file(Path::new(shell))
}

/// 服务进程的用户默认 shell；异常或被污染的 `SHELL` 回退到平台默认值。
fn get_user_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| valid_user_shell_path(shell))
        .unwrap_or_else(|| fallback_user_shell().to_string())
}

/// 选择 bash 的启动参数：优先加载用户终端会读的配置。
///
/// macOS 终端默认启动登录 shell，先看登录文件；Linux 终端默认启动非登录交互 shell，
/// 先看 `.bashrc`。首选文件不存在时回退到另一类，两类都没有时用平台默认。
fn bash_provider_flag(home: Option<&Path>, is_macos: bool) -> &'static str {
    let default = if is_macos { "-lic" } else { "-ic" };
    let Some(home) = home else {
        return default;
    };
    let login_file = [".bash_profile", ".bash_login", ".profile"]
        .iter()
        .any(|name| home.join(name).is_file());
    let bashrc = home.join(".bashrc").is_file();
    match (login_file, bashrc) {
        (true, false) => "-lic",
        (false, true) => "-ic",
        _ => default,
    }
}

/// 主目录与平台由调用方给出，测试不依赖运行的机器。
fn provider_command_flag_for_shell(
    shell: &str,
    home: Option<&Path>,
    is_macos: bool,
) -> &'static str {
    match shell_name(shell) {
        "dash" | "sh" => "-c",
        "zsh" => "-lic",
        "bash" => bash_provider_flag(home, is_macos),
        _ => "-ic",
    }
}

/// fish 的单引号里 `\'` 和 `\\` 仍是转义，POSIX 的 `'"'"'` 写法会让引号错位、接出别的命令。
fn is_fish_shell(shell: &str) -> bool {
    shell_name(shell) == "fish"
}

/// 交给用户 shell（而不是启动脚本的 bash）解析的一个词：只含安全字符时原样写，否则加引号。
fn user_shell_word(shell: &str, value: &str) -> String {
    // zsh 把开头的 `=名字` 展开成命令路径（`=sh` → `/bin/sh`），找不到还会直接报错。
    let plain = !value.is_empty()
        && !value.starts_with('=')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '='));
    if plain {
        value.to_string()
    } else if is_fish_shell(shell) {
        format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
    } else {
        shell_single_quote(value)
    }
}

/// 交给用户 shell 执行的命令。
///
/// POSIX shell 用赋值前缀传环境变量，程序名仍在命令位，alias 与 function 才会展开。值从
/// `CC_SWITCH_LAUNCH_ENV_<n>` 取，不出现在命令行里；先 `set +a`，防止 rc 打开 allexport 后
/// 把搬运变量导出给程序。fish 不支持这种前缀，保留 `env`，它的 function 不会展开。
///
/// 已知限制：rc 把目标变量设为 readonly 时 `unset` 会失败，zsh 会中止整条命令。
fn launch_command(shell: &str, program: &str, args: &[String], env: LaunchEnv) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut prelude = String::new();
    if is_fish_shell(shell) && !env.is_empty() {
        words.push("env".to_string());
        for (index, (name, value)) in env.iter().enumerate() {
            words.push(match value {
                // 中转用的变量也不留给程序。
                Some(_) => format!("-u {LAUNCH_ENV_PREFIX}{index}"),
                None => format!("-u {name}"),
            });
        }
        for (index, (name, value)) in env.iter().enumerate() {
            if value.is_some() {
                words.push(format!("{name}=\"${LAUNCH_ENV_PREFIX}{index}\""));
            }
        }
    } else if !env.is_empty() {
        let mut unset_names: Vec<String> = Vec::new();
        prelude.push_str("set +a; ");
        for (index, (name, value)) in env.iter().enumerate() {
            if value.is_some() {
                let transfer = format!("{LAUNCH_ENV_PREFIX}{index}");
                prelude.push_str(&format!("_cc_switch_launch_{index}=\"${transfer}\"; "));
                unset_names.push(transfer);
                words.push(format!("{name}=\"$_cc_switch_launch_{index}\""));
            } else {
                unset_names.push((*name).to_string());
            }
        }
        prelude.push_str(&format!("unset {}; ", unset_names.join(" ")));
    }
    words.push(program.to_string());
    words.extend(args.iter().map(|arg| user_shell_word(shell, arg)));
    let command = words.join(" ");
    if prelude.is_empty() {
        command
    } else {
        format!("{{ {prelude}{command}; }}")
    }
}

/// 环境变量文件的内容：`CC_SWITCH_LAUNCH_ENV_<n>='值'`，由启动脚本在 `set -a` 下读入。
/// 没有要设的值时为空，不用写文件。
pub(super) fn launch_env_file(env: LaunchEnv) -> String {
    env.iter()
        .enumerate()
        .filter_map(|(index, (_, value))| {
            let value = shell_single_quote(value.as_deref()?);
            Some(format!("{LAUNCH_ENV_PREFIX}{index}={value}\n"))
        })
        .collect()
}

/// 启动脚本（bash）里的一条命令：在子 shell 里读入环境变量文件并删掉，再换成用户 shell 跑
/// 供应商命令。变量不会留给脚本后面的交互 shell，退出码就是供应商命令的。
fn launcher_line_for_shell(
    shell: &str,
    flag: &str,
    program: &str,
    args: &[String],
    env: LaunchEnv,
    env_file: Option<&Path>,
) -> String {
    let clear_cwd = if is_fish_shell(shell) {
        "set -e"
    } else {
        "unset"
    };
    let mut command = format!(
        "cd \"${LAUNCH_CWD_VAR}\" && {clear_cwd} {LAUNCH_CWD_VAR} && {}",
        launch_command(shell, program, args, env)
    );
    if shell_name(shell) == "bash" {
        // `bash -ic` 会直接 exec 最后一条外部命令；留着它等 CLI 退出、交还终端前台进程组。
        command.push_str("; exit $?");
    }
    let load_env = env_file
        .map(|path| {
            let path = shell_single_quote(&path.to_string_lossy());
            format!("set -a; . {path}; set +a; rm -f -- {path}; ")
        })
        .unwrap_or_default();
    format!(
        "({load_env}export {LAUNCH_CWD_VAR}=\"$PWD\"; exec {} {flag} {})",
        shell_single_quote(shell),
        shell_single_quote(&command)
    )
}

/// 同上，用服务进程的用户默认 shell 和它平时读的配置文件。
pub(super) fn launcher_line(
    program: &str,
    args: &[String],
    env: LaunchEnv,
    env_file: Option<&Path>,
) -> String {
    let shell = get_user_shell();
    let flag = provider_command_flag_for_shell(
        &shell,
        dirs::home_dir().as_deref(),
        cfg!(target_os = "macos"),
    );
    launcher_line_for_shell(&shell, flag, program, args, env, env_file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agy_args() -> Vec<String> {
        vec!["--gemini_dir=/home/me/.cc-switch/agy/relay".to_string()]
    }

    fn agy_env() -> Vec<(&'static str, Option<String>)> {
        vec![
            ("GEMINI_API_KEY", Some("k'$(echo no)`x`%PATH%".to_string())),
            ("GOOGLE_GEMINI_BASE_URL", None),
        ]
    }

    #[test]
    fn bash_flag_prefers_the_config_file_the_terminal_reads() {
        let home_with = |names: &[&str]| {
            let home = tempfile::tempdir().unwrap();
            for name in names {
                std::fs::write(home.path().join(name), "").unwrap();
            }
            home
        };
        // (主目录里的文件, macOS, 其它平台)
        for (names, macos, linux) in [
            (&[".bash_profile"][..], "-lic", "-lic"),
            (&[".bash_login"], "-lic", "-lic"),
            (&[".profile"], "-lic", "-lic"),
            (&[".bashrc"], "-ic", "-ic"),
            (&[".bash_profile", ".bashrc"], "-lic", "-ic"),
            (&[], "-lic", "-ic"),
        ] {
            let home = home_with(names);
            let flag = |is_macos| {
                provider_command_flag_for_shell("/bin/bash", Some(home.path()), is_macos)
            };
            assert_eq!(flag(true), macos, "{names:?}");
            assert_eq!(flag(false), linux, "{names:?}");
        }
        assert_eq!(bash_provider_flag(None, true), "-lic");
        assert_eq!(bash_provider_flag(None, false), "-ic");
    }

    #[test]
    fn non_bash_shell_flags_stay_fixed() {
        for (shell, flag) in [
            ("/bin/zsh", "-lic"),
            ("/bin/sh", "-c"),
            ("/bin/dash", "-c"),
            ("/usr/local/bin/fish", "-ic"),
        ] {
            assert_eq!(provider_command_flag_for_shell(shell, None, true), flag);
        }
    }

    #[test]
    fn launch_command_keeps_secrets_out_of_the_command_line() {
        assert_eq!(
            launch_command("/bin/bash", "agy", &agy_args(), &agy_env()),
            "{ set +a; _cc_switch_launch_0=\"$CC_SWITCH_LAUNCH_ENV_0\"; unset CC_SWITCH_LAUNCH_ENV_0 GOOGLE_GEMINI_BASE_URL; GEMINI_API_KEY=\"$_cc_switch_launch_0\" agy --gemini_dir=/home/me/.cc-switch/agy/relay; }"
        );
        assert_eq!(
            launch_command("/opt/homebrew/bin/fish", "agy", &agy_args(), &agy_env()),
            "env -u CC_SWITCH_LAUNCH_ENV_0 -u GOOGLE_GEMINI_BASE_URL GEMINI_API_KEY=\"$CC_SWITCH_LAUNCH_ENV_0\" agy --gemini_dir=/home/me/.cc-switch/agy/relay"
        );
        assert_eq!(
            launch_env_file(&agy_env()),
            "CC_SWITCH_LAUNCH_ENV_0='k'\"'\"'$(echo no)`x`%PATH%'\n"
        );
        // 没有环境变量时就是命令本身，也不写文件
        assert_eq!(launch_command("/bin/bash", "claude", &[], &[]), "claude");
        assert_eq!(launch_env_file(&[]), "");
        assert_eq!(launch_env_file(&[("COPILOT_MODEL", None)]), "");
    }

    #[test]
    fn user_shell_words_quote_spaces_quotes_and_shell_syntax() {
        for (shell, value, word) in [
            ("/bin/bash", "--model=a/b:c", "--model=a/b:c"),
            ("/bin/bash", "", "''"),
            ("/bin/bash", "/tmp/a b", "'/tmp/a b'"),
            ("/bin/bash", "/tmp/O'Brien", "'/tmp/O'\"'\"'Brien'"),
            ("/bin/zsh", "=sh", "'=sh'"),
            ("/bin/zsh", "$(id)", "'$(id)'"),
            ("/usr/bin/fish", "/tmp/a\\'b", "'/tmp/a\\\\\\'b'"),
        ] {
            assert_eq!(user_shell_word(shell, value), word, "{shell} {value}");
        }
    }

    #[test]
    fn launcher_line_quotes_the_shell_and_the_whole_command() {
        let args = ["--settings".to_string(), "/tmp/claude config.json".into()];
        assert_eq!(
            launcher_line_for_shell("/bin/zsh", "-lic", "claude", &args, &[], None),
            "(export CC_SWITCH_LAUNCH_CWD=\"$PWD\"; exec '/bin/zsh' -lic 'cd \"$CC_SWITCH_LAUNCH_CWD\" && unset CC_SWITCH_LAUNCH_CWD && claude --settings '\"'\"'/tmp/claude config.json'\"'\"'')"
        );
        let bash = launcher_line_for_shell(
            "/bin/bash",
            "-ic",
            "agy",
            &agy_args(),
            &agy_env(),
            Some(Path::new("/tmp/it's env.sh")),
        );
        assert!(
            bash.starts_with("(set -a; . '/tmp/it'\"'\"'s env.sh'; set +a; rm -f -- "),
            "{bash}"
        );
        assert!(bash.ends_with("; }; exit $?')"), "{bash}");
        let fish = launcher_line_for_shell("/usr/bin/fish", "-ic", "claude", &[], &[], None);
        assert!(
            fish.contains("&& set -e CC_SWITCH_LAUNCH_CWD && claude"),
            "{fish}"
        );
    }

    /// 真跑一遍：rc 里定义 alias、导出同名变量、换目录，供应商命令仍拿到原来的值、参数和目录。
    #[cfg(unix)]
    fn run_through_user_shell(shell: &str, flag: &str, rc_name: &str) {
        use std::os::unix::fs::PermissionsExt;

        if !Path::new(shell).exists() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("home");
        let work = root.join("it's my project");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let out = root.join("out");
        let probe = root.join("probe");
        std::fs::write(
            &probe,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"${{GEMINI_API_KEY-unset}}\" \"${{GOOGLE_GEMINI_BASE_URL-unset}}\" \"${{CC_SWITCH_LAUNCH_ENV_0-unset}}\" \"${{_cc_switch_launch_0-unset}}\" \"${{CC_SWITCH_LAUNCH_CWD-unset}}\" \"$@\" > '{}'\nexit 7\n",
                out.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            home.join(rc_name),
            format!(
                "set -a\nexport GEMINI_API_KEY=from-rc\nexport GOOGLE_GEMINI_BASE_URL=https://rc.test\nalias agy='sh \"{}\"'\ncd /\n",
                probe.display()
            ),
        )
        .unwrap();
        let env_file = root.join("env file.sh");
        std::fs::write(&env_file, launch_env_file(&agy_env())).unwrap();

        let args = ["--add-dir".to_string(), "/tmp/a b's \"$HOME\"".to_string()];
        let line = launcher_line_for_shell(shell, flag, "agy", &args, &agy_env(), Some(&env_file));
        let status = std::process::Command::new("bash")
            .args(["--norc", "--noprofile", "-c", &line])
            .current_dir(&work)
            .env("HOME", &home)
            .env_remove("ZDOTDIR")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(7), "{shell} {flag}");
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            format!(
                "{}\nk'$(echo no)`x`%PATH%\nunset\nunset\nunset\nunset\n--add-dir\n/tmp/a b's \"$HOME\"\n",
                work.display()
            )
        );
        assert!(!env_file.exists(), "env file is removed after reading");
    }

    #[cfg(unix)]
    #[test]
    fn bash_expands_user_aliases_and_keeps_the_launch_env() {
        run_through_user_shell("/bin/bash", "-lic", ".bash_profile");
        run_through_user_shell("/bin/bash", "-ic", ".bashrc");
    }

    #[cfg(unix)]
    #[test]
    fn zsh_expands_user_aliases_and_keeps_the_launch_env() {
        run_through_user_shell("/bin/zsh", "-lic", ".zshrc");
        run_through_user_shell("/bin/zsh", "-lic", ".zprofile");
    }
}
