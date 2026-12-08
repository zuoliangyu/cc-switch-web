//! 托盘菜单模型（纯数据，不依赖 muda / tao，Windows 本机能跑全部用例）。
//!
//! 照上游 `b0950d3d` 的 `src-tauri/src/tray.rs` 移植：`collect` 从数据库和设备状态读出快照
//! （[`AppSnapshot`]），[`build_menu_model`] 把快照变成纯数据的菜单（[`TrayEntry`]），`mod.rs`
//! 在主线程把它挂到 muda 原生菜单上。菜单项 id 的写法与上游一致，点击后按 [`parse_action`]
//! 解析成动作。
//!
//! 与上游的差异：「打开 CC Switch」改为「在浏览器中打开」；没有轻量模式、装更新、打开官方网站；
//! 问题区、反馈行、额度标题属于 T3（[`AppSnapshot::needs_attention`] 先留着位置）。

use crate::app_config::AppType;

/// 原生菜单不会自己截断，名字太长会把整个菜单撑宽。
pub(crate) const MAX_NAME_CHARS: usize = 32;

pub(crate) const SHOW_MAIN_ID: &str = "show_main";
pub(crate) const QUIT_ID: &str = "quit";

// ─── 文案 ────────────────────────────────────────────────────────────────────

/// 托盘菜单文本（zh / en / ja，跟设置里的界面语言走；没设时用中文，与 Web 界面的默认语言一致）。
/// 和界面同义的词照抄上游托盘的译法。模板占位：`{app}` `{name}` `{count}`。
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrayTexts {
    pub show_main: &'static str,
    pub quit: &'static str,
    /// 有应用在用路由时的「退出」：写明后果（客户端指回直连、路由停止）。
    pub quit_stops_routing: &'static str,
    pub quitting: &'static str,
    pub tooltip: &'static str,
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
    pub needs_attention: &'static str,
}

impl TrayTexts {
    pub(crate) fn from_language(language: Option<&str>) -> Self {
        match language.unwrap_or("zh") {
            lang if lang.starts_with("en") => Self {
                show_main: "Open CC Switch in Browser",
                quit: "Quit",
                quit_stops_routing: "Quit (stops routing)",
                quitting: "Quitting…",
                tooltip: "CC Switch",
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
                needs_attention: "needs attention",
            },
            lang if lang.starts_with("ja") => Self {
                show_main: "ブラウザーで CC Switch を開く",
                quit: "終了",
                quit_stops_routing: "終了（ルーティングが停止します）",
                quitting: "終了しています…",
                tooltip: "CC Switch",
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
                needs_attention: "対応が必要",
            },
            _ => Self {
                show_main: "在浏览器中打开 CC Switch",
                quit: "退出",
                quit_stops_routing: "退出（会停止路由）",
                quitting: "正在退出…",
                tooltip: "CC Switch",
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
                needs_attention: "需要处理",
            },
        }
    }

    /// 按设置里的界面语言取文案。
    pub(crate) fn current() -> Self {
        Self::from_language(crate::settings::get_settings().language.as_deref())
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
        AppType::Codebuddy => "CodeBuddy",
        AppType::ZCode => "ZCode",
        AppType::Qoder => "Qoder CLI",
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
    /// 这个应用有问题要处理（T3 的问题区填写；T2 恒为 false）。
    pub needs_attention: bool,
    pub profiles: Option<ProfileSection>,
}

impl AppSnapshot {
    pub(crate) fn current(&self) -> Option<&ProviderEntry> {
        let id = self.current_id.as_deref()?;
        self.providers.iter().find(|p| p.id == id)
    }
}

/// 菜单上和具体应用无关的状态。T3 在这里加问题区、反馈行。
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MenuStatus {
    /// 路由服务在跑、且有应用在路由 / 聚合：「退出」写明会停止路由。
    pub routing_in_use: bool,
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

/// 应用行标题：`<应用全称> · [模式词 · ]<在用供应商>[ · 需要处理]`；累加式应用是
/// `<应用全称> · <已添加几家>`。额度（T3）接在在用供应商后面。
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

pub(crate) fn app_children(texts: &TrayTexts, snapshot: &AppSnapshot) -> Vec<TrayEntry> {
    let app = snapshot.app.as_str();
    let mut children = Vec::new();

    let header = match snapshot.mode {
        // 没有路由模式的应用只有直连，写出来没有信息量
        TrayMode::Direct if !snapshot.app.spec().route_mode => None,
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

fn app_entry(texts: &TrayTexts, snapshot: &AppSnapshot) -> TrayEntry {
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
        children: app_children(texts, snapshot),
    }
}

/// 顶层：在浏览器中打开 → 分隔线 → 每个应用一行 → 分隔线 → 退出。
pub(crate) fn build_menu_model(
    texts: &TrayTexts,
    status: &MenuStatus,
    apps: &[AppSnapshot],
) -> Vec<TrayEntry> {
    let mut menu = vec![
        TrayEntry::item(SHOW_MAIN_ID, texts.show_main),
        TrayEntry::Separator,
    ];
    if !apps.is_empty() {
        menu.extend(apps.iter().map(|snapshot| app_entry(texts, snapshot)));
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

// ─── 点击 → 动作 ──────────────────────────────────────────────────────────────

/// 在浏览器里打开哪一页（前端启动时读 `?app=&intent=&providerId=`，见 `useUrlNavigation`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TrayNavigation {
    pub app: Option<String>,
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

/// 解析 `nav:…` 菜单 id：`nav:main`、`nav:app:<应用>[:…]`、`nav:add:<应用>`、
/// `nav:needs:<应用>:<供应商 id>`。
pub(crate) fn parse_nav_id(id: &str) -> Option<TrayNavigation> {
    let rest = id.strip_prefix("nav:")?;
    let mut parts = rest.splitn(3, ':');
    let kind = parts.next()?;
    let target = parts.next();
    let tail = parts.next();
    let app = |value: &str| value.parse::<AppType>().ok();
    Some(match kind {
        "main" => TrayNavigation::default(),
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
