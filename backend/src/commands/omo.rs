use crate::app_config::AppType;
use crate::services::omo::OmoService;
use crate::services::omo::{OmoLocalFileData, SLIM, STANDARD};
use crate::store::AppState;

pub(crate) async fn read_omo_local_file_internal() -> Result<OmoLocalFileData, String> {
    OmoService::read_local_file(&STANDARD).map_err(|e| e.to_string())
}

pub(crate) async fn get_current_omo_provider_id_internal(
    state: &AppState,
) -> Result<String, String> {
    let provider = state
        .db
        .get_current_omo_provider(&AppType::OpenCode, "omo")
        .map_err(|e| e.to_string())?;
    Ok(provider.map(|p| p.id).unwrap_or_default())
}

pub(crate) async fn disable_current_omo_internal(state: &AppState) -> Result<(), String> {
    state
        .db
        .clear_omo_category_current(&AppType::OpenCode, "omo")
        .map_err(|e| e.to_string())?;
    OmoService::delete_config_file(&STANDARD).map_err(|e| e.to_string())?;
    Ok(())
}

// ── OMO Slim commands ───────────────────────────────────────

pub(crate) async fn read_omo_slim_local_file_internal() -> Result<OmoLocalFileData, String> {
    OmoService::read_local_file(&SLIM).map_err(|e| e.to_string())
}

pub(crate) async fn get_current_omo_slim_provider_id_internal(
    state: &AppState,
) -> Result<String, String> {
    let provider = state
        .db
        .get_current_omo_provider(&AppType::OpenCode, "omo-slim")
        .map_err(|e| e.to_string())?;
    Ok(provider.map(|p| p.id).unwrap_or_default())
}

pub(crate) async fn disable_current_omo_slim_internal(state: &AppState) -> Result<(), String> {
    state
        .db
        .clear_omo_category_current(&AppType::OpenCode, "omo-slim")
        .map_err(|e| e.to_string())?;
    OmoService::delete_config_file(&SLIM).map_err(|e| e.to_string())?;
    Ok(())
}
