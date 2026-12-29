use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HANDLE;

use super::process::{args_run_node_script, ProcessTracker, GRACEFUL_STOP_TIMEOUT};
use crate::app_config::AppType;
use crate::desktop_app::{detect_windows_candidates, windows_package_roots};

const CODEX_BETA_PACKAGE: &str = "OpenAI.CodexBeta";
const CODEX_PACKAGES: &[&str] = &["OpenAI.Codex", CODEX_BETA_PACKAGE];
const CLAUDE_PACKAGES: &[&str] = &["Claude", "Anthropic.Claude"];

// 打开 Appx 应用要用 AUMID；管进程一律按主程序的完整路径。
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub(super) executable: PathBuf,
    pub(super) app_id: Option<String>,
    pub(super) install_root: Option<PathBuf>,
    pub(super) extra_process_names: &'static [&'static str],
}

impl Target {
    pub(super) fn application(path: PathBuf) -> Self {
        Self {
            executable: path,
            app_id: None,
            install_root: None,
            extra_process_names: &[],
        }
    }

    pub(super) fn with_install_root(
        executable: PathBuf,
        install_root: PathBuf,
        extra_process_names: &'static [&'static str],
    ) -> Self {
        Self {
            executable,
            app_id: None,
            install_root: Some(install_root),
            extra_process_names,
        }
    }
}

#[derive(Default)]
pub(super) struct Discovery {
    packages: OnceLock<Vec<AppxPackage>>,
}

struct AppxPackage {
    name: &'static str,
    family_name: String,
    version: [u16; 4],
    install_location: PathBuf,
}

impl Discovery {
    fn appx_target(&self, names: &[&str]) -> Option<Target> {
        let packages = self.packages.get_or_init(|| {
            let roots =
                windows_package_roots(|full_name| desktop_package_name(full_name).is_some());
            sorted_packages(roots)
        });
        packages
            .iter()
            .filter(|package| names.contains(&package.name))
            .find_map(AppxPackage::target)
    }
}

/// Windows 服务跑在会话 0，那里没有用户的桌面：在里面启动的程序用户看不到。
pub(super) fn has_desktop_session() -> bool {
    own_session().is_some_and(|session| session != 0)
}

pub(super) fn find_target(app: &AppType, home: &Path, discovery: &Discovery) -> Option<Target> {
    match app {
        AppType::Codex => discovery
            .appx_target(CODEX_PACKAGES)
            .or_else(|| find_codex_executable(home).map(Target::application)),
        AppType::ClaudeDesktop => find_claude_executable(home)
            .map(claude_target)
            .or_else(|| discovery.appx_target(CLAUDE_PACKAGES)),
        AppType::Agy => crate::agy_config::desktop_launch_target()
            .filter(|path| is_application_file(path))
            .map(Target::application),
        _ => None,
    }
}

fn claude_target(executable: PathBuf) -> Target {
    if let Some(root) = squirrel_claude_install_root(&executable) {
        return Target::with_install_root(executable, root, &["Claude.exe"]);
    }
    Target::application(executable)
}

/// Squirrel 安装：外层的 `claude.exe` 只负责拉起 `app-<版本>` 目录里的主程序，两层都要管。
fn squirrel_claude_install_root(executable: &Path) -> Option<PathBuf> {
    let parent = executable.parent()?;
    if parent
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("AnthropicClaude"))
        || parent.join("Update.exe").is_file()
    {
        return Some(parent.to_path_buf());
    }
    if parent
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().starts_with("app-"))
    {
        if let Some(grandparent) = parent.parent() {
            if grandparent.join("Update.exe").is_file() || grandparent.join("claude.exe").is_file()
            {
                return Some(grandparent.to_path_buf());
            }
        }
    }
    None
}

pub(super) fn is_current(target: &Target, app: &AppType) -> bool {
    let path = &target.executable;
    if !is_application_file(path) {
        return false;
    }
    if target.app_id.is_some() {
        return true;
    }
    match app {
        AppType::Codex => has_image_name(path, "Codex.exe") && has_codex_resources(path),
        AppType::ClaudeDesktop => has_image_name(path, "Claude.exe"),
        AppType::Agy => !path.parent().is_some_and(crate::desktop_app::is_vscode_ide),
        _ => false,
    }
}

fn is_application_file(path: &Path) -> bool {
    path.is_absolute()
        && path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file())
}

fn has_image_name(path: &Path, name: &str) -> bool {
    path.file_name()
        .is_some_and(|file| file.eq_ignore_ascii_case(OsStr::new(name)))
}

pub(super) fn is_running(target: &Target, app: &AppType) -> Result<bool, String> {
    let mut matcher = ProcessMatcher::new(target, app).ok_or("Invalid desktop executable")?;
    Ok(!matcher.matching_pids()?.is_empty())
}

pub(super) fn stop(target: &Target, app: &AppType, label: &str) -> Result<(), String> {
    let mut matcher =
        ProcessMatcher::new(target, app).ok_or_else(|| format!("Invalid {label} executable"))?;
    ensure_current(target, app, label)?;
    let mut remaining = matcher.matching_pids()?;
    if remaining.is_empty() {
        return Ok(());
    }

    request_windows_close(&remaining, &mut matcher);
    matcher.wait_for_exit(&mut remaining, GRACEFUL_STOP_TIMEOUT)?;
    if remaining.is_empty() {
        return Ok(());
    }

    // 强制结束前再核对一次安装位置；每个进程在用来结束它的那个句柄上重新核对。
    ensure_current(target, app, label)?;
    for &process_id in &remaining {
        matcher.terminate_matching_process(process_id);
    }
    matcher.wait_for_exit(&mut remaining, GRACEFUL_STOP_TIMEOUT)?;
    if remaining.is_empty() {
        return Ok(());
    }

    let process_ids = remaining
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "{label} did not exit completely; remaining process IDs: {process_ids}"
    ))
}

fn ensure_current(target: &Target, app: &AppType, label: &str) -> Result<(), String> {
    if is_current(target, app) {
        Ok(())
    } else {
        Err(format!("{label} desktop executable is no longer available"))
    }
}

pub(super) fn launch(target: &Target, label: &str) -> Result<(), String> {
    if !is_application_file(&target.executable) {
        return Err(format!("{label} desktop executable is no longer available"));
    }
    let mut command = match &target.app_id {
        None => Command::new(&target.executable),
        Some(app_id) => {
            let mut command = Command::new(explorer_executable());
            command.arg(format!("shell:AppsFolder\\{app_id}"));
            command
        }
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    super::launch_env::scrub(&mut command);
    hide_console(&mut command);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Failed to launch {label}: {error}"))
}

fn find_codex_executable(home: &Path) -> Option<PathBuf> {
    find_codex_executable_in_roots(&local_app_data(home), &program_files_roots())
}

fn find_codex_executable_in_roots(
    local_app_data: &Path,
    program_files_roots: &[PathBuf],
) -> Option<PathBuf> {
    [
        "OpenAI/Codex/Codex.exe",
        "Programs/OpenAI/Codex/Codex.exe",
        "Programs/Codex/Codex.exe",
    ]
    .into_iter()
    .map(|relative| local_app_data.join(relative))
    .chain(program_files_roots.iter().flat_map(|root| {
        [
            root.join("OpenAI/Codex/Codex.exe"),
            root.join("Codex/Codex.exe"),
        ]
    }))
    .find(|path| is_application_file(path) && has_codex_resources(path))
}

// 单独一个 codex.exe 可能是命令行版，放在像样的目录里也不能当桌面版。
fn has_codex_resources(executable: &Path) -> bool {
    let resources = executable.with_file_name("resources");
    ["app.asar", "owl-app.ini", "owl-electron-app.json"]
        .iter()
        .any(|name| resources.join(name).is_file())
}

/// 先用应用页那套检测（卸载列表和默认位置），再看它没覆盖的几个安装位置。
fn find_claude_executable(home: &Path) -> Option<PathBuf> {
    let detected = detect_windows_candidates("Claude", &["Claude.exe"], &["Claude"], |exe| {
        is_application_file(exe)
    });
    if let Some((path, _)) = detected {
        return Some(path);
    }
    let local = local_app_data(home);
    [
        local.join("AnthropicClaude/claude.exe"),
        local.join("Claude/Claude.exe"),
    ]
    .into_iter()
    .chain(
        program_files_roots()
            .into_iter()
            .map(|root| root.join("Claude/Claude.exe")),
    )
    .find(|path| is_application_file(path))
}

fn local_app_data(home: &Path) -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("AppData/Local"))
}

fn program_files_roots() -> Vec<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn desktop_package_name(identity: &str) -> Option<&'static str> {
    let (name, suffix) = identity.split_once('_')?;
    if suffix.is_empty() {
        return None;
    }
    CODEX_PACKAGES
        .iter()
        .chain(CLAUDE_PACKAGES)
        .copied()
        .find(|expected| name.eq_ignore_ascii_case(expected))
}

fn sorted_packages(roots: Vec<(String, PathBuf)>) -> Vec<AppxPackage> {
    let mut packages = roots
        .into_iter()
        .filter_map(|(full_name, root)| AppxPackage::parse(&full_name, root))
        .collect::<Vec<_>>();
    // 版本更高的 Beta 不能排在能用的正式版前面。
    packages.sort_by_key(|package| {
        (
            package.name == CODEX_BETA_PACKAGE,
            std::cmp::Reverse(package.version),
        )
    });
    packages
}

impl AppxPackage {
    fn parse(full_name: &str, install_location: PathBuf) -> Option<Self> {
        // 名称_版本_架构_资源ID_发布者ID；带资源 ID 的是资源包，不是应用。
        let mut parts = full_name.split('_');
        let name = desktop_package_name(full_name)?;
        let identity = parts.next()?;
        let version = package_version(parts.next()?)?;
        if parts.next()?.is_empty() || !parts.next()?.is_empty() {
            return None;
        }
        let publisher = parts.next()?;
        if publisher.is_empty()
            || parts.next().is_some()
            || !publisher.bytes().all(|byte| byte.is_ascii_alphanumeric())
        {
            return None;
        }
        Some(Self {
            name,
            family_name: format!("{identity}_{publisher}"),
            version,
            install_location,
        })
    }

    fn target(&self) -> Option<Target> {
        let manifest =
            std::fs::read_to_string(self.install_location.join("AppxManifest.xml")).ok()?;
        // 注册表里的旧路径不能把别的包的程序当成目标。
        let identity = xml_tags(&manifest, "Identity").next()?;
        if !xml_attr(identity, "Name")?.eq_ignore_ascii_case(self.name)
            || package_version(xml_attr(identity, "Version")?)? != self.version
        {
            return None;
        }
        // 打开和管进程用同一个 Application：清单里可能有多个，不能只取第一个 Id。
        let mut applications = xml_tags(&manifest, "Application");
        applications.find_map(|tag| {
            let id = xml_attr(tag, "Id")?.trim();
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
            {
                return None;
            }
            let relative = Path::new(xml_attr(tag, "Executable")?.trim());
            if !is_desktop_entry(self.name, id, relative) {
                return None;
            }
            let executable = self.install_location.join(relative);
            is_application_file(&executable).then(|| Target {
                executable,
                app_id: Some(format!("{}!{id}", self.family_name)),
                install_root: None,
                extra_process_names: &[],
            })
        })
    }
}

// Appx 版本最多四段数字，短的在后面补零。
fn package_version(version: &str) -> Option<[u16; 4]> {
    let mut numbers = [0; 4];
    for (index, part) in version.split('.').enumerate() {
        *numbers.get_mut(index)? = part.parse().ok()?;
    }
    Some(numbers)
}

fn is_desktop_entry(package: &str, id: &str, relative: &Path) -> bool {
    let Some(parent) = relative.parent() else {
        return false;
    };
    let in_app = parent.as_os_str().eq_ignore_ascii_case(OsStr::new("app"));
    // 不认绝对路径、`..` 和 app/resources/bin 这样放命令行版的子目录。
    if !parent.as_os_str().is_empty() && !in_app {
        return false;
    }
    if CODEX_PACKAGES.contains(&package) {
        // OpenAI.Codex 26.1209 的 App 入口是 app/ChatGPT.exe。只在 Codex 包的这个入口上认，
        // 别处的 ChatGPT.exe 不算 Codex。
        return has_image_name(relative, "Codex.exe")
            || (id == "App" && in_app && has_image_name(relative, "ChatGPT.exe"));
    }
    CLAUDE_PACKAGES.contains(&package) && has_image_name(relative, "Claude.exe")
}

fn xml_tags<'a>(mut manifest: &'a str, local_name: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::from_fn(move || loop {
        let (_, rest) = manifest.split_once('<')?;
        if let Some(comment) = rest.strip_prefix("!--") {
            manifest = comment.split_once("-->")?.1;
            continue;
        }
        if let Some(text) = rest.strip_prefix("![CDATA[") {
            manifest = text.split_once("]]>")?.1;
            continue;
        }
        let (tag, tail) = rest.split_once('>')?;
        manifest = tail;
        let name = tag.split_ascii_whitespace().next().unwrap_or_default();
        if !name.starts_with('/') && name.rsplit(':').next() == Some(local_name) {
            return Some(tag);
        }
    })
}

fn xml_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut attrs = &tag[tag.find(char::is_whitespace)?..];
    while attrs.starts_with(char::is_whitespace) {
        let (key, rest) = attrs.trim_start().split_once('=')?;
        let quoted = rest.trim_start();
        let quote = quoted.chars().next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let (value, tail) = quoted[1..].split_once(quote)?;
        if key.trim_end() == name {
            return Some(value);
        }
        attrs = tail;
    }
    None
}

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn open(access: u32, pid: u32) -> Option<Self> {
        use windows_sys::Win32::System::Threading::OpenProcess;
        let handle = unsafe { OpenProcess(access, 0, pid) };
        (!handle.is_null()).then_some(Self(handle))
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// 进程所在的登录会话，读不到时为 `None`。
fn process_session(handle: HANDLE) -> Option<u32> {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessSessionInformation,
    };
    let mut session = 0u32;
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            ProcessSessionInformation,
            (&mut session as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
            std::ptr::null_mut(),
        )
    };
    (status >= 0).then_some(session)
}

fn own_session() -> Option<u32> {
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    static SESSION: OnceLock<Option<u32>> = OnceLock::new();
    *SESSION.get_or_init(|| process_session(unsafe { GetCurrentProcess() }))
}

/// 进程启动时的参数，读不到时为 `None`。
fn process_args(handle: HANDLE) -> Option<Vec<String>> {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    use windows_sys::Win32::Foundation::{LocalFree, UNICODE_STRING};
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

    let mut size = 0;
    unsafe {
        NtQueryInformationProcess(
            handle,
            ProcessCommandLineInformation,
            std::ptr::null_mut(),
            0,
            &mut size,
        )
    };
    if (size as usize) < std::mem::size_of::<UNICODE_STRING>() {
        return None;
    }
    // 结果是 UNICODE_STRING 后面跟着它的文字；用 u64 保证对齐。
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        )
    };
    if status < 0 {
        return None;
    }
    let text = unsafe { &*buffer.as_ptr().cast::<UNICODE_STRING>() };
    if text.Buffer.is_null() || text.Length == 0 {
        return None;
    }
    let mut command_line =
        unsafe { std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2) }.to_vec();
    command_line.push(0);

    let mut count = 0;
    let args = unsafe { CommandLineToArgvW(command_line.as_ptr(), &mut count) };
    if args.is_null() {
        return None;
    }
    let parsed = (0..count as usize)
        .map(|index| unsafe {
            let arg = *args.add(index);
            let len = (0..).take_while(|&offset| *arg.add(offset) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(arg, len))
        })
        .collect();
    unsafe { LocalFree(args.cast()) };
    Some(parsed)
}

struct ProcessMatcher {
    executables: Vec<Vec<u16>>,
    install_roots: Vec<Vec<u16>>,
    extra_process_names: &'static [&'static str],
    buffer: Vec<u16>,
}

fn push_unique_wide_path(list: &mut Vec<Vec<u16>>, path: &Path, trailing_sep: bool) {
    let mut push = |candidate: &Path| {
        let mut wide = wide_normalized(candidate);
        if trailing_sep && !wide.is_empty() && !wide.ends_with(&[b'\\' as u16]) {
            wide.push(b'\\' as u16);
        }
        if !wide.is_empty() && !list.iter().any(|existing| ordinal_eq(existing, &wide)) {
            list.push(wide);
        }
    };
    push(path);
    if let Ok(canonical) = std::fs::canonicalize(path) {
        push(&canonical);
    }
}

impl ProcessMatcher {
    fn new(target: &Target, app: &AppType) -> Option<Self> {
        let is_expected_app = match (&target.app_id, app) {
            (Some(id), AppType::Codex) => {
                desktop_package_name(id).is_some_and(|name| CODEX_PACKAGES.contains(&name))
            }
            (Some(id), AppType::ClaudeDesktop) => {
                desktop_package_name(id).is_some_and(|name| CLAUDE_PACKAGES.contains(&name))
            }
            (Some(_), _) => false,
            (None, _) => true,
        };
        if !is_expected_app {
            return None;
        }
        let mut executables = Vec::new();
        push_unique_wide_path(&mut executables, &target.executable, false);
        if executables.is_empty() {
            return None;
        }
        let mut install_roots = Vec::new();
        if let Some(root) = target.install_root.as_deref() {
            push_unique_wide_path(&mut install_roots, root, true);
        }
        Some(Self {
            executables,
            install_roots,
            extra_process_names: target.extra_process_names,
            buffer: vec![0; 512],
        })
    }

    /// 是不是目标桌面版的进程。别的用户登录在另一个会话里开着的同一个应用不算：
    /// 重新打开时只会开在这个会话里。
    fn process_matches(&mut self, handle: HANDLE) -> bool {
        self.image_matches(handle)
            && own_session().is_some_and(|own| process_session(handle) == Some(own))
            && !process_args(handle).is_some_and(|args| args_run_node_script(&args))
    }

    fn image_matches(&mut self, handle: HANDLE) -> bool {
        use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
        use windows_sys::Win32::System::Threading::{
            QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        };

        loop {
            let mut len = self.buffer.len() as u32;
            let ok = unsafe {
                QueryFullProcessImageNameW(
                    handle,
                    PROCESS_NAME_WIN32,
                    self.buffer.as_mut_ptr(),
                    &mut len,
                )
            };
            if ok != 0 {
                return self.image_slice_matches(&self.buffer[..len as usize]);
            }
            let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            if err == ERROR_INSUFFICIENT_BUFFER && self.buffer.len() < 32_768 {
                self.buffer.resize(self.buffer.len() * 2, 0);
                continue;
            }
            return false;
        }
    }

    fn image_slice_matches(&self, image: &[u16]) -> bool {
        if self
            .executables
            .iter()
            .any(|expected| ordinal_eq(image, expected))
        {
            return true;
        }
        for root in &self.install_roots {
            if image.len() > root.len() && ordinal_eq(&image[..root.len()], root) {
                let tail = String::from_utf16_lossy(&image[root.len()..]);
                if let Some(file_name) = Path::new(&tail).file_name().and_then(|n| n.to_str()) {
                    if self
                        .extra_process_names
                        .iter()
                        .any(|expected| file_name.eq_ignore_ascii_case(expected))
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn terminate_matching_process(&mut self, pid: u32) {
        use windows_sys::Win32::System::Threading::{
            TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        };

        let Some(handle) =
            OwnedHandle::open(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, pid)
        else {
            return;
        };
        // 在要用来结束它的这个句柄上再核对一次，防止进程号已经换成别的程序。
        if self.process_matches(handle.0) {
            unsafe { TerminateProcess(handle.0, 1) };
        }
    }
}

impl ProcessTracker for ProcessMatcher {
    type Pid = u32;

    fn matching_pids(&mut self) -> Result<Vec<u32>, String> {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };

        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(format!(
                "Failed to enumerate processes: {}",
                std::io::Error::last_os_error()
            ));
        }
        let _guard = OwnedHandle(snapshot);
        let current_pid = std::process::id();
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        let mut pids = Vec::new();
        if unsafe { Process32FirstW(snapshot, &mut entry) } == 0 {
            return Ok(pids);
        }
        loop {
            let pid = entry.th32ProcessID;
            if pid != 0 && pid != current_pid && self.matches_pid(pid) {
                pids.push(pid);
            }
            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                break;
            }
        }
        Ok(pids)
    }

    fn matches_pid(&mut self, pid: u32) -> bool {
        use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
        let Some(handle) = OwnedHandle::open(PROCESS_QUERY_LIMITED_INFORMATION, pid) else {
            return false;
        };
        self.process_matches(handle.0)
    }
}

/// 统一成 `C:\...` 写法：`canonicalize` 给的 `\\?\C:\...` 去掉前缀，`/` 换成 `\`。
fn wide_normalized(path: &Path) -> Vec<u16> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .map(|unit| {
            if unit == b'/' as u16 {
                b'\\' as u16
            } else {
                unit
            }
        })
        .collect();
    let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
    match wide.strip_prefix(verbatim.as_slice()) {
        Some(rest) if rest.get(1) == Some(&(b':' as u16)) => rest.to_vec(),
        _ => wide,
    }
}

fn ordinal_eq(left: &[u16], right: &[u16]) -> bool {
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
    if left.len() != right.len() {
        return false;
    }
    unsafe {
        CompareStringOrdinal(
            left.as_ptr(),
            left.len() as i32,
            right.as_ptr(),
            right.len() as i32,
            1,
        ) == CSTR_EQUAL
    }
}

fn request_windows_close(process_ids: &[u32], matcher: &mut ProcessMatcher) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };

    struct CloseRequest<'a> {
        process_ids: &'a [u32],
        matcher: &'a mut ProcessMatcher,
    }

    fn owner(window: HWND) -> u32 {
        let mut process_id = 0;
        unsafe { GetWindowThreadProcessId(window, &mut process_id) };
        process_id
    }

    unsafe extern "system" fn close_window(window: HWND, parameter: LPARAM) -> i32 {
        let request = unsafe { &mut *(parameter as *mut CloseRequest<'_>) };
        let pid = owner(window);
        if request.process_ids.contains(&pid)
            && request.matcher.matches_pid(pid)
            && owner(window) == pid
        {
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        }
        1
    }
    let mut request = CloseRequest {
        process_ids,
        matcher,
    };
    unsafe { EnumWindows(Some(close_window), &mut request as *mut _ as LPARAM) };
}

fn explorer_executable() -> PathBuf {
    let system_root = std::env::var_os("SystemRoot")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let executable = system_root.join("explorer.exe");
    if executable.is_file() {
        executable
    } else {
        PathBuf::from("explorer.exe")
    }
}

fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const CODEX_FULL_NAME: &str = "OpenAI.Codex_26.1209.2770.0_x64__2p2nqsd0c76g0";

    fn write_file(root: &Path, relative: &str, contents: &str) -> PathBuf {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path
    }

    fn package(root: &Path, full_name: &str, image: &str) -> (String, PathBuf) {
        let directory = root.join(full_name);
        write_file(&directory, image, "");
        let mut parts = full_name.split('_');
        let name = parts.next().unwrap();
        let version = parts.next().unwrap();
        let manifest = format!(
            r#"<Package><Identity Name="{name}" Version="{version}" />
            <Applications><Application Id="App" Executable="{image}" /></Applications></Package>"#
        );
        write_file(&directory, "AppxManifest.xml", &manifest);
        (full_name.to_owned(), directory)
    }

    #[test]
    fn package_filter_requires_exact_desktop_names() {
        for name in [
            "OpenAI.Codex",
            "OpenAI.CodexBeta",
            "Claude",
            "Anthropic.Claude",
        ] {
            let full_name = format!("{}_1.2.3.4_x64__pub", name.to_ascii_lowercase());
            assert_eq!(desktop_package_name(&full_name), Some(name));
        }
        for name in [
            "OpenAI.ChatGPT",
            "OpenAI.CodexCLI",
            "OpenAI.CodexBeta2",
            "Other.Codex",
            "ClaudeCode",
        ] {
            assert_eq!(desktop_package_name(&format!("{name}_99.0_x64__pub")), None);
        }
        assert_eq!(desktop_package_name("OpenAI.Codex_"), None);
        assert!(AppxPackage::parse("OpenAI.Codex_1.0_neutral_en-us_pub", PathBuf::new()).is_none());
        assert!(AppxPackage::parse("OpenAI.Codex_bad_x64__pub", PathBuf::new()).is_none());
    }

    #[test]
    fn compares_package_versions_numerically_with_zero_padding_on_both_sides() {
        assert!(package_version("1.10.0") > package_version("1.9.9"));
        assert_eq!(package_version("1.0"), package_version("1.0.0"));
        assert!(package_version("1.0") < package_version("1.0.1"));
        assert!(package_version("1.0.1") > package_version("1.0"));
        assert_eq!(package_version("1.0.0.0.1"), None);
    }

    #[test]
    fn shared_package_index_prefers_newest_usable_stable_before_beta() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let beta = package(root, "OpenAI.CodexBeta_99.0_x64__pub", "app/Codex.exe");
        let older = package(root, "OpenAI.Codex_1.9_x64__pub", "Codex.exe");
        let newer = package(root, "OpenAI.Codex_1.10.0.0_x64__pub", "app/Codex.exe");
        let packages = sorted_packages(vec![beta, older, newer.clone()]);
        assert_eq!(packages[0].version, [1, 10, 0, 0]);
        let target = packages[0].target().unwrap();
        assert_eq!(target.executable, newer.1.join("app/Codex.exe"));
        assert_eq!(target.app_id.as_deref(), Some("OpenAI.Codex_pub!App"));
    }

    #[test]
    fn codex_package_allows_bundled_chatgpt_entry_only_for_app_id_inside_codex_package() {
        let root = tempfile::tempdir().unwrap();
        let (_, dir) = package(root.path(), CODEX_FULL_NAME, "app/ChatGPT.exe");
        let parsed = AppxPackage::parse(CODEX_FULL_NAME, dir).unwrap();
        let target = parsed.target().unwrap();
        assert_eq!(
            target.app_id.as_deref(),
            Some("OpenAI.Codex_2p2nqsd0c76g0!App")
        );
        assert!(!is_desktop_entry(
            "OpenAI.Codex",
            "Other",
            Path::new("app/ChatGPT.exe")
        ));
        assert!(!is_desktop_entry(
            "OpenAI.Codex",
            "App",
            Path::new("app/resources/bin/Codex.exe")
        ));
    }

    #[test]
    fn xml_parser_ignores_comments_and_respects_attribute_boundaries() {
        let tag = r#"Application DataId="wrong" Id='App' Executable="app/Codex.exe""#;
        assert_eq!(xml_attr(tag, "Id"), Some("App"));
        assert_eq!(xml_attr(tag, "Executable"), Some("app/Codex.exe"));

        let manifest = r#"
            <Package>
              <!-- <Identity Name="Fake" Version="99.0.0.0" /> -->
              <Identity Name="OpenAI.Codex" Version="1.0.0.0" />
            </Package>
        "#;
        let identity = xml_tags(manifest, "Identity").next().unwrap();
        assert_eq!(xml_attr(identity, "Name"), Some("OpenAI.Codex"));
    }

    #[test]
    fn rejects_a_standalone_codex_cli_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let local = tmp.path().join("local");
        let gui = write_file(&local, "Programs/OpenAI/Codex/Codex.exe", "");
        assert!(find_codex_executable_in_roots(&local, &[]).is_none());

        write_file(&local, "Programs/OpenAI/Codex/resources/app.asar", "");
        assert_eq!(find_codex_executable_in_roots(&local, &[]), Some(gui));
    }

    #[test]
    fn reads_the_command_line_and_session_of_a_live_process() {
        use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
        let handle =
            OwnedHandle::open(PROCESS_QUERY_LIMITED_INFORMATION, std::process::id()).unwrap();
        let expected: Vec<String> = std::env::args().collect();
        assert_eq!(process_args(handle.0), Some(expected));
        assert!(process_session(handle.0).is_some());
        assert_eq!(process_session(handle.0), own_session());
    }

    #[test]
    fn verbatim_drive_paths_equal_plain_ones() {
        let plain = wide_normalized(Path::new(r"C:\Apps\Codex.exe"));
        assert_eq!(wide_normalized(Path::new(r"\\?\C:\Apps\Codex.exe")), plain);
        assert_eq!(wide_normalized(Path::new("C:/Apps/Codex.exe")), plain);
        // 网络路径的 `\\?\UNC\` 去掉前缀就不是同一个路径了，保持原样
        let unc = r"\\?\UNC\server\share\Codex.exe";
        assert_eq!(
            wide_normalized(Path::new(unc)),
            unc.encode_utf16().collect::<Vec<_>>()
        );
    }

    #[test]
    fn claude_squirrel_matcher_covers_stub_and_versioned_process() {
        let tmp = tempfile::tempdir().unwrap();
        let stub = write_file(tmp.path(), "AnthropicClaude/claude.exe", "");
        let versioned = write_file(tmp.path(), "AnthropicClaude/app-0.12.0/Claude.exe", "");
        let unrelated = write_file(tmp.path(), "OtherApp/Claude.exe", "");

        let target = claude_target(stub.clone());
        assert_eq!(
            target.install_root,
            Some(tmp.path().join("AnthropicClaude"))
        );

        let matcher = ProcessMatcher::new(&target, &AppType::ClaudeDesktop).unwrap();
        assert!(matcher.image_slice_matches(&wide_normalized(&stub)));
        assert!(matcher.image_slice_matches(&wide_normalized(&versioned)));
        assert!(!matcher.image_slice_matches(&wide_normalized(&unrelated)));
    }

    /// 用例自己起的假进程：把 `cmd.exe` 复制成目标程序名，`/k` 加上不关的 stdin 让它一直等着。
    struct FakeProcess(std::process::Child);

    impl FakeProcess {
        fn start(executable: &Path, extra: &[&str]) -> Self {
            if !executable.is_file() {
                fs::create_dir_all(executable.parent().unwrap()).unwrap();
                let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
                fs::copy(system.join("System32").join("cmd.exe"), executable).unwrap();
            }
            let mut command = Command::new(executable);
            command
                .args(["/d", "/k"])
                .args(extra)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            hide_console(&mut command);
            Self(command.spawn().unwrap())
        }

        fn is_running(&mut self) -> bool {
            self.0.try_wait().unwrap().is_none()
        }
    }

    impl Drop for FakeProcess {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// 目标路径全在临时目录里，不会匹配到这台机器上真实的桌面版。
    #[test]
    #[serial_test::serial]
    fn stop_ends_only_the_target_app_and_leaves_scripts_and_other_programs_running() {
        let _home = crate::test_support::TestHome::new();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("AnthropicClaude");
        let stub = root.join("claude.exe");
        let mut desktop = FakeProcess::start(&stub, &[]);
        let mut versioned = FakeProcess::start(&root.join("app-1.0.0").join("Claude.exe"), &[]);
        // 同一个主程序以 Node 方式跑脚本、装在别处的同名程序、安装目录里的命令行工具
        let mut script = FakeProcess::start(&stub, &["rem", r"C:\work\server.js"]);
        let mut same_name = FakeProcess::start(&tmp.path().join("Other").join("Claude.exe"), &[]);
        let mut cli = FakeProcess::start(&root.join("resources").join("codex.exe"), &[]);

        let target = claude_target(stub);
        let app = AppType::ClaudeDesktop;
        assert!(is_running(&target, &app).unwrap());
        stop(&target, &app, "Claude Desktop").unwrap();

        assert!(!desktop.is_running());
        assert!(!versioned.is_running());
        assert!(!is_running(&target, &app).unwrap());
        assert!(script.is_running());
        assert!(same_name.is_running());
        assert!(cli.is_running());
    }

    #[test]
    fn stop_and_launch_refuse_an_executable_that_was_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let target = Target::application(tmp.path().join("Claude.exe"));
        assert!(!is_current(&target, &AppType::ClaudeDesktop));
        assert!(stop(&target, &AppType::ClaudeDesktop, "Claude Desktop").is_err());
        assert!(launch(&target, "Claude Desktop").is_err());
    }
}
