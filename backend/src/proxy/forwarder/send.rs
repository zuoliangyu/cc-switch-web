//! Sending the prepared request upstream over the pooled reqwest client or
//! the header-case-preserving hyper path.

use super::*;

/// 等上游响应头的超时。非流式按非流式超时（0 表示默认 600 秒）；流式只约束「等响应头」
/// 这一段，用首包超时（0 表示沿用非流式超时），body 交给 response_processor 的静默期超时。
pub(super) fn upstream_header_timeout(
    non_streaming_timeout: std::time::Duration,
    streaming_first_byte_timeout: std::time::Duration,
    request_is_streaming: bool,
) -> std::time::Duration {
    let timeout = if non_streaming_timeout.is_zero() {
        std::time::Duration::from_secs(600) // 默认 600 秒
    } else {
        non_streaming_timeout
    };
    if request_is_streaming && !streaming_first_byte_timeout.is_zero() {
        streaming_first_byte_timeout
    } else {
        timeout
    }
}

/// reqwest 发送失败转成代理错误：去掉 URL（查询参数里可能有 Key）并展开原因链。
pub(super) fn map_reqwest_send_error(error: reqwest::Error) -> ProxyError {
    let is_timeout = error.is_timeout();
    let is_connect = error.is_connect();
    let detail = crate::proxy::error::describe_reqwest_error(error);
    if is_timeout {
        ProxyError::Timeout(format!("请求超时: {detail}"))
    } else if is_connect {
        ProxyError::ForwardFailed(format!("连接失败: {detail}"))
    } else {
        ProxyError::ForwardFailed(detail)
    }
}

impl RequestForwarder {
    /// Send one prepared request. Streaming requests bound only the wait for
    /// response headers (first-byte timeout); the body is left to the stream
    /// processor's idle timeout.
    ///
    /// 与上游的差异：Web 的 HTTP 方法取转发器上的 `method`（默认 POST）；上游代理按「供应商单独代理 > 全局代理 > 无」取
    /// （`provider.meta.proxy_config`）；`preserve_exact_header_case` 由调用方按 xAI OAuth
    /// 判断（xAI 用标准 header 编码，其余走 hyper 保持大小写）。
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn send_upstream(
        &self,
        url: &str,
        provider: &Provider,
        headers: http::HeaderMap,
        extensions: &Extensions,
        body_bytes: Vec<u8>,
        request_is_streaming: bool,
        preserve_exact_header_case: bool,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<ProxyResponse, ProxyError> {
        // 流式请求只约束「等响应头」这一段，用首包超时；body 交给 response_processor
        // 的静默期超时。两条传输路径必须用同一个值，否则 Claude（hyper）会按非流式
        // 超时等 10 分钟，故障转移迟迟不触发。
        let header_timeout = upstream_header_timeout(
            self.non_streaming_timeout,
            self.streaming_first_byte_timeout,
            request_is_streaming,
        );
        let started = tokio::time::Instant::now();
        if deadline.is_some_and(|at| at <= started) {
            return Err(ProxyError::Timeout(
                "Copilot Auto request deadline elapsed".into(),
            ));
        }
        // 两条传输路径都使用首包超时等待响应头，并受 Copilot Auto 总截止时间约束。
        let effective_deadline = if request_is_streaming {
            let header_deadline = started + header_timeout;
            Some(
                deadline
                    .map(|at| at.min(header_deadline))
                    .unwrap_or(header_deadline),
            )
        } else {
            deadline
        };
        let send_timeout = effective_deadline
            .map(|at| at.saturating_duration_since(started))
            .unwrap_or(header_timeout);

        // 解析上游代理 URL（供应商单独代理 > 全局代理 > 无）。全局代理的 URL 与客户端从
        // 同一份快照取出，避免切换代理时拿到「新 URL + 旧客户端」；上游是本机地址时直连。
        let proxy_config = provider.meta.as_ref().and_then(|m| m.proxy_config.as_ref());
        let (upstream_proxy_url, global_client) = match proxy_config
            .filter(|c| c.enabled)
            .and_then(crate::proxy::http_client::build_proxy_url_from_config)
        {
            Some(provider_proxy_url) => (Some(provider_proxy_url), None),
            None => {
                let (proxy_url, client) = crate::proxy::http_client::upstream_for_url(url);
                (proxy_url, Some(client))
            }
        };

        // SOCKS5 代理不支持 CONNECT 隧道，需要用 reqwest
        let is_socks_proxy = upstream_proxy_url
            .as_deref()
            .map(|u| u.starts_with("socks5"))
            .unwrap_or(false);

        let uri: http::Uri = url
            .parse()
            .map_err(|e| ProxyError::ForwardFailed(format!("Invalid URL '{url}': {e}")))?;

        // 发送请求
        Ok(if is_socks_proxy || !preserve_exact_header_case {
            // xAI 使用标准 header 编码；SOCKS5 代理也只能走 reqwest。
            log::debug!("[Forwarder] Using reqwest without exact header case preservation");
            // 只有全局客户端（未配置供应商单独代理）才可能按「跟随系统代理」构建
            let uses_global_client = global_client.is_some();
            let mut client = global_client.unwrap_or_else(|| {
                crate::proxy::http_client::get_for_provider_url(proxy_config, url)
            });
            let body = bytes::Bytes::from(body_bytes);
            // 最多发送两次（上游 #10229）。未配置显式代理时客户端按「跟随系统代理」构建，而
            // 系统代理只在构建时解析一次：系统代理在运行期退出或换端口后，全局客户端还往旧
            // 端口连、立刻被拒。连接被拒就换一个按当前系统代理状态新建的候选客户端再试一次，
            // 重试成功才替换全局客户端；重试也被拒说明与系统代理无关，别的上游的连接池不受影响。
            // 重试用的是候选客户端时，记下它新建时看到的全局代际，成功后据此判断能否替换全局客户端
            let mut candidate_generation = None;
            let response = loop {
                let mut request = client.request(self.method.clone(), url);
                if request_is_streaming {
                    // reqwest 的 timeout 是整请求超时；流式请求交给 response_processor
                    // 的首包/静默期超时控制，避免长流被总时长误杀。
                    // Only bound waiting for response headers here. Once headers arrive the
                    // stream owns its first-chunk and idle windows; a short total reqwest
                    // timeout would truncate otherwise healthy long completions.
                    request = request.timeout(std::time::Duration::from_secs(24 * 60 * 60));
                } else if deadline.is_some() || !self.non_streaming_timeout.is_zero() {
                    // 有总截止时间时只拿剩余时间，重试不会重新获得完整的 send_timeout
                    let total = deadline.map_or(send_timeout, |at| {
                        at.saturating_duration_since(tokio::time::Instant::now())
                    });
                    request = request.timeout(total);
                }
                for (key, value) in &headers {
                    request = request.header(key, value);
                }
                let header_deadline = if request_is_streaming {
                    Some(effective_deadline.expect("streaming requests have a header deadline"))
                } else {
                    None
                };
                let send = request.body(body.clone()).send();
                match send_awaiting_headers(send, header_deadline).await {
                    Ok(response) => break Ok(response),
                    Err(SendError::FirstByteTimeout) => {
                        break Err(ProxyError::Timeout(format!(
                            "流式响应首包超时: {}s（上游未返回响应头）",
                            send_timeout.as_secs()
                        )));
                    }
                    Err(SendError::Transport(error)) => {
                        // 截止时间已过就不再重试，保留原始连接错误
                        let deadline_passed =
                            effective_deadline.is_some_and(|at| at <= tokio::time::Instant::now());
                        let candidate = if uses_global_client
                            && candidate_generation.is_none()
                            && !deadline_passed
                            && is_stale_system_proxy_refusal(&error, url)
                        {
                            crate::proxy::http_client::system_proxy_candidate()
                        } else {
                            None
                        };
                        match candidate {
                            Some((fresh, seen_generation)) => {
                                client = fresh;
                                candidate_generation = Some(seen_generation);
                            }
                            None => break Err(map_reqwest_send_error(error)),
                        }
                    }
                }
            };
            let response = response?;
            if let Some(seen_generation) = candidate_generation {
                crate::proxy::http_client::adopt_system_proxy_candidate(client, seen_generation);
            }
            ProxyResponse::Reqwest(response)
        } else {
            // HTTP 代理或直连：走 hyper raw write（保持 header 大小写）
            // 如果有 HTTP 代理，hyper_client 会用 CONNECT 隧道穿过代理
            let send = crate::proxy::hyper_client::send_request(
                uri,
                self.method.clone(),
                headers,
                extensions.clone(),
                body_bytes,
                send_timeout,
                upstream_proxy_url.as_deref(),
            );
            if let Some(deadline) = effective_deadline {
                tokio::time::timeout_at(deadline, send)
                    .await
                    .map_err(|_| {
                        ProxyError::Timeout("Upstream response header deadline elapsed".into())
                    })??
            } else {
                send.await?
            }
        })
    }
}

/// reqwest 路径一次发送没拿到响应头
enum SendError {
    /// 流式请求在首包截止时间内没等到响应头
    FirstByteTimeout,
    /// 传输失败。保留 reqwest 原始错误，调用方据此判断要不要换客户端重试
    Transport(reqwest::Error),
}

/// 发送请求，只等响应头；响应体交给 response_processor 的首包/静默期超时控制
async fn send_awaiting_headers(
    send: impl std::future::Future<Output = Result<reqwest::Response, reqwest::Error>>,
    header_deadline: Option<tokio::time::Instant>,
) -> Result<reqwest::Response, SendError> {
    let response = match header_deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, send)
            .await
            .map_err(|_| SendError::FirstByteTimeout)?,
        None => send.await,
    };
    response.map_err(SendError::Transport)
}

/// 连接失败是否值得换一个按当前系统代理状态新建的客户端重试
///
/// 系统代理在运行期退出或换端口后，按旧状态构建的客户端往旧端口建连接，会立刻被拒。
/// 其余连不上的原因（超时、DNS、TLS、被防火墙拦截）换个客户端也一样，重试只会把
/// failover 前的等待拖长。本机上游走的是直连客户端，与系统代理无关。
pub(super) fn is_stale_system_proxy_refusal(error: &reqwest::Error, url: &str) -> bool {
    use crate::proxy::error::{classify_reqwest_error, NetworkErrorKind};

    classify_reqwest_error(error) == NetworkErrorKind::Refused
        && !crate::proxy::http_client::is_loopback_url(url)
}
