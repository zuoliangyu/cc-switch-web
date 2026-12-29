//! Windows 上升级 Antigravity CLI：按官方清单自己下载，不用 `agy update`。
//!
//! `agy update` 有 10 分钟硬超时，Windows 的二进制有 300 多 MB，网络慢时每次都在第 600 秒
//! 失败。这里不限总时长、断了接着下；SHA-512 对上之后才动已安装的文件：先把旧的改名
//! （Windows 允许给运行中的 exe 改名），再移入新的，移不进去就把旧的改回来。
//! 只用于官方脚本装的那处，包管理器装的仍由各自的包管理器升级。
use std::path::Path;

#[cfg(target_os = "windows")]
use super::{
    effective_path_string, finish_lifecycle_output, resolve_windows_curl,
    resolve_windows_powershell, tool_curl_home, tool_lifecycle_progress, ToolLifecycleProgress,
    CREATE_NO_WINDOW,
};

/// 清单里的下载地址必须匹配它。地址会作为参数传给 curl，空白和引号一律不收。
#[cfg(target_os = "windows")]
const DOWNLOAD_URL_PATTERN: &str = r#"^https://[^\s"'`]+$"#;

const UPDATE_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
$env:PSModulePath = "$PSHOME\Modules;$env:PSModulePath"
$manifestUrl = '__AGY_MANIFEST_URL__'
$urlPattern = '__AGY_URL_PATTERN__'
$bin = '__AGY_LAUNCHER__'
$curl = '__AGY_CURL__'
$retryDelay = __AGY_RETRY_MS__
$dir = [System.IO.Path]::GetDirectoryName($bin)
$a = @('--connect-timeout', '30', '--speed-limit', '1024', '--speed-time', '60', '--ssl-revoke-best-effort')
function Get-Sha512($path) { (Get-FileHash -LiteralPath $path -Algorithm SHA512).Hash.ToLowerInvariant() }
function Move-WithRetry($from, $to) {
  for ($i = 0; $i -lt 20; $i++) {
    try { Move-Item -LiteralPath $from -Destination $to -ErrorAction Stop; return $true } catch { Start-Sleep -Milliseconds $retryDelay }
  }
  return $false
}
$raw = (& $curl -fsSL @a $manifestUrl | Out-String)
if ($LASTEXITCODE -ne 0) { throw "Antigravity CLI update: failed to fetch manifest (curl exit $LASTEXITCODE)" }
$manifest = $raw | ConvertFrom-Json
$version = [string]$manifest.version
$url = [string]$manifest.url
$expected = ([string]$manifest.sha512).ToLowerInvariant()
if (($version -notmatch '^[0-9A-Za-z][0-9A-Za-z.+-]*$') -or ($expected -notmatch '^[0-9a-f]{128}$') -or ($url -notmatch $urlPattern)) { throw 'Antigravity CLI update: invalid release manifest' }
$staged = Join-Path $dir ("agy-" + $version + ".download")
$verified = (Test-Path -LiteralPath $staged) -and ((Get-Sha512 $staged) -eq $expected)
if (-not $verified) {
  Write-Output ("Downloading Antigravity CLI " + $version + "...")
  for ($t = 1; $t -le 5; $t++) {
    $status = [string](& $curl -fL -C - @a --progress-bar -w '%{http_code}' $url -o $staged)
    $code = $LASTEXITCODE
    if ($code -eq 0) { break }
    # The server cannot resume this partial file: start over.
    if ($code -eq 33 -or $status -eq '416') { Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue }
    if ($t -lt 5) { Start-Sleep -Milliseconds ($retryDelay * 4) }
  }
  if ($code -ne 0) { throw "Antigravity CLI update: download failed (curl exit $code)" }
  if ((Get-Sha512 $staged) -ne $expected) {
    Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue
    throw 'Antigravity CLI update: SHA-512 checksum mismatch'
  }
}
$old = $bin + "." + [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() + ".old"
$moved = $false
if (Test-Path -LiteralPath $bin) {
  $moved = Move-WithRetry $bin $old
  if (-not $moved) { throw ("Antigravity CLI update: cannot move " + $bin + " aside") }
}
if (-not (Move-WithRetry $staged $bin)) {
  if ($moved -and -not (Move-WithRetry $old $bin)) {
    throw ("Antigravity CLI update: cannot replace " + $bin + "; the previous version is kept at " + $old)
  }
  throw ("Antigravity CLI update: cannot replace " + $bin)
}
Get-ChildItem -LiteralPath $dir -Filter 'agy.exe*.old' -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
Get-ChildItem -LiteralPath $dir -Filter 'agy-*.download' -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
Write-Output ("Updated Antigravity CLI to " + $version)
"#;

/// 填好参数的升级脚本。值都放在 PowerShell 单引号串里，单引号翻倍。
fn update_script(
    manifest_url: &str,
    url_pattern: &str,
    launcher: &Path,
    curl: &Path,
    retry_ms: u32,
) -> String {
    let quote = |value: &str| value.replace('\'', "''");
    let path = |path: &Path| {
        quote(&super::windows_shell_compatible_path(path).to_string_lossy()).into_boxed_str()
    };
    // 路径最后填，路径里就算有占位符字样也不会再被替换。
    UPDATE_SCRIPT
        .replace("__AGY_MANIFEST_URL__", &quote(manifest_url))
        .replace("__AGY_URL_PATTERN__", &quote(url_pattern))
        .replace("__AGY_RETRY_MS__", &retry_ms.to_string())
        .replace("__AGY_CURL__", &path(curl))
        .replace("__AGY_LAUNCHER__", &path(launcher))
}

#[cfg(target_os = "windows")]
fn official_manifest_url(arch: &str) -> Option<String> {
    let arch = match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        _ => return None,
    };
    Some(format!(
        "{}/manifests/windows_{arch}.json",
        super::tool_version::AGY_UPDATER_BASE_URL
    ))
}

/// 升级 `launcher` 这处官方脚本装的 agy。调用方要先确认它就是用户确认过的那处。
#[cfg(target_os = "windows")]
pub(super) fn run(launcher: &Path, progress: &ToolLifecycleProgress) -> Result<(), String> {
    let curl = resolve_windows_curl().ok_or("curl.exe is required to update Antigravity CLI.")?;
    let manifest_url = official_manifest_url(std::env::consts::ARCH)
        .ok_or("Unsupported Windows architecture for Antigravity CLI updates.")?;
    let powershell = resolve_windows_powershell().ok_or("PowerShell is not available.")?;
    let script = update_script(&manifest_url, DOWNLOAD_URL_PATTERN, launcher, &curl, 500);
    let script_dir = tempfile::Builder::new()
        .prefix("cc_switch_lifecycle_")
        .tempdir()
        .map_err(|e| format!("创建脚本目录失败: {e}"))?;
    let effective_path = effective_path_string();
    let mut command = script_command(&powershell, &script, script_dir.path())
        .map_err(|e| format!("写入脚本文件失败: {e}"))?;
    command.env("PATH", &effective_path);
    crate::services::claude_account::login::apply_global_proxy_env(&mut command);
    super::apply_windows_system_proxy_env(&mut command);
    tool_curl_home::apply_windows_curl_revocation_env(
        &mut command,
        script_dir.path(),
        &effective_path,
    );
    let output = tool_lifecycle_progress::run_with_progress(command, progress)
        .map_err(|e| format!("启动升级进程失败: {e}"))?;
    finish_lifecycle_output(&output)
}

/// 脚本写成带 BOM 的 UTF-16LE 文件再用 `-File` 运行：PowerShell 5.1 不会把里面的中文路径
/// 认错，也不受 cmd 的 8191 字符命令行限制。
#[cfg(target_os = "windows")]
fn script_command(
    powershell: &Path,
    script: &str,
    dir: &Path,
) -> std::io::Result<std::process::Command> {
    use std::os::windows::process::CommandExt;

    let file = dir.join("tool_update.ps1");
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(script.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&file, bytes)?;
    let mut command = std::process::Command::new(powershell);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(super::windows_shell_compatible_path(&file))
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_quotes_paths_and_checks_before_replacing() {
        let script = update_script(
            "https://example.test/windows_amd64.json",
            "^https://",
            Path::new(r"D:\it's here\agy\bin\agy.exe"),
            Path::new(r"C:\Windows\System32\curl.exe"),
            500,
        );
        assert!(script.contains("$manifestUrl = 'https://example.test/windows_amd64.json'"));
        assert!(script.contains(r"$bin = 'D:\it''s here\agy\bin\agy.exe'"));
        assert!(script.contains(r"$curl = 'C:\Windows\System32\curl.exe'"));
        assert!(!script.contains("__AGY_"), "{script}");
        // 不能交给 curl --retry，它会从头重下
        assert!(!script.contains("--retry"));
        let hash = script.find("SHA-512 checksum mismatch").unwrap();
        let move_aside = script.find("Move-WithRetry $bin $old").unwrap();
        assert!(hash < move_aside);
    }

    #[cfg(target_os = "windows")]
    mod windows {
        use super::*;
        use sha2::{Digest, Sha512};
        use std::io::{Read, Write};
        use std::path::PathBuf;

        #[test]
        fn production_uses_the_official_manifest_and_https_downloads_only() {
            let url = official_manifest_url("x86_64").unwrap();
            assert_eq!(
                url,
                format!(
                    "{}/manifests/windows_amd64.json",
                    super::super::super::tool_version::AGY_UPDATER_BASE_URL
                )
            );
            assert!(url.starts_with("https://"));
            assert_eq!(official_manifest_url("x86"), None);
            let pattern = regex::Regex::new(DOWNLOAD_URL_PATTERN).unwrap();
            assert!(pattern.is_match("https://storage.googleapis.com/a/agy.exe"));
            for bad in [
                "http://example.test/agy.exe",
                "file:///C:/agy.exe",
                "https://example.test/a -o C:/x",
                "https://example.test/a\" -o \"C:/x",
            ] {
                assert!(!pattern.is_match(bad), "{bad}");
            }
        }

        /// 只监听 127.0.0.1 的假服务：`/manifest` 返回清单，其余路径返回新的二进制。
        fn serve(sha512: String, body: &'static [u8]) -> String {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let manifest = serde_json::json!({
                "version": "9.9.9",
                "url": format!("{base}/agy.exe"),
                "sha512": sha512,
            })
            .to_string();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                        match stream.read(&mut chunk) {
                            Ok(read) if read > 0 => request.extend_from_slice(&chunk[..read]),
                            _ => break,
                        }
                    }
                    let content: &[u8] = if request.starts_with(b"GET /manifest ") {
                        manifest.as_bytes()
                    } else {
                        body
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        content.len()
                    );
                    let _ = stream.write_all(content);
                }
            });
            format!("{base}/manifest")
        }

        fn sha512(body: &[u8]) -> String {
            format!("{:x}", Sha512::digest(body))
        }

        /// 在临时目录里真的跑一遍脚本；代理和用户的 curlrc 都隔开。
        fn run_script(manifest_url: &str, launcher: &Path) -> std::process::Output {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(".curlrc"), "").unwrap();
            let script = update_script(
                manifest_url,
                r"^http://127\.0\.0\.1:\d+/",
                launcher,
                &super::super::super::windows_system_executable("curl.exe"),
                20,
            );
            let powershell = super::super::super::windows_system_executable("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe");
            script_command(&powershell, &script, dir.path())
                .unwrap()
                .env("CURL_HOME", dir.path())
                .env("NO_PROXY", "*")
                .env("no_proxy", "*")
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap()
        }

        fn installed() -> (tempfile::TempDir, PathBuf) {
            let root = tempfile::tempdir().unwrap();
            let bin = root.path().join("it's 测试").join("agy.exe");
            std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
            std::fs::write(&bin, "old").unwrap();
            (root, bin)
        }

        fn files(bin: &Path) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(bin.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        #[test]
        fn verified_download_replaces_the_binary_and_cleans_up() {
            let (_root, bin) = installed();
            let output = run_script(&serve(sha512(b"new binary"), b"new binary"), &bin);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(std::fs::read(&bin).unwrap(), b"new binary");
            assert_eq!(files(&bin), ["agy.exe"]);
        }

        #[test]
        fn checksum_mismatch_keeps_the_installed_binary() {
            let (_root, bin) = installed();
            let output = run_script(&serve(sha512(b"expected"), b"tampered"), &bin);
            assert!(!output.status.success());
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("checksum mismatch"),
                "{output:?}"
            );
            assert_eq!(std::fs::read(&bin).unwrap(), b"old");
            assert_eq!(files(&bin), ["agy.exe"]);
        }

        #[test]
        fn failed_replacement_restores_the_installed_binary() {
            use std::os::windows::fs::OpenOptionsExt;

            let (_root, bin) = installed();
            // 下载好的文件被占用（允许读、不允许移动），新文件移不进去
            let staged = bin.with_file_name("agy-9.9.9.download");
            std::fs::write(&staged, b"new binary").unwrap();
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&staged)
                .unwrap();
            let output = run_script(&serve(sha512(b"new binary"), b"new binary"), &bin);
            drop(held);
            assert!(!output.status.success());
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("cannot replace"),
                "{output:?}"
            );
            assert_eq!(std::fs::read(&bin).unwrap(), b"old");
            assert_eq!(files(&bin), ["agy-9.9.9.download", "agy.exe"]);
        }
    }
}
