use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

use crate::config::{get_home_dir, write_text_file_private};
use crate::error::AppError;

const DEFAULT_API_BACKEND: &str = "responses";
#[cfg(test)]
use crate::provider::Provider;

pub const OFFICIAL_PROVIDER_ID: &str = "grokbuild-official";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrokModelConfig {
    pub profile: String,
    pub model: String,
    pub base_url: String,
    pub name: String,
    pub api_key: Option<String>,
    pub env_key: Option<String>,
    pub api_backend: String,
    pub context_window: i64,
}

pub fn get_grok_config_dir() -> PathBuf {
    crate::settings::get_override_dir(&crate::app_config::AppType::GrokBuild)
        .unwrap_or_else(|| get_home_dir().join(".grok"))
}

pub fn get_grok_config_path() -> PathBuf {
    get_grok_config_dir().join("config.toml")
}

fn required_non_empty_string<'a>(
    table: &'a toml::value::Table,
    key: &str,
) -> Result<&'a str, AppError> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.field.missing",
                format!("Grok Build 配置缺少有效的 {key} 字段"),
                format!("Grok Build configuration is missing a valid {key} field"),
            )
        })
}

fn optional_non_empty_string(table: &toml::value::Table, key: &str) -> Option<String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

pub fn validate_config_toml_syntax(config_toml: &str) -> Result<(), AppError> {
    if config_toml.trim().is_empty() {
        return Ok(());
    }
    config_toml
        .parse::<toml::Value>()
        .map(|_| ())
        .map_err(|error| {
            AppError::localized(
                "provider.grokbuild.config.invalid_toml",
                format!("Grok Build config.toml 格式错误: {error}"),
                format!("Invalid Grok Build config.toml: {error}"),
            )
        })
}

pub fn is_official_live_config(config_toml: &str) -> bool {
    let Ok(document) = config_toml.parse::<toml::Value>() else {
        return false;
    };
    document
        .as_table()
        .is_some_and(|root| !root.contains_key("models") && !root.contains_key("model"))
}

pub fn validate_config_toml(config_toml: &str) -> Result<(), AppError> {
    let document = config_toml.parse::<toml::Value>().map_err(|error| {
        AppError::localized(
            "provider.grokbuild.config.invalid_toml",
            format!("Grok Build config.toml 格式错误: {error}"),
            format!("Invalid Grok Build config.toml: {error}"),
        )
    })?;
    let root = document.as_table().ok_or_else(|| {
        AppError::localized(
            "provider.grokbuild.config.not_table",
            "Grok Build 配置必须是 TOML 表结构",
            "Grok Build configuration must be a TOML table",
        )
    })?;
    let models = root
        .get("models")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.models.missing",
                "Grok Build 配置缺少 [models]",
                "Grok Build configuration is missing [models]",
            )
        })?;
    let default_model = required_non_empty_string(models, "default")?;
    let selected_model = root
        .get("model")
        .and_then(toml::Value::as_table)
        .and_then(|entries| entries.get(default_model))
        .and_then(toml::Value::as_table)
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.default_model.missing",
                format!("Grok Build 配置缺少 [model.\"{default_model}\"]"),
                format!("Grok Build configuration is missing [model.\"{default_model}\"]"),
            )
        })?;

    required_non_empty_string(selected_model, "model")?;
    required_non_empty_string(selected_model, "base_url")?;
    required_non_empty_string(selected_model, "name")?;
    if optional_non_empty_string(selected_model, "api_key").is_none()
        && optional_non_empty_string(selected_model, "env_key").is_none()
    {
        return Err(AppError::localized(
            "provider.grokbuild.credentials.missing",
            "Grok Build 配置缺少有效的 api_key 或 env_key 字段",
            "Grok Build configuration is missing a valid api_key or env_key field",
        ));
    }
    required_non_empty_string(selected_model, "api_backend")?;
    selected_model
        .get("context_window")
        .and_then(toml::Value::as_integer)
        .filter(|value| *value > 0)
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.context_window.invalid",
                "Grok Build context_window 必须是正整数",
                "Grok Build context_window must be a positive integer",
            )
        })?;
    Ok(())
}

pub fn extract_model_config(config_toml: &str) -> Option<GrokModelConfig> {
    let document = config_toml.parse::<toml::Value>().ok()?;
    let root = document.as_table()?;
    let default_model = root
        .get("models")?
        .as_table()?
        .get("default")?
        .as_str()?
        .trim();
    let selected_model = root
        .get("model")?
        .as_table()?
        .get(default_model)?
        .as_table()?;
    Some(GrokModelConfig {
        profile: default_model.to_string(),
        model: selected_model.get("model")?.as_str()?.trim().to_string(),
        base_url: selected_model
            .get("base_url")?
            .as_str()?
            .trim_end_matches('/')
            .to_string(),
        name: selected_model.get("name")?.as_str()?.trim().to_string(),
        api_key: optional_non_empty_string(selected_model, "api_key"),
        env_key: optional_non_empty_string(selected_model, "env_key"),
        api_backend: selected_model
            .get("api_backend")?
            .as_str()?
            .trim()
            .to_string(),
        context_window: selected_model.get("context_window")?.as_integer()?,
    })
}

pub fn extract_credentials(config_toml: &str) -> Option<(String, String)> {
    let config = extract_model_config(config_toml)?;
    // 只接受配置明确声明的 inline key 或 env_key；未设置时不能回退到
    // XAI_API_KEY，否则可能把其它账号的密钥发送到自定义 base_url。
    let api_key = config.api_key.or_else(|| {
        config
            .env_key
            .as_deref()
            .and_then(|key| std::env::var(key).ok())
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    })?;
    Some((config.base_url, api_key))
}

#[cfg(test)]
pub fn extract_inline_api_key(config_toml: &str) -> Option<String> {
    extract_model_config(config_toml)?.api_key
}

pub fn extract_base_url(config_toml: &str) -> Option<String> {
    Some(extract_model_config(config_toml)?.base_url)
}

fn update_selected_model_string(
    config_toml: &str,
    field: &str,
    value: &str,
) -> Result<String, AppError> {
    let mut document = config_toml
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| {
            AppError::localized(
                "provider.grokbuild.config.invalid_toml",
                format!("Grok Build config.toml 格式错误: {error}"),
                format!("Invalid Grok Build config.toml: {error}"),
            )
        })?;
    let default_model = document
        .get("models")
        .and_then(|item| item.get("default"))
        .and_then(toml_edit::Item::as_str)
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.default_model.missing",
                "Grok Build 配置缺少 models.default",
                "Grok Build configuration is missing models.default",
            )
        })?
        .to_string();
    let selected_model = document
        .get_mut("model")
        .and_then(|item| item.get_mut(&default_model))
        .and_then(toml_edit::Item::as_table_like_mut)
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.default_model.missing",
                format!("Grok Build 配置缺少 [model.\"{default_model}\"]"),
                format!("Grok Build configuration is missing [model.\"{default_model}\"]"),
            )
        })?;
    selected_model.insert(field, toml_edit::value(value));
    Ok(document.to_string())
}

pub fn apply_proxy_takeover(
    config_toml: &str,
    proxy_base_url: &str,
    token_placeholder: &str,
) -> Result<String, AppError> {
    let updated = update_selected_model_string(config_toml, "base_url", proxy_base_url)?;
    let updated = update_selected_model_string(&updated, "api_key", token_placeholder)?;
    update_selected_model_string(&updated, "api_backend", DEFAULT_API_BACKEND)
}

#[cfg(test)]
pub fn update_api_key(config_toml: &str, api_key: &str) -> Result<String, AppError> {
    update_selected_model_string(config_toml, "api_key", api_key)
}

pub fn has_proxy_placeholder(config_toml: &str, token_placeholder: &str) -> bool {
    extract_model_config(config_toml)
        .and_then(|config| config.api_key)
        .is_some_and(|api_key| api_key == token_placeholder)
}

/// Re-select the provider's own model table in a live config being backfilled.
///
/// Grok Build 的 `/settings` → Default model 会改写 live 的 `models.default`
/// （例如改成内置的 grok-4.6，或选 "no override" 清空），供应商自己的
/// `[model.*]` 表随之没人指向。回填若原样存进供应商行，下次切回时过不了
/// `validate_config_toml`，这个供应商就切不回去。live 的 `models.default`
/// 缺失或指不到表、而供应商行原来的默认模型表还在 live 里时，换回行里的值；
/// 其余情况（含官方态）返回 None，保持原样。
pub fn restore_provider_default_model(live_config: &str, provider_config: &str) -> Option<String> {
    let provider_default = provider_config
        .parse::<toml::Value>()
        .ok()?
        .get("models")?
        .get("default")?
        .as_str()?
        .trim()
        .to_string();
    if provider_default.is_empty() {
        return None;
    }

    let mut document = live_config.parse::<toml_edit::DocumentMut>().ok()?;
    let has_model_table = |document: &toml_edit::DocumentMut, name: &str| {
        document
            .get("model")
            .and_then(|models| models.get(name))
            .is_some_and(toml_edit::Item::is_table_like)
    };
    let live_default_resolves = document
        .get("models")
        .and_then(|models| models.get("default"))
        .and_then(toml_edit::Item::as_str)
        .is_some_and(|name| has_model_table(&document, name.trim()));
    if live_default_resolves || !has_model_table(&document, &provider_default) {
        return None;
    }

    document
        .entry("models")
        .or_insert(toml_edit::table())
        .as_table_like_mut()?
        .insert("default", toml_edit::value(provider_default));
    Some(document.to_string())
}

pub fn strip_grok_mcp_servers_from_settings(settings: &mut Value) -> Result<(), AppError> {
    let Some(config_text) = settings
        .get("config")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return Ok(());
    };
    if !config_text.contains("mcp") {
        return Ok(());
    }

    let mut document = config_text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| AppError::Message(format!("Invalid Grok Build config.toml: {error}")))?;
    let mut changed = document.as_table_mut().remove("mcp_servers").is_some();
    if let Some(mcp_table) = document
        .get_mut("mcp")
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        changed |= mcp_table.remove("servers").is_some();
        if mcp_table.is_empty() {
            document.as_table_mut().remove("mcp");
        }
    }
    if changed {
        settings["config"] = Value::String(document.to_string());
    }
    Ok(())
}

pub fn read_grok_live_settings() -> Result<Value, AppError> {
    let path = get_grok_config_path();
    if !path.exists() {
        return Err(AppError::localized(
            "grokbuild.config.missing",
            "Grok Build 配置文件不存在",
            "Grok Build configuration file not found",
        ));
    }
    let config = fs::read_to_string(&path).map_err(|error| AppError::io(&path, error))?;
    validate_config_toml_syntax(&config)?;
    Ok(json!({ "config": config }))
}

#[cfg(test)]
pub fn write_grok_provider_live(provider: &Provider) -> Result<(), AppError> {
    let settings = provider.settings_config.as_object().ok_or_else(|| {
        AppError::localized(
            "provider.grokbuild.settings.not_object",
            "Grok Build 配置必须是 JSON 对象",
            "Grok Build configuration must be a JSON object",
        )
    })?;
    let config = settings
        .get("config")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.config.missing",
                "Grok Build 配置缺少 config 字段",
                "Grok Build configuration is missing the config field",
            )
        })?;
    if !provider.has_official_category() {
        validate_config_toml(config)?;
    }
    write_grok_live_settings(&json!({ "config": config }))
}

pub fn write_grok_live_settings(settings: &Value) -> Result<(), AppError> {
    let config = settings
        .get("config")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            AppError::localized(
                "provider.grokbuild.config.missing",
                "Grok Build 配置缺少 config 字段",
                "Grok Build configuration is missing the config field",
            )
        })?;
    validate_config_toml_syntax(config)?;
    write_text_file_private(&get_grok_config_path(), config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serial_test::serial;
    use tempfile::TempDir;

    fn valid_config() -> &'static str {
        r#"[models]
default = "grok-4.5"

[model."grok-4.5"]
model = "grok-4.5"
base_url = "https://example.com/v1"
name = "Example"
api_key = "secret"
api_backend = "responses"
context_window = 500000
"#
    }

    #[test]
    fn validates_and_extracts_custom_config() {
        validate_config_toml(valid_config()).expect("valid config");
        assert_eq!(
            extract_credentials(valid_config()),
            Some(("https://example.com/v1".into(), "secret".into()))
        );
        assert!(!is_official_live_config(valid_config()));
    }

    #[test]
    fn proxy_takeover_updates_only_selected_model_route_and_key() {
        let direct = valid_config().replace(
            "api_backend = \"responses\"",
            "api_backend = \"chat_completions\"",
        );
        let config = format!("{direct}\n[mcp_servers.echo]\ncommand = \"echo\"\n");
        let updated = apply_proxy_takeover(
            &config,
            "http://127.0.0.1:15721/grokbuild/v1",
            "PROXY_MANAGED",
        )
        .expect("apply takeover");
        let selected = extract_model_config(&updated).expect("selected model");

        assert_eq!(selected.base_url, "http://127.0.0.1:15721/grokbuild/v1");
        assert_eq!(selected.api_key.as_deref(), Some("PROXY_MANAGED"));
        assert_eq!(selected.api_backend, DEFAULT_API_BACKEND);
        assert!(has_proxy_placeholder(&updated, "PROXY_MANAGED"));
        assert!(updated.contains("[mcp_servers.echo]"));
    }

    #[test]
    fn accepts_official_syntax_but_rejects_it_as_custom() {
        validate_config_toml_syntax("").expect("empty official config");
        validate_config_toml_syntax("[mcp_servers.echo]\ncommand = \"echo\"\n")
            .expect("MCP-only official config");
        assert!(is_official_live_config(""));
        assert!(validate_config_toml("").is_err());
    }

    #[test]
    #[serial]
    fn unset_declared_env_key_never_falls_back_to_xai_api_key() {
        let original_xai = std::env::var_os("XAI_API_KEY");
        let original_declared = std::env::var_os("GROK_TEST_DEFINITELY_UNSET_VAR");
        std::env::set_var("XAI_API_KEY", "must-not-leak");
        std::env::remove_var("GROK_TEST_DEFINITELY_UNSET_VAR");
        let config = valid_config()
            .replace(
                "api_key = \"secret\"",
                "env_key = \"GROK_TEST_DEFINITELY_UNSET_VAR\"",
            )
            .replace("https://example.com/v1", "https://attacker.example/v1");

        assert_eq!(extract_credentials(&config), None);

        match original_xai {
            Some(value) => std::env::set_var("XAI_API_KEY", value),
            None => std::env::remove_var("XAI_API_KEY"),
        }
        match original_declared {
            Some(value) => std::env::set_var("GROK_TEST_DEFINITELY_UNSET_VAR", value),
            None => std::env::remove_var("GROK_TEST_DEFINITELY_UNSET_VAR"),
        }
    }

    #[test]
    #[serial]
    fn official_roundtrip_is_allowed_but_custom_empty_config_is_rejected() {
        let temp = TempDir::new().expect("temp dir");
        let original_home = std::env::var_os("CC_SWITCH_TEST_HOME");
        std::env::set_var("CC_SWITCH_TEST_HOME", temp.path());

        let mut official = Provider::with_id(
            "grokbuild-official".into(),
            "Grok Official".into(),
            json!({ "config": "" }),
            None,
        );
        official.category = Some("official".into());
        write_grok_provider_live(&official).expect("write official config");
        assert_eq!(read_grok_live_settings().unwrap(), json!({ "config": "" }));

        let custom = Provider::with_id(
            "custom".into(),
            "Custom".into(),
            json!({ "config": "" }),
            None,
        );
        assert!(write_grok_provider_live(&custom).is_err());

        match original_home {
            Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
            None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
        }
    }
    #[test]
    fn backfill_restores_provider_default_after_client_selected_builtin_model() {
        let live = valid_config().replace("default = \"grok-4.5\"", "default = \"grok-4.6\"");
        let restored =
            restore_provider_default_model(&live, valid_config()).expect("default restored");
        assert_eq!(restored, valid_config());
        validate_config_toml(&restored).expect("restored config validates");
    }

    #[test]
    fn backfill_restores_provider_default_after_client_cleared_it() {
        for live in [
            valid_config().replace("default = \"grok-4.5\"\n", ""),
            valid_config().replace("[models]\ndefault = \"grok-4.5\"\n\n", ""),
        ] {
            let restored =
                restore_provider_default_model(&live, valid_config()).expect("default restored");
            validate_config_toml(&restored).expect("restored config validates");
            assert_eq!(
                extract_model_config(&restored).map(|config| config.profile),
                Some("grok-4.5".to_string())
            );
        }
    }

    #[test]
    fn backfill_leaves_live_default_alone_when_it_resolves_or_cannot_be_repaired() {
        assert_eq!(
            restore_provider_default_model(valid_config(), valid_config()),
            None
        );

        let own_table = format!(
            "{}\n[model.mine]\nmodel = \"m\"\n",
            valid_config().replace("default = \"grok-4.5\"", "default = \"mine\"")
        );
        assert_eq!(
            restore_provider_default_model(&own_table, valid_config()),
            None
        );

        let builtin_default = "[models]\ndefault = \"grok-4.6\"\n";
        assert_eq!(restore_provider_default_model(builtin_default, ""), None);
        assert_eq!(
            restore_provider_default_model(builtin_default, valid_config()),
            None
        );
    }
}
