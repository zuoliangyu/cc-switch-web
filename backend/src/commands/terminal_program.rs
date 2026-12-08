//! Windows：在服务端首选终端里直接执行一个程序（不写临时 .bat），并经本地命名管道回报
//! 程序的退出码或用户直接关窗。只有 agy 登录在用（上游 `terminal_launch.rs` 的 700ff619、
//! cd18ab35、9d6692b1、64c9fb44；Web 的其它终端启动仍在 `misc.rs`）。
//!
//! 整个模块只在 Windows 编译（见 `commands/mod.rs`）。

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use super::misc::{windows_powershell_program, windows_start_command};
use super::tool_management::effective_path_string;

/// 启动给好的终端命令，并从终端环境里删掉一些变量（`start` 会继承删减后的环境）。
///
/// stdio 指向 NUL、只等 `cmd` 的退出码，不能用 `output()` 捕获：`start` 打开的终端会
/// 继承这里的 stdout/stderr 管道句柄，管道要等那个窗口和里面的进程全部退出才到 EOF，
/// 调用就一直挂到用户关掉终端，界面也一直转圈（#6712）。启动失败仍能从退出码看出来。
pub(super) fn run_terminal_command(
    mut command: std::process::Command,
    terminal_name: &str,
    env_removals: &[&str],
) -> Result<(), String> {
    use std::process::Stdio;

    for key in env_removals {
        command.env_remove(key);
    }
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("启动 {} 失败: {e}", terminal_name))?;

    if !status.success() {
        return Err(format!(
            "{} 启动失败 (exit code: {:?})",
            terminal_name,
            status.code()
        ));
    }

    Ok(())
}

/// 路径在 cmd / PowerShell 分支里经环境变量传给终端（`start` 会继承），变量名只在子进程环境里生效。
const CMD_TERMINAL_PROGRAM_VAR: &str = "CC_SWITCH_TERMINAL_PROGRAM";

const WINDOWS_EXIT_PIPE_PREFIX: &str = "cc-switch-terminal-exit-";
const WINDOWS_EXIT_PIPE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
/// 略长于 `agy_account::LOGIN_TIMEOUT`（10 分钟），避免超时后才关窗留下迟到的退出码文件。
const WINDOWS_EXIT_PIPE_WATCH_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(11 * 60);

struct WindowsExitPipe {
    pipe_name: String,
    server: tokio::net::windows::named_pipe::NamedPipeServer,
    exit_file: PathBuf,
}

impl WindowsExitPipe {
    fn bind(exit_file: PathBuf) -> std::io::Result<Self> {
        let pipe_name = format!("{WINDOWS_EXIT_PIPE_PREFIX}{}", uuid::Uuid::new_v4());
        let pipe_path = format!(r"\\.\pipe\{pipe_name}");
        let server = tokio::net::windows::named_pipe::ServerOptions::new()
            .first_pipe_instance(true)
            .max_instances(1)
            .access_inbound(true)
            .access_outbound(false)
            .reject_remote_clients(true)
            .create(&pipe_path)?;
        Ok(Self {
            pipe_name,
            server,
            exit_file,
        })
    }

    fn pipe_name(&self) -> &str {
        &self.pipe_name
    }

    fn spawn_watcher(self) {
        tokio::spawn(watch_windows_exit_pipe(
            self.server,
            self.exit_file,
            WINDOWS_EXIT_PIPE_CONNECT_TIMEOUT,
            WINDOWS_EXIT_PIPE_WATCH_TIMEOUT,
        ));
    }
}

async fn watch_windows_exit_pipe(
    server: tokio::net::windows::named_pipe::NamedPipeServer,
    exit_file: PathBuf,
    connect_timeout: std::time::Duration,
    watch_timeout: std::time::Duration,
) {
    match tokio::time::timeout(connect_timeout, server.connect()).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            log::debug!("[TerminalLaunch] 退出码管道等待连接失败: {err}");
            return;
        }
        Err(_) => {
            log::debug!("[TerminalLaunch] 退出码管道等待连接超时，放弃本次监听");
            return;
        }
    }
    let status = match tokio::time::timeout(watch_timeout, read_pipe_exit_line(&server)).await {
        Ok(Some(code)) => format!("{code}\n"),
        Ok(None) => "closed\n".to_string(),
        Err(_) => return,
    };
    let _ = tokio::task::spawn_blocking(move || write_exit_status_file(&exit_file, &status)).await;
}

async fn read_pipe_exit_line(
    server: &tokio::net::windows::named_pipe::NamedPipeServer,
) -> Option<String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 64];
    loop {
        if server.readable().await.is_err() {
            break;
        }
        match server.try_read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.contains(&b'\n') || buf.len() >= 128 {
                    break;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let first = text.lines().next().map(str::trim).unwrap_or("");
    if first.is_empty() {
        None
    } else {
        Some(first.to_string())
    }
}

fn write_exit_status_file(path: &Path, status: &str) {
    let tmp = PathBuf::from(format!("{}.tmp", path.to_string_lossy()));
    if std::fs::write(&tmp, status).is_ok() {
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::write(path, status);
        }
    } else {
        let _ = std::fs::write(path, status);
    }
}

/// 把要经外层 `cmd /C start ...` 透传给内层命令的文本做 `^` 转义，避免外层 `cmd`
/// 提前展开 `%...%`、切开 `& | < > ( )` 或把 `""` 拆成空引号串。
fn escape_outer_cmd_raw_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(
            ch,
            '^' | '&' | '|' | '<' | '>' | '(' | ')' | '%' | '"' | '!'
        ) {
            out.push('^');
        }
        out.push(ch);
    }
    out
}

/// 构造内层 `cmd /K` 后面紧跟的原始命令行（多包一层外侧双引号），并转义给外层
/// `cmd /C start` 原样透传。
///
/// `cmd /?` 的引号规则：`/K` 后首字符是引号且总引号数不为 2（或含特殊字符）时，
/// 剥掉首尾各一个引号、保留中间的。所以把 `"%VAR%" [args...]` 再包一层双引号，
/// 内层 `cmd /K` 剥完外层双引号后剩下的正是带引号的 `%VAR%` 与参数；内层展开
/// `%VAR%` 后不会再按 `& | ( ) ^ %` 解析。
///
/// 传了 `exit_pipe_name` 时在整组命令外挂 `9>\\.\pipe\<name>`，程序退出后经
/// `(call echo ^%ERRORLEVEL^%)>&9` 把退出码送回监听线程（括起 `call echo ...` 避免
/// 单个数字的退出码如 `1` 与 `>&9` 相邻被 `cmd` 解析成句柄重定向），用户直接关窗
/// 则由命名管道 EOF 通知。
fn format_cmd_k_raw_arg(args: &[&str], exit_pipe_name: Option<&str>) -> String {
    let mut invoke = format!("\"%{CMD_TERMINAL_PROGRAM_VAR}%\"");
    for arg in args {
        invoke.push(' ');
        if arg.is_empty()
            || arg.chars().any(|c| {
                c.is_whitespace()
                    || matches!(c, '"' | '&' | '|' | '<' | '>' | '(' | ')' | '^' | '%')
            })
        {
            invoke.push('"');
            for ch in arg.chars() {
                if ch == '"' {
                    invoke.push_str("\\\"");
                } else {
                    invoke.push(ch);
                }
            }
            invoke.push('"');
        } else {
            invoke.push_str(arg);
        }
    }
    let inner = match exit_pipe_name {
        Some(pipe_name) => {
            format!("({invoke} & (call echo ^%ERRORLEVEL^%)>&9) 9>\\\\.\\pipe\\{pipe_name}")
        }
        None => invoke,
    };
    escape_outer_cmd_raw_arg(&format!("\"{inner}\""))
}

/// cmd 终端里执行程序：`cmd /C start cmd /K ""%CMD_TERMINAL_PROGRAM_VAR%" ..."`。
/// 外层用 `^` 转义引号与 `%`（经 `raw_arg` 原样拼进命令行），防止外层 `cmd` 提前展开
/// `%VAR%` 后在空格或 `&` 处切开。`start` 会继承这里设置的环境变量。
///
/// **Security**：`program_str` 与 `args` 会原样交给终端执行，调用方必须保证内容可信
/// （当前只由后端用已探测的二进制路径调用）。
fn cmd_terminal_command(
    program_str: &str,
    args: &[&str],
    exit_pipe_name: Option<&str>,
) -> std::process::Command {
    let mut command = windows_start_command(&["cmd", "/K"], &[], &effective_path_string());
    command
        .raw_arg(format_cmd_k_raw_arg(args, exit_pipe_name))
        .env(CMD_TERMINAL_PROGRAM_VAR, program_str);
    command
}

fn format_powershell_terminal_command(args: &[&str], exit_pipe_name: Option<&str>) -> String {
    // 路径经环境变量传入，避免外层 `cmd /C start` 提前展开路径里的 `%...%`；
    // PowerShell 直接执行 `& $env:CC_SWITCH_TERMINAL_PROGRAM`，空格与特殊字符都安全。
    // 命令串内不能出现双引号或 `%`，否则经 `cmd /C start` 透传会被截断或展开。
    let invoke = if args.is_empty() {
        format!("& $env:{CMD_TERMINAL_PROGRAM_VAR}")
    } else {
        let ps_args: Vec<String> = args
            .iter()
            .map(|a| format!("'{}'", a.replace('\'', "''")))
            .collect();
        format!("& $env:{CMD_TERMINAL_PROGRAM_VAR} {}", ps_args.join(" "))
    };
    match exit_pipe_name {
        Some(pipe_name) => format!(
            "$__p = [System.IO.Pipes.NamedPipeClientStream]::new('.', '{pipe_name}', [System.IO.Pipes.PipeDirection]::Out); \
             try {{ $__p.Connect(5000); $__w = [System.IO.StreamWriter]::new($__p) }} catch {{ $__w = $null }}; \
             $__rc = 1; \
             try {{ $global:LASTEXITCODE = $null; {invoke}; $__rc = if ($null -ne $LASTEXITCODE) {{ $LASTEXITCODE }} elseif ($?) {{ 0 }} else {{ 1 }} }} \
             finally {{ if ($__w) {{ try {{ $__w.WriteLine($__rc); $__w.Flush() }} catch {{}}; $__w.Dispose() }}; $__p.Dispose() }}"
        ),
        None => invoke,
    }
}

fn powershell_terminal_command(
    program_str: &str,
    args: &[&str],
    exit_pipe_name: Option<&str>,
) -> std::process::Command {
    let ps_cmd = format_powershell_terminal_command(args, exit_pipe_name);
    windows_start_command(
        &[
            windows_powershell_program(&effective_path_string()),
            "-NoExit",
            "-Command",
            ps_cmd.as_str(),
        ],
        &[(CMD_TERMINAL_PROGRAM_VAR, program_str)],
        &effective_path_string(),
    )
}

fn wt_terminal_command(
    program_str: &str,
    args: &[&str],
    exit_pipe_name: Option<&str>,
) -> std::process::Command {
    // 旧版 Windows Terminal 不一定继承自定义环境变量，路径仍经命令行传入：
    // 前置 `call`（无退出管道时）或在括号内直接执行（有退出管道时）避免 `cmd /K` 剥掉引号；
    // 有空白时 wt 会自动给参数加引号，无空白时 wt 不加引号，因此先给内层 `cmd` 的特殊字符
    // 加 `^` 转义，再整体转义给外层 `cmd`。
    let inner_arg = if program_str.chars().any(char::is_whitespace) {
        format!("\"{program_str}\"")
    } else {
        escape_outer_cmd_raw_arg(program_str)
    };
    if let Some(pipe_name) = exit_pipe_name {
        let mut command =
            windows_start_command(&["wt", "cmd", "/K"], &[], &effective_path_string());
        command
            .raw_arg(escape_outer_cmd_raw_arg("("))
            .raw_arg(escape_outer_cmd_raw_arg(&inner_arg))
            .args(args.iter().copied())
            .raw_arg(escape_outer_cmd_raw_arg("&"))
            .raw_arg(escape_outer_cmd_raw_arg("(call"))
            .arg("echo")
            .raw_arg(escape_outer_cmd_raw_arg("^%ERRORLEVEL^%)>&9"))
            .raw_arg(escape_outer_cmd_raw_arg(")"))
            .raw_arg(escape_outer_cmd_raw_arg(&format!(
                "9>\\\\.\\pipe\\{pipe_name}"
            )));
        return command;
    }
    let mut command =
        windows_start_command(&["wt", "cmd", "/K", "call"], &[], &effective_path_string());
    command
        .raw_arg(escape_outer_cmd_raw_arg(&inner_arg))
        .args(args.iter().copied());
    command
}

/// 在服务端首选终端里直接执行一个程序，不写临时 .bat：.bat 里的命令要交给 cmd 按 PATH
/// 解析，残留的启动器脚本（如被卸载 CLI 留下的 `agy.cmd`）会把客户端文件恢复回来；这里
/// 把完整路径作为 UTF-16 参数直接交给终端，也不经过代码页解码（#8034 只影响 .bat 的
/// 文件字节）。窗口用 `/K`、`-NoExit` 保持打开，命令退出后用户仍看得到输出。cmd 分支
/// 给路径多包一层双引号并经外层转义交给 `cmd /K`，用户名带 `&`、`(`、`)`、`%` 等字符时也能跑。
/// `envs` 加给启动的终端（`start` 会继承；旧版 Windows Terminal 的新标签不一定继承），
/// `env_removals` 从中删掉。
///
/// **Security**：`program` 与 `args` 会原样交给终端执行，调用方必须保证内容可信
/// （当前只由后端用已探测的二进制路径调用）。
fn launch_windows_terminal_command(
    program: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
    env_removals: &[&str],
    exit_pipe_name: Option<&str>,
) -> Result<(), String> {
    let program_str = program.to_string_lossy().to_string();
    let preferred = crate::settings::get_preferred_terminal();
    let terminal = preferred.as_deref().unwrap_or("cmd");
    let run = |mut command: std::process::Command, terminal_name: &str| {
        command.envs(envs.iter().copied());
        run_terminal_command(command, terminal_name, env_removals)
    };

    let result = match terminal {
        "powershell" => {
            let command = powershell_terminal_command(&program_str, args, exit_pipe_name);
            run(command, "PowerShell")
        }
        "wt" => {
            let command = wt_terminal_command(&program_str, args, exit_pipe_name);
            run(command, "Windows Terminal")
        }
        _ => {
            let command = cmd_terminal_command(&program_str, args, exit_pipe_name);
            run(command, "cmd")
        }
    };

    if result.is_err() && terminal != "cmd" {
        log::warn!(
            "首选终端 {terminal} 启动失败，回退到 cmd: {:?}",
            result.as_ref().err()
        );
        let command = cmd_terminal_command(&program_str, args, exit_pipe_name);
        return run(command, "cmd");
    }
    result
}

/// 在 Windows 首选终端里直接执行程序，并经本地命名管道监听程序退出码或终端关闭，
/// 结果写回 `exit_file`（不落临时 `.bat`）。
pub(crate) async fn launch_terminal_command_with_exit_file(
    program: PathBuf,
    args: Vec<String>,
    envs: Vec<(&'static str, String)>,
    env_removals: &'static [&'static str],
    exit_file: Option<PathBuf>,
) -> Result<(), String> {
    let pipe = exit_file.and_then(|path| match WindowsExitPipe::bind(path) {
        Ok(pipe) => Some(pipe),
        Err(err) => {
            log::warn!("[TerminalLaunch] 创建退出码命名管道失败，改为仅等待登录完成: {err}");
            None
        }
    });
    let pipe_name = pipe.as_ref().map(|p| p.pipe_name().to_string());

    let result = tokio::task::spawn_blocking(move || {
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let env_refs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        launch_windows_terminal_command(
            &program,
            &arg_refs,
            &env_refs,
            env_removals,
            pipe_name.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("launch task join error: {e}"))?;

    if result.is_ok() {
        if let Some(pipe) = pipe {
            pipe.spawn_watcher();
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::decode_command_output;

    #[test]
    fn cmd_terminal_command_wraps_bin_for_cmd_quote_rules() {
        // 用户名带 `&`、`(`、`)`、`%` 等字符时（agy 安装目录随之带上），`cmd /K "<路径>"` 会
        // 被 cmd 剥引号切开（#10067 的同类问题）。路径必须多包一层双引号、经 `^` 转义后由
        // raw_arg 原样拼进命令行，并经环境变量传给终端，外层与内层 `cmd` 都不会提前展开 `%`。
        let program = r"C:\Users\Name With (Space) & 100% ^caret!\agy.exe";
        let command = cmd_terminal_command(program, &["--model", "a & b"], None);

        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let expected_raw = format_cmd_k_raw_arg(&["--model", "a & b"], None);
        let placeholder_index = args
            .iter()
            .position(|a| a == &expected_raw)
            .expect("escaped double-quoted %VAR% command must be passed verbatim");
        assert_eq!(&args[placeholder_index - 1], "/K");

        let carried = command
            .get_envs()
            .find(|(k, _)| *k == CMD_TERMINAL_PROGRAM_VAR)
            .expect("program path must travel in the subprocess env")
            .1
            .expect("env value must be set")
            .to_string_lossy()
            .to_string();
        assert_eq!(carried, program);
    }

    #[test]
    fn cmd_start_runs_programs_under_special_char_paths() {
        // 完整模拟 `windows_start_command`（外层 `cmd /C start /B /WAIT` + 内层 `cmd /C`）：
        // 覆盖无空格与含空格/非 ASCII/`&`/`(`/`)`/`@`/`^`/`%`/`!` 路径，以及带 `&` 的参数。
        let root = tempfile::tempdir().unwrap();
        let cases = [
            "a&b(c)%PATH%@^!",
            "张三 Name (With) & 100% %PATH% ^caret @ !",
        ];

        for dir_name in cases {
            let dir = root.path().join(dir_name);
            std::fs::create_dir_all(&dir).unwrap();
            let script = dir.join("agy_like.cmd");
            // echo 的参数不能直接内插 `%~2`：值为 `a & b` 时 cmd 会在 echo 行里把 `&`
            // 当命令分隔符切开（'b]' is not recognized...）。先用带引号的 `set` 存下来，
            // 再经延迟展开输出——延迟展开发生在解析之后，值里的特殊字符不会再被解析。
            std::fs::write(
                &script,
                "@echo off\r\nsetlocal EnableDelayedExpansion\r\nset \"ARG2=%~2\"\r\necho RAN:[%~1]:[!ARG2!]\r\n@exit /b 0\r\n",
            )
            .unwrap();

            for extra_args in [&[][..], &["--arg", "a & b"][..]] {
                let mut cmd = std::process::Command::new("cmd");
                cmd.args([
                    "/D", "/V:OFF", "/C", "start", "/B", "/WAIT", "cmd", "/D", "/V:OFF", "/C",
                ])
                .raw_arg(format_cmd_k_raw_arg(extra_args, None))
                .env(CMD_TERMINAL_PROGRAM_VAR, &script)
                .current_dir(std::env::var_os("SystemRoot").unwrap());
                let output = cmd.output().unwrap();
                assert!(output.status.success(), "case={dir_name}: {output:?}");
                let printed = decode_command_output(&output.stdout);
                let expected = if extra_args.is_empty() {
                    "RAN:[]:[]"
                } else {
                    "RAN:[--arg]:[a & b]"
                };
                assert_eq!(printed.trim(), expected, "case={dir_name}: {output:?}");
            }
        }
    }

    #[test]
    fn powershell_terminal_command_runs_programs_under_special_char_paths() {
        let program = r"C:\Users\Name (With) & %PATH% 'quote' ^caret!\agy.exe";
        let command = powershell_terminal_command(program, &["--arg", "a'b"], None);
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert!(args
            .iter()
            .any(|a| a == &format!("& $env:{CMD_TERMINAL_PROGRAM_VAR} '--arg' 'a''b'")));
        assert_eq!(
            command
                .get_envs()
                .find(|(k, _)| *k == CMD_TERMINAL_PROGRAM_VAR)
                .and_then(|(_, v)| v)
                .map(|v| v.to_string_lossy().to_string()),
            Some(program.to_string())
        );

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("张三 (With) & %PATH% ^caret @ !");
        std::fs::create_dir_all(&dir).unwrap();
        let hostname_exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("hostname.exe");
        let target_exe = dir.join("agy_like.exe");
        std::fs::copy(&hostname_exe, &target_exe).unwrap();

        let ps_cmd = format!("& $env:{CMD_TERMINAL_PROGRAM_VAR}");
        let output = std::process::Command::new("cmd")
            .args([
                "/D",
                "/V:OFF",
                "/C",
                "start",
                "/B",
                "/WAIT",
                windows_powershell_program(&effective_path_string()),
                "-NoProfile",
                "-Command",
                &ps_cmd,
            ])
            .env(CMD_TERMINAL_PROGRAM_VAR, &target_exe)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            !decode_command_output(&output.stdout).trim().is_empty(),
            "{output:?}"
        );
    }

    #[test]
    fn wt_terminal_command_escapes_special_char_paths() {
        let with_space = r"C:\Users\Name (With) & 100% ^caret!\agy.exe";
        let cmd_space = wt_terminal_command(with_space, &[], None);
        let args_space: Vec<String> = cmd_space
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert_eq!(
            args_space,
            vec![
                "/C",
                "start",
                "wt",
                "cmd",
                "/K",
                "call",
                &escape_outer_cmd_raw_arg(&format!("\"{with_space}\"")),
            ]
        );

        let no_space = r"C:\Users\a&b(c)%d@^!\agy.exe";
        let cmd_nospace = wt_terminal_command(no_space, &[], None);
        let args_nospace: Vec<String> = cmd_nospace
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert_eq!(
            args_nospace,
            vec![
                "/C",
                "start",
                "wt",
                "cmd",
                "/K",
                "call",
                &escape_outer_cmd_raw_arg(&escape_outer_cmd_raw_arg(no_space)),
            ]
        );
    }

    #[tokio::test]
    async fn windows_exit_pipe_captures_cmd_exit_codes_under_special_char_paths() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("张三 (With) & 100% %PATH% ^caret @ !");
        std::fs::create_dir_all(&dir).unwrap();
        let hostname_exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("hostname.exe");
        let target_exe = dir.join("agy_like.exe");
        std::fs::copy(&hostname_exe, &target_exe).unwrap();
        let system_cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");

        let cases: Vec<(PathBuf, Vec<&str>, &str)> = vec![
            (target_exe, Vec::new(), "0"),
            // 单数字退出码 `1`：防止 `(call echo ...)` 外层缺少括号时 `1>&9` 被 cmd 误解析成句柄重定向
            (system_cmd.clone(), vec!["/c", "exit", "1"], "1"),
            (system_cmd, vec!["/c", "exit", "42"], "42"),
        ];

        for (index, (program, args, expected_code)) in cases.into_iter().enumerate() {
            let exit_file = dir.join(format!("exit_{index}.status"));
            let pipe = WindowsExitPipe::bind(exit_file.clone()).unwrap();
            let raw_arg = format_cmd_k_raw_arg(&args, Some(pipe.pipe_name()));
            let handle = tokio::spawn(watch_windows_exit_pipe(
                pipe.server,
                pipe.exit_file,
                std::time::Duration::from_secs(10),
                std::time::Duration::from_secs(10),
            ));

            let output = tokio::task::spawn_blocking(move || {
                std::process::Command::new("cmd")
                    .args([
                        "/D", "/V:OFF", "/C", "start", "/B", "/WAIT", "cmd", "/D", "/V:OFF", "/C",
                    ])
                    .raw_arg(raw_arg)
                    .env(CMD_TERMINAL_PROGRAM_VAR, &program)
                    .current_dir(std::env::var_os("SystemRoot").unwrap())
                    .output()
                    .unwrap()
            })
            .await
            .unwrap();
            assert!(output.status.success(), "case={index}: {output:?}");

            handle.await.unwrap();
            assert_eq!(
                std::fs::read_to_string(&exit_file).unwrap().trim(),
                expected_code,
                "case={index}"
            );
        }
    }

    #[tokio::test]
    async fn windows_exit_pipe_captures_powershell_exit_code() {
        let root = tempfile::tempdir().unwrap();
        let exit_file = root.path().join("ps_exit.status");
        let pipe = WindowsExitPipe::bind(exit_file.clone()).unwrap();
        let ps_cmd = format_powershell_terminal_command(&["/c", "exit 42"], Some(pipe.pipe_name()));
        assert!(!ps_cmd.contains('"') && !ps_cmd.contains('%'));

        let handle = tokio::spawn(watch_windows_exit_pipe(
            pipe.server,
            pipe.exit_file,
            std::time::Duration::from_secs(10),
            std::time::Duration::from_secs(10),
        ));

        let system_cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        let ps_program = windows_powershell_program(&effective_path_string());
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("cmd")
                .args([
                    "/D",
                    "/V:OFF",
                    "/C",
                    "start",
                    "/B",
                    "/WAIT",
                    ps_program,
                    "-NoProfile",
                    "-Command",
                    &ps_cmd,
                ])
                .env(CMD_TERMINAL_PROGRAM_VAR, &system_cmd)
                .output()
                .unwrap()
        })
        .await
        .unwrap();
        assert!(output.status.success(), "{output:?}");

        handle.await.unwrap();
        assert_eq!(std::fs::read_to_string(&exit_file).unwrap().trim(), "42");
    }

    #[tokio::test]
    async fn windows_exit_pipe_writes_closed_on_eof_and_ignores_connect_timeout() {
        let root = tempfile::tempdir().unwrap();

        // A. 终端窗口被直接关掉（管道连上后未写退出码即 EOF）-> 写入 `closed`
        let closed_exit_file = root.path().join("closed.status");
        let pipe = WindowsExitPipe::bind(closed_exit_file.clone()).unwrap();
        let pipe_path = format!(r"\\.\pipe\{}", pipe.pipe_name());
        let handle = tokio::spawn(watch_windows_exit_pipe(
            pipe.server,
            pipe.exit_file,
            std::time::Duration::from_secs(5),
            std::time::Duration::from_secs(5),
        ));
        let client = tokio::net::windows::named_pipe::ClientOptions::new()
            .read(false)
            .write(true)
            .open(&pipe_path)
            .unwrap();
        drop(client);
        handle.await.unwrap();
        assert_eq!(
            std::fs::read_to_string(&closed_exit_file).unwrap().trim(),
            "closed"
        );

        // B. 管道一直无人连接直至超时 -> 绝不误写 exit_file（免得误杀正在进行的登录）
        let timeout_exit_file = root.path().join("timeout.status");
        let timeout_pipe = WindowsExitPipe::bind(timeout_exit_file.clone()).unwrap();
        watch_windows_exit_pipe(
            timeout_pipe.server,
            timeout_pipe.exit_file,
            std::time::Duration::from_millis(50),
            std::time::Duration::from_secs(1),
        )
        .await;
        assert!(!timeout_exit_file.exists());
    }

    #[test]
    fn wt_terminal_command_with_exit_pipe_escapes_special_char_paths() {
        let pipe_name = "cc-switch-test";
        let expected_tail = vec![
            escape_outer_cmd_raw_arg("&"),
            escape_outer_cmd_raw_arg("(call"),
            "echo".to_string(),
            escape_outer_cmd_raw_arg("^%ERRORLEVEL^%)>&9"),
            escape_outer_cmd_raw_arg(")"),
            escape_outer_cmd_raw_arg(&format!("9>\\\\.\\pipe\\{pipe_name}")),
        ];

        let with_space = r"C:\Users\Name (With) & 100% ^caret!\agy.exe";
        let cmd_space = wt_terminal_command(with_space, &[], Some(pipe_name));
        let args_space: Vec<String> = cmd_space
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let mut expected_space = vec![
            "/C".to_string(),
            "start".to_string(),
            "wt".to_string(),
            "cmd".to_string(),
            "/K".to_string(),
            escape_outer_cmd_raw_arg("("),
            escape_outer_cmd_raw_arg(&format!("\"{with_space}\"")),
        ];
        expected_space.extend(expected_tail.clone());
        assert_eq!(args_space, expected_space);

        let no_space = r"C:\Users\a&b(c)%d@^!\agy.exe";
        let cmd_nospace = wt_terminal_command(no_space, &[], Some(pipe_name));
        let args_nospace: Vec<String> = cmd_nospace
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let mut expected_nospace = vec![
            "/C".to_string(),
            "start".to_string(),
            "wt".to_string(),
            "cmd".to_string(),
            "/K".to_string(),
            escape_outer_cmd_raw_arg("("),
            escape_outer_cmd_raw_arg(&escape_outer_cmd_raw_arg(no_space)),
        ];
        expected_nospace.extend(expected_tail);
        assert_eq!(args_nospace, expected_nospace);
    }
}
