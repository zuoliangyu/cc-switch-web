//! 重启桌面版的两个接口，只给在运行服务端的这台电脑上打开的网页用。
//!
//! 桌面版开在服务端那台机器上：从别的设备点「重启」，关掉的是别人眼前的窗口。远程访问和
//! 容器里前端不显示按钮（状态接口答「不支持」），这里也拒绝执行。

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::proxy::browser_guard::host_name;
use crate::services::desktop_app::{DesktopApps, DesktopRestartStatus};

/// 反向代理会加的头，出现任何一个都说明请求经过了转发。
const FORWARDING_HEADERS: [&str; 6] = [
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-real-ip",
    "via",
];

/// 请求是不是从运行服务端的这台电脑上发来的。以下都满足才算，拿不准的一律不算：
///
/// 1. TCP 对端是回环地址；取不到对端地址不算。
/// 2. 访问地址是 `localhost` 或回环 IP。局域网 IP、机器名、域名都不算。
/// 3. 没有转发头。
/// 4. 服务端不在容器里：容器里的回环地址不是用户的电脑，也看不到用户的桌面。
/// 5. 带了 `Origin` / `Referer` 时，网页地址也得是本机的。nginx 默认的 `proxy_pass` 和 Vite
///    开发代理会把 `Host` 改成 `127.0.0.1` 又不加转发头，前几条都看不出来。
///
/// 分辨不出 SSH 端口转发：请求从本机的 sshd 发来，浏览器里写的也是 `localhost`。
fn is_local_request(
    peer: Option<SocketAddr>,
    headers: &HeaderMap,
    uri_authority: Option<&str>,
    in_container: bool,
) -> bool {
    if in_container || !peer.is_some_and(|peer| is_loopback(peer.ip())) {
        return false;
    }
    if FORWARDING_HEADERS
        .iter()
        .any(|name| headers.contains_key(*name))
    {
        return false;
    }

    // HTTP/2 没有 Host 头，主机名在请求地址里；两处都有时都要是本机
    let mut hosts = headers
        .get_all(header::HOST)
        .iter()
        .map(|host| host.to_str().ok())
        .chain(uri_authority.map(Some))
        .peekable();
    if hosts.peek().is_none() || !hosts.all(|host| host.is_some_and(is_local_authority)) {
        return false;
    }

    [header::ORIGIN, header::REFERER].iter().all(|name| {
        headers.get_all(name).iter().all(|page| {
            page.to_str()
                .ok()
                .and_then(|page| url::Url::parse(page).ok())
                .is_some_and(|page| page.host_str().is_some_and(is_local_authority))
        })
    })
}

fn is_loopback(ip: IpAddr) -> bool {
    // `::ffff:127.0.0.1` 也是回环，但 IPv6 的 is_loopback 不认它
    ip.to_canonical().is_loopback()
}

fn is_local_authority(authority: &str) -> bool {
    host_name(authority)
        .is_some_and(|host| host == "localhost" || host.parse::<IpAddr>().is_ok_and(is_loopback))
}

pub(crate) fn is_local(parts: &Parts) -> bool {
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(peer)| *peer);
    is_local_request(
        peer,
        &parts.headers,
        parts.uri.authority().map(|authority| authority.as_str()),
        crate::live::project::codex::running_in_container(),
    )
}

/// 要合并进受访问密钥和来源检查保护的路由。服务要用
/// `into_make_service_with_connect_info::<SocketAddr>()` 启动，否则一律按不是本机处理。
pub(crate) fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/desktop-app/:app/status", get(status))
        .route("/api/desktop-app/:app/restart", post(restart))
        .with_state(DesktopApps::default())
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StatusQuery {
    force_refresh: bool,
}

async fn status(
    State(apps): State<DesktopApps>,
    Path(app): Path<String>,
    Query(query): Query<StatusQuery>,
    parts: Parts,
) -> Response {
    if !is_local(&parts) {
        return Json(DesktopRestartStatus::default()).into_response();
    }
    blocking(move || apps.status(&app, query.force_refresh)).await
}

async fn restart(
    State(apps): State<DesktopApps>,
    Path(app): Path<String>,
    parts: Parts,
) -> Response {
    if !is_local(&parts) {
        return error(
            StatusCode::FORBIDDEN,
            "desktop apps can only be restarted from the computer running CC Switch, \
             opened as localhost or 127.0.0.1 without a proxy or container",
        );
    }
    // 放在阻塞线程上跑：浏览器中途断开只会丢掉等待，已经开始的重启照样做完，不会停在
    // 「关了没再打开」
    blocking(move || apps.restart(&app)).await
}

async fn blocking<T: serde::Serialize + Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(message)) => error(StatusCode::INTERNAL_SERVER_ERROR, &message),
        Err(join) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("desktop app task failed: {join}"),
        ),
    }
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: &str = "127.0.0.1:50000";

    fn check(peer: Option<&str>, pairs: &[(&'static str, &str)]) -> bool {
        is_local_request(
            peer.map(|peer| peer.parse().unwrap()),
            &headers(pairs),
            None,
            false,
        )
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn pages_opened_on_this_computer_are_local() {
        for host in [
            "localhost:8890",
            "LOCALHOST",
            "127.0.0.1:8890",
            "127.0.0.2",
            "[::1]:8890",
            "[::ffff:127.0.0.1]:8890",
        ] {
            assert!(check(Some(LOOPBACK), &[("host", host)]), "{host}");
        }
        for peer in ["[::1]:50000", "[::ffff:127.0.0.1]:50000"] {
            assert!(check(Some(peer), &[("host", "localhost")]), "{peer}");
        }
        // Vite 开发服务器开在本机：端口不同，仍是这台电脑
        assert!(check(
            Some(LOOPBACK),
            &[
                ("host", "127.0.0.1:8890"),
                ("origin", "http://localhost:3000"),
                ("referer", "http://localhost:3000/providers"),
            ]
        ));
    }

    #[test]
    fn remote_or_unknown_peers_are_not_local() {
        for peer in [
            None,
            Some("192.168.1.8:50000"),
            Some("[::ffff:192.168.1.8]:50000"),
            Some("[fe80::1]:50000"),
            Some("203.0.113.5:50000"),
        ] {
            assert!(!check(peer, &[("host", "localhost:8890")]), "{peer:?}");
        }
    }

    #[test]
    fn other_host_names_are_not_local() {
        for host in [
            "192.168.1.5:8890",
            "0.0.0.0:8890",
            "nas:8890",
            "my-mac.local",
            "app.localhost",
            "localhost.evil.example",
            "cc.example.com",
            "bad host",
            "",
        ] {
            assert!(!check(Some(LOOPBACK), &[("host", host)]), "{host}");
        }
        assert!(!check(Some(LOOPBACK), &[]));
        // 两个 Host 头，只有一个是本机
        assert!(!check(
            Some(LOOPBACK),
            &[("host", "localhost"), ("host", "cc.example.com")]
        ));
    }

    #[test]
    fn http2_authority_is_used_when_there_is_no_host_header() {
        let peer = Some(LOOPBACK.parse().unwrap());
        let check =
            |headers: &HeaderMap, authority| is_local_request(peer, headers, authority, false);
        assert!(check(&HeaderMap::new(), Some("localhost:8890")));
        assert!(!check(&HeaderMap::new(), Some("nas:8890")));
        assert!(!check(
            &headers(&[("host", "localhost")]),
            Some("cc.example.com")
        ));
    }

    #[test]
    fn forwarded_requests_are_not_local() {
        for name in FORWARDING_HEADERS {
            assert!(
                !check(Some(LOOPBACK), &[("host", "localhost"), (name, "")]),
                "{name}"
            );
        }
    }

    #[test]
    fn containers_are_never_local() {
        let peer = Some(LOOPBACK.parse().unwrap());
        let headers = headers(&[("host", "localhost")]);
        assert!(is_local_request(peer, &headers, None, false));
        assert!(!is_local_request(peer, &headers, None, true));
    }

    /// nginx 默认的 `proxy_pass`、Vite 开发代理：`Host` 被改成回环地址，也没有转发头。
    #[test]
    fn pages_behind_a_proxy_that_rewrites_host_are_not_local() {
        for name in ["origin", "referer"] {
            for page in [
                "https://cc.example.com/providers",
                "http://192.168.1.5:3000/",
                "null",
            ] {
                assert!(
                    !check(Some(LOOPBACK), &[("host", "127.0.0.1:8890"), (name, page)]),
                    "{name}: {page}"
                );
            }
        }
    }

    async fn serve(with_peer: bool) -> (String, tokio::task::JoinHandle<()>) {
        let app: Router = router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            if with_peer {
                let service = app.into_make_service_with_connect_info::<SocketAddr>();
                axum::serve(listener, service).await.unwrap();
            } else {
                axum::serve(listener, app).await.unwrap();
            }
        });
        (url, server)
    }

    /// 用不支持桌面版的应用名走完整条路径：能分清「被拒」和「放行后才报错」，又不会查找或
    /// 碰到这台机器上真实的桌面版。
    #[tokio::test]
    async fn restart_is_refused_before_anything_runs_unless_the_request_is_local() {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (url, server) = serve(true).await;
        let restart = format!("{url}/api/desktop-app/unknown/restart");

        let remote = client
            .post(&restart)
            .header("host", "192.168.1.5:8890")
            .send()
            .await
            .unwrap();
        assert_eq!(remote.status().as_u16(), 403);
        assert!(remote.text().await.unwrap().contains("computer running"));
        let forwarded = client
            .post(&restart)
            .header("x-forwarded-for", "192.168.1.8")
            .send()
            .await
            .unwrap();
        assert_eq!(forwarded.status().as_u16(), 403);

        // 本机请求通过检查，由服务回答「不支持这个应用」
        let local = client.post(&restart).send().await.unwrap();
        if crate::live::project::codex::running_in_container() {
            assert_eq!(local.status().as_u16(), 403);
        } else {
            assert_eq!(local.status().as_u16(), 500);
            assert!(local.text().await.unwrap().contains("not supported"));
        }
        server.abort();

        // 没带对端地址启动时，本机请求也拒绝
        let (url, server) = serve(false).await;
        let unknown_peer = client
            .post(format!("{url}/api/desktop-app/unknown/restart"))
            .send()
            .await
            .unwrap();
        assert_eq!(unknown_peer.status().as_u16(), 403);
        server.abort();
    }

    #[tokio::test]
    async fn status_reports_unsupported_without_probing_for_remote_requests() {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (url, server) = serve(true).await;
        for app in ["codex", "claude-desktop", "agy"] {
            let status: serde_json::Value = client
                .get(format!(
                    "{url}/api/desktop-app/{app}/status?forceRefresh=true"
                ))
                .header("host", "cc.example.com")
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(
                status,
                json!({ "supported": false, "installed": false, "running": false }),
                "{app}"
            );
        }
        server.abort();
    }

    /// 浏览器断开后处理函数被丢弃，阻塞线程上的工作仍然做完。
    #[tokio::test]
    async fn work_finishes_after_the_client_disconnects() {
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let handler = tokio::spawn(blocking(move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            done_tx.send(()).unwrap();
            Ok(())
        }));
        let wait = std::time::Duration::from_secs(10);
        tokio::task::spawn_blocking(move || started_rx.recv_timeout(wait).unwrap())
            .await
            .unwrap();
        handler.abort();
        assert!(handler.await.unwrap_err().is_cancelled());
        release_tx.send(()).unwrap();
        tokio::task::spawn_blocking(move || done_rx.recv_timeout(wait).unwrap())
            .await
            .unwrap();
    }
}
