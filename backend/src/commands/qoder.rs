//! Qoder CLI 的供应商命令。卡片的增删改、添加 / 移除走通用供应商命令
//! （`services::provider::qoder`），这里只有「设为默认」：Qoder 的一家供应商可以有多个模型，
//! 要连模型一起选。Web 版：上游 Tauri 命令改为内部函数，由 `POST /api/qoder/default-model` 调用；
//! 另有 Web 专有的应用页接入状态。
use crate::services::provider::ProviderService;
use crate::store::AppState;
use serde::Serialize;

/// 把所选版本的默认模型（`model.name`）设为这张卡：自带模型卡用 `model`（不传时用它的默认模型），
/// 官方账号卡改回 `auto`。
pub(crate) fn set_qoder_default_model_internal(
    state: &AppState,
    provider_id: &str,
    model: Option<&str>,
) -> Result<(), String> {
    ProviderService::set_qoder_default(state, provider_id, model).map_err(|error| error.to_string())
}

/// 应用页 Qoder 行的接入状态（Web 专有；上游走通用 `get_config_status`）：当前版本的数据目录
/// 和其中的 settings.json 是否存在。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QoderConfigStatus {
    pub exists: bool,
    pub path: String,
    pub edition: crate::qoder_config::QoderEdition,
}

pub(crate) fn qoder_config_status_internal() -> QoderConfigStatus {
    let edition = crate::qoder_config::current_edition();
    let directory = crate::qoder_config::data_dir(edition);
    QoderConfigStatus {
        exists: directory.join("settings.json").exists(),
        path: directory.to_string_lossy().into_owned(),
        edition,
    }
}
