use super::*;

const TEST_ACCESS_KEY: &str = "tools-test-access-key";

/// 夹具要留到用例结束：它把主目录指向临时目录，提前释放会读到真实设置。
struct ToolsServer {
    _fixture: crate::mode::controller::tests::Fixture,
    url: String,
    server: tokio::task::JoinHandle<()>,
    client: reqwest::Client,
}

impl ToolsServer {
    async fn spawn() -> Self {
        let fixture = crate::mode::controller::tests::Fixture::new();
        let state = Arc::new(fixture.state.clone());
        let web = WebApiState {
            app_state: state.clone(),
            copilot_auth_state: state.copilot_auth_state.clone(),
            codex_oauth_state: state.codex_oauth_state.clone(),
            xai_oauth_state: state.xai_oauth_state.clone(),
            access_key: WebAccessKey::new(Some(TEST_ACCESS_KEY)).unwrap(),
        };
        let app = Router::new()
            .route("/api/tools/action", post(run_tool_lifecycle_action))
            .route(
                "/api/tools/installation-reports",
                post(get_tool_installation_reports),
            )
            .route(
                "/api/tools/installation-updates",
                post(get_tool_installation_updates),
            )
            .route(
                "/api/tools/install-managers",
                post(get_install_manager_availability),
            )
            .route("/api/tools/host-platform", get(get_tool_host_platform))
            .route(
                "/api/tools/preferred-installation",
                get(get_preferred_tool_installation).put(set_preferred_tool_installation),
            )
            .layer(middleware::from_fn_with_state(
                web.clone(),
                require_access_key,
            ))
            .with_state(web);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self {
            _fixture: fixture,
            url,
            server,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.client.request(method, format!("{}{path}", self.url))
    }
}

impl Drop for ToolsServer {
    fn drop(&mut self) {
        self.server.abort();
    }
}

#[tokio::test]
#[serial_test::serial]
async fn tool_endpoints_require_the_access_key() {
    let server = ToolsServer::spawn().await;
    // 请求体都是空对象：没有密钥时应当在解析之前就拦下
    for (method, path) in [
        (reqwest::Method::POST, "/api/tools/action"),
        (reqwest::Method::POST, "/api/tools/installation-reports"),
        (reqwest::Method::POST, "/api/tools/installation-updates"),
        (reqwest::Method::POST, "/api/tools/install-managers"),
        (reqwest::Method::GET, "/api/tools/host-platform"),
        (
            reqwest::Method::GET,
            "/api/tools/preferred-installation?tool=codex",
        ),
        (reqwest::Method::PUT, "/api/tools/preferred-installation"),
    ] {
        for key in [None, Some("wrong-key")] {
            let mut request = server.request(method.clone(), path).json(&json!({}));
            if let Some(key) = key {
                request = request.bearer_auth(key);
            }
            let response = request.send().await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::UNAUTHORIZED,
                "{method} {path}"
            );
        }
    }
}

#[tokio::test]
#[serial_test::serial]
async fn host_platform_reports_the_server_machine() {
    let server = ToolsServer::spawn().await;
    let response = server
        .request(reqwest::Method::GET, "/api/tools/host-platform")
        .bearer_auth(TEST_ACCESS_KEY)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.unwrap();
    assert_eq!(
        body,
        json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH })
    );
}

#[tokio::test]
#[serial_test::serial]
async fn tool_endpoints_reject_paths_and_methods_the_server_does_not_know() {
    let server = ToolsServer::spawn().await;
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("codex.exe");
    std::fs::write(&path, b"not a real cli").unwrap();

    let response = server
        .request(reqwest::Method::PUT, "/api/tools/preferred-installation")
        .bearer_auth(TEST_ACCESS_KEY)
        .json(&json!({ "tool": "codex", "path": path, "enabled": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // 渠道只能是内置目录里的名字，不能借它塞命令
    let response = server
        .request(reqwest::Method::POST, "/api/tools/action")
        .bearer_auth(TEST_ACCESS_KEY)
        .json(&json!({
            "tools": ["codex"],
            "action": "install",
            "installMethod": "npm install -g something-else"
        }))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_client_error());
}
