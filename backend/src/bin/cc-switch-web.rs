use cc_switch_lib::WebServerOptions;

fn print_usage() {
    println!("Usage: cc-switch-web [options]");
    println!();
    println!("Options:");
    println!("  -b, --backend-port <PORT>   Preferred backend/web port");
    println!("      --host <HOST>           Bind host, default 127.0.0.1");
    println!(
        "      --port-scan-count <N>   Number of ports to try starting from the preferred port"
    );
    println!("      --restore-damaged-db <FILENAME>");
    println!("                              Restore a damaged DB from a backup and exit (stop the server first)");
    println!("  -h, --help                  Show this help message");
    #[cfg(any(windows, target_os = "macos"))]
    println!("      --no-tray               Run without the system tray icon");
    println!();
    println!("Environment variables:");
    println!("  CC_SWITCH_WEB_HOST");
    println!("  CC_SWITCH_WEB_PORT");
    println!("  CC_SWITCH_WEB_PORT_SCAN_COUNT");
    println!("  CC_SWITCH_WEB_ACCESS_KEY    Optional Web API access key (minimum 16 characters)");
    println!("  CC_SWITCH_WEB_ALLOWED_ORIGINS");
    println!(
        "                              Comma-separated page origins allowed to call the Web API, such as"
    );
    println!(
        "                              https://cc.example.com (for a custom domain without an access key)"
    );
    println!("  CC_SWITCH_WEB_UPGRADE_WITHOUT_BACKUP");
    println!(
        "                              Set to 1 to upgrade the database even if the backup before it fails"
    );
    #[cfg(any(windows, target_os = "macos"))]
    println!("  CC_SWITCH_WEB_TRAY          Set to 0 to run without the system tray icon");
}

fn parse_u16_arg(flag: &str, value: &str) -> Result<u16, String> {
    value
        .parse::<u16>()
        .map_err(|_| format!("invalid value for {flag}: {value}"))
}

fn parse_usize_arg(flag: &str, value: &str) -> Result<usize, String> {
    let parsed = value
        .parse::<usize>()
        .map_err(|_| format!("invalid value for {flag}: {value}"))?;

    if parsed == 0 {
        return Err(format!("{flag} must be greater than 0"));
    }

    Ok(parsed)
}

fn apply_long_option(options: &mut WebServerOptions, arg: &str) -> Result<(), String> {
    let Some((flag, value)) = arg.split_once('=') else {
        return Err(format!("unsupported argument: {arg}"));
    };

    match flag {
        "--host" => {
            options.host = value.to_string();
            Ok(())
        }
        "--backend-port" | "--port" => {
            options.preferred_port = parse_u16_arg(flag, value)?;
            Ok(())
        }
        "--port-scan-count" => {
            options.port_scan_count = parse_usize_arg(flag, value)?;
            Ok(())
        }
        _ => Err(format!("unsupported argument: {arg}")),
    }
}

struct CliOptions {
    server: WebServerOptions,
    /// `--no-tray`：不显示托盘图标（只对 Windows / macOS 有意义）
    no_tray: bool,
}

fn parse_options() -> Result<Option<CliOptions>, String> {
    let mut options = WebServerOptions::from_env();
    let mut no_tray = false;
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                return Ok(None);
            }
            "--no-tray" => no_tray = true,
            "--host" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--host requires a value".to_string())?;
                options.host = value;
            }
            "-b" | "--backend-port" | "--port" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{arg} requires a value"))?;
                options.preferred_port = parse_u16_arg(arg.as_str(), &value)?;
            }
            "--port-scan-count" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--port-scan-count requires a value".to_string())?;
                options.port_scan_count = parse_usize_arg("--port-scan-count", &value)?;
            }
            _ if arg.starts_with("--host=")
                || arg.starts_with("--backend-port=")
                || arg.starts_with("--port=")
                || arg.starts_with("--port-scan-count=") =>
            {
                apply_long_option(&mut options, &arg)?;
            }
            _ => return Err(format!("unsupported argument: {arg}")),
        }
    }

    Ok(Some(CliOptions {
        server: options,
        no_tray,
    }))
}

/// 托盘默认开；`--no-tray` 或 `CC_SWITCH_WEB_TRAY=0`（也认 false / off / no）关闭。
/// Linux 与 Docker 构建里没有托盘代码，恒为关。
fn tray_enabled(cli: &CliOptions) -> bool {
    if !cfg!(any(windows, target_os = "macos")) || cli.no_tray {
        return false;
    }
    !matches!(
        std::env::var("CC_SWITCH_WEB_TRAY")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "0" | "false" | "off" | "no"
    )
}

/// Windows 双击启动时，系统给本进程单独开了一个控制台窗口：有托盘时把它释放掉，只留托盘图标。
/// 从已有的终端里启动（控制台还挂着终端自己的进程）时保留，命令行里照样看日志。
/// 返回是否释放了控制台（释放了就把日志改写到文件）。
#[cfg(windows)]
fn release_owned_console() -> bool {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut pids = [0u32; 2];
    // SAFETY: 缓冲区长度与传入的个数一致；返回值是挂在本控制台上的进程数
    let attached = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) };
    // SAFETY: 释放本进程自己的控制台，之后标准输出写入会被 Rust 运行时当作成功丢弃
    attached == 1 && unsafe { FreeConsole() } != 0
}

/// 控制台被释放后的日志文件：数据目录下的 `logs/cc-switch-web.log`，超过 5 MB 时把旧的改名为 `.old`。
#[cfg(windows)]
fn open_log_file() -> Option<std::fs::File> {
    const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
    let dir = cc_switch_lib::app_data_dir().join("logs");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("cc-switch-web.log");
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&path, dir.join("cc-switch-web.log.old"));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}

fn init_logger(log_file: Option<std::fs::File>) {
    let env = env_logger::Env::default().default_filter_or("info");
    let mut builder = env_logger::Builder::from_env(env);
    builder.format_timestamp_millis();
    if let Some(file) = log_file {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    let _ = builder.try_init();
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--restore-damaged-db") {
        let mut args = std::env::args().skip(2);
        let (Some(filename), None) = (args.next(), args.next()) else {
            eprintln!("请先停止服务，运行 cc-switch-web --restore-damaged-db <备份文件名>");
            std::process::exit(1);
        };
        match cc_switch_lib::restore_damaged_database(&filename) {
            Ok(kept) => println!(
                "已恢复 {filename}，损坏的数据库保留在 {}。请重新启动服务。",
                kept.display()
            ),
            Err(error) => {
                eprintln!("数据库恢复失败: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let cli = match parse_options() {
        Ok(Some(cli)) => cli,
        Ok(None) => return,
        Err(error) => {
            eprintln!("{error}");
            eprintln!("Use --help to see available options.");
            std::process::exit(1);
        }
    };
    let tray = tray_enabled(&cli);

    #[cfg(windows)]
    let log_file = if tray && release_owned_console() {
        open_log_file()
    } else {
        None
    };
    #[cfg(not(windows))]
    let log_file = None;
    init_logger(log_file);

    #[cfg(any(windows, target_os = "macos"))]
    if tray {
        cc_switch_lib::tray::run(cli.server);
    }
    // Linux / Docker 构建没有托盘，`tray_enabled` 恒为 false
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = tray;

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("tokio runtime init failed: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = runtime.block_on(cc_switch_lib::run_web_server_with_options(cli.server)) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
