//! 桌面应用在本机装没装、装在哪、什么版本。只查本机，不联网。
//!
//! ZCode、WorkBuddy 没有命令可探，配置文件又要等客户端用过才有，装了没打开过时只看配置文件会
//! 误报「未安装」；Antigravity 和 DeepSeek Harness 则是命令行之外另有桌面版，还要显示路径和版本。
//! 这里的「本机」指服务端所在的机器。

use serde::Serialize;
use std::path::{Path, PathBuf};

/// 「应用」页桌面版子行的数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopAppStatus {
    pub supported: bool,
    pub installed: bool,
    pub version: Option<String>,
    pub install_path: Option<String>,
}

/// 检测到的安装路径（macOS 是 `.app`，Windows 是主程序）和版本。
pub(crate) type DetectedApp = (PathBuf, Option<String>);

impl DesktopAppStatus {
    pub(crate) fn from_detected(detected: Option<DetectedApp>) -> Self {
        let (install_path, version) = detected.unzip();
        Self {
            supported: cfg!(any(target_os = "macos", windows, target_os = "linux")),
            installed: install_path.is_some(),
            version: version.flatten(),
            install_path: install_path.map(|path| path.to_string_lossy().into_owned()),
        }
    }
}

/// 本机有没有装名为 `product_name` 的桌面应用。
///
/// - macOS 认 `/Applications` 和 `~/Applications` 下的应用包。
/// - Windows 认系统「已安装的应用」列表（卸载注册表），用户改过安装位置也查得到。
/// - Linux 没有固定的安装位置，一律返回 `false`，由调用方按配置文件判断。
pub fn is_installed(product_name: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        bundle_in(
            &[
                PathBuf::from("/Applications"),
                crate::config::get_home_dir().join("Applications"),
            ],
            product_name,
        )
    }
    #[cfg(windows)]
    {
        !read_uninstall_entries(product_name).is_empty()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = product_name;
        false
    }
}

#[cfg(target_os = "macos")]
fn bundle_in(applications: &[PathBuf], product_name: &str) -> bool {
    let bundle = format!("{product_name}.app");
    applications
        .iter()
        .any(|dir| dir.join(&bundle).join("Contents/Info.plist").is_file())
}

/// 卸载注册表里的一项。
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Default)]
struct UninstallEntry {
    display_name: String,
    display_version: Option<String>,
    display_icon: Option<String>,
    install_location: Option<String>,
    uninstall_string: Option<String>,
}

#[cfg(windows)]
fn read_uninstall_entries(product_name: &str) -> Vec<UninstallEntry> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let roots = [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let mut entries = Vec::new();
    for (hive, subkey) in roots {
        let Ok(parent) = RegKey::predef(hive).open_subkey(subkey) else {
            continue;
        };
        for key in parent.enum_keys().flatten() {
            let Ok(item) = parent.open_subkey(&key) else {
                continue;
            };
            let value = |name: &str| item.get_value::<String, _>(name).ok();
            let Some(display_name) =
                value("DisplayName").filter(|name| is_display_name_of(name, product_name))
            else {
                continue;
            };
            entries.push(UninstallEntry {
                display_name,
                display_version: value("DisplayVersion"),
                display_icon: value("DisplayIcon"),
                install_location: value("InstallLocation"),
                uninstall_string: value("UninstallString"),
            });
        }
    }
    entries
}

/// 卸载列表里的显示名是不是这个应用：产品名本身，或后面只跟 `Desktop`、版本号或两者
/// （electron-builder 默认写 `ZCode 4.0.0`）。`WorkBuddy AI 5.9.4` 是另一个应用，数据目录也不同，
/// 不能算成 WorkBuddy。
#[cfg(any(windows, test))]
fn is_display_name_of(display_name: &str, product_name: &str) -> bool {
    let name = display_name.trim().to_ascii_lowercase();
    let Some(rest) = name.strip_prefix(&product_name.to_ascii_lowercase()) else {
        return false;
    };
    let rest = rest.strip_prefix(" desktop").unwrap_or(rest);
    if rest.is_empty() {
        return true;
    }
    rest.strip_prefix(' ').is_some_and(|version| {
        let version = version.trim_start();
        version
            .strip_prefix('v')
            .unwrap_or(version)
            .starts_with(|c: char| c.is_ascii_digit())
    })
}

#[cfg(any(windows, test))]
fn unquote(raw: &str) -> &str {
    raw.trim().trim_matches('"').trim()
}

/// `DisplayIcon` 里的主程序路径，去掉引号和 `,0` 这样的图标序号；指向别的程序时不算。
#[cfg(any(windows, test))]
fn exe_from_display_icon(raw: &str, exe_name: &str) -> Option<PathBuf> {
    let trimmed = unquote(raw);
    let path = match trimmed.rsplit_once(',') {
        Some((head, index))
            if !index.is_empty()
                && index
                    .trim()
                    .trim_start_matches('-')
                    .chars()
                    .all(|c| c.is_ascii_digit()) =>
        {
            unquote(head)
        }
        _ => trimmed,
    };
    let path = PathBuf::from(path);
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(exe_name))
        .then_some(path)
}

#[cfg(any(windows, test))]
fn uninstaller_dir(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    let exe = match trimmed.strip_prefix('"') {
        Some(rest) => rest.split_once('"')?.0,
        None => trimmed.split_whitespace().next()?,
    };
    Path::new(exe).parent().map(Path::to_path_buf)
}

/// 先按卸载注册表找 `exe_names` 里满足 `is_valid_exe` 的主程序，再看默认安装位置。
#[cfg(any(windows, test))]
fn detect_windows(
    product_name: &str,
    exe_names: &[&str],
    entries: &[UninstallEntry],
    default_exes: &[PathBuf],
    is_valid_exe: impl Fn(&Path) -> bool,
) -> Option<DetectedApp> {
    let is_app = |exe: &Path| {
        exe.is_file() && exe.parent().is_some_and(|dir| !is_vscode_ide(dir)) && is_valid_exe(exe)
    };
    let mut pathless_version = None;
    for entry in entries {
        if !is_display_name_of(&entry.display_name, product_name) {
            continue;
        }
        let version = entry
            .display_version
            .as_deref()
            .and_then(sanitize_version)
            .or_else(|| {
                let rest = entry
                    .display_name
                    .trim()
                    .get(product_name.len()..)?
                    .trim_start();
                // `OpenCode Desktop 2.6.4`：版本号前面还有个 Desktop
                let rest = match rest.get(..7) {
                    Some(head) if head.eq_ignore_ascii_case("desktop") => rest.get(7..)?,
                    _ => rest,
                };
                sanitize_version(rest)
            });
        let candidates: Vec<PathBuf> = exe_names
            .iter()
            .flat_map(|exe_name| {
                [
                    entry
                        .display_icon
                        .as_deref()
                        .and_then(|icon| exe_from_display_icon(icon, exe_name)),
                    entry
                        .install_location
                        .as_deref()
                        .map(unquote)
                        .filter(|dir| !dir.is_empty())
                        .map(|dir| Path::new(dir).join(exe_name)),
                    entry
                        .uninstall_string
                        .as_deref()
                        .and_then(uninstaller_dir)
                        .map(|dir| dir.join(exe_name)),
                ]
            })
            .flatten()
            .collect();
        if let Some(exe) = candidates.iter().find(|exe| is_app(exe)) {
            return Some((exe.clone(), version));
        }
        // 只在注册表项未记录明确路径时，才把版本号留给默认路径兜底；
        // 明确指向旧路径但文件已不存在的残留项不能污染新安装的版本号。
        if candidates.is_empty() && pathless_version.is_none() {
            pathless_version = version;
        }
    }
    let exe = default_exes.iter().find(|exe| is_app(exe))?;
    Some((exe.clone(), pathless_version))
}

#[cfg(any(target_os = "macos", test))]
fn detect_macos(bundles: &[PathBuf]) -> Option<DetectedApp> {
    let bundle = bundles.iter().find(|bundle| {
        bundle.join("Contents/Info.plist").is_file()
            && !bundle.join("Contents/Resources/app/product.json").is_file()
    })?;
    let version = info_plist_string(
        &bundle.join("Contents/Info.plist"),
        "CFBundleShortVersionString",
    )
    .and_then(|version| sanitize_version(&version));
    Some((bundle.clone(), version))
}

/// 读 `Info.plist` 里一个字符串值。上游用 `plist` 库；这里只要两三个固定的键，不为它加依赖。
#[cfg(any(target_os = "macos", test))]
pub(crate) fn info_plist_string(path: &Path, key: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    // 二进制格式交给系统自带的 plutil 转成 XML，结果写到 stdout，不改原文件。
    #[cfg(target_os = "macos")]
    let bytes = if bytes.starts_with(b"bplist") {
        std::process::Command::new("/usr/bin/plutil")
            .args(["-convert", "xml1", "-o", "-", "--"])
            .arg(path)
            .output()
            .ok()
            .filter(|output| output.status.success())?
            .stdout
    } else {
        bytes
    };
    plist_xml_string(std::str::from_utf8(&bytes).ok()?, key).map(str::to_owned)
}

/// XML plist 里 `key` 后面紧跟着的字符串；后面跟的不是字符串时返回 `None`。
#[cfg(any(target_os = "macos", test))]
fn plist_xml_string<'a>(xml: &'a str, key: &str) -> Option<&'a str> {
    let after_key = xml.split_once(&format!("<key>{key}</key>"))?.1;
    let value = after_key.trim_start().strip_prefix("<string>")?;
    Some(value.split_once("</string>")?.0.trim())
}

/// Windows 上按多个主程序名、默认安装目录名找桌面应用（如 OpenCode Desktop 的新旧安装包）；
/// `is_valid_exe` 用来排除同名的别的程序。
#[cfg(windows)]
pub(crate) fn detect_windows_candidates(
    product_name: &str,
    exe_names: &[&str],
    windows_dirs: &[&str],
    is_valid_exe: impl Fn(&Path) -> bool,
) -> Option<DetectedApp> {
    let roots: Vec<PathBuf> = [
        dirs::data_local_dir().map(|dir| dir.join("Programs")),
        std::env::var_os("ProgramFiles")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut default_exes = Vec::new();
    for windows_dir in windows_dirs {
        for root in &roots {
            for exe_name in exe_names {
                default_exes.push(root.join(windows_dir).join(exe_name));
            }
        }
    }
    detect_windows(
        product_name,
        exe_names,
        &read_uninstall_entries(product_name),
        &default_exes,
        is_valid_exe,
    )
}

/// 桌面应用 `product_name` 的安装位置和版本。`windows_dir` 是 Windows 默认安装目录名。
/// Linux 的安装方式各应用不同，由各自的配置模块检测。
#[cfg(any(target_os = "macos", windows))]
pub(crate) fn detect(product_name: &str, windows_dir: &str) -> Option<DetectedApp> {
    #[cfg(target_os = "macos")]
    {
        let _ = windows_dir;
        let bundle = format!("{product_name}.app");
        detect_macos(&[
            PathBuf::from("/Applications").join(&bundle),
            crate::config::get_home_dir()
                .join("Applications")
                .join(&bundle),
        ])
    }
    #[cfg(windows)]
    {
        let exe_name = format!("{product_name}.exe");
        detect_windows_candidates(product_name, &[&exe_name], &[windows_dir], |_| true)
    }
}

/// VS Code 系 IDE 的安装目录包含 `resources/app/product.json`，用来和同名的 Electron
/// 桌面应用（如 Antigravity IDE 与 Antigravity）区分。
#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn is_vscode_ide(dir: &Path) -> bool {
    dir.join("resources/app/product.json").is_file()
}

pub(crate) fn sanitize_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let version = trimmed.strip_prefix(['v', 'V']).unwrap_or(trimmed);
    (version.len() <= 64
        && version.starts_with(|c: char| c.is_ascii_digit())
        && !version.chars().any(char::is_control))
    .then(|| version.to_string())
}

/// 当前用户装的 MSIX 包里名字符合 `filter` 的那些：包全名和安装目录（注册表 AppModel 仓库里的
/// `PackageRootFolder`）。
#[cfg(windows)]
pub(crate) fn windows_package_roots(filter: impl Fn(&str) -> bool) -> Vec<(String, PathBuf)> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    let Ok(parent) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(SUBKEY) else {
        return Vec::new();
    };
    let mut packages = Vec::new();
    for full_name in parent.enum_keys().flatten() {
        if !filter(&full_name) {
            continue;
        }
        let Ok(item) = parent.open_subkey(&full_name) else {
            continue;
        };
        let Ok(root) = item.get_value::<String, _>("PackageRootFolder") else {
            continue;
        };
        let trimmed = root.trim();
        if !trimmed.is_empty() {
            packages.push((full_name, PathBuf::from(trimmed)));
        }
    }
    packages
}

#[cfg(target_os = "macos")]
pub(crate) fn is_macos_bundle(path: &Path) -> bool {
    path.join("Contents/Info.plist").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_name_matches_the_product_with_or_without_a_version() {
        for name in ["ZCode", "zcode", " ZCode 4.0.0 ", "ZCode v4.0.0"] {
            assert!(is_display_name_of(name, "ZCode"), "{name}");
        }
        assert!(is_display_name_of("WorkBuddy 5.12.1", "WorkBuddy"));
        for name in ["WorkBuddy AI", "WorkBuddy AI 5.9.4", "WorkBuddyX", ""] {
            assert!(!is_display_name_of(name, "WorkBuddy"), "{name}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_the_app_bundle_in_any_applications_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = [tmp.path().join("system"), tmp.path().join("user")];
        // 同名前缀的另一个应用、没有 Info.plist 的空壳都不算
        let contents = |dir: &PathBuf, app: &str| dir.join(app).join("Contents");
        std::fs::create_dir_all(contents(&dirs[0], "WorkBuddy.app")).unwrap();
        let other = contents(&dirs[0], "WorkBuddy AI.app");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("Info.plist"), "").unwrap();
        assert!(!bundle_in(&dirs, "WorkBuddy"));

        let installed = contents(&dirs[1], "WorkBuddy.app");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::write(installed.join("Info.plist"), "").unwrap();
        assert!(bundle_in(&dirs, "WorkBuddy"));
    }

    fn entry(name: &str, version: Option<&str>, icon: Option<String>) -> UninstallEntry {
        UninstallEntry {
            display_name: name.into(),
            display_version: version.map(Into::into),
            display_icon: icon,
            ..Default::default()
        }
    }

    #[test]
    fn windows_detection_matches_registry_and_ignores_ide_or_stale_entries() {
        for name in [
            "Antigravity",
            "Antigravity 2.34.0",
            "Antigravity v2.34.0",
            "Antigravity Desktop",
        ] {
            assert!(is_display_name_of(name, "Antigravity"), "{name}");
        }
        for name in [
            "Antigravity IDE",
            "Antigravity IDE 1.0.0",
            "Antigravity CLI",
        ] {
            assert!(!is_display_name_of(name, "Antigravity"), "{name}");
        }
        for name in [
            "DeepSeek Harness CLI",
            "深度求索 Harness",
            "DeepSeek Harness 测试",
        ] {
            assert!(!is_display_name_of(name, "DeepSeek Harness"), "{name}");
        }

        let tmp = tempfile::tempdir().unwrap();
        let app = |dir: &str| {
            let dir = tmp.path().join(dir);
            std::fs::create_dir_all(dir.join("resources/app")).unwrap();
            let exe = dir.join("Antigravity.exe");
            std::fs::write(&exe, b"mz").unwrap();
            exe
        };
        let exe = app("custom");
        let ide_exe = app("ide");
        std::fs::write(tmp.path().join("ide/resources/app/product.json"), "{}").unwrap();
        let icon = |exe: &Path| Some(format!("\"{}\",0", exe.display()));
        let detect = |entries: &[UninstallEntry], defaults: &[PathBuf]| {
            detect_windows(
                "Antigravity",
                &["Antigravity.exe"],
                entries,
                defaults,
                |_| true,
            )
        };

        let other = entry("Antigravity IDE 1.0.0", Some("1.0.0"), icon(&exe));
        let ide = entry("Antigravity", Some("1.9.0"), icon(&ide_exe));
        let gone = tmp.path().join("gone/Antigravity.exe");
        let stale = entry("Antigravity 2.33.0", Some("2.33.0"), icon(&gone));
        let current = entry("Antigravity 2.34.0", None, icon(&exe));
        assert_eq!(
            detect(&[other, ide.clone(), stale.clone(), current], &[]),
            Some((exe.clone(), Some("2.34.0".into())))
        );
        assert_eq!(detect(&[ide], &[ide_exe]), None);

        // 残留项不算装了，它的版本号也不能安到默认位置的新安装上
        let default = std::slice::from_ref(&exe);
        assert_eq!(detect(std::slice::from_ref(&stale), &[]), None);
        assert_eq!(detect(&[stale], default), Some((exe.clone(), None)));
        assert_eq!(detect(&[], default), Some((exe.clone(), None)));
        let pathless = entry("Antigravity 2.34.0", Some("2.34.0"), None);
        assert_eq!(
            detect(&[pathless], default),
            Some((exe.clone(), Some("2.34.0".into())))
        );

        // electron-builder 的 DisplayIcon 可能是 uninstallerIcon.ico，这时靠卸载程序所在目录
        let by_uninstaller = UninstallEntry {
            uninstall_string: Some(format!(
                "\"{}\" /currentuser",
                exe.with_file_name("Uninstall Antigravity.exe").display()
            )),
            ..entry(
                "Antigravity",
                Some("2.34.0"),
                icon(&exe.with_file_name("uninstallerIcon.ico")),
            )
        };
        assert_eq!(
            detect(&[by_uninstaller], &[]),
            Some((exe, Some("2.34.0".into())))
        );
    }

    const OPENCODE_EXES: [&str; 2] = ["opencode-desktop.exe", "OpenCode.exe"];

    #[test]
    fn windows_detection_supports_multiple_exe_names_and_desktop_version_prefix() {
        for name in [
            "OpenCode",
            "OpenCode Desktop",
            "OpenCode 2.6.4",
            "OpenCode Desktop 2.6.4",
            "OpenCode Desktop v2.6.4",
        ] {
            assert!(is_display_name_of(name, "OpenCode"), "{name}");
        }
        for name in [
            "OpenCode DesktopFoo",
            "OpenCode CLI",
            "OpenCode Desktop CLI",
        ] {
            assert!(!is_display_name_of(name, "OpenCode"), "{name}");
        }

        let tmp = tempfile::tempdir().unwrap();
        let app = |dir: &str, exe: &str| {
            let dir = tmp.path().join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let exe = dir.join(exe);
            std::fs::write(&exe, b"mz").unwrap();
            exe
        };
        let v26_exe = app("ai.opencode.desktop", "opencode-desktop.exe");
        let v25_exe = app("@opencode-aidesktop", "OpenCode.exe");
        let v26_dir = v26_exe.parent().unwrap();
        let icon = |exe: &Path| Some(format!("\"{}\",0", exe.display()));
        let detect = |entry: UninstallEntry, defaults: &[PathBuf]| {
            detect_windows("OpenCode", &OPENCODE_EXES, &[entry], defaults, |_| true)
        };
        let v26 = Some((v26_exe.clone(), Some("2.6.4".to_string())));

        // 没写 DisplayVersion 时从「OpenCode Desktop 2.6.4」里取
        assert_eq!(
            detect(entry("OpenCode Desktop 2.6.4", None, icon(&v26_exe)), &[]),
            v26
        );
        let by_location = UninstallEntry {
            install_location: Some(format!("\"{}\"", v26_dir.display())),
            ..entry("OpenCode Desktop", Some("2.6.4"), None)
        };
        assert_eq!(detect(by_location, &[]), v26);
        let by_uninstaller = UninstallEntry {
            uninstall_string: Some(format!(
                "\"{}\" /S",
                v26_dir.join("uninstall.exe").display()
            )),
            ..entry("OpenCode", Some("2.6.4"), None)
        };
        assert_eq!(detect(by_uninstaller, &[]), v26);

        // 注册表里只有残留项，靠默认安装位置
        let stale = entry(
            "OpenCode Desktop 2.6.0",
            Some("2.6.0"),
            icon(&tmp.path().join("gone/opencode-desktop.exe")),
        );
        assert_eq!(
            detect(stale, &[v26_exe.clone(), v25_exe.clone()]),
            Some((v26_exe, None))
        );

        let legacy = entry("OpenCode 2.5.1", Some("2.5.1"), icon(&v25_exe));
        assert_eq!(
            detect(legacy, &[]),
            Some((v25_exe, Some("2.5.1".to_string())))
        );
    }

    #[test]
    fn windows_detection_rejects_standalone_cli_entry_and_its_version() {
        let tmp = tempfile::tempdir().unwrap();
        let write = |path: &str| {
            let path = tmp.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"").unwrap();
            path
        };
        let winget_exe = write("winget/opencode/opencode.exe");
        let desktop_exe = write("Programs/ai.opencode.desktop/opencode-desktop.exe");
        let winget = entry(
            "opencode",
            Some("1.9.9"),
            Some(format!("\"{}\",0", winget_exe.display())),
        );
        let detect = |defaults: &[PathBuf]| {
            detect_windows(
                "OpenCode",
                &OPENCODE_EXES,
                std::slice::from_ref(&winget),
                defaults,
                |exe| {
                    exe.file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("opencode-desktop.exe"))
                },
            )
        };
        assert_eq!(detect(&[]), None);
        // 独立 CLI 的版本号不能安到默认位置的桌面版上
        assert_eq!(
            detect(std::slice::from_ref(&desktop_exe)),
            Some((desktop_exe.clone(), None))
        );
    }

    #[test]
    fn macos_detection_reads_info_plist_and_ignores_missing_or_ide_bundles() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = |name: &str, version: &str| {
            let bundle = tmp.path().join(name);
            std::fs::create_dir_all(bundle.join("Contents/Resources/app")).unwrap();
            std::fs::write(
                bundle.join("Contents/Info.plist"),
                format!("<plist><dict><key>CFBundleName</key><string>App</string>\n<key>CFBundleShortVersionString</key>\n<string>{version}</string></dict></plist>"),
            )
            .unwrap();
            bundle
        };
        let empty = tmp.path().join("Empty.app");
        std::fs::create_dir_all(&empty).unwrap();
        let ide = bundle("IDE.app", "1.0.0");
        std::fs::write(ide.join("Contents/Resources/app/product.json"), "{}").unwrap();
        let app = bundle("DeepSeek Harness.app", "0.3.0-rc.2");
        assert_eq!(
            detect_macos(&[tmp.path().join("Missing.app"), empty, ide, app.clone()]),
            Some((app, Some("0.3.0-rc.2".into())))
        );
    }

    #[test]
    fn plist_string_must_directly_follow_its_key() {
        let xml = "<dict><key>CFBundleIdentifier</key>\n\t<string>com.openai.codex</string>\
                   <key>Flag</key><true/><key>Other</key><string>value</string></dict>";
        assert_eq!(
            plist_xml_string(xml, "CFBundleIdentifier"),
            Some("com.openai.codex")
        );
        // 值不是字符串时，不能拿后面另一个键的值顶上
        assert_eq!(plist_xml_string(xml, "Flag"), None);
        assert_eq!(plist_xml_string(xml, "Missing"), None);
        assert_eq!(plist_xml_string("bplist00...", "CFBundleIdentifier"), None);
    }
}
