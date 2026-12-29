//! Live configuration operations
//!
//! Handles reading and writing live configuration files for Claude, Codex, and Gemini.

use serde_json::{json, Value};
use toml_edit::{DocumentMut, Item, TableLike};

use crate::app_config::AppType;
use crate::codex_config::get_codex_auth_path;
use crate::config::{get_claude_settings_path, read_json_file};
use crate::database::Database;
use crate::error::AppError;
use crate::provider::Provider;
use crate::services::mcp::McpService;
use crate::store::AppState;

use super::normalize_claude_models_in_value;

pub(crate) fn provider_exists_in_live_config(
    app_type: &AppType,
    provider_id: &str,
) -> Result<bool, AppError> {
    match app_type {
        AppType::OpenCode => crate::opencode_config::get_providers()
            .map(|providers| providers.contains_key(provider_id)),
        AppType::OpenClaw => crate::openclaw_config::get_providers()
            .map(|providers| providers.contains_key(provider_id)),
        AppType::Hermes => crate::hermes_config::get_providers()
            .map(|providers| providers.contains_key(provider_id)),
        AppType::Mcode => crate::mcode_config::get_providers()
            .map(|providers| providers.contains_key(provider_id)),
        AppType::Kimi => {
            crate::kimi_config::get_providers().map(|providers| providers.contains_key(provider_id))
        }
        AppType::Dsh => {
            crate::dsh_config::get_providers().map(|providers| providers.contains_key(provider_id))
        }
        AppType::Omp => Ok(crate::omp_config::get_providers()?.contains_key(provider_id)),
        AppType::StepCode => crate::stepcode_config::provider_exists(provider_id),
        AppType::Copilot => crate::copilot_config::provider_key_exists(provider_id),
        AppType::WorkBuddy => crate::workbuddy_config::get_providers()
            .map(|providers| providers.contains_key(provider_id)),
        AppType::Codebuddy => crate::codebuddy_config::provider_key_exists(provider_id),
        AppType::ZCode => crate::zcode_config::get_providers()
            .map(|providers| providers.contains_key(provider_id)),
        AppType::Qoder => crate::qoder_models::providers(crate::qoder_config::current_edition())
            .map(|providers| providers.contains_key(provider_id)),
        // 切换式应用的 live 只有当前那一家，没有按标识存的条目。
        AppType::Claude
        | AppType::ClaudeDesktop
        | AppType::Codex
        | AppType::Gemini
        | AppType::GrokBuild
        | AppType::Agy => Ok(false),
        // Web 的 Pi 启用状态由 `services::provider::pi` 自己判断，这里一直按不在 live 处理。
        AppType::Pi => Ok(false),
    }
}

/// 只从累加式应用的 live 配置里删掉这家供应商的条目，不动 DB。
///
/// Pi、Omp、Kimi、DSH、Copilot 的条目和 DB 由各自的服务在同一个操作里提交，调用方在走到
/// 这里之前就分流了；切换式应用没有按标识存的条目。这些应用都报错，不静默跳过。
pub(crate) fn remove_provider_from_live(
    app_type: &AppType,
    provider_id: &str,
) -> Result<(), AppError> {
    match app_type {
        AppType::OpenCode => remove_opencode_provider_from_live(provider_id),
        AppType::OpenClaw => remove_openclaw_provider_from_live(provider_id),
        AppType::Hermes => remove_hermes_provider_from_live(provider_id),
        AppType::Mcode => crate::mcode_config::remove_provider(provider_id),
        AppType::WorkBuddy => crate::workbuddy_config::remove_provider(provider_id),
        AppType::Codebuddy => crate::codebuddy_config::remove_provider(provider_id),
        AppType::ZCode => crate::zcode_config::remove_provider(provider_id),
        AppType::Claude
        | AppType::ClaudeDesktop
        | AppType::Codex
        | AppType::Gemini
        | AppType::GrokBuild
        | AppType::Pi
        | AppType::Kimi
        | AppType::Dsh
        | AppType::Agy
        | AppType::Omp
        | AppType::Qoder
        | AppType::StepCode
        | AppType::Copilot => Err(AppError::Message(format!(
            "App {} does not support remove from live config",
            app_type.as_str()
        ))),
    }
}

fn json_is_subset(target: &Value, source: &Value) -> bool {
    match source {
        Value::Object(source_map) => {
            let Some(target_map) = target.as_object() else {
                return false;
            };
            source_map.iter().all(|(key, source_value)| {
                target_map
                    .get(key)
                    .is_some_and(|target_value| json_is_subset(target_value, source_value))
            })
        }
        Value::Array(source_arr) => {
            let Some(target_arr) = target.as_array() else {
                return false;
            };
            json_array_contains_subset(target_arr, source_arr)
        }
        _ => target == source,
    }
}

fn json_array_contains_subset(target_arr: &[Value], source_arr: &[Value]) -> bool {
    let mut matched = vec![false; target_arr.len()];

    source_arr.iter().all(|source_item| {
        if let Some((index, _)) = target_arr.iter().enumerate().find(|(index, target_item)| {
            !matched[*index] && json_is_subset(target_item, source_item)
        }) {
            matched[index] = true;
            true
        } else {
            false
        }
    })
}

fn json_remove_array_items(target_arr: &mut Vec<Value>, source_arr: &[Value]) {
    for source_item in source_arr {
        if let Some(index) = target_arr
            .iter()
            .position(|target_item| json_is_subset(target_item, source_item))
        {
            target_arr.remove(index);
        }
    }
}

fn json_deep_merge(target: &mut Value, source: &Value) {
    match (target, source) {
        (Value::Object(target_map), Value::Object(source_map)) => {
            for (key, source_value) in source_map {
                match target_map.get_mut(key) {
                    Some(target_value) => json_deep_merge(target_value, source_value),
                    None => {
                        target_map.insert(key.clone(), source_value.clone());
                    }
                }
            }
        }
        (target_value, source_value) => {
            *target_value = source_value.clone();
        }
    }
}

fn json_deep_remove(target: &mut Value, source: &Value) {
    let (Some(target_map), Some(source_map)) = (target.as_object_mut(), source.as_object()) else {
        return;
    };

    for (key, source_value) in source_map {
        let mut remove_key = false;

        if let Some(target_value) = target_map.get_mut(key) {
            if source_value.is_object() && target_value.is_object() {
                json_deep_remove(target_value, source_value);
                remove_key = target_value.as_object().is_some_and(|obj| obj.is_empty());
            } else if let (Some(target_arr), Some(source_arr)) =
                (target_value.as_array_mut(), source_value.as_array())
            {
                json_remove_array_items(target_arr, source_arr);
                remove_key = target_arr.is_empty();
            } else if json_is_subset(target_value, source_value) {
                remove_key = true;
            }
        }

        if remove_key {
            target_map.remove(key);
        }
    }
}

fn toml_value_is_subset(target: &toml_edit::Value, source: &toml_edit::Value) -> bool {
    match (target, source) {
        (toml_edit::Value::String(target), toml_edit::Value::String(source)) => {
            target.value() == source.value()
        }
        (toml_edit::Value::Integer(target), toml_edit::Value::Integer(source)) => {
            target.value() == source.value()
        }
        (toml_edit::Value::Float(target), toml_edit::Value::Float(source)) => {
            target.value() == source.value()
        }
        (toml_edit::Value::Boolean(target), toml_edit::Value::Boolean(source)) => {
            target.value() == source.value()
        }
        (toml_edit::Value::Datetime(target), toml_edit::Value::Datetime(source)) => {
            target.value() == source.value()
        }
        (toml_edit::Value::Array(target), toml_edit::Value::Array(source)) => {
            toml_array_contains_subset(target, source)
        }
        (toml_edit::Value::InlineTable(target), toml_edit::Value::InlineTable(source)) => {
            source.iter().all(|(key, source_item)| {
                target
                    .get(key)
                    .is_some_and(|target_item| toml_value_is_subset(target_item, source_item))
            })
        }
        _ => false,
    }
}

fn toml_array_contains_subset(target: &toml_edit::Array, source: &toml_edit::Array) -> bool {
    let mut matched = vec![false; target.len()];
    let target_items: Vec<&toml_edit::Value> = target.iter().collect();

    source.iter().all(|source_item| {
        if let Some((index, _)) = target_items
            .iter()
            .enumerate()
            .find(|(index, target_item)| {
                !matched[*index] && toml_value_is_subset(target_item, source_item)
            })
        {
            matched[index] = true;
            true
        } else {
            false
        }
    })
}

fn toml_remove_array_items(target: &mut toml_edit::Array, source: &toml_edit::Array) {
    for source_item in source.iter() {
        let index = {
            let target_items: Vec<&toml_edit::Value> = target.iter().collect();
            target_items
                .iter()
                .enumerate()
                .find(|(_, target_item)| toml_value_is_subset(target_item, source_item))
                .map(|(index, _)| index)
        };

        if let Some(index) = index {
            target.remove(index);
        }
    }
}

fn toml_item_is_subset(target: &Item, source: &Item) -> bool {
    if let Some(source_table) = source.as_table_like() {
        let Some(target_table) = target.as_table_like() else {
            return false;
        };
        return source_table.iter().all(|(key, source_item)| {
            target_table
                .get(key)
                .is_some_and(|target_item| toml_item_is_subset(target_item, source_item))
        });
    }

    match (target.as_value(), source.as_value()) {
        (Some(target_value), Some(source_value)) => {
            toml_value_is_subset(target_value, source_value)
        }
        _ => false,
    }
}

fn merge_toml_item(target: &mut Item, source: &Item) {
    if let Some(source_table) = source.as_table_like() {
        if let Some(target_table) = target.as_table_like_mut() {
            merge_toml_table_like(target_table, source_table);
            return;
        }
    }

    *target = source.clone();
}

fn merge_toml_table_like(target: &mut dyn TableLike, source: &dyn TableLike) {
    for (key, source_item) in source.iter() {
        match target.get_mut(key) {
            Some(target_item) => merge_toml_item(target_item, source_item),
            None => {
                target.insert(key, source_item.clone());
            }
        }
    }
}

fn remove_toml_item(target: &mut Item, source: &Item) {
    if let Some(source_table) = source.as_table_like() {
        if let Some(target_table) = target.as_table_like_mut() {
            remove_toml_table_like(target_table, source_table);
            if target_table.is_empty() {
                *target = Item::None;
            }
            return;
        }
    }

    if let Some(source_value) = source.as_value() {
        let mut remove_item = false;

        if let Some(target_value) = target.as_value_mut() {
            match (target_value, source_value) {
                (toml_edit::Value::Array(target_arr), toml_edit::Value::Array(source_arr)) => {
                    toml_remove_array_items(target_arr, source_arr);
                    remove_item = target_arr.is_empty();
                }
                (target_value, source_value)
                    if toml_value_is_subset(target_value, source_value) =>
                {
                    remove_item = true;
                }
                _ => {}
            }
        }

        if remove_item {
            *target = Item::None;
        }
    }
}

fn remove_toml_table_like(target: &mut dyn TableLike, source: &dyn TableLike) {
    let keys: Vec<String> = source.iter().map(|(key, _)| key.to_string()).collect();

    for key in keys {
        let mut remove_key = false;
        if let (Some(target_item), Some(source_item)) = (target.get_mut(&key), source.get(&key)) {
            remove_toml_item(target_item, source_item);
            remove_key = target_item.is_none()
                || target_item
                    .as_table_like()
                    .is_some_and(|table_like| table_like.is_empty());
        }

        if remove_key {
            target.remove(&key);
        }
    }
}

/// 在编辑器的 config.toml 文本中结构化合并或剥离通用配置片段。
/// 使用 toml_edit 保留用户注释和键顺序。
pub fn update_toml_common_config_snippet(
    config_toml: &str,
    snippet_toml: &str,
    enabled: bool,
) -> Result<String, AppError> {
    let trimmed = snippet_toml.trim();
    if trimmed.is_empty() {
        return Ok(config_toml.to_string());
    }

    let mut target_doc = if config_toml.trim().is_empty() {
        DocumentMut::new()
    } else {
        config_toml
            .parse::<DocumentMut>()
            .map_err(|error| AppError::Message(format!("Invalid Codex config.toml: {error}")))?
    };
    let source_doc = trimmed.parse::<DocumentMut>().map_err(|error| {
        AppError::Message(format!("Invalid Codex common config snippet: {error}"))
    })?;

    if enabled {
        merge_toml_table_like(target_doc.as_table_mut(), source_doc.as_table());
    } else {
        remove_toml_table_like(target_doc.as_table_mut(), source_doc.as_table());
    }

    Ok(target_doc.to_string())
}

fn settings_contain_common_config(app_type: &AppType, settings: &Value, snippet: &str) -> bool {
    let trimmed = snippet.trim();
    if trimmed.is_empty() {
        return false;
    }

    match app_type {
        AppType::Claude | AppType::ClaudeDesktop => match serde_json::from_str::<Value>(trimmed) {
            Ok(source) if source.is_object() => json_is_subset(settings, &source),
            _ => false,
        },
        AppType::Codex => {
            let config_toml = settings.get("config").and_then(Value::as_str).unwrap_or("");
            if config_toml.trim().is_empty() {
                return false;
            }

            let target_doc = match config_toml.parse::<DocumentMut>() {
                Ok(doc) => doc,
                Err(_) => return false,
            };
            let source_doc = match trimmed.parse::<DocumentMut>() {
                Ok(doc) => doc,
                Err(_) => return false,
            };

            toml_item_is_subset(target_doc.as_item(), source_doc.as_item())
        }
        AppType::Gemini => match serde_json::from_str::<Value>(trimmed) {
            Ok(Value::Object(source_map)) => {
                let Some(target_map) = settings.get("env").and_then(Value::as_object) else {
                    return false;
                };
                source_map.iter().all(|(key, source_value)| {
                    target_map
                        .get(key)
                        .is_some_and(|target_value| json_is_subset(target_value, source_value))
                })
            }
            _ => false,
        },
        AppType::GrokBuild
        | AppType::OpenCode
        | AppType::OpenClaw
        | AppType::Hermes
        | AppType::Pi
        | AppType::Mcode
        | AppType::Kimi
        | AppType::Dsh
        | AppType::Agy
        | AppType::Copilot
        | AppType::Omp
        | AppType::WorkBuddy
        | AppType::Codebuddy
        | AppType::ZCode
        | AppType::Qoder
        | AppType::StepCode => false,
    }
}

pub(crate) fn provider_uses_common_config(
    app_type: &AppType,
    provider: &Provider,
    snippet: Option<&str>,
) -> bool {
    match provider
        .meta
        .as_ref()
        .and_then(|meta| meta.common_config_enabled)
    {
        Some(explicit) => explicit && snippet.is_some_and(|value| !value.trim().is_empty()),
        None => snippet.is_some_and(|value| {
            settings_contain_common_config(app_type, &provider.settings_config, value)
        }),
    }
}

pub(crate) fn remove_common_config_from_settings(
    app_type: &AppType,
    settings: &Value,
    snippet: &str,
) -> Result<Value, AppError> {
    let trimmed = snippet.trim();
    if trimmed.is_empty() {
        return Ok(settings.clone());
    }

    match app_type {
        AppType::Claude | AppType::ClaudeDesktop => {
            let source = serde_json::from_str::<Value>(trimmed)
                .map_err(|e| AppError::Message(format!("Invalid Claude common config: {e}")))?;
            let mut result = settings.clone();
            json_deep_remove(&mut result, &source);
            Ok(result)
        }
        AppType::Codex => {
            let mut result = settings.clone();
            let config_toml = settings.get("config").and_then(Value::as_str).unwrap_or("");
            let mut target_doc = if config_toml.trim().is_empty() {
                DocumentMut::new()
            } else {
                config_toml.parse::<DocumentMut>().map_err(|e| {
                    AppError::Message(format!(
                        "Invalid Codex config.toml while removing common config: {e}"
                    ))
                })?
            };
            let source_doc = trimmed.parse::<DocumentMut>().map_err(|e| {
                AppError::Message(format!("Invalid Codex common config snippet: {e}"))
            })?;

            remove_toml_table_like(target_doc.as_table_mut(), source_doc.as_table());
            if let Some(obj) = result.as_object_mut() {
                obj.insert("config".to_string(), Value::String(target_doc.to_string()));
            }
            Ok(result)
        }
        AppType::Gemini => {
            let source = serde_json::from_str::<Value>(trimmed)
                .map_err(|e| AppError::Message(format!("Invalid Gemini common config: {e}")))?;
            let mut result = settings.clone();
            if let Some(env) = result.get_mut("env") {
                json_deep_remove(env, &source);
            }
            Ok(result)
        }
        AppType::GrokBuild
        | AppType::OpenCode
        | AppType::OpenClaw
        | AppType::Hermes
        | AppType::Pi
        | AppType::Mcode
        | AppType::Kimi
        | AppType::Dsh
        | AppType::Agy
        | AppType::Copilot
        | AppType::Omp
        | AppType::WorkBuddy
        | AppType::Codebuddy
        | AppType::ZCode
        | AppType::Qoder
        | AppType::StepCode => Ok(settings.clone()),
    }
}

fn apply_common_config_to_settings(
    app_type: &AppType,
    settings: &Value,
    snippet: &str,
) -> Result<Value, AppError> {
    let trimmed = snippet.trim();
    if trimmed.is_empty() {
        return Ok(settings.clone());
    }

    match app_type {
        AppType::Claude | AppType::ClaudeDesktop => {
            let source = serde_json::from_str::<Value>(trimmed)
                .map_err(|e| AppError::Message(format!("Invalid Claude common config: {e}")))?;
            let mut result = settings.clone();
            json_deep_merge(&mut result, &source);
            Ok(result)
        }
        AppType::Codex => {
            let mut result = settings.clone();
            let config_toml = settings.get("config").and_then(Value::as_str).unwrap_or("");
            let mut target_doc = if config_toml.trim().is_empty() {
                DocumentMut::new()
            } else {
                config_toml.parse::<DocumentMut>().map_err(|e| {
                    AppError::Message(format!(
                        "Invalid Codex config.toml while applying common config: {e}"
                    ))
                })?
            };
            let source_doc = trimmed.parse::<DocumentMut>().map_err(|e| {
                AppError::Message(format!("Invalid Codex common config snippet: {e}"))
            })?;

            merge_toml_table_like(target_doc.as_table_mut(), source_doc.as_table());
            if let Some(obj) = result.as_object_mut() {
                obj.insert("config".to_string(), Value::String(target_doc.to_string()));
            }
            Ok(result)
        }
        AppType::Gemini => {
            let source = serde_json::from_str::<Value>(trimmed)
                .map_err(|e| AppError::Message(format!("Invalid Gemini common config: {e}")))?;
            let mut result = settings.clone();
            if let Some(env) = result.get_mut("env") {
                json_deep_merge(env, &source);
            } else if let Some(obj) = result.as_object_mut() {
                obj.insert("env".to_string(), source);
            }
            Ok(result)
        }
        AppType::GrokBuild
        | AppType::OpenCode
        | AppType::OpenClaw
        | AppType::Hermes
        | AppType::Pi
        | AppType::Mcode
        | AppType::Kimi
        | AppType::Dsh
        | AppType::Agy
        | AppType::Copilot
        | AppType::Omp
        | AppType::WorkBuddy
        | AppType::Codebuddy
        | AppType::ZCode
        | AppType::Qoder
        | AppType::StepCode => Ok(settings.clone()),
    }
}

pub(crate) fn build_effective_settings_with_common_config(
    db: &Database,
    app_type: &AppType,
    provider: &Provider,
) -> Result<Value, AppError> {
    if matches!(
        app_type,
        AppType::Claude | AppType::Codex | AppType::Gemini | AppType::GrokBuild
    ) {
        return Ok(provider.settings_config.clone());
    }
    let snippet = db.get_config_snippet(app_type)?;
    let mut effective_settings = provider.settings_config.clone();

    if provider_uses_common_config(app_type, provider, snippet.as_deref()) {
        if let Some(snippet_text) = snippet.as_deref() {
            match apply_common_config_to_settings(app_type, &effective_settings, snippet_text) {
                Ok(settings) => effective_settings = settings,
                Err(err) => {
                    log::warn!(
                        "Failed to apply common config for {} provider '{}': {err}",
                        app_type.as_str(),
                        provider.id
                    );
                }
            }
        }
    }

    Ok(effective_settings)
}

/// 把 `provider` 写进 live（live 当前对应的就是它）。Grok Build 和上游 `write_live_for_state`
/// 一样带状态：绑了账号的官方卡会同时换 Grok CLI 登录，跟随 CLI 登录的官方卡还原暂存。
pub(crate) fn write_live_with_common_config(
    state: &AppState,
    app_type: &AppType,
    provider: &Provider,
) -> Result<(), AppError> {
    write_live_with_login(
        state.db.as_ref(),
        &state.xai_oauth_state,
        app_type,
        provider,
    )
}

/// 同 [`write_live_with_common_config`]，给手里只有数据库和 xAI 账号管理器的调用方
/// （旧代理接管的恢复路径在 `ProxyService` 里，没有 `AppState`）。
pub(crate) fn write_live_with_login(
    db: &Database,
    xai: &super::grok_direct::XaiManager,
    app_type: &AppType,
    provider: &Provider,
) -> Result<(), AppError> {
    if *app_type == AppType::Codex {
        return super::codex_direct::reapply_prepared(db, provider);
    }
    if *app_type == AppType::Claude {
        crate::mode::operation::settle(db, "claude")?;
        super::claude_direct::reapply(db, None, provider)?;
        return Ok(());
    }
    if *app_type == AppType::Gemini {
        crate::mode::operation::settle(db, "gemini")?;
        super::gemini_direct::reapply(db, provider)?;
        return Ok(());
    }
    if *app_type == AppType::GrokBuild {
        crate::mode::operation::settle(db, "grokbuild")?;
        let previous = super::grok_direct::current_provider(db)?;
        super::grok_direct::reapply_with(db, xai, previous.as_ref(), provider)?;
        return Ok(());
    }
    if matches!(app_type, AppType::ClaudeDesktop) {
        return crate::claude_desktop_config::apply_provider(db, provider);
    }
    if *app_type == AppType::Agy {
        // Antigravity 同理：只替换 config.json 的网关块，不换登录（上游 37ddb153）。
        crate::mode::operation::settle(db, "agy")?;
        super::agy_direct::reapply(db, Some(provider), provider)?;
        return Ok(());
    }
    let mut effective_provider = provider.clone();
    effective_provider.settings_config =
        build_effective_settings_with_common_config(db, app_type, provider)?;
    neutralize_codex_proxy_oauth_fallback(app_type, &mut effective_provider);

    write_live_snapshot(app_type, &effective_provider)
}

/// 代理托管 OAuth 卡片（xai_oauth、github_copilot 等）按设计无 key，但预设快照继承了
/// 旧版 `requires_openai_auth = true`，会被写入层的无 key 安全闸门拒绝。这里在生效
/// 快照中把该标记中和为 false，而不是豁免闸门：写出的配置在 0.149 下被视为未认证、
/// 不会读取 auth.json。`codex_oauth` 由判定函数排除（上游 c88b00fa）。
pub(crate) fn neutralize_codex_proxy_oauth_fallback(app_type: &AppType, provider: &mut Provider) {
    if !matches!(app_type, AppType::Codex) || !provider.uses_proxy_injected_oauth() {
        return;
    }
    let Some(settings) = provider.settings_config.as_object_mut() else {
        return;
    };
    let Some(config_text) = settings.get("config").and_then(Value::as_str) else {
        return;
    };
    if let Some(updated) =
        crate::codex_config::neutralize_codex_official_auth_fallback_for_proxy_oauth(config_text)
    {
        settings.insert("config".to_string(), Value::String(updated));
    }
}

pub(crate) fn strip_common_config_from_live_settings(
    db: &Database,
    app_type: &AppType,
    provider: &Provider,
    live_settings: Value,
) -> Value {
    let snippet = match db.get_config_snippet(app_type) {
        Ok(snippet) => snippet,
        Err(err) => {
            log::warn!(
                "Failed to load common config for {} while backfilling '{}': {err}",
                app_type.as_str(),
                provider.id
            );
            return restore_live_settings_for_provider_backfill(app_type, provider, live_settings);
        }
    };

    let backfill_settings = if provider_uses_common_config(app_type, provider, snippet.as_deref()) {
        match snippet.as_deref() {
            Some(snippet_text) => {
                match remove_common_config_from_settings(app_type, &live_settings, snippet_text) {
                    Ok(settings) => settings,
                    Err(err) => {
                        log::warn!(
                            "Failed to strip common config for {} provider '{}': {err}",
                            app_type.as_str(),
                            provider.id
                        );
                        live_settings
                    }
                }
            }
            None => live_settings,
        }
    } else {
        live_settings
    };

    restore_live_settings_for_provider_backfill(app_type, provider, backfill_settings)
}

/// 在 backfill 阶段把 live 配置中的 stable provider id 还原回 stored 模板原始 id。
/// Codex 还原标识；Grok Build 保留供应商模型选择并移除 MCP 投影。
fn restore_live_settings_for_provider_backfill(
    app_type: &AppType,
    provider: &Provider,
    live_settings: Value,
) -> Value {
    if matches!(app_type, AppType::GrokBuild) {
        let mut settings = live_settings;
        if let Err(error) = crate::grok_config::strip_grok_mcp_servers_from_settings(&mut settings)
        {
            log::warn!(
                "Failed to strip Grok Build mcp_servers while backfilling '{}': {error}",
                provider.id
            );
        }
        let restored = match (
            settings.get("config").and_then(Value::as_str),
            provider
                .settings_config
                .get("config")
                .and_then(Value::as_str),
        ) {
            (Some(live_config), Some(provider_config)) => {
                crate::grok_config::restore_provider_default_model(live_config, provider_config)
            }
            _ => None,
        };
        if let Some(config) = restored {
            log::info!(
                "Grok Build models.default no longer selected provider '{}' table; restored it while backfilling",
                provider.id
            );
            settings["config"] = Value::String(config);
        }
        return settings;
    }
    if !matches!(app_type, AppType::Codex) {
        return live_settings;
    }

    let mut settings = live_settings;
    if let Err(err) =
        crate::codex_config::strip_codex_unified_session_bucket_from_settings(&mut settings)
    {
        log::warn!("Failed to strip Codex unified history route while backfilling: {err}");
    }
    if let Err(err) = crate::codex_config::restore_codex_settings_config_model_provider_for_backfill(
        &mut settings,
        &provider.settings_config,
    ) {
        log::warn!(
            "Failed to restore Codex provider id while backfilling '{}': {err}",
            provider.id
        );
    }

    // live auth.json 是没有 Provider 身份的共享槽位，Codex 0.149+ 第三方路由从不读取它：
    // 默认模式切换会删除该文件，provider 表自带凭据来源时也不注入 bearer。因此无凭据
    // 的 live auth 等同于字段缺失而非用户清空了 key——数据库是唯一副本，切走时的回填
    // 不能抹掉它。live 携带凭据时仍以 live 为准；官方 Provider 以 live 登录为权威来源
    // （上游 5a80e300）。
    if !provider.has_official_category()
        && !crate::proxy::providers::is_codex_official_provider(provider)
    {
        let stored_auth = provider.settings_config.get("auth");
        let live_auth_has_material = settings
            .get("auth")
            .is_some_and(crate::codex_config::codex_auth_has_login_material);
        if !live_auth_has_material
            && stored_auth.is_some_and(crate::codex_config::codex_auth_has_login_material)
        {
            if let (Some(obj), Some(stored_auth)) = (settings.as_object_mut(), stored_auth) {
                obj.insert("auth".to_string(), stored_auth.clone());
            }
        }
    }

    settings
}

pub(crate) fn normalize_provider_common_config_for_storage(
    db: &Database,
    app_type: &AppType,
    provider: &mut Provider,
) -> Result<(), AppError> {
    if matches!(
        app_type,
        AppType::Claude | AppType::Codex | AppType::Gemini | AppType::GrokBuild
    ) {
        return Ok(());
    }
    let uses_common_config = provider
        .meta
        .as_ref()
        .and_then(|meta| meta.common_config_enabled)
        .unwrap_or(false);

    if !uses_common_config {
        return Ok(());
    }

    let Some(snippet) = db.get_config_snippet(app_type)? else {
        return Ok(());
    };

    if snippet.trim().is_empty() {
        return Ok(());
    }

    match remove_common_config_from_settings(app_type, &provider.settings_config, &snippet) {
        Ok(settings) => provider.settings_config = settings,
        Err(err) => {
            log::warn!(
                "Failed to normalize common config before saving {} provider '{}': {err}",
                app_type.as_str(),
                provider.id
            );
        }
    }

    Ok(())
}

/// 在提交 current 之前校验目标 Provider 的 Codex live 投影，不写入任何文件：
/// 按 live 写入相同的方式构建生效配置，再执行写入层计划（legacy 归一化、安全闸门、
/// token 注入、TOML 解析）。current 已切换后才被写入层拒绝，会让下一次切换把旧
/// live 配置回填进新 Provider 的数据库记录（上游 97a7425f）。
pub(crate) fn preflight_codex_live_write(
    db: &Database,
    provider: &Provider,
) -> Result<(), AppError> {
    super::codex_direct::preflight(db, provider)
}

pub(crate) fn write_live_snapshot(app_type: &AppType, provider: &Provider) -> Result<(), AppError> {
    match app_type {
        // Qoder 的条目和库由 `services::provider::qoder` 在同一个操作里提交
        AppType::Qoder => {
            return Err(AppError::InvalidInput(
                "Qoder providers are written by the Qoder provider service".into(),
            ));
        }
        AppType::ClaudeDesktop => {
            return Err(AppError::Message(
                "Claude Desktop 配置必须通过独立的写入引擎保存".into(),
            ));
        }
        AppType::Claude => {
            return Err(AppError::Message(
                "Claude 配置必须通过关键字段引擎写入".into(),
            ))
        }
        AppType::Codex => {
            return Err(AppError::Message(
                "Codex 配置必须通过关键字段写入引擎保存".into(),
            ));
        }
        AppType::Gemini => {
            return Err(AppError::Message(
                "Gemini 配置必须通过关键字段引擎写入".into(),
            ));
        }
        AppType::GrokBuild => {
            return Err(AppError::Message(
                "Grok 配置必须通过关键字段引擎写入".into(),
            ))
        }
        AppType::OpenCode => {
            // OpenCode uses additive mode - write provider to config
            use crate::opencode_config;
            use crate::provider::{OpenCodeConfigFormat, OpenCodeProviderConfig};
            use serde::Deserialize;

            // Native declarations may rely on a built-in definition without a package:
            // a stored override must stay re-addable after removal from live. The UI
            // still requires a definition for a new or renamed ID, as it does for V1.
            let (config_to_write, format) = opencode_config::provider_fragment(
                &provider.id,
                &provider.settings_config,
                provider.opencode_config_format(),
            )?;
            if format == OpenCodeConfigFormat::V2 {
                return opencode_config::set_provider_with_format(
                    &provider.id,
                    config_to_write.clone(),
                    format,
                );
            }

            // A new ID cannot inherit an existing provider's built-in definition.
            // Check at the write boundary as well as in the UI, including old copies.
            let has_npm = config_to_write
                .get("npm")
                .and_then(Value::as_str)
                .is_some_and(|npm| !npm.trim().is_empty());
            let has_models = config_to_write
                .get("models")
                .and_then(Value::as_object)
                .is_some_and(|models| !models.is_empty());
            if (!has_npm || !has_models)
                && !opencode_config::get_providers()?.contains_key(&provider.id)
            {
                return Err(AppError::localized(
                    "provider.opencode.custom_definition_required",
                    "新的 OpenCode 供应商标识需要填写 npm 包和至少一个模型；只有配置中已有的同名供应商可以沿用默认定义",
                    "A new OpenCode provider ID requires an npm package and at least one model; only an existing ID in the live config may inherit defaults",
                ));
            }

            // 仅用类型校验，写回原始 JSON，保留未建模的字段。
            let opencode_config_result = OpenCodeProviderConfig::deserialize(config_to_write);

            match opencode_config_result {
                Ok(_) => {
                    opencode_config::set_provider_with_format(
                        &provider.id,
                        config_to_write.clone(),
                        format,
                    )?;
                    log::info!("OpenCode provider '{}' written to live config", provider.id);
                }
                Err(e) => {
                    log::warn!(
                        "Failed to parse OpenCode provider config for '{}': {}",
                        provider.id,
                        e
                    );
                    // Only write if config looks like a valid provider fragment
                    if config_to_write.get("npm").is_some()
                        || config_to_write.get("options").is_some()
                    {
                        opencode_config::set_provider_with_format(
                            &provider.id,
                            config_to_write.clone(),
                            format,
                        )?;
                        log::info!(
                            "OpenCode provider '{}' written as raw JSON to live config",
                            provider.id
                        );
                    } else {
                        // 与上游一致（#1724 起）：既没有 npm 也没有 options 的片段拒绝写入并报错，
                        // 不再只记日志假装成功
                        return Err(AppError::Message(format!(
                            "OpenCode provider '{}' has invalid config structure for live config (must contain 'npm' or 'options')",
                            provider.id
                        )));
                    }
                }
            }
        }
        AppType::OpenClaw => {
            // OpenClaw uses additive mode - write provider to config
            use crate::openclaw_config;
            use crate::openclaw_config::OpenClawProviderConfig;

            // Convert settings_config to OpenClawProviderConfig
            let openclaw_config_result =
                serde_json::from_value::<OpenClawProviderConfig>(provider.settings_config.clone());

            match openclaw_config_result {
                Ok(config) => {
                    openclaw_config::set_typed_provider(&provider.id, &config)?;
                    log::info!("OpenClaw provider '{}' written to live config", provider.id);
                }
                Err(e) => {
                    log::warn!(
                        "Failed to parse OpenClaw provider config for '{}': {}",
                        provider.id,
                        e
                    );
                    // Try to write as raw JSON if it looks valid
                    if provider.settings_config.get("baseUrl").is_some()
                        || provider.settings_config.get("api").is_some()
                        || provider.settings_config.get("models").is_some()
                    {
                        openclaw_config::set_provider(
                            &provider.id,
                            provider.settings_config.clone(),
                        )?;
                        log::info!(
                            "OpenClaw provider '{}' written as raw JSON to live config",
                            provider.id
                        );
                    } else {
                        log::error!(
                            "OpenClaw provider '{}' has invalid config structure, skipping write",
                            provider.id
                        );
                    }
                }
            }
        }
        AppType::Hermes => {
            crate::hermes_config::set_provider(&provider.id, provider.settings_config.clone())?;
            log::info!("Hermes provider '{}' written to live config", provider.id);
        }
        AppType::Mcode => {
            crate::mcode_config::set_provider(&provider.id, provider.settings_config.clone())?
        }
        AppType::Kimi => {
            crate::kimi_config::set_provider(&provider.id, provider.settings_config.clone())?
        }
        AppType::Dsh => {
            crate::dsh_config::set_provider(&provider.id, provider.settings_config.clone())?
        }
        AppType::WorkBuddy => {
            // 官方登录卡只绑定账号，没有模型条目：任何写 live 的路径（全量同步等）都跳过它
            if crate::workbuddy_config::is_official_provider(provider) {
                return Ok(());
            }
            crate::workbuddy_config::set_provider(&provider.id, &provider.settings_config)?
        }
        AppType::Codebuddy => {
            // 官方登录卡只绑定账号，不是 models.json 里的模型：和 WorkBuddy 一样跳过（上游这里报错；
            // Web 的全量同步会对每张卡调用这里，报错会让同步中断）
            if crate::codebuddy_config::is_official_provider(provider) {
                return Ok(());
            }
            crate::codebuddy_config::set_provider(&provider.id, provider.settings_config.clone())?
        }
        AppType::ZCode => {
            use crate::provider::ZCodeProviderConfig;
            match serde_json::from_value::<ZCodeProviderConfig>(provider.settings_config.clone()) {
                Ok(config) => crate::zcode_config::set_typed_provider(&provider.id, &config)?,
                Err(e) => {
                    log::warn!(
                        "Failed to parse ZCode provider config for '{}': {}",
                        provider.id,
                        e
                    );
                    // 结构不完整时按原样写入：ZCode 侧仍是合法的个人规则片段，
                    // 用户可以在原生界面里继续编辑。
                    crate::zcode_config::set_provider(
                        &provider.id,
                        provider.settings_config.clone(),
                    )?;
                }
            }
        }
        AppType::Agy => {
            // 卡片只作用于它打开的终端，真实的 settings.json 不写（见 agy_config 模块说明）
            return Err(AppError::Config(
                "Antigravity configuration requires the provider switch flow".into(),
            ));
        }
        AppType::Pi => {
            return Err(AppError::InvalidInput(
                "Pi providers must use the native models.json adapter".to_string(),
            ));
        }
        AppType::Omp => {
            return Err(AppError::InvalidInput(
                "Oh My Pi providers use the Oh My Pi provider service".to_string(),
            ));
        }
        AppType::StepCode => {
            return Err(AppError::InvalidInput(
                "Step Code providers use the Step Code provider service".to_string(),
            ));
        }
        AppType::Copilot => {
            return Err(AppError::Config(
                "GitHub Copilot CLI providers are written through the Copilot provider service"
                    .into(),
            ));
        }
    }
    Ok(())
}

/// Sync all providers to live configuration (for additive mode apps)
///
/// Writes all providers from the database to the live configuration file.
/// Used for OpenCode and other additive mode applications.
fn sync_all_providers_to_live(state: &AppState, app_type: &AppType) -> Result<(), AppError> {
    // Pi 的 models.json 成员关系由原生文件决定；全局恢复不能把数据库目录全部启用。
    if *app_type == AppType::Pi {
        return Ok(());
    }
    let providers = state.db.get_all_providers(app_type)?;
    // WorkBuddy 两个版本共用卡片，库里的「已添加」标记不分版本：只看当前版本的 models.json，
    // 刷新里面已有的卡。否则只在另一版添加过的卡会连 Key 一起写进当前版本（上游 06984b52）；
    // 反过来，在另一版编辑过的卡标记成了「没添加」，换回来也刷不到。
    let workbuddy_added = if *app_type == AppType::WorkBuddy {
        Some(crate::workbuddy_config::get_providers()?)
    } else {
        None
    };
    let mut synced_count = 0usize;
    // 一家写失败不拦其余各家（逐家写入是幂等的），但失败要报给调用方，不能当成功。
    let mut failures = Vec::new();

    for provider in providers.values() {
        let skipped = match &workbuddy_added {
            Some(added) => {
                !added.contains_key(&provider.id)
                    || crate::workbuddy_config::is_official_provider(provider)
            }
            None => {
                provider
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.live_config_managed)
                    == Some(false)
            }
        };
        if skipped {
            continue;
        }
        if matches!(app_type, AppType::OpenCode)
            && matches!(provider.category.as_deref(), Some("omo") | Some("omo-slim"))
        {
            // OMO / OMO Slim 预设不是 opencode.json 里的供应商：OmoService 把正在用的那份写进
            // 它自己的文件（切换、编辑各自处理），全量同步这里没有要写的。
            continue;
        }

        if let Err(e) = write_live_with_common_config(state, app_type, provider) {
            log::warn!(
                "Failed to sync {:?} provider '{}' to live: {e}",
                app_type,
                provider.id
            );
            failures.push(format!("{}: {e}", provider.id));
            continue;
        }
        synced_count += 1;
    }

    log::info!("Synced {synced_count} {app_type:?} providers to live config");
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::Message(failures.join("; ")))
    }
}

pub(crate) fn sync_current_provider_for_app_to_live(
    state: &AppState,
    app_type: &AppType,
) -> Result<(), AppError> {
    if *app_type == AppType::Pi || !crate::scope::app_enabled(app_type) {
        return Ok(());
    }
    if app_type.spec().additive {
        // 某家供应商写失败也照常重投影 MCP，两边的失败一起上抛（上游 b989bd6e）。
        let providers = sync_all_providers_to_live(state, app_type);
        let mcp = McpService::sync_enabled_for_app(state, app_type);
        return match (providers, mcp) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Err(providers), Err(mcp)) => {
                Err(AppError::Message(format!("{providers}; mcp: {mcp}")))
            }
        };
    } else {
        let current_id = match crate::settings::get_effective_current_provider(&state.db, app_type)?
        {
            Some(id) => id,
            None => return Ok(()),
        };

        // 只读当前这一行：别的行读不出来不拦它，它自己读不出来才报错点名（上游 fca6b1bb）
        let providers = state.db.get_provider_rows(app_type)?;
        if let Some(provider) = providers.get(&current_id)? {
            super::sync_live_for_provider_respecting_takeover(state, app_type, provider)?;
        }
    }

    McpService::sync_enabled_for_app(state, app_type)?;

    Ok(())
}

/// Sync current provider to live configuration
///
/// 使用有效的当前供应商 ID（验证过存在性）。
/// 优先从本地 settings 读取，验证后 fallback 到数据库的 is_current 字段。
/// 这确保了配置导入后无效 ID 会自动 fallback 到数据库。
///
/// For additive mode apps (OpenCode), all providers are synced instead of just the current one.
/// Populate newly encountered DSH profiles with managed providers and enabled MCP servers.
/// The native writer records completion locally so later native deletions remain intentional.
///
/// An unreadable MCP row of another application is ignored. An unreadable DSH provider, or an
/// unreadable MCP row enabled for DSH, defers seeding without writing the receipt: seeding is
/// one-time, so skipping the row would leave it out of the new profile for good, and dropping its
/// id would hide a managed node the profile may already carry. It only fails while some profile
/// is actually waiting, so it can't break every later sync（上游 52497306）.
pub(crate) fn initialize_dsh_profiles(state: &AppState) -> Result<(), AppError> {
    if !crate::scope::app_enabled(&AppType::Dsh) {
        return Ok(());
    }
    let provider_rows = state.db.get_provider_rows(&AppType::Dsh)?;
    let server_rows = state.db.get_mcp_server_rows()?;
    let dsh_server_ids = state.db.mcp_server_ids_enabled_for(&AppType::Dsh)?;
    let blocking = provider_rows.unreadable.iter().chain(
        server_rows
            .unreadable
            .iter()
            .filter(|entry| dsh_server_ids.contains(&entry.id)),
    );
    if let Some(entry) = blocking.into_iter().next() {
        if crate::dsh_config::has_uninitialized_profiles()? {
            return Err(AppError::Database(entry.error.clone()));
        }
        return Ok(());
    }

    let providers = provider_rows
        .readable
        .into_iter()
        .filter(|(_, provider)| {
            provider
                .meta
                .as_ref()
                .and_then(|meta| meta.live_config_managed)
                == Some(true)
        })
        .map(|(id, provider)| (id, provider.settings_config))
        .collect();
    let servers = server_rows
        .readable
        .into_iter()
        .filter(|(_, server)| server.apps.dsh)
        .map(|(id, server)| (id, server.server))
        .collect();
    crate::dsh_config::initialize_profiles(&providers, &servers)
}

pub fn sync_current_to_live(state: &AppState) -> Result<(), AppError> {
    // DSH 的 profile 由它自己的配置文件维护：全量同步只给新出现的 profile 补上
    // 已管理的供应商与 MCP，失败不阻断其余应用，最后一并上报（同上游）。
    let dsh_result = initialize_dsh_profiles(state);
    let mut provider_failures = Vec::new();
    // Sync providers based on mode。停用的应用不写；Claude Desktop 由模式控制器维护，不在全量同步里
    for app_type in crate::scope::enabled_apps().filter(|app| *app != AppType::ClaudeDesktop) {
        // MiniMax Code / Kimi Code 的原生配置由各自维护，不做全量回写（上游 06082e18、e4873bc8）；
        // Oh My Pi 的 models.yml 只经它自己的供应商服务改动（上游同样跳过）；
        // GitHub Copilot CLI 的自带模型卡只经「添加 / 编辑」写进 providers.json（文件里的条目归
        // Copilot，列表从文件读回），全量同步不重写它；官方卡只用来打开终端、从不写文件。
        // Antigravity 是切换式：重投影当前卡到 config.json 的网关块（上游 37ddb153）。
        if matches!(
            app_type,
            AppType::Mcode
                | AppType::Kimi
                | AppType::Dsh
                | AppType::Omp
                | AppType::Copilot
                | AppType::Qoder
                | AppType::StepCode
        ) {
            continue;
        }
        if app_type.spec().additive {
            // Additive mode: sync ALL providers。某家写失败不拦其余应用与 MCP，最后一并上报
            // （上游 b989bd6e）。
            if let Err(error) = sync_all_providers_to_live(state, &app_type) {
                provider_failures.push(format!("provider/{}: {error}", app_type.as_str()));
            }
        } else {
            // Switch mode: sync only current provider
            let current_id =
                match crate::settings::get_effective_current_provider(&state.db, &app_type)? {
                    Some(id) => id,
                    None => continue,
                };

            let providers = state.db.get_provider_rows(&app_type)?;
            if let Some(provider) = providers.get(&current_id)? {
                super::sync_live_for_provider_respecting_takeover(state, &app_type, provider)?;
            }
            // Note: get_effective_current_provider already validates existence,
            // so providers.get() should always succeed here
        }
    }

    if let Err(error) = dsh_result {
        log::warn!("初始化 DeepSeek Harness profile 失败: {error}");
        return Err(AppError::Message(format!("provider/dsh: {error}")));
    }

    // MCP 逐应用同步失败不应跳过后续 Skill 同步，但最终仍需上报结果不完整。
    let mcp_result = McpService::sync_all_enabled(state);

    // Skill sync（功能关着时 `sync_to_app` 自己跳过）
    for app_type in crate::scope::enabled_apps().filter(|app| *app != AppType::ClaudeDesktop) {
        if let Err(e) = crate::services::skill::SkillService::sync_to_app(&state.db, &app_type) {
            log::warn!("同步 Skill 到 {app_type:?} 失败: {e}");
            // Continue syncing other apps, don't abort
        }
    }

    if !provider_failures.is_empty() {
        if let Err(error) = mcp_result {
            provider_failures.push(format!("mcp: {error}"));
        }
        return Err(AppError::Message(provider_failures.join("; ")));
    }
    mcp_result
}

/// Read current live settings for an app type
pub fn read_live_settings(app_type: AppType) -> Result<Value, AppError> {
    if matches!(app_type, AppType::ClaudeDesktop) {
        return Err(AppError::Message(
            "Claude Desktop 使用独立的 profile 配置，请通过供应商编辑器管理".into(),
        ));
    }
    match app_type {
        AppType::Codex => {
            let mut result = crate::codex_config::read_codex_live_settings()?;
            if let Ok(Some(model_catalog)) =
                crate::codex_config::read_codex_model_catalog_simplified_from_live()
            {
                if let Some(obj) = result.as_object_mut() {
                    obj.insert("modelCatalog".to_string(), model_catalog);
                }
            }
            Ok(result)
        }
        AppType::Claude | AppType::ClaudeDesktop => {
            let path = get_claude_settings_path();
            if !path.exists() {
                return Err(AppError::localized(
                    "claude.live.missing",
                    "Claude Code 配置文件不存在",
                    "Claude settings file is missing",
                ));
            }
            read_json_file(&path)
        }
        AppType::Gemini => {
            use crate::gemini_config::{
                env_to_json, get_gemini_env_path, get_gemini_settings_path, read_gemini_env,
            };

            // Read .env file (environment variables)
            let env_path = get_gemini_env_path();
            if !env_path.exists() {
                return Err(AppError::localized(
                    "gemini.env.missing",
                    "Gemini .env 文件不存在",
                    "Gemini .env file not found",
                ));
            }

            let env_map = read_gemini_env()?;
            let env_json = env_to_json(&env_map);
            let env_obj = env_json.get("env").cloned().unwrap_or_else(|| json!({}));

            // Read settings.json file (MCP config etc.)
            let settings_path = get_gemini_settings_path();
            let config_obj = if settings_path.exists() {
                read_json_file(&settings_path)?
            } else {
                json!({})
            };

            // Return complete structure: { "env": {...}, "config": {...} }
            Ok(json!({
                "env": env_obj,
                "config": config_obj
            }))
        }
        AppType::GrokBuild => crate::grok_config::read_grok_live_settings(),
        AppType::OpenCode => {
            use crate::opencode_config::{
                get_opencode_config_path, read_opencode_config_from_path,
            };

            let config_path = get_opencode_config_path()?;
            if !config_path
                .try_exists()
                .map_err(|e| AppError::io(&config_path, e))?
            {
                return Err(AppError::localized(
                    "opencode.config.missing",
                    "OpenCode 配置文件不存在",
                    "OpenCode configuration file not found",
                ));
            }

            let config = read_opencode_config_from_path(&config_path)?;
            Ok(config)
        }
        AppType::OpenClaw => {
            use crate::openclaw_config::{get_openclaw_config_path, read_openclaw_config};

            let config_path = get_openclaw_config_path();
            if !config_path.exists() {
                return Err(AppError::localized(
                    "openclaw.config.missing",
                    "OpenClaw 配置文件不存在",
                    "OpenClaw configuration file not found",
                ));
            }

            let config = read_openclaw_config()?;
            Ok(config)
        }
        AppType::Hermes => Ok(Value::Object(crate::hermes_config::get_providers()?)),
        AppType::Pi => serde_json::to_value(crate::pi_config::read_pi_native_providers()?)
            .map_err(|source| AppError::JsonSerialize { source }),
        AppType::Mcode => Ok(json!(crate::mcode_config::get_providers()?)),
        AppType::Kimi => Ok(json!(crate::kimi_config::get_providers()?)),
        AppType::Agy => crate::agy_config::read_live_settings(),
        AppType::Omp => Ok(json!(crate::omp_config::get_providers()?)),
        AppType::StepCode => Ok(json!(crate::stepcode_config::get_providers()?)),
        AppType::Dsh => Ok(json!(crate::dsh_config::get_providers()?)),
        AppType::WorkBuddy => Ok(json!(crate::workbuddy_config::get_providers()?)),
        AppType::Codebuddy => Ok(json!(crate::codebuddy_config::get_providers()?)),
        AppType::ZCode => Ok(json!(crate::zcode_config::get_providers()?)),
        AppType::Qoder => Ok(json!(crate::qoder_models::providers(
            crate::qoder_config::current_edition()
        )?)),
        AppType::Copilot => crate::copilot_config::read_live_settings(),
    }
}

/// Import default configuration from live files
///
/// Returns `Ok(true)` if a provider was actually imported,
/// `Ok(false)` if skipped (providers already exist for this app).
pub fn import_default_config(state: &AppState, app_type: AppType) -> Result<bool, AppError> {
    if matches!(app_type, AppType::ClaudeDesktop) {
        // Desktop profile 与 Claude Code settings 不是同一种配置，不能互相导入。
        return Ok(false);
    }
    // Additive mode apps (OpenCode, OpenClaw) should use their dedicated
    // import_xxx_providers_from_live functions, not this generic default config import.
    // Copilot 例外：自带模型卡是累加式，官方登录卡仍从 settings.json 导入。
    if !imports_default_config(&app_type) {
        return Ok(false);
    }

    {
        let providers = state.db.get_all_providers(&app_type)?;
        let has_user_provider = providers.values().any(|provider| {
            !(matches!(app_type, AppType::GrokBuild)
                && provider.id == crate::grok_config::OFFICIAL_PROVIDER_ID
                && provider.has_official_category())
                && !super::official_account_cards::is_generated_card(&app_type, provider)
        });
        if has_user_provider {
            return Ok(false); // 已有供应商，跳过
        }
    }

    let settings_config = match app_type {
        AppType::Codex => {
            let auth_path = get_codex_auth_path();
            if !auth_path.exists() {
                return Err(AppError::localized(
                    "codex.live.missing",
                    "Codex 配置文件不存在",
                    "Codex configuration file is missing",
                ));
            }
            let auth: Value = read_json_file(&auth_path)?;
            let config_str = crate::codex_config::read_and_validate_codex_config_text()?;
            json!({ "auth": auth, "config": config_str })
        }
        AppType::Claude | AppType::ClaudeDesktop => {
            let settings_path = get_claude_settings_path();
            if !settings_path.exists() {
                return Err(AppError::localized(
                    "claude.live.missing",
                    "Claude Code 配置文件不存在",
                    "Claude settings file is missing",
                ));
            }
            let mut v = read_json_file::<Value>(&settings_path)?;
            let _ = normalize_claude_models_in_value(&mut v);
            v
        }
        AppType::Gemini => {
            use crate::gemini_config::{
                env_to_json, get_gemini_env_path, get_gemini_settings_path, read_gemini_env,
            };

            // Read .env file (environment variables)
            let env_path = get_gemini_env_path();
            if !env_path.exists() {
                return Err(AppError::localized(
                    "gemini.live.missing",
                    "Gemini 配置文件不存在",
                    "Gemini configuration file is missing",
                ));
            }

            let env_map = read_gemini_env()?;
            let env_json = env_to_json(&env_map);
            let env_obj = env_json.get("env").cloned().unwrap_or_else(|| json!({}));

            // Read settings.json file (MCP config etc.)
            let settings_path = get_gemini_settings_path();
            let config_obj = if settings_path.exists() {
                read_json_file(&settings_path)?
            } else {
                json!({})
            };

            // Return complete structure: { "env": {...}, "config": {...} }
            json!({
                "env": env_obj,
                "config": config_obj
            })
        }
        AppType::GrokBuild => {
            let mut settings = crate::grok_config::read_grok_live_settings()?;
            let config = settings
                .get("config")
                .and_then(Value::as_str)
                .unwrap_or_default();
            crate::grok_config::validate_config_toml(config)?;
            crate::grok_config::strip_grok_mcp_servers_from_settings(&mut settings)?;
            settings
        }
        AppType::Agy => {
            // 只装了桌面版、从没跑过 agy CLI 时没有 settings.json：没什么可导入，不报错。
            let live = match crate::agy_config::read_live_settings() {
                Err(AppError::Localized {
                    key: "agy.config.missing",
                    ..
                }) => return Ok(false),
                other => other?,
            };
            // agy 首次启动就会写出空的 settings.json；没有 Key、端点、模型的配置
            // 不是用户的供应商，不导入。
            if !crate::agy_config::has_managed_content(&live) {
                return Ok(false);
            }
            live
        }
        AppType::Copilot => {
            // 刚装好、还没在 Copilot 里选过模型时没有 settings.json：同样没什么可导入，不报错。
            if !crate::copilot_config::settings_path().exists() {
                return Ok(false);
            }
            let live = crate::copilot_config::read_live_settings()?;
            // Copilot 首次启动写出的 settings.json 没有模型，不是用户的供应商，不导入。
            if !crate::copilot_config::has_managed_content(&live) {
                return Ok(false);
            }
            live
        }
        // Additive mode apps are handled by the early return above
        // (Copilot is additive too, but its official login card is imported above).
        AppType::OpenCode
        | AppType::OpenClaw
        | AppType::Hermes
        | AppType::Pi
        | AppType::Mcode
        | AppType::Kimi
        | AppType::Dsh
        | AppType::Omp
        | AppType::WorkBuddy
        | AppType::Codebuddy
        | AppType::ZCode
        | AppType::Qoder
        | AppType::StepCode => {
            unreachable!("additive mode apps are handled by early return")
        }
    };

    let mut provider = Provider::with_id(
        "default".to_string(),
        "default".to_string(),
        settings_config,
        None,
    );
    // Copilot CLI 的 Key 只在进程环境里，从不落盘：从 live 导入的一定是客户端自己的登录。
    // agy：config.json 里有网关（带 Key）的导入成第三方卡，否则是 agy 自己的登录。
    provider.category = Some(
        if matches!(app_type, AppType::Copilot)
            || (matches!(app_type, AppType::Agy)
                && !crate::agy_config::has_gateway_key(&provider.settings_config))
        {
            "official"
        } else {
            "custom"
        }
        .to_string(),
    );
    if matches!(app_type, AppType::Copilot) {
        // 导入的是 Copilot 自己的登录：和预设里的官方卡用同一套名称和图标。
        provider.name = "GitHub Copilot".to_string();
        provider.icon = Some("githubcopilot".to_string());
        provider.website_url = Some("https://github.com/features/copilot/cli".to_string());
    }

    state.db.save_provider(&app_type, &provider)?;
    // Copilot 是累加式，没有直连指针：「默认」看 Copilot 自己的 settings.json。
    if !app_type.spec().additive {
        state.db.set_current_provider(&app_type, &provider.id)?;
    }

    Ok(true) // 真正导入了
}

/// 这个应用是否从 live 导入 `default` 供应商：切换式应用都导入；累加式应用里只有 Copilot
/// （它的官方登录卡是启动式，从 settings.json 的模型导入，自带模型卡才是累加式）。
pub(crate) fn imports_default_config(app_type: &AppType) -> bool {
    !app_type.spec().additive || matches!(app_type, AppType::Copilot)
}

/// 应用刚启用时要不要从 live 导入 `default`：还没有当前供应商就导。
///
/// 已经有当前供应商的（停用前就在用，包括用官方卡的）不导，免得多出一张卡、还把当前那家
/// 换掉。用户自己加过供应商的由 [`import_default_config`] 跳过。
pub(crate) fn should_import_default_config_on_enable(
    state: &AppState,
    app_type: &AppType,
) -> Result<bool, AppError> {
    use crate::mode::current::{provider_for, Purpose};

    Ok(imports_default_config(app_type)
        && provider_for(&state.db, app_type, Purpose::Direct)?.is_none())
}

/// Remove an OpenCode provider from the live configuration
///
/// This is specific to OpenCode's additive mode - removing a provider
/// from the opencode.json file.
fn remove_opencode_provider_from_live(provider_id: &str) -> Result<(), AppError> {
    use crate::opencode_config;

    // Check if OpenCode config directory exists
    if !opencode_config::get_opencode_dir().exists() {
        log::debug!("OpenCode config directory doesn't exist, skipping removal of '{provider_id}'");
        return Ok(());
    }

    opencode_config::remove_provider(provider_id)?;
    log::info!("OpenCode provider '{provider_id}' removed from live config");

    Ok(())
}

/// Import all providers from OpenCode live config to database
///
/// This imports existing providers from ~/.config/opencode/opencode.json
/// into the CC Switch database. Each provider found will be added to the
/// database with is_current set to false.
pub fn import_opencode_providers_from_live(state: &AppState) -> Result<usize, AppError> {
    use crate::opencode_config;
    use crate::provider::{OpenCodeConfigFormat, OpenCodeProviderConfig};
    use serde::Deserialize;

    let providers = opencode_config::get_providers_with_format()?;
    if providers.is_empty() {
        return Ok(0);
    }

    let mut imported = 0;
    // 只看 id、不解析 JSON：读不出来的行也算「已有」，导入不会按同一个 id 盖掉它（上游 get_provider_ids）。
    let existing = state.db.get_provider_ids(&AppType::OpenCode)?;

    for (id, (settings_config, format)) in providers {
        // Skip if already exists in database
        if existing.contains(&id) {
            log::debug!("OpenCode provider '{id}' already exists in database, skipping");
            continue;
        }

        // 校验与显示名提取不改变原始 JSON；原生 v2 声明只取 name。
        let name = match format {
            OpenCodeConfigFormat::V1 => match OpenCodeProviderConfig::deserialize(&settings_config)
            {
                Ok(config) => config.name,
                Err(e) => {
                    log::warn!("Failed to parse OpenCode provider '{id}': {e}");
                    continue;
                }
            },
            OpenCodeConfigFormat::V2 => settings_config
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        let native_format =
            (format == OpenCodeConfigFormat::V2).then_some(OpenCodeConfigFormat::V2);

        // Create provider
        let mut provider = Provider::with_id(
            id.clone(),
            name.unwrap_or_else(|| id.clone()),
            settings_config,
            None,
        );
        if native_format.is_some() {
            provider
                .meta
                .get_or_insert_with(Default::default)
                .opencode_config_format = native_format;
        }

        // Save to database
        if let Err(e) = state.db.save_provider(&AppType::OpenCode, &provider) {
            log::warn!("Failed to import OpenCode provider '{id}': {e}");
            continue;
        }

        imported += 1;
        log::info!("Imported OpenCode provider '{id}' from live config");
    }

    Ok(imported)
}

/// 从 ZCode 的个人规则文件导入供应商到数据库。
///
/// 用户在 ZCode 里自己建的规则（内置 / 账号连接、从模板新建的、新建空白的）归 ZCode 管，
/// 导入时跳过（见 [`crate::zcode_config::is_zcode_user_owned_rule`]）：CC Switch 表达不全
/// 它们的模板和端点，导入后一回写就会丢字段。
pub fn import_zcode_providers_from_live(state: &AppState) -> Result<usize, AppError> {
    let providers = crate::zcode_config::get_providers()?;
    if providers.is_empty() {
        return Ok(0);
    }

    let mut imported = 0;
    let mut updated = 0;
    // 只看 id、不解析 JSON：读不出来的行也算「已有」，导入不会按同一个 id 盖掉它（上游 get_provider_ids）。
    let existing_ids = state.db.get_provider_ids(&AppType::ZCode)?;
    let zcode_owned = crate::zcode_config::zcode_user_owned_provider_ids()?;

    for (id, settings_config) in providers {
        if zcode_owned.contains(&id) {
            continue;
        }

        if existing_ids.contains(&id) {
            match state.db.get_provider_by_id(&id, &AppType::ZCode) {
                Ok(Some(existing)) => {
                    // 字段级合并：只覆盖 ZCode 原生配置里真正存在的字段，
                    // 保留用户在 CC Switch 里改过的其余内容（如 notes、category）。
                    let merged = merge_zcode_settings(&existing.settings_config, &settings_config);
                    let name = zcode_renamed_in_live(&existing.settings_config, &settings_config)
                        .unwrap_or(&existing.name)
                        .to_owned();
                    if existing.settings_config != merged || existing.name != name {
                        let mut provider = existing;
                        provider.name = name;
                        provider.settings_config = merged;
                        if let Err(e) = state.db.save_provider(&AppType::ZCode, &provider) {
                            log::warn!(
                                "Failed to update ZCode provider '{id}' from live config: {e}"
                            );
                        } else {
                            updated += 1;
                            log::info!("Updated ZCode provider '{id}' from live config");
                        }
                    }
                }
                Ok(None) => {
                    log::warn!("ZCode provider '{id}' disappeared while importing live config")
                }
                Err(e) => log::warn!("Failed to look up ZCode provider '{id}': {e}"),
            }
            continue;
        }

        let name = zcode_display_name(&settings_config)
            .unwrap_or(&id)
            .to_owned();
        let mut provider = Provider::with_id(id.clone(), name, settings_config, None);
        provider.meta = Some(crate::provider::ProviderMeta {
            live_config_managed: Some(true),
            ..Default::default()
        });

        if let Err(e) = state.db.save_provider(&AppType::ZCode, &provider) {
            log::warn!("Failed to import ZCode provider '{id}': {e}");
            continue;
        }

        imported += 1;
        log::info!("Imported ZCode provider '{id}' from live config");
    }

    Ok(imported + updated)
}

/// ZCode 里显示的名称（规则的 `providerName`）。可以不填，和 CC Switch 的卡片名是两回事。
fn zcode_display_name(settings: &Value) -> Option<&str> {
    settings
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

/// 用户在 ZCode 里改过的新名称。没填，或者还是上次写进去的那个，都返回 None：
/// 这时卡片名归 CC Switch，不能拿标识或旧名称盖掉。
fn zcode_renamed_in_live<'a>(current: &Value, live: &'a Value) -> Option<&'a str> {
    zcode_display_name(live).filter(|name| zcode_display_name(current) != Some(*name))
}

/// 把 live 里的字段合并进已有配置：live 有的一律以 live 为准，
/// live 没有的保留数据库里的原值。顶层做浅合并即可——ZCode 的
/// 一条规则就是一层已知字段加一层 `extra`。
fn merge_zcode_settings(current: &Value, live: &Value) -> Value {
    let (Some(current_obj), Some(live_obj)) = (current.as_object(), live.as_object()) else {
        return live.clone();
    };
    let mut merged = current_obj.clone();
    for (key, value) in live_obj {
        let merged_value = match (key.as_str(), current_obj.get(key)) {
            // options：live 只还原得出 baseURL / apiKey，其余键（请求头、超时等）留 DB 的
            ("options", Some(Value::Object(db_options))) => match value.as_object() {
                Some(live_options) => {
                    let mut options = db_options.clone();
                    for (k, v) in live_options {
                        options.insert(k.clone(), v.clone());
                    }
                    Value::Object(options)
                }
                None => value.clone(),
            },
            // models：哪些模型、什么顺序以 live 为准；同 id 的模型逐键合并，live 带的键
            // （上下文 / 输出上限 `limit`，读回时总会带上）以 live 为准，名称等 live 表达不了的留 DB 的
            ("models", Some(Value::Object(db_models))) => match value.as_object() {
                Some(live_models) => Value::Object(
                    live_models
                        .iter()
                        .map(|(id, live_model)| {
                            let model = match (db_models.get(id), live_model) {
                                (Some(Value::Object(db_model)), Value::Object(lm)) => {
                                    let mut m = db_model.clone();
                                    for (k, v) in lm {
                                        m.insert(k.clone(), v.clone());
                                    }
                                    Value::Object(m)
                                }
                                (Some(db_model), _) => db_model.clone(),
                                (None, _) => live_model.clone(),
                            };
                            (id.clone(), model)
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            _ => value.clone(),
        };
        merged.insert(key.clone(), merged_value);
    }
    Value::Object(merged)
}

/// Import all providers from OpenClaw live config to database
///
/// This imports existing providers from ~/.openclaw/openclaw.json
/// into the CC Switch database. Each provider found will be added to the
/// database with is_current set to false.
pub fn import_openclaw_providers_from_live(state: &AppState) -> Result<usize, AppError> {
    use crate::openclaw_config;

    let providers = openclaw_config::get_typed_providers()?;
    if providers.is_empty() {
        return Ok(0);
    }

    let mut imported = 0;
    let existing = state.db.get_provider_ids(&AppType::OpenClaw)?;

    for (id, config) in providers {
        // Validate: skip entries with empty id or no models
        if id.trim().is_empty() {
            log::warn!("Skipping OpenClaw provider with empty id");
            continue;
        }
        if config.models.is_empty() {
            log::warn!("Skipping OpenClaw provider '{id}': no models defined");
            continue;
        }

        // Skip if already exists in database
        if existing.contains(&id) {
            log::debug!("OpenClaw provider '{id}' already exists in database, skipping");
            continue;
        }

        // Convert to Value for settings_config
        let settings_config = match serde_json::to_value(&config) {
            Ok(v) => v,
            Err(e) => {
                log::warn!("Failed to serialize OpenClaw provider '{id}': {e}");
                continue;
            }
        };

        // Determine display name: use first model name if available, otherwise use id
        let display_name = config
            .models
            .first()
            .and_then(|m| m.name.clone())
            .unwrap_or_else(|| id.clone());

        // Create provider
        let provider = Provider::with_id(id.clone(), display_name, settings_config, None);

        // Save to database
        if let Err(e) = state.db.save_provider(&AppType::OpenClaw, &provider) {
            log::warn!("Failed to import OpenClaw provider '{id}': {e}");
            continue;
        }

        imported += 1;
        log::info!("Imported OpenClaw provider '{id}' from live config");
    }

    Ok(imported)
}

pub fn import_hermes_providers_from_live(state: &AppState) -> Result<usize, AppError> {
    let providers = crate::hermes_config::get_providers()?;
    if providers.is_empty() {
        return Ok(0);
    }

    let existing = state.db.get_provider_ids(&AppType::Hermes)?;
    let mut imported = 0;
    for (id, settings_config) in providers {
        if existing.contains(&id) {
            continue;
        }
        let mut provider = Provider::with_id(id.clone(), id.clone(), settings_config, None);
        provider
            .meta
            .get_or_insert_with(Default::default)
            .live_config_managed = Some(true);
        state.db.save_provider(&AppType::Hermes, &provider)?;
        imported += 1;
    }
    Ok(imported)
}

/// Remove an OpenClaw provider from live config
///
/// This removes a specific provider from ~/.openclaw/openclaw.json
/// without affecting other providers in the file.
fn remove_openclaw_provider_from_live(provider_id: &str) -> Result<(), AppError> {
    use crate::openclaw_config;

    // Check if OpenClaw config directory exists
    if !openclaw_config::get_openclaw_dir().exists() {
        log::debug!("OpenClaw config directory doesn't exist, skipping removal of '{provider_id}'");
        return Ok(());
    }

    openclaw_config::remove_provider(provider_id)?;
    log::info!("OpenClaw provider '{provider_id}' removed from live config");

    Ok(())
}

fn remove_hermes_provider_from_live(provider_id: &str) -> Result<(), AppError> {
    crate::hermes_config::remove_provider(provider_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn zcode_import_merge_keeps_what_live_cannot_express() {
        let db = json!({
            "kind": "anthropic",
            "options": {"baseURL": "https://old", "apiKey": "old", "timeout": 30},
            "models": {
                "glm-5.2": {"name": "GLM 5.2", "limit": {"context": 200000}},
                "dropped": {"name": "Dropped"}
            },
            "notes": "mine"
        });
        let live = json!({
            "kind": "anthropic",
            "options": {"baseURL": "https://new", "apiKey": "new"},
            "models": {"glm-5.2": {}, "glm-5.2-air": {}}
        });
        let merged = merge_zcode_settings(&db, &live);
        assert_eq!(merged["options"]["baseURL"], json!("https://new"));
        assert_eq!(merged["options"]["timeout"], json!(30));
        assert_eq!(merged["models"]["glm-5.2"]["name"], json!("GLM 5.2"));
        assert_eq!(
            merged["models"]["glm-5.2"]["limit"]["context"],
            json!(200000)
        );
        assert!(merged["models"].get("dropped").is_none());
        assert_eq!(merged["models"]["glm-5.2-air"], json!({}));
        assert_eq!(merged["notes"], json!("mine"));
        // 再合并一次结果不变：启动导入不会每次都重存
        assert_eq!(merge_zcode_settings(&merged, &live), merged);
    }

    #[test]
    #[serial_test::serial]
    fn zcode_import_keeps_the_card_name_unless_renamed_in_zcode() {
        // (库里的显示名称, 文件里的显示名称, 导入后的卡片名)
        for (stored, live, expected) in [
            (None, None, "My card"),
            (Some("Preset"), Some("Preset"), "My card"),
            (Some("Preset"), None, "My card"),
            (Some("Preset"), Some("Renamed in ZCode"), "Renamed in ZCode"),
            (None, Some("Named in ZCode"), "Named in ZCode"),
        ] {
            let _home = crate::test_support::TestHome::new();
            let state = AppState::new(std::sync::Arc::new(
                crate::database::Database::memory().unwrap(),
            ));
            let config = |name: Option<&str>| {
                let mut config = json!({
                    "kind": "anthropic",
                    "options": {"baseURL": "https://relay.example.com", "apiKey": "sk-test"},
                    "models": {"m1": {}},
                    "enabled": true
                });
                if let Some(name) = name {
                    config["name"] = json!(name);
                }
                config
            };
            let card = Provider::with_id("relay-z".into(), "My card".into(), config(stored), None);
            state.db.save_provider(&AppType::ZCode, &card).unwrap();
            crate::zcode_config::set_provider("relay-z", config(live)).unwrap();

            import_zcode_providers_from_live(&state).unwrap();
            let saved = state
                .db
                .get_provider_by_id("relay-z", &AppType::ZCode)
                .unwrap()
                .unwrap();
            assert_eq!(saved.name, expected, "{stored:?} -> {live:?}");
            // 再启动一次不会又改回去
            assert_eq!(import_zcode_providers_from_live(&state).unwrap(), 0);
        }
    }

    #[test]
    fn zcode_import_merge_takes_limits_from_live() {
        let db = json!({
            "models": {
                "a": {"name": "A", "limit": {"context": 200000, "output": 8000}},
                "b": {"limit": {"context": 1000}}
            }
        });
        // ZCode 里改过 a 的上限、删了 b 的上限：读回器给每个模型都带 limit
        let live = json!({
            "models": {"a": {"limit": {"context": 60000}}, "b": {"limit": {}}}
        });
        let merged = merge_zcode_settings(&db, &live);
        assert_eq!(
            merged["models"]["a"],
            json!({"name": "A", "limit": {"context": 60000}})
        );
        assert_eq!(merged["models"]["b"], json!({"limit": {}}));
    }

    #[test]
    fn category_less_fixed_follow_login_backfill_preserves_logout() {
        let provider = Provider::with_id(
            crate::database::CODEX_OFFICIAL_PROVIDER_ID.to_string(),
            "OpenAI Official".to_string(),
            json!({
                "auth": {
                    "auth_mode": "chatgpt",
                    "tokens": { "refresh_token": "old-refresh-token" }
                },
                "config": "model = \"old-model\"\n"
            }),
            None,
        );
        assert!(crate::proxy::providers::is_codex_official_provider(
            &provider
        ));

        for live_auth in [json!({}), json!({ "auth_mode": "chatgpt" })] {
            let live_settings = json!({
                "auth": live_auth,
                "config": "model = \"live-model\"\n"
            });
            let backfilled = restore_live_settings_for_provider_backfill(
                &AppType::Codex,
                &provider,
                live_settings.clone(),
            );

            assert_eq!(
                backfilled, live_settings,
                "a legacy official card must not restore the stored login after logout"
            );
        }
    }

    #[test]
    fn category_less_fixed_third_party_backfill_keeps_stored_api_key() {
        let provider = Provider::with_id(
            crate::database::CODEX_OFFICIAL_PROVIDER_ID.to_string(),
            "Custom API".to_string(),
            json!({
                "auth": { "OPENAI_API_KEY": "sk-db-only" },
                "config": "model_provider = \"custom\"\n"
            }),
            None,
        );
        assert!(!crate::proxy::providers::is_codex_official_provider(
            &provider
        ));
        let backfilled = restore_live_settings_for_provider_backfill(
            &AppType::Codex,
            &provider,
            json!({ "auth": {}, "config": "model_provider = \"custom\"\n" }),
        );

        assert_eq!(backfilled, provider.settings_config);
    }

    #[test]
    fn codex_switch_backfill_keeps_stored_auth_when_live_has_no_credential() {
        // Repro of #7433: the provider table declares its own Authorization
        // header, so the switch injects no bearer token into config.toml, and
        // default mode deletes the shared auth.json. Live is `{ auth: {}, … }`
        // while the stored key is the only remaining copy — the switch-away
        // backfill must keep it, while still capturing the Live config.toml.
        let mut provider = Provider::with_id(
            "header-auth".to_string(),
            "Header Auth".to_string(),
            json!({
                "auth": { "OPENAI_API_KEY": "sk-db-only" },
                "config": "model_provider = \"custom\"\nmodel = \"old-model\"\n"
            }),
            None,
        );
        provider.category = Some("custom".to_string());

        let live_settings = json!({
            "auth": {},
            "config": "model_provider = \"custom\"\nmodel = \"live-model\"\n"
        });

        let result =
            restore_live_settings_for_provider_backfill(&AppType::Codex, &provider, live_settings);

        assert_eq!(
            result.get("auth"),
            Some(&json!({ "OPENAI_API_KEY": "sk-db-only" })),
            "a credential-less Live auth.json must not erase the stored provider key"
        );
        assert_eq!(
            result.get("config"),
            Some(&json!(
                "model_provider = \"custom\"\nmodel = \"live-model\"\n"
            )),
            "Live still owns the config.toml snapshot"
        );
    }

    #[test]
    fn codex_switch_backfill_keeps_live_auth_when_it_carries_material() {
        // Positive control: a Live auth.json that does carry material stays
        // authoritative (the manual `~/.codex/auth.json` edit path).
        let mut provider = Provider::with_id(
            "custom".to_string(),
            "Custom".to_string(),
            json!({
                "auth": { "OPENAI_API_KEY": "sk-db-stale" },
                "config": "model_provider = \"custom\"\n"
            }),
            None,
        );
        provider.category = Some("custom".to_string());

        let live_settings = json!({
            "auth": { "OPENAI_API_KEY": "sk-live" },
            "config": "model_provider = \"custom\"\n"
        });

        let result =
            restore_live_settings_for_provider_backfill(&AppType::Codex, &provider, live_settings);

        assert_eq!(
            result.get("auth"),
            Some(&json!({ "OPENAI_API_KEY": "sk-live" }))
        );
    }

    #[test]
    fn proxy_oauth_codex_snapshot_neutralizes_official_auth_fallback() {
        let poisoned_config = "model_provider = \"custom\"\n\n[model_providers.custom]\nname = \"xai\"\nbase_url = \"https://api.x.ai/v1\"\nwire_api = \"responses\"\nrequires_openai_auth = true\n";
        let settings = json!({
            "auth": { "OPENAI_API_KEY": "" },
            "config": poisoned_config,
        });

        // The raw managed-OAuth snapshot is exactly what the keyless safety
        // gate refuses — the switch regression this neutralization fixes.
        assert!(crate::codex_config::preflight_codex_live_write(
            None,
            &settings["auth"],
            Some(poisoned_config)
        )
        .is_err());

        let mut provider = Provider::with_id(
            "grok-oauth".to_string(),
            "xAI (Grok) OAuth".to_string(),
            settings.clone(),
            None,
        );
        provider.meta = Some(crate::provider::ProviderMeta {
            provider_type: Some("xai_oauth".to_string()),
            ..Default::default()
        });
        neutralize_codex_proxy_oauth_fallback(&AppType::Codex, &mut provider);
        let config = provider.settings_config["config"].as_str().expect("config");
        assert!(config.contains("requires_openai_auth = false"));
        assert!(crate::codex_config::preflight_codex_live_write(
            None,
            &provider.settings_config["auth"],
            Some(config)
        )
        .is_ok());

        // codex_oauth keeps its fallback shape — the official login IS its
        // credential — and non-Codex app types are untouched entirely.
        let mut official = Provider::with_id(
            "chatgpt".to_string(),
            "ChatGPT".to_string(),
            settings.clone(),
            None,
        );
        official.meta = Some(crate::provider::ProviderMeta {
            provider_type: Some("codex_oauth".to_string()),
            ..Default::default()
        });
        neutralize_codex_proxy_oauth_fallback(&AppType::Codex, &mut official);
        assert!(official.settings_config["config"]
            .as_str()
            .expect("config")
            .contains("requires_openai_auth = true"));

        let mut claude_card = provider.clone();
        claude_card.settings_config = settings;
        neutralize_codex_proxy_oauth_fallback(&AppType::Claude, &mut claude_card);
        assert!(claude_card.settings_config["config"]
            .as_str()
            .expect("config")
            .contains("requires_openai_auth = true"));
    }

    #[test]
    fn update_toml_common_config_preserves_comments_and_key_order() {
        let config = r#"# user comment
model = "gpt-5.5"
model_provider = "custom"
disable_response_storage = true

[model_providers.custom]
# provider comment
name = "Custom"
base_url = "https://example.com/v1"
"#;
        let snippet = "[tui]\nnotifications = true\n";

        let merged = update_toml_common_config_snippet(config, snippet, true).unwrap();
        assert!(merged.contains("# user comment"));
        assert!(merged.contains("# provider comment"));
        assert!(merged.find("model = ").unwrap() < merged.find("model_provider = ").unwrap());
        assert!(
            merged.find("model_provider = ").unwrap()
                < merged.find("disable_response_storage").unwrap()
        );
        assert!(merged.contains("[tui]"));
        assert!(!merged.contains("[model_providers]\n"));

        let removed = update_toml_common_config_snippet(&merged, snippet, false).unwrap();
        assert!(!removed.contains("[tui]"));
        assert!(removed.contains("# user comment"));
    }

    #[test]
    fn update_toml_common_config_removes_only_matching_values() {
        let snippet = "[tui]\nnotifications = true\n";
        let merged =
            update_toml_common_config_snippet("[tui]\nnotifications = false\n", snippet, true)
                .unwrap();
        assert!(merged.contains("notifications = true"));

        let removed =
            update_toml_common_config_snippet("[tui]\nnotifications = false\n", snippet, false)
                .unwrap();
        assert!(removed.contains("notifications = false"));
    }

    #[test]
    fn claude_common_config_apply_and_remove_roundtrip_for_non_overlapping_fields() {
        let settings = json!({
            "env": {
                "ANTHROPIC_API_KEY": "sk-test"
            }
        });
        let snippet = r#"{
  "includeCoAuthoredBy": false,
  "env": {
    "CLAUDE_CODE_USE_BEDROCK": "1"
  }
}"#;

        let applied =
            apply_common_config_to_settings(&AppType::Claude, &settings, snippet).unwrap();
        assert_eq!(applied["includeCoAuthoredBy"], json!(false));
        assert_eq!(applied["env"]["CLAUDE_CODE_USE_BEDROCK"], json!("1"));

        let stripped =
            remove_common_config_from_settings(&AppType::Claude, &applied, snippet).unwrap();
        assert_eq!(stripped, settings);
    }

    #[test]
    fn codex_common_config_apply_and_remove_roundtrip_for_non_overlapping_fields() {
        let settings = json!({
            "auth": {
                "OPENAI_API_KEY": "sk-test"
            },
            "config": "model_provider = \"openai\"\n[general]\nmodel = \"gpt-5\"\n"
        });
        let snippet = "[shared]\nreasoning = \"medium\"\n";

        let applied = apply_common_config_to_settings(&AppType::Codex, &settings, snippet).unwrap();
        let applied_config = applied["config"].as_str().unwrap_or_default();
        assert!(applied_config.contains("[shared]"));
        assert!(applied_config.contains("reasoning = \"medium\""));

        let stripped =
            remove_common_config_from_settings(&AppType::Codex, &applied, snippet).unwrap();
        assert_eq!(stripped, settings);
    }

    #[test]
    fn explicit_common_config_flag_overrides_legacy_subset_detection() {
        let mut provider = Provider::with_id(
            "claude-test".to_string(),
            "Claude Test".to_string(),
            json!({
                "includeCoAuthoredBy": false
            }),
            None,
        );
        provider.meta = Some(crate::provider::ProviderMeta {
            common_config_enabled: Some(false),
            ..Default::default()
        });

        assert!(
            !provider_uses_common_config(
                &AppType::Claude,
                &provider,
                Some(r#"{ "includeCoAuthoredBy": false }"#),
            ),
            "explicit false should win over legacy subset detection"
        );
    }

    #[test]
    fn claude_common_config_array_subset_detection_and_strip_preserve_extra_items() {
        let settings = json!({
            "allowedTools": ["tool1", "tool2"]
        });
        let snippet = r#"{
  "allowedTools": ["tool1"]
}"#;

        assert!(
            settings_contain_common_config(&AppType::Claude, &settings, snippet),
            "array subset should be detected for legacy providers"
        );

        let stripped =
            remove_common_config_from_settings(&AppType::Claude, &settings, snippet).unwrap();
        assert_eq!(
            stripped,
            json!({
                "allowedTools": ["tool2"]
            })
        );
    }

    #[test]
    fn codex_common_config_array_subset_detection_and_strip_preserve_extra_items() {
        let settings = json!({
            "auth": {},
            "config": "allowed_tools = [\"tool1\", \"tool2\"]\n"
        });
        let snippet = "allowed_tools = [\"tool1\"]\n";

        assert!(
            settings_contain_common_config(&AppType::Codex, &settings, snippet),
            "TOML array subset should be detected for legacy providers"
        );

        let stripped =
            remove_common_config_from_settings(&AppType::Codex, &settings, snippet).unwrap();
        assert_eq!(stripped["auth"], json!({}));
        let stripped_config = stripped["config"].as_str().unwrap_or_default();
        let parsed = stripped_config
            .parse::<DocumentMut>()
            .expect("stripped codex config should remain valid TOML");
        let allowed_tools = parsed["allowed_tools"]
            .as_array()
            .expect("allowed_tools should remain an array");
        let values: Vec<&str> = allowed_tools
            .iter()
            .map(|value| value.as_str().expect("tool id should be string"))
            .collect();
        assert_eq!(values, vec!["tool2"]);
    }

    #[test]
    fn grokbuild_backfill_does_not_persist_projected_mcp_servers() {
        let provider = Provider::with_id(
            "grok".to_string(),
            "Grok".to_string(),
            json!({ "config": "[models]\ndefault = \"grok\"\n" }),
            None,
        );
        let live = json!({
            "config": "[models]\ndefault = \"grok\"\n\n[mcp_servers.echo]\ncommand = \"echo\"\n"
        });

        let restored =
            restore_live_settings_for_provider_backfill(&AppType::GrokBuild, &provider, live);
        let config = restored["config"].as_str().expect("config text");
        assert!(config.contains("default = \"grok\""));
        assert!(!config.contains("mcp_servers"));
    }

    #[test]
    fn grokbuild_backfill_restores_custom_model_without_losing_live_edits() {
        let stored = "[models]\ndefault = \"relay\"\n\n[model.relay]\nmodel = \"grok\"\nname = \"Relay\"\nbase_url = \"https://example.com/v1\"\napi_key = \"test-key\"\napi_backend = \"responses\"\ncontext_window = 500000\n";
        let provider = Provider::with_id(
            "grok".into(),
            "Grok".into(),
            json!({"config": stored}),
            None,
        );
        for live in [
            stored.replace("default = \"relay\"", "default = \"builtin\""),
            stored.replace("default = \"relay\"\n", ""),
        ] {
            let live = format!("{live}\n# edited outside CC Switch\n[custom]\nvalue = 42\n\n[mcp_servers.echo]\ncommand = \"echo\"\n");
            let restored = restore_live_settings_for_provider_backfill(
                &AppType::GrokBuild,
                &provider,
                json!({"config": live}),
            );
            let config = restored["config"].as_str().unwrap();
            crate::grok_config::validate_config_toml(config).unwrap();
            assert_eq!(
                crate::grok_config::extract_model_config(config)
                    .unwrap()
                    .profile,
                "relay"
            );
            assert!(config.contains("# edited outside CC Switch"));
            assert!(config.contains("value = 42"));
            assert!(!config.contains("mcp_servers"));
        }
    }
}
