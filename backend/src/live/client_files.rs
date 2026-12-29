//! 保存、删除供应商后要不要提示「重启客户端」：看客户端启动时读到的东西变了没有。
//!
//! 与上游不同：上游只要编辑的是在用的卡就算改了，改名、改备注、换图标也会提示重启。这里
//! 直接比对写入前后的文件内容。

use std::path::PathBuf;

use crate::app_config::AppType;
use crate::database::Database;
use crate::live::engine;
use crate::mode::current;

/// 增、改、删供应商接口的返回。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderSaveResult {
    /// 改到了要重启客户端才生效的配置
    pub(crate) client_config_changed: bool,
}

/// 执行 `save`，报告它有没有改到客户端配置。不用重启就能生效的应用恒为 `false`。
pub(crate) fn track<T, E>(
    db: &Database,
    app: &str,
    save: impl FnOnce() -> Result<T, E>,
) -> Result<ProviderSaveResult, E> {
    let app = app
        .parse::<AppType>()
        .ok()
        .filter(|app| app.spec().restart_to_apply);
    let before = app.as_ref().map(|app| snapshot(db, app));
    save()?;
    let after = app.as_ref().map(|app| snapshot(db, app));
    Ok(ProviderSaveResult {
        client_config_changed: before != after,
    })
}

#[derive(PartialEq)]
struct Snapshot {
    /// 各配置文件的内容哈希；读不出来的记原因，仍能比较
    files: Vec<Result<Option<String>, String>>,
    /// 不写在文件里、客户端启动时才取一次的内容
    served: Option<String>,
}

fn snapshot(db: &Database, app: &AppType) -> Snapshot {
    Snapshot {
        files: client_files(app)
            .iter()
            .map(|path| {
                engine::read_current(path)
                    .map(|bytes| engine::digest(bytes.as_deref()))
                    .map_err(|error| error.to_string())
            })
            .collect(),
        served: (*app == AppType::Agy)
            .then(|| agy_startup_state(db))
            .flatten(),
    }
}

fn client_files(app: &AppType) -> Vec<PathBuf> {
    match app {
        AppType::ClaudeDesktop => crate::claude_desktop_config::client_config_files(),
        AppType::Codex => vec![
            crate::codex_config::get_codex_config_path(),
            crate::codex_config::get_codex_model_catalog_path(),
            crate::codex_config::get_codex_auth_path(),
        ],
        AppType::Gemini => vec![
            crate::gemini_config::get_gemini_env_path(),
            crate::gemini_config::get_gemini_settings_path(),
        ],
        AppType::GrokBuild => vec![
            crate::grok_config::get_grok_config_path(),
            crate::grok_auth::auth_path(),
        ],
        AppType::Agy => vec![crate::agy_config::gateway_config_path()],
        _ => Vec::new(),
    }
}

/// Antigravity 有两样不在 `config.json` 里：直连时官方卡绑的账号（登录在系统钥匙串里），
/// 路由模式下 genai 那家的模型表（桌面版启动时向代理要一次）。那家没限定模型时列表由它的
/// 网关决定，改了网关也算变。
fn agy_startup_state(db: &Database) -> Option<String> {
    let app = AppType::Agy;
    let provider = current::provider_in_use(db, &app).ok().flatten()?;
    if !current::is_proxy(&app) {
        return crate::services::provider::agy_direct::bound_account_id(&provider);
    }
    let settings = &provider.settings_config;
    let models = crate::live::project::agy::genai_model_list(settings)
        .or_else(|| settings.get("gateway").cloned())
        .unwrap_or_default();
    let members = crate::mode::stack::agy_published_now(db).unwrap_or_default();
    // 里面可能有密钥，只留哈希
    engine::digest(Some(
        serde_json::json!([models, members]).to_string().as_bytes(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use crate::mode::controller::tests::Fixture;
    use crate::provider::Provider;
    use crate::services::provider::ProviderService;
    use crate::store::AppState;
    use serde_json::json;

    fn changed(
        state: &AppState,
        app: &AppType,
        save: impl FnOnce() -> Result<bool, AppError>,
    ) -> bool {
        track(&state.db, app.as_str(), save)
            .unwrap()
            .client_config_changed
    }

    fn add(state: &AppState, app: &AppType, card: &Provider) -> bool {
        changed(state, app, || {
            ProviderService::add(state, app.clone(), card.clone(), true)
        })
    }

    fn update(state: &AppState, app: &AppType, card: &Provider) -> bool {
        changed(state, app, || {
            ProviderService::update(state, app.clone(), None, card.clone())
        })
    }

    fn codex_card(id: &str, key: &str) -> Provider {
        Provider::with_id(
            id.into(),
            id.into(),
            json!({
                "auth": { "OPENAI_API_KEY": key },
                "config": "model_provider = \"custom\"\nmodel = \"gpt-5\"\n\n[model_providers.custom]\nname = \"custom\"\nbase_url = \"https://api.example.com/v1\"\nwire_api = \"responses\"\nrequires_openai_auth = true\n"
            }),
            None,
        )
    }

    fn desktop_card(id: &str, key: &str) -> Provider {
        Provider::with_id(
            id.into(),
            id.into(),
            json!({
                "env": {
                    "ANTHROPIC_AUTH_TOKEN": key,
                    "ANTHROPIC_BASE_URL": "https://api.example.com"
                }
            }),
            None,
        )
    }

    /// 第一张卡会成为当前卡并写客户端；之后只有改到在用那张的内容才算变。
    fn only_edits_that_reach_the_client_count(app: AppType, card: fn(&str, &str) -> Provider) {
        let fixture = Fixture::new();
        // Claude Desktop 的目录在 Windows、Linux 上取自这两个变量，不跟着测试 home 走：
        // 不改掉就会写进这台电脑上真实的配置
        let dir = tempfile::tempdir().unwrap();
        let _env = crate::test_support::EnvVars::new()
            .set("LOCALAPPDATA", dir.path().join("local"))
            .set("XDG_CONFIG_HOME", dir.path().join("config"));
        let test_home = crate::config::get_home_dir();
        for path in client_files(&app) {
            assert!(
                path.starts_with(dir.path()) || path.starts_with(&test_home),
                "test would write {}",
                path.display()
            );
        }
        let state = &fixture.state;
        let first = card("first", "sk-1");
        assert!(add(state, &app, &first));
        assert!(!add(state, &app, &card("second", "sk-2")));

        // 改名、改备注、换图标
        let mut renamed = first.clone();
        renamed.name = "Renamed".into();
        renamed.notes = Some("note".into());
        renamed.icon = Some("openai".into());
        renamed.icon_color = Some("#fff".into());
        assert!(!update(state, &app, &renamed));
        // 没在用的卡
        assert!(!update(state, &app, &card("second", "sk-3")));

        assert!(update(state, &app, &card("first", "sk-4")));
        // 删掉没在用的卡不碰客户端
        assert!(!changed(state, &app, || {
            ProviderService::delete(state, app.clone(), "second").map(|_| true)
        }));
    }

    #[test]
    #[serial_test::serial]
    fn codex_reports_only_edits_that_reach_the_client() {
        only_edits_that_reach_the_client_count(AppType::Codex, codex_card);
    }

    #[test]
    #[serial_test::serial]
    fn claude_desktop_reports_only_edits_that_reach_the_client() {
        only_edits_that_reach_the_client_count(AppType::ClaudeDesktop, desktop_card);
    }

    #[test]
    #[serial_test::serial]
    fn apps_that_reload_their_config_never_report_a_change() {
        let fixture = Fixture::new();
        let state = &fixture.state;
        let app = AppType::OpenCode;
        let mut card = Provider::with_id(
            "oc-live".into(),
            "OpenCode Live".into(),
            json!({
                "npm": "@ai-sdk/openai",
                "options": { "baseURL": "https://example.invalid/v1", "apiKey": "sk-1" },
                "models": { "m1": { "name": "m1" } }
            }),
            None,
        );
        assert!(!add(state, &app, &card));
        card.settings_config["options"]["apiKey"] = json!("sk-2");
        assert!(!update(state, &app, &card));
        assert!(!changed(state, &app, || {
            ProviderService::delete(state, app.clone(), "oc-live").map(|_| true)
        }));
    }

    #[test]
    #[serial_test::serial]
    fn a_failed_save_returns_the_error() {
        let fixture = Fixture::new();
        let result = track(&fixture.state.db, "codex", || Err::<(), _>("save failed"));
        assert_eq!(result, Err("save failed"));
    }
}
