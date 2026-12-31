mod agy_config;
#[cfg(all(test, unix))]
mod agy_smoke_tests;
mod app_config;
mod app_store;
mod auto_launch;
mod claude_desktop_config;
mod claude_mcp;
mod claude_plugin;
mod codebuddy_config;
mod codex_config;
// 写回与同名路径接口随 8641cd1d 的会话管理、历史迁移部分接入（批次 5a）
mod codex_history_migration;
#[allow(dead_code)]
mod codex_rollout_file;
mod codex_state_db;
mod commands;
mod config;
mod copilot_config;
mod copilot_vscode;
mod database;
mod desktop_app;
mod dsh_config;
mod error;
mod events;
#[cfg(test)]
mod frontend_parity_tests;
mod gemini_config;
mod gemini_mcp;
mod grok_auth;
pub mod grok_desktop;
pub mod grok_desktop_byok;
mod grok_desktop_usage;
mod web_grok;
pub use database::restore_damaged_database;
mod grok_config;
mod hermes_config;
mod initial_setup;
mod jsonc_document;
mod kimi_config;
mod kimi_session;
mod live;
mod mcode_config;
mod mcp;
mod mode;
mod model_capabilities;
mod omp_config;
mod openclaw_config;
mod opencode_config;
mod pi_config;
mod prompt;
mod prompt_files;
mod provider;
mod provider_kind;
mod proxy;
mod qoder_accounts;
mod qoder_config;
mod qoder_models;
mod scope;
mod services;
mod session_manager;
mod settings;
mod stepcode_config;
mod store;
mod sync_utils;
#[cfg(test)]
mod test_support;
mod usage_script;
mod web_auth;
mod web_desktop_app;
mod web_origin;
mod web_scope;
mod web_server;
mod workbuddy_config;
mod zcode_config;

pub(crate) use commands::*;
pub use web_server::{
    local_browser_url, request_shutdown, run_web_server, run_web_server_with_options,
    WebServerOptions,
};

/// 系统托盘（只在 Windows / macOS 编译）。
#[cfg(any(windows, target_os = "macos"))]
pub mod tray;

/// 数据目录（`settings.json`、数据库等所在位置）；托盘模式下 Windows 的日志文件也放这里。
pub fn app_data_dir() -> std::path::PathBuf {
    config::get_app_config_dir()
}

/// Exact-value redaction for user-visible error text. A short known credential
/// must still be hidden, so every non-empty known value is replaced.
pub(crate) fn redact_known_secrets_strict(text: &str, known_secrets: &[String]) -> String {
    let mut output = text.to_string();
    for secret in known_secrets {
        if !secret.is_empty() {
            output = output.replace(secret.as_str(), "[REDACTED]");
        }
    }
    output
}

/// 只保留 `scheme://host:port`，丢掉 path/query/userinfo。用于我们手里没有任何
/// 已知密钥可脱敏 path 的场景——凭据可能整个内嵌在 base_url 的 path 里，此时
/// 记录 path 无法保证不泄漏，只能退回到 origin。
pub(crate) fn redact_url_origin_for_log(url_str: &str) -> String {
    let scheme_relative = url_str.starts_with("//");
    let parsed = if scheme_relative {
        url::Url::parse(&format!("https:{url_str}"))
    } else {
        url::Url::parse(url_str)
    };

    match parsed {
        Ok(url) if url.has_host() => {
            let authority = &url[url::Position::BeforeHost..url::Position::AfterPort];
            if scheme_relative {
                format!("//{authority}")
            } else {
                format!("{}://{authority}", url.scheme())
            }
        }
        _ => "[invalid target]".to_string(),
    }
}

/// 给日志用的错误文本：去掉 TOML 解析诊断里引用的源码行（`1 | key = "..."` 和它上下的
/// `|`、`^` 标注行）。那一行是用户配置原文，出错的可能正是密钥那一行；行列号和原因留着。
pub(crate) fn error_for_log(error: &str) -> String {
    error
        .lines()
        .filter(|line| {
            !line
                .trim_start()
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start()
                .starts_with('|')
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::error_for_log;

    #[test]
    fn log_error_drops_toml_source_lines_but_keeps_position() {
        let secret = "sk-review-only-secret";
        let toml_edit_error = format!("experimental_bearer_token = \"{secret}\" !\n")
            .parse::<toml_edit::DocumentMut>()
            .unwrap_err()
            .to_string();
        let toml_error = toml::from_str::<toml::Table>(&format!("token = \"{secret}\" !\n"))
            .unwrap_err()
            .to_string();
        for error in [toml_edit_error, toml_error] {
            assert!(error.contains(secret), "前提：诊断里带源码行");
            let logged = error_for_log(&format!("无法解析：{error} (cannot parse: {error})"));
            assert!(!logged.contains(secret), "{logged}");
            assert!(logged.contains("line 1"), "{logged}");
        }
        // 普通错误原样保留。
        assert_eq!(error_for_log("供应商 a 不存在"), "供应商 a 不存在");
    }
}
