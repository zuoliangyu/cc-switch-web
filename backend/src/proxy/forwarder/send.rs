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
    /// 与上游的差异：Web 的转发只发 POST；上游代理按「供应商单独代理 > 全局代理 > 无」取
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
            let client = global_client.unwrap_or_else(|| {
                crate::proxy::http_client::get_for_provider_url(proxy_config, url)
            });
            let mut request = client.post(url);
            if request_is_streaming {
                // reqwest 的 timeout 是整请求超时；流式请求交给 response_processor
                // 的首包/静默期超时控制，避免长流被总时长误杀。
                // Only bound waiting for response headers here. Once headers arrive the
                // stream owns its first-chunk and idle windows; a short total reqwest
                // timeout would truncate otherwise healthy long completions.
                request = request.timeout(std::time::Duration::from_secs(24 * 60 * 60));
            } else if deadline.is_some() || !self.non_streaming_timeout.is_zero() {
                request = request.timeout(send_timeout);
            }
            for (key, value) in &headers {
                request = request.header(key, value);
            }
            let send = request.body(body_bytes).send();
            let send_result = if request_is_streaming {
                let header_deadline =
                    effective_deadline.expect("streaming requests have a header deadline");
                tokio::time::timeout_at(header_deadline, send)
                    .await
                    .map_err(|_| {
                        ProxyError::Timeout(format!(
                            "流式响应首包超时: {}s（上游未返回响应头）",
                            send_timeout.as_secs()
                        ))
                    })?
            } else {
                send.await
            };
            let reqwest_resp = send_result.map_err(map_reqwest_send_error)?;
            ProxyResponse::Reqwest(reqwest_resp)
        } else {
            // HTTP 代理或直连：走 hyper raw write（保持 header 大小写）
            // 如果有 HTTP 代理，hyper_client 会用 CONNECT 隧道穿过代理
            let send = crate::proxy::hyper_client::send_request(
                uri,
                http::Method::POST,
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
