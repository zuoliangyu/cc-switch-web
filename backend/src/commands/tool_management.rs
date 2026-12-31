//! Web 工具安装/升级：来自冻结目标的探测与执行逻辑，独立于桌面窗口命令。
fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}
#[cfg(any(target_os = "windows", test))]
#[path = "tool_agy_update.rs"]
mod tool_agy_update;
#[cfg(any(target_os = "windows", test))]
#[path = "tool_curl_home.rs"]
mod tool_curl_home;
#[path = "tool_discovery.rs"]
pub(super) mod tool_discovery;
#[path = "tool_lifecycle_command.rs"]
mod tool_lifecycle_command;
#[path = "tool_lifecycle_progress.rs"]
mod tool_lifecycle_progress;
#[path = "tool_node_requirement.rs"]
mod tool_node_requirement;
#[cfg(any(target_os = "windows", test))]
#[path = "tool_scoop.rs"]
mod tool_scoop;
#[path = "tool_uninstall.rs"]
mod tool_uninstall;
#[path = "tool_version.rs"]
pub(super) mod tool_version;
#[cfg(any(target_os = "windows", test))]
#[path = "tool_windows_path.rs"]
mod tool_windows_path;
use tool_discovery::*;
use tool_lifecycle_command::*;
#[cfg(target_os = "windows")]
use tool_scoop::{process_elevated, scoop_global_update_denied, scoop_update_command};
use tool_version::*;
#[cfg(target_os = "windows")]
pub(super) use tool_windows_path::effective_path_string;
#[cfg(target_os = "windows")]
pub(super) use tool_windows_path::merge_path_segments_win;
#[cfg(any(target_os = "windows", test))]
pub(super) use tool_windows_path::windows_shell_compatible_path;
#[cfg(target_os = "windows")]
use tool_windows_path::{is_redirection_trust_enforced, WindowsRegistryEnv};

use indexmap::IndexSet;
use regex::Regex;
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::LazyLock;
use tool_lifecycle_progress::ToolLifecycleProgress;
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 插件 CLI 等调用方把 agy 配置根目录交给 [`run_detected_tool_command_with_timeout`]
/// 的环境变量名；启动 agy 时转成 `--gemini_dir=<目录>`（上游 #10319）。
pub(crate) const AGY_CONFIG_DIR_ENV: &str = "CC_SWITCH_AGY_CONFIG_DIR";

fn configured_tool_args(args: &[&str], agy_config_dir: Option<&str>) -> Vec<String> {
    agy_config_dir
        .map(|dir| format!("--gemini_dir={dir}"))
        .into_iter()
        .chain(args.iter().map(|arg| (*arg).to_string()))
        .collect()
}

/// `%SystemRoot%\System32` 下的系统程序。子进程的 PATH 被换成补全后的工具 PATH
/// （含 npm 全局目录等用户可写目录）时，裸名 `cmd` / `taskkill` 会先在这些目录里找，
/// 所以系统程序一律按绝对路径启动。
#[cfg(target_os = "windows")]
pub(crate) fn windows_system_executable(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("SystemRoot").unwrap_or_else(|| std::ffi::OsString::from(r"C:/Windows")),
    )
    .join("System32")
    .join(name)
}

#[derive(serde::Serialize)]
pub struct ToolVersion {
    name: String,
    version: Option<String>,
    latest_version: Option<String>, // 新增字段：最新版本
    error: Option<String>,
    /// 已定位到可执行文件、但 `--version` 报错退出（装了却跑不起来，如 Node 版本不达标）。
    /// 供前端区分"未安装"与"已安装·无法运行"，无需匹配 error 文案反推语义。
    installed_but_broken: bool,
    /// Codex 桌面版（仅 macOS、签名核对通过时才有）。
    #[serde(skip_serializing_if = "Option::is_none")]
    desktop_installation: Option<crate::codex_config::CodexDesktopInstallation>,
    /// 这个工具由桌面版带着，升级归桌面版自己管。
    desktop_managed: bool,
    /// 工具运行环境: "windows", "wsl", "macos", "linux", "unknown"
    env_type: String,
    /// 当 env_type 为 "wsl" 时，返回该工具绑定的 WSL distro（用于按 distro 探测 shells）
    wsl_distro: Option<String>,
    /// 有新版本、但新版本要求的 Node 比这处安装用的新：前端不给升级按钮，提示先升级 Node。
    update_blocked_by_node: Option<tool_node_requirement::NodeRequirementGap>,
    /// 只能由用户手动升级（如 OpenCode 跨大版本），前端不给一键升级。
    manual_update_only: bool,
}

/// 「应用」页管理的一个 CLI 工具。新增工具只在 `TOOLS` 里加一项。
struct ToolSpec {
    id: &'static str,
    display_name: &'static str,
    /// npm 上的包名：版本检查、Node 要求检查、锚定升级与卸载都读它。
    /// hermes 走自己的 CLI/installer，agy 不在 npm。
    npm_package: Option<&'static str>,
    /// `npm i -g` 能否装上它。omp 的入口是 bun 脚本，npm 装上也跑不起来。
    npm_installable: bool,
    /// `npm i -g` 时须追加的参数（前导空格已含），静态安装命令和锚定到某处 npm 的
    /// 升级命令共用。
    ///
    /// Claude Code / OpenCode 的 postinstall 把平台 optional dependency 中的原生程序放到
    /// bin/claude.exe / bin/opencode.exe。npm 12 拦截该脚本时会留下文本占位文件，
    /// Windows 执行后报“与 Windows 版本不兼容”。
    /// Grok Build 的 bin/grok 是 node launcher，postinstall 才把 optional dependency 里的
    /// 平台二进制解到 `~/.grok/bin/grok-<version>` 并 relink `grok`；被拦后 launcher 只要见到
    /// `~/.grok/bin/grok` 就直接运行它、不比对版本，于是 npm 升级 exit 0 却仍跑旧版。
    /// MiniMax Code 依赖 better-sqlite3 的安装脚本：npm 12 默认拦截依赖的 install 脚本，
    /// 只放行 `--allow-scripts` 列出的包（按注册表包名匹配），被拦后 SQLite 不可用；
    /// `--ignore-scripts=false` / `--include=optional` 抵消用户 npmrc 里的相反设置。
    /// npm 10/11 上这串参数无副作用（实测 exit 0、脚本照常执行）。整段 `--allow-scripts=…`
    /// 加双引号：逗号在 PowerShell 里会被当成数组分隔符，bash/cmd 都会剥掉这层引号。
    npm_install_args: &'static str,
    /// 工具自带的升级子命令。
    ///
    /// `omp update` 自己识别 brew / mise / nix / bun / npm / 预编译二进制并照原渠道升级，
    /// 非 TTY 下不询问，失败退出码非 0；Nix 安装它只打印提示就 exit 0，见
    /// `anchored_command_from_paths` 的 Nix 门控。
    /// MiniMax Code 虽有 `mcode update`，却刻意不填：它在 stdin/stdout 非 TTY 时只打印
    /// "No interactive confirmation is available" 就 exit 0、并不安装。静默 lifecycle 的
    /// `cmd.output()` 正是非 TTY，填上会让 `mcode update || <fallback>` 的兜底永不触发。
    official_update_args: Option<&'static str>,
    /// 该工具在 npm 上的预发布通道 tag(靠前者优先)。仅当本地版本已**严格领先**
    /// `latest` 时才会被补查 —— 让主动在抢先通道的用户(如走 Claude Code 的 `next`)
    /// 看到与所在通道对齐的"最新版本",同时绝不把稳定通道用户暴露给预发布版。
    /// 空切片表示该工具只看 `latest`、不补查。
    ///
    /// 为何不通用覆盖所有工具:各家预发布 tag 命名互不统一(codex=alpha/beta/native、
    /// gemini=nightly/preview、openclaw=alpha/beta),且 codex 的 beta/native 是
    /// `0.1.x` 时间戳式版本、gemini 有误发的 `false` tag —— 这些脏值虽会被
    /// `pick_latest_version` 的版本比较挡掉,但维护成本与误报风险不值当,故暂只为
    /// Claude Code 启用。
    npm_prerelease_tags: &'static [&'static str],
}

impl ToolSpec {
    const fn npm(id: &'static str, display_name: &'static str, package: &'static str) -> Self {
        Self {
            npm_package: Some(package),
            ..Self::not_on_npm(id, display_name)
        }
    }

    const fn not_on_npm(id: &'static str, display_name: &'static str) -> Self {
        Self {
            id,
            display_name,
            npm_package: None,
            npm_installable: true,
            npm_install_args: "",
            official_update_args: None,
            npm_prerelease_tags: &[],
        }
    }

    const fn npm_install_args(mut self, args: &'static str) -> Self {
        self.npm_install_args = args;
        self
    }

    const fn not_npm_installable(mut self) -> Self {
        self.npm_installable = false;
        self
    }

    const fn official_update(mut self, args: &'static str) -> Self {
        self.official_update_args = Some(args);
        self
    }

    const fn npm_prerelease(mut self, tags: &'static [&'static str]) -> Self {
        self.npm_prerelease_tags = tags;
        self
    }

    fn npm_install_command(&self) -> Option<String> {
        let package = self.npm_package.filter(|_| self.npm_installable)?;
        Some(format!(
            "npm i -g {package}@latest{}",
            self.npm_install_args
        ))
    }
}

/// 不认识的工具名：没有 npm 包、没有自升级命令。
static UNKNOWN_TOOL: ToolSpec = ToolSpec::not_on_npm("", "Unknown");

const OPENCODE_V2_NPM_PACKAGE: &str = "@opencode/cli";
const KIMI_V2_NPM_PACKAGE: &str = "@moonshot-ai/kimi";

/// 顺序即「应用」页与批量安装 / 升级的顺序。
static TOOLS: [ToolSpec; 18] = [
    ToolSpec::npm("claude", "Claude Code", "@anthropic-ai/claude-code")
        .npm_install_args(
            " --ignore-scripts=false --include=optional --allow-scripts=@anthropic-ai/claude-code",
        )
        .official_update("update")
        .npm_prerelease(&["next"]),
    ToolSpec::npm("codex", "Codex", "@openai/codex").official_update("update"),
    ToolSpec::npm("gemini", "Gemini CLI", "@google/gemini-cli"),
    ToolSpec::npm("grok", "Grok Build", "@xai-official/grok")
        .npm_install_args(
            " --ignore-scripts=false --include=optional --allow-scripts=@xai-official/grok",
        )
        .official_update("update"),
    ToolSpec::npm("opencode", "OpenCode", "opencode-ai")
        .npm_install_args(" --ignore-scripts=false --include=optional --allow-scripts=opencode-ai")
        .official_update("upgrade"),
    ToolSpec::npm("openclaw", "OpenClaw", "openclaw").official_update("update --yes"),
    ToolSpec::not_on_npm("hermes", "Hermes").official_update("update"),
    ToolSpec::npm("pi", "Pi", "@earendil-works/pi-coding-agent").official_update("update"),
    ToolSpec::npm("mcode", "MiniMax Code", "@minimax-ai/code").npm_install_args(
        " --ignore-scripts=false --include=optional \"--allow-scripts=@minimax-ai/code,better-sqlite3\"",
    ),
    ToolSpec::npm("kimi", "Kimi Code", "@moonshot-ai/kimi-code").official_update("upgrade --yes"),
    // dsh 有四个依赖要在安装脚本里准备原生模块，npm 12 起默认拦截安装脚本；npm 10 / 11
    // 上这个参数没有副作用。`appInstallers.json` 里的 npm 渠道要同步改。
    ToolSpec::npm("dsh", "DeepSeek Harness", "@deepseek-ai/dsh").npm_install_args(
        " --engine-strict --allow-scripts=@deepseek-ai/dsh-subprocess-local,koffi,node-pty,protobufjs",
    ),
    ToolSpec::not_on_npm("agy", "Antigravity CLI").official_update("update"),
    ToolSpec::npm("omp", "Oh My Pi", "@oh-my-pi/pi-coding-agent")
        .not_npm_installable()
        .official_update("update"),
    ToolSpec::npm("copilot", "GitHub Copilot CLI", "@github/copilot")
        .npm_prerelease(&["prerelease"]),
    // `codebuddy update` 无交互确认：按自身安装方式升级（npm 会用 `--prefix` 钉在正在运行的
    // 那份上，pnpm/bun 各用自己的命令，原生版走官方 installer），装完核对版本；失败或认不出
    // 安装方式（会提示手动 `npm install -g`）时 exit 1，由 `|| <npm fallback>` 兜底。
    // 依赖没有 install 脚本，npm 12 不需要 `--allow-scripts`。
    ToolSpec::npm("codebuddy", "WorkBuddy Code", "@tencent-ai/codebuddy-code")
        .official_update("update"),
    // Qoder CLI 国际版 / 国内版是两个不同的 CLI（`qodercli` / `qoderclicn`），同一个应用按
    // `qoderEdition` 只管其中一个。新装走官方原生 installer；旧的 npm 安装照常锚定升级。
    ToolSpec::npm("qoder", "Qoder CLI", "@qoder-ai/qodercli").official_update("update"),
    ToolSpec::npm("qodercn", "Qoder CLI CN", "@qodercn-ai/qoderclicn").official_update("update"),
    // 不在 npm 上；`step` 也可能是 Smallstep CLI，只对核实过的那处用 `step update`。
    ToolSpec::not_on_npm("step", "Step Code").official_update("update"),
];

/// 工具 ID 对应的可执行文件名。Qoder 的 `qoder` / `qodercn` 是和 IDE 共用的分发器，
/// 探测版本、定位、升级都看 CLI 本体，免得把只装了 IDE 当成装了 CLI。
pub(super) fn tool_executable(tool: &str) -> &str {
    match tool {
        "qoder" => "qodercli",
        "qodercn" => "qoderclicn",
        _ => tool,
    }
}

fn known_tool(id: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|tool| tool.id == id)
}

fn tool_spec(id: &str) -> &'static ToolSpec {
    known_tool(id).unwrap_or(&UNKNOWN_TOOL)
}

/// 一处安装归属的 npm 包，以及 `npm i -g` 它时要追加的参数（前导空格已含）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NpmPackage {
    pub(super) name: &'static str,
    pub(super) install_args: &'static str,
}

/// OpenCode 2 是与 1.x 并行发布的另一条线：npm 包 `@opencode/cli`、安装脚本
/// `opencode.ai/v2/install`、brew `anomalyco/tap/opencode-v2`，从 1.x 升上去要用户自己跑
/// `opencode upgrade --major`（首次启动会迁移共用的 opencode.db）。`TOOLS` 里登记的仍是 1.x
/// 的 `opencode-ai`，安装按钮也只装 1.x；应用页只跟着本地已装的那条线查版本、升级、卸载，
/// 从不替用户换线。两个包都提供 `opencode` 命令，pnpm 给 2.x 装 `opencode-ai` 会静默顶掉
/// 2.x 的入口（npm 则 EEXIST 失败），所以拼包管理器命令前必须先认对是哪条线。
pub(super) const OPENCODE_V2_NPM: NpmPackage = NpmPackage {
    name: "@opencode/cli",
    install_args: " --ignore-scripts=false --include=optional --allow-scripts=@opencode/cli",
};

/// 版本号是否属于 OpenCode 2 及以后（1.x 之外的线）。认不出的版本按 1.x 处理。
pub(super) fn is_opencode_v2_version(version: &str) -> bool {
    parse_semver(version).is_some_and(|([major, ..], _)| major >= 2)
}

/// 真身路径（或 Windows npm `.cmd` shim 的内容）是否落在 `@opencode/cli` 包里。
/// npm / pnpm / bun 的全局安装都形如 `.../node_modules/@opencode/cli/bin/opencode.exe`。
pub(super) fn mentions_opencode_v2_package(text: &str) -> bool {
    text.replace('\\', "/")
        .to_ascii_lowercase()
        .contains("node_modules/@opencode/cli/")
}

/// 看版本号挑 npm 包：版本探测、Node 要求检查用（此时只有 `--version` 的结果）。
pub(super) fn npm_package_for_version(tool: &str, version: Option<&str>) -> Option<NpmPackage> {
    if tool == "opencode" && version.is_some_and(is_opencode_v2_version) {
        return Some(OPENCODE_V2_NPM);
    }
    let spec = tool_spec(tool);
    spec.npm_package.map(|name| NpmPackage {
        name,
        install_args: spec.npm_install_args,
    })
}

/// 看安装位置挑 npm 包：锚定升级、卸载用。POSIX 只看真身路径（纯函数）；Windows 的
/// npm / pnpm 入口是 `.cmd` shim、不是软链，真身就是它自己，要读 shim 内容才知道指向哪个包。
/// Volta 的入口是它自己的 shim 程序，两边都看不出，按 1.x 处理。
pub(super) fn npm_package_for_install(
    tool: &str,
    bin_path: &str,
    real: &str,
) -> Option<NpmPackage> {
    if tool == "opencode"
        && (mentions_opencode_v2_package(real) || windows_shim_mentions_opencode_v2(bin_path))
    {
        return Some(OPENCODE_V2_NPM);
    }
    npm_package_for_version(tool, None)
}

#[cfg(target_os = "windows")]
fn windows_shim_mentions_opencode_v2(bin_path: &str) -> bool {
    bin_path.to_ascii_lowercase().ends_with(".cmd")
        && std::fs::read_to_string(bin_path).is_ok_and(|shim| mentions_opencode_v2_package(&shim))
}

#[cfg(not(target_os = "windows"))]
fn windows_shim_mentions_opencode_v2(_bin_path: &str) -> bool {
    false
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslShellPreferenceInput {
    #[serde(default)]
    pub wsl_shell: Option<String>,
    #[serde(default)]
    pub wsl_shell_flag: Option<String>,
}

// Keep platform-specific env detection in one place to avoid repeating cfg blocks.
#[cfg(target_os = "windows")]
fn tool_env_type_and_wsl_distro(tool: &str) -> (String, Option<String>) {
    if let Some(distro) = wsl_distro_for_tool(tool) {
        ("wsl".to_string(), Some(distro))
    } else {
        ("windows".to_string(), None)
    }
}

#[cfg(target_os = "macos")]
fn tool_env_type_and_wsl_distro(_tool: &str) -> (String, Option<String>) {
    ("macos".to_string(), None)
}

#[cfg(target_os = "linux")]
fn tool_env_type_and_wsl_distro(_tool: &str) -> (String, Option<String>) {
    ("linux".to_string(), None)
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn tool_env_type_and_wsl_distro(_tool: &str) -> (String, Option<String>) {
    ("unknown".to_string(), None)
}

pub async fn get_tool_versions(
    tools: Option<Vec<String>>,
    wsl_shell_by_tool: Option<HashMap<String, WslShellPreferenceInput>>,
) -> Result<Vec<ToolVersion>, String> {
    let requested: Vec<&str> = match tools.as_deref() {
        Some(tools) => normalize_requested_tools(tools),
        None => TOOLS.iter().map(|tool| tool.id).collect(),
    };
    // 各工具互不依赖，并发探测：总耗时取最慢的那个，而不是逐个累加（启动后台检查一次
    // 传入全部工具）。join_all 保持输入顺序。
    let results = futures::future::join_all(requested.into_iter().map(|tool| {
        let pref = wsl_shell_by_tool.as_ref().and_then(|m| m.get(tool));
        let tool_wsl_shell = pref.and_then(|p| p.wsl_shell.as_deref());
        let tool_wsl_shell_flag = pref.and_then(|p| p.wsl_shell_flag.as_deref());
        get_single_tool_version_impl(tool, tool_wsl_shell, tool_wsl_shell_flag)
    }))
    .await;

    Ok(results)
}

// 不同工具仍可能共用 pnpm/npm 的全局目录。先保守地串行化所有安装写入，
// 并在排队前锁定工具，防止页面重挂或另一 IPC 调用重复提交同一工具。
struct ToolLifecycleCoordinator {
    tools: HashMap<&'static str, Arc<tokio::sync::Mutex<()>>>,
    execution: Arc<tokio::sync::Mutex<()>>,
}

impl Default for ToolLifecycleCoordinator {
    fn default() -> Self {
        Self {
            tools: TOOLS
                .iter()
                .map(|tool| tool.id)
                // Claude 桌面版不是命令行工具，但也能从「应用」页安装，同样要防重复提交。
                .chain(["claude-desktop"])
                .map(|id| (id, Arc::new(tokio::sync::Mutex::new(()))))
                .collect(),
            execution: Arc::new(tokio::sync::Mutex::new(())),
        }
    }
}

impl ToolLifecycleCoordinator {
    #[cfg(test)]
    async fn run<F>(&self, tools: Vec<&'static str>, operation: F) -> Result<(), String>
    where
        F: FnOnce(&[&str]) -> Result<(), String> + Send + 'static,
    {
        self.run_with_queue_notice(tools, || {}, operation).await
    }

    /// 按工具加锁后串行执行 `operation`；要等前一个工具的写入结束时先调用
    /// `on_queued`，让界面显示「排队中」而不是一直转圈。
    async fn run_with_queue_notice<Q, F>(
        &self,
        tools: Vec<&'static str>,
        on_queued: Q,
        operation: F,
    ) -> Result<(), String>
    where
        Q: FnOnce(),
        F: FnOnce(&[&str]) -> Result<(), String> + Send + 'static,
    {
        let tool_guards = tools
            .iter()
            .map(|tool| {
                self.tools
                    .get(tool)
                    .ok_or_else(|| format!("Unsupported tool action target: {tool}"))?
                    .clone()
                    .try_lock_owned()
                    // 稳定错误码供前端区分后台任务仍在进行与真正的执行失败。
                    .map_err(|_| "TOOL_ACTION_IN_PROGRESS".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let execution_guard = match self.execution.clone().try_lock_owned() {
            Ok(guard) => guard,
            Err(_) => {
                on_queued();
                self.execution.clone().lock_owned().await
            }
        };

        // 必须把锁移进 blocking 任务：即使等待它的 IPC future 被取消，
        // 子进程仍会继续运行，直到它真正退出前都不能允许下一次写入。
        // 局部变量按声明的逆序释放：工具锁要先于执行锁放开，否则排队的下一个写入
        // 拿到执行锁、跑完之后，紧接着对这个工具的请求还会撞上没放开的工具锁。
        tokio::task::spawn_blocking(move || {
            let _execution_guard = execution_guard;
            let _tool_guards = tool_guards;
            operation(&tools)
        })
        .await
        .map_err(|e| format!("tool lifecycle task join error: {e}"))?
    }
}

static TOOL_LIFECYCLE: LazyLock<ToolLifecycleCoordinator> =
    LazyLock::new(ToolLifecycleCoordinator::default);

/// 某一处安装的升级计划。只用来展示和确认：执行时在生命周期锁内重新扫描、重新生成，
/// 整份比对一致才执行，见 `matching_tool_update_plan`。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ToolUpdatePlan {
    tool: String,
    path: String,
    real_path: String,
    version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_version: Option<String>,
    source: String,
    command: String,
}

#[derive(serde::Serialize)]
pub struct ToolInstallationUpdate {
    installation: ToolInstallation,
    real_path: PathBuf,
    package_version: Option<String>,
    latest_version: Option<String>,
    update_blocked_by_node: Option<tool_node_requirement::NodeRequirementGap>,
    plan: Option<ToolUpdatePlan>,
}

/// 逐处列出某个工具的安装、各自的最新版本和升级计划。`path` 只用来从扫描结果里挑一处，
/// 对不上就返回空列表。
pub async fn get_tool_installation_updates(
    tool: String,
    path: Option<PathBuf>,
    include_latest: Option<bool>,
) -> Result<Vec<ToolInstallationUpdate>, String> {
    if known_tool(&tool).is_none() {
        return Err("Unsupported tool".into());
    }
    #[cfg(target_os = "windows")]
    if wsl_distro_for_tool(&tool).is_some() {
        return Ok(Vec::new());
    }
    let selected = tool.clone();
    let installs = tokio::task::spawn_blocking(move || {
        let installs = enumerate_tool_installations_at(&selected, path.as_deref())?
            .into_iter()
            .map(|install| {
                let launcher = Path::new(&install.path);
                let package_version = (!install.runnable)
                    .then(|| global_node_package_version(&selected, launcher, &install.real))
                    .flatten();
                let plan = plan_selected_tool_update(&selected, &install);
                let can_check_latest = install.runnable
                    && (plan.is_some()
                        || tool_version::installation_supports_update_check(
                            &selected,
                            launcher,
                            &install.real,
                            install.version.as_deref(),
                        ));
                (install, package_version, plan, can_check_latest)
            })
            .collect::<Vec<_>>();
        Ok::<_, String>(installs)
    })
    .await
    .map_err(|error| error.to_string())??;
    let client = crate::proxy::http_client::get();
    Ok(futures::future::join_all(installs.into_iter().map(
        |(install, package_version, plan, can_check_latest)| {
            let client = &client;
            let tool = &tool;
            async move {
                let latest_version = if include_latest.unwrap_or(true) && can_check_latest {
                    latest_version_for_installation(
                        client,
                        tool,
                        Path::new(&install.path),
                        &install.real,
                        install.version.as_deref(),
                    )
                    .await
                } else {
                    None
                };
                // npm 一类的计划装的是 @latest。探测到更新的预发布版本，不等于可以拿这份计划去装稳定版。
                // 已经装着预发布版的，可以升到确切的更新预发布版：不锁版本的计划前面已被拒，
                // 这里按查到的版本号重新生成。
                let pinned_prerelease =
                    pinned_prerelease_update(install.version.as_deref(), latest_version.as_deref());
                let pinned = || {
                    plan_selected_tool_update_for_version(tool, &install, latest_version.as_deref())
                };
                let plan = match plan {
                    Some(plan)
                        if !is_node_package_manager_source(&plan.source)
                            || latest_version.is_none() =>
                    {
                        Some(plan)
                    }
                    Some(_) => pinned(),
                    None if pinned_prerelease => {
                        pinned().filter(|plan| is_node_package_manager_source(&plan.source))
                    }
                    None => None,
                }
                .filter(|plan| {
                    !is_node_package_manager_source(&plan.source)
                        || pinned_prerelease
                        || !latest_version
                            .as_deref()
                            .is_some_and(tool_version::version_is_prerelease)
                });
                let update_blocked_by_node = match (
                    plan.as_ref(),
                    install.version.as_deref(),
                    latest_version.as_deref(),
                ) {
                    (Some(plan), Some(current), Some(target))
                        if matches!(plan.source.as_str(), "npm" | "pnpm")
                            && tool_version::compare_semver(current, target)
                                == Some(std::cmp::Ordering::Less) =>
                    {
                        tool_node_requirement::selected_node_update_node_gap(
                            client,
                            tool,
                            PathBuf::from(&install.path),
                            install.real.clone(),
                            target,
                        )
                        .await
                    }
                    _ => None,
                };
                ToolInstallationUpdate {
                    real_path: install.real.clone(),
                    installation: install,
                    package_version,
                    latest_version,
                    update_blocked_by_node,
                    plan,
                }
            }
        },
    ))
    .await)
}

/// 在生命周期锁内重建已确认的计划。前端传来的命令文本从不执行，也不会退到另一处安装：
/// 路径不在扫描结果里、或计划里任何一项变了，都返回 `None`。
fn matching_tool_update_plan(
    tool: &str,
    installs: &[ToolInstallation],
    confirmed: &ToolUpdatePlan,
) -> Option<ToolUpdatePlan> {
    installs
        .iter()
        .find(|install| install.path == confirmed.path)
        .and_then(|install| {
            plan_selected_tool_update_for_version(
                tool,
                install,
                confirmed.target_version.as_deref(),
            )
        })
        .filter(|plan| plan == confirmed)
}

fn checked_tool_update_command(tool: &str, confirmed: &ToolUpdatePlan) -> Result<String, String> {
    let installs = enumerate_tool_installations(tool)?;
    let plan = matching_tool_update_plan(tool, &installs, confirmed).ok_or(
        "Installation changed since the update preview. Check installations and confirm again.",
    )?;
    tool_node_requirement::check_codex_platform_package(&plan)?;
    #[cfg(target_os = "windows")]
    if let Some(error) = scoop_global_update_denied(&plan.path, process_elevated) {
        return Err(error);
    }
    #[cfg(target_os = "windows")]
    return Ok(format!(
        "@chcp 65001>nul\r\n@echo off\r\n{}\r\nexit /b %errorlevel%",
        windows_wrap_batch_command(&plan.command)
    ));
    #[cfg(not(target_os = "windows"))]
    Ok(format!("set -e\n{}", plan.command))
}

/// 「应用」页可选的安装渠道。前端只传渠道名，命令由后端从 `appInstallers.json` 取。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallMethod {
    Curl,
    Homebrew,
    Powershell,
    Cmd,
    Npm,
    NpmLegacy,
    NpmModern,
    Pnpm,
    PnpmBuild,
    Yarn,
    Bun,
}

#[derive(serde::Deserialize)]
struct AppInstaller {
    platforms: Vec<String>,
    command: String,
}

type InstallCatalogue = HashMap<String, HashMap<String, AppInstaller>>;

/// 安装命令目录，和前端共用同一个文件，编译时嵌进二进制。
static INSTALLERS: LazyLock<Result<InstallCatalogue, serde_json::Error>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../../src/config/appInstallers.json")));

pub(super) fn current_install_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

pub(super) fn app_has_direct_installer(tool: &str, method: &str, platform: &str) -> bool {
    INSTALLERS
        .as_ref()
        .ok()
        .and_then(|catalogue| catalogue.get(tool))
        .and_then(|channels| channels.get(method))
        .is_some_and(|installer| installer.platforms.iter().any(|target| target == platform))
}

/// `tool` 在 `platform` 上是否把 `channel` 列为安装渠道（`appInstallers.json` + 前端
/// `installCommands.ts`）。只用来决定去哪些目录找，以及升不了的渠道要不要给升级说明。
/// 不能拿它判断某处安装能不能升级：目录列的是推荐渠道，按它卡会让没列出的渠道悄悄失去升级，
/// 那个问题由 `resolve_update_command` 回答。
pub(super) fn tool_documents_install_channel(tool: &str, channel: &str, platform: &str) -> bool {
    match channel {
        "npm" => ["npm", "npm-legacy", "npm-modern"]
            .into_iter()
            .any(|method| app_has_direct_installer(tool, method, platform)),
        "volta" | "nvm" | "fnm" => tool_documents_install_channel(tool, "npm", platform),
        "pnpm" => ["pnpm", "pnpm-build"]
            .into_iter()
            .any(|method| app_has_direct_installer(tool, method, platform)),
        "yarn" | "bun" | "curl" => app_has_direct_installer(tool, channel, platform),
        "homebrew" => {
            app_has_direct_installer(tool, "homebrew", platform)
                || (platform == "linux" && tool == "copilot")
        }
        "powershell" => {
            app_has_direct_installer(tool, "powershell", platform)
                || app_has_direct_installer(tool, "cmd", platform)
        }
        "scoop" => platform == "windows" && matches!(tool, "claude" | "codex" | "opencode"),
        "winget" => {
            platform == "windows"
                && matches!(tool, "claude" | "codex" | "grok" | "opencode" | "copilot")
        }
        "choco" => platform == "windows" && tool == "opencode",
        "vite" => tool == "opencode",
        "mise" => tool == "opencode" || (matches!(platform, "macos" | "linux") && tool == "omp"),
        "nix" => {
            matches!(platform, "macos" | "linux") && matches!(tool, "openclaw" | "hermes" | "omp")
        }
        "macports" => platform == "macos" && tool == "gemini",
        "msi" => platform == "windows" && tool == "copilot",
        _ => false,
    }
}

fn app_install_command(
    app: &str,
    method: InstallMethod,
    platform: &str,
) -> Result<&'static str, String> {
    let method = match method {
        InstallMethod::Curl => "curl",
        InstallMethod::Homebrew => "homebrew",
        InstallMethod::Powershell => "powershell",
        InstallMethod::Cmd => "cmd",
        InstallMethod::Npm => "npm",
        InstallMethod::NpmLegacy => "npm-legacy",
        InstallMethod::NpmModern => "npm-modern",
        InstallMethod::Pnpm => "pnpm",
        InstallMethod::PnpmBuild => "pnpm-build",
        InstallMethod::Yarn => "yarn",
        InstallMethod::Bun => "bun",
    };
    INSTALLERS
        .as_ref()
        .map_err(|_| "Invalid bundled installation catalogue".to_string())?
        .get(app)
        .and_then(|channels| channels.get(method))
        .filter(|installer| installer.platforms.iter().any(|target| target == platform))
        .map(|installer| installer.command.as_str())
        .ok_or_else(|| {
            "This install method is unavailable for the selected app and platform.".into()
        })
}

/// 把目录里的命令绑定到预检时在 PATH 里解析出的那个包管理器。
#[cfg(any(target_os = "windows", test))]
fn bind_install_executable(
    command: &str,
    manager: &str,
    executable: &str,
) -> Result<String, String> {
    let arguments = command
        .strip_prefix(manager)
        .and_then(|tail| tail.strip_prefix(' '))
        .ok_or("The bundled command does not match the selected package manager.")?;
    Ok(format!("{executable} {arguments}"))
}

#[cfg(target_os = "windows")]
fn windows_manager_batch(command: &str, manager: &str, launcher: &Path) -> Result<String, String> {
    let launcher = windows_shell_compatible_path(launcher);
    // 这里是批处理正文，没有 CALL 的二次解析，百分号只需转义一次。
    let executable = win_double_quote(&launcher.to_string_lossy().replace('%', "%%"));
    let bound = bind_install_executable(command, manager, &executable)?;
    // `.cmd` 包管理器直接接管批处理，原生程序在文件末尾返回自己的退出码；
    // 两种都不需要 CALL（它会弄坏带引号、含 `^` 的路径）。
    Ok(format!("@echo off\r\n@chcp 65001>nul\r\n{bound}\r\n"))
}

#[cfg(any(target_os = "windows", test))]
fn windows_terminal_method_allowed(
    method: InstallMethod,
    preferred_terminal: Option<&str>,
) -> bool {
    let terminal = preferred_terminal
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("cmd");
    match method {
        InstallMethod::Powershell => matches!(terminal, "powershell" | "wt"),
        InstallMethod::Cmd => matches!(terminal, "cmd" | "wt"),
        _ => true,
    }
}

#[cfg(target_os = "windows")]
fn resolve_windows_powershell() -> Option<PathBuf> {
    if let Ok(Some(resolved)) = resolve_path_default_entry(
        "powershell",
        CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(5))),
    ) {
        return Some(resolved.launcher);
    }
    let system_powershell = windows_system_executable("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    if system_powershell.is_file() {
        return Some(system_powershell);
    }
    resolve_path_default_entry(
        "pwsh",
        CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(5))),
    )
    .ok()
    .flatten()
    .map(|resolved| resolved.launcher)
}

#[cfg(target_os = "windows")]
fn resolve_windows_curl() -> Option<PathBuf> {
    let path_curl = resolve_path_default_entry(
        "curl",
        CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(5))),
    )
    .ok()
    .flatten()
    .map(|resolved| resolved.launcher);
    if let Some(launcher) = path_curl.as_ref().filter(|path| {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }) {
        return Some(launcher.clone());
    }
    let system_curl = windows_system_executable("curl.exe");
    if system_curl.is_file() {
        return Some(system_curl);
    }
    path_curl
}

#[cfg(any(target_os = "windows", test))]
fn extract_windows_powershell_installer_url(command: &str) -> Result<&str, String> {
    let trimmed = command.trim();
    let url = if let Some(url) = trimmed
        .strip_prefix("irm ")
        .and_then(|rest| rest.strip_suffix(" | iex"))
    {
        url
    } else if let Some(url) = trimmed
        .strip_prefix("iex (irm ")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        url
    } else {
        return Err("Unsupported Windows PowerShell installer command.".into());
    };
    if !url.starts_with("https://")
        || url.chars().any(|ch| {
            ch.is_whitespace()
                || ch.is_control()
                || matches!(ch, '\'' | '"' | '`' | '$' | ';' | '|' | '&')
        })
    {
        return Err("Unsupported Windows PowerShell installer URL.".into());
    }
    Ok(url)
}

/// 安装脚本在没有输入的环境里跑：`Read-Host` 一律返回空串（即取默认值），同一个问题问超过
/// 3 次或总数超过 16 次就报错退出，免得脚本反复追问、一直转下去。
#[cfg(any(target_os = "windows", test))]
const WINDOWS_POWERSHELL_PRELUDE: &str = concat!(
    r#"$env:PSModulePath = "$PSHOME\Modules;$env:PSModulePath"; "#,
    "$ProgressPreference = 'SilentlyContinue'; ",
    "$global:__cc_switch_read_host_counts = @{}; ",
    "$global:__cc_switch_read_host_total = 0; ",
    "function global:Read-Host { ",
    "param([Parameter(ValueFromRemainingArguments = $true)] $PromptArgs); ",
    "$global:__cc_switch_read_host_total++; ",
    "$key = [string]($PromptArgs -join ' '); ",
    "$count = if ($global:__cc_switch_read_host_counts.ContainsKey($key)) { $global:__cc_switch_read_host_counts[$key] + 1 } else { 1 }; ",
    "$global:__cc_switch_read_host_counts[$key] = $count; ",
    "if ($count -gt 3 -or $global:__cc_switch_read_host_total -gt 16) { ",
    "throw \"Non-interactive installer requires input: $key\" ",
    "}; ",
    "return '' ",
    "}; ",
);

#[cfg(any(target_os = "windows", test))]
fn windows_powershell_non_interactive_script(body: &str) -> String {
    format!(
        "{WINDOWS_POWERSHELL_PRELUDE}try {{ {body} }} catch {{ [Console]::Error.WriteLine($_.Exception.Message); $__cc_code = Get-Variable -Name LASTEXITCODE -ValueOnly -ErrorAction SilentlyContinue; if ($__cc_code -and $__cc_code -ne 0) {{ exit $__cc_code }} else {{ exit 1 }} }}"
    )
}

#[cfg(any(target_os = "windows", test))]
fn is_file_mode_powershell_installer_url(url: &str) -> bool {
    matches!(
        url,
        "https://grok.com/product/build/install.ps1" | "https://x.ai/cli/unified/install.ps1"
    )
}

#[cfg(any(target_os = "windows", test))]
fn windows_powershell_batch(command: &str, launcher: &Path) -> Result<String, String> {
    let url = extract_windows_powershell_installer_url(command)?;
    let launcher = windows_shell_compatible_path(launcher);
    let executable = win_double_quote(&launcher.to_string_lossy().replace('%', "%%"));
    // Scope ErrorAction Stop to the download so upstream install.ps1 non-terminating
    // errors keep their default behavior while network failures abort before running.
    // Grok's unified install.ps1 only calls `exit 1` when `$PSCommandPath` is non-empty
    // (exiting 0 under `irm | iex`), so stage it to a temporary `.ps1` and run `-File`.
    let body = if is_file_mode_powershell_installer_url(url) {
        let ps_single_quoted = launcher.to_string_lossy().replace('\'', "''");
        format!(
            "$__cc_switch_ps1 = Join-Path ([IO.Path]::GetTempPath()) ('cc-switch-install-' + [guid]::NewGuid().ToString('N') + '.ps1'); \
             try {{ \
               [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; \
               $__cc_switch_script = Invoke-RestMethod -Uri '{url}' -ErrorAction Stop; \
               [IO.File]::WriteAllText($__cc_switch_ps1, $__cc_switch_script, (New-Object Text.UTF8Encoding $true)); \
               & '{ps_single_quoted}' -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $__cc_switch_ps1; \
               if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }} \
             }} finally {{ \
               Remove-Item -LiteralPath $__cc_switch_ps1 -Force -ErrorAction SilentlyContinue \
             }}"
        )
    } else {
        format!(
            "$__cc_switch_script = Invoke-RestMethod -Uri '{url}' -ErrorAction Stop; Invoke-Expression $__cc_switch_script"
        )
    };
    let script = windows_powershell_non_interactive_script(&body);
    let encoded = tool_lifecycle_command::powershell_encoded_command(&script);
    Ok(format!(
        "@echo off\r\n@chcp 65001>nul\r\n{executable} -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {encoded}\r\n"
    ))
}

#[cfg(any(target_os = "windows", test))]
fn extract_windows_cmd_installer_url(command: &str) -> Result<&str, String> {
    let rest = command
        .trim()
        .strip_prefix("curl -fsSL ")
        .ok_or_else(|| "Unsupported Windows CMD installer command.".to_string())?;
    let (url, tail) = rest
        .split_once(" -o install.cmd && install.cmd")
        .ok_or_else(|| "Unsupported Windows CMD installer command.".to_string())?;
    if !matches!(tail, "" | " && del install.cmd")
        || !url.starts_with("https://")
        || url.chars().any(char::is_whitespace)
        || url.contains('"')
        || url.contains('%')
        || url.contains('&')
        || url.contains('|')
    {
        return Err("Unsupported Windows CMD installer URL.".into());
    }
    Ok(url)
}

#[cfg(any(target_os = "windows", test))]
fn windows_cmd_batch(command: &str, curl_launcher: &Path) -> Result<String, String> {
    let url = extract_windows_cmd_installer_url(command)?;
    let curl_launcher = windows_shell_compatible_path(curl_launcher);
    let is_batch_shim = curl_launcher
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
    // `call` 会对批处理包装再展开一遍百分号，所以要多转义一层。
    let escaped_path = if is_batch_shim {
        curl_launcher.to_string_lossy().replace('%', "%%%%")
    } else {
        curl_launcher.to_string_lossy().replace('%', "%%")
    };
    let executable = win_double_quote(&escaped_path);
    let curl_invocation = if is_batch_shim {
        format!("call {executable}")
    } else {
        executable
    };
    // 在用完即删的临时脚本目录（%~dp0）里跑，不在 System32 里跑；最后直接转交
    // install.cmd、不用 CALL，退出码就是它的退出码。
    Ok(format!(
        "@echo off\r\n@chcp 65001>nul\r\ncd /d \"%~dp0\" || exit /b %errorlevel%\r\n{curl_invocation} -fsSL \"{url}\" -o \"%~dp0install.cmd\"\r\nif errorlevel 1 exit /b %errorlevel%\r\n\"%~dp0install.cmd\"\r\n"
    ))
}

/// 在安装时会用到的同一份 PATH 里检查这几个已知的包管理器在不在。
pub async fn get_install_manager_availability(
    methods: Vec<InstallMethod>,
) -> Result<HashMap<String, bool>, String> {
    tokio::task::spawn_blocking(move || install_manager_availability(&methods, true))
        .await
        .map_err(|error| error.to_string())
}

/// `passive` 为真时只是页面上的预检：查不出版本按可用算，也不让 corepack 联网下载；
/// 真正安装前再按 `passive = false` 查一遍，查不出就不装。
fn install_manager_availability(methods: &[InstallMethod], passive: bool) -> HashMap<String, bool> {
    let managers = [
        ("npm", "npm"),
        ("pnpm", "pnpm"),
        ("yarn", "yarn"),
        ("bun", "bun"),
        ("node", "node"),
        ("curl", "curl"),
        ("homebrew", "brew"),
    ];
    #[cfg(not(target_os = "windows"))]
    let login_env = login_shell_env(CommandDeadline::from_timeout(Some(
        std::time::Duration::from_secs(10),
    )));
    #[cfg(not(target_os = "windows"))]
    let path = {
        let inherited = std::env::var("PATH").unwrap_or_default();
        login_env
            .as_ref()
            .and_then(|env| env.path.clone())
            .map_or_else(
                || inherited.clone(),
                |path| merge_path_segments(&path, &inherited),
            )
    };
    #[cfg(target_os = "windows")]
    let path = effective_path_string();
    #[cfg(not(target_os = "windows"))]
    let vars = login_env
        .as_ref()
        .map_or(&[][..], |env| env.vars.as_slice());
    #[cfg(target_os = "windows")]
    let vars = &[][..];
    let mut result: HashMap<String, bool> = managers
        .into_iter()
        .map(|(key, executable)| {
            #[cfg(not(target_os = "windows"))]
            let available = std::process::Command::new("/bin/sh")
                .args(["-c", &format!("command -v {executable}")])
                .env("PATH", &path)
                .output()
                .is_ok_and(|output| output.status.success());
            #[cfg(target_os = "windows")]
            let available = resolve_path_default_entry(
                executable,
                CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(5))),
            )
            .is_ok_and(|entry| entry.is_some());
            let available = available
                && (key != "yarn"
                    || !methods.contains(&InstallMethod::Yarn)
                    || manager_query(&path, vars, "yarn", passive)
                        .map_or(passive, |version| is_yarn_classic(&version)));
            let available = available
                && (key != "pnpm"
                    || !methods.iter().any(|method| {
                        matches!(method, InstallMethod::Pnpm | InstallMethod::PnpmBuild)
                    })
                    || manager_query(&path, vars, "pnpm", passive)
                        .map_or(passive, |output| Path::new(output.trim()).is_absolute()));
            (key.to_owned(), available)
        })
        .collect();
    if methods
        .iter()
        .any(|method| matches!(method, InstallMethod::NpmLegacy | InstallMethod::NpmModern))
    {
        let modern = if result.get("npm") == Some(&true) && result.get("node") == Some(&true) {
            manager_query(&path, vars, "npm", passive)
                .and_then(|version| npm_supports_script_allowlist(&version))
        } else {
            None
        };
        result.insert("npm-legacy".into(), modern == Some(false));
        result.insert("npm-modern".into(), modern == Some(true));
    }
    if methods.contains(&InstallMethod::PnpmBuild) {
        let available = result.get("pnpm") == Some(&true)
            && manager_query(&path, vars, "pnpm-version", passive)
                .map_or(passive, |version| pnpm_supports_allow_build(&version));
        result.insert("pnpm-build".into(), available);
    }
    if methods.contains(&InstallMethod::Powershell) {
        #[cfg(target_os = "windows")]
        let available = resolve_windows_powershell().is_some();
        #[cfg(not(target_os = "windows"))]
        let available = false;
        result.insert("powershell".into(), available);
    }
    if methods.contains(&InstallMethod::Cmd) {
        #[cfg(target_os = "windows")]
        let available =
            windows_system_executable("cmd.exe").is_file() && resolve_windows_curl().is_some();
        #[cfg(not(target_os = "windows"))]
        let available = false;
        result.insert("cmd".into(), available);
    }
    result
}

/// 问包管理器自己的版本号或全局目录。只跑下面列出的几条只读命令。
fn manager_query(
    path: &str,
    vars: &[(String, String)],
    manager: &'static str,
    passive: bool,
) -> Option<String> {
    use std::process::Stdio;

    let (executable, args): (&str, &[&str]) = match manager {
        "npm" => ("npm", &["--version"]),
        "yarn" => ("yarn", &["--version"]),
        "pnpm" => ("pnpm", &["bin", "-g"]),
        "pnpm-version" => ("pnpm", &["--version"]),
        "npm-prefix" => ("npm", &["prefix", "-g"]),
        "bun-bin" => ("bun", &["pm", "bin", "-g"]),
        "yarn-bin" => ("yarn", &["global", "bin"]),
        "yarn-dir" => ("yarn", &["global", "dir"]),
        _ => return None,
    };
    #[cfg(not(target_os = "windows"))]
    let mut command = std::process::Command::new(executable);
    #[cfg(not(target_os = "windows"))]
    command.args(args);
    #[cfg(target_os = "windows")]
    let query_script_dir = tempfile::Builder::new()
        .prefix("cc_switch_manager_")
        .tempdir()
        .ok()?;
    #[cfg(target_os = "windows")]
    let mut command = {
        let resolved = resolve_path_default_entry(
            executable,
            CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(5))),
        )
        .ok()
        .flatten()?;
        let batch = query_script_dir.path().join("query.bat");
        let invocation = format!("{executable} {}", args.join(" "));
        std::fs::write(
            &batch,
            windows_manager_batch(&invocation, executable, &resolved.launcher).ok()?,
        )
        .ok()?;
        windows_lifecycle_command(&batch, path)
    };
    #[cfg(not(target_os = "windows"))]
    // 只读的全局查询也可能加载当前项目里的包管理器插件（如 .pnpmfile.cjs），
    // 所以不沿用服务启动时所在的目录。
    command.current_dir(crate::config::get_home_dir());
    command
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(not(target_os = "windows"))]
    {
        apply_login_shell_vars(&mut command, vars);
        isolate_child_process_group(&mut command);
    }
    #[cfg(target_os = "windows")]
    let _ = vars;
    if passive {
        command.env("COREPACK_ENABLE_NETWORK", "0");
    }
    let child = command.spawn().ok()?;
    wait_child_output(
        child,
        CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(5))),
    )
    .ok()
    .filter(|output| output.status.success())
    .map(|output| decode_command_output(&output.stdout))
}

struct ManagerBinEntry {
    started: std::time::Instant,
    published: std::time::Instant,
    path: Option<PathBuf>,
}
type ManagerBinCache = HashMap<&'static str, ManagerBinEntry>;
/// 各包管理器自己报的全局目录。用户改过全局目录时，按默认位置找会漏掉。
static MANAGER_BIN_CACHE: LazyLock<std::sync::Mutex<ManagerBinCache>> =
    LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

fn manager_bin_queries(method: Option<InstallMethod>) -> &'static [&'static str] {
    match method {
        Some(InstallMethod::Npm | InstallMethod::NpmLegacy | InstallMethod::NpmModern) => {
            &["npm-prefix"]
        }
        Some(InstallMethod::Pnpm | InstallMethod::PnpmBuild) => &["pnpm"],
        Some(InstallMethod::Yarn) => &["yarn-bin", "yarn-dir"],
        Some(InstallMethod::Bun) => &["bun-bin"],
        Some(_) => &[],
        None => &["npm-prefix", "pnpm", "yarn-bin", "yarn-dir", "bun-bin"],
    }
}

pub(super) fn manager_bin_paths() -> Vec<PathBuf> {
    MANAGER_BIN_CACHE
        .lock()
        .ok()
        .map(|cache| {
            manager_bin_queries(None)
                .iter()
                .filter_map(|query| {
                    cache
                        .get(query)
                        .and_then(|entry| entry.path.clone())
                        .map(|path| {
                            if *query == "yarn-dir" {
                                path.join("node_modules/.bin")
                            } else {
                                path
                            }
                        })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn configured_yarn_global_dir() -> Option<PathBuf> {
    static QUERY_LOCK: LazyLock<std::sync::Mutex<()>> = LazyLock::new(|| std::sync::Mutex::new(()));
    let _guard = QUERY_LOCK.lock().ok()?;
    let fresh = MANAGER_BIN_CACHE
        .lock()
        .ok()?
        .get("yarn-dir")
        .is_some_and(|entry| entry.published.elapsed().as_secs() < 2);
    if !fresh {
        refresh_manager_bins(Some(InstallMethod::Yarn));
    }
    MANAGER_BIN_CACHE.lock().ok()?.get("yarn-dir")?.path.clone()
}

fn refresh_manager_bins(method: Option<InstallMethod>) {
    let queries = manager_bin_queries(method);
    let queries: Vec<_> = if method.is_none() {
        let Ok(cache) = MANAGER_BIN_CACHE.lock() else {
            return;
        };
        queries
            .iter()
            .copied()
            .filter(|query| {
                cache
                    .get(query)
                    .is_none_or(|entry| entry.published.elapsed().as_secs() >= 2)
            })
            .collect()
    } else {
        queries.to_vec()
    };
    if queries.is_empty() {
        return;
    }
    let checked = std::time::Instant::now();
    let paths = discover_manager_bins(&queries);
    if let Ok(mut cache) = MANAGER_BIN_CACHE.lock() {
        for (query, path) in paths {
            // 只让后开始的查询覆盖先开始的；这次没查到就保留上次的目录。
            if cache
                .get(query)
                .is_none_or(|entry| entry.started <= checked)
            {
                let path = path.or_else(|| cache.get(query).and_then(|entry| entry.path.clone()));
                cache.insert(
                    query,
                    ManagerBinEntry {
                        started: checked,
                        published: std::time::Instant::now(),
                        path,
                    },
                );
            }
        }
    }
}

fn discover_manager_bins(queries: &[&'static str]) -> Vec<(&'static str, Option<PathBuf>)> {
    #[cfg(not(target_os = "windows"))]
    let env = login_shell_env(CommandDeadline::from_timeout(Some(
        std::time::Duration::from_secs(10),
    )));
    #[cfg(not(target_os = "windows"))]
    let path = env
        .as_ref()
        .and_then(|env| env.path.as_deref())
        .map_or_else(
            || std::env::var("PATH").unwrap_or_default(),
            |path| merge_path_segments(path, &std::env::var("PATH").unwrap_or_default()),
        );
    #[cfg(target_os = "windows")]
    let path = effective_path_string();
    #[cfg(not(target_os = "windows"))]
    let vars = env.as_ref().map_or(&[][..], |env| env.vars.as_slice());
    #[cfg(target_os = "windows")]
    let vars = &[][..];
    std::thread::scope(|scope| {
        let handles: Vec<_> = queries
            .iter()
            .map(|&query| {
                let path = &path;
                scope.spawn(move || {
                    let directory = manager_query(path, vars, query, true)
                        .map(|output| PathBuf::from(output.trim()))
                        .filter(|directory| directory.is_absolute());
                    #[cfg(not(target_os = "windows"))]
                    let directory = directory.map(|directory| {
                        if query == "npm-prefix" {
                            directory.join("bin")
                        } else {
                            directory
                        }
                    });
                    (query, directory)
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .collect()
    })
}

/// npm 11.16 起才认 `--allow-scripts`。预发布版等认不出的版本号返回 `None`，两种命令都不给。
fn npm_supports_script_allowlist(version: &str) -> Option<bool> {
    let mut parts = version.trim().split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let _patch = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor) >= (11, 16))
}

fn pnpm_supports_allow_build(version: &str) -> bool {
    let mut parts = version.trim().split('.');
    let parsed = parts
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .zip(parts.next().and_then(|minor| minor.parse::<u32>().ok()));
    parsed.is_some_and(|version| version >= (10, 4))
}

fn is_yarn_classic(version: &str) -> bool {
    let mut parts = version.trim().split('.');
    parts.next() == Some("1")
        && parts.next().is_some_and(|part| part.parse::<u32>().is_ok())
        && parts.next().is_some_and(|part| part.parse::<u32>().is_ok())
        && parts.next().is_none()
}

/// 安装渠道不可用时的报错；可用返回 `Ok`。
fn ensure_install_method_available(
    method: InstallMethod,
    manager: &str,
    available: &HashMap<String, bool>,
) -> Result<(), String> {
    let has = |key: &str| available.get(key).copied().unwrap_or(false);
    if !has(manager) {
        return Err(match manager {
            "yarn" => "Yarn Classic (1.x) is required for global installs.".into(),
            "pnpm" => "pnpm global bin directory is unavailable. Run pnpm setup in your terminal and restart CC Switch.".into(),
            "powershell" => "PowerShell is not available.".into(),
            "cmd" => "Command Prompt (CMD) or curl is not available in PATH.".into(),
            _ => format!("{manager} is not available in PATH."),
        });
    }
    let npm_variant = match method {
        InstallMethod::NpmLegacy => Some("npm-legacy"),
        InstallMethod::NpmModern => Some("npm-modern"),
        _ => None,
    };
    if npm_variant.is_some_and(|key| !has(key)) {
        return Err(
            "The selected installation command does not match the detected npm version.".into(),
        );
    }
    if manager == "npm" && !has("node") {
        return Err("Node.js is not available in PATH.".into());
    }
    if method == InstallMethod::PnpmBuild && !has("pnpm-build") {
        return Err("This installation requires pnpm 10.4 or newer.".into());
    }
    Ok(())
}

/// 按选定渠道安装一个应用。命令只取自内置目录，前端不能传命令文本。
async fn install_with_method(tools: &[String], method: InstallMethod) -> Result<(), String> {
    let app_id = if tools[0] == "claude-desktop" {
        "claude-desktop"
    } else {
        normalize_requested_tools(tools)
            .into_iter()
            .next()
            .ok_or("Unsupported installation target.")?
    };
    if cfg!(all(target_os = "windows", target_arch = "aarch64"))
        && matches!(app_id, "qoder" | "qodercn")
    {
        return Err("Qoder CLI does not support native Windows ARM64.".into());
    }
    let command = app_install_command(app_id, method, std::env::consts::OS)?.to_owned();
    #[cfg(target_os = "windows")]
    if !windows_terminal_method_allowed(
        method,
        crate::settings::get_preferred_terminal().as_deref(),
    ) {
        return Err("This terminal installation method is disabled because it does not match your preferred terminal.".into());
    }
    let requested = vec![app_id];
    let progress = ToolLifecycleProgress::for_events(&requested);
    let queued = progress.clone();
    TOOL_LIFECYCLE
        .run_with_queue_notice(
            requested,
            move || queued.queued(),
            move |_| {
                progress.running();
                // 按渠道安装总是装在本机，和 WSL 无关；目录读不了时不能再装第二份。
                if app_id != "claude-desktop" {
                    ensure_installation_scan_complete(app_id)?;
                }
                let manager = match method {
                    InstallMethod::Npm | InstallMethod::NpmLegacy | InstallMethod::NpmModern => {
                        "npm"
                    }
                    InstallMethod::Pnpm | InstallMethod::PnpmBuild => "pnpm",
                    InstallMethod::Yarn => "yarn",
                    InstallMethod::Bun => "bun",
                    InstallMethod::Curl => "curl",
                    InstallMethod::Homebrew => "homebrew",
                    InstallMethod::Powershell => "powershell",
                    InstallMethod::Cmd => "cmd",
                };
                let available = install_manager_availability(&[method], false);
                ensure_install_method_available(method, manager, &available)?;
                #[cfg(target_os = "windows")]
                let command = match method {
                    InstallMethod::Powershell => {
                        let launcher = resolve_windows_powershell()
                            .ok_or_else(|| "PowerShell is no longer available.".to_string())?;
                        windows_powershell_batch(&command, &launcher)?
                    }
                    InstallMethod::Cmd => {
                        let launcher = resolve_windows_curl()
                            .ok_or_else(|| "curl is no longer available in PATH.".to_string())?;
                        windows_cmd_batch(&command, &launcher)?
                    }
                    _ => {
                        let resolved = resolve_path_default_entry(
                            manager,
                            CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(5))),
                        )?
                        .ok_or_else(|| format!("{manager} is no longer available in PATH."))?;
                        windows_manager_batch(&command, manager, &resolved.launcher)?
                    }
                };
                run_tool_lifecycle_silently(&command, "tool_install", &progress)
            },
        )
        .await
}

/// `run_tool_lifecycle_action` 的可选参数：安装渠道、已确认的计划或确认码，按动作各用各的。
#[derive(Default)]
pub struct ToolLifecycleOptions {
    pub wsl_shell_by_tool: Option<HashMap<String, WslShellPreferenceInput>>,
    pub uninstall_plan: Option<ToolUninstallPlan>,
    pub update_plan: Option<ToolUpdatePlan>,
    pub confirmed_update: Option<String>,
    pub install_method: Option<InstallMethod>,
}

pub async fn run_tool_lifecycle_action(
    tools: Vec<String>,
    action: String,
    options: ToolLifecycleOptions,
) -> Result<(), String> {
    let ToolLifecycleOptions {
        wsl_shell_by_tool,
        uninstall_plan,
        update_plan,
        confirmed_update,
        install_method,
    } = options;
    if let Some(method) = install_method {
        if action != "install"
            || tools.len() != 1
            || confirmed_update.is_some()
            || update_plan.is_some()
            || uninstall_plan.is_some()
        {
            return Err("Select one app and one installation method.".into());
        }
        return install_with_method(&tools, method).await;
    }
    let requested = normalize_requested_tools(&tools);
    if requested.is_empty() {
        return Err("No supported tools selected".to_string());
    }

    if action == "uninstall" {
        if update_plan.is_some() || confirmed_update.is_some() {
            return Err("Uninstall requires only an uninstall plan.".into());
        }
        let plan = uninstall_plan.ok_or("Preview the uninstall plan before confirming.")?;
        if requested.len() != 1 || requested[0] != plan.tool {
            return Err("The uninstall plan does not match the selected tool.".into());
        }
        let progress = ToolLifecycleProgress::for_events(&requested);
        let queued = progress.clone();
        return TOOL_LIFECYCLE
            .run_with_queue_notice(
                requested,
                move || queued.queued(),
                move |tools| {
                    progress.running();
                    for tool in tools {
                        let pref = wsl_shell_by_tool
                            .as_ref()
                            .and_then(|prefs| prefs.get(*tool));
                        // 卸掉的正好是用户指定优先用的那处时，卸载成功后把这条选择一并清掉。
                        // 真身路径要在卸载前算，卸完就解析不出来了。
                        let removed_preference = plan
                            .wsl_distro
                            .is_none()
                            .then(|| {
                                let launcher = Path::new(&plan.path);
                                let verified_real = launcher
                                    .canonicalize()
                                    .ok()
                                    .filter(|real| real == Path::new(&plan.real_path));
                                crate::settings::cli_installation_policy(tool)
                                    .0
                                    .filter(|saved| {
                                        crate::settings::matches_cli_installation(
                                            saved,
                                            launcher,
                                            verified_real.as_deref(),
                                        )
                                    })
                            })
                            .flatten();
                        tool_uninstall::uninstall(tool, pref, &plan, &progress)?;
                        if let Some(saved) = removed_preference {
                            if let Err(err) =
                                crate::settings::clear_cli_preference_if_unchanged(tool, &saved)
                            {
                                log::warn!("Could not clear CLI preference for {tool}: {err}");
                            }
                        }
                    }
                    Ok(())
                },
            )
            .await;
    }
    let action = ToolLifecycleAction::from_str(&action)?;
    if confirmed_update.is_some()
        && (update_plan.is_some()
            || requested.len() != 1
            || !matches!(action, ToolLifecycleAction::Update))
    {
        return Err("Update confirmation must match one requested update.".into());
    }
    if let Some(plan) = &update_plan {
        if !matches!(action, ToolLifecycleAction::Update)
            || requested.as_slice() != [plan.tool.as_str()]
        {
            return Err("The update plan does not match the selected tool.".into());
        }
        tool_node_requirement::ensure_selected_update_node(plan).await?;
    } else if matches!(action, ToolLifecycleAction::Update) {
        for tool in &requested {
            tool_node_requirement::ensure_update_node(tool).await?;
        }
    }

    let label = match action {
        ToolLifecycleAction::Install => "tool_install",
        ToolLifecycleAction::Update => "tool_update",
    };

    // 排队结束后再探测安装目标，与执行一起持锁，避免读到另一升级的中间状态。
    let progress = ToolLifecycleProgress::for_events(&requested);
    let queued = progress.clone();
    let updates_codex =
        matches!(action, ToolLifecycleAction::Update) && requested.contains(&"codex");
    let result = TOOL_LIFECYCLE
        .run_with_queue_notice(
            requested,
            move || queued.queued(),
            move |tools| {
                progress.running();
                #[cfg(target_os = "windows")]
                let opencode_wsl =
                    if matches!(action, ToolLifecycleAction::Update) && tools == ["opencode"] {
                        wsl_distro_for_tool("opencode")
                    } else {
                        None
                    };
                #[cfg(target_os = "windows")]
                if let Some(distro) = opencode_wsl {
                    if confirmed_update.is_some() || update_plan.is_some() {
                        return Err(
                            "The installation environment changed. Confirm the update again."
                                .into(),
                        );
                    }
                    let pref = wsl_shell_by_tool
                        .as_ref()
                        .and_then(|prefs| prefs.get("opencode"));
                    let process = tool_uninstall::wsl_opencode_update_process(&distro, pref)?;
                    let output = tool_lifecycle_progress::run_with_progress(process, &progress)
                        .map_err(|e| format!("Cannot start the OpenCode WSL update: {e}"))?;
                    return finish_lifecycle_output(&output);
                }
                let command_line = if let Some(plan) = update_plan.as_ref() {
                    checked_tool_update_command(tools[0], plan)?
                } else {
                    build_tool_lifecycle_command(
                        tools,
                        action,
                        wsl_shell_by_tool.as_ref(),
                        confirmed_update.as_deref(),
                    )?
                };
                #[cfg(target_os = "windows")]
                if let Some(plan) = update_plan
                    .as_ref()
                    .filter(|plan| plan.tool == "agy" && plan.source == "powershell")
                {
                    // checked_tool_update_command 刚核对过就是这一处。
                    return tool_agy_update::run(Path::new(&plan.path), &progress);
                }
                #[cfg(target_os = "windows")]
                if let Some(plan) = update_plan
                    .as_ref()
                    .filter(|plan| plan.tool == "omp" && plan.source == "curl")
                {
                    // checked_tool_update_command 刚核对过就是这一处。直接按参数启动，
                    // 避开 cmd 的 8191 字符上限和路径里的变量展开。
                    let process = omp_native_update_process(
                        Path::new(&plan.path),
                        &crate::config::get_home_dir(),
                        &effective_path_os().unwrap_or_default(),
                    )
                    .ok_or("Cannot construct the selected Oh My Pi update process.")?;
                    let output = tool_lifecycle_progress::run_with_progress(process, &progress)
                        .map_err(|error| format!("Cannot start the Oh My Pi update: {error}"))?;
                    return finish_lifecycle_output(&output);
                }
                run_tool_lifecycle_silently(&command_line, label, &progress)
            },
        )
        .await;
    if updates_codex && result.is_ok() {
        // 模型目录里的 GPT 行按 Codex 自带的列表写：升级后重读一次。
        crate::services::provider::codex_official_models::recheck_bundled();
    }
    result
}

/// 静默执行工具安装/更新脚本：直接捕获子进程输出并阻塞到命令真正结束，
/// 不再弹出可见终端窗口（与 `launch_terminal_running` 的"开窗即返回"形成对比，
/// 后者仍保留给 provider 切换等需要交互式终端的场景）。
/// 失败时回传 stderr/stdout 末尾若干行，供前端 toast 提示。
/// 不开终端窗口，但每行输出会经 `progress` 推给界面显示。
#[cfg(not(target_os = "windows"))]
fn run_tool_lifecycle_silently(
    command_line: &str,
    _label: &str,
    progress: &ToolLifecycleProgress,
) -> Result<(), String> {
    use std::process::Command;
    // command_line 是 bash 风格脚本（含 `set -e` 与多行命令）；强制用 bash 执行，
    // 避免用户默认 shell 为 fish/zsh 时 `set -e` 等语义不一致。
    let mut cmd = Command::new("bash");
    cmd.arg("-c")
        .arg(command_line)
        // 安装/升级是用户级的全局操作，不在服务启动目录里跑，免得读到那里的
        // Yarn 委派或包管理器配置。
        .current_dir(crate::config::get_home_dir());
    // 服务进程继承的是窄 PATH，安装脚本的 node/npm 子进程也需要登录 shell 的 PATH 和 Vite+ 目录。
    if let Some(login_env) = login_shell_env(None) {
        if let Some(login_path) = login_env.path.as_deref() {
            let inherited = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", merge_path_segments(login_path, &inherited));
        }
        apply_login_shell_vars(&mut cmd, &login_env.vars);
    }
    // npm / 官方安装脚本只认 HTTPS_PROXY 这类变量，不读设置里的全局代理（上游 54d0faae）。
    crate::services::claude_account::login::apply_global_proxy_env(&mut cmd);
    let output = tool_lifecycle_progress::run_with_progress(cmd, progress)
        .map_err(|e| format!("启动安装进程失败: {e}"))?;
    finish_lifecycle_output(&output)
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_proxy_url(raw: &str, cc_switch_port: u16) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let parsed = url::Url::parse(&with_scheme).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    let is_loopback = matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]"
    );
    // 系统代理指向自己的路由服务时不能用：它只转发模型请求，不是通用代理。
    if is_loopback && parsed.port() == Some(cc_switch_port) {
        return None;
    }
    Some(with_scheme)
}

/// 解析系统设置里的 `ProxyServer`，返回 (http, https)。
#[cfg(any(target_os = "windows", test))]
fn parse_windows_system_proxy(
    proxy_server: &str,
    cc_switch_port: u16,
) -> (Option<String>, Option<String>) {
    let trimmed = proxy_server.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if !trimmed.contains('=') {
        let single = normalize_windows_proxy_url(trimmed, cc_switch_port);
        return (single.clone(), single);
    }
    let mut http_proxy = None;
    let mut https_proxy = None;
    for entry in trimmed.split(';') {
        let Some((scheme, value)) = entry.trim().split_once('=') else {
            continue;
        };
        match scheme.trim().to_ascii_lowercase().as_str() {
            "http" => {
                http_proxy = normalize_windows_proxy_url(value, cc_switch_port);
            }
            "https" => {
                https_proxy = normalize_windows_proxy_url(value, cc_switch_port);
            }
            _ => {}
        }
    }
    if https_proxy.is_none() {
        https_proxy = http_proxy.clone();
    }
    (http_proxy, https_proxy)
}

#[cfg(any(target_os = "windows", test))]
fn windows_proxy_override_to_no_proxy(override_str: Option<&str>) -> String {
    let mut entries: Vec<String> = Vec::new();
    let mut push_unique = |item: &str| {
        if !item.is_empty() && !entries.iter().any(|existing| existing == item) {
            entries.push(item.to_string());
        }
    };
    if let Some(raw) = override_str {
        for part in raw.split(';') {
            let item = part.trim();
            if item.is_empty() {
                continue;
            }
            if item.eq_ignore_ascii_case("<local>") {
                push_unique("localhost");
                push_unique("127.0.0.1");
                push_unique("::1");
            } else {
                push_unique(item);
            }
        }
    }
    if entries.is_empty() {
        return "localhost,127.0.0.1,::1".to_string();
    }
    entries.join(",")
}

/// Claude Code 等 CLI 要用 Git Bash：从 PATH 里的 git.exe 推出它自带的 bash.exe。
#[cfg(any(target_os = "windows", test))]
fn find_git_bash_in_path(path_env: &str) -> Option<PathBuf> {
    for dir in std::env::split_paths(path_env) {
        if !dir.join("git.exe").is_file() {
            continue;
        }
        let mut roots = vec![dir.clone()];
        if let Some(parent) = dir.parent() {
            roots.push(parent.to_path_buf());
            if let Some(grandparent) = parent.parent() {
                roots.push(grandparent.to_path_buf());
            }
        }
        for root in roots {
            for candidate in [
                root.join("bin").join("bash.exe"),
                root.join("usr").join("bin").join("bash.exe"),
            ] {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// 没设全局代理、也没有代理环境变量时，把 Windows 系统代理交给安装子进程。
#[cfg(target_os = "windows")]
fn apply_windows_system_proxy_env(cmd: &mut std::process::Command) {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    if crate::proxy::http_client::get_current_proxy_url().is_some() {
        return;
    }
    if ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
        .into_iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
    {
        return;
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
    else {
        return;
    };
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    if enabled != 1 {
        return;
    }
    let Ok(proxy_server): Result<String, _> = key.get_value("ProxyServer") else {
        return;
    };
    let cc_switch_port = crate::proxy::http_client::get_proxy_port();
    let (http_proxy, https_proxy) = parse_windows_system_proxy(&proxy_server, cc_switch_port);
    if http_proxy.is_none() && https_proxy.is_none() {
        return;
    }
    if let Some(url) = &http_proxy {
        cmd.env("HTTP_PROXY", url);
        cmd.env("http_proxy", url);
    }
    if let Some(url) = &https_proxy {
        cmd.env("HTTPS_PROXY", url);
        cmd.env("https_proxy", url);
    }
    if std::env::var_os("NO_PROXY").is_none_or(|v| v.is_empty())
        && std::env::var_os("no_proxy").is_none_or(|v| v.is_empty())
    {
        let proxy_override: Option<String> = key.get_value("ProxyOverride").ok();
        let no_proxy = windows_proxy_override_to_no_proxy(proxy_override.as_deref());
        cmd.env("NO_PROXY", &no_proxy);
        cmd.env("no_proxy", &no_proxy);
    }
}

#[cfg(target_os = "windows")]
fn apply_windows_git_bash_env(cmd: &mut std::process::Command, effective_path: &str) {
    if std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").is_some_and(|v| !v.is_empty()) {
        return;
    }
    if let Some(bash_path) = find_git_bash_in_path(effective_path) {
        cmd.env("CLAUDE_CODE_GIT_BASH_PATH", bash_path);
    }
}

/// Windows 静默执行：command_line 是 .bat 内容（chcp 65001 + @echo off + call/wsl 行，CRLF 分隔），
/// 写临时 .bat 后用 `cmd /C` 执行，`CREATE_NO_WINDOW` 抑制 console 窗口。
#[cfg(target_os = "windows")]
fn run_tool_lifecycle_silently(
    command_line: &str,
    label: &str,
    progress: &ToolLifecycleProgress,
) -> Result<(), String> {
    // 每次调用使用独立目录，避免同进程并发升级时覆盖或删除另一工具的脚本。
    let script_dir = tempfile::Builder::new()
        .prefix("cc_switch_lifecycle_")
        .tempdir()
        .map_err(|e| format!("创建批处理目录失败: {e}"))?;
    let bat_file = script_dir.path().join(format!("{label}.bat"));
    std::fs::write(&bat_file, command_line).map_err(|e| format!("写入批处理文件失败: {e}"))?;

    let effective_path = effective_path_string();
    let mut command = windows_lifecycle_command(&bat_file, &effective_path);
    // npm / 官方安装脚本只认 HTTPS_PROXY 这类变量，不读设置里的全局代理（WSL 里的安装不经这里）。
    crate::services::claude_account::login::apply_global_proxy_env(&mut command);
    apply_windows_system_proxy_env(&mut command);
    apply_windows_git_bash_env(&mut command, &effective_path);
    tool_curl_home::apply_windows_curl_revocation_env(
        &mut command,
        script_dir.path(),
        &effective_path,
    );
    let output = tool_lifecycle_progress::run_with_progress(command, progress);

    finish_lifecycle_output(&output.map_err(|e| format!("启动安装进程失败: {e}"))?)
}

#[cfg(target_os = "windows")]
fn windows_lifecycle_command(bat_file: &Path, effective_path: &str) -> std::process::Command {
    let mut command = std::process::Command::new(windows_system_executable("cmd.exe"));
    command
        // 用户目录含空格加括号、`&`、`^` 等字符时（%TEMP% 随之带上），`cmd /C "<路径>"`
        // 按 `cmd /?` 的引号规则会剥掉首尾引号，把路径在空格处切开，报
        // "'C:\Users\<名字前半>' 不是内部或外部命令"（#10067）。`/S` 固定只剥最外层一对，
        // 内层引号原样保留；路径经子进程环境变量展开，展开结果不会再被解析 `%`/`^`。
        .args(["/D", "/V:OFF", "/S", "/C"])
        .raw_arg("\"\"%CC_SWITCH_LIFECYCLE_SCRIPT%\"\"")
        .env(
            "CC_SWITCH_LIFECYCLE_SCRIPT",
            windows_shell_compatible_path(bat_file),
        )
        // MSI 自动重启可能丢失用户 PATH（#8171）。执行与探测共用补全后的 PATH，
        // 让裸 npm 兜底及工具内部启动的 node/npm 都能找到；仅设置子进程环境。
        .env("PATH", effective_path)
        // 不在服务启动目录里跑，也不让 cmd 先从当前目录找程序。
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .current_dir(windows_system_executable(""))
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// 取出一段 CLIXML 里的 `<S S="Error">` 文字。
fn decode_clixml_error_segments(xml: &str, out: &mut Vec<String>) {
    let mut rest = xml;
    while let Some(start) = rest.find("<S S=\"Error\">") {
        let after_open = &rest[start + "<S S=\"Error\">".len()..];
        let Some(end) = after_open.find("</S>") else {
            break;
        };
        let segment = after_open[..end]
            .replace("_x000D__x000A_", "\n")
            .replace("_x000A_", "\n")
            .replace("_x000D_", "\n")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        let trimmed = segment.trim_matches(['\r', '\n']);
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
        rest = &after_open[end + "</S>".len()..];
    }
}

fn push_non_clixml_lines(plain: &str, out: &mut Vec<String>) {
    for line in plain.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "#< CLIXML" {
            continue;
        }
        out.push(line.trim_end_matches('\r').to_string());
    }
}

/// PowerShell 5.1 用 `-EncodedCommand` 时会往管道 stderr 写 `#< CLIXML` 和
/// `<Objs ...>...</Objs>`，而它启动的程序（如 `curl.exe`）仍把普通文字写在这些块外面。
/// 去掉标记和进度 / 信息 / 警告记录，保留块外的普通文字与 `<S S="Error">`；
/// 两样都没有时返回 `Some("")`，让 `finish_lifecycle_output` 改看 stdout。
fn clean_powershell_clixml(raw: &str) -> Option<String> {
    if !raw.contains("#< CLIXML") {
        return None;
    }
    let mut parts = Vec::new();
    let mut rest = raw;
    while let Some(start) = rest.find("<Objs ") {
        push_non_clixml_lines(&rest[..start], &mut parts);
        let xml_rest = &rest[start..];
        if let Some(end) = xml_rest.find("</Objs>") {
            let end = end + "</Objs>".len();
            decode_clixml_error_segments(&xml_rest[..end], &mut parts);
            rest = &xml_rest[end..];
        } else {
            decode_clixml_error_segments(xml_rest, &mut parts);
            rest = "";
            break;
        }
    }
    push_non_clixml_lines(rest, &mut parts);
    Some(parts.join("\n").trim().to_string())
}

/// stderr 只有一行笼统的「installation failed」：真正的原因在 stdout 里。
fn is_generic_installer_failure(stderr: &str) -> bool {
    let trimmed = stderr.trim();
    trimmed.lines().count() == 1
        && trimmed
            .to_ascii_lowercase()
            .starts_with("installation failed")
}

/// 把子进程退出结果转成 `Result`：成功返回 `Ok`；失败提取 stderr（空则回退 stdout）
/// 的末尾若干行作为错误详情，避免把整段安装日志塞进 toast。
fn finish_lifecycle_output(output: &std::process::Output) -> Result<(), String> {
    if output.status.success() {
        return Ok(());
    }
    let stderr = collapse_progress_updates(&decode_command_output(&output.stderr));
    let stdout = collapse_progress_updates(&decode_command_output(&output.stdout));
    let cleaned_stderr = clean_powershell_clixml(&stderr);
    let stderr_text = cleaned_stderr.as_deref().unwrap_or(stderr.as_str()).trim();
    let stdout_text = stdout.trim();
    let combined;
    let raw = if stderr_text.is_empty() {
        stdout_text
    } else if is_generic_installer_failure(stderr_text) && !stdout_text.is_empty() {
        combined = format!("{}\n{stderr_text}", last_lines(stdout_text, 6));
        combined.as_str()
    } else {
        stderr_text
    };
    let detail = npm_bin_collision_detail(raw).unwrap_or_else(|| last_lines(raw, 8));
    Err(if detail.is_empty() {
        format!("命令执行失败 (exit code: {:?})", output.status.code())
    } else {
        append_npm_bin_collision_hint(detail, raw)
    })
}

/// 进度条用 `\r` 反复覆盖同一行，失败时整段会被当成一行塞进错误提示；每行只留最后一次
/// 覆盖后的内容。
fn collapse_progress_updates(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let line = line.trim_end_matches('\r');
            line.rsplit('\r').next().unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// npm 全局安装在链接可执行文件时若目标路径已被其他安装方式留下的启动器
/// 占用，会以 EEXIST 失败，原始输出只建议 `--force` 覆盖（#9173）。识别这种
/// bin 路径冲突后在原始输出后追加可执行提示：指出冲突文件、给出安全的
/// 备份改名/改用原安装方式两条路，并明确提醒不要盲目 `--force`。
/// 非此类失败原样返回，不改变既有错误文案。
fn append_npm_bin_collision_hint(detail: String, raw: &str) -> String {
    let Some(path) = npm_bin_collision_path(raw) else {
        return detail;
    };
    format!(
        "{detail}\n\nHint: npm could not create the executable because {path} already exists. \
         If it is a launcher from another installation, back it up or rename it \
         (for example to {path}.bak) and try again, or update the tool with the \
         installation method that created it. Do not use npm --force unless you \
         mean to overwrite the existing file."
    )
}

/// 从 npm 输出里提取 bin 冲突路径：要求同时出现 `EEXIST` 与
/// `File exists: <path>` 行，避免把其他含 EEXIST 字样的失败误判为路径冲突。
fn npm_bin_collision_path(raw: &str) -> Option<&str> {
    if !raw.contains("EEXIST") {
        return None;
    }
    raw.lines().find_map(|line| {
        line.split_once("File exists:")
            .map(|(_, path)| path.trim())
            .filter(|path| !path.is_empty())
    })
}

/// npm 链接可执行文件撞上不归它管的同名文件时以 EEXIST 退出（#9173）。关键的两行
/// 可能被尾部的 `--force` 建议、更新通知和日志路径挤出最后 8 行，这里单独保留，
/// 前端据此换成可操作的提示。
fn npm_bin_collision_detail(text: &str) -> Option<String> {
    let code = text.lines().find(|line| line.contains("EEXIST"))?;
    let exists = text.lines().find(|line| line.contains("File exists:"))?;
    Some(format!("{}\n{}", code.trim(), exists.trim()))
}

/// 取文本末尾最多 `n` 行（npm / pip 的关键错误通常出现在输出尾部）。
fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}

/// 工具跑不起来时给用户看的原因。Node 的异常行在调用栈前面，只取末尾几行常常看不到它。
fn version_probe_error(detail: &str) -> String {
    if let Some(line) = detail.lines().map(str::trim).find(|line| {
        [
            "Error:",
            "TypeError:",
            "SyntaxError:",
            "ReferenceError:",
            "RangeError:",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
    }) {
        return line.chars().take(400).collect();
    }
    last_lines(detail.trim(), 4)
}

pub(crate) fn decode_command_output(bytes: &[u8]) -> String {
    #[cfg(target_os = "windows")]
    {
        decode_windows_command_output(bytes)
    }

    #[cfg(not(target_os = "windows"))]
    {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[cfg(target_os = "windows")]
fn decode_windows_command_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }

    use windows_sys::Win32::Globalization::{GetACP, GetOEMCP, MultiByteToWideChar};

    fn decode_codepage(bytes: &[u8], codepage: u32) -> Option<String> {
        if codepage == 0 {
            return None;
        }

        let input_len = i32::try_from(bytes.len()).ok()?;
        unsafe {
            let wide_len = MultiByteToWideChar(
                codepage,
                0,
                bytes.as_ptr(),
                input_len,
                std::ptr::null_mut(),
                0,
            );
            if wide_len <= 0 {
                return None;
            }

            let mut wide = vec![0u16; wide_len as usize];
            let written = MultiByteToWideChar(
                codepage,
                0,
                bytes.as_ptr(),
                input_len,
                wide.as_mut_ptr(),
                wide_len,
            );
            if written <= 0 {
                return None;
            }

            Some(String::from_utf16_lossy(&wide[..written as usize]))
        }
    }

    let oem_cp = unsafe { GetOEMCP() };
    if let Some(decoded) = decode_codepage(bytes, oem_cp) {
        return decoded;
    }

    let ansi_cp = unsafe { GetACP() };
    if ansi_cp != oem_cp {
        if let Some(decoded) = decode_codepage(bytes, ansi_cp) {
            return decoded;
        }
    }

    String::from_utf8_lossy(bytes).into_owned()
}

/// Windows 双引号包裹基础原语:无条件加引号 + 内部 `"` 转义为 `\"`。
/// `windows_cmd_double_quote_arg`(给 wsl.exe 传 bash 命令字符串用)与
/// `win_quote_path_for_batch`(给锚定路径用)都基于它,避免两份 quoter 各自演化、
/// 未来对同一路径产生不一致引用形态。镜像 POSIX 侧 `shell_single_quote` 与
/// `quote_path_if_spaced` 的"重量基础 + 轻量条件包装"两层结构。
#[cfg(any(target_os = "windows", test))]
fn win_double_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\\\""))
}

#[cfg(target_os = "windows")]
fn windows_cmd_double_quote_arg(value: &str) -> String {
    win_double_quote(value)
}

/// `hermes dashboard` 的启动命令行（交给终端启动器）。
///
/// Windows 上 Hermes 配置目录指向 WSL（UNC 路径）时，要进对应发行版里启动，
/// 否则跑起来的是 Windows 本机的 hermes（或报找不到命令），#8689。
/// Web UI 探测的 `127.0.0.1` 端口由 WSL2 的 localhost 转发到发行版里，不用改。
pub(crate) fn hermes_dashboard_command_line() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(distro) = wsl_distro_for_tool("hermes") {
            return wsl_hermes_dashboard_line(&distro);
        }
    }
    Ok("hermes dashboard".to_string())
}

/// 用发行版里用户自己的登录交互 shell（`$SHELL -lic`）跑，PATH 才带得上
/// `~/.local/bin` 这类在 `.bashrc` / `.profile` 里加的目录。只用一个 flag、
/// 不像版本探测那样失败后换 flag 重试：dashboard 被 Ctrl+C 结束也是非零退出，
/// 重试会把它再拉起来。
#[cfg(target_os = "windows")]
fn wsl_hermes_dashboard_line(distro: &str) -> Result<String, String> {
    if !is_valid_wsl_distro_name(distro) {
        return Err(format!("Invalid WSL distro name: {distro}"));
    }
    Ok(format!(
        "wsl.exe -d {distro} -- sh -c {}",
        windows_cmd_double_quote_arg(&wsl_auto_shell_command("hermes dashboard", Some("-lic")))
    ))
}

/// 校验 WSL 发行版名称是否合法
/// WSL 发行版名称只允许字母、数字、连字符、下划线和点（如 `Ubuntu-22.04`）
#[cfg(target_os = "windows")]
fn is_valid_wsl_distro_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// Validate that the given shell name is one of the allowed shells.
fn is_valid_shell(shell: &str) -> bool {
    matches!(
        shell.rsplit('/').next().unwrap_or(shell),
        "sh" | "bash" | "zsh" | "fish" | "dash"
    )
}

/// Validate that the given shell flag is one of the allowed flags.
#[cfg(target_os = "windows")]
fn is_valid_shell_flag(flag: &str) -> bool {
    matches!(flag, "-c" | "-lc" | "-lic")
}

/// Return the default invocation flag for the given shell.
fn default_flag_for_shell(shell: &str) -> &'static str {
    match shell.rsplit('/').next().unwrap_or(shell) {
        "dash" | "sh" => "-c",
        "fish" => "-lc",
        _ => "-lic",
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CommandDeadline {
    expires_at: std::time::Instant,
    limit: std::time::Duration,
}

impl CommandDeadline {
    pub(crate) fn from_timeout(timeout: Option<std::time::Duration>) -> Option<Self> {
        timeout.map(|limit| Self {
            expires_at: std::time::Instant::now() + limit,
            limit,
        })
    }

    /// 单处安装的探测时限，不超过调用方给的总时限。
    pub(super) fn for_install_probe(overall: Option<Self>) -> Option<Self> {
        Self::with_max_timeout(overall, INSTALL_PROBE_TIMEOUT)
    }

    /// 总时限已过返回 `None`；否则取两者里先到的那个。
    pub(super) fn with_max_timeout(
        overall: Option<Self>,
        timeout: std::time::Duration,
    ) -> Option<Self> {
        let probe = Self::from_timeout(Some(timeout))?;
        match overall {
            Some(overall) => {
                overall.remaining().ok()?;
                Some(if overall.expires_at < probe.expires_at {
                    overall
                } else {
                    probe
                })
            }
            None => Some(probe),
        }
    }

    fn remaining(self) -> Result<std::time::Duration, String> {
        self.expires_at
            .checked_duration_since(std::time::Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| self.timeout_error())
    }

    fn timeout_error(self) -> String {
        format!("Command timed out after {}s", self.limit.as_secs())
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn terminate_child_tree(child: &mut std::process::Child) -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let status = Command::new(windows_system_executable("taskkill.exe"))
        .args(["/PID", &child.id().to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    matches!(status, Ok(status) if status.success()) || child.kill().is_ok()
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn terminate_child_tree(child: &mut std::process::Child) -> bool {
    let process_group = -(child.id() as libc::pid_t);
    // SAFETY: runtime commands are placed in a dedicated process group before spawn.
    (unsafe { libc::kill(process_group, libc::SIGKILL) == 0 }) || child.kill().is_ok()
}

#[cfg(not(target_os = "windows"))]
fn isolate_child_process_group(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;

    // setsid 而非 process_group(0)：新会话自带新进程组（组长=自身，
    // terminate_child_tree 的 kill(-pid) 整组击杀语义不变），并额外**脱离控制终端**。
    // 只隔离进程组时，探测用的交互式 shell（zsh -lic）若还持有控制终端（如 dev 模式
    // 从终端启动），其作业控制会因处于背景进程组被 SIGTTIN/SIGTTOU 停住，`wait()`
    // 永远等不到退出；脱离终端后 shell 拿不到 /dev/tty，作业控制自动关闭。
    // SAFETY: setsid 是 async-signal-safe；fork 出的子进程继承父进程组、必不是组长，
    // 调用不会因 EPERM 失败。
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

fn wait_child_output(
    mut child: std::process::Child,
    deadline: Option<CommandDeadline>,
) -> Result<std::process::Output, String> {
    use std::io::Read;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_handle = stdout_pipe.map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = stderr_pipe.map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });

    let status = match deadline {
        None => child
            .wait()
            .map_err(|e| format!("Failed to wait for command: {e}"))?,
        Some(deadline) => {
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) => {
                        let remaining = match deadline.remaining() {
                            Ok(remaining) => remaining,
                            Err(error) => {
                                if terminate_child_tree(&mut child) {
                                    let _ = child.wait();
                                }
                                // Do not join pipe readers on timeout. If tree termination fails,
                                // a descendant may still own the write handle and never produce EOF.
                                drop(stdout_handle);
                                drop(stderr_handle);
                                return Err(error);
                            }
                        };
                        std::thread::sleep(std::cmp::min(
                            std::time::Duration::from_millis(50),
                            remaining,
                        ));
                    }
                    Err(e) => {
                        if terminate_child_tree(&mut child) {
                            let _ = child.wait();
                        }
                        return Err(format!("Failed to wait for command: {e}"));
                    }
                }
            }
        }
    };

    if let Some(deadline) = deadline {
        while stdout_handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
            || stderr_handle
                .as_ref()
                .is_some_and(|handle| !handle.is_finished())
        {
            let remaining = match deadline.remaining() {
                Ok(remaining) => remaining,
                Err(error) => {
                    let _ = terminate_child_tree(&mut child);
                    drop(stdout_handle);
                    drop(stderr_handle);
                    return Err(error);
                }
            };
            std::thread::sleep(std::cmp::min(
                std::time::Duration::from_millis(50),
                remaining,
            ));
        }
    }

    let stdout = stdout_handle
        .map(|handle| handle.join().unwrap_or_default())
        .unwrap_or_default();
    let stderr = stderr_handle
        .map(|handle| handle.join().unwrap_or_default())
        .unwrap_or_default();

    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

/// 一次"探测工具安装分布"的结果：枚举到的所有安装 + 各项衍生判定。同时服务两条
/// 路径——诊断展示（`is_conflict`）与升级确认（`needs_confirmation`/`command`/`anchored`）。
/// 字段保持 snake_case（与 `ToolInstallation` 一致），前端按同名读取。
#[derive(Debug, serde::Serialize)]
pub struct ToolInstallationReport {
    tool: String,
    /// 该工具枚举到的所有安装。
    installs: Vec<ToolInstallation>,
    /// 严阈值：≥2 且(版本分歧或运行态混合)。诊断按钮/自动补诊据此展示冲突。
    is_conflict: bool,
    /// 宽阈值：≥2 处。升级确认据此弹窗（升级只动一处，任何多处都该让用户知情）。
    needs_confirmation: bool,
    /// 确认码：执行升级时原样传回，后端重新扫描后对不上就拒绝。
    confirmation_token: Option<String>,
    /// 锚定后将执行的升级命令（仅展示；真正执行时后端会重新生成，不信任前端回传）。
    command: String,
    /// 是否成功锚定到某处具体安装。false = 退到裸 fallback 命令（无法确定命令行实际
    /// 命中哪处，或该处无同级 npm）；前端据此给出"默认入口无法确定"的诚实文案。
    anchored: bool,
    /// 默认那处是认不出安装渠道的原生可执行文件（见 `UpdateCommand::Unmanaged`）：
    /// 不会执行升级，此时 `command` 为空；前端跳过该工具并提示用原安装方式升级。
    unmanaged: bool,
    /// 默认那处跑不起来时，从它的包清单里读到的版本号。
    #[serde(skip_serializing_if = "Option::is_none")]
    package_version: Option<String>,
    /// 默认那处的升级计划。
    #[serde(skip_serializing_if = "Option::is_none")]
    update_plan: Option<ToolUpdatePlan>,
}

/// 探测各工具的安装分布：枚举所有安装、标记冲突、生成锚定升级命令。只读、无副作用。
/// 诊断按钮、升级前确认、升级后补诊共用此命令，各取所需字段——避免对同一份枚举结果
/// 散落多套下游判定。
pub async fn probe_tool_installations(
    tools: Vec<String>,
    native_only: Option<bool>,
    install_method: Option<InstallMethod>,
    include_latest: Option<bool>,
) -> Result<Vec<ToolInstallationReport>, String> {
    tool_installation_reports(
        tools,
        false,
        native_only.unwrap_or(false),
        install_method,
        include_latest.unwrap_or(false),
    )
    .await
}

async fn tool_installation_reports(
    tools: Vec<String>,
    apps_listing: bool,
    native_only: bool,
    install_method: Option<InstallMethod>,
    pin_updates: bool,
) -> Result<Vec<ToolInstallationReport>, String> {
    let requested = normalize_requested_tools(&tools);
    if requested.is_empty() {
        return Err("No supported tools selected".to_string());
    }
    let mut reports: Vec<ToolInstallationReport> = tokio::task::spawn_blocking(move || {
        if install_method.is_some() || apps_listing {
            refresh_manager_bins(
                if matches!(
                    install_method,
                    Some(InstallMethod::Curl | InstallMethod::Powershell)
                ) && requested.contains(&"openclaw")
                {
                    // OpenClaw 的官方脚本其实是用 npm 装的。
                    Some(InstallMethod::Npm)
                } else {
                    install_method
                },
            );
        }
        let tools = requested.into_iter();
        // 应用页那一行已经有签名核对过的桌面版；命令行版仍可从诊断里单独查。
        #[cfg(target_os = "macos")]
        let tools = tools.filter(|&tool| {
            !(apps_listing
                && tool == "codex"
                && crate::codex_config::codex_macos_official_installation().is_some())
        });
        #[cfg(not(target_os = "windows"))]
        let _ = native_only;

        tools
            .map(|tool| {
                // 配在 WSL 里的工具由发行版内部决定升级哪处，Windows 侧的路径说明不了它，
                // 也不能拿来确认升级计划。
                #[cfg(target_os = "windows")]
                let uses_wsl = !native_only && wsl_distro_for_tool(tool).is_some();
                #[cfg(not(target_os = "windows"))]
                let uses_wsl = false;
                let installs = if uses_wsl {
                    Vec::new()
                } else {
                    enumerate_tool_installations(tool)?
                };
                let package_version = default_install(&installs)
                    .filter(|install| !install.runnable)
                    .and_then(|install| {
                        global_node_package_version(tool, Path::new(&install.path), &install.real)
                    });
                let update_plan = default_install(&installs)
                    .and_then(|install| plan_selected_tool_update(tool, install));
                let (update, needs_confirmation) = if uses_wsl {
                    // 发行版里的升级命令这里不展示；给不出命令的（Step Code）才标成不代为升级
                    #[cfg(target_os = "windows")]
                    let update = wsl_tool_action_shell_command(tool, ToolLifecycleAction::Update)
                        .map_or(UpdateCommand::Unmanaged, |_| {
                            UpdateCommand::Static(String::new())
                        });
                    #[cfg(not(target_os = "windows"))]
                    let update = UpdateCommand::Static(String::new());
                    (update, false)
                } else {
                    plan_command_for(tool, &installs)
                };
                let (command, anchored, unmanaged) = if let Some(plan) = update_plan.as_ref() {
                    (plan.command.clone(), true, false)
                } else {
                    match update {
                        UpdateCommand::Anchored(command) => (command, true, false),
                        UpdateCommand::Static(command) => (command, false, false),
                        UpdateCommand::Unmanaged => (String::new(), false, true),
                    }
                };
                let is_conflict = is_conflicting(&installs);
                Ok(ToolInstallationReport {
                    tool: tool.to_string(),
                    confirmation_token: (!unmanaged
                        && (needs_confirmation
                            || (!apps_listing
                                && !uses_wsl
                                && default_install(&installs).is_some())))
                    .then(|| update_confirmation_token(tool, &command, &installs)),
                    installs,
                    is_conflict,
                    needs_confirmation,
                    command,
                    anchored,
                    unmanaged,
                    package_version,
                    update_plan,
                })
            })
            // 应用页另有逐工具的概览会带上错误，这里只丢掉出错的那个；
            // 用户明确点的升级预览则整个报错，不能当成没装。
            .filter(|report| !apps_listing || report.is_ok())
            .collect::<Result<Vec<_>, String>>()
    })
    .await
    .map_err(|e| format!("probe task join error: {e}"))??;
    if pin_updates {
        let client = crate::proxy::http_client::get();
        for report in &mut reports {
            let Some(plan) = report
                .update_plan
                .as_ref()
                .filter(|p| is_node_package_manager_source(&p.source))
            else {
                continue;
            };
            let Some(install) = report
                .installs
                .iter()
                .find(|i| i.path == plan.path && i.runnable)
            else {
                continue;
            };
            let latest = latest_version_for_installation(
                &client,
                &report.tool,
                Path::new(&install.path),
                &install.real,
                install.version.as_deref(),
            )
            .await;
            report.update_plan = latest
                .as_deref()
                .filter(|v| !tool_version::version_is_prerelease(v))
                .and_then(|target| {
                    plan_selected_tool_update_for_version(&report.tool, install, Some(target))
                });
            if let Some(plan) = &report.update_plan {
                report.command = plan.command.clone();
                report.confirmation_token = Some(update_confirmation_token(
                    &report.tool,
                    &report.command,
                    &report.installs,
                ));
            } else {
                report.command.clear();
                report.unmanaged = true;
                report.confirmation_token = None;
            }
        }
    }
    Ok(reports)
}

/// 「应用」页用的安装报告：同 [`probe_tool_installations`]，但先刷新各包管理器的全局目录，
/// 并跳过已由桌面版带着的 Codex（macOS）。
pub async fn get_tool_installation_reports(
    tools: Vec<String>,
) -> Result<Vec<ToolInstallationReport>, String> {
    tool_installation_reports(tools, true, false, None, false).await
}

/// 「应用」页的安装概览：每个工具装在哪几处、来源和命令行默认那处。只定位、不跑命令，
/// 用来在版本探测回来之前先把工具分进「已安装 / 未安装」。
#[derive(Debug, serde::Serialize)]
pub struct ToolInstallationOverview {
    tool: &'static str,
    installs: Vec<ToolInstallLocation>,
    #[cfg(target_os = "macos")]
    desktop_installed: bool,
    /// 这个工具跑在 WSL 里：本机清单说明不了 WSL 里装没装，前端等版本探测再分组。
    is_wsl: bool,
    /// 没扫描完整（例如目录拒绝访问）：清单为空不能说明没安装。
    error: Option<String>,
}

/// 「应用」页展示路径、来源和多处安装。和升级前的预检是同一份定位，但不对每处安装跑
/// `--version`（那一步留给诊断和升级预检），打开页面不必等每个命令行工具启动一遍。
/// 各工具的定位各要开一个登录 shell / `where`，互不依赖，并发进行。
pub async fn list_tool_installations(
    tools: Vec<String>,
) -> Result<Vec<ToolInstallationOverview>, String> {
    let requested = normalize_requested_tools(&tools);
    let tasks = requested.into_iter().map(|tool| {
        tokio::task::spawn_blocking(move || {
            let (installs, error) = list_tool_install_locations(tool);
            ToolInstallationOverview {
                tool,
                installs,
                #[cfg(target_os = "macos")]
                desktop_installed: tool == "codex"
                    && crate::codex_config::codex_macos_official_installation().is_some(),
                is_wsl: tool_runs_in_wsl(tool),
                error,
            }
        })
    });
    futures::future::join_all(tasks)
        .await
        .into_iter()
        .map(|result| result.map_err(|e| format!("installation listing task join error: {e}")))
        .collect()
}

/// 服务端跑在哪个系统、什么架构上。安装命令都在服务端执行，浏览器所在的系统说明不了这件事。
#[derive(Debug, serde::Serialize)]
pub struct ToolHostPlatform {
    os: &'static str,
    arch: &'static str,
}

pub fn get_tool_host_platform() -> ToolHostPlatform {
    ToolHostPlatform {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    }
}

/// CC Switch 自己会去运行的工具：只有这些需要「多处安装时用哪处」。
fn tool_uses_cli_preference(tool: &str) -> bool {
    matches!(
        tool,
        "claude"
            | "codex"
            | "grok"
            | "opencode"
            | "openclaw"
            | "pi"
            | "mcode"
            | "agy"
            | "qoder"
            | "qodercn"
    )
}

fn supports_cli_preference(tool: &str) -> bool {
    tool_uses_cli_preference(tool) && !tool_runs_in_wsl(tool)
}

/// 当前用的那处是怎么选出来的，或者为什么没有。
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum CliSelection {
    Automatic,
    Explicit,
    Bundled,
    Unavailable,
    Disabled,
    Ambiguous,
    Unknown,
}

#[derive(Debug, serde::Serialize)]
pub struct PreferredToolInstallation {
    supported: bool,
    bundled_available: bool,
    path: Option<String>,
    disabled_paths: Vec<String>,
    disabled_real_paths: Vec<PathBuf>,
    selected_path: Option<String>,
    selected_real_path: Option<String>,
    selection: CliSelection,
}

fn preferred_tool_installation(tool: &str) -> PreferredToolInstallation {
    let (path, disabled_paths) = crate::settings::cli_installation_policy(tool);
    let supported = supports_cli_preference(tool);
    let bundled = supported.then(|| verified_bundled_cli(tool)).flatten();
    let bundled_available = bundled.is_some();
    // 主动指定用自带的那份只有 macOS 能选；运行时兜底在 Windows 和 Linux 上也有。
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    let runtime_bundle = supported.then(|| runtime_bundled_cli(tool)).flatten();
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let runtime_bundle = bundled.clone();
    let bundled_real = runtime_bundle
        .as_ref()
        .and_then(|path| path.canonicalize().ok());
    let (selected_path, mut selection) = if supported {
        let deadline = CommandDeadline::from_timeout(Some(INSTALL_PROBE_TIMEOUT));
        match resolve_cli_installation(
            tool,
            deadline,
            path.as_deref(),
            &disabled_paths,
            || runtime_bundle,
            |path| cli_installation_is_runnable(path, deadline),
        ) {
            Ok((selected, selection)) => (Some(selected), selection),
            Err(CliLookupError::Missing | CliLookupError::Unrunnable) => {
                (None, CliSelection::Unavailable)
            }
            Err(CliLookupError::Disabled) => (None, CliSelection::Disabled),
            Err(CliLookupError::Ambiguous) => (None, CliSelection::Ambiguous),
            Err(CliLookupError::Probe(_)) => (None, CliSelection::Unknown),
        }
    } else {
        (None, CliSelection::Unknown)
    };
    let selected_real = selected_path
        .as_ref()
        .and_then(|path| path.canonicalize().ok());
    if matches!(selection, CliSelection::Automatic)
        && bundled_real.is_some()
        && bundled_real == selected_real
    {
        selection = CliSelection::Bundled;
    }
    let selected_real_path = selected_real.map(|path| path.to_string_lossy().into_owned());
    let disabled_real_paths = disabled_paths
        .iter()
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .filter_map(|path| path.canonicalize().ok())
        .collect();
    let selected_path = selected_path.map(|path| path.to_string_lossy().into_owned());
    PreferredToolInstallation {
        supported,
        bundled_available,
        path,
        disabled_paths,
        disabled_real_paths,
        selected_path,
        selected_real_path,
        selection,
    }
}

pub async fn get_preferred_tool_installation(
    tool: String,
) -> Result<PreferredToolInstallation, String> {
    tokio::task::spawn_blocking(move || preferred_tool_installation(&tool))
        .await
        .map_err(|error| error.to_string())
}

/// 指定某个工具优先用哪处安装（`enabled` 为空），或启用 / 停用某处（`enabled` 有值）。
/// 路径必须是后端自己扫描到的那几处之一，否则拒绝：存下来的路径之后会被直接运行。
pub async fn set_preferred_tool_installation(
    tool: String,
    path: Option<String>,
    enabled: Option<bool>,
) -> Result<PreferredToolInstallation, String> {
    if known_tool(&tool).is_none() {
        return Err("Unsupported tool".into());
    }
    if enabled.is_some() && path.is_none() {
        return Err("Select an installation to change its status.".into());
    }
    tokio::task::spawn_blocking(move || {
        if let Some(path) = &path {
            if !supports_cli_preference(&tool) {
                return Err("This environment does not support a CLI preference.".into());
            }
            let available = if path == BUNDLED_CLI_PREFERENCE {
                enabled.is_none() && verified_bundled_cli(&tool).is_some()
            } else {
                is_discovered_tool_launcher(&tool, Path::new(path))
                    && (enabled.is_some()
                        || enumerate_tool_installations(&tool)?
                            .iter()
                            .any(|entry| entry.path == *path && entry.runnable))
            };
            if !available {
                return Err("The selected CLI is no longer available.".into());
            }
        }
        crate::settings::set_cli_installation_policy(tool.clone(), path, enabled)
            .map_err(|error| error.to_string())?;
        Ok(preferred_tool_installation(&tool))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// 签名核对过的官方桌面版：升级归它自己管，装没装和有没有配置无关。
#[derive(serde::Serialize)]
pub struct OfficialDesktopInstallation {
    path: PathBuf,
    version: Option<String>,
}

/// 只认 macOS 上签名属于这个开发者团队的那份，其余平台返回 `None`。
async fn official_desktop_installation(
    name: &'static str,
    identifier: &'static str,
    team: &'static str,
) -> Option<OfficialDesktopInstallation> {
    #[cfg(target_os = "macos")]
    {
        tokio::task::spawn_blocking(move || {
            let path = std::iter::once(PathBuf::from("/Applications").join(name))
                .chain(dirs::home_dir().map(|home| home.join("Applications").join(name)))
                .filter(|path| path.is_dir())
                .find(|path| {
                    crate::config::macos_has_developer_signature(path, identifier, team)
                })?;
            let version = crate::desktop_app::info_plist_string(
                &path.join("Contents/Info.plist"),
                "CFBundleShortVersionString",
            );
            Some(OfficialDesktopInstallation { path, version })
        })
        .await
        .ok()
        .flatten()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (name, identifier, team);
        None
    }
}

/// Claude 桌面版（签名属于 Anthropic）。
pub async fn get_official_claude_desktop_installation() -> Option<OfficialDesktopInstallation> {
    official_desktop_installation("Claude.app", "com.anthropic.claudefordesktop", "Q6L2SF6YDW")
        .await
}

/// 这个版本的 WorkBuddy 桌面端（签名属于腾讯）。
pub async fn get_official_workbuddy_installation(
    edition: crate::workbuddy_config::WorkBuddyEdition,
) -> Option<OfficialDesktopInstallation> {
    for name in edition.mac_app_bundle_names() {
        if let Some(installation) =
            official_desktop_installation(name, edition.mac_bundle_id(), "FN2V63AD2J").await
        {
            return Some(installation);
        }
    }
    None
}

/// 本机核实过的 Step Code 可执行文件（同名的 Smallstep CLI 等不算）。
pub(crate) fn resolve_verified_step_binary() -> Option<PathBuf> {
    tool_discovery::locate_verified_step_binary()
}

#[cfg(target_os = "windows")]
fn wsl_distro_for_tool(tool: &str) -> Option<String> {
    // 工具名按应用 ID 解析（`grok` 是 Grok Build 的别名）；目录覆盖按应用统一取（上游 #9619）。
    // Qoder 两个版本的目录覆盖彼此独立，按工具名各取各的（上游 #10319）。
    let override_dir = match tool {
        "qoder" => {
            crate::settings::get_qoder_override_dir(crate::qoder_config::QoderEdition::Global)?
        }
        "qodercn" => {
            crate::settings::get_qoder_override_dir(crate::qoder_config::QoderEdition::Cn)?
        }
        "step" => crate::settings::get_override_dir(&crate::app_config::AppType::StepCode)?,
        _ => {
            let app = tool.parse::<crate::app_config::AppType>().ok()?;
            crate::settings::get_override_dir(&app)?
        }
    };

    wsl_distro_from_path(&override_dir)
}

/// 从 UNC 路径中提取 WSL 发行版名称
/// 支持 `\\wsl$\Ubuntu\...` 和 `\\wsl.localhost\Ubuntu\...` 两种格式
#[cfg(target_os = "windows")]
fn wsl_distro_from_path(path: &Path) -> Option<String> {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    match prefix.kind() {
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let server_name = server.to_string_lossy();
            if server_name.eq_ignore_ascii_case("wsl$")
                || server_name.eq_ignore_ascii_case("wsl.localhost")
            {
                let distro = share.to_string_lossy().to_string();
                if !distro.is_empty() {
                    return Some(distro);
                }
            }
            None
        }
        _ => None,
    }
}

/// WSL 未指定 shell 时的版本检测命令（由外层 `sh -c` 执行）：在 `$SHELL` 里按
/// `WSL_AUTO_SHELL_FLAGS` 依次重试，或只用调用方已校验过的 `flag`。
#[cfg(any(target_os = "windows", test))]
fn wsl_auto_shell_command(payload: &str, flag: Option<&str>) -> String {
    let flags = flag.map_or(WSL_AUTO_SHELL_FLAGS.to_vec(), |flag| vec![flag]);
    let last = flags.len() - 1;
    flags
        .iter()
        .enumerate()
        .map(|(i, flag)| {
            // 只有最后一次尝试保留 stderr，供报错展示
            let quiet = if i < last { " 2>/dev/null" } else { "" };
            format!("\"${{SHELL:-sh}}\" {flag} '{payload}'{quiet}")
        })
        .collect::<Vec<_>>()
        .join(" || ")
}

/// WSL 未指定 shell 时依次尝试的 flag：交互式初始化（nvm 等写在 rc 里）优先。
/// 卸载探测（`tool_uninstall`）按同一顺序选 flag，否则两边可能命中不同的安装。
#[cfg(any(target_os = "windows", test))]
const WSL_AUTO_SHELL_FLAGS: [&str; 3] = ["-lic", "-lc", "-c"];

/// One installation offered in the uninstall dialog: a plan, or why it must be removed manually.
#[derive(Debug, serde::Serialize)]
pub struct ToolUninstallCandidate {
    #[serde(flatten)]
    install: ToolInstallation,
    plan: Option<ToolUninstallPlan>,
    unavailable_reason: Option<String>,
    /// A copy the tool's own updater recreates (Grok in npm mode), so removing it alone is temporary.
    reinstalled_by_updater: bool,
}

/// Display-only plan. Execution regenerates it under the lifecycle lock and rejects changes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ToolUninstallPlan {
    tool: String,
    path: String,
    real_path: String,
    command: String,
    native: bool,
    wsl_distro: Option<String>,
}

pub async fn prepare_tool_uninstall(
    tool: String,
    wsl_shell_by_tool: Option<HashMap<String, WslShellPreferenceInput>>,
) -> Result<Vec<ToolUninstallCandidate>, String> {
    if known_tool(&tool).is_none() {
        return Err(format!("Unsupported tool action target: {tool}"));
    }
    tokio::task::spawn_blocking(move || {
        let pref = wsl_shell_by_tool
            .as_ref()
            .and_then(|prefs| prefs.get(&tool));
        tool_uninstall::candidates(&tool, pref)
    })
    .await
    .map_err(|e| format!("uninstall plan task join error: {e}"))?
}

/// 参数会经过 `cmd /C call`（双引号包裹）或 WSL 里的 `sh -c '…'`（单引号包裹后再分词），
/// 只放行在两边都不会被解释的字符。`@ / : +` 给插件 id（`name@marketplace`）和
/// 市场来源（`owner/repo`、`https://…`）用；空格、引号、`%`、`&`、`\`、`~` 一律不放。
pub(crate) fn is_safe_tool_command_arg(arg: &str) -> bool {
    !arg.is_empty()
        && arg.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '/' | ':' | '+')
        })
}

/// 定位 CC Switch 自己要运行的那处 CLI：先看用户指定的，再按命令行默认入口找，
/// 跳过用户停用的几处；都没有时退到桌面版自带的（目前只有 Codex）。
pub(crate) fn locate_cli_for_cc_switch(
    tool: &str,
    deadline: Option<CommandDeadline>,
    probe: impl FnMut(&Path) -> bool,
) -> Result<PathBuf, String> {
    locate_cli_for_cc_switch_typed(tool, deadline, probe).map_err(|error| error.into_message(tool))
}

/// 同 [`locate_cli_for_cc_switch`]，错误保留类型，给要区分「没装」和「被停用」的调用方。
pub(crate) fn locate_cli_for_cc_switch_typed(
    tool: &str,
    deadline: Option<CommandDeadline>,
    probe: impl FnMut(&Path) -> bool,
) -> Result<PathBuf, CliLookupError> {
    let (preferred, disabled_paths) = crate::settings::cli_installation_policy(tool);
    resolve_cli_installation(
        tool,
        deadline,
        preferred.as_deref(),
        &disabled_paths,
        || runtime_bundled_cli(tool),
        probe,
    )
    .map(|(path, _)| path)
}

/// 首选项里表示「用桌面版自带的那份」的固定值。
const BUNDLED_CLI_PREFERENCE: &str = "bundled";

fn verified_bundled_cli(tool: &str) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    if tool == "codex" {
        return crate::codex_config::codex_macos_official_bundled_cli();
    }
    let _ = tool;
    None
}

fn runtime_bundled_cli(tool: &str) -> Option<PathBuf> {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if tool == "codex" {
        return crate::codex_config::codex_desktop_cli();
    }
    verified_bundled_cli(tool)
}

fn resolve_cli_with_bundled(
    preferred: Option<&str>,
    bundled_cli: impl FnOnce() -> Option<PathBuf>,
    standalone: impl FnOnce() -> Result<(PathBuf, CliSelection), CliLookupError>,
) -> Result<(PathBuf, CliSelection), CliLookupError> {
    if preferred == Some(BUNDLED_CLI_PREFERENCE) {
        return bundled_cli()
            .map(|path| (path, CliSelection::Explicit))
            .map_or_else(standalone, Ok);
    }

    match standalone() {
        Err(
            error @ (CliLookupError::Missing
            | CliLookupError::Unrunnable
            | CliLookupError::Disabled),
        ) => bundled_cli()
            .map(|path| (path, CliSelection::Bundled))
            .ok_or(error),
        result => result,
    }
}

fn resolve_cli_installation(
    tool: &str,
    deadline: Option<CommandDeadline>,
    preferred: Option<&str>,
    disabled_paths: &[String],
    bundled_cli: impl FnOnce() -> Option<PathBuf>,
    probe: impl FnMut(&Path) -> bool,
) -> Result<(PathBuf, CliSelection), CliLookupError> {
    resolve_cli_with_bundled(preferred, bundled_cli, || {
        resolve_standalone_cli(tool, deadline, preferred, disabled_paths, probe)
    })
}

fn resolve_standalone_cli(
    tool: &str,
    deadline: Option<CommandDeadline>,
    preferred: Option<&str>,
    disabled_paths: &[String],
    mut probe: impl FnMut(&Path) -> bool,
) -> Result<(PathBuf, CliSelection), CliLookupError> {
    let disabled: Vec<_> = disabled_paths
        .iter()
        .flat_map(|entry| {
            let path = PathBuf::from(entry);
            [std::fs::canonicalize(&path).ok(), Some(path)]
                .into_iter()
                .flatten()
        })
        .collect();
    if let Some(path) = preferred.map(PathBuf::from) {
        // 设置文件里的路径也要重新核对：不是扫描得到的入口就不运行。
        if is_discovered_tool_launcher(tool, &path)
            && !disabled.contains(&path)
            && !std::fs::canonicalize(&path).is_ok_and(|real| disabled.contains(&real))
            && probe(&path)
        {
            return Ok((path, CliSelection::Explicit));
        }
    }
    locate_enabled_tool(tool, deadline, &disabled, probe)
        .map(|path| (path, CliSelection::Automatic))
}

pub(crate) fn run_detected_tool_command_with_timeout(
    tool: &str,
    args: &[&str],
    timeout: Option<std::time::Duration>,
    extra_env: &[(&str, String)],
    working_dir: &Path,
) -> Result<std::process::Output, String> {
    if known_tool(tool).is_none() {
        return Err(format!("Unsupported tool: {tool}"));
    }
    if args.iter().any(|arg| !is_safe_tool_command_arg(arg)) {
        return Err("Invalid tool command arguments".to_string());
    }
    let agy_config_dir = extra_env
        .iter()
        .find(|(key, _)| tool == "agy" && *key == AGY_CONFIG_DIR_ENV)
        .map(|(_, dir)| dir.as_str());
    if agy_config_dir.is_some_and(|dir| dir.chars().any(char::is_control)) {
        return Err("Invalid Antigravity configuration directory".to_string());
    }

    let deadline = CommandDeadline::from_timeout(timeout);

    #[cfg(target_os = "windows")]
    if let Some(distro) = wsl_distro_for_tool(tool) {
        return run_wsl_tool_command(tool, args, &distro, deadline, extra_env, working_dir);
    }

    #[cfg(target_os = "windows")]
    {
        let tool_path = locate_tool_to_run(tool, deadline, |path| {
            cli_installation_is_runnable(path, deadline)
        })?;
        let dir = tool_path
            .parent()
            .ok_or_else(|| format!("Invalid {tool} executable path"))?;
        let current_path = effective_path_string();
        run_windows_tool_command_capture(
            &tool_path,
            args,
            &format!("{};{current_path}", dir.display()),
            deadline,
            extra_env,
            working_dir,
            agy_config_dir,
        )
    }

    #[cfg(not(target_os = "windows"))]
    {
        use std::process::Stdio;

        let args = configured_tool_args(args, agy_config_dir);
        let args: Vec<_> = args.iter().map(String::as_str).collect();
        let mut cmd = detected_unix_tool_command(tool, &args, deadline)?;
        // stdin 置 null：继承来的终端（`pnpm dev`）会让要确认的 CLI 一直等到超时。
        cmd.current_dir(working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        apply_extra_env(&mut cmd, extra_env);
        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to run {tool}: {e}"))?;
        wait_child_output(child, deadline)
    }
}

/// 只确认能找到工具的默认入口（规则同 [`run_detected_tool_command_with_timeout`]），不运行它。
/// 配置在 WSL 里的工具这里不探测、直接放行，运行时由 WSL 里的 `command -v` 判断。
pub(crate) fn locate_detected_tool(tool: &str, timeout: std::time::Duration) -> Result<(), String> {
    if known_tool(tool).is_none() {
        return Err(format!("Unsupported tool: {tool}"));
    }
    #[cfg(target_os = "windows")]
    if wsl_distro_for_tool(tool).is_some() {
        return Ok(());
    }
    let deadline = CommandDeadline::from_timeout(Some(timeout));
    #[cfg(target_os = "windows")]
    let located = locate_tool_to_run(tool, deadline, |_| true);
    #[cfg(not(target_os = "windows"))]
    let located = locate_cli_for_cc_switch(tool, deadline, |_| true);
    located.map(|_| ())
}

/// 同 [`locate_cli_for_cc_switch`]，只是 Claude Code 没有独立安装时退到 Claude 桌面版自带的
/// `claude.exe`（上游 7ada0cc6，#10352）。`claude` 走到这里的只有插件页，插件在 `~/.claude`
/// 里，桌面版和独立 CLI 共用。不放进 `locate_cli_for_cc_switch`：账号登录、查额度也用它，
/// 那些不该拿桌面版的文件去跑；应用页的检测、升级、卸载同样只管独立安装的 CLI（#8468）。
#[cfg(target_os = "windows")]
fn locate_tool_to_run(
    tool: &str,
    deadline: Option<CommandDeadline>,
    probe: impl FnMut(&Path) -> bool,
) -> Result<std::path::PathBuf, String> {
    locate_cli_for_cc_switch_typed(tool, deadline, probe).or_else(|error| {
        if tool == "claude" && matches!(error, CliLookupError::Missing) {
            crate::claude_desktop_config::bundled_claude_code_cli()
                .ok_or_else(|| error.into_message(tool))
        } else {
            Err(error.into_message(tool))
        }
    })
}

/// 按已知路径运行一个程序并收集输出（固定参数、空 stdin、超时后连子进程一起结束），
/// 不做工具定位：给「不在 PATH 上、但知道装在哪」的兜底用，比如 Codex 桌面版自带的 CLI。
pub(crate) fn run_program_with_timeout(
    program: &Path,
    args: &[&str],
    timeout: std::time::Duration,
    working_dir: &Path,
) -> Result<std::process::Output, String> {
    use std::process::{Command, Stdio};

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    isolate_child_process_group(&mut cmd);
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to run {}: {e}", program.display()))?;
    wait_child_output(child, CommandDeadline::from_timeout(Some(timeout)))
}

/// 构造运行本机工具默认入口的命令（定位规则和 PATH 补全同 [`run_detected_tool_command_with_timeout`]），
/// 不设 stdio、不等待：给要自己管子进程的调用方用（比如长时间运行、要往 stdin 写东西的登录）。
/// `timeout` 只约束定位工具这一步。工具配置在 WSL 里时报错。
pub(crate) fn detected_tool_command(
    tool: &str,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<std::process::Command, String> {
    if known_tool(tool).is_none() {
        return Err(format!("Unsupported tool: {tool}"));
    }
    let deadline = CommandDeadline::from_timeout(Some(timeout));

    #[cfg(target_os = "windows")]
    if wsl_distro_for_tool(tool).is_some() {
        return Err(format!(
            "{tool} runs in WSL; this action needs it on Windows"
        ));
    }

    #[cfg(target_os = "windows")]
    {
        let tool_path = locate_cli_for_cc_switch(tool, deadline, |path| {
            cli_installation_is_runnable(path, deadline)
        })?;
        let dir = tool_path
            .parent()
            .ok_or_else(|| format!("Invalid {tool} executable path"))?;
        let new_path = format!("{};{}", dir.display(), effective_path_string());
        Ok(build_windows_tool_command(&tool_path, args, &new_path))
    }

    #[cfg(not(target_os = "windows"))]
    detected_unix_tool_command(tool, args, deadline)
}

/// 非 Windows 上运行本机工具默认入口的命令：PATH 取「工具目录 + 登录 shell PATH + 继承 PATH」，
/// 并补齐登录 shell 里的 Vite+ / XDG 目录变量（#9960）。服务进程继承的常是窄 PATH，npm 装的
/// CLI 是 `#!/usr/bin/env node` 脚本，node 常不在工具自己的目录里，只补工具目录会 exit 127（#8653）。
#[cfg(not(target_os = "windows"))]
fn detected_unix_tool_command(
    tool: &str,
    args: &[&str],
    deadline: Option<CommandDeadline>,
) -> Result<std::process::Command, String> {
    let tool_path = locate_cli_for_cc_switch(tool, deadline, |path| {
        cli_installation_is_runnable(path, deadline)
    })?;
    let dir = tool_path
        .parent()
        .ok_or_else(|| format!("Invalid {tool} executable path"))?;
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let login_env = login_shell_env(deadline);
    let path = match login_env.as_ref().and_then(|env| env.path.as_deref()) {
        Some(login_path) => merge_path_segments(login_path, &inherited.to_string_lossy()).into(),
        None => inherited,
    };
    let mut cmd = std::process::Command::new(&tool_path);
    cmd.args(args)
        .env("PATH", prepend_search_dir_to_path(dir, &path));
    if let Some(env) = login_env {
        apply_login_shell_vars(&mut cmd, &env.vars);
    }
    // Volta 的入口要按 VOLTA_HOME 找真身，服务进程里常常没有这个变量。
    if verified_volta_manager(&tool_path).is_some() {
        let root = effective_volta_home().ok_or("Cannot verify the configured Volta home")?;
        cmd.env("VOLTA_HOME", root);
    }
    isolate_child_process_group(&mut cmd);
    Ok(cmd)
}

/// 这个工具的配置目录是不是指向 WSL（只有 Windows 上会是）。
pub(crate) fn tool_runs_in_wsl(tool: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        wsl_distro_for_tool(tool).is_some()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = tool;
        false
    }
}

#[cfg(target_os = "windows")]
fn run_windows_tool_command_capture(
    tool_path: &Path,
    args: &[&str],
    new_path: &str,
    deadline: Option<CommandDeadline>,
    extra_env: &[(&str, String)],
    working_dir: &Path,
    agy_config_dir: Option<&str>,
) -> Result<std::process::Output, String> {
    use std::process::Stdio;

    let args = configured_tool_args(args, agy_config_dir);
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let mut cmd = if agy_config_dir.is_some() {
        // 让 std::process 负责 .cmd/.bat 参数转义，不经过 CALL 的二次展开。
        // 去掉规范化路径的前缀，cmd.exe 无法执行带 \\?\ 前缀的批处理文件。
        let mut cmd = std::process::Command::new(windows_shell_compatible_path(tool_path));
        cmd.args(&args)
            .env("PATH", new_path)
            .creation_flags(CREATE_NO_WINDOW);
        cmd
    } else {
        build_windows_tool_command(tool_path, &args, new_path)
    };
    apply_extra_env(&mut cmd, extra_env);
    cmd.current_dir(working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to run tool: {e}"))?;
    wait_child_output(child, deadline)
}

#[cfg(any(target_os = "windows", test))]
fn wsl_tool_invocation(tool: &str, args: &[&str], agy_config_dir: bool) -> String {
    let directory_arg = if agy_config_dir {
        format!(" --gemini_dir=\"${AGY_CONFIG_DIR_ENV}\"")
    } else {
        String::new()
    };
    format!("{tool}{directory_arg} {}", args.join(" "))
        .trim_end()
        .to_string()
}

#[cfg(any(target_os = "windows", test))]
fn build_wsl_tool_command(
    tool: &str,
    args: &[&str],
    deadline: Option<CommandDeadline>,
    agy_config_dir: bool,
) -> Result<String, String> {
    let invocation = shell_single_quote(&wsl_tool_invocation(tool, args, agy_config_dir));
    let command = format!(
        "for flag in -lic -lc -c; do if \"${{SHELL:-sh}}\" \"$flag\" 'command -v {tool}' >/dev/null 2>&1; then exec \"${{SHELL:-sh}}\" \"$flag\" {invocation}; fi; done; exit 127"
    );

    let Some(deadline) = deadline else {
        return Ok(command);
    };
    let remaining = deadline.remaining()?;
    let timeout_arg = format!("{:.3}s", remaining.as_secs_f64());
    Ok(format!(
        "command -v timeout >/dev/null 2>&1 || {{ echo 'timeout is required for bounded CLI execution' >&2; exit 127; }}; exec timeout --signal=TERM --kill-after=1s {timeout_arg} sh -c {}",
        shell_single_quote(&command)
    ))
}

/// `wsl.exe` 的参数。必须用 `--exec`：`--` 会把后面整行先交给发行版默认 shell 的
/// `$SHELL -c` 解析一遍，`command` 里只在内层定义的 `$flag` 被提前展开成空串，恒定退出 127（#10371）。
/// 默认 shell 本来就不是以登录方式跑的，`$SHELL` 由 WSL 设好，rc 文件由 `command` 里的 `-lic` 读，
/// 去掉这一层不影响找工具。
#[cfg(any(target_os = "windows", test))]
fn wsl_tool_args(
    distro: &str,
    linux_working_dir: &str,
    env_argv: &[String],
    command: &str,
) -> Vec<String> {
    let mut args: Vec<String> = ["-d", distro, "--cd", linux_working_dir, "--exec"]
        .map(String::from)
        .into();
    if !env_argv.is_empty() {
        args.push("env".to_string());
        args.extend_from_slice(env_argv);
    }
    args.extend(["sh", "-c", command].map(String::from));
    args
}

/// 工具的配置目录在 WSL 里时，在那个发行版里直接执行 `argv`：不经过登录 shell、不读 rc 文件，
/// 给只用系统命令、要尽快返回的查询用（上游 `tool_process.rs` 的同名函数）。
#[cfg(target_os = "windows")]
pub(crate) fn run_in_tool_wsl_distro(
    tool: &str,
    argv: &[&str],
    timeout: std::time::Duration,
) -> Result<std::process::Output, String> {
    let distro = wsl_distro_for_tool(tool).ok_or_else(|| format!("{tool} does not run in WSL"))?;
    if !is_valid_wsl_distro_name(&distro) {
        return Err(format!("[WSL:{distro}] invalid distro name"));
    }
    run_wsl_exe(
        tool,
        &distro,
        &wsl_exec_args(&distro, argv),
        CommandDeadline::from_timeout(Some(timeout)),
    )
}

#[cfg(any(target_os = "windows", test))]
fn wsl_exec_args(distro: &str, argv: &[&str]) -> Vec<String> {
    ["-d", distro, "--cd", "/", "--exec"]
        .iter()
        .chain(argv)
        .map(|arg| arg.to_string())
        .collect()
}

#[cfg(target_os = "windows")]
fn run_wsl_exe(
    tool: &str,
    distro: &str,
    args: &[String],
    deadline: Option<CommandDeadline>,
) -> Result<std::process::Output, String> {
    use std::process::{Command, Stdio};

    let child = Command::new("wsl.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("[WSL:{distro}] failed to run {tool}: {e}"))?;
    wait_child_output(child, deadline).map_err(|e| {
        if e.starts_with("Command timed out") {
            format!("[WSL:{distro}] {e}")
        } else {
            e
        }
    })
}

#[cfg(target_os = "windows")]
fn run_wsl_tool_command(
    tool: &str,
    args: &[&str],
    distro: &str,
    deadline: Option<CommandDeadline>,
    extra_env: &[(&str, String)],
    working_dir: &Path,
) -> Result<std::process::Output, String> {
    if !is_valid_wsl_distro_name(distro) {
        return Err(format!("[WSL:{distro}] invalid distro name"));
    }

    let has_config_dir =
        tool == "agy" && extra_env.iter().any(|(key, _)| *key == AGY_CONFIG_DIR_ENV);
    let command = build_wsl_tool_command(tool, args, deadline, has_config_dir)?;
    let linux_working_dir = wsl_unc_path_to_linux(working_dir)
        .ok_or_else(|| format!("[WSL:{distro}] invalid working directory"))?;
    let env_argv = build_wsl_env_argv(extra_env).map_err(|e| format!("[WSL:{distro}] {e}"))?;

    let args = wsl_tool_args(distro, &linux_working_dir, &env_argv, &command);
    let output = run_wsl_exe(tool, distro, &args, deadline)?;
    if output.status.code() == Some(124) {
        return Err(format!(
            "[WSL:{distro}] {}",
            deadline
                .map(CommandDeadline::timeout_error)
                .unwrap_or_else(|| "Command timed out".to_string())
        ));
    }
    Ok(output)
}

#[cfg(target_os = "windows")]
fn build_wsl_env_argv(extra_env: &[(&str, String)]) -> Result<Vec<String>, String> {
    let mut env_argv = Vec::new();
    for (key, value) in extra_env {
        if key.is_empty()
            || key.contains('=')
            || key.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(format!("invalid env for {key}"));
        }

        // 配置目录类的变量是 Windows 侧的 `\\wsl$\…` 路径，进发行版前换成 Linux 路径；
        // 换不了（不是 WSL 路径）就不传，让工具用它自己的默认目录。
        let linux_value = if matches!(
            *key,
            "OPENCODE_CONFIG_DIR"
                | "CODEX_HOME"
                | "CLAUDE_CONFIG_DIR"
                | "GROK_HOME"
                | "MINIMAX_DATA_DIR"
                | AGY_CONFIG_DIR_ENV
                | "OPENCLAW_STATE_DIR"
                | "OPENCLAW_CONFIG_PATH"
                | "PI_CODING_AGENT_DIR"
        ) {
            let Some(value) = wsl_unc_path_to_linux(Path::new(value)) else {
                continue;
            };
            value
        } else {
            value.clone()
        };
        if linux_value.chars().any(char::is_control) {
            return Err(format!("invalid env for {key}"));
        }
        env_argv.push(format!("{key}={linux_value}"));
    }
    Ok(env_argv)
}

fn apply_extra_env(cmd: &mut std::process::Command, extra_env: &[(&str, String)]) {
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
}

/// Convert `\\wsl$\Distro\home\user\...` / `\\wsl.localhost\...` to a Linux path.
#[cfg(target_os = "windows")]
fn wsl_unc_path_to_linux(path: &Path) -> Option<String> {
    use std::path::{Component, Prefix};

    let mut components = path.components();
    let Component::Prefix(prefix) = components.next()? else {
        return None;
    };
    match prefix.kind() {
        Prefix::UNC(server, _share) | Prefix::VerbatimUNC(server, _share) => {
            let server_name = server.to_string_lossy();
            if !(server_name.eq_ignore_ascii_case("wsl$")
                || server_name.eq_ignore_ascii_case("wsl.localhost"))
            {
                return None;
            }
        }
        _ => return None,
    }

    let mut linux = String::new();
    for component in components {
        match component {
            Component::RootDir => {}
            Component::Normal(part) => {
                linux.push('/');
                linux.push_str(&part.to_string_lossy());
            }
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => return None,
        }
    }
    if linux.is_empty() {
        None
    } else {
        Some(linux)
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    use std::path::{Path, PathBuf};

    #[cfg(unix)]
    #[test]
    #[serial_test::serial]
    fn manager_metadata_queries_run_outside_the_launch_project() {
        use std::os::unix::fs::PermissionsExt;
        let home = crate::test_support::TestHome::new();
        let bin = home.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        for manager in ["npm", "pnpm", "yarn", "bun"] {
            let executable = bin.join(manager);
            std::fs::write(&executable, "#!/bin/sh\n/bin/pwd -P\n").unwrap();
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let expected = crate::config::get_home_dir().canonicalize().unwrap();
        assert_ne!(
            std::env::current_dir().unwrap().canonicalize().unwrap(),
            expected
        );
        for query in [
            "npm",
            "pnpm",
            "pnpm-version",
            "npm-prefix",
            "bun-bin",
            "yarn",
            "yarn-bin",
            "yarn-dir",
        ] {
            let cwd = manager_query(bin.to_str().unwrap(), &[], query, true).unwrap();
            assert_eq!(std::path::Path::new(cwd.trim()), expected, "{query}");
        }
    }

    #[test]
    fn installer_binding_keeps_arguments_and_rejects_other_managers() {
        assert_eq!(
            bind_install_executable(
                "npm install -g @openai/codex@latest",
                "npm",
                r#""C:\node tools\npm.cmd""#
            )
            .unwrap(),
            r#""C:\node tools\npm.cmd" install -g @openai/codex@latest"#
        );
        assert!(bind_install_executable("npm-extra install x", "npm", "npm.cmd").is_err());
        assert!(bind_install_executable("yarn global add x", "npm", "npm.cmd").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn confirmed_homebrew_update_cannot_change_destination_or_command() {
        let dir = tempfile::tempdir().unwrap();
        let brew = dir.path().join("bin/brew");
        std::fs::create_dir_all(brew.parent().unwrap()).unwrap();
        std::fs::write(&brew, "").unwrap();
        let install = ToolInstallation {
            path: dir.path().join("bin/claude").display().to_string(),
            version: Some("2.1.323".into()),
            runnable: true,
            error: None,
            source: "homebrew".into(),
            is_path_default: false,
            real: dir.path().join("Caskroom/claude-code/2.1.323/claude"),
            exited_with_error: false,
        };
        let plan = plan_selected_tool_update("claude", &install).unwrap();
        assert_eq!(plan.source, "homebrew");
        assert!(plan.command.contains("upgrade --cask 'claude-code'"));
        assert!(
            matching_tool_update_plan("claude", std::slice::from_ref(&install), &plan).is_some()
        );

        let mut altered = plan.clone();
        altered.command.push_str(" && another-command");
        assert!(
            matching_tool_update_plan("claude", std::slice::from_ref(&install), &altered).is_none()
        );
        altered = plan;
        altered.real_path = "/elsewhere/claude".into();
        assert!(matching_tool_update_plan("claude", &[install], &altered).is_none());
    }

    /// 上一条的全平台版：前端传回来的计划里，路径、真身、命令、版本任何一项和后端
    /// 重新扫描、重新生成的不一致，都不执行。
    #[test]
    #[serial_test::serial]
    fn tampered_update_plans_never_match_the_scanned_installation() {
        let _home = crate::test_support::TestHome::new();
        let (_dir, root, entry) = mcode_custom_install("mcode", McodeLayout::NATIVE);
        write_mcode_receipt(&root, "minimax-code", "npm-prefix", &root, false);
        let installs = [ToolInstallation {
            path: entry.clone(),
            version: Some("0.5.3".to_string()),
            runnable: true,
            error: None,
            exited_with_error: false,
            source: infer_install_source(Path::new(&entry)).to_string(),
            is_path_default: false,
            real: PathBuf::from(&entry),
        }];
        let plan = plan_selected_tool_update("mcode", &installs[0]).unwrap();
        assert_eq!(
            matching_tool_update_plan("mcode", &installs, &plan),
            Some(plan.clone())
        );

        let elsewhere = format!("{entry}-elsewhere");
        for altered in [
            ToolUpdatePlan {
                path: elsewhere.clone(),
                ..plan.clone()
            },
            ToolUpdatePlan {
                real_path: elsewhere,
                ..plan.clone()
            },
            ToolUpdatePlan {
                command: format!("{} && another-command", plan.command),
                ..plan.clone()
            },
            ToolUpdatePlan {
                version: Some("0.0.1".into()),
                ..plan.clone()
            },
            ToolUpdatePlan {
                target_version: Some("1.0.0 & another-command".into()),
                ..plan.clone()
            },
        ] {
            assert_eq!(
                matching_tool_update_plan("mcode", &installs, &altered),
                None,
                "{altered:?}"
            );
        }
        // 副本已经不在扫描结果里：不退到另一处安装。
        assert_eq!(matching_tool_update_plan("mcode", &[], &plan), None);
    }

    /// 不在扫描结果里的路径查不到升级计划，也不会被拿去探测版本。
    #[tokio::test]
    #[serial_test::serial]
    async fn installation_updates_ignore_paths_outside_discovery() {
        let _home = crate::test_support::TestHome::new();
        let dir = tempfile::tempdir().unwrap();
        let launcher = dir.path().join("codex");
        std::fs::write(&launcher, b"unsupported launcher").unwrap();
        let updates = get_tool_installation_updates("codex".into(), Some(launcher), Some(false))
            .await
            .unwrap();
        assert!(updates.is_empty());
        assert!(
            get_tool_installation_updates("not-a-tool".into(), None, Some(false))
                .await
                .is_err()
        );
    }

    /// 参数和动作对不上时，在扫描和执行之前就拒绝。这里只放一定会被拒绝的组合。
    #[tokio::test]
    #[serial_test::serial]
    async fn lifecycle_rejects_mismatched_plans_and_methods_before_running() {
        let _home = crate::test_support::TestHome::new();
        let update_plan = || ToolUpdatePlan {
            tool: "codex".into(),
            path: "/elsewhere/codex".into(),
            real_path: "/elsewhere/codex".into(),
            version: None,
            target_version: None,
            source: "curl".into(),
            command: "another-command".into(),
        };
        let uninstall_plan = || ToolUninstallPlan {
            tool: "codex".into(),
            path: "/elsewhere/codex".into(),
            real_path: "/elsewhere/codex".into(),
            command: "another-command".into(),
            native: false,
            wsl_distro: None,
        };
        let cases = [
            // 计划是给另一个工具的
            (
                "update",
                ToolLifecycleOptions {
                    update_plan: Some(update_plan()),
                    ..Default::default()
                },
                "The update plan does not match the selected tool.",
            ),
            (
                "uninstall",
                ToolLifecycleOptions {
                    uninstall_plan: Some(uninstall_plan()),
                    ..Default::default()
                },
                "The uninstall plan does not match the selected tool.",
            ),
            // 没有计划就不卸载；升级计划不能当卸载计划用
            (
                "uninstall",
                ToolLifecycleOptions::default(),
                "Preview the uninstall plan before confirming.",
            ),
            (
                "uninstall",
                ToolLifecycleOptions {
                    uninstall_plan: Some(uninstall_plan()),
                    update_plan: Some(update_plan()),
                    ..Default::default()
                },
                "Uninstall requires only an uninstall plan.",
            ),
            // 确认码只用于单个升级
            (
                "install",
                ToolLifecycleOptions {
                    confirmed_update: Some("token".into()),
                    ..Default::default()
                },
                "Update confirmation must match one requested update.",
            ),
            // 安装渠道只用于安装，不能和计划混用
            (
                "update",
                ToolLifecycleOptions {
                    install_method: Some(InstallMethod::Npm),
                    ..Default::default()
                },
                "Select one app and one installation method.",
            ),
            (
                "install",
                ToolLifecycleOptions {
                    install_method: Some(InstallMethod::Npm),
                    update_plan: Some(update_plan()),
                    ..Default::default()
                },
                "Select one app and one installation method.",
            ),
        ];
        for (action, options, expected) in cases {
            assert_eq!(
                run_tool_lifecycle_action(vec!["claude".into()], action.into(), options)
                    .await
                    .unwrap_err(),
                expected,
                "{action}"
            );
        }
        // DeepSeek Harness 没有 Yarn 渠道，任何平台都拼不出命令。
        assert!(run_tool_lifecycle_action(
            vec!["dsh".into()],
            "install".into(),
            ToolLifecycleOptions {
                install_method: Some(InstallMethod::Yarn),
                ..Default::default()
            },
        )
        .await
        .is_err());
    }

    /// 前端「应用」页的工具表（`TOOL_NAMES` / `TOOL_DISPLAY_NAMES`）对照
    /// `tests/config/tools.json`，这份文件由这里从 [`TOOLS`] 生成。改了 `TOOLS` 后用
    /// `CC_SWITCH_UPDATE_GOLDEN=1 cargo test tools_match_shared_fixture` 重新生成。
    #[test]
    fn tools_match_shared_fixture() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/config/tools.json");
        let tools: serde_json::Map<String, serde_json::Value> = TOOLS
            .iter()
            .map(|tool| (tool.id.to_string(), tool.display_name.into()))
            .collect();
        let expected = serde_json::to_string_pretty(&tools).unwrap() + "\n";
        if std::env::var_os("CC_SWITCH_UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &expected).unwrap();
        }
        // Windows 上 git 可能把夹具检出成 CRLF，与 appSpecs.json 一样按 LF 比。
        let actual = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(
            actual, expected,
            "tests/config/tools.json 和 TOOLS 不一致；确认改动后用 CC_SWITCH_UPDATE_GOLDEN=1 重新生成，再同步前端 TOOL_DISPLAY_NAMES"
        );
    }

    #[tokio::test]
    async fn lifecycle_coordinator_serializes_writes_and_rejects_duplicate_tools() {
        let coordinator = Arc::new(ToolLifecycleCoordinator::default());
        let output_dir = tempfile::tempdir().unwrap();
        let output = output_dir.path().join("installed.txt");
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = std::sync::mpsc::channel();
        let first = {
            let coordinator = coordinator.clone();
            let output = output.clone();
            tokio::spawn(async move {
                coordinator
                    .run(vec!["codex"], move |_| {
                        started_tx.send(()).unwrap();
                        finish_rx.recv().unwrap();
                        std::fs::write(output, "codex").unwrap();
                        Ok(())
                    })
                    .await
            })
        };
        started_rx.await.unwrap();

        // 独立调用者（例如重挂后的页面）不能重复启动正在执行的工具。
        assert_eq!(
            coordinator
                .run(vec!["codex"], |_| panic!("duplicate must not execute"))
                .await
                .unwrap_err(),
            "TOOL_ACTION_IN_PROGRESS"
        );
        // 批次部分取锁失败时，已取得的其他工具锁也必须释放。
        assert!(coordinator
            .run(vec!["claude", "codex"], |_| panic!(
                "batch must not execute"
            ))
            .await
            .is_err());

        let second_output = output.clone();
        let second = coordinator.run(vec!["claude"], move |_| {
            assert_eq!(std::fs::read_to_string(&second_output).unwrap(), "codex");
            std::fs::write(second_output, "codex,claude").unwrap();
            Ok(())
        });
        tokio::pin!(second);
        assert!(futures::poll!(second.as_mut()).is_pending());
        assert!(!output.exists(), "first write has not finished yet");
        assert_eq!(
            coordinator
                .run(vec!["claude"], |_| panic!(
                    "queued duplicate must not execute"
                ))
                .await
                .unwrap_err(),
            "TOOL_ACTION_IN_PROGRESS"
        );

        finish_tx.send(()).unwrap();
        first.await.unwrap().unwrap();
        second.await.unwrap();
        assert_eq!(std::fs::read_to_string(output).unwrap(), "codex,claude");
    }

    #[tokio::test]
    async fn lifecycle_coordinator_reports_queue_only_while_waiting() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let coordinator = Arc::new(ToolLifecycleCoordinator::default());
        let queued = Arc::new(AtomicUsize::new(0));
        let notice = |count: &Arc<AtomicUsize>| {
            let count = count.clone();
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            }
        };

        // 没有别的写入在跑时直接执行，不显示排队
        coordinator
            .run_with_queue_notice(vec!["codex"], notice(&queued), |_| Ok(()))
            .await
            .unwrap();
        assert_eq!(queued.load(Ordering::SeqCst), 0);

        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = std::sync::mpsc::channel::<()>();
        let first = {
            let coordinator = coordinator.clone();
            tokio::spawn(async move {
                coordinator
                    .run(vec!["codex"], move |_| {
                        started_tx.send(()).unwrap();
                        finish_rx.recv().unwrap();
                        Ok(())
                    })
                    .await
            })
        };
        started_rx.await.unwrap();
        let second = coordinator.run_with_queue_notice(vec!["claude"], notice(&queued), |_| Ok(()));
        tokio::pin!(second);
        assert!(futures::poll!(second.as_mut()).is_pending());
        assert_eq!(queued.load(Ordering::SeqCst), 1);

        finish_tx.send(()).unwrap();
        first.await.unwrap().unwrap();
        second.await.unwrap();
        assert_eq!(queued.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn lifecycle_coordinator_keeps_running_locks_when_caller_is_cancelled() {
        let coordinator = Arc::new(ToolLifecycleCoordinator::default());
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = std::sync::mpsc::channel();
        let first = {
            let coordinator = coordinator.clone();
            tokio::spawn(async move {
                coordinator
                    .run(vec!["codex"], move |_| {
                        started_tx.send(()).unwrap();
                        finish_rx.recv().unwrap();
                        Ok(())
                    })
                    .await
            })
        };
        started_rx.await.unwrap();
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        assert!(coordinator
            .run(vec!["codex"], |_| panic!(
                "running duplicate must not execute"
            ))
            .await
            .is_err());

        {
            let cancelled = coordinator.run(vec!["claude"], |_| {
                panic!("cancelled queued operation must not execute")
            });
            tokio::pin!(cancelled);
            assert!(futures::poll!(cancelled.as_mut()).is_pending());
        }
        // 尚未开始的排队请求取消后可以重试，但仍须等待正在运行的子任务退出。
        let retry = coordinator.run(vec!["claude"], |_| Ok(()));
        tokio::pin!(retry);
        assert!(futures::poll!(retry.as_mut()).is_pending());
        finish_tx.send(()).unwrap();
        retry.await.unwrap();
        coordinator.run(vec!["codex"], |_| Ok(())).await.unwrap();
    }

    #[tokio::test]
    async fn lifecycle_coordinator_releases_locks_after_error_or_panic() {
        let coordinator = ToolLifecycleCoordinator::default();
        assert_eq!(
            coordinator
                .run(vec!["claude"], |_| Err("installer failed".to_string()))
                .await,
            Err("installer failed".to_string())
        );
        coordinator.run(vec!["claude"], |_| Ok(())).await.unwrap();
        assert!(coordinator
            .run(vec!["claude"], |_| panic!("installer panicked"))
            .await
            .unwrap_err()
            .contains("tool lifecycle task join error"));
        coordinator.run(vec!["claude"], |_| Ok(())).await.unwrap();
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn preferred_cli_rejects_launchers_outside_discovery() {
        let _home = crate::test_support::TestHome::new();
        let dir = tempfile::tempdir().unwrap();
        for tool in ["codex", "claude"] {
            assert!(supports_cli_preference(tool));
            let launcher = dir.path().join(tool);
            std::fs::write(&launcher, b"unsupported launcher").unwrap();
            let error = set_preferred_tool_installation(
                tool.into(),
                Some(launcher.to_str().unwrap().into()),
                Some(false),
            )
            .await
            .unwrap_err();
            assert_eq!(error, "The selected CLI is no longer available.");
            // 拒绝之后设置里什么都没留下。
            let (preferred, disabled) = crate::settings::cli_installation_policy(tool);
            assert!(preferred.is_none() && disabled.is_empty(), "{tool}");
        }
        for tool in [
            "gemini",
            "hermes",
            "kimi",
            "dsh",
            "omp",
            "copilot",
            "codebuddy",
            "step",
        ] {
            assert!(!supports_cli_preference(tool), "{tool}");
        }
        let launcher = dir.path().join("dsh");
        std::fs::write(&launcher, b"unsupported launcher").unwrap();
        let error = set_preferred_tool_installation(
            "dsh".into(),
            Some(launcher.to_str().unwrap().into()),
            Some(false),
        )
        .await
        .unwrap_err();
        assert_eq!(error, "This environment does not support a CLI preference.");
    }

    #[cfg(unix)]
    #[tokio::test]
    #[serial_test::serial]
    async fn antigravity_model_discovery_respects_disabled_cli_installations() {
        use std::os::unix::fs::PermissionsExt;
        let home = crate::test_support::TestHome::new();
        let cli = home.path().join(".local/bin/agy");
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        let marker = home.path().join("model-command-ran");
        std::fs::write(&cli, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let installs =
            serde_json::to_value(tool_discovery::list_tool_install_locations("agy").0).unwrap();
        assert!(installs
            .as_array()
            .unwrap()
            .iter()
            .any(|install| install["path"].as_str() == cli.to_str()));
        for install in installs.as_array().unwrap() {
            crate::settings::set_cli_installation_policy(
                "agy".into(),
                Some(install["path"].as_str().unwrap().into()),
                Some(false),
            )
            .unwrap();
        }
        assert!(
            crate::commands::model_fetch::get_agy_models_internal(None, None)
                .await
                .is_err()
        );
        assert!(!marker.exists());
    }

    #[test]
    fn bundled_cli_is_selectable_and_replaces_disabled_standalone_cli() {
        let bundled = || Some(PathBuf::from("/official/codex"));
        let standalone = || Ok((PathBuf::from("/standalone/codex"), CliSelection::Automatic));
        assert!(matches!(
            resolve_cli_with_bundled(None, bundled, standalone),
            Ok((path, CliSelection::Automatic)) if path == Path::new("/standalone/codex")
        ));
        assert!(matches!(
            resolve_cli_with_bundled(Some(BUNDLED_CLI_PREFERENCE), bundled, || panic!("explicit bundled choice must skip standalone lookup")),
            Ok((path, CliSelection::Explicit)) if path == Path::new("/official/codex")
        ));
        assert!(matches!(
            resolve_cli_with_bundled(None, bundled, || Err(CliLookupError::Disabled)),
            Ok((path, CliSelection::Bundled)) if path == Path::new("/official/codex")
        ));
        assert!(matches!(
            resolve_cli_with_bundled(None, || None, || Err(CliLookupError::Disabled)),
            Err(CliLookupError::Disabled)
        ));
        assert!(matches!(
            resolve_cli_with_bundled(Some(BUNDLED_CLI_PREFERENCE), || None, standalone),
            Ok((_, CliSelection::Automatic))
        ));
    }

    #[test]
    fn npm_channel_version_matches_script_allowlist_support() {
        assert_eq!(npm_supports_script_allowlist("10.9.4"), Some(false));
        assert_eq!(npm_supports_script_allowlist("11.15.0"), Some(false));
        assert_eq!(npm_supports_script_allowlist("11.16.0\n"), Some(true));
        assert_eq!(npm_supports_script_allowlist("12.0.0"), Some(true));
        assert_eq!(npm_supports_script_allowlist("unknown"), None);
    }

    #[test]
    fn yarn_global_installs_require_classic() {
        assert!(is_yarn_classic("1.22.22\n"));
        for version in ["2.0.0", "4.5.1", "unknown", ""] {
            assert!(!is_yarn_classic(version));
        }
    }

    #[test]
    fn direct_install_commands_match_the_selected_app_and_platform() {
        assert_eq!(
            app_install_command("codex", InstallMethod::Homebrew, "macos"),
            Ok("brew install --cask codex")
        );
        assert_eq!(
            app_install_command("opencode", InstallMethod::Homebrew, "linux"),
            Ok("brew install anomalyco/tap/opencode-v2")
        );
        assert!(app_install_command("codex", InstallMethod::Curl, "linux")
            .unwrap()
            .contains("https://chatgpt.com/codex/install.sh"));
        for (app, command) in [
            ("codex", "brew install --cask codex"),
            ("claude", "brew install --cask claude-code"),
        ] {
            assert_eq!(
                app_install_command(app, InstallMethod::Homebrew, "linux"),
                Ok(command)
            );
            assert!(app_install_command(app, InstallMethod::Homebrew, "windows").is_err());
        }
        assert!(app_install_command("codex", InstallMethod::Curl, "windows").is_err());
        assert_eq!(
            app_install_command("codebuddy", InstallMethod::Npm, "windows"),
            Ok("npm install -g @tencent-ai/codebuddy-code")
        );
        assert_eq!(
            app_install_command("codebuddy", InstallMethod::Pnpm, "linux"),
            Ok("pnpm add -g @tencent-ai/codebuddy-code")
        );
        assert_eq!(
            app_install_command("claude", InstallMethod::PnpmBuild, "windows"),
            Ok("pnpm add -g --allow-build=@anthropic-ai/claude-code @anthropic-ai/claude-code@latest")
        );
        assert_eq!(
            app_install_command("codex", InstallMethod::Pnpm, "windows"),
            Ok("pnpm add -g @openai/codex@latest")
        );
        assert_eq!(
            app_install_command("codex", InstallMethod::Yarn, "macos"),
            Ok("yarn global add @openai/codex")
        );
        assert_eq!(
            app_install_command("codex", InstallMethod::Bun, "linux"),
            Ok("bun install -g @openai/codex@latest")
        );
        assert_eq!(
            app_install_command("openclaw", InstallMethod::PnpmBuild, "windows"),
            Ok("pnpm add -g --allow-build=openclaw openclaw@latest")
        );
        assert_eq!(
            app_install_command("agy", InstallMethod::Homebrew, "macos"),
            Ok("brew install --cask antigravity-cli")
        );
        assert!(app_install_command("agy", InstallMethod::Homebrew, "linux").is_err());
        assert_eq!(
            app_install_command("omp", InstallMethod::Homebrew, "linux"),
            Ok("brew install can1357/tap/omp")
        );
        assert_eq!(
            app_install_command("copilot", InstallMethod::Homebrew, "macos"),
            Ok("brew install --cask copilot-cli")
        );
        assert!(app_install_command("copilot", InstallMethod::Homebrew, "linux").is_err());
        for method in [
            InstallMethod::NpmLegacy,
            InstallMethod::NpmModern,
            InstallMethod::Bun,
            InstallMethod::PnpmBuild,
            InstallMethod::Yarn,
        ] {
            let cmd = app_install_command("opencode", method, "windows")
                .expect("opencode v2 package manager should be available on windows");
            assert!(cmd.contains("@opencode/cli"));
        }
        for method in [
            InstallMethod::Npm,
            InstallMethod::Curl,
            InstallMethod::Homebrew,
        ] {
            assert!(app_install_command("opencode", method, "windows").is_err());
        }
        assert!(!pnpm_supports_allow_build("10.3.0"));
        assert!(pnpm_supports_allow_build("10.4.0"));
        assert!(app_install_command("workbuddy", InstallMethod::Homebrew, "macos").is_err());
        for platform in ["macos", "linux", "windows"] {
            assert!(app_install_command("dsh", InstallMethod::Yarn, platform).is_err());
        }
        for platform in ["macos", "linux"] {
            assert_eq!(
                app_install_command("qoder", InstallMethod::Homebrew, platform),
                Ok("brew install --cask qoderai/qoder/qodercli")
            );
            assert!(app_install_command("qodercn", InstallMethod::Homebrew, platform).is_err());
        }
        for (tool, url, package) in [
            ("qoder", "https://qoder.com/install", "@qoder-ai/qodercli"),
            (
                "qodercn",
                "https://qoder.cn/install",
                "@qodercn-ai/qoderclicn",
            ),
        ] {
            for platform in ["macos", "linux"] {
                assert!(app_install_command(tool, InstallMethod::Curl, platform)
                    .unwrap()
                    .contains(url));
            }
            assert!(app_install_command(tool, InstallMethod::Curl, "windows").is_err());
            assert_eq!(
                app_install_command(tool, InstallMethod::Npm, "windows").unwrap(),
                format!("npm install -g {package}@latest")
            );
        }
        for app in WINDOWS_POWERSHELL_APPS {
            let cmd = app_install_command(app, InstallMethod::Powershell, "windows").unwrap();
            assert!(!cmd.is_empty(), "{app}");
            assert!(app_install_command(app, InstallMethod::Powershell, "macos").is_err());
            assert!(app_install_command(app, InstallMethod::Powershell, "linux").is_err());
        }
        for app in ["claude", "qoder", "qodercn"] {
            let cmd = app_install_command(app, InstallMethod::Cmd, "windows").unwrap();
            assert!(cmd.contains("install.cmd"), "{app}");
            assert!(app_install_command(app, InstallMethod::Cmd, "macos").is_err());
            assert!(app_install_command(app, InstallMethod::Cmd, "linux").is_err());
        }
    }

    /// 官方提供 PowerShell 安装脚本的应用。
    const WINDOWS_POWERSHELL_APPS: [&str; 14] = [
        "claude",
        "codebuddy",
        "codex",
        "grok",
        "openclaw",
        "hermes",
        "pi",
        "mcode",
        "kimi",
        "agy",
        "omp",
        "qoder",
        "qodercn",
        "step",
    ];

    #[test]
    fn windows_terminal_install_method_follows_preferred_terminal() {
        for (method, terminal, allowed) in [
            (InstallMethod::Powershell, None, false),
            (InstallMethod::Powershell, Some(""), false),
            (InstallMethod::Powershell, Some("cmd"), false),
            (InstallMethod::Powershell, Some("powershell"), true),
            (InstallMethod::Powershell, Some("wt"), true),
            (InstallMethod::Powershell, Some("unknown"), false),
            (InstallMethod::Cmd, None, true),
            (InstallMethod::Cmd, Some(""), true),
            (InstallMethod::Cmd, Some("cmd"), true),
            (InstallMethod::Cmd, Some("powershell"), false),
            (InstallMethod::Cmd, Some("wt"), true),
            (InstallMethod::Cmd, Some("unknown"), false),
            (InstallMethod::Npm, None, true),
            (InstallMethod::Npm, Some(""), true),
            (InstallMethod::Npm, Some("cmd"), true),
            (InstallMethod::Npm, Some("powershell"), true),
            (InstallMethod::Npm, Some("wt"), true),
        ] {
            assert_eq!(
                windows_terminal_method_allowed(method, terminal),
                allowed,
                "{method:?} {terminal:?}"
            );
        }
    }

    #[test]
    fn windows_terminal_install_batches_handle_paths_and_urls() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};

        let decode_ps_script = |batch: &str| {
            let encoded = batch.trim_end().rsplit_once(" -EncodedCommand ").unwrap().1;
            let bytes = STANDARD.decode(encoded).unwrap();
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        };

        let ps_launcher = Path::new(r"\\?\C:\Tools\it's here%20\powershell.exe");
        for app in WINDOWS_POWERSHELL_APPS {
            let cmd = app_install_command(app, InstallMethod::Powershell, "windows").unwrap();
            let batch = windows_powershell_batch(cmd, ps_launcher).unwrap();
            assert!(!batch.contains(r"\\?\"), "{batch}");
            assert!(
                batch.contains(r#""C:\Tools\it's here%%20\powershell.exe""#),
                "{batch}"
            );
            assert!(
                batch.contains(
                    "-NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand "
                ),
                "{batch}"
            );
            assert!(!batch.contains("call "), "{batch}");
            let script = decode_ps_script(&batch);
            assert!(!script.contains("$ErrorActionPreference"), "{script}");
            assert!(
                script.contains("$ProgressPreference = 'SilentlyContinue'"),
                "{script}"
            );
            assert!(script.contains("function global:Read-Host"), "{script}");
            assert!(
                script.contains("Invoke-RestMethod -Uri 'https://"),
                "{script}"
            );
            if app == "grok" {
                assert!(
                    script.contains("' -ErrorAction Stop;")
                        && script.contains(
                            "& 'C:\\Tools\\it''s here%20\\powershell.exe' -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $__cc_switch_ps1"
                        )
                        && script.contains("if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }")
                        && !script.contains("Invoke-Expression"),
                    "{script}"
                );
            } else {
                assert!(
                    script.contains("' -ErrorAction Stop; Invoke-Expression $__cc_switch_script"),
                    "{script}"
                );
            }
        }

        for bad in [
            "irm http://insecure.example/install.ps1 | iex",
            "irm https://example.com/a'b.ps1 | iex",
            "irm https://example.com/a.ps1; calc | iex",
            "curl -fsSL https://example.com/install.sh | bash",
        ] {
            assert!(windows_powershell_batch(bad, ps_launcher).is_err(), "{bad}");
        }

        let curl_launcher = Path::new(r"\\?\C:\Windows\System32\curl%1.exe");
        for app in ["claude", "qoder", "qodercn"] {
            let cmd = app_install_command(app, InstallMethod::Cmd, "windows").unwrap();
            let batch = windows_cmd_batch(cmd, curl_launcher).unwrap();
            assert!(!batch.contains(r"\\?\"), "{batch}");
            assert!(
                batch.contains(r#"cd /d "%~dp0" || exit /b %errorlevel%"#),
                "{batch}"
            );
            assert!(
                batch.contains(r#""C:\Windows\System32\curl%%1.exe" -fsSL "https://"#),
                "{batch}"
            );
            assert!(batch.contains(r#"-o "%~dp0install.cmd""#), "{batch}");
            assert!(batch.ends_with("\"%~dp0install.cmd\"\r\n"), "{batch}");
            assert!(!batch.contains("call "), "{batch}");
        }

        let curl_shim = Path::new(r"\\?\C:\tools\bin%1\curl.cmd");
        let shim_batch = windows_cmd_batch(
            app_install_command("claude", InstallMethod::Cmd, "windows").unwrap(),
            curl_shim,
        )
        .unwrap();
        assert!(shim_batch.contains(r#"call "C:\tools\bin%%%%1\curl.cmd" -fsSL "https://claude.ai/install.cmd" -o "%~dp0install.cmd""#), "{shim_batch}");
        assert!(
            shim_batch.ends_with("\"%~dp0install.cmd\"\r\n"),
            "{shim_batch}"
        );

        for bad in [
            "curl -fsSL http://insecure.example/install.cmd -o install.cmd && install.cmd",
            "curl -fsSL https://example.com/a&b.cmd -o install.cmd && install.cmd",
            "curl -fsSL https://example.com/a%20b.cmd -o install.cmd && install.cmd",
            "powershell -c irm https://example.com/install.ps1",
        ] {
            assert!(windows_cmd_batch(bad, curl_launcher).is_err(), "{bad}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn concurrent_lifecycle_runs_use_independent_scripts() {
        let output_dir = tempfile::tempdir().unwrap();
        let outputs = [
            output_dir.path().join("first.txt"),
            output_dir.path().join("second.txt"),
        ];
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for output in &outputs {
                let barrier = &barrier;
                scope.spawn(move || {
                    let command = format!("@echo off\r\n>\"{}\" echo %~f0\r\n", output.display());
                    barrier.wait();
                    let progress = ToolLifecycleProgress::noop();
                    run_tool_lifecycle_silently(&command, "tool_update", &progress).unwrap();
                });
            }
        });
        let script_paths =
            outputs.map(|output| PathBuf::from(std::fs::read_to_string(output).unwrap().trim()));
        assert_ne!(script_paths[0], script_paths[1]);
        for script_path in script_paths {
            assert!(!script_path.exists(), "temporary script must be cleaned up");
            assert!(
                !script_path.parent().unwrap().exists(),
                "temporary directory must be cleaned up"
            );
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lifecycle_restores_user_path_for_npm_and_its_child() {
        let root = tempfile::tempdir().unwrap();
        let npm_dir = root.path().join("npm 用户 & tools");
        let node_dir = root.path().join("node 用户 tools");
        std::fs::create_dir_all(&npm_dir).unwrap();
        std::fs::create_dir_all(&node_dir).unwrap();
        std::fs::write(
            npm_dir.join("npm.cmd"),
            "@echo off\r\ncmd /D /C cc_switch_lifecycle_test_node.cmd\r\nexit /b %errorlevel%\r\n",
        )
        .unwrap();
        std::fs::write(
            node_dir.join("cc_switch_lifecycle_test_node.cmd"),
            "@echo restored-user-path\r\n@exit /b 0\r\n",
        )
        .unwrap();
        let script = root.path().join("update.bat");
        std::fs::write(&script, "@echo off\r\ncall npm --version\r\n").unwrap();

        // Model an MSI-launched process with only the system directory on PATH.
        // Inject the registry contribution without modifying the real registry
        // or the test runner's process environment.
        let system_path = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let inherited = system_path.to_str().unwrap();
        let user_path = format!("{};{}", npm_dir.display(), node_dir.display());
        let effective = merge_path_segments_win(&[inherited, &user_path]);
        let parent_path = std::env::var_os("PATH");

        let missing = windows_lifecycle_command(&script, inherited)
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(
            !missing.status.success(),
            "npm must be absent on the narrow PATH"
        );

        let restored = windows_lifecycle_command(&script, &effective)
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(restored.status.success(), "{restored:?}");
        assert_eq!(
            decode_command_output(&restored.stdout).trim(),
            "restored-user-path"
        );
        assert_eq!(std::env::var_os("PATH"), parent_path);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lifecycle_runs_script_under_path_with_spaces_and_special_chars() {
        // %TEMP% 继承用户目录名，空格 + 括号会让 `cmd /C "<路径>"` 剥掉引号（#10067）。
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Name With (Space) & 100% ^caret!");
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("tool_install.bat");
        std::fs::write(&script, "@echo off\r\necho lifecycle-ran\r\nexit /b 0\r\n").unwrap();

        let output = windows_lifecycle_command(&script, &effective_path_string())
            .current_dir(std::env::var_os("SystemRoot").unwrap())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            decode_command_output(&output.stdout).trim(),
            "lifecycle-ran"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_manager_paths_with_carets_and_percent_keep_exit_status() {
        let temp = tempfile::tempdir().unwrap();
        let managers = temp.path().join("manager ^ literal%PATH% tools");
        let scripts = temp.path().join("scripts^literal%PATH%cache");
        std::fs::create_dir_all(&managers).unwrap();
        std::fs::create_dir_all(&scripts).unwrap();
        let system_dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let native = managers.join("bun.exe");
        std::fs::copy(system_dir.join("cmd.exe"), &native).unwrap();
        let shim = managers.join("npm.cmd");
        std::fs::write(&shim, "@exit /b 17\r\n").unwrap();
        for (manager, path, args, expected) in [
            ("bun", native, "/D /C exit 23", 23),
            ("npm", shim, "--version", 17),
        ] {
            let text = windows_manager_batch(&format!("{manager} {args}"), manager, &path).unwrap();
            assert!(!text.contains("call "));
            let batch = scripts.join(format!("{manager}.bat"));
            std::fs::write(&batch, text).unwrap();
            let output = windows_lifecycle_command(&batch, system_dir.to_str().unwrap())
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(expected), "{output:?}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lifecycle_ignores_a_project_local_manager() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("untrusted-project");
        let managers = temp.path().join("trusted-managers");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&managers).unwrap();
        std::fs::write(project.join("npm.cmd"), "@echo wrong-project-manager\r\n").unwrap();
        std::fs::write(managers.join("npm.cmd"), "@echo verified-path-manager\r\n").unwrap();
        let batch = temp.path().join("install.bat");
        std::fs::write(&batch, "@echo off\r\ncall npm --version\r\n").unwrap();
        let system_dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let effective = format!("{};{}", managers.display(), system_dir.display());
        let mut command = windows_lifecycle_command(&batch, &effective);
        assert_eq!(
            Path::new(command.get_program()),
            system_dir.join("cmd.exe").as_path()
        );
        assert_eq!(command.get_current_dir(), Some(system_dir.as_path()));
        // 就算工作目录被显式改掉，也不能从工作目录里找可执行文件。
        let output = command.current_dir(&project).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            decode_command_output(&output.stdout).trim(),
            "verified-path-manager"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lifecycle_preserves_process_path_priority_and_failure() {
        let root = tempfile::tempdir().unwrap();
        let preferred = root.path().join("process tools");
        let fallback = root.path().join("registry tools");
        std::fs::create_dir_all(&preferred).unwrap();
        std::fs::create_dir_all(&fallback).unwrap();
        std::fs::write(
            preferred.join("npm.cmd"),
            "@echo process-npm-failed 1>&2\r\n@exit /b 23\r\n",
        )
        .unwrap();
        std::fs::write(
            fallback.join("npm.cmd"),
            "@echo registry-npm\r\n@exit /b 0\r\n",
        )
        .unwrap();
        let script = root.path().join("update.bat");
        std::fs::write(&script, "@echo off\r\ncall npm --version\r\n").unwrap();
        let effective =
            merge_path_segments_win(&[preferred.to_str().unwrap(), fallback.to_str().unwrap()]);

        // 断言整段 stderr：临时目录在 \\wsl.localhost 下时（WSL2 nightly）以它为工作目录，
        // cmd 会先往 stderr 打一段「UNC paths are not supported」，所以换成系统目录
        let output = windows_lifecycle_command(&script, &effective)
            .current_dir(std::env::var_os("SystemRoot").unwrap())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(23));
        assert_eq!(
            finish_lifecycle_output(&output).unwrap_err(),
            "process-npm-failed"
        );
    }

    #[test]
    fn finish_lifecycle_output_collapses_progress_updates() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;

        let frames = (1..=5000)
            .map(|i| format!("### {i}%"))
            .collect::<Vec<_>>()
            .join("\r");
        let output = std::process::Output {
            status: std::process::ExitStatus::from_raw(1),
            stdout: Vec::new(),
            stderr: format!("{frames}\r\ncurl: (28) Operation timed out\n").into_bytes(),
        };
        assert_eq!(
            finish_lifecycle_output(&output).unwrap_err(),
            "### 5000%\ncurl: (28) Operation timed out"
        );
    }

    #[test]
    fn dsh_install_command_allows_runtime_dependency_scripts() {
        let command = tool_spec("dsh").npm_install_command().unwrap();
        assert!(command.contains("--engine-strict"), "{command}");
        assert!(
            command.contains(
                "--allow-scripts=@deepseek-ai/dsh-subprocess-local,koffi,node-pty,protobufjs"
            ),
            "{command}"
        );
        // 安装弹窗里的 npm 渠道另有一份命令，两边要一致
        for platform in ["windows", "macos", "linux"] {
            let dialog = app_install_command("dsh", InstallMethod::Npm, platform).unwrap();
            assert!(
                dialog.contains(
                    "--allow-scripts=@deepseek-ai/dsh-subprocess-local,koffi,node-pty,protobufjs"
                ),
                "{dialog}"
            );
        }
    }

    #[test]
    fn finish_lifecycle_output_decodes_powershell_clixml_stderr() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;
        use std::process::Output;

        let failed_status = std::process::ExitStatus::from_raw(1);
        let clixml_with_error = concat!(
            "#< CLIXML\n",
            "<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">",
            "<Obj S=\"progress\"><PR N=\"Record\"><AV>Preparing</AV></PR></Obj>",
            "<Obj S=\"information\"><ToString>Pi was installed</ToString></Obj>",
            "<S S=\"Error\">Write-Error : &lt;boom&gt; &amp; &amp;lt;tag&amp;gt;_x000D__x000A_</S>",
            "<S S=\"Error\">At line:1 char:1_x000D__x000A_</S>",
            "</Objs>"
        );
        let output = Output {
            status: failed_status,
            stdout: b"ignored stdout".to_vec(),
            stderr: clixml_with_error.as_bytes().to_vec(),
        };
        let err = finish_lifecycle_output(&output).unwrap_err();
        assert!(!err.contains("#< CLIXML"), "{err}");
        assert!(!err.contains("<Objs"), "{err}");
        assert!(err.contains("Write-Error : <boom> & &lt;tag&gt;"), "{err}");
        assert!(err.contains("At line:1 char:1"), "{err}");

        let clixml_info_only = concat!(
            "#< CLIXML\n",
            "<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">",
            "<Obj S=\"progress\"><PR N=\"Record\"><AV>Preparing</AV></PR></Obj>",
            "<Obj S=\"information\"><ToString>Pi was installed</ToString></Obj>",
            "</Objs>"
        );
        let fallback_output = Output {
            status: failed_status,
            stdout: b"installer failed on stdout\n".to_vec(),
            stderr: clixml_info_only.as_bytes().to_vec(),
        };
        assert_eq!(
            finish_lifecycle_output(&fallback_output).unwrap_err(),
            "installer failed on stdout"
        );

        let generic_wrapper = Output {
            status: failed_status,
            stdout: b"line 1\nnetwork timeout reaching downloads.claude.ai\n".to_vec(),
            stderr: b"Installation failed (exit code 1)\n".to_vec(),
        };
        assert_eq!(
            finish_lifecycle_output(&generic_wrapper).unwrap_err(),
            "line 1\nnetwork timeout reaching downloads.claude.ai\nInstallation failed (exit code 1)"
        );

        let mixed_plain_and_clixml = concat!(
            "#< CLIXML\r\n",
            "curl: (35) schannel: next InitializeSecurityContext failed: CRYPT_E_REVOCATION_OFFLINE\r\n",
            "error: Node.js archive download failed validation.\r\n",
            "<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">",
            "<Obj S=\"progress\"><PR N=\"Record\"><AV>Preparing</AV></PR></Obj>",
            "<S S=\"warning\">Node.js archive download failed (attempt 1/3)</S>",
            "</Objs>\r\n",
            "MiniMax Code installation failed.\r\n"
        );
        let mixed_output = Output {
            status: failed_status,
            stdout: b"==> Downloading https://nodejs.org/dist/v22.19.0/node-v22.19.0-win-x64.zip\n"
                .to_vec(),
            stderr: mixed_plain_and_clixml.as_bytes().to_vec(),
        };
        let mixed_err = finish_lifecycle_output(&mixed_output).unwrap_err();
        for noise in ["#< CLIXML", "<Objs", "attempt 1/3"] {
            assert!(!mixed_err.contains(noise), "{mixed_err}");
        }
        for kept in [
            "CRYPT_E_REVOCATION_OFFLINE",
            "error: Node.js archive download failed validation.",
            "MiniMax Code installation failed.",
        ] {
            assert!(mixed_err.contains(kept), "{mixed_err}");
        }

        let plain_before_clixml = concat!(
            "native stderr before marker\n",
            "#< CLIXML\n",
            "<Objs Version=\"1.1.0.1\"><S S=\"Error\">script error_x000D__x000A_</S></Objs>\n"
        );
        let pre_marker_output = Output {
            status: failed_status,
            stdout: Vec::new(),
            stderr: plain_before_clixml.as_bytes().to_vec(),
        };
        assert_eq!(
            finish_lifecycle_output(&pre_marker_output).unwrap_err(),
            "native stderr before marker\nscript error"
        );
    }

    #[test]
    fn windows_system_proxy_and_git_bash_helpers_handle_common_layouts() {
        assert_eq!(
            parse_windows_system_proxy("127.0.0.1:10809", 15721),
            (
                Some("http://127.0.0.1:10809".to_string()),
                Some("http://127.0.0.1:10809".to_string()),
            )
        );
        assert_eq!(
            parse_windows_system_proxy(
                "http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080",
                15721
            ),
            (
                Some("http://127.0.0.1:8080".to_string()),
                Some("http://127.0.0.1:8443".to_string()),
            )
        );
        assert_eq!(
            parse_windows_system_proxy("127.0.0.1:15721", 15721),
            (None, None)
        );
        assert_eq!(
            windows_proxy_override_to_no_proxy(Some("localhost;192.168.*;<local>;127.0.0.1")),
            "localhost,192.168.*,127.0.0.1,::1"
        );
        assert_eq!(
            windows_proxy_override_to_no_proxy(None),
            "localhost,127.0.0.1,::1"
        );

        let root = tempfile::tempdir().unwrap();
        let git_root = root.path().join("Git");
        let git_cmd = git_root.join("cmd");
        let git_bin = git_root.join("bin");
        std::fs::create_dir_all(&git_cmd).unwrap();
        std::fs::create_dir_all(&git_bin).unwrap();
        std::fs::write(git_cmd.join("git.exe"), "").unwrap();
        let bash = git_bin.join("bash.exe");
        std::fs::write(&bash, "").unwrap();
        let joined = std::env::join_paths([git_cmd]).unwrap();
        assert_eq!(find_git_bash_in_path(&joined.to_string_lossy()), Some(bash));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_powershell_prelude_accepts_default_read_host_and_breaks_prompt_loops() {
        let launcher = resolve_windows_powershell().expect("PowerShell should exist on Windows");
        let launcher_path = windows_shell_compatible_path(&launcher);
        let exe = win_double_quote(&launcher_path.to_string_lossy().replace('%', "%%"));
        let root = tempfile::tempdir().unwrap();
        let system_dir = std::env::var_os("SystemRoot").unwrap();
        let run = |name: &str, body: &str| {
            let encoded = tool_lifecycle_command::powershell_encoded_command(
                &windows_powershell_non_interactive_script(body),
            );
            let batch = root.path().join(name);
            std::fs::write(
                &batch,
                format!(
                    "@echo off\r\n@chcp 65001>nul\r\n{exe} -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {encoded}\r\n"
                ),
            )
            .unwrap();
            windows_lifecycle_command(&batch, &effective_path_string())
                .current_dir(&system_dir)
                .output()
                .unwrap()
        };

        let accepted = run(
            "accept.bat",
            concat!(
                "Set-StrictMode -Version Latest; ",
                "$answer = Read-Host 'Add C:\\pi\\bin to your user PATH now? [Y/n]'; ",
                "if (-not $answer -or $answer -notmatch '^(n|no)$') { Write-Output 'PATH_ACCEPTED' } else { exit 2 }"
            ),
        );
        assert!(accepted.status.success(), "{accepted:?}");
        assert_eq!(
            decode_command_output(&accepted.stdout).trim(),
            "PATH_ACCEPTED"
        );

        let looped = run(
            "loop.bat",
            "Set-StrictMode -Version Latest; while ($true) { $a = Read-Host 'Enter y'; if ($a -eq 'y') { break } }",
        );
        assert!(!looped.status.success());
        let err = finish_lifecycle_output(&looped).unwrap_err();
        assert!(
            err.contains("Non-interactive installer requires input: Enter y"),
            "{err}"
        );
        assert!(!err.contains("#< CLIXML"), "{err}");

        let claude_like = run(
            "claude_like.bat",
            "Set-StrictMode -Version Latest; $ErrorActionPreference = 'Stop'; Write-Output 'real error from binary'; Write-Error 'Installation failed (exit code 1)'; exit 1",
        );
        assert!(!claude_like.status.success());
        let stderr = decode_command_output(&claude_like.stderr);
        assert!(!stderr.contains("#< CLIXML"), "{stderr}");
        assert!(!stderr.contains("_total -gt 16"), "{stderr}");
        assert_eq!(
            finish_lifecycle_output(&claude_like).unwrap_err(),
            "real error from binary\nInstallation failed (exit code 1)"
        );
    }

    #[test]
    fn npm_bin_collision_detection_and_hint() {
        let raw = [
            "npm error code EEXIST",
            "npm error path /home/me/.local/bin/pi",
            "npm error EEXIST: file already exists",
            "npm error File exists: /home/me/.local/bin/pi",
            "npm error Remove the existing file and try again, or run npm",
            "npm error with --force to overwrite files recklessly.",
            "npm notice",
            "npm notice New major version of npm available! 10.9.2 -> 11.6.0",
            "npm error A complete log of this run can be found in: /tmp/debug-0.log",
        ]
        .join("\n");
        let detail = append_npm_bin_collision_hint("npm error code EEXIST".to_string(), &raw);
        assert!(detail.contains("/home/me/.local/bin/pi.bak"));
        assert!(detail.contains("Do not use npm --force"));
        assert_eq!(
            npm_bin_collision_detail(&raw).as_deref(),
            Some("npm error code EEXIST\nnpm error File exists: /home/me/.local/bin/pi")
        );

        let win_raw =
            "npm error code EEXIST\nnpm error File exists: C:\\Users\\me\\AppData\\Roaming\\npm\\pi.cmd";
        assert_eq!(
            npm_bin_collision_path(win_raw),
            Some("C:\\Users\\me\\AppData\\Roaming\\npm\\pi.cmd")
        );

        // Non-collision errors are untouched.
        let other = "some tool failed with EEXIST while writing its cache";
        assert_eq!(
            append_npm_bin_collision_hint("cache write failed".to_string(), other),
            "cache write failed"
        );
        assert_eq!(npm_bin_collision_detail("npm error code E404"), None);
        assert_eq!(npm_bin_collision_detail("EEXIST without a path"), None);
    }

    /// 超时击杀路径：挂死的子进程到点被整组击杀、wait 返回超时错误而非永等。
    /// 同时锚定 setsid 改造后的语义——child 是新会话/新进程组组长，
    /// terminate_child_tree 的 kill(-pid) 仍能命中（回归红线：改回 process_group
    /// 或去掉隔离都会让本测试的击杀路径失效）。
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn isolated_hung_child_is_killed_on_deadline() {
        use std::process::{Command, Stdio};

        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "sleep 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        isolate_child_process_group(&mut cmd);
        let child = cmd.spawn().expect("spawn sleep");
        let started = std::time::Instant::now();
        let result = wait_child_output(
            child,
            CommandDeadline::from_timeout(Some(std::time::Duration::from_millis(200))),
        );
        assert!(result.is_err(), "expected timeout error, got {result:?}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "kill should return promptly instead of waiting out the sleep"
        );
    }

    /// 上游 a62f95d31：发行版默认 shell 不能先解析这条命令，`--exec` 后面直接是要跑的程序。
    #[test]
    fn wsl_tool_args_skip_the_default_shell() {
        let command = build_wsl_tool_command("codex", &["plugin", "list"], None, false).unwrap();
        let env = ["CODEX_HOME=/home/Jane Doe/$x/.codex".to_string()];
        let args = wsl_tool_args("Ubuntu", "/home/jane", &env, &command);
        assert_eq!(
            args,
            [
                "-d",
                "Ubuntu",
                "--cd",
                "/home/jane",
                "--exec",
                "env",
                "CODEX_HOME=/home/Jane Doe/$x/.codex",
                "sh",
                "-c",
                &command,
            ]
        );
        let plain = wsl_tool_args("Ubuntu", "/home/jane", &[], &command);
        assert_eq!(plain[4..], ["--exec", "sh", "-c", &command]);
        // 不经过登录 shell 的那条路（`run_in_tool_wsl_distro`）：argv 原样接在 `--exec` 后面。
        assert_eq!(
            wsl_exec_args("Ubuntu", &["env", "LC_ALL=C", "ps", "-ww"]),
            ["-d", "Ubuntu", "--cd", "/", "--exec", "env", "LC_ALL=C", "ps", "-ww"]
        );
    }

    /// `wsl.exe --exec` 直接 exec 后面的参数：这里照样跑一遍，登录 shell 和 `timeout` 用假的，
    /// 覆盖插件页的真实形态（带环境变量、带超时）。
    #[cfg(unix)]
    #[test]
    fn wsl_tool_args_run_the_tool_without_the_default_shell() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        for (name, script) in [
            // 不认 -lic 的登录 shell，顺带覆盖换 flag 重试
            (
                "login-shell",
                "#!/bin/sh\n[ \"$1\" = -lc ] || exit 2\nexec /bin/sh -c \"$2\"\n",
            ),
            ("timeout", "#!/bin/sh\nshift 3\nexec \"$@\"\n"),
            (
                "codex",
                "#!/bin/sh\nprintf '%s\\n' \"$CODEX_HOME\" \"$@\"\n",
            ),
        ] {
            let path = root.path().join(name);
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let deadline = CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(30)));
        let command =
            build_wsl_tool_command("codex", &["plugin", "list", "--json"], deadline, false)
                .unwrap();
        let env = ["CODEX_HOME=/home/Jane Doe/$x/.codex".to_string()];
        let args = wsl_tool_args("Ubuntu", "/home/jane", &env, &command);

        let output = std::process::Command::new(&args[5])
            .args(&args[6..])
            .env("SHELL", root.path().join("login-shell"))
            .env("PATH", format!("{}:/usr/bin:/bin", root.path().display()))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            "/home/Jane Doe/$x/.codex\nplugin\nlist\n--json\n"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn wsl_env_translates_unc_config_paths_and_skips_host_paths() {
        let extra_env = [
            (
                "OPENCODE_CONFIG_DIR",
                r"\\wsl$\Ubuntu\home\Jane Doe\.config\opencode".to_string(),
            ),
            ("CODEX_HOME", r"\\wsl$\Ubuntu\home\jane\.codex".to_string()),
            (
                "CLAUDE_CONFIG_DIR",
                r"\\wsl.localhost\Ubuntu\home\jane\claude-alt".to_string(),
            ),
            ("GROK_HOME", r"\\wsl$\Ubuntu\home\jane\.grok".to_string()),
            (
                "MINIMAX_DATA_DIR",
                r"\\wsl$\Ubuntu\home\jane\.minimax".to_string(),
            ),
            (
                AGY_CONFIG_DIR_ENV,
                r"\\wsl$\Ubuntu\home\Jane Doe\custom 'gemini'".to_string(),
            ),
            (
                "OPENCLAW_STATE_DIR",
                r"\\wsl$\Ubuntu\home\jane\.openclaw".to_string(),
            ),
            (
                "OPENCLAW_CONFIG_PATH",
                r"\\wsl$\Ubuntu\home\jane\.openclaw\openclaw.json".to_string(),
            ),
            ("OPENCODE_DISABLE_PROJECT_CONFIG", "true".to_string()),
        ];
        assert_eq!(
            build_wsl_env_argv(&extra_env).unwrap(),
            vec![
                "OPENCODE_CONFIG_DIR=/home/Jane Doe/.config/opencode".to_string(),
                "CODEX_HOME=/home/jane/.codex".to_string(),
                "CLAUDE_CONFIG_DIR=/home/jane/claude-alt".to_string(),
                "GROK_HOME=/home/jane/.grok".to_string(),
                "MINIMAX_DATA_DIR=/home/jane/.minimax".to_string(),
                "CC_SWITCH_AGY_CONFIG_DIR=/home/Jane Doe/custom 'gemini'".to_string(),
                "OPENCLAW_STATE_DIR=/home/jane/.openclaw".to_string(),
                "OPENCLAW_CONFIG_PATH=/home/jane/.openclaw/openclaw.json".to_string(),
                "OPENCODE_DISABLE_PROJECT_CONFIG=true".to_string(),
            ]
        );

        let host_paths = [
            (
                "OPENCODE_CONFIG_DIR",
                r"C:\Users\Jane Doe\.config\opencode".to_string(),
            ),
            ("CODEX_HOME", r"C:\Users\jane\.codex".to_string()),
            ("OPENCODE_DISABLE_PROJECT_CONFIG", "true".to_string()),
        ];
        assert_eq!(
            build_wsl_env_argv(&host_paths).unwrap(),
            vec!["OPENCODE_DISABLE_PROJECT_CONFIG=true".to_string()]
        );
    }

    #[test]
    fn tool_command_args_allow_plugin_ids_and_reject_shell_syntax() {
        for ok in [
            "plugin",
            "--json",
            "frontend-design@claude-plugins-official",
            "anthropics/claude-plugins-official",
            "https://github.com/owner/repo.git",
            "git@github.com:owner/repo.git",
            "c++",
        ] {
            assert!(is_safe_tool_command_arg(ok), "{ok}");
        }
        for bad in [
            "", "a b", "a&b", "a|b", "%PATH%", "$(id)", "a'b", "a\"b", r"C:\path", "~/x", "a;b",
            "a#b",
        ] {
            assert!(!is_safe_tool_command_arg(bad), "{bad}");
        }
    }

    fn mcode_custom_install(
        root_name: &str,
        layout: McodeLayout,
    ) -> (tempfile::TempDir, String, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("apps").join(root_name);
        let entry = match layout {
            McodeLayout::Posix => root.join("bin").join("mcode"),
            McodeLayout::Windows => root.join("mcode.cmd"),
        };
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "").unwrap();
        (
            dir,
            root.to_string_lossy().to_string(),
            entry.to_string_lossy().to_string(),
        )
    }

    fn write_mcode_receipt(root: &str, product: &str, owner: &str, prefix: &str, bom: bool) {
        let json = serde_json::json!({
            "schemaVersion": 2,
            "product": product,
            "updateOwner": owner,
            "prefix": prefix,
        })
        .to_string();
        let text = if bom { format!("\u{feff}{json}") } else { json };
        std::fs::write(Path::new(root).join("install.json"), text).unwrap();
    }

    #[test]
    fn mcode_receipt_validation() {
        // Claims custom POSIX/Windows dirs (including root named `bin` and UTF-8 BOM).
        for (root_name, layout, bom) in [
            ("mcode", McodeLayout::Posix, false),
            ("bin", McodeLayout::Posix, false),
            ("mcode", McodeLayout::Windows, true),
            ("bin", McodeLayout::Windows, false),
        ] {
            let (_dir, root, entry) = mcode_custom_install(root_name, layout);
            write_mcode_receipt(&root, "minimax-code", "npm-prefix", &root, bom);
            assert_eq!(
                mcode_receipt_install_root(&entry, layout).as_deref(),
                Some(root.as_str()),
                "{root_name} / {layout:?}"
            );
        }

        // End-to-end: single install reruns installer in place instead of global npm.
        let (_dir, root, entry) = mcode_custom_install("mcode", McodeLayout::NATIVE);
        write_mcode_receipt(&root, "minimax-code", "npm-prefix", &root, false);
        let installs = vec![ToolInstallation {
            path: entry.clone(),
            version: Some("0.5.3".to_string()),
            runnable: true,
            error: None,
            exited_with_error: false,
            source: infer_install_source(Path::new(&entry)).to_string(),
            is_path_default: false,
            real: PathBuf::from(&entry),
        }];
        assert_eq!(
            installs_anchored_command("mcode", &installs),
            Some(mcode_installer_update_command(&root))
        );

        // Missing, foreign, or copied-prefix receipts are rejected.
        let layout = McodeLayout::NATIVE;
        let (_dir, _root, no_receipt) = mcode_custom_install("mcode", layout);
        assert_eq!(mcode_receipt_install_root(&no_receipt, layout), None);
        for (product, owner) in [
            ("other", "npm-prefix"),
            ("minimax-code", "managed-installer"),
        ] {
            let (_dir, root, entry) = mcode_custom_install("mcode", layout);
            write_mcode_receipt(&root, product, owner, &root, false);
            assert_eq!(mcode_receipt_install_root(&entry, layout), None);
        }
        let elsewhere = tempfile::tempdir().unwrap();
        let (_dir, root, entry) = mcode_custom_install("mcode", layout);
        write_mcode_receipt(
            &root,
            "minimax-code",
            "npm-prefix",
            &elsewhere.path().to_string_lossy(),
            false,
        );
        assert_eq!(mcode_receipt_install_root(&entry, layout), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn wsl_validation_and_path_helpers() {
        for ok in ["bash", "zsh", "sh", "fish", "dash", "/usr/bin/bash"] {
            assert!(is_valid_shell(ok), "{ok}");
        }
        for bad in ["powershell", "cmd", ""] {
            assert!(!is_valid_shell(bad), "{bad}");
        }
        assert!(
            is_valid_shell_flag("-c") && is_valid_shell_flag("-lc") && is_valid_shell_flag("-lic")
        );
        assert!(!is_valid_shell_flag("-x") && !is_valid_shell_flag("--login"));
        assert_eq!(default_flag_for_shell("/bin/dash"), "-c");
        assert_eq!(default_flag_for_shell("fish"), "-lc");
        assert_eq!(default_flag_for_shell("/usr/bin/zsh"), "-lic");

        assert!(is_valid_wsl_distro_name("Ubuntu-22.04") && is_valid_wsl_distro_name("my_distro"));
        assert!(
            !is_valid_wsl_distro_name("")
                && !is_valid_wsl_distro_name("distro with spaces")
                && !is_valid_wsl_distro_name(&"a".repeat(65))
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn effective_path_keeps_process_entries_with_non_unicode_path() {
        use std::os::windows::ffi::OsStringExt;

        const CHILD: &str = "CC_SWITCH_TEST_NON_UNICODE_PATH";
        if std::env::var_os(CHILD).is_some() {
            assert!(std::env::var("PATH").is_err());
            let effective = effective_path_string();
            assert!(effective.starts_with(r"C:\cc-switch-path-test;"));
            assert!(effective.contains(r";D:\cc-switch-path-test"));
            return;
        }
        let mut path: Vec<u16> = r"C:\cc-switch-path-test;C:\".encode_utf16().collect();
        path.push(0xD800); // Unpaired UTF-16 surrogate.
        path.extend(r";D:\cc-switch-path-test".encode_utf16());
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "commands::tool_management::tests::effective_path_keeps_process_entries_with_non_unicode_path",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("PATH", std::ffi::OsString::from_wide(&path))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_tool_capture_accepts_canonicalized_batch_paths() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("模型 tools & helpers");
        std::fs::create_dir(&bin).unwrap();
        std::fs::write(
            bin.join("cc_switch_capture_helper.cmd"),
            "@echo helper-found\r\n@exit /b 23\r\n",
        )
        .unwrap();
        let path = format!("{};{}", bin.display(), effective_path_string());
        for extension in ["cmd", "bat"] {
            let entry = bin.join(format!("opencode.{extension}"));
            std::fs::write(
                &entry,
                "@echo off\r\necho arg=%~1\r\necho env=%CC_SWITCH_CAPTURE_TEST%\r\necho captured-stderr 1>&2\r\ncmd /D /C cc_switch_capture_helper.cmd\r\nexit /b %errorlevel%\r\n",
            )
            .unwrap();
            let canonical = std::fs::canonicalize(entry).unwrap();
            assert!(canonical.to_string_lossy().starts_with(r"\\?\"));
            let output = run_windows_tool_command_capture(
                &canonical,
                &["models"],
                &path,
                CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(10))),
                &[("CC_SWITCH_CAPTURE_TEST", "preserved".into())],
                root.path(),
                None,
            )
            .unwrap();
            let stdout = decode_command_output(&output.stdout);
            assert_eq!(output.status.code(), Some(23), "{output:?}");
            assert!(stdout.contains("arg=models"), "{stdout}");
            assert!(stdout.contains("env=preserved"), "{stdout}");
            assert!(stdout.contains("helper-found"), "{stdout}");
            assert!(decode_command_output(&output.stderr).contains("captured-stderr"));
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn agy_batch_directory_preserves_spaces_and_shell_characters() {
        let root = tempfile::tempdir().unwrap();
        let entry = root.path().join("agy.cmd");
        std::fs::write(&entry, "@echo off\r\necho \"%~1\"\r\necho %~2\r\n").unwrap();
        let config = root.path().join("custom %CC_SWITCH_ARG_TEST% ! & 'gemini'");
        let config = config.to_str().unwrap();
        let output = run_windows_tool_command_capture(
            &std::fs::canonicalize(entry).unwrap(),
            &["plugin", "list"],
            &effective_path_string(),
            CommandDeadline::from_timeout(Some(std::time::Duration::from_secs(10))),
            &[("CC_SWITCH_ARG_TEST", "must-not-expand".into())],
            root.path(),
            Some(config),
        )
        .unwrap();
        assert!(output.status.success());
        let stdout = decode_command_output(&output.stdout);
        let lines: Vec<_> = stdout.lines().collect();
        assert_eq!(
            lines,
            [format!("\"--gemini_dir={config}\""), "plugin".into()]
        );
    }

    #[cfg(unix)]
    #[test]
    fn agy_directory_is_one_literal_argument_for_native_and_wsl_commands() {
        let root = "/tmp/custom 'gemini' $(printf injected) & root";
        let expected = format!("--gemini_dir={root}\nplugin\nlist\n--json\n");
        let args = ["plugin", "list", "--json"];
        let native = std::process::Command::new("/bin/sh")
            .args(["-c", "printf '%s\\n' \"$@\"", "fixture-agy"])
            .args(configured_tool_args(&args, Some(root)))
            .output()
            .unwrap();
        assert!(native.status.success());
        assert_eq!(String::from_utf8(native.stdout).unwrap(), expected);

        let invocation = wsl_tool_invocation("agy", &args, true);
        let wsl = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                &format!("agy() {{ printf '%s\\n' \"$@\"; }}; {invocation}"),
            ])
            .env(AGY_CONFIG_DIR_ENV, root)
            .output()
            .unwrap();
        assert!(wsl.status.success());
        assert_eq!(String::from_utf8(wsl.stdout).unwrap(), expected);
        assert_eq!(
            wsl_tool_invocation("codex", &args, false),
            "codex plugin list --json"
        );
    }

    /// Windows 上也跑得到的部分：agy 目录放在插件参数前面，WSL 调用改从环境变量取目录。
    #[test]
    fn agy_directory_argument_precedes_plugin_args() {
        assert_eq!(
            configured_tool_args(&["plugin", "list"], Some(r"C:\a b")),
            vec![r"--gemini_dir=C:\a b", "plugin", "list"]
        );
        assert_eq!(configured_tool_args(&["plugin"], None), vec!["plugin"]);
        assert_eq!(
            wsl_tool_invocation("agy", &["plugin", "list"], true),
            "agy --gemini_dir=\"$CC_SWITCH_AGY_CONFIG_DIR\" plugin list"
        );
        assert_eq!(wsl_tool_invocation("agy", &[], false), "agy");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn wsl_hermes_dashboard_runs_inside_the_distro_login_shell() {
        let line =
            super::wsl_hermes_dashboard_line("Ubuntu-22.04").expect("valid WSL command line");
        assert_eq!(
            line,
            r#"wsl.exe -d Ubuntu-22.04 -- sh -c "\"${SHELL:-sh}\" -lic 'hermes dashboard'""#
        );
        assert!(super::wsl_hermes_dashboard_line("Ubuntu & calc").is_err());
    }

    #[test]
    fn tool_documents_install_channel_matches_official_catalog() {
        for (tool, channel, platform, expected) in [
            ("claude", "npm", "windows", true),
            ("claude", "scoop", "windows", true),
            ("claude", "winget", "windows", true),
            ("claude", "choco", "windows", false),
            ("codex", "scoop", "windows", true),
            ("codex", "winget", "windows", true),
            ("opencode", "vite", "macos", true),
            ("opencode", "vite", "windows", true),
            ("opencode", "choco", "windows", true),
            ("opencode", "scoop", "windows", true),
            ("opencode", "homebrew", "macos", true),
            ("openclaw", "bun", "macos", true),
            ("openclaw", "bun", "windows", false),
            ("openclaw", "nix", "linux", true),
            ("openclaw", "nix", "windows", false),
            ("mcode", "npm", "windows", true),
            ("mcode", "bun", "macos", false),
            ("mcode", "pnpm", "windows", false),
            ("dsh", "yarn", "macos", false),
            ("dsh", "bun", "windows", true),
            ("hermes", "nix", "macos", true),
            ("hermes", "npm", "macos", false),
            ("agy", "homebrew", "macos", true),
            ("agy", "homebrew", "linux", false),
            ("agy", "npm", "windows", false),
            ("omp", "scoop", "windows", false),
            ("omp", "nix", "linux", true),
            ("omp", "mise", "macos", true),
            ("omp", "mise", "windows", false),
            ("gemini", "macports", "macos", true),
            ("gemini", "macports", "linux", false),
            ("copilot", "winget", "windows", true),
            ("copilot", "msi", "windows", true),
            ("copilot", "msi", "macos", false),
            ("claude", "msi", "windows", false),
            ("copilot", "homebrew", "macos", true),
            ("copilot", "homebrew", "linux", true),
            ("copilot", "homebrew", "windows", false),
        ] {
            assert_eq!(
                tool_documents_install_channel(tool, channel, platform),
                expected,
                "{tool} {channel} {platform}"
            );
        }
    }

    #[test]
    fn is_conflicting_thresholds() {
        let make = |version: Option<&str>, runnable: bool| ToolInstallation {
            path: "/x".to_string(),
            version: version.map(str::to_string),
            runnable,
            exited_with_error: false,
            error: None,
            source: "nvm".to_string(),
            is_path_default: false,
            real: std::path::PathBuf::from("/x"),
        };
        // 单处 → 不冲突。
        assert!(!is_conflicting(&[make(Some("1.0.0"), true)]));
        // 两处同版本、都能跑 → 不冲突（同版本装两遍不打扰）。
        assert!(!is_conflicting(&[
            make(Some("1.0.0"), true),
            make(Some("1.0.0"), true)
        ]));
        // 版本分歧 → 冲突。
        assert!(is_conflicting(&[
            make(Some("1.0.0"), true),
            make(Some("2.0.0"), true)
        ]));
        // 同版本但运行态混合（一个能跑、一个跑不起来）→ 冲突。
        assert!(is_conflicting(&[
            make(Some("1.0.0"), true),
            make(Some("1.0.0"), false)
        ]));
    }
}
