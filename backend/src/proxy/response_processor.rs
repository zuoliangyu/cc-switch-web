//! 响应处理器模块
//!
//! 统一处理流式和非流式 API 响应

use super::{
    content_encoding::{decompress_body_with_limit, get_content_encoding, DecompressError},
    forwarder::ActiveConnectionGuard,
    handler_config::{StreamUsageEventFilter, UsageParserConfig},
    handler_context::{RequestContext, StreamingTimeoutConfig},
    hyper_client::{ProxyResponse, MAX_RESPONSE_BODY_BYTES},
    server::ProxyState,
    sse::{strip_sse_field, SseBuffer},
    usage::codex_pricing::{response_speed, stream_speed, SpeedTier},
    usage::parser::TokenUsage,
    ProxyError,
};
use axum::http::header::HeaderMap;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures::stream::{Stream, StreamExt};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, OnceLock,
    },
    time::Duration,
};
use tokio::sync::Mutex;

/// RFC 2616 / RFC 7230 中定义的不应被代理继续转发的响应头。
const HOP_BY_HOP_RESPONSE_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "trailers",
    "transfer-encoding",
    "upgrade",
];

/// 移除响应侧 hop-by-hop 头，以及 `Connection` 中点名的扩展头。
pub(crate) fn strip_hop_by_hop_response_headers(headers: &mut HeaderMap) {
    let connection_listed_headers: Vec<axum::http::HeaderName> = headers
        .get_all(axum::http::header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .filter_map(|name| axum::http::HeaderName::from_bytes(name.as_bytes()).ok())
        .collect();

    for name in HOP_BY_HOP_RESPONSE_HEADERS {
        headers.remove(*name);
    }

    for name in connection_listed_headers {
        headers.remove(name);
    }
}

/// 移除在重建响应体后会失真的实体头。
pub(crate) fn strip_entity_headers_for_rebuilt_body(headers: &mut HeaderMap) {
    headers.remove(axum::http::header::CONTENT_ENCODING);
    headers.remove(axum::http::header::CONTENT_LENGTH);
    headers.remove(axum::http::header::TRANSFER_ENCODING);
}

/// 读取响应体并在需要时解压，确保 headers 与返回 body 一致。
///
/// `body_timeout`: 整包超时。当非零时用 `tokio::time::timeout` 包住 `.bytes()` 调用，
/// 防止上游发完响应头后卡住 body 导致请求永远挂住。
/// 传入 `Duration::ZERO` 表示不启用超时（故障转移关闭时）。
pub(crate) async fn read_decoded_body(
    response: ProxyResponse,
    tag: &str,
    body_timeout: Duration,
) -> Result<(HeaderMap, http::StatusCode, Bytes), ProxyError> {
    let mut headers = response.headers().clone();
    let status = response.status();
    let bytes_future = response.bytes_with_limit(MAX_RESPONSE_BODY_BYTES);
    let raw_bytes = if body_timeout.is_zero() {
        bytes_future.await?
    } else {
        tokio::time::timeout(body_timeout, bytes_future)
            .await
            .map_err(|_| {
                ProxyError::Timeout(format!(
                    "响应体读取超时: {}s（上游发完响应头后 body 未到达）",
                    body_timeout.as_secs()
                ))
            })??
    };

    log::debug!(
        "[{tag}] 已接收上游响应体: status={}, bytes={}, headers={}",
        status.as_u16(),
        raw_bytes.len(),
        format_headers(&headers)
    );

    let mut body_bytes = raw_bytes.clone();
    let mut decoded = false;

    if let Some(encoding) = get_content_encoding(&headers) {
        log::debug!("[{tag}] 解压非流式响应: content-encoding={encoding}");
        match decompress_body_with_limit(&encoding, &raw_bytes, MAX_RESPONSE_BODY_BYTES) {
            Ok(Some(decompressed)) => {
                body_bytes = Bytes::from(decompressed);
                decoded = true;
            }
            Ok(None) => {}
            Err(DecompressError::TooLarge { .. }) => {
                return Err(ProxyError::ResponseBodyTooLarge(MAX_RESPONSE_BODY_BYTES));
            }
            Err(DecompressError::Io(e)) => {
                log::warn!("[{tag}] 解压失败 ({encoding}): {e}，使用原始数据");
            }
        }
    }

    if decoded {
        strip_entity_headers_for_rebuilt_body(&mut headers);
    }

    Ok((headers, status, body_bytes))
}

// ============================================================================
// 公共接口
// ============================================================================

/// 优先尊重上游声明的类型；仅对成功且缺类型头的流式请求补判为 SSE。
#[inline]
pub fn is_sse_response(response: &ProxyResponse, request_is_stream: bool) -> bool {
    response.is_sse()
        || (request_is_stream
            && response.status().is_success()
            && response.content_type().is_none())
}

/// 处理流式响应
pub async fn handle_streaming(
    response: ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    parser_config: &UsageParserConfig,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Response {
    let (response, terminal_hook) = response.take_success_terminal_hook();
    let status = response.status();
    log::debug!(
        "[{}] 已接收上游流式响应: status={}, headers={}",
        ctx.tag,
        status.as_u16(),
        format_headers(response.headers())
    );
    // 检查流式响应是否被压缩（SSE 通常不压缩，如果压缩则 SSE 解析会失败）
    let stream_content_encoding = get_content_encoding(response.headers());
    if let Some(encoding) = stream_content_encoding.as_deref() {
        log::warn!(
            "[{}] 流式响应含 content-encoding={encoding}，SSE 解析可能失败。\
             上游在 accept-encoding 透传后压缩了 SSE 流；model 回写对该流跳过。",
            ctx.tag
        );
    }

    let mut response_headers = response.headers().clone();
    strip_hop_by_hop_response_headers(&mut response_headers);
    // With a Content-Length, hyper drops the body once that many bytes are written and
    // never polls the end of the stream, where the usage log is finished.
    response_headers.remove(axum::http::header::CONTENT_LENGTH);

    // Claude /v1/messages 透传：把响应 model 回写为客户端请求 model。rewrite 会改变
    // SSE 字节数，必须剥掉 Content-Length 等实体头，否则下游按旧长度截断/挂起。
    // 压缩流的字节不是明文 SSE，按 UTF-8 事件边界重写会产出带 content-encoding 的
    // 损坏文本；此时退回原样透传，而不是重写。
    let force_response_model = if status.is_success() && stream_content_encoding.is_none() {
        super::model_mapper::force_response_model_for_request(&ctx.app_type, &ctx.request_model)
            .map(str::to_string)
    } else {
        None
    };
    if force_response_model.is_some() {
        strip_entity_headers_for_rebuilt_body(&mut response_headers);
    }

    let mut builder = axum::response::Response::builder().status(status);

    // 复制响应头
    for (key, value) in &response_headers {
        builder = builder.header(key, value);
    }

    // 创建字节流
    let stream = response.bytes_stream();

    // 创建使用量收集器
    let usage_collector = create_usage_collector(ctx, state, status.as_u16(), parser_config);

    // 获取流式超时配置
    let timeout_config = ctx.streaming_timeout_config();

    // 创建带日志、超时与可选 model 回写的透传流
    let logged_stream = create_logged_passthrough_stream_with_model_rewrite(
        stream,
        ctx.tag,
        Some(usage_collector),
        timeout_config,
        connection_guard,
        terminal_hook,
        force_response_model,
    );

    let body = axum::body::Body::from_stream(logged_stream);
    match builder.body(body) {
        Ok(resp) => resp,
        Err(e) => {
            log::error!("[{}] 构建流式响应失败: {e}", ctx.tag);
            ProxyError::Internal(format!("Failed to build streaming response: {e}")).into_response()
        }
    }
}

/// 处理非流式响应
pub async fn handle_non_streaming(
    response: ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    parser_config: &UsageParserConfig,
    // guard 在函数 scope 内持有，整包响应读取完成后随函数返回一并 drop
    _connection_guard: Option<ActiveConnectionGuard>,
) -> Result<Response, ProxyError> {
    let (response, mut terminal_hook) = response.take_success_terminal_hook();
    // 整包超时：仅在故障转移开启且配置值非零时生效
    let body_timeout =
        if ctx.app_config.auto_failover_enabled && ctx.app_config.non_streaming_timeout > 0 {
            Duration::from_secs(ctx.app_config.non_streaming_timeout as u64)
        } else {
            Duration::ZERO
        };
    let (mut response_headers, status, body_bytes) =
        read_decoded_body(response, ctx.tag, body_timeout).await?;
    if terminal_hook.is_some()
        && status.is_success()
        && terminal_json_response_succeeded(&body_bytes)
    {
        if let Some(hook) = terminal_hook.take() {
            hook().await;
        }
    }

    log::debug!(
        "[{}] 上游响应体内容: {}",
        ctx.tag,
        String::from_utf8_lossy(&body_bytes)
    );

    // 解析并记录使用量
    if let Ok(json_value) = serde_json::from_slice::<Value>(&body_bytes) {
        // 解析使用量
        if let Some(usage) = (parser_config.response_parser)(&json_value) {
            // 优先使用 usage 中解析出的模型名称，其次使用响应中的 model 字段，最后回退到请求模型
            let model = if let Some(ref m) = usage.model {
                m.clone()
            } else if let Some(m) = json_value.get("model").and_then(|m| m.as_str()) {
                m.to_string()
            } else {
                ctx.request_model.clone()
            };

            spawn_log_usage(
                state,
                ctx,
                usage,
                response_speed(&json_value).unwrap_or(ctx.requested_speed),
                &model,
                &ctx.request_model,
                status.as_u16(),
                false,
            );
        } else {
            let model = json_value
                .get("model")
                .and_then(|m| m.as_str())
                .unwrap_or(&ctx.request_model)
                .to_string();
            spawn_log_usage(
                state,
                ctx,
                TokenUsage::default(),
                SpeedTier::Standard,
                &model,
                &ctx.request_model,
                status.as_u16(),
                false,
            );
            log::debug!(
                "[{}] 未能解析 usage 信息，跳过记录",
                parser_config.app_type_str
            );
        }
    } else {
        log::debug!(
            "[{}] <<< 响应 (非 JSON): {} bytes",
            ctx.tag,
            body_bytes.len()
        );
        spawn_log_usage(
            state,
            ctx,
            TokenUsage::default(),
            SpeedTier::Standard,
            &ctx.request_model,
            &ctx.request_model,
            status.as_u16(),
            false,
        );
    }

    // Claude /v1/messages 透传：在 usage 解析之后把响应 model 写回客户端请求模型，
    // 避免 Claude Code 因 message.model 与本轮请求 model 不一致而剥离带 signature 的 thinking。
    let mut body_bytes = body_bytes;
    if status.is_success() && get_content_encoding(&response_headers).is_none() {
        if let Some(client_model) =
            super::model_mapper::force_response_model_for_request(&ctx.app_type, &ctx.request_model)
        {
            if let Ok(mut json_value) = serde_json::from_slice::<Value>(&body_bytes) {
                if super::model_mapper::rewrite_anthropic_response_model(
                    &mut json_value,
                    client_model,
                ) {
                    match serde_json::to_vec(&json_value) {
                        Ok(rewritten) => {
                            log::debug!(
                                "[{}] response model rewritten to client request model={}",
                                ctx.tag,
                                client_model
                            );
                            body_bytes = Bytes::from(rewritten);
                            strip_entity_headers_for_rebuilt_body(&mut response_headers);
                        }
                        Err(e) => {
                            log::warn!(
                                "[{}] failed to serialize rewritten response model body: {e}",
                                ctx.tag
                            );
                        }
                    }
                }
            }
        }
    }

    // 构建响应
    let mut builder = axum::response::Response::builder().status(status);
    for (key, value) in response_headers.iter() {
        builder = builder.header(key, value);
    }

    let body = axum::body::Body::from(body_bytes);
    builder.body(body).map_err(|e| {
        log::error!("[{}] 构建响应失败: {e}", ctx.tag);
        ProxyError::Internal(format!("Failed to build response: {e}"))
    })
}

/// 通用响应处理入口
///
/// 根据响应类型自动选择流式或非流式处理
pub async fn process_response(
    response: ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    parser_config: &UsageParserConfig,
    request_is_stream: bool,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Result<Response, ProxyError> {
    if is_sse_response(&response, request_is_stream) {
        Ok(handle_streaming(response, ctx, state, parser_config, connection_guard).await)
    } else {
        handle_non_streaming(response, ctx, state, parser_config, connection_guard).await
    }
}

// ============================================================================
// SSE 使用量收集器
// ============================================================================

const MAX_HEAD_USAGE_EVENTS: usize = 32;
const MAX_TAIL_USAGE_EVENTS: usize = 256;
const MAX_PENDING_SSE_BYTES: usize = 64 * 1024 * 1024;

type UsageCallbackWithTiming = Arc<dyn Fn(Vec<Value>, Option<u64>) + Send + Sync + 'static>;

#[derive(Default)]
struct CollectedSseEvents {
    head: Vec<Value>,
    tail: VecDeque<Value>,
    dropped: usize,
}

impl CollectedSseEvents {
    fn push(&mut self, event: Value) {
        if self.head.len() < MAX_HEAD_USAGE_EVENTS {
            self.head.push(event);
            return;
        }
        if self.tail.len() == MAX_TAIL_USAGE_EVENTS {
            self.tail.pop_front();
            self.dropped += 1;
        }
        self.tail.push_back(event);
    }

    fn into_vec(self) -> Vec<Value> {
        let mut events = self.head;
        events.extend(self.tail);
        events
    }
}

/// SSE 使用量收集器
#[derive(Clone)]
pub struct SseUsageCollector {
    inner: Arc<SseUsageCollectorInner>,
}

struct SseUsageCollectorInner {
    events: Mutex<CollectedSseEvents>,
    first_output_time: OnceLock<std::time::Instant>,
    start_time: std::time::Instant,
    on_complete: UsageCallbackWithTiming,
    should_collect: Option<StreamUsageEventFilter>,
    /// 观察的流是不是转换层合成的（上游格式与客户端格式不同）。
    converted_stream: bool,
    finished: AtomicBool,
    /// 只给 Gemini 流用：到目前为止收到了什么，以及上游随后有没有关闭流。
    thought_stream: Option<Arc<ThoughtOnlyStream>>,
}

/// 认出只发了思考就关闭的 Gemini 流：没有回答、工具调用、finishReason、拦截原因或错误。
/// agy 正是对这种情况重试；有回答但没有 finishReason 的，agy 当作完整回答，不能报成失败。
#[derive(Default)]
struct ThoughtOnlyStream {
    /// 0 = 还没解析到内容，1 = 只有思考，2 = 有别的内容。
    seen: AtomicU8,
    ended: AtomicBool,
}

impl ThoughtOnlyStream {
    fn observe(&self, data: &str) {
        if self.seen.load(Ordering::Relaxed) == 2 {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return;
        };
        let candidates = value.get("candidates").and_then(Value::as_array);
        let candidates = candidates.map_or(&[][..], Vec::as_slice);
        let mut parts = candidates
            .iter()
            .filter_map(|c| c.pointer("/content/parts")?.as_array())
            .flatten()
            .peekable();
        // 有的网关会给这些字段带上 null 或 "" 占位。
        let given = |field: Option<&Value>| {
            field
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty() && text != "FINISH_REASON_UNSPECIFIED")
        };
        let concluded = json_value_non_empty(value.get("error"))
            || given(value.pointer("/promptFeedback/blockReason"))
            || candidates.iter().any(|c| given(c.get("finishReason")));
        let has_parts = parts.peek().is_some();
        let only_thoughts = parts
            .all(|part| part["thought"].as_bool() == Some(true) && part["functionCall"].is_null());
        if concluded || !only_thoughts {
            self.seen.store(2, Ordering::Relaxed);
        } else if has_parts {
            self.seen.fetch_max(1, Ordering::Relaxed);
        }
    }

    fn ended_early(&self) -> bool {
        self.ended.load(Ordering::Relaxed) && self.seen.load(Ordering::Relaxed) == 1
    }
}

impl SseUsageCollector {
    /// 创建使用量收集器；`should_collect` 用来在 hot path 跳过与 usage 无关的事件。
    pub fn new(
        start_time: std::time::Instant,
        should_collect: Option<StreamUsageEventFilter>,
        callback: impl Fn(Vec<Value>, Option<u64>) + Send + Sync + 'static,
    ) -> Self {
        Self::build(start_time, should_collect, false, callback)
    }

    /// 观察转换层合成的流时用它（例如 OpenAI Chat 上游转成 Anthropic 给 Claude Code）。
    ///
    /// 转换器只在拿到可见内容时才合成内容帧：上游先做隐藏推理时，合成流里第一个
    /// 内容帧要等推理结束、正文开始才出现，而输出 token（分子）仍含全部推理 token。
    /// 按内容帧算首字会把推理时间扣出生成窗口，速度虚高好几倍。所以转换流沿用
    /// 「第一个非元数据事件」的计时，推理时间留在分母里。
    pub fn new_for_converted_stream(
        start_time: std::time::Instant,
        should_collect: Option<StreamUsageEventFilter>,
        callback: impl Fn(Vec<Value>, Option<u64>) + Send + Sync + 'static,
    ) -> Self {
        Self::build(start_time, should_collect, true, callback)
    }

    fn build(
        start_time: std::time::Instant,
        should_collect: Option<StreamUsageEventFilter>,
        converted_stream: bool,
        callback: impl Fn(Vec<Value>, Option<u64>) + Send + Sync + 'static,
    ) -> Self {
        let on_complete: UsageCallbackWithTiming = Arc::new(callback);
        Self {
            inner: Arc::new(SseUsageCollectorInner {
                events: Mutex::new(CollectedSseEvents::default()),
                first_output_time: OnceLock::new(),
                start_time,
                on_complete,
                should_collect,
                converted_stream,
                finished: AtomicBool::new(false),
                thought_stream: None,
            }),
        }
    }

    fn with_thought_stream(mut self, stream: Option<Arc<ThoughtOnlyStream>>) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.thought_stream = stream;
        }
        self
    }

    /// 上游自己关闭了流（不是出错、超时或客户端断开）。
    fn upstream_ended(&self) {
        if let Some(stream) = &self.inner.thought_stream {
            stream.ended.store(true, Ordering::Relaxed);
        }
    }

    pub fn should_collect(&self, data: &str) -> bool {
        self.inner
            .should_collect
            .map(|filter| filter(data))
            .unwrap_or(true)
    }

    /// 观察一行 SSE data，记下首个输出事件的时间（`first_token_ms`）。
    ///
    /// 必须对每一行 data 调用，不能只看 usage 过滤器收下的事件：过滤器只挑带
    /// usage 的事件，上游的开头事件不带 usage 时，首个被收下的就是结尾的
    /// completed，生成时长被压到几毫秒，TPS 随之虚高。
    pub fn observe_data(&self, event_name: Option<&str>, data: &str) {
        if let Some(stream) = &self.inner.thought_stream {
            stream.observe(data);
        }
        if self.inner.first_output_time.get().is_some() {
            return;
        }
        let starts_output = if self.inner.converted_stream {
            sse_data_is_non_metadata_event(event_name, data)
        } else {
            sse_data_starts_output(event_name, data)
        };
        if starts_output {
            let _ = self.inner.first_output_time.set(std::time::Instant::now());
        }
    }

    /// 推送 SSE 事件
    pub async fn push(&self, event: Value) {
        let mut events = self.inner.events.lock().await;
        events.push(event);
    }

    /// 完成收集并触发回调
    pub async fn finish(&self) {
        if self.inner.finished.swap(true, Ordering::SeqCst) {
            return;
        }

        let collected = {
            let mut guard = self.inner.events.lock().await;
            std::mem::take(&mut *guard)
        };
        if collected.dropped > 0 {
            log::debug!(
                "SSE usage collector retained {} head + {} tail events (dropped {} middle events)",
                collected.head.len(),
                collected.tail.len(),
                collected.dropped
            );
        }
        let events = collected.into_vec();

        let first_token_ms = self
            .inner
            .first_output_time
            .get()
            .map(|t| (*t - self.inner.start_time).as_millis() as u64);

        (self.inner.on_complete)(events, first_token_ms);
    }
}

/// 转换流的首字判定：跳过只宣告响应开始或保活的元数据事件，其余非空事件都算
/// （见 [`SseUsageCollector::new_for_converted_stream`]）。Chat Completions / Gemini 的
/// 分块没有事件类型，一律算。
fn sse_data_is_non_metadata_event(event_name: Option<&str>, data: &str) -> bool {
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return false;
    }
    let event_type = match event_name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => name.to_string(),
        None => serde_json::from_str::<Value>(data)
            .ok()
            .and_then(|value| value.get("type")?.as_str().map(str::to_string))
            .unwrap_or_default(),
    };
    !matches!(
        event_type.as_str(),
        "response.created" | "response.in_progress" | "ping" | "keepalive"
    )
}

/// 判断 JSON 值是否包含实际内容（过滤 `null`、`""`、`[]`、`{}`）。
fn json_value_non_empty(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

/// 判断一行 SSE data 是否标志着模型开始输出（按协议识别真实内容帧，跳过元数据/空壳帧）：
/// - Anthropic：跳过 `message_start`、`ping`、空 `content_block_start(text)`、`message_delta`/`stop`；
///   在 `content_block_delta` 含非空 `text`/`thinking`/`partial_json`，或 `content_block_start`
///   宣告 `tool_use`/`server_tool_use`/`thinking`/`redacted_thinking`（或含非空 `text`）时触发。
/// - OpenAI Responses：跳过 `response.created`/`in_progress`/`content_part.added`/`completed`/`failed`
///   及 `output_item.added(message)`；在内容/推理/工具参数 delta 非空，或 `output_item.added`
///   为 `function_call`/`custom_tool_call`/`reasoning` 时触发。
/// - OpenAI Chat Completions：跳过空 `choices: []` 与不含 `delta` 的 usage 尾块；
///   保留 `delta.role`（与 `content`/`refusal`/`reasoning_content`/`reasoning`/`tool_calls`/`function_call`
///   并列触发），避免隐藏推理模型在推理前先发 role 首块时把思考耗时扣除、却在 `completion_tokens`
///   中仍计入推理 token 而导致速度虚高（见 #9858）。
/// - Gemini：仅在 `candidates[*].content.parts[*]` 含非空 `text` 或 `functionCall` 时触发。
fn sse_data_starts_output(event_name: Option<&str>, data: &str) -> bool {
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return false;
    }
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return false;
    };

    let event_type = value
        .get("type")
        .and_then(Value::as_str)
        .or_else(|| event_name.map(str::trim).filter(|name| !name.is_empty()))
        .unwrap_or("");

    match event_type {
        // Anthropic Messages SSE
        "content_block_delta" => {
            let Some(delta) = value.get("delta") else {
                return false;
            };
            json_value_non_empty(delta.get("text"))
                || json_value_non_empty(delta.get("thinking"))
                || json_value_non_empty(delta.get("partial_json"))
        }
        "content_block_start" => {
            let Some(block) = value.get("content_block") else {
                return false;
            };
            matches!(
                block.get("type").and_then(Value::as_str),
                Some("tool_use" | "server_tool_use" | "thinking" | "redacted_thinking")
            ) || json_value_non_empty(block.get("text"))
        }
        "message_start" | "message_delta" | "message_stop" | "content_block_stop" | "ping"
        | "keepalive" | "error" => false,

        // OpenAI Responses SSE
        "response.output_text.delta"
        | "response.refusal.delta"
        | "response.reasoning.delta"
        | "response.reasoning_text.delta"
        | "response.reasoning_summary_text.delta"
        | "response.function_call_arguments.delta"
        | "response.custom_tool_call_input.delta" => json_value_non_empty(value.get("delta")),
        "response.output_item.added" => matches!(
            value.pointer("/item/type").and_then(Value::as_str),
            Some("function_call" | "custom_tool_call" | "reasoning")
        ),
        other if other.starts_with("response.") => false,

        // OpenAI Chat Completions & Gemini SSE (and untyped chunks)
        _ => {
            if let Some(choices) = value.get("choices").and_then(Value::as_array) {
                return choices.iter().any(|choice| {
                    let Some(delta) = choice.get("delta") else {
                        return false;
                    };
                    json_value_non_empty(delta.get("role"))
                        || json_value_non_empty(delta.get("content"))
                        || json_value_non_empty(delta.get("refusal"))
                        || json_value_non_empty(delta.get("reasoning_content"))
                        || json_value_non_empty(delta.get("reasoning"))
                        || json_value_non_empty(delta.get("tool_calls"))
                        || json_value_non_empty(delta.get("function_call"))
                });
            }
            if let Some(candidates) = value.get("candidates").and_then(Value::as_array) {
                return candidates.iter().any(|candidate| {
                    candidate
                        .pointer("/content/parts")
                        .and_then(Value::as_array)
                        .is_some_and(|parts| {
                            parts.iter().any(|part| {
                                json_value_non_empty(part.get("text"))
                                    || json_value_non_empty(part.get("functionCall"))
                            })
                        })
                });
            }
            false
        }
    }
}

struct SseUsageFinishGuard {
    collector: Option<SseUsageCollector>,
}

impl SseUsageFinishGuard {
    fn new(collector: SseUsageCollector) -> Self {
        Self {
            collector: Some(collector),
        }
    }

    fn disarm(&mut self) {
        self.collector = None;
    }
}

impl Drop for SseUsageFinishGuard {
    fn drop(&mut self) {
        if let Some(collector) = self.collector.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    collector.finish().await;
                });
            } else {
                log::warn!("SSE 用量收尾保护触发时 Tokio runtime 不可用，跳过异步 finish");
            }
        }
    }
}

// ============================================================================
// 内部辅助函数
// ============================================================================

/// 创建使用量收集器
pub(crate) fn create_usage_collector(
    ctx: &RequestContext,
    state: &ProxyState,
    status_code: u16,
    parser_config: &UsageParserConfig,
) -> SseUsageCollector {
    let logging_enabled = state
        .config
        .try_read()
        .map(|c| c.enable_logging)
        .unwrap_or(true);
    let state = state.clone();
    let provider_id = ctx.provider.id.clone();
    let rates = crate::provider::billing_rates(&ctx.provider);
    let requested_speed = ctx.requested_speed;
    let request_model = ctx.request_model.clone();
    let reasoning_effort = ctx.reasoning_effort.clone();
    let start_time = ctx.start_time;
    let stream_parser = parser_config.stream_parser;
    let model_extractor = parser_config.model_extractor;
    let session_id = ctx.session_id.clone();
    let usage_request_id = ctx.usage_request_id.clone();
    // Gemini 协议可能在 HTTP 200 之后才在流里报 `{"error": ...}`。
    let gemini_protocol = parser_config.app_type_str == "gemini";
    // Antigravity 也用 Gemini 协议：要记在 agy 名下，才能和会话导入按同一个 ID 对账。
    let app_type_str = if gemini_protocol {
        ctx.app_type_str
    } else {
        parser_config.app_type_str
    };
    let thought_stream = gemini_protocol.then(Arc::<ThoughtOnlyStream>::default);
    let ended_early = thought_stream.clone();

    let collector = SseUsageCollector::new(
        start_time,
        parser_config.stream_event_filter,
        move |events, first_token_ms| {
            if !logging_enabled {
                return;
            }
            let stream_error = if gemini_protocol {
                events.iter().rev().find_map(|event| {
                    let code = event.pointer("/error/code")?.as_u64()?;
                    (400..=599).contains(&code).then_some(code as u16)
                })
            } else {
                None
            };
            let stream_error = stream_error
                .map(|code| (code, format!("SSE {code}")))
                .or_else(|| {
                    let early = ended_early.as_ref().is_some_and(|s| s.ended_early());
                    early.then(|| (502, "SSE ended without finishReason".to_string()))
                });
            let usage = stream_parser(&events).unwrap_or_default();
            // Gemini CLI 的会话日志按 Token 和代理的行对账，而且只认成功的行：已经有用量的
            // 必须仍记成功，否则会计两遍。
            let stream_error =
                stream_error.filter(|_| app_type_str == "agy" || !usage.has_billable_tokens());
            let model = model_extractor(&events, &request_model);
            let speed = stream_speed(&events, requested_speed);
            let latency_ms = start_time.elapsed().as_millis() as u64;
            let state = state.clone();
            let provider_id = provider_id.clone();
            let session_id = session_id.clone();
            let request_model = request_model.clone();
            let reasoning_effort = reasoning_effort.clone();
            let usage_request_id = usage_request_id.clone();

            tokio::spawn(async move {
                log_usage_internal(
                    &state,
                    &provider_id,
                    rates,
                    speed,
                    app_type_str,
                    &model,
                    &request_model,
                    reasoning_effort.as_deref(),
                    usage,
                    latency_ms,
                    first_token_ms,
                    true, // is_streaming
                    status_code,
                    Some(session_id),
                    usage_request_id,
                    stream_error,
                )
                .await;
            });
        },
    );
    collector.with_thought_stream(thought_stream)
}

/// 异步记录使用量
#[allow(clippy::too_many_arguments)]
fn spawn_log_usage(
    state: &ProxyState,
    ctx: &RequestContext,
    usage: TokenUsage,
    speed: SpeedTier,
    model: &str,
    request_model: &str,
    status_code: u16,
    is_streaming: bool,
) {
    // Check enable_logging before spawning the log task
    if let Ok(config) = state.config.try_read() {
        if !config.enable_logging {
            return;
        }
    }

    let state = state.clone();
    let provider_id = ctx.provider.id.clone();
    let rates = crate::provider::billing_rates(&ctx.provider);
    let app_type_str = ctx.app_type_str.to_string();
    let model = model.to_string();
    let request_model = request_model.to_string();
    let reasoning_effort = ctx.reasoning_effort.clone();
    let latency_ms = ctx.latency_ms();
    let session_id = ctx.session_id.clone();
    let usage_request_id = ctx.usage_request_id.clone();

    tokio::spawn(async move {
        log_usage_internal(
            &state,
            &provider_id,
            rates,
            speed,
            &app_type_str,
            &model,
            &request_model,
            reasoning_effort.as_deref(),
            usage,
            latency_ms,
            None,
            is_streaming,
            status_code,
            Some(session_id),
            usage_request_id,
            None,
        )
        .await;
    });
}

/// 内部使用量记录函数
#[allow(clippy::too_many_arguments)]
async fn log_usage_internal(
    state: &ProxyState,
    provider_id: &str,
    rates: crate::provider::BillingRates,
    speed: SpeedTier,
    app_type: &str,
    model: &str,
    request_model: &str,
    reasoning_effort: Option<&str>,
    usage: TokenUsage,
    latency_ms: u64,
    first_token_ms: Option<u64>,
    is_streaming: bool,
    status_code: u16,
    session_id: Option<String>,
    request_id: Option<String>,
    stream_error: Option<(u16, String)>,
) {
    use super::usage::logger::UsageLogger;

    // Antigravity 的会话日志导入也记这些请求（`agy:<会话>:<步骤>`）。代理这一份只在能用同一个
    // ID 时记（genai 请求的 `labels`，见 `handle_agy`）：同 ID 的两份以代理为准，后到的一方
    // 跳过或替换。openai 请求没有会话标识，对不上，记了就是两遍，成功请求留给会话导入。
    // 非流式没有 Token 的也不记；流式的照记，用量没送到时也看得见这次请求，会话导入之后会
    // 把同一步的计数补上。
    let request_id = if app_type == crate::app_config::AppType::Agy.as_str() {
        match request_id {
            Some(id) if is_streaming || usage.has_billable_tokens() => id,
            None if stream_error.is_some() && !usage.has_billable_tokens() => {
                format!("agy:sse:{}", uuid::Uuid::new_v4())
            }
            _ => return,
        }
    } else {
        let dedup_scope = super::usage::parser::dedup_scope_for_app(app_type, provider_id);
        request_id.unwrap_or_else(|| usage.dedup_request_id(dedup_scope))
    };

    log::debug!(
        "[{app_type}] 记录请求日志: id={request_id}, provider={provider_id}, model={model}, streaming={is_streaming}, status={status_code}, latency_ms={latency_ms}, first_token_ms={first_token_ms:?}, session={}, input={}, output={}, cache_read={}, cache_creation={}",
        session_id.as_deref().unwrap_or("none"),
        usage.input_tokens,
        usage.output_tokens,
        usage.cache_read_tokens,
        usage.cache_creation_tokens
    );

    // #7818：使用量写入要拿 Database 的单把 std::sync::Mutex<Connection> 并做
    // 磁盘 IO，同步执行会卡住 tokio worker，移到阻塞线程池执行。计费模式
    // 读取走同一把锁，一并移入。
    let db = state.db.clone();
    let provider_id = provider_id.to_string();
    let app_type = app_type.to_string();
    let model = model.to_string();
    let request_model = request_model.to_string();
    let reasoning_effort = reasoning_effort.map(str::to_owned);
    let write = tokio::task::spawn_blocking(move || {
        let logger = UsageLogger::new(&db)
            .with_stream_error(stream_error)
            .with_reasoning_effort(reasoning_effort.as_deref())
            .with_speed(speed);
        let pricing_model_source = logger.resolve_pricing_config(&app_type);
        let pricing_model = if pricing_model_source == "request" {
            request_model.clone()
        } else {
            model.clone()
        };
        logger.log_with_calculation(
            request_id,
            provider_id,
            rates,
            app_type,
            model,
            request_model,
            pricing_model,
            usage,
            latency_ms,
            first_token_ms,
            status_code,
            session_id,
            None, // provider_type
            is_streaming,
        )
    });
    if let Err(e) = write.await.unwrap_or_else(|e| {
        Err(crate::error::AppError::Database(format!(
            "usage 记录任务失败: {e}"
        )))
    }) {
        log::warn!("[USG-001] 记录使用量失败: {e}");
    }
}

/// Observe semantic completion of a compaction stream alongside usage collection.
#[derive(Default)]
struct SuccessTerminalTracker {
    failed: bool,
    chat_success: bool,
    anthropic_success: bool,
    chat_has_text: bool,
    chat_has_tools: bool,
    anthropic_has_text: bool,
    anthropic_has_tools: bool,
    responses_has_summary: bool,
    responses_has_tools: bool,
}

impl SuccessTerminalTracker {
    fn observe(&mut self, event_name: Option<&str>, data: &str) -> bool {
        if self.failed {
            return false;
        }
        if data.trim() == "[DONE]" {
            return std::mem::take(&mut self.chat_success);
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return false;
        };
        let event_name = event_name.or_else(|| value.get("type").and_then(Value::as_str));
        if matches!(
            event_name,
            Some("error" | "response.failed" | "response.incomplete")
        ) || value.get("error").is_some_and(|error| !error.is_null())
        {
            self.failed = true;
            return false;
        }
        if matches!(
            event_name,
            Some("response.completed" | "response.compaction")
        ) || value.get("object").and_then(Value::as_str) == Some("response.compaction")
        {
            let response = value.get("response").unwrap_or(&value);
            return response_completed(response, true)
                && (responses_have_summary(response)
                    || (!self.responses_has_tools
                        && self.responses_has_summary
                        && !response
                            .get("output")
                            .and_then(Value::as_array)
                            .is_some_and(|items| items.iter().any(is_response_tool_call))));
        }
        if event_name == Some("response.output_item.done") {
            if let Some(item) = value.get("item") {
                self.responses_has_tools |= is_response_tool_call(item);
                self.responses_has_summary |=
                    !crate::proxy::providers::codex_compaction::summary_from_output_items(
                        std::iter::once(item),
                    )
                    .is_empty();
            }
        }
        if event_name == Some("content_block_start") {
            self.anthropic_has_tools |=
                value.pointer("/content_block/type").and_then(Value::as_str) == Some("tool_use");
            self.anthropic_has_text |= value
                .pointer("/content_block/text")
                .and_then(Value::as_str)
                .is_some_and(|text| !text.trim().is_empty());
        }
        if event_name == Some("content_block_delta")
            && value.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta")
            && value
                .pointer("/delta/text")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
        {
            self.anthropic_has_text = true;
        }
        if event_name == Some("message_start") {
            self.anthropic_has_text = false;
            self.anthropic_has_tools = false;
            self.anthropic_success = false;
        }
        if event_name == Some("message_delta")
            && value.pointer("/delta/stop_reason").and_then(Value::as_str) == Some("end_turn")
        {
            self.anthropic_success = self.anthropic_has_text && !self.anthropic_has_tools;
        }
        if event_name == Some("message_stop") {
            return std::mem::take(&mut self.anthropic_success);
        }
        if let Some(choices) = value.get("choices").and_then(Value::as_array) {
            for choice in choices {
                let delta = choice.get("delta").unwrap_or(&Value::Null);
                self.chat_has_text |= chat_has_text(delta);
                if delta
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .is_some_and(|tools| !tools.is_empty())
                {
                    self.chat_has_tools = true;
                }
            }
            if !choices.is_empty()
                && choices.iter().all(|choice| {
                    choice.get("finish_reason").and_then(Value::as_str) == Some("stop")
                })
            {
                self.chat_success = self.chat_has_text && !self.chat_has_tools;
            }
        }
        false
    }
}

pub(crate) fn terminal_json_response_succeeded(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes)
        .is_ok_and(|value| terminal_value_response_succeeded(&value))
}

pub(crate) fn terminal_value_response_succeeded(value: &Value) -> bool {
    if value.get("error").is_some_and(|error| !error.is_null())
        || value.get("type").and_then(Value::as_str) == Some("error")
    {
        return false;
    }
    if value.get("choices").is_some() {
        return chat_value_has_summary(value);
    }
    if value.get("stop_reason").is_some() {
        return value.get("stop_reason").and_then(Value::as_str) == Some("end_turn")
            && anthropic_value_has_summary(value);
    }
    let is_compact_object =
        value.get("object").and_then(Value::as_str) == Some("response.compaction");
    response_completed(value, is_compact_object) && responses_have_summary(value)
}

fn chat_has_text(message: &Value) -> bool {
    message.get("content").is_some_and(|content| match content {
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(parts) => parts.iter().any(|part| {
            part.get("text")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
        }),
        _ => false,
    })
}

fn chat_value_has_summary(value: &Value) -> bool {
    value
        .get("choices")
        .and_then(Value::as_array)
        .is_some_and(|choices| {
            !choices.is_empty()
                && choices.iter().all(|choice| {
                    let message = choice.get("message").unwrap_or(&Value::Null);
                    matches!(
                        choice.get("finish_reason").and_then(Value::as_str),
                        Some("stop" | "end_turn" | "stop_sequence")
                    ) && chat_has_text(message)
                        && message
                            .get("tool_calls")
                            .and_then(Value::as_array)
                            .is_none_or(|calls| calls.is_empty())
                })
        })
}

fn anthropic_value_has_summary(value: &Value) -> bool {
    value
        .get("content")
        .and_then(Value::as_array)
        .is_some_and(|blocks| {
            !blocks
                .iter()
                .any(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"))
                && blocks.iter().any(|block| {
                    block.get("type").and_then(Value::as_str) == Some("text")
                        && block
                            .get("text")
                            .and_then(Value::as_str)
                            .is_some_and(|text| !text.trim().is_empty())
                })
        })
}

fn response_completed(value: &Value, allow_missing_status: bool) -> bool {
    value.get("status").map_or(allow_missing_status, |status| {
        status.as_str() == Some("completed")
    }) && value.get("error").is_none_or(Value::is_null)
}

fn is_response_tool_call(item: &Value) -> bool {
    matches!(
        item.get("type").and_then(Value::as_str),
        Some("function_call" | "custom_tool_call" | "tool_search_call")
    )
}

fn responses_have_summary(value: &Value) -> bool {
    let is_compact_object =
        value.get("object").and_then(Value::as_str) == Some("response.compaction");
    value
        .get("output")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                crate::proxy::providers::codex_compaction::is_compaction_item(item)
                    && item
                        .get("encrypted_content")
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.trim().is_empty())
            }) || (!is_compact_object
                && !items.iter().any(is_response_tool_call)
                && !crate::proxy::providers::codex_compaction::summary_from_output_items(items)
                    .is_empty())
        })
}

async fn inspect_sse_event_block(
    tag: &'static str,
    event_text: &str,
    collector: &Option<SseUsageCollector>,
    terminal_hook: &mut Option<crate::proxy::hyper_client::SuccessTerminalHook>,
    terminal_tracker: &mut SuccessTerminalTracker,
) {
    if event_text.trim().is_empty() {
        return;
    }
    let lines = super::sse::split_sse_lines(event_text);
    let event_name = lines.iter().find_map(|line| strip_sse_field(line, "event"));
    let data_lines: Vec<&str> = lines
        .iter()
        .filter_map(|line| strip_sse_field(line, "data"))
        .collect();
    if terminal_hook.is_some() {
        let event_data = data_lines.join("\n");
        if terminal_tracker.observe(event_name, &event_data) {
            if let Some(hook) = terminal_hook.take() {
                hook().await;
            }
        }
    }
    if data_lines.is_empty() {
        return;
    }
    let joined_owned;
    let data: &str = if data_lines.len() == 1 {
        data_lines[0]
    } else {
        joined_owned = data_lines.join("\n");
        &joined_owned
    };
    if let Some(c) = collector {
        c.observe_data(event_name, data);
    }
    if data.trim() != "[DONE]" {
        let collected = match collector {
            Some(c) if c.should_collect(data) => match serde_json::from_str::<Value>(data) {
                Ok(json_value) => {
                    c.push(json_value).await;
                    true
                }
                Err(_) => false,
            },
            _ => false,
        };
        log::trace!(
            "[{tag}] <<< SSE data: bytes={}, usage_collected={collected} (content omitted)",
            data.len()
        );
    } else {
        log::debug!("[{tag}] <<< SSE: [DONE]");
    }
}

/// 创建带日志记录和超时控制的透传流
pub(crate) fn create_logged_passthrough_stream_with_terminal_hook(
    stream: impl Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static,
    tag: &'static str,
    usage_collector: Option<SseUsageCollector>,
    timeout_config: StreamingTimeoutConfig,
    connection_guard: Option<ActiveConnectionGuard>,
    terminal_hook: Option<crate::proxy::hyper_client::SuccessTerminalHook>,
) -> impl Stream<Item = Result<Bytes, std::io::Error>> + Send {
    create_logged_passthrough_stream_with_model_rewrite(
        stream,
        tag,
        usage_collector,
        timeout_config,
        connection_guard,
        terminal_hook,
        None,
    )
}

/// 创建带日志记录、超时控制及可选 Claude 响应 `model` 回写的透传流
pub(crate) fn create_logged_passthrough_stream_with_model_rewrite(
    stream: impl Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static,
    tag: &'static str,
    usage_collector: Option<SseUsageCollector>,
    timeout_config: StreamingTimeoutConfig,
    connection_guard: Option<ActiveConnectionGuard>,
    terminal_hook: Option<crate::proxy::hyper_client::SuccessTerminalHook>,
    force_response_model: Option<String>,
) -> impl Stream<Item = Result<Bytes, std::io::Error>> + Send {
    create_logged_passthrough_stream_with_max_pending_bytes(
        stream,
        tag,
        usage_collector,
        timeout_config,
        connection_guard,
        terminal_hook,
        force_response_model,
        MAX_PENDING_SSE_BYTES,
    )
}

#[allow(clippy::too_many_arguments)]
fn create_logged_passthrough_stream_with_max_pending_bytes(
    stream: impl Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static,
    tag: &'static str,
    usage_collector: Option<SseUsageCollector>,
    timeout_config: StreamingTimeoutConfig,
    connection_guard: Option<ActiveConnectionGuard>,
    terminal_hook: Option<crate::proxy::hyper_client::SuccessTerminalHook>,
    force_response_model: Option<String>,
    max_pending_sse_bytes: usize,
) -> impl Stream<Item = Result<Bytes, std::io::Error>> + Send {
    async_stream::stream! {
        // 活动连接计数随流一起活到最后一个字节（或客户端断开丢掉流）。
        let _conn_guard = connection_guard;
        let mut sse = SseBuffer::with_max_pending_bytes(max_pending_sse_bytes);
        let mut collector = usage_collector;
        let mut terminal_hook = terminal_hook;
        let mut terminal_tracker = SuccessTerminalTracker::default();
        let mut finish_guard = collector.clone().map(SseUsageFinishGuard::new);
        let force_model = force_response_model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("unknown"));
        let mut rewrite_active = force_model.is_some();
        let inspect_sse_events =
            collector.is_some() || terminal_hook.is_some() || log::log_enabled!(log::Level::Debug);
        let mut sse_overflow_warned = false;
        let mut is_first_chunk = true;

        // 超时配置
        let first_byte_timeout = if timeout_config.first_byte_timeout > 0 {
            Some(Duration::from_secs(timeout_config.first_byte_timeout))
        } else {
            None
        };
        let idle_timeout = if timeout_config.idle_timeout > 0 {
            Some(Duration::from_secs(timeout_config.idle_timeout))
        } else {
            None
        };

        tokio::pin!(stream);

        loop {
            // 选择超时时间：首字节超时或静默期超时
            let timeout_duration = if is_first_chunk {
                first_byte_timeout
            } else {
                idle_timeout
            };

            let chunk_result = match timeout_duration {
                Some(duration) => {
                    match tokio::time::timeout(duration, stream.next()).await {
                        Ok(Some(chunk)) => Some(chunk),
                        Ok(None) => None, // 流结束
                        Err(_) => {
                            // 超时
                            let timeout_type = if is_first_chunk { "首字节" } else { "静默期" };
                            log::error!("[{tag}] 流式响应{}超时 ({}秒)", timeout_type, duration.as_secs());
                            yield Err(std::io::Error::other(format!("流式响应{timeout_type}超时")));
                            break;
                        }
                    }
                }
                None => stream.next().await, // 无超时限制
            };

            match chunk_result {
                Some(Ok(bytes)) => {
                    if is_first_chunk {
                        log::debug!(
                            "[{tag}] 已接收上游流式首包: bytes={}",
                            bytes.len()
                        );
                    }
                    is_first_chunk = false;
                    if rewrite_active {
                        let client_model = force_model.as_deref().unwrap_or("");
                        // 仅在收到 `message_start` 前按完整 SSE event 边界缓冲改写，
                        // 处理完 `message_start` 后立即切回原生透传，避免阻塞后续单行心跳或
                        // 超大事件。
                        if let Err(e) = sse.try_push_bytes(&bytes) {
                            log::error!("[{tag}] SSE model rewrite buffer error: {e}");
                            yield Err(e);
                            break;
                        }
                        while let Some(block) = sse.next_block() {
                            let event_text = block.to_string();
                            inspect_sse_event_block(
                                tag,
                                &event_text,
                                &collector,
                                &mut terminal_hook,
                                &mut terminal_tracker,
                            )
                            .await;
                            let is_message_start =
                                super::sse::split_sse_lines(&event_text)
                                    .iter()
                                    .find_map(|line| strip_sse_field(line, "event"))
                                    == Some("message_start")
                                    || event_text.contains("\"message_start\"");
                            let mut out = super::model_mapper::rewrite_anthropic_sse_event_block(
                                &event_text,
                                client_model,
                            );
                            out.push_str("\n\n");
                            yield Ok(Bytes::from(out));
                            if is_message_start {
                                rewrite_active = false;
                                break;
                            }
                        }
                        if !rewrite_active {
                            let remainder = sse.take_pending_bytes();
                            if !remainder.is_empty() {
                                if inspect_sse_events {
                                    sse.push_bytes(&remainder);
                                    if sse.dropped_oversized_events() > 0 && !sse_overflow_warned {
                                        sse_overflow_warned = true;
                                        log::warn!(
                                            "[{tag}] SSE inspection buffer exceeded {max_pending_sse_bytes} bytes; skipping oversized event(s) and resuming at next delimiter"
                                        );
                                    }
                                    while let Some(block) = sse.next_block() {
                                        let event_text = block.to_string();
                                        inspect_sse_event_block(
                                            tag,
                                            &event_text,
                                            &collector,
                                            &mut terminal_hook,
                                            &mut terminal_tracker,
                                        )
                                        .await;
                                    }
                                }
                                yield Ok(Bytes::from(remainder));
                            }
                        }
                    } else {
                        if inspect_sse_events {
                            sse.push_bytes(&bytes);
                            if sse.dropped_oversized_events() > 0 && !sse_overflow_warned {
                                sse_overflow_warned = true;
                                log::warn!(
                                    "[{tag}] SSE inspection buffer exceeded {max_pending_sse_bytes} bytes; skipping oversized event(s) and resuming at next delimiter"
                                );
                            }

                            // 尝试解析并记录完整的 SSE 事件
                            while let Some(block) = sse.next_block() {
                                let event_text = block.to_string();
                                inspect_sse_event_block(
                                    tag,
                                    &event_text,
                                    &collector,
                                    &mut terminal_hook,
                                    &mut terminal_tracker,
                                )
                                .await;
                            }
                        }

                        yield Ok(bytes);
                    }
                }
                Some(Err(e)) => {
                    log::error!("[{tag}] 流错误: {e}");
                    yield Err(std::io::Error::other(e.to_string()));
                    break;
                }
                None => {
                    // The shared SSE parser also accepts a final event without a
                    // trailing blank line. Inspect this tail when rewriting models, when a
                    // protocol callback is present, or when collecting usage (Gemini puts
                    // usageMetadata in the last event); otherwise stay lazy.
                    if let Some(c) = collector.as_ref().filter(|_| sse.dropped_oversized_events() == 0) {
                        c.upstream_ended();
                    }
                    if rewrite_active || terminal_hook.is_some() || collector.is_some() {
                        let tail = sse.take_tail();
                        if !tail.trim().is_empty() {
                            // 回调在下面处理，这里只喂给用量收集器。
                            inspect_sse_event_block(
                                tag,
                                &tail,
                                &collector,
                                &mut None,
                                &mut terminal_tracker,
                            )
                            .await;
                            if terminal_hook.is_some() {
                                let tail_lines = super::sse::split_sse_lines(&tail);
                                let event_name = tail_lines
                                    .iter()
                                    .find_map(|line| strip_sse_field(line, "event"));
                                let event_data = tail_lines
                                    .iter()
                                    .filter_map(|line| strip_sse_field(line, "data"))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                if terminal_tracker.observe(event_name, &event_data)
                                    || (event_data.is_empty()
                                        && terminal_json_response_succeeded(tail.as_bytes()))
                                {
                                    if let Some(hook) = terminal_hook.take() {
                                        hook().await;
                                    }
                                }
                            }
                            if rewrite_active {
                                let client_model = force_model.as_deref().unwrap_or("");
                                let body = tail.trim_end_matches(['\r', '\n']);
                                let trailing = &tail[body.len()..];
                                let mut out =
                                    super::model_mapper::rewrite_anthropic_sse_event_block(
                                        body,
                                        client_model,
                                    );
                                out.push_str(trailing);
                                yield Ok(Bytes::from(out));
                            }
                        } else if rewrite_active && !tail.is_empty() {
                            yield Ok(Bytes::from(tail));
                        }
                    }
                    // Chat gateways can close cleanly after finish_reason without [DONE].
                    if terminal_tracker.chat_success && !terminal_tracker.failed {
                        if let Some(hook) = terminal_hook.take() {
                            hook().await;
                        }
                    }
                    // 流正常结束
                    break;
                }
            }
        }

        if let Some(c) = collector.take() {
            c.finish().await;
        }
        if let Some(guard) = &mut finish_guard {
            guard.disarm();
        }
    }
}

fn format_headers(headers: &HeaderMap) -> String {
    headers
        .iter()
        .map(|(key, value)| {
            let value_str = value.to_str().unwrap_or("<non-utf8>");
            format!("{key}={value_str}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_config::AppType;
    use crate::database::Database;
    use crate::error::AppError;
    use crate::provider::ProviderMeta;
    use crate::proxy::failover_switch::FailoverSwitchManager;
    use crate::proxy::provider_router::ProviderRouter;
    use crate::proxy::types::{ProxyConfig, ProxyStatus};
    use rust_decimal::Decimal;
    use std::collections::HashMap;
    use std::str::FromStr;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    #[tokio::test]
    async fn billing_multiplier_request_snapshot_survives_provider_change_and_delete(
    ) -> Result<(), AppError> {
        let db = Arc::new(Database::memory()?);
        seed_pricing(&db)?;
        insert_provider(
            &db,
            "snapshot",
            "claude",
            ProviderMeta {
                billing_multiplier: Some("0.5".into()),
                ..Default::default()
            },
        )?;
        let selected = db
            .get_provider_by_id("snapshot", &AppType::Claude)?
            .unwrap();
        let rates = crate::provider::billing_rates(&selected);
        let state = build_state(db.clone());
        for (index, mutation) in [
            "UPDATE providers SET meta='{}' WHERE id='snapshot'",
            "DELETE FROM providers WHERE id='snapshot'",
        ]
        .iter()
        .enumerate()
        {
            {
                let conn = crate::database::lock_conn!(db.conn);
                conn.execute(mutation, [])?;
            }
            log_usage_internal(
                &state,
                "snapshot",
                rates,
                SpeedTier::Standard,
                "claude",
                "resp-model",
                "resp-model",
                None,
                TokenUsage {
                    input_tokens: 1000000,
                    message_id: Some(format!("snapshot-{index}")),
                    ..Default::default()
                },
                1,
                None,
                index == 1,
                200,
                None,
                None,
                None,
            )
            .await;
        }
        let conn = crate::database::lock_conn!(db.conn);
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM proxy_request_logs WHERE provider_id='snapshot' AND cost_multiplier='0.5' AND CAST(total_cost_usd AS REAL)=0.5", [], |r| r.get(0))?;
        assert_eq!(rows, 2);
        Ok(())
    }

    #[test]
    fn sse_data_starts_output_skips_metadata_events() {
        // Common empty / keepalive / non-JSON payloads
        assert!(!sse_data_starts_output(Some("ping"), r#"{"type":"ping"}"#));
        assert!(!sse_data_starts_output(
            Some("keepalive"),
            r#"{"type":"keepalive"}"#
        ));
        assert!(!sse_data_starts_output(None, "[DONE]"));
        assert!(!sse_data_starts_output(None, "  "));
        assert!(!sse_data_starts_output(None, "not-json"));

        // Anthropic Messages API: skip lifecycle/empty shells, trigger on real content/thinking/tool starts
        assert!(!sse_data_starts_output(
            Some("message_start"),
            r#"{"type":"message_start","message":{"id":"msg_1","content":[]}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("content_block_start"),
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("content_block_delta"),
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":""}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("content_block_delta"),
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("message_delta"),
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":10}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("message_stop"),
            r#"{"type":"message_stop"}"#
        ));
        assert!(sse_data_starts_output(
            Some("content_block_delta"),
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#
        ));
        assert!(sse_data_starts_output(
            Some("content_block_delta"),
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}"#
        ));
        assert!(sse_data_starts_output(
            Some("content_block_delta"),
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"a\":"}}"#
        ));
        assert!(sse_data_starts_output(
            Some("content_block_start"),
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t1","name":"ls"}}"#
        ));
        assert!(sse_data_starts_output(
            Some("content_block_start"),
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#
        ));
        assert!(sse_data_starts_output(
            Some("content_block_start"),
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"redacted_thinking","data":"abc"}}"#
        ));

        // OpenAI Responses API: skip created/in_progress/message shell/content_part.added/completed
        assert!(!sse_data_starts_output(
            Some("response.created"),
            r#"{"type":"response.created"}"#
        ));
        assert!(!sse_data_starts_output(
            None,
            r#"{"type":"response.in_progress","response":{}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("response.output_item.added"),
            r#"{"type":"response.output_item.added","item":{"type":"message","role":"assistant","content":[]}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("response.content_part.added"),
            r#"{"type":"response.content_part.added","part":{"type":"output_text","text":""}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("response.output_text.delta"),
            r#"{"type":"response.output_text.delta","delta":""}"#
        ));
        assert!(!sse_data_starts_output(
            Some("response.completed"),
            r#"{"type":"response.completed","response":{"usage":{"output_tokens":5}}}"#
        ));
        assert!(!sse_data_starts_output(
            Some("response.failed"),
            r#"{"type":"response.failed","response":{"error":{"message":"boom"}}}"#
        ));
        assert!(sse_data_starts_output(
            Some("response.output_text.delta"),
            r#"{"type":"response.output_text.delta","delta":"hi"}"#
        ));
        assert!(sse_data_starts_output(
            Some("response.reasoning_text.delta"),
            r#"{"type":"response.reasoning_text.delta","delta":"step"}"#
        ));
        assert!(sse_data_starts_output(
            Some("response.reasoning.delta"),
            r#"{"type":"response.reasoning.delta","delta":"step"}"#
        ));
        assert!(sse_data_starts_output(
            Some("response.function_call_arguments.delta"),
            r#"{"type":"response.function_call_arguments.delta","delta":"{"}"#
        ));
        assert!(sse_data_starts_output(
            Some("response.output_item.added"),
            r#"{"type":"response.output_item.added","item":{"type":"reasoning","id":"rs_1"}}"#
        ));
        assert!(sse_data_starts_output(
            Some("response.output_item.added"),
            r#"{"type":"response.output_item.added","item":{"type":"function_call","id":"fc_1"}}"#
        ));

        // OpenAI Chat Completions API: skip empty choices / usage-only / empty delta chunks,
        // while keeping `delta.role` so hidden-reasoning models don't drop reasoning time (#9858).
        assert!(!sse_data_starts_output(
            None,
            r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":20}}"#
        ));
        assert!(!sse_data_starts_output(
            None,
            r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#
        ));
        assert!(sse_data_starts_output(
            None,
            r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":""}}]}"#
        ));
        assert!(sse_data_starts_output(
            None,
            r#"{"choices":[{"delta":{"content":"hi"}}]}"#
        ));
        assert!(sse_data_starts_output(
            None,
            r#"{"choices":[{"delta":{"reasoning_content":"think"}}]}"#
        ));
        assert!(sse_data_starts_output(
            None,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1"}]}}]}"#
        ));

        // Gemini API: skip empty candidates/parts/usage-only chunks, trigger on text or functionCall
        assert!(!sse_data_starts_output(
            None,
            r#"{"candidates":[{"content":{"parts":[]}}]}"#
        ));
        assert!(!sse_data_starts_output(
            None,
            r#"{"candidates":[{"content":{"parts":[{"text":""}]}}]}"#
        ));
        assert!(!sse_data_starts_output(
            None,
            r#"{"usageMetadata":{"promptTokenCount":10,"totalTokenCount":20}}"#
        ));
        assert!(sse_data_starts_output(
            None,
            r#"{"candidates":[{"content":{"parts":[{"text":"hi"}]}}]}"#
        ));
        assert!(sse_data_starts_output(
            None,
            r#"{"candidates":[{"content":{"parts":[{"thought":true,"text":"hmm"}]}}]}"#
        ));
        assert!(sse_data_starts_output(
            None,
            r#"{"candidates":[{"content":{"parts":[{"functionCall":{"name":"ls","args":{}}}]}}]}"#
        ));
    }

    /// 回归：Anthropic 流式响应在 `message_start` 后可能先经历模型思考/排队延迟才发出首个内容块，
    /// `first_token_ms` 必须落在首个真实内容事件上，不能提前记在 `message_start`。
    #[tokio::test]
    async fn first_token_ms_skips_anthropic_message_start_and_empty_text_block() {
        let start = std::time::Instant::now();
        let recorded = Arc::new(std::sync::Mutex::new(None));
        let recorded_in_cb = recorded.clone();
        let collector = SseUsageCollector::new(
            start,
            Some(super::super::handler_config::claude_stream_usage_event_filter),
            move |_events, first_token_ms| {
                *recorded_in_cb.lock().unwrap() =
                    Some((first_token_ms, start.elapsed().as_millis() as u64));
            },
        );

        let upstream = async_stream::stream! {
            yield Ok::<_, std::io::Error>(Bytes::from(
                "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"content\":[],\"usage\":{\"input_tokens\":10,\"output_tokens\":0}}}\n\n",
            ));
            yield Ok(Bytes::from(
                "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            ));
            tokio::time::sleep(Duration::from_millis(60)).await;
            yield Ok(Bytes::from(
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n\n",
            ));
            tokio::time::sleep(Duration::from_millis(60)).await;
            yield Ok(Bytes::from(
                "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":120}}\n\n",
            ));
        };
        let stream = create_logged_passthrough_stream_with_terminal_hook(
            upstream,
            "test",
            Some(collector),
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
        );
        futures::pin_mut!(stream);
        while stream.next().await.is_some() {}

        let (first_token_ms, latency_ms) = recorded.lock().unwrap().expect("collector finished");
        let first_token_ms = first_token_ms.expect("first output recorded");
        assert!(
            first_token_ms >= 50,
            "expected first_token_ms after message_start delay, got {first_token_ms}"
        );
        assert!(
            latency_ms >= first_token_ms + 50,
            "first_token_ms={first_token_ms}, latency_ms={latency_ms}"
        );
    }

    /// 隐藏推理的耗时：上游先发一个不带内容的开头，过 80ms 才开始吐正文。
    const HIDDEN_REASONING_MS: u64 = 80;

    /// 把（已经转换过的）流交给收集器跑完，返回记下的 first_token_ms。
    async fn first_token_through(
        stream: impl futures::Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static,
        converted_stream: bool,
    ) -> u64 {
        let start = std::time::Instant::now();
        let recorded = Arc::new(std::sync::Mutex::new(None));
        let recorded_in_cb = recorded.clone();
        let callback = move |_events, first_token_ms| {
            *recorded_in_cb.lock().unwrap() = Some(first_token_ms);
        };
        let collector = if converted_stream {
            SseUsageCollector::new_for_converted_stream(start, None, callback)
        } else {
            SseUsageCollector::new(start, None, callback)
        };
        let stream = create_logged_passthrough_stream_with_terminal_hook(
            stream,
            "test",
            Some(collector),
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
        );
        futures::pin_mut!(stream);
        while stream.next().await.is_some() {}
        let recorded = *recorded.lock().unwrap();
        recorded
            .expect("collector finished")
            .expect("first output recorded")
    }

    fn chat_hidden_reasoning_upstream(
    ) -> impl futures::Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static {
        async_stream::stream! {
            yield Ok::<_, std::io::Error>(Bytes::from(
                "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n",
            ));
            tokio::time::sleep(Duration::from_millis(HIDDEN_REASONING_MS)).await;
            yield Ok(Bytes::from(
                "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hello\"}}]}\n\n",
            ));
            yield Ok(Bytes::from(
                "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":300,\"completion_tokens_details\":{\"reasoning_tokens\":250}}}\n\n",
            ));
            yield Ok(Bytes::from("data: [DONE]\n\n"));
        }
    }

    /// 回归：Claude Code 接 OpenAI Chat 上游、隐藏推理时，转换层要等正文才合成内容帧。
    /// 按内容帧算首字会把推理时间扣出生成窗口（分子却含推理 token），转换流必须
    /// 从第一个非元数据事件算。
    #[tokio::test]
    async fn converted_chat_to_anthropic_keeps_hidden_reasoning_in_generation_window() {
        let converted = first_token_through(
            super::super::providers::streaming::create_anthropic_sse_stream(
                chat_hidden_reasoning_upstream(),
            ),
            true,
        )
        .await;
        assert!(
            converted < HIDDEN_REASONING_MS,
            "converted stream first_token_ms={converted}"
        );
        // 对照：同一条流按内容帧判，首字被推到正文开始
        let semantic = first_token_through(
            super::super::providers::streaming::create_anthropic_sse_stream(
                chat_hidden_reasoning_upstream(),
            ),
            false,
        )
        .await;
        assert!(
            semantic >= HIDDEN_REASONING_MS,
            "semantic first_token_ms={semantic}"
        );
    }

    /// 回归：Claude Code 接 OpenAI Responses 上游、推理条目不带 summary 时，转换层
    /// 只在推理结束后才开 thinking 块；首字同样要从第一个非元数据事件算。
    #[tokio::test]
    async fn converted_responses_to_anthropic_keeps_hidden_reasoning_in_generation_window() {
        let upstream = async_stream::stream! {
            yield Ok::<_, std::io::Error>(Bytes::from(
                "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\",\"model\":\"m\",\"status\":\"in_progress\",\"output\":[]}}\n\n",
            ));
            yield Ok(Bytes::from(
                "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"id\":\"rs_1\",\"type\":\"reasoning\",\"summary\":[]}}\n\n",
            ));
            tokio::time::sleep(Duration::from_millis(HIDDEN_REASONING_MS)).await;
            yield Ok(Bytes::from(
                "event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"id\":\"rs_1\",\"type\":\"reasoning\",\"summary\":[]}}\n\n",
            ));
            yield Ok(Bytes::from(
                "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[]}}\n\n",
            ));
            yield Ok(Bytes::from(
                "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"item_id\":\"msg_1\",\"output_index\":1,\"content_index\":0,\"delta\":\"hello\"}\n\n",
            ));
            yield Ok(Bytes::from(
                "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"model\":\"m\",\"status\":\"completed\",\"output\":[],\"usage\":{\"input_tokens\":10,\"output_tokens\":300,\"output_tokens_details\":{\"reasoning_tokens\":250}}}}\n\n",
            ));
        };
        let converted = first_token_through(
            super::super::providers::streaming_responses::create_anthropic_sse_stream_from_responses_with_web_search_options(
                upstream, None, None,
            ),
            true,
        )
        .await;
        assert!(
            converted < HIDDEN_REASONING_MS,
            "converted stream first_token_ms={converted}"
        );
    }

    /// 回归：上游 response.created 不带 usage 时，首个被 usage 过滤器收下的是
    /// 结尾的 completed；首 token 时间必须仍落在首个输出事件上。
    #[tokio::test]
    async fn first_token_ms_tracks_first_output_not_first_usage_event() {
        let start = std::time::Instant::now();
        let recorded = Arc::new(std::sync::Mutex::new(None));
        let recorded_in_cb = recorded.clone();
        let collector = SseUsageCollector::new(
            start,
            Some(super::super::handler_config::codex_stream_usage_event_filter),
            move |events, first_token_ms| {
                *recorded_in_cb.lock().unwrap() = Some((
                    events.len(),
                    first_token_ms,
                    start.elapsed().as_millis() as u64,
                ));
            },
        );

        let upstream = async_stream::stream! {
            yield Ok::<_, std::io::Error>(Bytes::from(
                "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{}}\n\n",
            ));
            tokio::time::sleep(Duration::from_millis(60)).await;
            yield Ok(Bytes::from(
                "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n",
            ));
            tokio::time::sleep(Duration::from_millis(60)).await;
            yield Ok(Bytes::from(
                "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":1,\"output_tokens\":2}}}\n\n",
            ));
        };
        let stream = create_logged_passthrough_stream_with_terminal_hook(
            upstream,
            "test",
            Some(collector),
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
        );
        futures::pin_mut!(stream);
        while stream.next().await.is_some() {}

        let (collected, first_token_ms, latency_ms) =
            recorded.lock().unwrap().expect("collector finished");
        assert_eq!(collected, 1, "only the completed event carries usage");
        let first_token_ms = first_token_ms.expect("first output recorded");
        assert!(first_token_ms >= 50, "first_token_ms={first_token_ms}");
        assert!(
            latency_ms >= first_token_ms + 50,
            "first_token_ms={first_token_ms}, latency_ms={latency_ms}"
        );
    }

    fn response_with_content_type(
        status: http::StatusCode,
        content_type: Option<&'static str>,
    ) -> ProxyResponse {
        let mut headers = HeaderMap::new();
        if let Some(content_type) = content_type {
            headers.insert("content-type", content_type.parse().unwrap());
        }
        ProxyResponse::buffered(status, headers, Bytes::new())
    }

    #[test]
    fn stream_request_without_content_type_is_treated_as_sse() {
        // chatgpt.com 的 Codex Responses 回包不带 Content-Type。
        let response = response_with_content_type(http::StatusCode::OK, None);
        assert!(is_sse_response(&response, true));
        assert!(!is_sse_response(&response, false));
    }

    #[test]
    fn declared_content_type_wins_over_stream_flag() {
        let sse = response_with_content_type(
            http::StatusCode::OK,
            Some("text/event-stream;charset=utf-8"),
        );
        assert!(is_sse_response(&sse, false));

        // 网关忽略 stream: true 时回的 JSON（无论标成什么）仍按整包解析用量。
        for content_type in ["application/json", "text/plain"] {
            let response = response_with_content_type(http::StatusCode::OK, Some(content_type));
            assert!(!is_sse_response(&response, true), "{content_type}");
        }
    }

    #[test]
    fn stream_request_error_without_content_type_stays_buffered() {
        let response = response_with_content_type(http::StatusCode::BAD_REQUEST, None);
        assert!(!is_sse_response(&response, true));
    }

    #[test]
    fn test_strip_sse_field_accepts_optional_space() {
        assert_eq!(
            super::strip_sse_field("data: {\"ok\":true}", "data"),
            Some("{\"ok\":true}")
        );
        assert_eq!(
            super::strip_sse_field("data:{\"ok\":true}", "data"),
            Some("{\"ok\":true}")
        );
        assert_eq!(
            super::strip_sse_field("event: message_start", "event"),
            Some("message_start")
        );
        assert_eq!(
            super::strip_sse_field("event:message_start", "event"),
            Some("message_start")
        );
        assert_eq!(super::strip_sse_field("id:1", "data"), None);
    }

    fn build_state(db: Arc<Database>) -> ProxyState {
        ProxyState {
            db: db.clone(),
            config: Arc::new(RwLock::new(ProxyConfig::default())),
            status: Arc::new(RwLock::new(ProxyStatus::default())),
            start_time: Arc::new(RwLock::new(None)),
            current_providers: Arc::new(RwLock::new(HashMap::new())),
            provider_router: Arc::new(ProviderRouter::new(db.clone())),
            copilot_auth_state: Arc::new(RwLock::new(
                crate::proxy::providers::copilot_auth::CopilotAuthManager::new(
                    crate::config::get_app_config_dir(),
                ),
            )),
            codex_oauth_state: Arc::new(RwLock::new(
                crate::proxy::providers::codex_oauth_auth::CodexOAuthManager::new(
                    crate::config::get_app_config_dir(),
                ),
            )),
            xai_oauth_state: Arc::new(RwLock::new(
                crate::proxy::providers::xai_oauth_auth::XaiOAuthManager::new(
                    crate::config::get_app_config_dir(),
                ),
            )),
            failover_manager: Arc::new(FailoverSwitchManager::new(db)),
            gemini_shadow: Arc::new(
                crate::proxy::providers::gemini_shadow::GeminiShadowStore::default(),
            ),
            copilot_auto_sessions: Arc::new(
                crate::proxy::copilot_auto_session::AutoSessionManager::default(),
            ),
        }
    }

    fn seed_pricing(db: &Database) -> Result<(), AppError> {
        let conn = crate::database::lock_conn!(db.conn);
        conn.execute(
            "INSERT OR REPLACE INTO model_pricing (model_id, display_name, input_cost_per_million, output_cost_per_million)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["resp-model", "Resp Model", "1.0", "0"],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        conn.execute(
            "INSERT OR REPLACE INTO model_pricing (model_id, display_name, input_cost_per_million, output_cost_per_million)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["req-model", "Req Model", "2.0", "0"],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    fn insert_provider(
        db: &Database,
        id: &str,
        app_type: &str,
        meta: ProviderMeta,
    ) -> Result<(), AppError> {
        let meta_json =
            serde_json::to_string(&meta).map_err(|e| AppError::Database(e.to_string()))?;
        let conn = crate::database::lock_conn!(db.conn);
        conn.execute(
            "INSERT INTO providers (id, app_type, name, settings_config, meta)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![id, app_type, "Test Provider", "{}", meta_json],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    #[tokio::test]
    async fn test_log_usage_ignores_legacy_provider_pricing_overrides() -> Result<(), AppError> {
        let db = Arc::new(Database::memory()?);
        let app_type = "claude";

        {
            let conn = crate::database::lock_conn!(db.conn);
            conn.execute(
                "UPDATE proxy_config SET default_cost_multiplier = '1.5' WHERE app_type = ?1",
                [app_type],
            )
            .unwrap();
        }
        db.set_pricing_model_source(&AppType::Claude, "response")
            .await?;
        seed_pricing(&db)?;

        let mut meta = ProviderMeta::default();
        meta.cost_multiplier = Some("2".to_string());
        meta.pricing_model_source = Some("request".to_string());
        insert_provider(&db, "provider-1", app_type, meta)?;

        let state = build_state(db.clone());
        let usage = TokenUsage {
            input_tokens: 1_000_000,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            cache_creation_1h_tokens: 0,
            model: None,
            message_id: None,
        };

        log_usage_internal(
            &state,
            "provider-1",
            Decimal::ONE.into(),
            SpeedTier::Standard,
            app_type,
            "resp-model",
            "req-model",
            None,
            usage,
            10,
            None,
            false,
            200,
            None,
            None,
            None,
        )
        .await;

        let conn = crate::database::lock_conn!(db.conn);
        let (model, request_model, total_cost, cost_multiplier): (String, String, String, String) =
            conn.query_row(
                "SELECT model, request_model, total_cost_usd, cost_multiplier
                 FROM proxy_request_logs WHERE provider_id = ?1",
                ["provider-1"],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .map_err(|e| AppError::Database(e.to_string()))?;

        assert_eq!(model, "resp-model");
        assert_eq!(request_model, "req-model");
        assert_eq!(Decimal::from_str(&cost_multiplier).unwrap(), Decimal::ONE);
        assert_eq!(Decimal::from_str(&total_cost).unwrap(), Decimal::ONE);
        Ok(())
    }

    /// Antigravity 的非流式请求只记能和会话日志对上 ID 的成功请求（genai 的 `labels`），而且
    /// 要有 Token；别的留给会话导入，免得记两遍或把会话里的那一步挡掉。
    #[tokio::test]
    async fn agy_non_stream_usage_is_logged_only_under_the_session_log_id() -> Result<(), AppError>
    {
        let db = Arc::new(Database::memory()?);
        let state = build_state(db.clone());
        let usage = TokenUsage {
            input_tokens: 10,
            output_tokens: 2,
            ..Default::default()
        };
        for (id, usage) in [
            (None, usage.clone()),
            (Some("agy:s:2"), TokenUsage::default()),
            (Some("agy:s:4"), usage),
        ] {
            log_usage_internal(
                &state,
                "packy",
                rust_decimal::Decimal::ONE.into(),
                SpeedTier::Standard,
                "agy",
                "gemini-4-argon",
                "gemini-4-argon",
                None,
                usage,
                10,
                None,
                false,
                200,
                Some("session".into()),
                id.map(str::to_string),
                None,
            )
            .await;
        }
        let conn = crate::database::lock_conn!(db.conn);
        let ids: Vec<String> = conn
            .prepare("SELECT request_id FROM proxy_request_logs")
            .and_then(|mut stmt| {
                stmt.query_map([], |row| row.get(0))?
                    .collect::<Result<_, _>>()
            })
            .map_err(|e| AppError::Database(e.to_string()))?;
        assert_eq!(ids, ["agy:s:4"]);
        Ok(())
    }

    #[tokio::test]
    async fn test_log_usage_falls_back_to_global_defaults() -> Result<(), AppError> {
        let db = Arc::new(Database::memory()?);
        let app_type = "claude";

        {
            let conn = crate::database::lock_conn!(db.conn);
            conn.execute(
                "UPDATE proxy_config SET default_cost_multiplier = '1.5' WHERE app_type = ?1",
                [app_type],
            )
            .unwrap();
        }
        db.set_pricing_model_source(&AppType::Claude, "response")
            .await?;
        seed_pricing(&db)?;

        let meta = ProviderMeta::default();
        insert_provider(&db, "provider-2", app_type, meta)?;

        let state = build_state(db.clone());
        let usage = TokenUsage {
            input_tokens: 1_000_000,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            cache_creation_1h_tokens: 0,
            model: None,
            message_id: None,
        };

        log_usage_internal(
            &state,
            "provider-2",
            Decimal::ONE.into(),
            SpeedTier::Standard,
            app_type,
            "resp-model",
            "req-model",
            None,
            usage,
            10,
            None,
            false,
            200,
            None,
            None,
            None,
        )
        .await;

        let conn = crate::database::lock_conn!(db.conn);
        let (total_cost, cost_multiplier): (String, String) = conn
            .query_row(
                "SELECT total_cost_usd, cost_multiplier
                 FROM proxy_request_logs WHERE provider_id = ?1",
                ["provider-2"],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| AppError::Database(e.to_string()))?;

        assert_eq!(Decimal::from_str(&cost_multiplier).unwrap(), Decimal::ONE);
        assert_eq!(Decimal::from_str(&total_cost).unwrap(), Decimal::ONE);
        Ok(())
    }

    // #7818 回归闸门：使用量写入必须离开异步执行器线程。
    // Database 全局只有单把 std::sync::Mutex<Connection>，先让专用线程占住
    // 这把锁模拟慢盘/竞争。修复前，log_usage_internal 会在当前 tokio worker
    // 上同步等锁，单线程（current_thread）运行时被整个卡死，下方的心跳
    // sleep 只能在锁释放（约 500ms）后才会醒来；修复后写入走阻塞线程池，
    // sleep 照常在 100ms 触发。
    #[tokio::test]
    async fn log_usage_write_does_not_block_the_async_runtime() -> Result<(), AppError> {
        use std::thread;
        use std::time::{Duration, Instant};

        let db = Arc::new(Database::memory()?);
        let app_type = "claude";

        db.set_pricing_model_source(&AppType::Claude, "response")
            .await?;
        seed_pricing(&db)?;
        insert_provider(&db, "provider-busy", app_type, ProviderMeta::default())?;

        let state = build_state(db.clone());
        let usage = TokenUsage {
            input_tokens: 1_000_000,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            cache_creation_1h_tokens: 0,
            model: None,
            message_id: None,
        };

        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let blocker_db = db.clone();
        let blocker = thread::spawn(move || {
            let _guard = blocker_db.conn.lock().expect("占锁失败");
            locked_tx.send(()).expect("通知占锁失败");
            // 无论被测代码走哪条路径都定时释放，测试不会挂死
            thread::sleep(Duration::from_millis(500));
        });
        locked_rx.recv().expect("接收占锁通知失败");

        let writer = tokio::spawn(async move {
            log_usage_internal(
                &state,
                "provider-busy",
                Decimal::ONE.into(),
                SpeedTier::Standard,
                app_type,
                "resp-model",
                "req-model",
                None,
                usage,
                10,
                None,
                false,
                200,
                None,
                None,
                None,
            )
            .await;
        });

        let start = Instant::now();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let heartbeat = start.elapsed();
        blocker.join().expect("占锁线程 panic");
        writer.await.expect("使用量写入任务 panic");

        assert!(
            heartbeat < Duration::from_millis(300),
            "使用量写入阻塞了异步执行器 {heartbeat:?}（应移到阻塞线程池执行）"
        );

        // 锁释放后记录最终仍要落库
        let conn = crate::database::lock_conn!(db.conn);
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM proxy_request_logs WHERE provider_id = ?1",
                ["provider-busy"],
                |row| row.get(0),
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        assert_eq!(count, 1);
        Ok(())
    }

    async fn agy_context(state: &ProxyState) -> RequestContext {
        use crate::mode::stack::StackTarget;
        use crate::provider::Provider;
        let target = StackTarget {
            provider: Provider::with_id("p".into(), "P".into(), serde_json::json!({}), None),
            upstream_model: "gemini".into(),
            original_model: "gemini".into(),
        };
        RequestContext::new_with_stack(
            state,
            &Value::Null,
            &HeaderMap::new(),
            AppType::Agy,
            "Antigravity",
            "agy",
            Some(target),
        )
        .await
        .unwrap()
    }

    async fn wait_for_request_log(
        db: &Database,
        id: &str,
    ) -> crate::services::usage_stats::RequestLogDetail {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(row) = db.get_request_detail(id).unwrap() {
                    break row;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("missing stream log {id}"))
    }

    #[tokio::test]
    async fn agy_gemini_stream_logs_inner_error_without_changing_the_wire() {
        use crate::proxy::handler_config::GEMINI_PARSER_CONFIG;
        let db = Arc::new(Database::memory().unwrap());
        let state = build_state(db.clone());
        let mut ctx = agy_context(&state).await;
        let thought = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"private\"}]}}]}\n\n";
        let error = "data: {\"error\":{\"code\":429,\"status\":\"RESOURCE_EXHAUSTED\",\"message\":\"private\"}}\n\n";
        let usage =
            "data: {\"usageMetadata\":{\"promptTokenCount\":10,\"totalTokenCount\":13}}\n\n";
        let stop = "data: {\"candidates\":[{\"finishReason\":\"STOP\"}]}\n\n";
        let early = Some("HTTP 200 / SSE ended without finishReason");
        for (step, tail, status, input, reason) in [
            (1, error.to_owned(), 429, 0, Some("HTTP 200 / SSE 429")),
            (
                3,
                format!("{usage}{error}"),
                429,
                10,
                Some("HTTP 200 / SSE 429"),
            ),
            (5, format!("{stop}{usage}"), 200, 10, None),
            (7, stop.to_owned(), 200, 0, None),
            (9, usage.to_owned(), 502, 10, early),
            (11, String::new(), 502, 0, early),
        ] {
            let id = format!("agy:s:{step}");
            ctx.usage_request_id = Some(id.clone());
            let wire = format!("{thought}{tail}");
            let chunks = wire
                .as_bytes()
                .chunks(17)
                .map(|c| Ok(Bytes::copy_from_slice(c)))
                .collect::<Vec<_>>();
            let response = ProxyResponse::streamed(
                http::StatusCode::OK,
                HeaderMap::new(),
                futures::stream::iter(chunks),
            );
            let response =
                handle_streaming(response, &ctx, &state, &GEMINI_PARSER_CONFIG, None).await;
            assert_eq!(response.status(), 200);
            let bytes = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            assert_eq!(bytes.as_ref(), wire.as_bytes());
            let row = wait_for_request_log(&db, &id).await;
            assert_eq!((row.status_code, row.input_tokens), (status, input));
            assert_eq!(row.error_message.as_deref(), reason);
        }

        // 客户端在思考中途断开，不算上游提前关闭。
        ctx.usage_request_id = Some("agy:s:13".into());
        let endless = futures::stream::iter([Ok(Bytes::from(thought))])
            .chain(futures::stream::pending::<Result<Bytes, std::io::Error>>());
        let response = ProxyResponse::streamed(http::StatusCode::OK, HeaderMap::new(), endless);
        let response = handle_streaming(response, &ctx, &state, &GEMINI_PARSER_CONFIG, None).await;
        let mut body = response.into_body().into_data_stream();
        body.next().await.unwrap().unwrap();
        drop(body);
        let row = wait_for_request_log(&db, "agy:s:13").await;
        assert_eq!((row.status_code, row.error_message), (200, None));
    }

    /// hyper stops reading a body once Content-Length bytes are written, so this has to go
    /// over a real connection: draining the body in-process always reaches its end.
    #[tokio::test]
    async fn stream_with_upstream_content_length_is_still_read_to_its_end() {
        use crate::proxy::handler_config::GEMINI_PARSER_CONFIG;
        let db = Arc::new(Database::memory().unwrap());
        let state = build_state(db.clone());
        let mut ctx = agy_context(&state).await;
        let thought =
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"t\"}]}}]}\n\n";
        // The last event has no trailing blank line.
        let unterminated = "data: {\"candidates\":[{\"finishReason\":\"STOP\"}]}\n\ndata: {\"usageMetadata\":{\"promptTokenCount\":10,\"totalTokenCount\":13}}";
        for (id, wire, status, input) in [
            ("agy:s:1", thought, 502, 0),
            ("agy:s:3", "", 200, 0),
            ("agy:s:5", unterminated, 200, 10),
        ] {
            ctx.usage_request_id = Some(id.into());
            let mut headers = HeaderMap::new();
            headers.insert("content-type", "text/event-stream".parse().unwrap());
            headers.insert("content-length", wire.len().into());
            let upstream = ProxyResponse::streamed(
                http::StatusCode::OK,
                headers,
                futures::stream::iter([Ok(Bytes::from(wire))]),
            );
            let response =
                handle_streaming(upstream, &ctx, &state, &GEMINI_PARSER_CONFIG, None).await;

            let reply = Arc::new(std::sync::Mutex::new(Some(response)));
            let app = axum::Router::new().fallback(move || {
                let response = reply.lock().unwrap().take().unwrap();
                async move { response }
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let received = client.get(url).send().await.unwrap();
            assert_eq!(received.status(), 200);
            assert_eq!(received.headers()["content-type"], "text/event-stream");
            assert_eq!(received.text().await.unwrap(), wire);

            let row = wait_for_request_log(&db, id).await;
            assert_eq!((row.status_code, row.input_tokens), (status, input), "{id}");
            server.abort();
        }
    }

    /// Gemini `alt=sse` 流式响应（Antigravity 等 Gemini 客户端）经透传流后，
    /// 尾 chunk 的 usageMetadata 必须能被收集并解析成 token usage。
    #[tokio::test]
    async fn gemini_sse_stream_feeds_collector_and_parses_usage() {
        use crate::proxy::handler_config::GEMINI_PARSER_CONFIG;
        use crate::proxy::usage::parser::TokenUsage;
        use futures::StreamExt;

        let sse_body = concat!(
            "data: {\"responseId\":\"resp_1\",\"modelVersion\":\"gemini-3.8-flash\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"he\"}]}}]}\n\n",
            "data: {\"responseId\":\"resp_1\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"llo\"}]}}]}\n\n",
            "data: {\"responseId\":\"resp_1\",\"candidates\":[],\"usageMetadata\":{\"promptTokenCount\":258,\"totalTokenCount\":277,\"cachedContentTokenCount\":160}}\n\n",
        );

        let collected = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collector = SseUsageCollector::new(
            std::time::Instant::now(),
            GEMINI_PARSER_CONFIG.stream_event_filter,
            {
                let collected = collected.clone();
                move |events, _| {
                    *collected.lock().unwrap() = events;
                }
            },
        );

        let stream = futures::stream::iter(vec![Ok::<_, std::io::Error>(
            sse_body.as_bytes().to_vec().into(),
        )]);
        let passthrough = create_logged_passthrough_stream_with_terminal_hook(
            stream,
            "test",
            Some(collector),
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
        );
        futures::pin_mut!(passthrough);
        while let Some(chunk) = passthrough.next().await {
            chunk.expect("passthrough chunk");
        }

        let events = collected.lock().unwrap().clone();
        assert_eq!(
            events.len(),
            2,
            "含 modelVersion 的首 chunk 与含 usageMetadata 的尾 chunk 都应被收集: {events:?}"
        );
        let usage =
            TokenUsage::from_gemini_stream_chunks(&events).expect("Gemini 流式 usage 应可解析");
        assert_eq!(usage.input_tokens, 258);
        assert_eq!(usage.output_tokens, 19);
        assert_eq!(usage.cache_read_tokens, 160);
        assert_eq!(usage.model.as_deref(), Some("gemini-3.8-flash"));
        assert_eq!(usage.message_id.as_deref(), Some("resp_1"));
    }

    #[tokio::test]
    async fn sse_usage_collector_bounds_events_and_preserves_head_and_tail() {
        let collected = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collector = SseUsageCollector::new(std::time::Instant::now(), None, {
            let collected = collected.clone();
            move |events, _| {
                *collected.lock().unwrap() = events;
            }
        });

        let total = 1200usize;
        collector
            .push(serde_json::json!({
                "type": "message_start",
                "index": 0,
                "message": {
                    "id": "msg_1",
                    "model": "claude-sonnet-4-5",
                    "usage": { "input_tokens": 123 }
                }
            }))
            .await;
        for i in 1..(total - 1) {
            collector
                .push(serde_json::json!({
                    "type": "content_block_delta",
                    "index": i
                }))
                .await;
        }
        collector
            .push(serde_json::json!({
                "type": "message_delta",
                "index": total - 1,
                "usage": { "output_tokens": 45 }
            }))
            .await;

        collector.finish().await;

        let events = collected.lock().unwrap().clone();
        assert_eq!(events.len(), MAX_HEAD_USAGE_EVENTS + MAX_TAIL_USAGE_EVENTS);
        let retained_indices: Vec<usize> = events
            .iter()
            .map(|e| e["index"].as_u64().unwrap() as usize)
            .collect();
        let expected_head: Vec<usize> = (0..MAX_HEAD_USAGE_EVENTS).collect();
        let expected_tail: Vec<usize> = ((total - MAX_TAIL_USAGE_EVENTS)..total).collect();
        assert_eq!(&retained_indices[..MAX_HEAD_USAGE_EVENTS], expected_head);
        assert_eq!(&retained_indices[MAX_HEAD_USAGE_EVENTS..], expected_tail);

        let usage = TokenUsage::from_claude_stream_events(&events).expect("usage parsed");
        assert_eq!(usage.input_tokens, 123);
        assert_eq!(usage.output_tokens, 45);
        assert_eq!(usage.model.as_deref(), Some("claude-sonnet-4-5"));
        assert_eq!(usage.message_id.as_deref(), Some("msg_1"));
    }

    #[tokio::test]
    async fn logged_passthrough_stream_keeps_client_bytes_and_resumes_after_overflow() {
        let head = Bytes::from("data: {\"type\":\"message_start\"}\n\n");
        let blob = "a".repeat(2048);
        let giant_event = Bytes::from(format!("data: {{\"blob\":\"{blob}\"}}\n\n"));
        let tail = Bytes::from("data: {\"type\":\"message_delta\"}\n\n");
        let done = Bytes::from("data: [DONE]\n\n");
        let expected_len = head.len() + giant_event.len() + tail.len() + done.len();

        let collected = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collector = SseUsageCollector::new(std::time::Instant::now(), None, {
            let collected = collected.clone();
            move |events, _| {
                *collected.lock().unwrap() = events;
            }
        });

        let upstream = futures::stream::iter(vec![
            Ok::<_, std::io::Error>(head),
            Ok(giant_event),
            Ok(tail),
            Ok(done),
        ]);
        let passthrough = create_logged_passthrough_stream_with_max_pending_bytes(
            upstream,
            "test",
            Some(collector),
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
            None,
            1024,
        );
        futures::pin_mut!(passthrough);
        let mut client_bytes = 0usize;
        while let Some(chunk) = passthrough.next().await {
            client_bytes += chunk.expect("client passthrough chunk").len();
        }

        assert_eq!(client_bytes, expected_len);
        let events = collected.lock().unwrap().clone();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["type"], "message_start");
        assert_eq!(events[1]["type"], "message_delta");
    }

    #[tokio::test]
    async fn logged_passthrough_stream_collects_large_image_generation_completed_usage() {
        use crate::proxy::handler_config::codex_stream_usage_event_filter;

        let b64_image = "A".repeat(5 * 1024 * 1024);
        let mut payload = String::with_capacity(5 * 1024 * 1024 + 256);
        payload.push_str("event: image_generation.completed\n");
        payload.push_str("data: {\"type\":\"image_generation.completed\",\"b64_json\":\"");
        payload.push_str(&b64_image);
        payload.push_str("\",\"usage\":{\"input_tokens\":120,\"output_tokens\":450}}\n\n");
        let expected_len = payload.len();
        let chunks: Vec<Result<Bytes, std::io::Error>> = payload
            .as_bytes()
            .chunks(64 * 1024)
            .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
            .collect();

        let collected = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collector = SseUsageCollector::new(
            std::time::Instant::now(),
            Some(codex_stream_usage_event_filter),
            {
                let collected = collected.clone();
                move |events, _| {
                    *collected.lock().unwrap() = events;
                }
            },
        );

        let passthrough = create_logged_passthrough_stream_with_terminal_hook(
            futures::stream::iter(chunks),
            "test",
            Some(collector),
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
        );
        futures::pin_mut!(passthrough);
        let mut client_bytes = 0usize;
        while let Some(chunk) = passthrough.next().await {
            client_bytes += chunk.expect("client passthrough chunk").len();
        }

        assert_eq!(client_bytes, expected_len);
        let events = collected.lock().unwrap().clone();
        assert_eq!(events.len(), 1);
        let usage = TokenUsage::from_codex_stream_events_auto(&events).expect("usage parsed");
        assert_eq!(usage.input_tokens, 120);
        assert_eq!(usage.output_tokens, 450);
    }

    #[tokio::test]
    async fn logged_passthrough_stream_rewrites_claude_model_after_usage_collection() {
        let sse = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"grok-4.5-build-free\",\"content\":[],\"usage\":{\"input_tokens\":100,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\",\"signature\":\"sig_keep\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":25}}\n\n",
        );
        // 故意按小字节切分，验证跨 chunk 半包 JSON 能正确重组与改写
        let chunks: Vec<Result<Bytes, std::io::Error>> = sse
            .as_bytes()
            .chunks(19)
            .map(|c| Ok(Bytes::copy_from_slice(c)))
            .collect();

        let collected = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collector = SseUsageCollector::new(
            std::time::Instant::now(),
            Some(crate::proxy::handler_config::claude_stream_usage_event_filter),
            {
                let collected = collected.clone();
                move |events, _| {
                    *collected.lock().unwrap() = events;
                }
            },
        );

        let stream = create_logged_passthrough_stream_with_model_rewrite(
            futures::stream::iter(chunks),
            "Claude",
            Some(collector),
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
            Some("claude-fable-5".to_string()),
        );
        futures::pin_mut!(stream);
        let mut out = Vec::new();
        while let Some(chunk) = stream.next().await {
            out.extend_from_slice(&chunk.expect("rewritten SSE chunk"));
        }
        let emitted = String::from_utf8(out).expect("valid utf8 SSE");

        // 客户端收到的是改写后的 client request model，且 thinking/signature 完整保留
        assert!(emitted.contains("\"model\":\"claude-fable-5\""));
        assert!(!emitted.contains("grok-4.5-build-free"));
        assert!(emitted.contains("\"signature\":\"sig_keep\""));

        // usage 收集器看到的仍是上游真实 model，计费与日志不受改写影响
        let events = collected.lock().unwrap().clone();
        let usage = TokenUsage::from_claude_stream_events(&events).expect("usage parsed");
        assert_eq!(usage.model.as_deref(), Some("grok-4.5-build-free"));
        assert_eq!(usage.input_tokens, 100);
        assert_eq!(usage.output_tokens, 25);
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn codex_proxy_bills_reported_tier_before_request_for_json_and_sse() {
        use crate::mode::stack::StackTarget;
        use crate::provider::Provider;
        use crate::proxy::handler_config::CODEX_PARSER_CONFIG;
        use http_body_util::BodyExt;
        use serde_json::json;

        let _home = crate::test_support::TestHome::new();
        let model = "gpt-6.3-astra";
        for (stream, requested, reported, factor) in [
            (false, "priority", Some("default"), 1.0),
            (true, "default", Some("priority"), 2.0),
            (true, "priority", None, 2.0),
        ] {
            let db = Arc::new(Database::memory().unwrap());
            let state = build_state(db.clone());
            state.config.write().await.enable_logging = true;
            let request = json!({"model":model,"stream":stream,"service_tier":requested});
            let ctx = RequestContext::new_with_stack(
                &state,
                &request,
                &HeaderMap::new(),
                AppType::Codex,
                "Codex",
                "codex",
                Some(StackTarget {
                    provider: Provider::with_id("p1".into(), "P1".into(), json!({}), None),
                    upstream_model: model.into(),
                    original_model: model.into(),
                }),
            )
            .await
            .unwrap();
            let mut response = json!({"model":model,"usage":{"input_tokens":272001,
                "input_tokens_details":{"cached_tokens":272000},"output_tokens":10,"total_tokens":272011}});
            if let Some(tier) = reported {
                response["service_tier"] = json!(tier);
            }
            let mut headers = HeaderMap::new();
            if stream {
                let event = json!({"type":"response.completed","response":response});
                headers.insert("content-type", "text/event-stream".parse().unwrap());
                let upstream = ProxyResponse::buffered(
                    http::StatusCode::OK,
                    headers,
                    Bytes::from(format!("data: {event}\n\ndata: [DONE]\n\n")),
                );
                let result =
                    handle_streaming(upstream, &ctx, &state, &CODEX_PARSER_CONFIG, None).await;
                result.into_body().collect().await.unwrap();
            } else {
                headers.insert("content-type", "application/json".parse().unwrap());
                let upstream = ProxyResponse::buffered(
                    http::StatusCode::OK,
                    headers,
                    Bytes::from(response.to_string()),
                );
                handle_non_streaming(upstream, &ctx, &state, &CODEX_PARSER_CONFIG, None)
                    .await
                    .unwrap();
            }
            let (multiplier, cost): (f64, f64) =
                tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        let row = db.conn.lock().unwrap().query_row(
                            "SELECT CAST(cost_multiplier AS REAL), CAST(total_cost_usd AS REAL)
                             FROM proxy_request_logs",
                            [],
                            |row| Ok((row.get(0)?, row.get(1)?)),
                        );
                        if let Ok(row) = row {
                            break row;
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .unwrap();
            assert_eq!(multiplier, factor);
            assert!((cost - 0.218216 * factor).abs() < 1e-9, "{cost}");
        }
    }

    #[tokio::test]
    async fn handle_streaming_strips_content_length_on_rewrite_and_skips_encoded_stream() {
        use crate::app_config::AppType;
        use crate::database::Database;
        use crate::mode::stack::StackTarget;
        use crate::provider::Provider;
        use crate::proxy::handler_context::RequestContext;
        use crate::proxy::server::ProxyState;
        use http_body_util::BodyExt;

        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        state.config.write().await.enable_logging = false;
        let request = serde_json::json!({ "model": "claude-fable-5", "stream": true });
        let ctx = RequestContext::new_with_stack(
            &state,
            &request,
            &HeaderMap::new(),
            AppType::Claude,
            "Claude",
            "claude",
            Some(StackTarget {
                provider: Provider::with_id("p1".into(), "P1".into(), serde_json::json!({}), None),
                upstream_model: "grok-4.5-build-free".into(),
                original_model: "claude-fable-5".into(),
            }),
        )
        .await
        .unwrap();

        let sse = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m1\",\"model\":\"grok-4.5-build-free\",\"role\":\"assistant\",\"content\":[]}}\n\n";
        let mut headers = HeaderMap::new();
        headers.insert("content-type", "text/event-stream".parse().unwrap());
        headers.insert("content-length", sse.len().to_string().parse().unwrap());
        let resp = handle_streaming(
            ProxyResponse::buffered(http::StatusCode::OK, headers, Bytes::from(sse)),
            &ctx,
            &state,
            &crate::proxy::handler_config::CLAUDE_PARSER_CONFIG,
            None,
        )
        .await;
        assert!(resp.headers().get("content-length").is_none());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(text.contains("\"model\":\"claude-fable-5\""));
        assert!(!text.contains("grok-4.5-build-free"));

        // 压缩流（带 content-encoding）跳过改写，原样透传字节与头
        let raw_encoded = Bytes::from_static(b"\x1f\x8b\x08\x00fake-gzip-bytes");
        let mut encoded_headers = HeaderMap::new();
        encoded_headers.insert("content-type", "text/event-stream".parse().unwrap());
        encoded_headers.insert("content-encoding", "gzip".parse().unwrap());
        let encoded_resp = handle_streaming(
            ProxyResponse::buffered(http::StatusCode::OK, encoded_headers, raw_encoded.clone()),
            &ctx,
            &state,
            &crate::proxy::handler_config::CLAUDE_PARSER_CONFIG,
            None,
        )
        .await;
        assert_eq!(encoded_resp.headers()["content-encoding"], "gzip");
        let encoded_out = encoded_resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(encoded_out, raw_encoded);
    }

    #[tokio::test]
    async fn handle_non_streaming_rewrites_claude_model_and_strips_content_length() {
        use crate::app_config::AppType;
        use crate::database::Database;
        use crate::mode::stack::StackTarget;
        use crate::provider::Provider;
        use crate::proxy::handler_context::RequestContext;
        use crate::proxy::server::ProxyState;
        use http_body_util::BodyExt;

        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        state.config.write().await.enable_logging = false;
        let request = serde_json::json!({ "model": "claude-fable-5", "stream": false });
        let ctx = RequestContext::new_with_stack(
            &state,
            &request,
            &HeaderMap::new(),
            AppType::Claude,
            "Claude",
            "claude",
            Some(StackTarget {
                provider: Provider::with_id("p1".into(), "P1".into(), serde_json::json!({}), None),
                upstream_model: "grok-4.5-build-free".into(),
                original_model: "claude-fable-5".into(),
            }),
        )
        .await
        .unwrap();

        let body = serde_json::json!({
            "id": "msg_1",
            "type": "message",
            "role": "assistant",
            "model": "grok-4.5-build-free",
            "content": [
                { "type": "thinking", "thinking": "reason", "signature": "sig_1" },
                { "type": "text", "text": "ok" }
            ],
            "usage": { "input_tokens": 10, "output_tokens": 5 }
        })
        .to_string();
        let mut headers = HeaderMap::new();
        headers.insert("content-type", "application/json".parse().unwrap());
        headers.insert("content-length", body.len().to_string().parse().unwrap());

        let resp = handle_non_streaming(
            ProxyResponse::buffered(http::StatusCode::OK, headers, Bytes::from(body)),
            &ctx,
            &state,
            &crate::proxy::handler_config::CLAUDE_PARSER_CONFIG,
            None,
        )
        .await
        .unwrap();
        assert!(resp.headers().get("content-length").is_none());
        let out_bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let out_json: Value = serde_json::from_slice(&out_bytes).unwrap();
        assert_eq!(out_json["model"], "claude-fable-5");
        assert_eq!(out_json["content"][0]["signature"], "sig_1");
    }

    #[tokio::test]
    async fn logged_passthrough_stream_switches_to_raw_passthrough_after_message_start() {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
        let upstream = async_stream::stream! {
            while let Some(item) = rx.recv().await {
                yield item;
            }
        };
        let stream = create_logged_passthrough_stream_with_model_rewrite(
            upstream,
            "Claude",
            None,
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
            Some("claude-fable-5".to_string()),
        );
        futures::pin_mut!(stream);

        tx.send(Ok(Bytes::from(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m1\",\"model\":\"grok-4.5-build-free\"}}\n\n",
        )))
        .await
        .unwrap();
        let first = stream.next().await.unwrap().unwrap();
        let first_text = String::from_utf8(first.to_vec()).unwrap();
        assert!(first_text.contains("\"model\":\"claude-fable-5\""));

        // 单行心跳注释（无尾随空行）必须在 message_start 后立刻透传，不能卡在缓冲区等待空行或 EOF
        tx.send(Ok(Bytes::from(": keepalive\n"))).await.unwrap();
        let keepalive = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .expect("keepalive should not stall")
            .unwrap()
            .unwrap();
        assert_eq!(keepalive, Bytes::from(": keepalive\n"));

        drop(tx);
        assert!(stream.next().await.is_none());
    }

    #[tokio::test]
    async fn logged_passthrough_stream_preserves_split_multibyte_utf8_across_passthrough_handoff() {
        let full = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"m1\",\"model\":\"grok-4.5-build-free\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"中文\"}}\n\n",
        );
        let zhong_start = full.find('中').unwrap();
        // Cut chunk 1 right after the first byte of '中' (mid-UTF-8 character)
        let split_at = zhong_start + 1;
        let chunk1 = Bytes::copy_from_slice(&full.as_bytes()[..split_at]);
        let chunk2 = Bytes::copy_from_slice(&full.as_bytes()[split_at..]);

        let stream = create_logged_passthrough_stream_with_model_rewrite(
            futures::stream::iter(vec![Ok::<_, std::io::Error>(chunk1), Ok(chunk2)]),
            "Claude",
            None,
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            None,
            None,
            Some("claude-fable-5".to_string()),
        );
        futures::pin_mut!(stream);
        let mut out = Vec::new();
        while let Some(chunk) = stream.next().await {
            out.extend_from_slice(&chunk.expect("stream chunk"));
        }
        let emitted = String::from_utf8(out).expect("output must remain valid UTF-8");
        assert!(emitted.contains("\"model\":\"claude-fable-5\""));
        assert!(!emitted.contains("grok-4.5-build-free"));
        assert!(emitted.contains("\"text\":\"中文\""));
        assert!(!emitted.contains('\u{FFFD}'));
    }
}
