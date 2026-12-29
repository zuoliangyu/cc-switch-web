//! 各应用自己的接口的启用门控。
//!
//! 供应商、MCP、Skills、提示词、模式切换在服务层各自检查；这里管的是直接读写某个应用文件的
//! 接口（Pi 的提示词模板、OpenClaw 工作区、Hermes 记忆、OMO……）。页面在应用停用后就没有入口了，
//! 但旧链接、已经打开的页面、脚本仍会调过来：统一回一句说得清的提示，不读也不写。

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use std::str::FromStr;

use crate::app_config::AppType;
use crate::error::AppError;
use crate::scope::{require_enabled, Feature};

#[derive(Debug, PartialEq)]
enum Needs {
    App(AppType),
    Feature(Feature),
    Both(Feature, AppType),
}

impl Needs {
    fn check(&self) -> Result<(), AppError> {
        match self {
            Needs::App(app) => require_enabled(app),
            Needs::Feature(feature) => feature.require(),
            Needs::Both(feature, app) => feature.require_for(app),
        }
    }
}

/// 这个接口要哪个应用启用着、哪项功能开着；`None`＝不归这里管。
fn needs(method: &Method, path: &str) -> Option<Needs> {
    let writes = !method.is_safe();
    let path = path.strip_prefix("/api/")?;
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let app_of = |id: &str| AppType::from_str(id).ok();
    Some(match segments.as_slice() {
        ["pi", "prompt-files" | "prompt-templates", ..] => {
            Needs::Both(Feature::Prompts, AppType::Pi)
        }
        ["prompts", app, "current-file"] => Needs::Both(Feature::Prompts, app_of(app)?),
        ["plugins", app, ..] => Needs::Both(Feature::Plugins, app_of(app)?),
        ["usage", "codex", "rebuild"] => Needs::Both(Feature::Usage, AppType::Codex),

        ["pi", ..] => Needs::App(AppType::Pi),
        ["omp", ..] => Needs::App(AppType::Omp),
        ["stepcode", ..] => Needs::App(AppType::StepCode),
        ["openclaw", ..] | ["workspace", ..] => Needs::App(AppType::OpenClaw),
        ["hermes", ..] => Needs::App(AppType::Hermes),
        ["omo" | "omo-slim", ..] | ["opencode", "default-model" | "models"] => {
            Needs::App(AppType::OpenCode)
        }
        ["qoder", "default-model"] => Needs::App(AppType::Qoder),
        ["copilot", "vscode", "sync"] => Needs::App(AppType::Copilot),

        // 换登录会改应用自己的凭据文件；授权中心里看账号、查额度不受影响
        ["auth", "codebuddy", "switch-provider"] => Needs::App(AppType::Codebuddy),
        ["auth", "workbuddy", "prepare-new-login"] => Needs::App(AppType::WorkBuddy),
        ["auth", "kimi", "start" | "remove"] => Needs::App(AppType::Kimi),
        ["qoder", "auth", "accounts", _, "use"] => Needs::App(AppType::Qoder),
        ["dsh", "account", ..] if writes => Needs::App(AppType::Dsh),

        ["providers", app, "live-settings"] => Needs::App(app_of(app)?),
        ["providers", app, ..] if writes => Needs::App(app_of(app)?),

        ["settings", "common-config", app, ..] if writes => Needs::App(app_of(app)?),
        ["settings", "claude-plugin" | "claude-onboarding-skip"] => Needs::App(AppType::Claude),
        ["settings", "codex-session-compression" | "codex-unify-history-restore"] if writes => {
            Needs::App(AppType::Codex)
        }
        ["proxy", "codex", "adopt-catalog" | "daemon", ..] => Needs::App(AppType::Codex),

        ["mcp", "servers" | "resync", ..] if writes => Needs::Feature(Feature::Mcp),
        ["skills", "install" | "install-archives" | "import" | "resync" | "apps", ..] if writes => {
            Needs::Feature(Feature::Skills)
        }
        _ => return None,
    })
}

pub(crate) async fn reject_disabled(request: Request, next: Next) -> Response {
    let rejected =
        needs(request.method(), request.uri().path()).and_then(|needs| needs.check().err());
    match rejected {
        Some(error) => (
            StatusCode::CONFLICT,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
        None => next.run(request).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_specific_routes_need_their_app() {
        for (method, path, expected) in [
            (
                Method::GET,
                "/api/pi/prompt-templates/a",
                Some(Needs::Both(Feature::Prompts, AppType::Pi)),
            ),
            (Method::GET, "/api/pi/state", Some(Needs::App(AppType::Pi))),
            (
                Method::PUT,
                "/api/workspace/files/SOUL.md",
                Some(Needs::App(AppType::OpenClaw)),
            ),
            (
                Method::POST,
                "/api/omo/disable",
                Some(Needs::App(AppType::OpenCode)),
            ),
            (
                Method::POST,
                "/api/providers/zcode/import-live",
                Some(Needs::App(AppType::ZCode)),
            ),
            (
                Method::POST,
                "/api/usage/codex/rebuild",
                Some(Needs::Both(Feature::Usage, AppType::Codex)),
            ),
            // 列表照常返回库里已有的
            (Method::GET, "/api/providers/zcode", None),
            // 不是某个应用的接口
            (Method::POST, "/api/providers/endpoints/test", None),
            (Method::GET, "/api/dsh/account", None),
            (Method::GET, "/api/opencode/desktop-status", None),
            (Method::GET, "/api/settings/common-config/codex", None),
            (Method::GET, "/api/mcp/servers", None),
        ] {
            assert_eq!(needs(&method, path), expected, "{method} {path}");
        }
    }

    #[test]
    fn a_disabled_app_gets_a_readable_refusal() {
        let _scope = crate::scope::enable_only_for_test(&[AppType::Claude]);
        let error = needs(&Method::GET, "/api/hermes/health")
            .unwrap()
            .check()
            .unwrap_err()
            .to_string();
        assert!(error.contains("Hermes"), "{error}");
        assert!(needs(&Method::POST, "/api/settings/claude-plugin")
            .unwrap()
            .check()
            .is_ok());
    }
}
