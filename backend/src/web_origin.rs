//! 网页来源检查：没设访问密钥时，不让用户打开的其他网页调用 Web API。
//!
//! 接口能读配置、装卸软件，而浏览器允许任何网页向本机端口发请求。两类网页要挡：
//! - 跨站网页：浏览器会带上 `Origin` 或 `Sec-Fetch-Site`，网页自己改不了这两个头。
//! - 把自己的域名解析到本机的网页（DNS rebinding）：浏览器认为它是同源，但 `Host` 只能是
//!   它自己的域名，所以只认公网 DNS 指不过来的主机名和允许名单里的域名。
//!
//! 命令行工具不带这些头，不受影响。设了访问密钥时不检查：密钥放在 `Authorization` 头里，
//! 别的网页拿不到。跨源读取（CORS）始终只对允许名单开放。

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::json;
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, Any, CorsLayer};

use crate::proxy::browser_guard::{host_name, is_local_host};

const ALLOWED_ORIGINS_ENV: &str = "CC_SWITCH_WEB_ALLOWED_ORIGINS";

/// 前端 `AccessKeyGate` 按这段文字认出「地址不在允许范围内」，改动时两边一起改。
const REJECTED: &str = "request origin not allowed";

#[derive(Debug, Default)]
pub(crate) struct WebOriginGuard {
    /// 浏览器 `Origin` 头的写法：`https://cc.example.com`、`http://nas.example:8890`
    origins: Vec<String>,
    /// 上面各项的主机名（小写，不含端口）
    hosts: Vec<String>,
    has_access_key: bool,
}

impl WebOriginGuard {
    pub(crate) fn from_env(has_access_key: bool) -> Result<Self, String> {
        let value = std::env::var(ALLOWED_ORIGINS_ENV).unwrap_or_default();
        Self::new(&value, has_access_key)
    }

    fn new(allowed: &str, has_access_key: bool) -> Result<Self, String> {
        let mut guard = Self {
            has_access_key,
            ..Self::default()
        };
        for entry in allowed.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let (origin, host) = parse_origin(entry).ok_or_else(|| {
                format!(
                    "{ALLOWED_ORIGINS_ENV} contains an invalid entry: {entry} \
                     (expected origins such as https://cc.example.com, separated by commas)"
                )
            })?;
            guard.origins.push(origin);
            guard.hosts.push(host);
        }
        Ok(guard)
    }

    fn check(&self, headers: &HeaderMap, uri_authority: Option<&str>) -> Result<(), &'static str> {
        if self.has_access_key {
            return Ok(());
        }
        let origin = headers.get(header::ORIGIN).map(HeaderValue::as_bytes);
        if origin.is_some_and(|origin| self.origins.iter().any(|o| o.as_bytes() == origin)) {
            return Ok(());
        }

        // HTTP/2 没有 Host 头，主机名在请求地址里
        let authority = match headers.get(header::HOST) {
            Some(host) => Some(host.to_str().map_err(|_| "unexpected Host header")?.trim()),
            None => uri_authority,
        };
        if let Some(authority) = authority {
            if !host_name(authority).is_some_and(|host| self.is_trusted_host(&host)) {
                return Err("unexpected Host header");
            }
        }

        let site = headers
            .get("sec-fetch-site")
            .and_then(|site| site.to_str().ok());
        // 反向代理可能把 Host 改成内部地址，与 Origin 对不上；浏览器说同源就是同源
        if site == Some("same-origin") {
            return Ok(());
        }
        let from_this_page = match origin {
            Some(origin) => authority.is_some_and(|authority| is_same_authority(origin, authority)),
            // 图片、链接等 GET 不带 Origin
            None => !matches!(site, Some("cross-site" | "same-site")),
        };
        if from_this_page {
            Ok(())
        } else {
            Err("requests from other web pages are not accepted")
        }
    }

    /// 别的网站没法把这些主机名解析到本机：IP、`localhost`、局域网专用后缀、不带点的机器名。
    fn is_trusted_host(&self, host: &str) -> bool {
        is_local_host(host, None)
            || !host.contains('.')
            || [".lan", ".home.arpa"].iter().any(|s| host.ends_with(s))
            || self.hosts.iter().any(|allowed| allowed == host)
    }

    fn cors(&self) -> CorsLayer {
        let origins = self
            .origins
            .iter()
            .filter_map(|origin| HeaderValue::from_str(origin).ok());
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods(AllowMethods::mirror_request())
            .allow_headers(AllowHeaders::mirror_request())
            .expose_headers(Any)
    }
}

/// 给 `router` 已有的接口加上来源检查与 CORS。CORS 在外层，先答复允许名单的预检请求。
pub(crate) fn protect<S>(router: Router<S>, guard: WebOriginGuard) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let cors = guard.cors();
    router
        .layer(middleware::from_fn_with_state(
            Arc::new(guard),
            reject_other_pages,
        ))
        .layer(cors)
}

async fn reject_other_pages(
    State(guard): State<Arc<WebOriginGuard>>,
    request: Request,
    next: Next,
) -> Response {
    let uri_authority = request.uri().authority().map(|a| a.as_str());
    match guard.check(request.headers(), uri_authority) {
        Ok(()) => next.run(request).await,
        Err(reason) => {
            log::warn!(
                "[web-api] rejected {} {}: {reason}",
                request.method(),
                request.uri().path()
            );
            (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": format!(
                        "{REJECTED}: {reason}. Set {ALLOWED_ORIGINS_ENV} or CC_SWITCH_WEB_ACCESS_KEY to allow this address."
                    )
                })),
            )
                .into_response()
        }
    }
}

/// 解析允许名单的一项，返回浏览器写法的来源与主机名；带路径、通配符或不是 http(s) 时返回 `None`。
fn parse_origin(entry: &str) -> Option<(String, String)> {
    let url = url::Url::parse(entry).ok()?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    let host = host_name(url.host_str()?)?;
    (plain && !host.contains('*')).then(|| (url.origin().ascii_serialization(), host))
}

fn is_same_authority(origin: &[u8], authority: &str) -> bool {
    std::str::from_utf8(origin)
        .ok()
        .and_then(|origin| origin.split_once("://"))
        .is_some_and(|(_, own)| own.eq_ignore_ascii_case(authority))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;

    fn check(guard: &WebOriginGuard, pairs: &[(&'static str, &str)]) -> bool {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(*name, value.parse().unwrap());
        }
        guard.check(&headers, None).is_ok()
    }

    fn open() -> WebOriginGuard {
        WebOriginGuard::new("", false).unwrap()
    }

    #[test]
    fn own_page_and_command_line_clients_pass() {
        for host in [
            "127.0.0.1:8890",
            "localhost:8890",
            "[::1]:8890",
            "192.168.1.5:8890",
            "nas:8890",
            "nas.lan:8890",
            "my-mac.local:8890",
        ] {
            let origin = format!("http://{host}");
            assert!(check(&open(), &[("host", host)]), "{host}");
            assert!(
                check(&open(), &[("host", host), ("origin", &origin)]),
                "{host}"
            );
            // 在地址栏里直接打开
            assert!(
                check(&open(), &[("host", host), ("sec-fetch-site", "none")]),
                "{host}"
            );
        }
        assert!(check(&open(), &[]));
    }

    #[test]
    fn other_pages_are_rejected() {
        let host = ("host", "127.0.0.1:8890");
        for origin in [
            "https://evil.example",
            "null",
            "http://127.0.0.1:3000",
            "http://localhost:8890",
        ] {
            assert!(!check(&open(), &[host, ("origin", origin)]), "{origin}");
        }
        // 图片、链接等 GET 不带 Origin
        for site in ["cross-site", "same-site"] {
            assert!(!check(&open(), &[host, ("sec-fetch-site", site)]), "{site}");
        }
    }

    #[test]
    fn pages_that_point_their_domain_at_this_machine_are_rejected() {
        for host in [
            "evil.example:8890",
            "localhost.evil.example",
            "evil.lan.example",
        ] {
            let origin = format!("http://{host}");
            assert!(!check(&open(), &[("host", host)]), "{host}");
            assert!(
                !check(
                    &open(),
                    &[
                        ("host", host),
                        ("origin", &origin),
                        ("sec-fetch-site", "same-origin")
                    ]
                ),
                "{host}"
            );
        }
    }

    #[test]
    fn reverse_proxy_works_with_the_allow_list_or_a_rewritten_host() {
        let guard = WebOriginGuard::new(" https://CC.example.com/ , http://ui.example:3000", false)
            .unwrap();
        // 反向代理原样转发 Host：GET 不带 Origin
        assert!(check(&guard, &[("host", "cc.example.com")]));
        assert!(check(
            &guard,
            &[
                ("host", "cc.example.com"),
                ("origin", "https://cc.example.com")
            ]
        ));
        assert!(check(
            &guard,
            &[
                ("host", "127.0.0.1:8890"),
                ("origin", "http://ui.example:3000"),
                ("sec-fetch-site", "cross-site")
            ]
        ));
        assert!(!check(
            &guard,
            &[
                ("host", "cc.example.com"),
                ("origin", "https://evil.example")
            ]
        ));
        // 反向代理把 Host 改成内部地址：不用允许名单，浏览器标明同源即可
        assert!(check(
            &open(),
            &[
                ("host", "127.0.0.1:8890"),
                ("origin", "https://cc.example.com"),
                ("sec-fetch-site", "same-origin")
            ]
        ));
    }

    #[test]
    fn access_key_replaces_the_check() {
        let guard = WebOriginGuard::new("", true).unwrap();
        assert!(check(
            &guard,
            &[
                ("host", "cc.example.com"),
                ("origin", "https://cc.example.com")
            ]
        ));
    }

    #[test]
    fn invalid_allow_list_entries_are_reported() {
        for entry in [
            "*",
            "cc.example.com",
            "https://*.example.com",
            "https://cc.example.com/app",
            "ftp://cc.example.com",
        ] {
            let error = WebOriginGuard::new(entry, false).unwrap_err();
            assert!(error.contains(entry), "{error}");
        }
        assert!(WebOriginGuard::new(" , ", false)
            .unwrap()
            .origins
            .is_empty());
    }

    /// 真的起一个服务：拒绝时处理函数不能执行，允许名单里的网页能过预检并读到结果。
    #[tokio::test]
    async fn middleware_blocks_other_pages_and_answers_allowed_preflights() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let handler = move || {
            counted.fetch_add(1, Ordering::SeqCst);
            async { "ok" }
        };
        let guard = WebOriginGuard::new("http://127.0.0.1:3000", false).unwrap();
        let app: Router = protect(
            Router::new().route("/api/x", get(handler.clone()).post(handler)),
            guard,
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api/x", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        let evil = client
            .post(&url)
            .header("origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(evil.status().as_u16(), 403);
        assert!(!evil.headers().contains_key("access-control-allow-origin"));
        assert!(evil.text().await.unwrap().contains(REJECTED));
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        for (origin, allowed) in [
            ("https://evil.example", false),
            ("http://127.0.0.1:3000", true),
        ] {
            let preflight = client
                .request(reqwest::Method::OPTIONS, &url)
                .header("origin", origin)
                .header("access-control-request-method", "PUT")
                .header("access-control-request-headers", "authorization")
                .send()
                .await
                .unwrap();
            let headers = preflight.headers();
            assert_eq!(
                headers
                    .get("access-control-allow-origin")
                    .map(|v| v.to_str().unwrap()),
                allowed.then_some(origin)
            );
        }

        let dev_page = client
            .post(&url)
            .header("origin", "http://127.0.0.1:3000")
            .send()
            .await
            .unwrap();
        assert_eq!(dev_page.status().as_u16(), 200);
        assert_eq!(
            dev_page.headers()["access-control-allow-origin"],
            "http://127.0.0.1:3000"
        );
        assert_eq!(client.get(&url).send().await.unwrap().status(), 200);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        server.abort();
    }
}
