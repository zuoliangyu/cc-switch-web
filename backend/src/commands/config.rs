use crate::app_config::AppType;
use crate::codex_config;
use crate::config;
use crate::settings;

use std::str::FromStr;

pub(crate) enum ConfigCommandError {
    BadRequest(String),
    Internal(String),
}

impl ConfigCommandError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }
}

pub(crate) fn invalid_json_format_error(error: serde_json::Error) -> String {
    let lang = settings::get_settings()
        .language
        .unwrap_or_else(|| "zh".to_string());

    match lang.as_str() {
        "en" => format!("Invalid JSON format: {error}"),
        "ja" => format!("JSON形式が無効です: {error}"),
        _ => format!("无效的 JSON 格式: {error}"),
    }
}

fn invalid_toml_format_error(error: toml_edit::TomlError) -> String {
    let lang = settings::get_settings()
        .language
        .unwrap_or_else(|| "zh".to_string());

    match lang.as_str() {
        "en" => format!("Invalid TOML format: {error}"),
        "ja" => format!("TOML形式が無効です: {error}"),
        _ => format!("无效的 TOML 格式: {error}"),
    }
}

pub(crate) fn validate_common_config_snippet(app_type: &str, snippet: &str) -> Result<(), String> {
    if snippet.trim().is_empty() {
        return Ok(());
    }

    match app_type {
        "claude" | "gemini" | "omo" | "omo-slim" => {
            serde_json::from_str::<serde_json::Value>(snippet)
                .map_err(invalid_json_format_error)?;
        }
        "codex" => {
            snippet
                .parse::<toml_edit::DocumentMut>()
                .map_err(invalid_toml_format_error)?;
        }
        _ => {}
    }

    Ok(())
}

/// 应用当前生效的配置目录（含设置里的目录覆盖）。
///
/// `qoder_edition` / `workbuddy_edition`：设置页切了版本但还没保存时，按页面上选的版本查
/// （上游 #10319、06984b52）。
pub(crate) fn get_config_dir_internal(
    app: String,
    qoder_edition: Option<crate::qoder_config::QoderEdition>,
    workbuddy_edition: Option<crate::workbuddy_config::WorkBuddyEdition>,
) -> Result<String, String> {
    let dir = match AppType::from_str(&app).map_err(|e| e.to_string())? {
        AppType::ClaudeDesktop => {
            crate::claude_desktop_config::get_config_library_path().map_err(|e| e.to_string())?
        }
        AppType::Claude => config::get_claude_config_dir(),
        AppType::Codex => codex_config::get_codex_config_dir(),
        AppType::Gemini => crate::gemini_config::get_gemini_dir(),
        AppType::GrokBuild => crate::grok_config::get_grok_config_dir(),
        AppType::OpenCode => crate::opencode_config::get_opencode_dir(),
        AppType::OpenClaw => crate::openclaw_config::get_openclaw_dir(),
        AppType::Hermes => crate::hermes_config::get_hermes_dir(),
        AppType::Pi => crate::pi_config::get_pi_agent_dir().map_err(|e| e.to_string())?,
        AppType::Mcode => crate::mcode_config::config_path()
            .parent()
            .unwrap()
            .to_path_buf(),
        AppType::Kimi => crate::kimi_config::data_dir(),
        AppType::Dsh => crate::dsh_config::data_dir(),
        AppType::Agy => crate::agy_config::effective_config_dir(),
        AppType::Omp => crate::omp_config::get_omp_agent_dir().map_err(|e| e.to_string())?,
        AppType::Copilot => crate::copilot_config::copilot_dir(),
        AppType::WorkBuddy => crate::workbuddy_config::data_dir_for(
            workbuddy_edition.unwrap_or_else(crate::workbuddy_config::current_edition),
        ),
        AppType::Codebuddy => crate::codebuddy_config::data_dir(),
        AppType::ZCode => crate::zcode_config::get_zcode_dir(),
        AppType::Qoder => crate::qoder_config::data_dir(
            qoder_edition.unwrap_or_else(crate::qoder_config::current_edition),
        ),
        AppType::StepCode => {
            crate::stepcode_config::get_stepcode_config_root().map_err(|e| e.to_string())?
        }
    };

    Ok(dir.to_string_lossy().to_string())
}

/// 服务端这台机器上有没有装这个桌面应用（只查应用本体，不看配置文件；上游 922faa60
/// `is_desktop_app_installed`）。WorkBuddy 按版本查，不传就是当前选中的。
pub(crate) async fn is_desktop_app_installed_internal(
    app: String,
    workbuddy_edition: Option<crate::workbuddy_config::WorkBuddyEdition>,
) -> Result<bool, String> {
    let app = AppType::from_str(&app).map_err(|e| e.to_string())?;
    let (name, probe): (&str, Box<dyn FnOnce() -> bool + Send>) = match app {
        AppType::WorkBuddy => {
            let edition =
                workbuddy_edition.unwrap_or_else(crate::workbuddy_config::current_edition);
            (
                edition.display_name(),
                Box::new(move || crate::workbuddy_config::is_app_installed(edition)),
            )
        }
        AppType::ZCode => (
            "ZCode",
            Box::new(|| crate::desktop_app::is_installed("ZCode")),
        ),
        other => return Err(format!("{} 不支持桌面应用检测", other.as_str())),
    };
    tokio::task::spawn_blocking(probe)
        .await
        .map_err(|e| format!("检测 {name} 失败: {e}"))
}

/// 不看设置里目录覆盖时应用自己用的目录（设置页「恢复默认目录」显示它；Web 的默认目录由
/// 后端给，与平台、环境变量一致）。`qoder_edition` / `workbuddy_edition` 同
/// [`get_config_dir_internal`]。
pub(crate) fn get_default_config_dir_internal(
    app: String,
    qoder_edition: Option<crate::qoder_config::QoderEdition>,
    workbuddy_edition: Option<crate::workbuddy_config::WorkBuddyEdition>,
) -> Result<String, String> {
    let dir = match AppType::from_str(&app).map_err(|e| e.to_string())? {
        AppType::ClaudeDesktop => crate::claude_desktop_config::get_default_config_library_path()
            .map_err(|e| e.to_string())?,
        AppType::Claude => config::get_default_claude_config_dir(),
        AppType::Codex => codex_config::get_default_codex_config_dir(),
        AppType::Gemini => crate::gemini_config::get_default_gemini_dir(),
        AppType::GrokBuild => config::get_home_dir().join(".grok"),
        AppType::OpenCode => crate::opencode_config::get_default_opencode_dir(),
        AppType::OpenClaw => crate::openclaw_config::get_default_openclaw_dir(),
        AppType::Hermes => crate::hermes_config::get_default_hermes_dir(),
        AppType::Pi => config::get_home_dir().join(".pi").join("agent"),
        AppType::Mcode => crate::mcode_config::native_data_dir(),
        AppType::Kimi => crate::kimi_config::native_data_dir(),
        AppType::Dsh => crate::dsh_config::native_data_dir(),
        // agy 的目录覆盖是配置根目录（上游 `defaultFolder: ".gemini"`），默认即 `~/.gemini`。
        AppType::Agy => crate::agy_config::native_root_dir(),
        AppType::Omp => crate::omp_config::get_omp_native_agent_dir().map_err(|e| e.to_string())?,
        // 以下应用的默认目录跟随各自的环境变量（`COPILOT_HOME` 等），否则在主目录下。
        AppType::Copilot => crate::copilot_config::native_copilot_dir(),
        AppType::WorkBuddy => crate::workbuddy_config::native_data_dir(
            workbuddy_edition.unwrap_or_else(crate::workbuddy_config::current_edition),
        ),
        AppType::Codebuddy => crate::codebuddy_config::native_data_dir(),
        // ZCode 默认目录 `~/.zcode`（设备级覆盖见 `zcode_config_dir`）
        AppType::ZCode => config::get_home_dir().join(".zcode"),
        // Qoder 两个版本各有默认目录与目录覆盖（`qoder_config_dir` / `qoder_cn_config_dir`）
        AppType::Qoder => crate::qoder_config::native_data_dir(
            qoder_edition.unwrap_or_else(crate::qoder_config::current_edition),
        ),
        // 默认 `~/.stepcode`，跟随 `STEP_CODING_AGENT_DIR` / `STEPCODE_CONFIG_DIR`
        AppType::StepCode => {
            crate::stepcode_config::get_stepcode_native_config_root().map_err(|e| e.to_string())?
        }
    };

    Ok(dir.to_string_lossy().to_string())
}

pub(crate) fn get_common_config_snippet_internal(
    state: &crate::store::AppState,
    app_type: &str,
) -> Result<Option<String>, String> {
    state
        .db
        .get_config_snippet_by_id(app_type)
        .map_err(|e| e.to_string())
}

pub(crate) fn set_common_config_snippet_internal(
    state: &crate::store::AppState,
    app_type: &str,
    snippet: String,
) -> Result<(), ConfigCommandError> {
    let is_cleared = snippet.trim().is_empty();
    let old_snippet = state
        .db
        .get_config_snippet_by_id(app_type)
        .map_err(|e| ConfigCommandError::internal(e.to_string()))?;

    validate_common_config_snippet(app_type, &snippet).map_err(ConfigCommandError::bad_request)?;

    let value = if is_cleared { None } else { Some(snippet) };

    if matches!(app_type, "claude" | "codex" | "gemini") {
        if let Some(legacy_snippet) = old_snippet
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            let app = AppType::from_str(app_type)
                .map_err(|e| ConfigCommandError::bad_request(e.to_string()))?;
            crate::services::provider::ProviderService::migrate_legacy_common_config_usage(
                state,
                app,
                legacy_snippet,
            )
            .map_err(|e| ConfigCommandError::internal(e.to_string()))?;
        }
    }

    state
        .db
        .set_config_snippet_by_id(app_type, value)
        .map_err(|e| ConfigCommandError::internal(e.to_string()))?;
    state
        .db
        .set_config_snippet_cleared_by_id(app_type, is_cleared)
        .map_err(|e| ConfigCommandError::internal(e.to_string()))?;

    if matches!(app_type, "claude" | "codex" | "gemini") {
        let app = AppType::from_str(app_type)
            .map_err(|e| ConfigCommandError::bad_request(e.to_string()))?;
        crate::services::provider::ProviderService::sync_current_provider_for_app(state, app)
            .map_err(|e| ConfigCommandError::internal(e.to_string()))?;
    }

    if app_type == "omo"
        && state
            .db
            .get_current_omo_provider(&AppType::OpenCode, "omo")
            .map_err(|e| ConfigCommandError::internal(e.to_string()))?
            .is_some()
    {
        crate::services::omo::OmoService::write_config_to_file(
            state,
            &crate::services::omo::STANDARD,
        )
        .map_err(|e| ConfigCommandError::internal(e.to_string()))?;
    }
    if app_type == "omo-slim"
        && state
            .db
            .get_current_omo_provider(&AppType::OpenCode, "omo-slim")
            .map_err(|e| ConfigCommandError::internal(e.to_string()))?
            .is_some()
    {
        crate::services::omo::OmoService::write_config_to_file(state, &crate::services::omo::SLIM)
            .map_err(|e| ConfigCommandError::internal(e.to_string()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_common_config_snippet;

    #[test]
    fn validate_common_config_snippet_accepts_comment_only_codex_snippet() {
        validate_common_config_snippet("codex", "# comment only\n")
            .expect("comment-only codex snippet should be valid");
    }

    #[test]
    fn validate_common_config_snippet_rejects_invalid_codex_snippet() {
        let err = validate_common_config_snippet("codex", "[broken")
            .expect_err("invalid codex snippet should be rejected");
        assert!(
            err.contains("TOML") || err.contains("toml") || err.contains("格式"),
            "expected TOML validation error, got {err}"
        );
    }

    /// 上游 #10319 `qoder_directory_query_can_target_an_unsaved_edition`（Web 版另测默认目录）。
    #[test]
    #[serial_test::serial]
    fn qoder_directory_query_can_target_an_unsaved_edition() {
        use super::{get_config_dir_internal, get_default_config_dir_internal};
        use crate::qoder_config::QoderEdition;

        let home = tempfile::tempdir().unwrap();
        let _env = crate::test_support::EnvVars::new()
            .set("CC_SWITCH_TEST_HOME", home.path())
            .remove("QODER_CONFIG_DIR")
            .remove("QODERCN_CONFIG_DIR");
        let previous = crate::settings::get_settings();
        let global = home
            .path()
            .join("qoder-global")
            .to_string_lossy()
            .into_owned();
        let cn = home.path().join("qoder-cn").to_string_lossy().into_owned();
        let mut settings = previous.clone();
        settings.qoder_edition = Some(QoderEdition::Global);
        settings.qoder_config_dir = Some(global.clone());
        settings.qoder_cn_config_dir = Some(cn.clone());
        crate::settings::update_settings(settings).unwrap();

        for (requested, expected) in [
            (Some(QoderEdition::Cn), &cn),
            (Some(QoderEdition::Global), &global),
            (None, &global),
        ] {
            assert_eq!(
                get_config_dir_internal("qoder".into(), requested, None).unwrap(),
                *expected
            );
        }
        assert_eq!(crate::qoder_config::current_edition(), QoderEdition::Global);
        // 「恢复默认」不看目录覆盖，按页面上选的版本给默认目录。
        assert_eq!(
            get_default_config_dir_internal("qoder".into(), Some(QoderEdition::Cn), None).unwrap(),
            home.path().join(".qoder-cn").to_string_lossy()
        );
        assert_eq!(
            get_default_config_dir_internal("qoder".into(), None, None).unwrap(),
            home.path().join(".qoder").to_string_lossy()
        );

        let mut settings = crate::settings::get_settings();
        settings.qoder_edition = Some(QoderEdition::Cn);
        crate::settings::update_settings(settings).unwrap();
        assert_eq!(
            get_config_dir_internal("qoder".into(), None, None).unwrap(),
            cn
        );
        assert_eq!(
            get_config_dir_internal("qoder".into(), Some(QoderEdition::Global), None).unwrap(),
            global
        );
        assert_eq!(crate::qoder_config::current_edition(), QoderEdition::Cn);

        crate::settings::update_settings(previous).unwrap();
    }

    /// 上游 06984b52 的同名用例（Web 版另测「恢复默认」用的默认目录）。
    #[test]
    #[serial_test::serial]
    fn workbuddy_directory_query_can_target_an_unsaved_edition() {
        use super::{get_config_dir_internal, get_default_config_dir_internal};
        use crate::workbuddy_config::{current_edition, WorkBuddyEdition};

        let home = crate::test_support::TestHome::new();
        let _env = crate::test_support::EnvVars::new()
            .remove("WORKBUDDY_CONFIG_DIR")
            .remove("WORKBUDDY_AI_CONFIG_DIR");
        let path = |name: &str| home.path().join(name).to_string_lossy().into_owned();
        let (cn, global) = (path("workbuddy-cn"), path("workbuddy-ai"));
        let select = |edition: WorkBuddyEdition| {
            let mut settings = crate::settings::get_settings();
            settings.workbuddy_edition = Some(edition);
            settings.workbuddy_config_dir = Some(cn.clone());
            settings.workbuddy_ai_config_dir = Some(global.clone());
            crate::settings::update_settings(settings).unwrap();
        };
        let dir = |edition| get_config_dir_internal("workbuddy".into(), None, edition).unwrap();
        let default_dir =
            |edition| get_default_config_dir_internal("workbuddy".into(), None, edition).unwrap();

        select(WorkBuddyEdition::Cn);
        assert_eq!(dir(Some(WorkBuddyEdition::Global)), global);
        assert_eq!(dir(Some(WorkBuddyEdition::Cn)), cn);
        assert_eq!(dir(None), cn);
        assert_eq!(
            default_dir(Some(WorkBuddyEdition::Global)),
            path(".workbuddy-ai")
        );
        assert_eq!(default_dir(None), path(".workbuddy"));
        assert_eq!(current_edition(), WorkBuddyEdition::Cn);

        select(WorkBuddyEdition::Global);
        assert_eq!(dir(None), global);
        assert_eq!(dir(Some(WorkBuddyEdition::Cn)), cn);
        assert_eq!(default_dir(None), path(".workbuddy-ai"));
        assert_eq!(current_edition(), WorkBuddyEdition::Global);
    }

    /// 新加目录覆盖的应用：当前目录跟设置走，「恢复默认」仍是应用自己的默认目录。
    #[test]
    #[serial_test::serial]
    fn default_directory_ignores_the_settings_override() {
        use super::{get_config_dir_internal, get_default_config_dir_internal};

        let home = tempfile::tempdir().unwrap();
        let _env = crate::test_support::EnvVars::new()
            .set("CC_SWITCH_TEST_HOME", home.path())
            .remove("COPILOT_HOME")
            .remove("WORKBUDDY_CONFIG_DIR")
            .remove("WORKBUDDY_AI_CONFIG_DIR")
            .remove("CODEBUDDY_CONFIG_DIR")
            .remove("KIMI_CODE_HOME")
            .remove("MINIMAX_DATA_DIR")
            .remove("MAVIS_DATA_DIR");
        let previous = crate::settings::get_settings();
        let custom = |name: &str| home.path().join("custom").join(name);
        let mut settings = previous.clone();
        settings.copilot_config_dir = Some(custom("copilot").to_string_lossy().into_owned());
        settings.workbuddy_edition = Some(crate::workbuddy_config::WorkBuddyEdition::Cn);
        settings.workbuddy_config_dir = Some(custom("workbuddy").to_string_lossy().into_owned());
        settings.codebuddy_config_dir = Some(custom("codebuddy").to_string_lossy().into_owned());
        settings.kimi_config_dir = Some(custom("kimi").to_string_lossy().into_owned());
        settings.mcode_config_dir = Some(custom("mcode").to_string_lossy().into_owned());
        settings.claude_desktop_config_dir = Some(custom("desktop").to_string_lossy().into_owned());
        settings.agy_config_dir = Some(custom("agy").to_string_lossy().into_owned());
        crate::settings::update_settings(settings).unwrap();

        for (app, name, default) in [
            ("copilot", "copilot", ".copilot"),
            ("workbuddy", "workbuddy", ".workbuddy"),
            ("codebuddy", "codebuddy", ".codebuddy"),
            ("kimi", "kimi", ".kimi-code"),
            ("mcode", "mcode", ".minimax"),
        ] {
            assert_eq!(
                get_config_dir_internal(app.into(), None, None).unwrap(),
                custom(name).to_string_lossy(),
                "{app}"
            );
            assert_eq!(
                get_default_config_dir_internal(app.into(), None, None).unwrap(),
                home.path().join(default).to_string_lossy(),
                "{app}"
            );
        }
        assert_eq!(
            get_config_dir_internal("claude-desktop".into(), None, None).unwrap(),
            custom("desktop")
                .join("Claude-3p")
                .join("configLibrary")
                .to_string_lossy()
        );
        if cfg!(any(target_os = "macos", windows, target_os = "linux")) {
            assert_ne!(
                get_default_config_dir_internal("claude-desktop".into(), None, None).unwrap(),
                get_config_dir_internal("claude-desktop".into(), None, None).unwrap()
            );
        }
        // agy 的覆盖是配置根目录：当前目录落在覆盖根下，默认目录仍是 `~/.gemini`。
        assert!(
            std::path::Path::new(&get_config_dir_internal("agy".into(), None, None).unwrap())
                .starts_with(custom("agy"))
        );
        assert_eq!(
            get_default_config_dir_internal("agy".into(), None, None).unwrap(),
            home.path().join(".gemini").to_string_lossy()
        );

        crate::settings::update_settings(previous).unwrap();
    }
}

pub(crate) fn extract_common_config_snippet_internal(
    state: &crate::store::AppState,
    app: AppType,
    settings: Option<serde_json::Value>,
) -> Result<String, ConfigCommandError> {
    if let Some(settings) = settings {
        return crate::services::provider::ProviderService::extract_common_config_snippet_from_settings(
            app,
            &settings,
        )
        .map_err(|e| ConfigCommandError::internal(e.to_string()));
    }

    crate::services::provider::ProviderService::extract_common_config_snippet(state, app)
        .map_err(|e| ConfigCommandError::internal(e.to_string()))
}
