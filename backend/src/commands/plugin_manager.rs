//! 插件管理命令（逻辑见 `services::plugin_manager`）。
//!
//! 每条命令都会起一次 CLI 子进程，放到阻塞线程池里跑，不占 async 运行时。
//! 与上游不同：Web 没有 Tauri 命令，这些函数由 `web_server.rs` 的 `/api/plugins/*` 路由调用，
//! CLI 跑在 CC Switch 服务端所在的机器上。

use std::sync::Arc;

use crate::database::Database;
use crate::services::plugin_manager::{
    self, PluginActionOutcome, PluginApp, PluginEntry, PluginMarketplace,
};

async fn blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("Plugin task failed: {e}"))?
}

pub(crate) async fn list_installed_plugins(app: PluginApp) -> Result<Vec<PluginEntry>, String> {
    blocking(move || plugin_manager::list_installed(app)).await
}

pub(crate) async fn list_plugin_catalog(app: PluginApp) -> Result<Vec<PluginEntry>, String> {
    blocking(move || plugin_manager::list_catalog(app)).await
}

pub(crate) async fn list_plugin_marketplaces(
    app: PluginApp,
) -> Result<Vec<PluginMarketplace>, String> {
    blocking(move || plugin_manager::list_marketplaces(app)).await
}

pub(crate) async fn install_plugin(
    app: PluginApp,
    id: String,
) -> Result<PluginActionOutcome, String> {
    blocking(move || plugin_manager::install_plugin(app, &id)).await
}

pub(crate) async fn uninstall_plugin(
    db: Arc<Database>,
    app: PluginApp,
    id: String,
) -> Result<PluginActionOutcome, String> {
    blocking(move || plugin_manager::uninstall_plugin(&db, app, &id)).await
}

pub(crate) async fn set_plugin_enabled(
    db: Arc<Database>,
    app: PluginApp,
    id: String,
    enabled: bool,
) -> Result<PluginActionOutcome, String> {
    blocking(move || plugin_manager::set_plugin_enabled(&db, app, &id, enabled)).await
}

pub(crate) async fn update_plugin(
    db: Arc<Database>,
    app: PluginApp,
    id: String,
) -> Result<PluginActionOutcome, String> {
    blocking(move || plugin_manager::update_plugin(&db, app, &id)).await
}

pub(crate) async fn add_plugin_marketplace(
    app: PluginApp,
    source: String,
) -> Result<PluginActionOutcome, String> {
    blocking(move || plugin_manager::add_marketplace(app, &source)).await
}

pub(crate) async fn remove_plugin_marketplace(
    app: PluginApp,
    name: String,
) -> Result<PluginActionOutcome, String> {
    blocking(move || plugin_manager::remove_marketplace(app, &name)).await
}

pub(crate) async fn refresh_plugin_marketplaces(
    app: PluginApp,
) -> Result<PluginActionOutcome, String> {
    blocking(move || plugin_manager::refresh_marketplaces(app)).await
}

#[cfg(test)]
mod tests {
    use super::PluginApp;
    use axum::body::Body;
    use axum::extract::Path;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use axum::Router;
    use http_body_util::BodyExt;
    use tower::Service;

    async fn echo(Path(app): Path<PluginApp>) -> String {
        format!("{app:?}")
    }

    async fn get_path(router: &Router, path: &str) -> axum::response::Response {
        // Router 总是就绪，不用先 poll_ready
        router
            .clone()
            .call(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    /// `/api/plugins/:app/*` 的路径段就是前端的应用 id（`grokbuild` 对应 Grok），不认识的返回 400。
    #[tokio::test]
    async fn plugin_routes_take_frontend_app_ids_from_the_path() {
        let router = Router::new().route("/api/plugins/:app/installed", get(echo));
        for (segment, expected) in [
            ("claude", "Claude"),
            ("grokbuild", "Grok"),
            ("openclaw", "Openclaw"),
            ("agy", "Agy"),
        ] {
            let response = get_path(&router, &format!("/api/plugins/{segment}/installed")).await;
            assert_eq!(response.status(), StatusCode::OK, "{segment}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(body, expected.as_bytes(), "{segment}");
        }

        let response = get_path(&router, "/api/plugins/gemini/installed").await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}
