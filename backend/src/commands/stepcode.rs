//! Step Code 的供应商状态与「设为默认」。Web 版：上游 Tauri 命令改为内部函数，由
//! `GET /api/stepcode/state`、`POST /api/stepcode/default-model` 调用。
use crate::error::AppError;
use crate::services::provider::ProviderService;
use crate::stepcode_config as cfg;
use crate::store::AppState;
use serde::Serialize;
use std::collections::BTreeSet;

/// 在 Pi 的状态之外，加上 Step Code 自己存的凭据和模型路由规则。凭据只给供应商标识。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StepCodeCurrentState {
    pub enabled_provider_ids: Vec<String>,
    pub default_provider_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    pub native_auth_provider_ids: Vec<String>,
    pub reserved_default_model_ids: BTreeSet<String>,
}

fn current_state(state: &AppState) -> Result<StepCodeCurrentState, AppError> {
    let _guard = futures::executor::block_on(state.proxy_service.lock_switch_for_app("stepcode"));
    let providers = cfg::get_providers()?;
    let reserved_default_model_ids = providers
        .values()
        .flat_map(cfg::model_ids)
        .filter(|id| cfg::is_builtin_model(id))
        .map(str::to_owned)
        .collect();
    let (default_provider_id, default_model) = match cfg::read_stepcode_native_defaults() {
        Ok(defaults) => (defaults.default_provider, defaults.default_model),
        Err(error) => {
            // 错误里不含 TOML 原文；再去掉换行，日志保持一行
            let sanitized = error.to_string().replace(['\r', '\n'], " ");
            log::warn!("Failed to read Step Code default provider: {sanitized}");
            (None, None)
        }
    };
    Ok(StepCodeCurrentState {
        enabled_provider_ids: providers.into_keys().collect(),
        default_provider_id,
        default_model,
        native_auth_provider_ids: cfg::native_auth_provider_ids(),
        reserved_default_model_ids,
    })
}

pub(crate) fn get_stepcode_current_state_internal(
    state: &AppState,
) -> Result<StepCodeCurrentState, String> {
    current_state(state).map_err(|error| error.to_string())
}

pub(crate) fn set_stepcode_default_model_internal(
    state: &AppState,
    provider_id: &str,
    model_id: Option<&str>,
) -> Result<bool, String> {
    ProviderService::set_stepcode_default_model(state, provider_id, model_id)
        .map(|()| true)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::stepcode_config::test_support::TestAgentDir;
    use serial_test::serial;
    use std::fs;
    use std::sync::Arc;

    fn write(models: &str, config: &str) {
        let root = crate::stepcode_config::get_stepcode_config_root().unwrap();
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("models.json"), models).unwrap();
        fs::write(root.join("config.toml"), config).unwrap();
    }

    #[test]
    #[serial]
    fn state_reports_routing_conflicts_and_auth_ids_without_credentials() {
        let _agent = TestAgentDir::new();
        let _env = crate::test_support::EnvVars::new().remove("STEPCODE_AUTH_PATH");
        let state = AppState::new(Arc::new(Database::memory().unwrap()));
        write(
            r#"{"providers":{"custom":{"models":[{"id":"STEP-3.5-FLASH:high"},{"id":"step-5"}]}}}"#,
            "",
        );
        fs::write(
            cfg::get_stepcode_auth_path().unwrap(),
            r#"{
            "step":{"type":"oauth","access":"fixture"},
            "custom":{"type":"api_key","key":"fixture"},
            "inactive":{"type":"oauth","access":"fixture"},
            "empty":{"type":"api_key","key":" "},
            "invalid":{"type":"oauth","key":"fixture"}
        }"#,
        )
        .unwrap();
        let data = serde_json::to_value(current_state(&state).unwrap()).unwrap();
        assert_eq!(
            data["reservedDefaultModelIds"],
            serde_json::json!(["STEP-3.5-FLASH:high"])
        );
        assert_eq!(
            data["nativeAuthProviderIds"],
            serde_json::json!(["custom", "inactive"])
        );
        assert!(!data.to_string().contains("fixture"));
    }

    #[test]
    #[serial]
    fn state_exposes_explicit_providers_and_tolerates_builtin_default() {
        let _agent = TestAgentDir::new();
        let state = AppState::new(Arc::new(Database::memory().unwrap()));
        write(
            r#"{"providers":{"managed":{"baseUrl":"https://api.example.com/v1","api":"openai-completions","models":[{"id":"model-a"}]},"native":{"baseUrl":"https://native.example"}}}"#,
            "defaultProvider = \"managed\"\ndefaultModel = \"model-a\"\n",
        );
        let current = current_state(&state).unwrap();
        assert_eq!(current.enabled_provider_ids, vec!["managed", "native"]);
        assert_eq!(current.default_provider_id.as_deref(), Some("managed"));
        assert_eq!(current.default_model.as_deref(), Some("model-a"));

        write(
            r#"{"providers":{}}"#,
            "defaultProvider = \"step\"\ndefaultModel = \"step-3.5-flash\"\n",
        );
        let builtin = current_state(&state).unwrap();
        assert!(builtin.enabled_provider_ids.is_empty());
        assert_eq!(builtin.default_provider_id.as_deref(), Some("step"));
        assert_eq!(builtin.default_model.as_deref(), Some("step-3.5-flash"));

        // config.toml 写坏了，启用状态照样能读
        write(
            r#"{"providers":{"managed":{"baseUrl":"https://api.example.com/v1"}}}"#,
            "apiKey = \"sk-secret\" = broken\n",
        );
        let degraded = current_state(&state).unwrap();
        assert_eq!(degraded.enabled_provider_ids, vec!["managed"]);
        assert_eq!(degraded.default_provider_id, None);
        assert_eq!(degraded.default_model, None);
    }
}
