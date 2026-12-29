use crate::app_config::AppType;
use crate::services::mcp::McpService;
use crate::store::AppState;
use indexmap::IndexMap;
use std::str::FromStr;

// ============================================================================
// v3.7.0 新增：统一 MCP 管理命令
// ============================================================================

use crate::app_config::McpServer;

pub(crate) async fn get_mcp_servers_internal(
    state: &AppState,
) -> Result<IndexMap<String, McpServer>, String> {
    McpService::get_all_servers(state).map_err(|e| e.to_string())
}

/// 库里读不出来的 MCP 服务器（只给界面展示、删除；上游 fca6b1bb 的 `get_unreadable_mcp_servers`）。
pub(crate) async fn get_unreadable_mcp_servers_internal(
    state: &AppState,
) -> Result<Vec<crate::database::UnreadableEntry>, String> {
    McpService::list_unreadable(state).map_err(|e| e.to_string())
}

/// 只读列出各应用里还没纳入管理的 MCP，不导入，也不写任何配置。
pub(crate) async fn scan_unmanaged_mcp_servers_internal(
    state: AppState,
) -> Result<crate::services::mcp::McpDiscoveryResult, String> {
    tokio::task::spawn_blocking(move || McpService::scan_unmanaged(&state))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// 添加或更新 MCP 服务器
pub(crate) async fn upsert_mcp_server_internal(
    state: &AppState,
    server: McpServer,
) -> Result<(), String> {
    McpService::upsert_server(state, server).map_err(|e| e.to_string())
}

/// 删除 MCP 服务器
pub(crate) async fn delete_mcp_server_internal(
    state: &AppState,
    id: String,
) -> Result<bool, String> {
    McpService::delete_server(state, &id).map_err(|e| e.to_string())
}

/// 切换 MCP 服务器在指定应用的启用状态
pub(crate) async fn toggle_mcp_app_internal(
    state: &AppState,
    server_id: String,
    app: String,
    enabled: bool,
) -> Result<(), String> {
    let app_ty = AppType::from_str(&app).map_err(|e| e.to_string())?;
    McpService::toggle_app_locked(state, &server_id, app_ty, enabled)
        .await
        .map_err(|e| e.to_string())
}

/// 从所有应用导入 MCP 服务器（复用已有的导入逻辑）。
/// 传 `ids` 时只导入这些名字（MCP 页勾选导入），不传时导入全部。
pub(crate) async fn import_mcp_from_apps_internal(
    state: &AppState,
    ids: Option<Vec<String>>,
) -> Result<usize, String> {
    let selection = ids.map(|ids| ids.into_iter().collect::<std::collections::HashSet<_>>());
    McpService::import_selected(state, selection.as_ref()).map_err(|error| error.to_string())
}
