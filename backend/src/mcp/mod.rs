//! MCP (Model Context Protocol) 服务器管理模块
//!
//! 本模块负责 MCP 服务器配置的验证、同步和导入导出。
//!
//! ## 模块结构
//!
//! - `validation` - 服务器配置验证
//! - `claude` - Claude MCP 同步和导入
//! - `codex` - Codex MCP 同步和导入（含 TOML 转换）
//! - `gemini` - Gemini MCP 同步和导入
//! - `opencode` - OpenCode MCP 同步和导入（含 local/remote 格式转换）
//! - `zcode` - ZCode MCP 同步和导入（标准 stdio 格式，直接透传）

mod claude;
mod codex;
mod gemini;
mod grokbuild;
mod opencode;
pub(crate) mod validation;

use std::collections::HashMap;

use crate::app_config::{AppType, McpApps, McpServer};

pub(crate) type ImportedMcpServers = HashMap<String, McpServer>;

pub(crate) fn merge_imported_server(
    servers: &mut ImportedMcpServers,
    id: &str,
    spec: serde_json::Value,
    app: AppType,
) -> bool {
    if let Some(existing) = servers.get_mut(id) {
        if !existing.apps.is_enabled_for(&app) {
            existing.apps.set_enabled_for(&app, true);
            return true;
        }
        return false;
    }

    servers.insert(
        id.to_string(),
        McpServer {
            id: id.to_string(),
            name: id.to_string(),
            server: spec,
            apps: McpApps {
                claude: matches!(app, AppType::Claude),
                codex: matches!(app, AppType::Codex),
                gemini: matches!(app, AppType::Gemini),
                grokbuild: matches!(app, AppType::GrokBuild),
                opencode: matches!(app, AppType::OpenCode),
                hermes: false,
                mcode: false,
                pi: false,
                kimi: false,
                agy: false,
                omp: false,
                dsh: false,
                copilot: false,
                workbuddy: false,
                codebuddy: false,
                zcode: false,
                qoder: false,
                stepcode: false,
            },
            description: None,
            homepage: None,
            docs: None,
            tags: Vec::new(),
        },
    );
    true
}

// 仅 crate 内部服务层会调用这些同步/导入函数
pub(crate) use claude::{
    import_from_claude, remove_server_from_claude, sync_single_server_to_claude,
};
pub(crate) use codex::{import_from_codex, remove_server_from_codex, sync_single_server_to_codex};
pub(crate) use gemini::{
    import_from_gemini, remove_server_from_gemini, sync_single_server_to_gemini,
};
pub(crate) use grokbuild::{
    adopt_imported_desktop_server, import_from_grokbuild, remove_server_from_grokbuild,
    sync_single_server_to_grokbuild,
};
pub(crate) use opencode::{
    import_from_opencode, remove_server_from_opencode, sync_single_server_to_opencode,
};

/// 导入范围：`None` 导入文件里的全部条目，`Some` 只导入列出的名字（MCP 页勾选导入）
pub(crate) type ImportSelection<'a> = Option<&'a std::collections::HashSet<String>>;

/// 这个名字不在勾选范围里，导入时整条跳过（连「已有同名、只勾上这个应用」也不做）
pub(crate) fn outside_selection(selection: ImportSelection<'_>, id: &str) -> bool {
    selection.is_some_and(|ids| !ids.contains(id))
}

pub(crate) mod agy;
pub(crate) mod codebuddy;
pub(crate) mod copilot;
pub(crate) mod dsh;
mod json_file;
pub(crate) mod kimi;
pub(crate) mod mcode;
pub(crate) mod omp;
pub(crate) mod pi;
pub(crate) mod qoder;
pub(crate) mod stepcode;
pub(crate) mod workbuddy;
pub(crate) mod zcode;
