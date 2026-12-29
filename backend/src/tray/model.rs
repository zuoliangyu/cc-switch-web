//! 托盘菜单模型（纯数据，不依赖 muda / tao，Windows 本机能跑全部用例）。
//!
//! 照上游 `b0950d3d` 的 `src-tauri/src/tray.rs` 移植：`collect` 从数据库和设备状态读出快照
//! （[`AppSnapshot`]），[`build_menu_model`] 把快照变成纯数据的菜单（[`TrayEntry`]），`mod.rs`
//! 在主线程把它挂到 muda 原生菜单上。菜单项 id 的写法与上游一致，点击后按 [`parse_action`]
//! 解析成动作。
//!
//! 与上游的差异：「打开 CC Switch」改为「在浏览器中打开」；没有轻量模式、装更新、打开官方网站；
//! 问题区多一种「退出失败」（Web 的退出要撤回客户端，失败时服务继续运行）。

use crate::app_config::AppType;

use super::quota::{quota_note, quota_title, QuotaView};

/// 原生菜单不会自己截断，名字太长会把整个菜单撑宽。
pub(crate) const MAX_NAME_CHARS: usize = 32;
/// 问题区最多几行，再多写「还有 N 个问题」。
const MAX_PROBLEM_ROWS: usize = 2;
/// 问题区里失败原因最多几个字。
const MAX_REASON_CHARS: usize = 60;
/// 悬停提示最多几个字（Windows 的提示缓冲区是 128 个 UTF-16 单元，超了会被截掉结尾的 0）。
pub(crate) const MAX_TOOLTIP_CHARS: usize = 100;
/// 托盘默认悬停提示（建图标时设好；没有问题时与之相同）。
pub(crate) const DEFAULT_TRAY_TOOLTIP: &str = "CC Switch";

pub(crate) const SHOW_MAIN_ID: &str = "show_main";
pub(crate) const QUIT_ID: &str = "quit";

// ─── 文案 ────────────────────────────────────────────────────────────────────

/// 托盘菜单文本（zh / en / ja，跟设置里的界面语言走；没设时用中文，与 Web 界面的默认语言一致）。
/// 和界面同义的词照抄上游托盘的译法。模板占位：`{app}` `{name}` `{count}` `{port}` `{mode}`
/// `{reason}` `{problem}` `{value}` `{when}`；档名用 `{label}`，中文模板用 `{labelSp}`（档名以
/// 字母数字结尾时自动补一个空格）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrayTexts {
    pub show_main: &'static str,
    pub quit: &'static str,
    /// 有应用在用路由时的「退出」：写明后果（客户端指回直连、路由停止）。
    pub quit_stops_routing: &'static str,
    pub quitting: &'static str,
    pub projects_label: &'static str,
    pub no_project_label: &'static str,
    pub header_direct: &'static str,
    pub header_route: &'static str,
    pub header_failover: &'static str,
    pub header_stack: &'static str,
    /// 聚合子菜单标题，写出默认那家：`{name}`
    pub header_stack_default: &'static str,
    /// 累加式应用的子菜单标题
    pub header_additive: &'static str,
    /// 累加式应用读不到客户端配置（这时不知道哪些已添加，不让点）
    pub additive_unavailable: &'static str,
    /// 累加式应用已添加几家：`{count}`
    pub added_count: &'static str,
    pub failover_note: &'static str,
    pub mode_route: &'static str,
    pub mode_stack: &'static str,
    pub needs_routing_suffix: &'static str,
    pub official_blocked_suffix: &'static str,
    /// 不是官方订阅、但只能直连的卡（Antigravity 没填 Key、用了自定义 CA 证书）
    pub direct_only_suffix: &'static str,
    pub open_app_page: &'static str,
    pub add_provider: &'static str,
    pub almost_out: &'static str,
    pub needs_attention: &'static str,
    pub problem_service_down: &'static str,
    pub problem_attach_failed: &'static str,
    pub problem_switch_failed: &'static str,
    /// 点了「退出」但撤回客户端失败、服务继续运行（Web 独有）：`{reason}`
    pub problem_quit_failed: &'static str,
    pub problem_more: &'static str,
    /// 出问题时托盘图标的悬停提示：`{problem}` 是问题区第一条
    pub tooltip_problem: &'static str,
    /// 反馈行（灰字）：直连切换 / Claude Desktop 切换，`{app}` `{name}`
    pub feedback_switched: &'static str,
    /// 反馈行：聚合换默认
    pub feedback_stack_default: &'static str,
    /// 反馈行：应用项目
    pub feedback_profile: &'static str,
    /// 反馈行：累加式应用添加了一家
    pub feedback_added: &'static str,
    pub tier_five_hour: &'static str,
    pub tier_weekly: &'static str,
    pub tier_fable: &'static str,
    pub tier_monthly: &'static str,
    pub tier_kimi_monthly_total: &'static str,
    pub tier_kimi_monthly_code: &'static str,
    pub tier_credits: &'static str,
    pub tier_gemini_pro: &'static str,
    pub tier_gemini_flash: &'static str,
    pub tier_gemini_flash_lite: &'static str,
    pub tier_premium: &'static str,
    /// Antigravity 各档（模型名不翻译）
    pub tier_agy_gemini_five_hour: &'static str,
    pub tier_agy_gemini_weekly: &'static str,
    pub tier_agy_third_party_five_hour: &'static str,
    pub tier_agy_third_party_weekly: &'static str,
    pub tier_agy_argon_weekly: &'static str,
    pub tier_left: &'static str,
    pub tier_used: &'static str,
    pub tier_used_up: &'static str,
    pub balance: &'static str,
    /// OpenRouter 推理 Key 自己的剩余上限 / 已用，见 `RemainingKind::KeyLimit`
    pub remaining_limit: &'static str,
    pub key_used: &'static str,
    pub plan_expired: &'static str,
    pub used_amount: &'static str,
    pub quota_failed: &'static str,
    pub quota_failed_login_expired: &'static str,
    pub quota_failed_token_refresh_pending: &'static str,
    /// Gemini CLI 对个人账号停服（重新登录也没用），见 `GEMINI_CLI_DISCONTINUED`
    pub quota_failed_gemini_cli_discontinued: &'static str,
    pub reset_on_date: &'static str,
    pub reset_at_time: &'static str,
    /// chrono 格式串：重置日期
    pub date_format: &'static str,
    /// 按档的额度写已用百分比（设置里「额度显示」选了已用）；不是文案，跟着文案一起传下去
    pub quota_used: bool,
}

impl TrayTexts {
    pub(crate) fn from_language(language: Option<&str>) -> Self {
        match language.unwrap_or("zh") {
            lang if lang.starts_with("en") => Self {
                show_main: "Open CC Switch in Browser",
                quit: "Quit",
                quit_stops_routing: "Quit (stops routing)",
                quitting: "Quitting…",
                projects_label: "Projects",
                no_project_label: "No project",
                header_direct: "Direct",
                header_route: "Routing",
                header_failover: "Routing · Failover on",
                header_stack: "Aggregation · Default provider",
                header_stack_default: "Aggregation · Default: {name}",
                header_additive: "Click one to add it to the config",
                additive_unavailable: "Can't read the config file",
                added_count: "{count} added",
                failover_note: "Picked from the queue automatically; change it on the app page",
                mode_route: "Routing",
                mode_stack: "Aggregation",
                needs_routing_suffix: " (needs routing)…",
                official_blocked_suffix: " (official plans don't go through routing)",
                direct_only_suffix: " (direct connection only)",
                open_app_page: "Open {app} page",
                add_provider: "Add provider…",
                almost_out: "almost out",
                needs_attention: "needs attention",
                problem_service_down: "The routing service isn't running (port {port})",
                problem_attach_failed:
                    "{app}: {mode} couldn't reconnect at startup; back to direct",
                problem_switch_failed: "{app} didn't switch: {reason}",
                problem_quit_failed: "Couldn't quit: {reason}",
                problem_more: "{count} more issues — open CC Switch to see them",
                tooltip_problem: "CC Switch · Needs attention: {problem}",
                feedback_switched: "{app} switched to {name}. Restart {app} to apply",
                feedback_stack_default:
                    "{app}'s default provider is now {name}. Restart {app} to apply",
                feedback_profile: "Applied project \u{201c}{name}\u{201d} to {app}",
                feedback_added: "Added {name} to {app}",
                tier_five_hour: "5-hour",
                tier_weekly: "Weekly",
                tier_fable: "Fable",
                tier_monthly: "Monthly",
                tier_kimi_monthly_total: "Monthly total",
                tier_kimi_monthly_code: "Monthly coding",
                tier_credits: "Credits",
                tier_gemini_pro: "Pro",
                tier_gemini_flash: "Flash",
                tier_gemini_flash_lite: "Flash Lite",
                tier_premium: "Credits",
                tier_agy_gemini_five_hour: "Gemini 5-hour",
                tier_agy_gemini_weekly: "Gemini weekly",
                tier_agy_third_party_five_hour: "Claude 5-hour",
                tier_agy_third_party_weekly: "Claude weekly",
                tier_agy_argon_weekly: "Argon weekly",
                tier_left: "{label} {value}% left",
                tier_used: "{label} {value}% used",
                tier_used_up: "{label} used up",
                balance: "Balance {value}",
                remaining_limit: "Key left {value}",
                key_used: "Used {value}",
                plan_expired: "Plan expired",
                used_amount: "Used {value}",
                quota_failed: "Quota unavailable",
                quota_failed_login_expired: "Quota unavailable: sign-in expired",
                quota_failed_token_refresh_pending: "Quota unavailable: token refresh pending",
                quota_failed_gemini_cli_discontinued:
                    "Quota unavailable: Gemini CLI no longer serves personal accounts",
                reset_on_date: "{label} quota resets {when}",
                reset_at_time: "{label} quota resets at {when}",
                date_format: "%b %-d",
                quota_used: false,
            },
            lang if lang.starts_with("ja") => Self {
                show_main: "ブラウザーで CC Switch を開く",
                quit: "終了",
                quit_stops_routing: "終了（ルーティングが停止します）",
                quitting: "終了しています…",
                projects_label: "プロジェクト",
                no_project_label: "プロジェクトを使用しない",
                header_direct: "直接接続",
                header_route: "ルーティング",
                header_failover: "ルーティング · フェイルオーバー有効",
                header_stack: "集約 · デフォルトのプロバイダー",
                header_stack_default: "集約 · デフォルト：{name}",
                header_additive: "クリックして設定に追加",
                additive_unavailable: "設定ファイルを読み取れません",
                added_count: "{count} 件追加済み",
                failover_note: "キューの順に自動で選ばれます（変更はアプリのページで）",
                mode_route: "ルーティング",
                mode_stack: "集約",
                needs_routing_suffix: "（ルーティングが必要）…",
                official_blocked_suffix: "（公式サブスクリプションはルーティングを通りません）",
                direct_only_suffix: "（直接接続のみ）",
                open_app_page: "{app} のページを開く",
                add_provider: "プロバイダーを追加…",
                almost_out: "残りわずか",
                needs_attention: "対応が必要",
                problem_service_down: "ルーティングサービスが動いていません（ポート {port}）",
                problem_attach_failed: "{app}：前回の{mode}に再接続できず、直接接続に戻りました",
                problem_switch_failed: "{app} を切り替えられませんでした：{reason}",
                problem_quit_failed: "終了できませんでした：{reason}",
                problem_more:
                    "ほかに {count} 件の問題があります。CC Switch を開いて確認してください",
                tooltip_problem: "CC Switch · 対応が必要：{problem}",
                feedback_switched:
                    "{app} を {name} に切り替えました。反映するには {app} を再起動してください",
                feedback_stack_default: "{app} のデフォルトのプロバイダーを {name} に変更しました。反映するには {app} を再起動してください",
                feedback_profile: "プロジェクト「{name}」を {app} に適用しました",
                feedback_added: "{name} を {app} に追加しました",
                tier_five_hour: "5時間",
                tier_weekly: "週間",
                tier_fable: "Fable",
                tier_monthly: "月間",
                tier_kimi_monthly_total: "月間合計",
                tier_kimi_monthly_code: "月間コーディング",
                tier_credits: "クレジット",
                tier_gemini_pro: "Pro",
                tier_gemini_flash: "Flash",
                tier_gemini_flash_lite: "Flash Lite",
                tier_premium: "Credits",
                tier_agy_gemini_five_hour: "Gemini 5時間",
                tier_agy_gemini_weekly: "Gemini 週間",
                tier_agy_third_party_five_hour: "Claude 5時間",
                tier_agy_third_party_weekly: "Claude 週間",
                tier_agy_argon_weekly: "Argon 週間",
                tier_left: "{label} 残り {value}%",
                tier_used: "{label} 使用済み {value}%",
                tier_used_up: "{label} 使い切り",
                balance: "残高 {value}",
                remaining_limit: "残り上限 {value}",
                key_used: "使用済み {value}",
                plan_expired: "プラン期限切れ",
                used_amount: "使用 {value}",
                quota_failed: "残量を取得できません",
                quota_failed_login_expired: "残量を取得できません：ログインの期限切れ",
                quota_failed_token_refresh_pending: "残量を取得できません：トークンの更新待ち",
                quota_failed_gemini_cli_discontinued:
                    "残量を取得できません：Gemini CLI は個人アカウントのサポートを終了しました",
                reset_on_date: "{label}の枠は {when} にリセット",
                reset_at_time: "{label}の枠は {when} にリセット",
                date_format: "%-m月%-d日",
                quota_used: false,
            },
            _ => Self {
                show_main: "在浏览器中打开 CC Switch",
                quit: "退出",
                quit_stops_routing: "退出（会停止路由）",
                quitting: "正在退出…",
                projects_label: "项目",
                no_project_label: "不使用项目",
                header_direct: "直连",
                header_route: "路由",
                header_failover: "路由 · 故障转移开启中",
                header_stack: "聚合 · 默认供应商",
                header_stack_default: "聚合 · 默认 {name}",
                header_additive: "点一家添加到配置",
                additive_unavailable: "读不到配置文件",
                added_count: "已添加 {count} 家",
                failover_note: "按队列自动选择，要调整请到应用页",
                mode_route: "路由",
                mode_stack: "聚合",
                needs_routing_suffix: "（需要路由）…",
                official_blocked_suffix: "（官方订阅不经过路由）",
                direct_only_suffix: "（只能直连）",
                open_app_page: "打开 {app} 页面",
                add_provider: "添加供应商…",
                almost_out: "快用完",
                needs_attention: "需要处理",
                problem_service_down: "路由服务没在运行（端口 {port}）",
                problem_attach_failed: "{app}：上次的{mode}没能接上，已回到直连",
                problem_switch_failed: "{app} 没切换成功：{reason}",
                problem_quit_failed: "退出失败：{reason}",
                problem_more: "还有 {count} 个问题，打开 CC Switch 查看",
                tooltip_problem: "CC Switch · 需要处理：{problem}",
                feedback_switched: "{app} 已切换到 {name}，重启 {app} 后生效",
                feedback_stack_default: "{app} 的默认供应商改为 {name}，重启 {app} 后生效",
                feedback_profile: "已把项目「{name}」用到 {app}",
                feedback_added: "已把 {name} 添加到 {app}",
                tier_five_hour: "5 小时",
                tier_weekly: "每周",
                tier_fable: "Fable",
                tier_monthly: "每月",
                tier_kimi_monthly_total: "月总额度",
                tier_kimi_monthly_code: "月编程额度",
                tier_credits: "额度",
                tier_gemini_pro: "Pro",
                tier_gemini_flash: "Flash",
                tier_gemini_flash_lite: "Flash Lite",
                tier_premium: "Credits",
                tier_agy_gemini_five_hour: "Gemini 5 小时",
                tier_agy_gemini_weekly: "Gemini 每周",
                tier_agy_third_party_five_hour: "Claude 5 小时",
                tier_agy_third_party_weekly: "Claude 每周",
                tier_agy_argon_weekly: "Argon 每周",
                tier_left: "{labelSp}剩余 {value}%",
                tier_used: "{labelSp}已用 {value}%",
                tier_used_up: "{labelSp}已用完",
                balance: "余额 {value}",
                remaining_limit: "Key 剩余 {value}",
                key_used: "已用 {value}",
                plan_expired: "套餐已过期",
                used_amount: "已使用 {value}",
                quota_failed: "额度查询失败",
                quota_failed_login_expired: "额度查询失败：登录已过期",
                quota_failed_token_refresh_pending: "额度查询失败：令牌待刷新",
                quota_failed_gemini_cli_discontinued:
                    "额度查询失败：Gemini CLI 已停止支持个人账号",
                reset_on_date: "{labelSp}额度 {when}重置",
                reset_at_time: "{labelSp}额度 {when} 重置",
                date_format: "%-m 月 %-d 日",
                quota_used: false,
            },
        }
    }

    /// 按设置取文案：界面语言，以及按档额度写剩余还是已用。
    pub(crate) fn for_settings(settings: &crate::settings::AppSettings) -> Self {
        Self {
            quota_used: settings.quota_display.as_deref() == Some("used"),
            ..Self::from_language(settings.language.as_deref())
        }
    }

    /// 按设置里的界面语言取文案。
    pub(crate) fn current() -> Self {
        Self::for_settings(&crate::settings::get_settings())
    }
}

/// 应用名：品牌名不翻译，三种语言都写原文（同前端 `APP_DISPLAY_NAME`、上游 `display_name`）。
pub(crate) fn app_display_name(app: &AppType) -> &'static str {
    match app {
        AppType::Claude => "Claude Code",
        AppType::ClaudeDesktop => "Claude Desktop",
        AppType::Codex => "Codex",
        AppType::Gemini => "Gemini CLI",
        AppType::GrokBuild => "Grok Build",
        AppType::OpenCode => "OpenCode",
        AppType::OpenClaw => "OpenClaw",
        AppType::Hermes => "Hermes",
        AppType::Pi => "Pi",
        AppType::Mcode => "MiniMax Code",
        AppType::Kimi => "Kimi Code",
        AppType::Dsh => "DeepSeek Harness",
        AppType::WorkBuddy => "WorkBuddy",
        AppType::Agy => "Antigravity",
        AppType::Omp => "Oh My Pi",
        AppType::Copilot => "Copilot CLI",
        AppType::Codebuddy => "CodeBuddy CLI",
        AppType::ZCode => "ZCode",
        AppType::Qoder => "Qoder CLI",
        AppType::StepCode => "Step Code",
    }
}

/// 按占位符填模板。
pub(crate) fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut text = template.to_string();
    for (key, value) in values {
        text = text.replace(&format!("{{{key}}}"), value);
    }
    text
}

pub(crate) fn truncate_chars(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

// ─── 快照 ────────────────────────────────────────────────────────────────────

/// 应用子菜单的样子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayMode {
    Direct,
    Route,
    /// 路由 + 自动故障转移：子菜单只读（上游 #6022）。
    Failover,
    Stack,
    /// 累加式应用：几家共存，勾 = 已写进配置，点一家 = 添加。
    Additive,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProviderEntry {
    pub id: String,
    pub name: String,
    /// 同名时补在名字后面的区分词（备注、账号或网址）。
    pub hint: Option<String>,
    pub needs_routing: bool,
    pub official: bool,
    pub blocked_from_routing: bool,
    /// 启动卡 / 官方登录卡要到应用页操作，不能写进累加式模型配置。
    pub opens_app: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProfileSection {
    pub scope: &'static str,
    /// (id, 名字)
    pub items: Vec<(String, String)>,
    pub current: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AppSnapshot {
    pub app: AppType,
    pub mode: TrayMode,
    /// 按供应商页的顺序（sort_index → created_at → name）。
    pub providers: Vec<ProviderEntry>,
    /// 在用的那家（`provider_for(InUse)`）。
    pub current_id: Option<String>,
    /// 故障转移队列（按优先级）。
    pub queue: Vec<String>,
    /// 聚合名单。
    pub stack_members: Vec<String>,
    /// 累加式应用已写进配置的那几家；读不到配置时为 `None`。
    pub added: Option<Vec<String>>,
    /// 在用那家的额度（托盘自己的额度缓存里有的话）。
    pub quota: Option<QuotaView>,
    /// 路由服务该在跑却没在跑。
    pub service_down: bool,
    /// 这个应用有问题要处理（路由服务没在跑、启动时没接上路由）：行尾写「需要处理」，不写额度。
    pub needs_attention: bool,
    pub profiles: Option<ProfileSection>,
}

impl AppSnapshot {
    pub(crate) fn current(&self) -> Option<&ProviderEntry> {
        let id = self.current_id.as_deref()?;
        self.providers.iter().find(|p| p.id == id)
    }

    /// 这个应用现在靠路由服务：路由 / 聚合中。
    pub(crate) fn uses_service(&self) -> bool {
        match self.mode {
            TrayMode::Route | TrayMode::Failover | TrayMode::Stack => true,
            TrayMode::Direct | TrayMode::Additive => false,
        }
    }
}

// ─── 问题区 ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TrayProblem {
    /// 路由服务没在跑，但有应用在用它。
    ServiceDown { port: u16 },
    /// 启动时没能接上路由 / 聚合，已退回直连。
    AttachFailed { app: AppType, stack: bool },
    /// 托盘里的切换没成功。
    SwitchFailed { app: AppType, reason: String },
    /// 点了「退出」，撤回客户端失败，服务继续运行（Web 独有）。
    QuitFailed { reason: String },
}

pub(crate) fn problem_text(texts: &TrayTexts, problem: &TrayProblem) -> String {
    match problem {
        TrayProblem::ServiceDown { port } => {
            fill(texts.problem_service_down, &[("port", &port.to_string())])
        }
        TrayProblem::AttachFailed { app, stack } => fill(
            texts.problem_attach_failed,
            &[
                ("app", app_display_name(app)),
                (
                    "mode",
                    if *stack {
                        texts.mode_stack
                    } else {
                        texts.mode_route
                    },
                ),
            ],
        ),
        TrayProblem::SwitchFailed { app, reason } => fill(
            texts.problem_switch_failed,
            &[
                ("app", app_display_name(app)),
                ("reason", &truncate_chars(reason, MAX_REASON_CHARS)),
            ],
        ),
        TrayProblem::QuitFailed { reason } => fill(
            texts.problem_quit_failed,
            &[("reason", &truncate_chars(reason, MAX_REASON_CHARS))],
        ),
    }
}

/// 点问题行去哪：路由服务 → 设置的「本地路由」分组；应用的问题 → 应用页；退出失败 → 首页。
pub(crate) fn problem_id(problem: &TrayProblem) -> String {
    match problem {
        TrayProblem::ServiceDown { .. } => "nav:settings:routing".to_string(),
        TrayProblem::AttachFailed { app, .. } => format!("nav:app:{}:attach", app.as_str()),
        TrayProblem::SwitchFailed { app, .. } => format!("nav:app:{}:failed", app.as_str()),
        TrayProblem::QuitFailed { .. } => "nav:main".to_string(),
    }
}

/// 点的是某个应用的问题行（`nav:app:<应用>:attach|failed`）：打开它的页面就算处理过了。
pub(crate) fn problem_row_app(id: &str) -> Option<AppType> {
    let rest = id.strip_prefix("nav:app:")?;
    let (app, kind) = rest.split_once(':')?;
    matches!(kind, "attach" | "failed")
        .then(|| app.parse::<AppType>().ok())
        .flatten()
}

/// 受影响的应用行尾写「需要处理」（这时不写额度，保持短）。
pub(crate) fn mark_attention(snapshots: &mut [AppSnapshot], problems: &[TrayProblem]) {
    for snapshot in snapshots.iter_mut() {
        snapshot.needs_attention = snapshot.service_down
            || problems.iter().any(|problem| {
                matches!(problem, TrayProblem::AttachFailed { app, .. } if *app == snapshot.app)
            });
    }
}

// ─── 反馈行 ──────────────────────────────────────────────────────────────────

/// 托盘里做完一个要重启才生效（或应用了项目）的操作后，下次打开菜单时最上面那行灰字。
/// 存结构不存文字：语言改了照样按新语言写。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TrayFeedback {
    /// Codex / Gemini CLI / Grok Build / Antigravity 直连切换，或 Claude Desktop 切换。
    Switched { app: AppType, name: String },
    /// 聚合换默认：发布给客户端的模型列表跟着变。
    StackDefault { app: AppType, name: String },
    /// 应用项目：同时改了供应商、MCP、Skills、提示词。
    ProfileApplied { app: AppType, name: String },
    /// 累加式应用添加了一家。
    Added { app: AppType, name: String },
}

/// 切换成功后要不要说一句：客户端只在启动时读配置的才说；Claude Code 直连、路由 / 故障转移
/// 换一家立即生效，不说。Claude Desktop 换一家都要重启 Desktop。
pub(crate) fn switch_feedback(app: &AppType, mode: TrayMode, name: String) -> Option<TrayFeedback> {
    match mode {
        TrayMode::Additive => Some(TrayFeedback::Added {
            app: app.clone(),
            name,
        }),
        TrayMode::Direct | TrayMode::Route | TrayMode::Stack if *app == AppType::ClaudeDesktop => {
            Some(TrayFeedback::Switched {
                app: app.clone(),
                name,
            })
        }
        TrayMode::Direct
            if matches!(
                app,
                AppType::Codex | AppType::Gemini | AppType::GrokBuild | AppType::Agy
            ) =>
        {
            Some(TrayFeedback::Switched {
                app: app.clone(),
                name,
            })
        }
        TrayMode::Stack => Some(TrayFeedback::StackDefault {
            app: app.clone(),
            name,
        }),
        _ => None,
    }
}

pub(crate) fn feedback_text(texts: &TrayTexts, feedback: &TrayFeedback) -> String {
    let (template, app, name) = match feedback {
        TrayFeedback::Switched { app, name } => (texts.feedback_switched, app, name),
        TrayFeedback::StackDefault { app, name } => (texts.feedback_stack_default, app, name),
        TrayFeedback::ProfileApplied { app, name } => (texts.feedback_profile, app, name),
        TrayFeedback::Added { app, name } => (texts.feedback_added, app, name),
    };
    fill(
        template,
        &[
            ("app", app_display_name(app)),
            ("name", &truncate_chars(name, MAX_NAME_CHARS)),
        ],
    )
}

/// 菜单上和具体应用无关的状态：问题区、反馈行、「退出」写不写后果。
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MenuStatus {
    pub problems: Vec<TrayProblem>,
    pub feedback: Option<TrayFeedback>,
    /// 路由服务在跑、且有应用在路由 / 聚合：「退出」写明会停止路由。
    pub routing_in_use: bool,
}

// ─── 图标圆点和悬停提示 ───────────────────────────────────────────────────────

/// 托盘图标上要显示的：有没有问题圆点、悬停提示（macOS 不设提示，主线程决定）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TrayIndicator {
    pub has_dot: bool,
    pub tooltip: String,
}

/// 悬停提示：平时 `CC Switch`，出问题时 `CC Switch · 需要处理：<问题区第一条>`。额度不算问题。
pub(crate) fn tray_tooltip(texts: &TrayTexts, problems: &[TrayProblem]) -> String {
    match problems.first() {
        None => DEFAULT_TRAY_TOOLTIP.to_string(),
        Some(problem) => truncate_chars(
            &fill(
                texts.tooltip_problem,
                &[("problem", &problem_text(texts, problem))],
            ),
            MAX_TOOLTIP_CHARS,
        ),
    }
}

pub(crate) fn tray_indicator(texts: &TrayTexts, problems: &[TrayProblem]) -> TrayIndicator {
    TrayIndicator {
        has_dot: !problems.is_empty(),
        tooltip: tray_tooltip(texts, problems),
    }
}

/// 图标 / 提示要不要动：`applied` 是托盘上现在的（有没有圆点，悬停提示），`None` = 还是建图标时
/// 的样子（无圆点、默认提示）。返回 `(要换图标, 要换提示)`，并记下新状态。
pub(crate) fn plan_indicator_update(
    applied: &mut Option<(bool, String)>,
    has_dot: bool,
    tooltip: String,
    tooltip_enabled: bool,
) -> (bool, bool) {
    let (prev_dot, prev_tip) = match applied.as_ref() {
        Some((dot, tip)) => (*dot, tip.as_str()),
        None => (
            false,
            if tooltip_enabled {
                DEFAULT_TRAY_TOOLTIP
            } else {
                ""
            },
        ),
    };
    if applied.is_some() && prev_dot == has_dot && prev_tip == tooltip {
        return (false, false);
    }
    let icon_changed = prev_dot != has_dot;
    let tooltip_changed = tooltip_enabled && prev_tip != tooltip;
    *applied = Some((has_dot, tooltip));
    (icon_changed, tooltip_changed)
}

// ─── 菜单模型 ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TrayEntry {
    Item {
        id: String,
        text: String,
        enabled: bool,
    },
    Check {
        id: String,
        text: String,
        enabled: bool,
        checked: bool,
    },
    Submenu {
        id: String,
        text: String,
        /// 应用行（T3 额度更新时按它就地改标题）。
        app: Option<AppType>,
        children: Vec<TrayEntry>,
    },
    Separator,
}

impl TrayEntry {
    pub(crate) fn item(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::Item {
            id: id.into(),
            text: text.into(),
            enabled: true,
        }
    }

    pub(crate) fn label(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::Item {
            id: id.into(),
            text: text.into(),
            enabled: false,
        }
    }

    pub(crate) fn check(
        id: impl Into<String>,
        text: impl Into<String>,
        enabled: bool,
        checked: bool,
    ) -> Self {
        Self::Check {
            id: id.into(),
            text: text.into(),
            enabled,
            checked,
        }
    }
}

fn provider_id_for(app: &AppType, provider_id: &str) -> String {
    format!("prov:{}:{provider_id}", app.as_str())
}

/// 累加式应用行上写什么：已添加几家（或读不到配置）。
fn membership_summary(texts: &TrayTexts, snapshot: &AppSnapshot) -> Option<String> {
    match snapshot.mode {
        TrayMode::Additive => Some(match &snapshot.added {
            Some(added) => fill(texts.added_count, &[("count", &added.len().to_string())]),
            None => texts.additive_unavailable.to_string(),
        }),
        _ => None,
    }
}

/// 应用行标题：`<应用全称> · [模式词 · ]<在用供应商>[ · <额度>][ · 快用完][ · 需要处理]`；
/// 累加式应用是 `<应用全称> · <已添加几家>`。
pub(crate) fn app_row_title(texts: &TrayTexts, snapshot: &AppSnapshot) -> String {
    let mut parts: Vec<String> = vec![app_display_name(&snapshot.app).to_string()];
    let mode_word = match snapshot.mode {
        TrayMode::Route | TrayMode::Failover => Some(texts.mode_route),
        TrayMode::Stack => Some(texts.mode_stack),
        TrayMode::Direct | TrayMode::Additive => None,
    };
    if let Some(word) = mode_word {
        parts.push(word.to_string());
    }
    parts.extend(membership_summary(texts, snapshot));
    if let Some(provider) = snapshot.current() {
        parts.push(truncate_chars(&provider.name, MAX_NAME_CHARS));
    }
    if snapshot.needs_attention {
        parts.push(texts.needs_attention.to_string());
    } else if let Some((quota, almost_out)) = snapshot.quota.as_ref().and_then(quota_title) {
        if !quota.is_empty() {
            parts.push(quota);
        }
        if almost_out {
            parts.push(texts.almost_out.to_string());
        }
    }
    parts.join(" · ")
}

/// 列出来的几家的显示名：截断，同名的补备注 / 账号 / 网址，再不行补序号。
pub(crate) fn display_names(providers: &[&ProviderEntry]) -> Vec<String> {
    providers
        .iter()
        .enumerate()
        .map(|(index, provider)| {
            let name = truncate_chars(&provider.name, MAX_NAME_CHARS);
            let same: Vec<usize> = providers
                .iter()
                .enumerate()
                .filter(|(_, other)| other.name.trim() == provider.name.trim())
                .map(|(i, _)| i)
                .collect();
            if same.len() < 2 {
                return name;
            }
            match provider.hint.as_deref() {
                Some(hint) => format!("{name} · {hint}"),
                None => {
                    let ordinal = same.iter().position(|i| *i == index).unwrap_or(0) + 1;
                    format!("{name} #{ordinal}")
                }
            }
        })
        .collect()
}

pub(crate) fn provider_rows(texts: &TrayTexts, snapshot: &AppSnapshot) -> Vec<TrayEntry> {
    let app = &snapshot.app;
    let current = snapshot.current_id.as_deref();
    let is_current = |p: &ProviderEntry| current == Some(p.id.as_str());
    match snapshot.mode {
        TrayMode::Direct => {
            let listed: Vec<&ProviderEntry> = snapshot.providers.iter().collect();
            let names = display_names(&listed);
            listed
                .iter()
                .zip(names)
                .map(|(p, name)| {
                    if p.needs_routing {
                        // 直连下不能直接切：在浏览器里打开应用页，弹和界面同一个「需要路由」对话框。
                        TrayEntry::item(
                            format!("nav:needs:{}:{}", app.as_str(), p.id),
                            format!("{name}{}", texts.needs_routing_suffix),
                        )
                    } else {
                        TrayEntry::check(provider_id_for(app, &p.id), name, true, is_current(p))
                    }
                })
                .collect()
        }
        TrayMode::Route => {
            let listed: Vec<&ProviderEntry> = snapshot.providers.iter().collect();
            let names = display_names(&listed);
            listed
                .iter()
                .zip(names)
                .map(|(p, name)| {
                    if p.blocked_from_routing {
                        TrayEntry::label(
                            format!("info:{}:blocked:{}", app.as_str(), p.id),
                            format!(
                                "{name}{}",
                                if p.official {
                                    texts.official_blocked_suffix
                                } else {
                                    texts.direct_only_suffix
                                }
                            ),
                        )
                    } else {
                        TrayEntry::check(provider_id_for(app, &p.id), name, true, is_current(p))
                    }
                })
                .collect()
        }
        TrayMode::Failover => {
            // 只读：只列队列，勾 = 现在路由到的那家；托盘不悄悄关掉故障转移（上游 #6022）。
            let listed: Vec<&ProviderEntry> = snapshot
                .queue
                .iter()
                .filter_map(|id| snapshot.providers.iter().find(|p| p.id == *id))
                .collect();
            let names = display_names(&listed);
            let mut rows = vec![TrayEntry::label(
                format!("info:{}:failover", app.as_str()),
                texts.failover_note,
            )];
            rows.extend(
                listed
                    .iter()
                    .zip(names)
                    .enumerate()
                    .map(|(index, (p, name))| {
                        TrayEntry::check(
                            provider_id_for(app, &p.id),
                            format!("{}. {name}", index + 1),
                            false,
                            is_current(p),
                        )
                    }),
            );
            rows
        }
        TrayMode::Stack => {
            // 只列名单里的成员和能做默认的官方卡（Codex 官方卡不能加入聚合，但能做默认）；点一家 = 设为默认。
            let listed: Vec<&ProviderEntry> = snapshot
                .providers
                .iter()
                .filter(|p| {
                    is_current(p)
                        || (!p.blocked_from_routing
                            && (snapshot.stack_members.contains(&p.id) || p.official))
                })
                .collect();
            let names = display_names(&listed);
            listed
                .iter()
                .zip(names)
                .map(|(p, name)| {
                    TrayEntry::check(provider_id_for(app, &p.id), name, true, is_current(p))
                })
                .collect()
        }
        TrayMode::Additive => {
            let listed: Vec<&ProviderEntry> = snapshot.providers.iter().collect();
            let names = display_names(&listed);
            listed
                .iter()
                .zip(names)
                .map(|(p, name)| match &snapshot.added {
                    _ if p.opens_app => {
                        TrayEntry::item(format!("nav:app:{}:card:{}", app.as_str(), p.id), name)
                    }
                    Some(added) => TrayEntry::check(
                        provider_id_for(app, &p.id),
                        name,
                        true,
                        added.contains(&p.id),
                    ),
                    // 不知道哪些已添加：同界面读不到配置时，一律不能改。
                    None => {
                        TrayEntry::label(format!("info:{}:blocked:{}", app.as_str(), p.id), name)
                    }
                })
                .collect()
        }
    }
}

pub(crate) fn app_children(
    texts: &TrayTexts,
    snapshot: &AppSnapshot,
    now: chrono::DateTime<chrono::Local>,
) -> Vec<TrayEntry> {
    let app = snapshot.app.as_str();
    let mut children = Vec::new();

    let header = match snapshot.mode {
        // 没有路由模式的应用、或者路由功能关着时只有直连，写出来没有信息量
        TrayMode::Direct
            if !snapshot.app.spec().route_mode || !crate::scope::Feature::Routing.enabled() =>
        {
            None
        }
        TrayMode::Direct => Some(texts.header_direct.to_string()),
        TrayMode::Route => Some(texts.header_route.to_string()),
        TrayMode::Failover => Some(texts.header_failover.to_string()),
        // 聚合：标题写出默认那家（勾着的就是它）；还没有默认时退回泛称。
        TrayMode::Stack => Some(match snapshot.current() {
            Some(current) => fill(
                texts.header_stack_default,
                &[("name", &truncate_chars(&current.name, MAX_NAME_CHARS))],
            ),
            None => texts.header_stack.to_string(),
        }),
        TrayMode::Additive if snapshot.added.is_none() => {
            Some(texts.additive_unavailable.to_string())
        }
        TrayMode::Additive => Some(texts.header_additive.to_string()),
    };
    if let Some(header) = header {
        children.push(TrayEntry::label(format!("info:{app}:header"), header));
    }
    children.extend(provider_rows(texts, snapshot));

    // 额度说明行：可点（打开应用页），文字才是正常对比度。
    if let Some(note) = snapshot
        .quota
        .as_ref()
        .and_then(|quota| quota_note(texts, quota, now))
    {
        children.push(TrayEntry::item(format!("nav:app:{app}:quota"), note));
    }

    if let Some(profiles) = &snapshot.profiles {
        children.push(TrayEntry::Separator);
        children.push(TrayEntry::label(
            format!("info:{app}:projects"),
            texts.projects_label,
        ));
        children.push(TrayEntry::check(
            format!("profile_none_{}", profiles.scope),
            texts.no_project_label,
            true,
            profiles.current.is_none(),
        ));
        for (id, name) in &profiles.items {
            children.push(TrayEntry::check(
                format!("profile_{}_{id}", profiles.scope),
                truncate_chars(name, MAX_NAME_CHARS),
                true,
                profiles.current.as_deref() == Some(id.as_str()),
            ));
        }
    }

    children.push(TrayEntry::Separator);
    children.push(TrayEntry::item(
        format!("nav:app:{app}"),
        fill(
            texts.open_app_page,
            &[("app", app_display_name(&snapshot.app))],
        ),
    ));
    children
}

fn app_entry(
    texts: &TrayTexts,
    snapshot: &AppSnapshot,
    now: chrono::DateTime<chrono::Local>,
) -> TrayEntry {
    let app = snapshot.app.as_str();
    if snapshot.providers.is_empty() {
        return TrayEntry::item(
            format!("nav:add:{app}"),
            format!(
                "{} · {}",
                app_display_name(&snapshot.app),
                texts.add_provider
            ),
        );
    }
    TrayEntry::Submenu {
        id: format!("submenu_{app}"),
        text: app_row_title(texts, snapshot),
        app: Some(snapshot.app.clone()),
        children: app_children(texts, snapshot, now),
    }
}

/// 顶层：问题区（最多 2 行）→ 反馈行 → 分隔线 → 在浏览器中打开 → 分隔线 → 每个应用一行 →
/// 分隔线 → 退出。
pub(crate) fn build_menu_model(
    texts: &TrayTexts,
    status: &MenuStatus,
    apps: &[AppSnapshot],
    now: chrono::DateTime<chrono::Local>,
) -> Vec<TrayEntry> {
    let mut menu = Vec::new();
    let problems = &status.problems;
    for problem in problems.iter().take(MAX_PROBLEM_ROWS) {
        menu.push(TrayEntry::item(
            problem_id(problem),
            problem_text(texts, problem),
        ));
    }
    if problems.len() > MAX_PROBLEM_ROWS {
        let count = (problems.len() - MAX_PROBLEM_ROWS).to_string();
        menu.push(TrayEntry::item(
            "nav:main",
            fill(texts.problem_more, &[("count", &count)]),
        ));
    }
    // 反馈行：灰字、不可点，只说一句结果（文案同界面 toast）。
    if let Some(feedback) = &status.feedback {
        menu.push(TrayEntry::label(
            "info:feedback",
            feedback_text(texts, feedback),
        ));
    }
    if !problems.is_empty() || status.feedback.is_some() {
        menu.push(TrayEntry::Separator);
    }

    menu.push(TrayEntry::item(SHOW_MAIN_ID, texts.show_main));
    menu.push(TrayEntry::Separator);
    if !apps.is_empty() {
        menu.extend(apps.iter().map(|snapshot| app_entry(texts, snapshot, now)));
        menu.push(TrayEntry::Separator);
    }
    // 有应用在用路由服务时把这个后果写在「退出」上。
    menu.push(TrayEntry::item(
        QUIT_ID,
        if status.routing_in_use {
            texts.quit_stops_routing
        } else {
            texts.quit
        },
    ));
    menu
}

/// tokio 侧交给主线程的一份托盘状态：菜单模型和图标上的圆点 / 悬停提示。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TrayModel {
    pub entries: Vec<TrayEntry>,
    pub indicator: TrayIndicator,
}

/// 模型里各应用行的标题（额度更新后主线程按它就地改子菜单标题）。
pub(crate) fn app_titles(entries: &[TrayEntry]) -> Vec<(AppType, String)> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            TrayEntry::Submenu {
                app: Some(app),
                text,
                ..
            } => Some((app.clone(), text.clone())),
            _ => None,
        })
        .collect()
}

/// 两份模型除了应用行标题都一样（额度更新只改了标题，就地改完就和新模型一致，不用再整建）。
pub(crate) fn same_except_titles(a: &TrayModel, b: &TrayModel) -> bool {
    let strip = |entries: &[TrayEntry]| -> Vec<TrayEntry> {
        entries
            .iter()
            .map(|entry| match entry {
                TrayEntry::Submenu {
                    id,
                    app: Some(app),
                    children,
                    ..
                } => TrayEntry::Submenu {
                    id: id.clone(),
                    text: String::new(),
                    app: Some(app.clone()),
                    children: children.clone(),
                },
                other => other.clone(),
            })
            .collect()
    };
    a.indicator == b.indicator && strip(&a.entries) == strip(&b.entries)
}

// ─── 点击 → 动作 ──────────────────────────────────────────────────────────────

/// 在浏览器里打开哪一页（前端启动时读 `?app=&intent=&providerId=` 或 `?section=`，见
/// `useUrlNavigation`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TrayNavigation {
    pub app: Option<String>,
    /// 设置分组（`routing`）
    pub section: Option<String>,
    /// `needsRoute`：弹「需要路由」对话框；`add`：开始添加供应商
    pub intent: Option<&'static str>,
    pub provider_id: Option<String>,
}

impl TrayNavigation {
    pub(crate) fn app(app: &AppType) -> Self {
        Self {
            app: Some(app.as_str().to_string()),
            ..Default::default()
        }
    }

    pub(crate) fn needs_route(app: &AppType, provider_id: &str) -> Self {
        Self {
            app: Some(app.as_str().to_string()),
            intent: Some("needsRoute"),
            provider_id: Some(provider_id.to_string()),
            ..Default::default()
        }
    }

    /// 在 `base`（`local_browser_url()`，以 `/` 结尾）上拼查询参数。
    pub(crate) fn url(&self, base: &str) -> String {
        let Ok(mut url) = url::Url::parse(base) else {
            return base.to_string();
        };
        if self.app.is_some() {
            let mut query = url.query_pairs_mut();
            if let Some(app) = &self.app {
                query.append_pair("app", app);
            }
            if let Some(intent) = self.intent {
                query.append_pair("intent", intent);
            }
            if let Some(provider_id) = &self.provider_id {
                query.append_pair("providerId", provider_id);
            }
        } else if let Some(section) = &self.section {
            url.query_pairs_mut().append_pair("section", section);
        }
        url.to_string()
    }
}

/// 点了菜单项要做的事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrayAction {
    /// 在浏览器中打开（可带应用页与意图）。主线程直接做。
    Open(TrayNavigation),
    Quit,
    /// 点一家供应商（按模式：切换 / 设为默认 / 累加式添加；故障转移只读）。
    Provider {
        app: AppType,
        provider_id: String,
    },
    /// 应用项目；`profile_id` 为 `None` 是「不使用项目」（只清当前项目标记，不动配置）。
    Profile {
        scope: String,
        profile_id: Option<String>,
    },
}

/// 解析 `nav:…` 菜单 id：`nav:main`、`nav:settings:<分组>`、`nav:app:<应用>[:…]`、
/// `nav:add:<应用>`、`nav:needs:<应用>:<供应商 id>`。
pub(crate) fn parse_nav_id(id: &str) -> Option<TrayNavigation> {
    let rest = id.strip_prefix("nav:")?;
    let mut parts = rest.splitn(3, ':');
    let kind = parts.next()?;
    let target = parts.next();
    let tail = parts.next();
    let app = |value: &str| value.parse::<AppType>().ok();
    Some(match kind {
        "main" => TrayNavigation::default(),
        "settings" => TrayNavigation {
            section: Some(target.filter(|section| !section.is_empty())?.to_string()),
            ..Default::default()
        },
        "app" => TrayNavigation::app(&app(target?)?),
        "add" => TrayNavigation {
            intent: Some("add"),
            ..TrayNavigation::app(&app(target?)?)
        },
        "needs" => TrayNavigation::needs_route(&app(target?)?, tail.filter(|id| !id.is_empty())?),
        _ => return None,
    })
}

/// 菜单项 id → 动作；说明行（`info:…`）、子菜单标题等不是动作，返回 `None`。
pub(crate) fn parse_action(id: &str) -> Option<TrayAction> {
    match id {
        SHOW_MAIN_ID => return Some(TrayAction::Open(TrayNavigation::default())),
        QUIT_ID => return Some(TrayAction::Quit),
        _ => {}
    }
    if let Some(navigation) = parse_nav_id(id) {
        return Some(TrayAction::Open(navigation));
    }
    if let Some(rest) = id.strip_prefix("prov:") {
        let (app, provider_id) = rest.split_once(':')?;
        let app = app.parse::<AppType>().ok()?;
        return (!provider_id.is_empty()).then(|| TrayAction::Provider {
            app,
            provider_id: provider_id.to_string(),
        });
    }
    // `profile_<scope>_<id>` / `profile_none_<scope>`：scope 是固定的应用 ID（不含下划线），
    // 项目 id 是 uuid，首个下划线即分界
    let suffix = id.strip_prefix("profile_")?;
    if let Some(scope) = suffix.strip_prefix("none_") {
        return Some(TrayAction::Profile {
            scope: scope.to_string(),
            profile_id: None,
        });
    }
    let (scope, profile_id) = suffix.split_once('_')?;
    (!profile_id.is_empty()).then(|| TrayAction::Profile {
        scope: scope.to_string(),
        profile_id: Some(profile_id.to_string()),
    })
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
