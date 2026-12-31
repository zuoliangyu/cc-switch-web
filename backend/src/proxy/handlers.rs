//! 请求处理器
//!
//! 处理各种API端点的HTTP请求
//!
//! 重构后的结构：
//! - 通用逻辑提取到 `handler_context` 和 `response_processor` 模块
//! - 各 handler 只保留独特的业务逻辑
//! - Claude、Codex、Grok Build 等端点的格式转换逻辑保留在此文件

use super::{
    codex_preturn_reroute,
    error_mapper::{get_error_message, map_proxy_error_to_status},
    forwarder::{ActiveConnectionGuard, CodexUpstreamFormat, ForwardBody, ForwardResult},
    handler_config::{
        codex_stream_usage_event_filter, CLAUDE_PARSER_CONFIG, CODEX_PARSER_CONFIG,
        GEMINI_PARSER_CONFIG, OPENAI_PARSER_CONFIG,
    },
    handler_context::RequestContext,
    providers::{
        codex_responses_sse::stamp_sequence_numbers,
        get_adapter, get_claude_api_format,
        streaming::create_anthropic_sse_stream,
        streaming_codex_anthropic::{
            create_responses_sse_stream_from_anthropic_with_context,
            responses_sse_events_from_anthropic_message,
        },
        streaming_codex_chat::create_responses_sse_stream_from_chat_with_context,
        streaming_codex_gemini::{
            create_responses_sse_stream_from_gemini, responses_sse_events_from_gemini_response,
        },
        streaming_gemini::create_anthropic_sse_stream_from_gemini,
        streaming_responses::create_anthropic_sse_stream_from_responses_with_web_search_options,
        transform, transform_codex_anthropic, transform_codex_chat, transform_codex_gemini,
        transform_codex_responses_namespace, transform_codex_responses_xai_sanitize,
        transform_gemini, transform_responses,
    },
    response_processor::{
        create_logged_passthrough_stream_with_model_rewrite,
        create_logged_passthrough_stream_with_terminal_hook, create_usage_collector,
        is_sse_response, process_response, read_decoded_body,
        strip_entity_headers_for_rebuilt_body, strip_hop_by_hop_response_headers,
        terminal_value_response_succeeded, SseUsageCollector,
    },
    server::ProxyState,
    system_position_error,
    types::*,
    usage::codex_pricing::{response_speed, SpeedTier},
    usage::parser::TokenUsage,
    ProxyError,
};
use crate::app_config::AppType;
use crate::provider_kind::ProviderKind;
use crate::proxy::providers::codex_chat_common::extract_reasoning_field_text;
use crate::proxy::sse::{strip_sse_field, SseBlocks};
use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use bytes::Bytes;
#[cfg(test)]
use http_body_util::BodyExt;
use serde_json::{json, Value};
use subtle::ConstantTimeEq;

/// 单次代理请求体上限（200 MiB），与路由层 `DefaultBodyLimit` 保持一致。
/// 主 handler 接收原始 `axum::extract::Request` 时 Axum 不会自动检查 `DefaultBodyLimit`，
/// 因此读体必须显式执行同一上限。
pub(crate) const MAX_REQUEST_BODY_BYTES: usize = 200 * 1024 * 1024;

async fn read_request_body_limited(
    body: axum::body::Body,
    limit: usize,
) -> Result<Bytes, ProxyError> {
    axum::body::to_bytes(body, limit).await.map_err(|e| {
        let mut source = std::error::Error::source(&e);
        while let Some(err) = source {
            if err.is::<http_body_util::LengthLimitError>() {
                return ProxyError::RequestBodyTooLarge(limit);
            }
            source = err.source();
        }
        ProxyError::Internal(format!("Failed to read request body: {e}"))
    })
}

// ============================================================================
// 健康检查和状态查询（简单端点）
// ============================================================================

/// 健康检查
pub async fn health_check(headers: axum::http::HeaderMap) -> axum::response::Response {
    let mut response = (
        StatusCode::OK,
        Json(json!({
            "status": "healthy",
            "timestamp": chrono::Utc::now().to_rfc3339(),
        })),
    )
        .into_response();
    // 环回自检带的随机值原样写回，证明请求回到了本地路由（见 loopback_probe）
    if let Some(nonce) = headers.get(super::loopback_probe::PROBE_HEADER) {
        response
            .headers_mut()
            .insert(super::loopback_probe::PROBE_HEADER, nonce.clone());
    }
    response
}

/// 获取服务状态
pub async fn get_status(State(state): State<ProxyState>) -> Result<Json<ProxyStatus>, ProxyError> {
    let status = state.status.read().await.clone();
    Ok(Json(status))
}

// ============================================================================
// Claude API 处理器（包含格式转换逻辑）
// ============================================================================

/// 处理 /v1/messages 请求（Claude API）—— 薄包装，复用通用实现
///
/// Anthropic 格式原样透传；按供应商的 `api_format` 转换成 OpenAI Chat Completions、
/// OpenAI Responses 或 Gemini Native。
pub async fn handle_messages(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_messages_for_app(state, request, AppType::Claude, "Claude", "claude", None).await
}

/// Claude Desktop 3P 本地 gateway：`POST /claude-desktop/v1/messages`
pub async fn handle_claude_desktop_messages(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    validate_claude_desktop_gateway_auth(&state, request.headers())?;
    handle_messages_for_app(
        state,
        request,
        AppType::ClaudeDesktop,
        "Claude Desktop",
        "claude-desktop",
        Some("/claude-desktop"),
    )
    .await
}

/// Claude Desktop 3P 本地 gateway：`GET /claude-desktop/v1/models`
pub async fn handle_claude_desktop_models(
    State(state): State<ProxyState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, ProxyError> {
    validate_claude_desktop_gateway_auth(&state, &headers)?;
    let providers = state
        .provider_router
        .select_providers(&AppType::ClaudeDesktop)
        .await
        .map_err(|e| ProxyError::DatabaseError(e.to_string()))?;
    let provider = providers.first().ok_or(ProxyError::NoAvailableProvider)?;
    let mut response = crate::claude_desktop_config::model_list_response(provider)
        .map_err(|e| ProxyError::ConfigError(e.to_string()))?;
    // 聚合的模型 Desktop 只从 profile 里拿，这里补上是为了带上说明，两边也一致
    let stacked = crate::mode::stack::desktop_published_now(&state.db).unwrap_or_else(|error| {
        log::warn!("[Claude Desktop] 读取聚合模型失败，只返回路由那家的: {error}");
        Vec::new()
    });
    if let Some(data) = response.get_mut("data").and_then(Value::as_array_mut) {
        data.extend(stacked.into_iter().map(|model| {
            let mut item = json!({
                "type": "model",
                "id": model.id,
                "display_name": model.label,
                "created_at": crate::claude_desktop_config::DEFAULT_CREATED_AT,
            });
            if model.supports_1m {
                item["supports1m"] = json!(true);
            }
            item["description"] =
                json!(crate::claude_desktop_config::discovered_model_description(
                    &model.provider_name,
                    &model.upstream,
                    model.supports_1m,
                ));
            item
        }));
        let last_id = data.last().and_then(|item| item.get("id")).cloned();
        if let Some(last_id) = last_id {
            response["last_id"] = last_id;
        }
    }
    Ok(Json(response))
}

/// 校验 Claude Desktop 本地 gateway 的 Bearer token（每请求验证）。
fn validate_claude_desktop_gateway_auth(
    state: &ProxyState,
    headers: &axum::http::HeaderMap,
) -> Result<(), ProxyError> {
    validate_claude_desktop_gateway_auth_for_db(state.db.as_ref(), headers)
}

fn validate_claude_desktop_gateway_auth_for_db(
    db: &crate::database::Database,
    headers: &axum::http::HeaderMap,
) -> Result<(), ProxyError> {
    let expected = crate::claude_desktop_config::get_or_create_gateway_token(db)
        .map_err(|e| ProxyError::AuthError(e.to_string()))?;

    validate_claude_desktop_gateway_token(headers, &expected)
}

fn validate_claude_desktop_gateway_token(
    headers: &axum::http::HeaderMap,
    expected: &str,
) -> Result<(), ProxyError> {
    let auth_error =
        || ProxyError::AuthError("Claude Desktop gateway authentication failed".to_string());
    let token = extract_gateway_token(headers).ok_or_else(auth_error)?;

    // The token length is not secret; `ct_eq` hides where the contents differ.
    if token.as_bytes().ct_eq(expected.as_bytes()).unwrap_u8() != 1 {
        return Err(auth_error());
    }

    Ok(())
}

/// Extract the Claude Desktop gateway token from request headers.
///
/// The Claude desktop app sends the token as `x-api-key` (per Anthropic's
/// published auth header convention). Other clients — and the desktop app's
/// own explicit setting — may send `Authorization: Bearer <token>`. This
/// helper accepts either and returns the raw token bytes, with no validity
/// check; the caller is responsible for comparing to the expected token.
fn extract_gateway_token(headers: &axum::http::HeaderMap) -> Option<String> {
    // Prefer `Authorization` if present (more specific).
    if let Some(value) = headers.get(axum::http::header::AUTHORIZATION) {
        if let Ok(s) = value.to_str() {
            // Accept either "Bearer " or "bearer " prefix; if neither is
            // present, treat the whole value as the token (lenient parsing).
            let token = s
                .strip_prefix("Bearer ")
                .or_else(|| s.strip_prefix("bearer "))
                .unwrap_or(s)
                .trim();
            return Some(token.to_string());
        }
    }
    if let Some(value) = headers.get("x-api-key") {
        if let Ok(s) = value.to_str() {
            return Some(s.trim().to_string());
        }
    }
    None
}

/// Whether a Claude upstream response must be converted back to Anthropic Messages.
///
/// The forwarder resolves the wire format per request (GitHub Copilot picks native
/// Messages for Anthropic models that advertise it), so that decision wins over the
/// provider-level default, which always converts for Copilot.
fn claude_response_needs_transform(
    resolved_api_format: Option<&str>,
    provider_default: bool,
) -> bool {
    resolved_api_format.map_or(
        provider_default,
        super::providers::claude_api_format_needs_transform,
    )
}

/// `/v1/messages` 通用实现（Claude 与 Claude Desktop 共用）
async fn handle_messages_for_app(
    state: ProxyState,
    request: axum::extract::Request,
    app_type: AppType,
    tag: &'static str,
    app_type_str: &'static str,
    strip_prefix: Option<&'static str>,
) -> Result<axum::response::Response, ProxyError> {
    let (parts, body) = request.into_parts();
    let uri = parts.uri;
    let headers = parts.headers;
    let extensions = parts.extensions;
    let body_bytes = read_request_body_limited(body, MAX_REQUEST_BODY_BYTES).await?;
    let body: Value = serde_json::from_slice(&body_bytes)
        .map_err(|e| ProxyError::InvalidRequest(format!("Failed to parse request body: {e}")))?;

    let mut body = body;
    let stack = match resolve_stack_target(&state, &app_type, &mut body) {
        Ok(stack) => stack,
        Err(response) => return Ok(*response),
    };
    let mut ctx = RequestContext::new_with_stack(
        &state,
        &body,
        &headers,
        app_type.clone(),
        tag,
        app_type_str,
        stack,
    )
    .await?;
    let raw_endpoint = uri
        .path_and_query()
        .map(|path_and_query| path_and_query.as_str())
        .unwrap_or(uri.path());
    // Claude Desktop gateway 走 /claude-desktop 前缀，转发到上游前需剥离。
    let endpoint = strip_prefix
        .and_then(|prefix| raw_endpoint.strip_prefix(prefix))
        .unwrap_or(raw_endpoint);

    let is_stream = body
        .get("stream")
        .and_then(|s| s.as_bool())
        .unwrap_or(false);
    // 响应转换只要这几项，转发前取出来，请求体整个交给转发器（上游 fcff029c）。
    let has_system_message = system_position_error::has_system_message(&body);
    let response_context = ClaudeResponseContext::from_request(&body);
    // 转发请求
    let forwarder = ctx.create_forwarder(&state);
    let mut result = match forwarder
        .forward_with_retry(
            &app_type,
            endpoint,
            ForwardBody::from_parsed(body, body_bytes),
            headers,
            extensions,
            ctx.get_providers(),
        )
        .await
    {
        Ok(result) => result,
        Err(mut err) => {
            if let Some(provider) = err.provider.take() {
                ctx.provider = provider;
            }
            ctx.outbound_model = err.outbound_model.take();
            log_forward_error(&state, &ctx, is_stream, &err.error).await;
            return Err(system_position_error::mark_system_position_error(
                err.error,
                has_system_message,
            ));
        }
    };

    let connection_guard = result.connection_guard.take();
    let resolved_api_format = result.claude_api_format.is_some();
    ctx.provider = result.provider;
    let api_format = result
        .claude_api_format
        .as_deref()
        .unwrap_or_else(|| get_claude_api_format(&ctx.provider))
        .to_string();
    let response = result.response;

    // 检查是否需要格式转换（OpenRouter 等中转服务）
    let adapter = get_adapter(&app_type);
    let needs_transform = claude_response_needs_transform(
        resolved_api_format.then_some(api_format.as_str()),
        adapter.needs_transform(&ctx.provider),
    );

    // Claude 特有：格式转换处理
    if needs_transform {
        return handle_claude_transform(
            response,
            &ctx,
            &state,
            response_context,
            is_stream,
            &api_format,
            connection_guard,
        )
        .await;
    }

    // 通用响应处理（透传模式）
    process_response(
        response,
        &ctx,
        &state,
        &CLAUDE_PARSER_CONFIG,
        is_stream,
        connection_guard,
    )
    .await
}

/// Keep only the metadata needed to translate the response. In particular, resolve
/// hosted search selection while `tool_choice` is still available, without cloning
/// the conversation or complete tool schemas on the passthrough path.
struct ClaudeResponseContext {
    tool_schema_hints: Option<transform_gemini::AnthropicToolSchemaHints>,
    hosted_web_search_name: Option<String>,
    hosted_web_search_max_uses: Option<u64>,
    /// 请求只要 1 个 token，这时上游回空 `choices` 不算出错。
    single_token: bool,
}

impl ClaudeResponseContext {
    fn from_request(body: &Value) -> Self {
        let hints = transform_gemini::extract_anthropic_tool_schema_hints(body);
        Self {
            tool_schema_hints: (!hints.is_empty()).then_some(hints),
            hosted_web_search_name: transform_responses::anthropic_web_search_tool_name(body)
                .map(ToString::to_string),
            hosted_web_search_max_uses: transform_responses::anthropic_web_search_max_uses(body),
            single_token: body["max_tokens"] == 1,
        }
    }
}

/// Claude 格式转换响应处理
///
/// 支持 OpenAI Chat Completions、OpenAI Responses 和 Gemini Native 三种上游格式
async fn handle_claude_transform(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    response_context: ClaudeResponseContext,
    is_stream: bool,
    api_format: &str,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Result<axum::response::Response, ProxyError> {
    let (response, mut terminal_hook) = response.take_success_terminal_hook();
    let status = response.status();
    let is_codex_oauth = ProviderKind::declared(&ctx.provider) == Some(ProviderKind::CodexOAuth);
    // Claude 的模型验证要求非流式 JSON，并直接读取 usage.input_tokens。
    // Chat/Responses 上游即使强制返回 SSE，也必须聚合后再交给非流客户端。
    // Codex OAuth 强制 SSE，但可能不标 Content-Type，保留这个额外识别条件。
    let aggregate_responses_sse =
        !is_stream && api_format == "openai_responses" && (is_codex_oauth || response.is_sse());
    let use_streaming =
        should_use_claude_transform_streaming(is_stream, response.is_sse(), api_format);
    let ClaudeResponseContext {
        tool_schema_hints,
        hosted_web_search_name,
        hosted_web_search_max_uses,
        single_token,
    } = response_context;

    if use_streaming {
        // 根据 api_format 选择流式转换器
        let stream = response.bytes_stream();
        // Copilot Auto 压缩回合：先在上游原协议的流上判断语义成功（转换器会把未知 / 未完的
        // 结局一律补成 end_turn），转换后的流走完时才触发钩子。
        let stream = if let Some(hook) = terminal_hook.take() {
            let succeeded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = succeeded.clone();
            terminal_hook = Some(Box::new(move || {
                Box::pin(async move {
                    if succeeded.load(std::sync::atomic::Ordering::Relaxed) {
                        hook().await;
                    }
                })
            }));
            Box::pin(create_logged_passthrough_stream_with_terminal_hook(
                stream,
                ctx.tag,
                None,
                ctx.streaming_timeout_config(),
                None,
                Some(Box::new(move || {
                    Box::pin(async move {
                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    })
                })),
            ))
        } else {
            stream
        };
        let sse_stream: Box<
            dyn futures::Stream<Item = Result<Bytes, std::io::Error>> + Send + Unpin,
        > = if api_format == "openai_responses" {
            Box::new(Box::pin(
                create_anthropic_sse_stream_from_responses_with_web_search_options(
                    stream,
                    hosted_web_search_name.clone(),
                    hosted_web_search_max_uses,
                ),
            ))
        } else if api_format == "gemini_native" {
            Box::new(Box::pin(create_anthropic_sse_stream_from_gemini(
                stream,
                Some(state.gemini_shadow.clone()),
                Some(ctx.provider.id.clone()),
                Some(ctx.session_id.clone()),
                tool_schema_hints.clone(),
            )))
        } else {
            Box::new(Box::pin(create_anthropic_sse_stream(stream)))
        };

        // 创建使用量收集器
        let usage_collector = {
            let state = state.clone();
            let provider_id = ctx.provider.id.clone();
            let rates = crate::provider::billing_rates(&ctx.provider);
            let model = ctx.request_model.clone();
            let reasoning_effort = ctx.reasoning_effort.clone();
            let status_code = status.as_u16();
            let start_time = ctx.start_time;
            // Gemini 转换出的 message_delta 是最终 usage 快照，按它记账（见 parser 注释）。
            let final_delta_authoritative = api_format == "gemini_native";

            SseUsageCollector::new_for_converted_stream(
                start_time,
                CLAUDE_PARSER_CONFIG.stream_event_filter,
                move |events, first_token_ms| {
                    let parsed = if final_delta_authoritative {
                        TokenUsage::from_converted_claude_stream_events(&events)
                    } else {
                        TokenUsage::from_claude_stream_events(&events)
                    };
                    if let Some(usage) = parsed {
                        let latency_ms = start_time.elapsed().as_millis() as u64;
                        let state = state.clone();
                        let provider_id = provider_id.clone();
                        let model = model.clone();
                        let reasoning_effort = reasoning_effort.clone();

                        tokio::spawn(async move {
                            log_usage(
                                &state,
                                &provider_id,
                                rates,
                                SpeedTier::Standard,
                                "claude",
                                &model,
                                &model,
                                reasoning_effort.as_deref(),
                                usage,
                                latency_ms,
                                first_token_ms,
                                true,
                                status_code,
                            )
                            .await;
                        });
                    } else {
                        log::debug!("[Claude] OpenRouter 流式响应缺少 usage 统计，跳过消费记录");
                    }
                },
            )
        };

        // 获取流式超时配置
        let timeout_config = ctx.streaming_timeout_config();
        let force_response_model = if status.is_success() {
            super::model_mapper::force_response_model_for_request(&ctx.app_type, &ctx.request_model)
                .map(str::to_string)
        } else {
            None
        };

        let logged_stream = create_logged_passthrough_stream_with_model_rewrite(
            sse_stream,
            "Claude/OpenRouter",
            Some(usage_collector),
            timeout_config,
            connection_guard,
            terminal_hook,
            force_response_model,
        );

        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            "Content-Type",
            axum::http::HeaderValue::from_static("text/event-stream"),
        );
        headers.insert(
            "Cache-Control",
            axum::http::HeaderValue::from_static("no-cache"),
        );
        headers.insert(
            "Connection",
            axum::http::HeaderValue::from_static("keep-alive"),
        );

        let body = axum::body::Body::from_stream(logged_stream);
        return Ok((headers, body).into_response());
    }

    // 非流式响应转换 (OpenAI/Responses → Anthropic)；guard 持有到整包读完、转换完成。
    let _connection_guard = connection_guard;
    let body_timeout =
        if ctx.app_config.auto_failover_enabled && ctx.app_config.non_streaming_timeout > 0 {
            std::time::Duration::from_secs(ctx.app_config.non_streaming_timeout as u64)
        } else {
            std::time::Duration::ZERO
        };
    let (mut response_headers, _status, body_bytes) =
        read_decoded_body(response, ctx.tag, body_timeout).await?;

    let body_str = String::from_utf8_lossy(&body_bytes);

    let upstream_response: Value = if aggregate_responses_sse {
        // A gateway may aggregate SSE into JSON without updating Content-Type.
        // Keep JSON on the normal conversion/validation path; real SSE still
        // requires a terminal event from the existing aggregator.
        match serde_json::from_slice(&body_bytes) {
            Ok(value) => value,
            Err(_) => responses_sse_to_response_value(&body_str)?,
        }
    } else {
        match serde_json::from_slice(&body_bytes) {
            Ok(value) => value,
            // 部分网关对 stream:false 强制返回 SSE，Content-Type 也可能错标。
            // 按内容嗅探并聚合为 JSON，保持客户端请求的非流语义。
            // gemini_native 暂无聚合器，按解析失败处理。
            Err(_) if body_looks_like_sse(&body_str) && api_format != "gemini_native" => {
                log::warn!(
                    "[Claude] 上游对非流请求返回 SSE 体（api_format={api_format}），聚合为 JSON"
                );
                if api_format == "openai_responses" {
                    responses_sse_to_response_value(&body_str)?
                } else {
                    chat_sse_to_response_value(&body_str)?
                }
            }
            Err(e) => {
                log::error!(
                    "[Claude] 解析上游响应失败: {e}, body_bytes={}",
                    body_bytes.len()
                );
                return Err(ProxyError::TransformError(format!(
                    "Failed to parse upstream response: {e}"
                )));
            }
        }
    };

    // Keep the original protocol's success signal before conversion. The generic
    // Anthropic mapper intentionally treats unknown/incomplete upstream endings as
    // `end_turn` for ordinary proxy compatibility, so that field cannot authorize
    // clearing an Auto-compaction retry token by itself.
    let successful_terminal =
        terminal_hook.is_some() && terminal_value_response_succeeded(&upstream_response);

    // 根据 api_format 选择非流式转换器
    let anthropic_response = if api_format == "openai_responses" {
        transform_responses::responses_to_anthropic_with_web_search_options(
            upstream_response,
            hosted_web_search_name.as_deref(),
            hosted_web_search_max_uses,
        )
    } else if api_format == "gemini_native" {
        transform_gemini::gemini_to_anthropic_with_shadow_and_hints(
            upstream_response,
            Some(state.gemini_shadow.as_ref()),
            Some(&ctx.provider.id),
            Some(&ctx.session_id),
            tool_schema_hints.as_ref(),
        )
    } else {
        transform::openai_to_anthropic(if single_token {
            transform::fill_empty_single_token_choices(upstream_response)
        } else {
            upstream_response
        })
    }
    .map_err(|e| {
        log::error!("[Claude] 转换响应失败: {e}");
        e
    })?;
    if anthropic_response
        .get("stop_reason")
        .and_then(Value::as_str)
        == Some("end_turn")
        && successful_terminal
    {
        if let Some(hook) = terminal_hook.take() {
            hook().await;
        }
    }

    // 记录使用量
    if let Some(usage) = TokenUsage::from_claude_response(&anthropic_response) {
        let model = anthropic_response
            .get("model")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown");
        let latency_ms = ctx.latency_ms();

        let request_model = ctx.request_model.clone();
        let reasoning_effort = ctx.reasoning_effort.clone();
        tokio::spawn({
            let state = state.clone();
            let provider_id = ctx.provider.id.clone();
            let rates = crate::provider::billing_rates(&ctx.provider);
            let model = model.to_string();
            async move {
                log_usage(
                    &state,
                    &provider_id,
                    rates,
                    SpeedTier::Standard,
                    "claude",
                    &model,
                    &request_model,
                    reasoning_effort.as_deref(),
                    usage,
                    latency_ms,
                    None,
                    false,
                    status.as_u16(),
                )
                .await;
            }
        });
    }

    // 在 usage 记账之后把响应 model 回写为客户端请求模型，保持与透传路径一致
    let mut anthropic_response = anthropic_response;
    if status.is_success() {
        if let Some(client_model) =
            super::model_mapper::force_response_model_for_request(&ctx.app_type, &ctx.request_model)
        {
            super::model_mapper::rewrite_anthropic_response_model(
                &mut anthropic_response,
                client_model,
            );
        }
    }

    // 构建响应
    let mut builder = axum::response::Response::builder().status(status);
    strip_entity_headers_for_rebuilt_body(&mut response_headers);

    for (key, value) in response_headers.iter() {
        builder = builder.header(key, value);
    }

    builder = builder.header("content-type", "application/json");

    let response_body = serde_json::to_vec(&anthropic_response).map_err(|e| {
        log::error!("[Claude] 序列化响应失败: {e}");
        ProxyError::TransformError(format!("Failed to serialize response: {e}"))
    })?;

    let body = axum::body::Body::from(response_body);
    builder.body(body).map_err(|e| {
        log::error!("[Claude] 构建响应失败: {e}");
        ProxyError::Internal(format!("Failed to build response: {e}"))
    })
}

/// 客户端要流式才走流式转换；Chat/Responses 上游对非流请求强制返回 SSE 时聚合成 JSON
/// （Claude 的模型验证要求非流式 JSON），其余格式上游是 SSE 时仍按流式转换。
fn should_use_claude_transform_streaming(
    requested_streaming: bool,
    upstream_is_sse: bool,
    api_format: &str,
) -> bool {
    requested_streaming
        || (upstream_is_sse && !matches!(api_format, "openai_chat" | "openai_responses"))
}

/// 把 OpenAI Responses SSE 流聚合成一个完整的 Responses JSON 对象，供下游转成 Anthropic
/// 非流响应。用于上游把 `stream:false` 强制升级为 SSE 的场景。
///
/// 复用 `proxy::sse` 的 `SseBlocks`/`strip_sse_field`：`SseBlocks` 支持
/// `\n\n`、`\r\n\r\n`、`\n\r\n` 和 `\r\n\n` 四种分隔符；
/// `strip_sse_field` 兼容带/不带空格的字段写法。
pub(crate) fn responses_sse_to_response_value(body: &str) -> Result<Value, ProxyError> {
    let mut sse_blocks = SseBlocks::new(body.trim_start_matches('\u{feff}'));
    let mut completed_response: Option<Value> = None;
    let mut output_items = Vec::new();

    // strict=false 用于残余尾块：截断的半截 JSON 忽略而非报错，避免破坏
    // 已聚合好的完整响应（codex_oauth 聚合路径也复用本函数）
    let mut process_block = |block: &str, strict: bool| -> Result<(), ProxyError> {
        // 残余尾块（strict=false）在已拿到 completed 后整体跳过——codex_oauth 聚合
        // 路径也复用本函数，已完成后再执行残余里的完整 response.failed/杂事件会把
        // 成功响应翻成 422（C8）。
        if !strict && completed_response.is_some() {
            return Ok(());
        }
        let mut event_name = "";
        let mut data_lines: Vec<&str> = Vec::new();

        for line in block.lines() {
            let line = line.trim_start();
            if let Some(evt) = strip_sse_field(line, "event") {
                event_name = evt.trim();
            } else if let Some(d) = strip_sse_field(line, "data") {
                data_lines.push(d);
            }
        }

        if data_lines.is_empty() {
            return Ok(());
        }

        let data_str = data_lines.join("\n");
        if data_str.trim() == "[DONE]" {
            return Ok(());
        }

        let data: Value = match serde_json::from_str(&data_str) {
            Ok(v) => v,
            Err(_) if !strict => return Ok(()),
            Err(e) => {
                return Err(ProxyError::TransformError(format!(
                    "Failed to parse upstream SSE event: {e}"
                )))
            }
        };

        // Compatible gateways may identify events only through the JSON payload.
        let event_name = if event_name.is_empty() {
            data.get("type").and_then(Value::as_str).unwrap_or("")
        } else {
            event_name
        };

        match event_name {
            "response.output_item.done" => {
                if let Some(item) = data.get("item") {
                    output_items.push(item.clone());
                }
            }
            "response.completed" | "response.incomplete" => {
                completed_response = Some(data.get("response").cloned().unwrap_or(data));
            }
            "response.failed" => {
                let message = data
                    .pointer("/response/error/message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("response.failed event received");
                return Err(ProxyError::TransformError(message.to_string()));
            }
            _ => {}
        }
        Ok(())
    };

    for block in sse_blocks.by_ref() {
        process_block(block, true)?;
    }
    // 最后一个事件后可能没有空行分隔（错标 SSE 兜底/非规范上游常见）：
    // 残余 buffer 当最后一块处理，否则尾部的 response.completed 会被丢掉。
    // 已完成时的跳过判定在闭包内（C8）。
    process_block(sse_blocks.remainder(), false)?;

    let mut response = completed_response.ok_or_else(|| {
        ProxyError::TransformError(
            "No response.completed or response.incomplete event in upstream SSE".to_string(),
        )
    })?;

    if !output_items.is_empty() {
        if let Some(obj) = response.as_object_mut() {
            obj.insert("output".to_string(), Value::Array(output_items));
        } else {
            return Err(ProxyError::TransformError(
                "Terminal Responses SSE payload is not an object".to_string(),
            ));
        }
    }

    Ok(response)
}

/// 判断响应体是否"看起来像" SSE 文本（#2234 兜底嗅探）。
///
/// 仅在 JSON 解析已失败后调用：合法 JSON 不可能以这些前缀开头，误判面为零。
/// 覆盖 SSE 规范的全部四种字段行；包含 ":" 是因为 OpenRouter 等会在流前发
/// `: PROCESSING` 注释行。
pub(crate) fn body_looks_like_sse(body: &str) -> bool {
    let trimmed = body.trim_start_matches('\u{feff}').trim_start();
    ["data:", "event:", "id:", "retry:", ":"]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

/// 从 SSE chunk 的 error 字段提取可报告的错误消息。占位形状（空对象、空消息、
/// false、空字符串等，常见于 OpenAI 兼容网关每 chunk 附带的 error 字段）返回
/// None——不应据此判定整条流失败（否则会把成功流误杀成 422，C12/C2234 目标人群）。
pub(super) fn error_event_message(error: &Value) -> Option<String> {
    if let Some(msg) = error.get("message").and_then(|m| m.as_str()) {
        return (!msg.is_empty()).then(|| msg.to_string());
    }
    if let Some(s) = error.as_str() {
        return (!s.is_empty()).then(|| s.to_string());
    }
    None
}

/// 解析单个 SSE 块的 event 名与 data 负载（多行 data 按规范以 \n 连接）。
/// 行首允许前导空白后再匹配字段名——与 body_looks_like_sse 的 trim 宽容度对齐，
/// 否则缩进的 `  data:` 行被嗅探接受却在此静默丢失（C4）。返回 None 表示无 data 行。
fn sse_block_parts(block: &str) -> Option<(String, String)> {
    let mut event_name = String::new();
    let mut data_lines: Vec<&str> = Vec::new();
    for line in block.lines() {
        let line = line.trim_start();
        if let Some(evt) = strip_sse_field(line, "event") {
            event_name = evt.trim().to_string();
        } else if let Some(d) = strip_sse_field(line, "data") {
            data_lines.push(d);
        }
    }
    (!data_lines.is_empty()).then(|| (event_name, data_lines.join("\n")))
}

/// 把 Chat Completions 流式 SSE 聚合为单个 chat.completion JSON（#2234 兜底）。
///
/// 专供非流式分支使用：上游对 stream:false 返回了 SSE 体但 Content-Type 没标
/// text/event-stream，header 检查（is_sse）失效。聚合后喂给既有非流转换器
/// （Claude 侧 openai_to_anthropic、Codex 侧 chat_completion_to_response_with_context），
/// 客户端拿到的仍是合法 JSON，非流语义不变。
/// 增量合并语义与 providers/streaming.rs 对齐：tool_calls 按 delta.index 定位，
/// id/name 出现即覆盖、arguments 字符串拼接；reasoning 各形态（reasoning_content /
/// reasoning / reasoning_details）经 codex_chat_common 公共提取器并入同一累加器；
/// finish_reason 首个非 null 即锁定（kimi-k2.6 会在 tool_use 后再发带
/// finish_reason 的尾块，见 streaming.rs）。
pub(crate) fn chat_sse_to_response_value(body: &str) -> Result<Value, ProxyError> {
    // 剥 BOM：嗅探器接受 BOM 开头，但 strip_sse_field 按行首精确匹配，
    // 不剥会让首个 data 行静默丢失
    let mut sse_blocks = SseBlocks::new(body.trim_start_matches('\u{feff}'));

    let mut id = Value::Null;
    let mut created = Value::Null;
    let mut model = Value::Null;
    let mut content = String::new();
    let mut reasoning_content = String::new();
    // tool_calls 以 BTreeMap 按 index 聚合：上游可控的 index（u64）不会 densify
    // 数组——旧的 `while len() <= index { push }` 写法遇到 index=4e9 会 OOM 整个
    // 进程（C1）。BTreeMap 既免去无界分配，又天然保持 index 有序输出。
    let mut tool_calls: std::collections::BTreeMap<usize, Value> =
        std::collections::BTreeMap::new();
    let mut finish_reason = Value::Null;
    let mut usage = Value::Null;
    let mut saw_choice = false;
    let mut saw_done = false;

    // strict=false 用于残余尾块：截断的半截 JSON 忽略而非报错，与
    // responses_sse_to_response_value 的残余处理对称（C2），否则一个被掐断的
    // 尾块会把已聚合完整的响应误杀成 422。
    let mut process_event =
        |event_name: &str, data_str: &str, strict: bool| -> Result<(), ProxyError> {
            let trimmed = data_str.trim();
            if trimmed == "[DONE]" {
                saw_done = true;
                return Ok(());
            }
            if trimmed.is_empty() {
                return Ok(());
            }
            let chunk: Value = match serde_json::from_str(data_str) {
                Ok(v) => v,
                Err(_) if !strict => return Ok(()),
                Err(e) => {
                    return Err(ProxyError::TransformError(format!(
                        "Failed to parse upstream SSE chunk: {e}"
                    )))
                }
            };

            // `event: error` 事件：错误由事件名标记，data 体未必有 error 键（直接是
            // 错误对象）。即便此前已聚合完整 choice 也要据此判失败，否则会把网关的
            // 配额/限流错误伪装成成功（C18）。
            if event_name.eq_ignore_ascii_case("error") {
                let message = chunk
                    .get("error")
                    .and_then(error_event_message)
                    .or_else(|| error_event_message(&chunk))
                    .unwrap_or_else(|| "upstream error event in SSE stream".to_string());
                return Err(ProxyError::TransformError(message));
            }
            // 网关把错误作为普通 data chunk 下发（{"error":{...}}）：仅在 error 含
            // 可报告消息时判失败。空对象 / 空消息 / null / false 等占位形状（部分
            // OpenAI 兼容网关每 chunk 都带）不能据此误杀成功流（C12）。
            if let Some(message) = chunk
                .get("error")
                .filter(|e| !e.is_null())
                .and_then(error_event_message)
            {
                return Err(ProxyError::TransformError(message));
            }

            // 首个"有意义"的值锁定 envelope。Azure 的 content-filter 前置块带
            // ""/0 占位（streaming.rs 有同款空串守卫），不能让占位值冻结字段
            for (slot, key) in [
                (&mut id, "id"),
                (&mut created, "created"),
                (&mut model, "model"),
            ] {
                if slot.is_null() {
                    if let Some(v) = chunk.get(key).filter(|v| envelope_value_meaningful(v)) {
                        *slot = v.clone();
                    }
                }
            }
            // OpenAI 语义：usage 只在最终 chunk 非 null
            if let Some(u) = chunk.get("usage").filter(|u| !u.is_null()) {
                usage = u.clone();
            }

            // 代理上下文只存在单选择（n=1），仅聚合 index==0 的 choice
            let Some(choice) = chunk
                .get("choices")
                .and_then(|c| c.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .find(|ch| ch.get("index").and_then(|i| i.as_u64()).unwrap_or(0) == 0)
                })
            else {
                return Ok(());
            };

            // "见过响应"的证据必须是 choice payload：metadata/usage-only chunk +
            // [DONE] 的流（全程无 choice）若也算数，会绕过下方两道守卫、
            // 包装出空内容假成功
            saw_choice = true;

            // finish_reason 首个非 null 即锁定（对齐 streaming.rs 的 first-wins：
            // 多 finish_reason 上游的尾块 "stop" 不能覆盖先到的 "tool_calls"）
            if finish_reason.is_null() {
                if let Some(fr) = choice.get("finish_reason").filter(|v| !v.is_null()) {
                    finish_reason = fr.clone();
                }
            }
            // payload 选择：正常增量走 delta；但假流式中转会把完整 chat.completion
            // 包成单事件（message 而非 delta），有的还附带空 delta:{}。delta 为空对象
            // 且存在 message 时改用 message 快照（覆盖此前累计的增量，防混合形态双计），
            // 否则内容被静默丢弃、完成性守卫又被其 finish_reason 击穿 → 空内容假成功（C3）。
            let delta_nonempty = choice
                .get("delta")
                .and_then(|d| d.as_object())
                .is_some_and(|o| !o.is_empty());
            let (payload, is_full_message) = if delta_nonempty {
                (choice.get("delta").unwrap(), false)
            } else if let Some(message) = choice.get("message") {
                (message, true)
            } else if let Some(delta) = choice.get("delta") {
                // 空 delta 且无 message：正常的纯 finish_reason 收尾块
                (delta, false)
            } else {
                return Ok(());
            };
            if is_full_message {
                content.clear();
                reasoning_content.clear();
                tool_calls.clear();
            }
            match payload.get("content") {
                Some(Value::String(text)) => content.push_str(text),
                Some(Value::Array(parts)) => {
                    for part in parts {
                        if let Some(text) = part.get("text").and_then(|t| t.as_str()) {
                            content.push_str(text);
                        } else if let Some(refusal) = part.get("refusal").and_then(|r| r.as_str()) {
                            content.push_str(refusal);
                        }
                    }
                }
                _ => {}
            }
            // refusal：OpenAI 官方拒绝形态（delta.refusal / message.refusal 字符串）。
            // 两个下游转换器都把 refusal 当可见内容，漏读会让拒绝响应变空消息假成功（C15）。
            if let Some(refusal) = payload.get("refusal").and_then(|r| r.as_str()) {
                content.push_str(refusal);
            }
            // reasoning 字段穷举提取直接复用 codex_chat_common（reasoning_content >
            // reasoning 字符串/对象 > reasoning_text > reasoning_details），避免第三份手写实现漏档：
            // MiMo/OpenRouter 等只发 reasoning_details 的 provider 否则会丢思考内容
            if let Some(text) = extract_reasoning_field_text(payload) {
                reasoning_content.push_str(&text);
            }
            if let Some(deltas) = payload.get("tool_calls").and_then(|t| t.as_array()) {
                for (pos, tc) in deltas.iter().enumerate() {
                    merge_tool_call_delta(&mut tool_calls, tc, pos);
                }
            } else if let Some(fc) = payload.get("function_call").filter(|v| !v.is_null()) {
                // legacy function_call（2023 弃用但仍有中转回传）→ 当单个 tool_call。
                // 两个下游转换器都支持 function_call，漏读会让 finish_reason
                // "function_call"→stop_reason "tool_use" 却零工具块、卡死 agent 循环（C17）。
                let synthetic = json!({
                    "index": 0,
                    "id": fc.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                    "type": "function",
                    "function": fc,
                });
                merge_tool_call_delta(&mut tool_calls, &synthetic, 0);
            }
            Ok(())
        };

    for block in sse_blocks.by_ref() {
        if let Some((event, data)) = sse_block_parts(block) {
            process_event(&event, &data, true)?;
        }
    }
    // 最后一个事件后可能没有空行分隔（半截流/非规范上游）：残余 buffer 当最后一块
    // 处理，strict=false 容忍被掐断的尾块（C2）。
    if let Some((event, data)) = sse_block_parts(sse_blocks.remainder()) {
        process_event(&event, &data, false)?;
    }

    if !saw_choice {
        return Err(ProxyError::TransformError(
            "No chat completion choices in upstream SSE".to_string(),
        ));
    }
    // 完成性守卫：close-delimited 响应的中途截断在字节层不可检测，缺少
    // finish_reason 与 [DONE] 两个完成证据时按截断处理，避免把半截内容
    // 包装成"看起来成功"的响应静默返回（比 422 更难诊断的失败形态）。
    if finish_reason.is_null() && !saw_done {
        return Err(ProxyError::TransformError(
            "Upstream SSE stream appears truncated (no finish_reason or [DONE] marker)".to_string(),
        ));
    }

    // tool_calls 终结化：全空壳（index 空洞或未收到任何字段）直接丢弃（避免幽灵
    // tool_use）；缺 id/name 的按原始 index 回填合成值（对齐 streaming.rs 的
    // tool_call_{idx}/unknown_tool）——空 id 会破坏 Claude 的 tool_use_id ↔
    // tool_result 回程
    let tool_calls: Vec<Value> = tool_calls
        .into_iter()
        .filter(|(_, tc)| {
            tc["id"].as_str().is_some_and(|s| !s.is_empty())
                || tc["function"]["name"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                || tc["function"]["arguments"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
        })
        .map(|(index, mut tc)| {
            if tc["id"].as_str().is_none_or(str::is_empty) {
                tc["id"] = json!(format!("tool_call_{index}"));
            }
            if tc["function"]["name"].as_str().is_none_or(str::is_empty) {
                tc["function"]["name"] = json!("unknown_tool");
            }
            tc
        })
        .collect();

    let mut message = serde_json::Map::new();
    message.insert("role".to_string(), json!("assistant"));
    message.insert("content".to_string(), json!(content));
    if !reasoning_content.is_empty() {
        message.insert("reasoning_content".to_string(), json!(reasoning_content));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".to_string(), Value::Array(tool_calls));
    }

    // 上游未回传有效 id 时合成 UUID：留 null/"" 会让下游 dedup_request_id 退化为
    // 常量 "session:" 全局碰撞，INSERT OR REPLACE 静默覆盖前序 usage 行、少计成本（C9）。
    let id = if envelope_value_meaningful(&id) {
        id
    } else {
        json!(uuid::Uuid::new_v4().to_string())
    };

    let mut response = json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [{
            "index": 0,
            "message": Value::Object(message),
            "finish_reason": finish_reason,
        }],
    });
    if !usage.is_null() {
        response["usage"] = usage;
    }
    Ok(response)
}

/// envelope 字段是否"有意义"：过滤 null、空串与数值 0（含浮点 0.0——Azure
/// content-filter 前置块的占位值），避免占位值抢先冻结 id/model/created。
fn envelope_value_meaningful(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        Value::Number(n) => n.as_f64() != Some(0.0),
        _ => true,
    }
}

/// 合并单条 tool_calls 增量到按 index 聚合的 BTreeMap：OpenAI 流式把 id/name 放
/// 首个增量、arguments 分片下发，按 delta.index 定位目标；缺 index 时退到所在数组
/// 中的位置（message 形态的完整 tool_calls 常不带 index，按 0 会互相覆盖）。
fn merge_tool_call_delta(
    tool_calls: &mut std::collections::BTreeMap<usize, Value>,
    delta: &Value,
    fallback_index: usize,
) {
    let index = delta
        .get("index")
        .and_then(|i| i.as_u64())
        .map(|i| i as usize)
        .unwrap_or(fallback_index);
    let target = tool_calls.entry(index).or_insert_with(|| {
        json!({
            "id": "",
            "type": "function",
            "function": {"name": "", "arguments": ""}
        })
    });
    if let Some(v) = delta
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        target["id"] = json!(v);
    }
    if let Some(func) = delta.get("function") {
        if let Some(name) = func
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            target["function"]["name"] = json!(name);
        }
        // arguments：string 直接拼接；object/array 序列化后拼接——非流 message
        // 快照常把 arguments 作对象回传（OpenAI 兼容偏差），只认 string 会丢参数
        // 致工具空输入执行（C16）
        match func.get("arguments") {
            Some(Value::String(args)) => {
                if let Some(existing) = target["function"]["arguments"].as_str() {
                    target["function"]["arguments"] = json!(format!("{existing}{args}"));
                }
            }
            Some(v @ (Value::Object(_) | Value::Array(_))) => {
                let serialized = serde_json::to_string(v).unwrap_or_default();
                if let Some(existing) = target["function"]["arguments"].as_str() {
                    target["function"]["arguments"] = json!(format!("{existing}{serialized}"));
                }
            }
            _ => {}
        }
    }
}

fn endpoint_with_query(uri: &axum::http::Uri, endpoint: &str) -> String {
    match uri.query() {
        Some(query) => format!("{endpoint}?{query}"),
        None => endpoint.to_string(),
    }
}

// ============================================================================
// Codex API 处理器
// ============================================================================

/// 处理 /v1/chat/completions 请求（OpenAI Chat Completions API - Codex CLI）
pub async fn handle_chat_completions(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    let (parts, req_body) = request.into_parts();
    let uri = parts.uri;
    let headers = parts.headers;
    let extensions = parts.extensions;
    let body_bytes = read_request_body_limited(req_body, MAX_REQUEST_BODY_BYTES).await?;
    let body: Value = serde_json::from_slice(&body_bytes)
        .map_err(|e| ProxyError::InvalidRequest(format!("Failed to parse request body: {e}")))?;

    let mut body = body;
    let stack = match resolve_stack_target(&state, &AppType::Codex, &mut body) {
        Ok(stack) => stack,
        Err(response) => return Ok(*response),
    };
    let mut ctx = RequestContext::new_with_stack(
        &state,
        &body,
        &headers,
        AppType::Codex,
        "Codex",
        "codex",
        stack,
    )
    .await?;
    let endpoint = endpoint_with_query(&uri, "/chat/completions");

    let is_stream = body
        .get("stream")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let forwarder = ctx.create_forwarder(&state);
    let mut result = match forwarder
        .forward_with_retry(
            &AppType::Codex,
            &endpoint,
            ForwardBody::from_parsed(body, body_bytes),
            headers,
            extensions,
            ctx.get_providers(),
        )
        .await
    {
        Ok(result) => result,
        Err(mut err) => {
            if let Some(provider) = err.provider.take() {
                ctx.provider = provider;
            }
            ctx.outbound_model = err.outbound_model.take();
            log_forward_error(&state, &ctx, is_stream, &err.error).await;
            return Err(err.error);
        }
    };

    let connection_guard = result.connection_guard.take();
    ctx.provider = result.provider;
    let response = result.response;

    process_response(
        response,
        &ctx,
        &state,
        &OPENAI_PARSER_CONFIG,
        is_stream,
        connection_guard,
    )
    .await
}

/// Responses 的 WebSocket 握手（GET 升级请求）：本地代理只讲 HTTP/SSE，回 426。Codex 内置
/// 的 openai 默认先连 WebSocket，握手拿到 426 就在本会话里改走 HTTP，其它失败要把重试
/// 用完才回退。
pub async fn handle_responses_websocket() -> (StatusCode, Json<Value>) {
    (
        StatusCode::UPGRADE_REQUIRED,
        Json(json!({
            "error": {
                "type": "invalid_request_error",
                "code": "websocket_not_supported",
                "message": "CC Switch local routing does not support Responses over WebSocket; use HTTP",
            }
        })),
    )
}

/// 处理 /v1/responses 请求（OpenAI Responses API - Codex CLI 透传）
pub async fn handle_responses(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_responses_for_app(
        state,
        request,
        AppType::Codex,
        "Codex",
        "codex",
        ResponsesEndpoint::Responses,
    )
    .await
}

pub async fn handle_grokbuild_responses(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_responses_for_app(
        state,
        request,
        AppType::GrokBuild,
        "Grok Build",
        "grokbuild",
        ResponsesEndpoint::Responses,
    )
    .await
}

/// Responses 的两个入口：普通回合 `/responses`，和远程压缩接口 `/responses/compact`。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ResponsesEndpoint {
    Responses,
    Compact,
}

impl ResponsesEndpoint {
    fn path(self) -> &'static str {
        match self {
            Self::Responses => "/responses",
            Self::Compact => "/responses/compact",
        }
    }
}

async fn handle_responses_for_app(
    state: ProxyState,
    request: axum::extract::Request,
    app_type: AppType,
    tag: &'static str,
    app_type_str: &'static str,
    responses_endpoint: ResponsesEndpoint,
) -> Result<axum::response::Response, ProxyError> {
    let (parts, req_body) = request.into_parts();
    let uri = parts.uri;
    let headers = parts.headers;
    let extensions = parts.extensions;
    let body_bytes = read_request_body_limited(req_body, MAX_REQUEST_BODY_BYTES).await?;
    let body: Value = serde_json::from_slice(&body_bytes)
        .map_err(|e| ProxyError::InvalidRequest(format!("Failed to parse request body: {e}")))?;

    let mut body = body;
    // 换模型触发的回合前压缩：失败后要改发给新模型，先留一份原始请求（都是引用计数或小对象）。
    let preturn_switch = (matches!(app_type, AppType::Codex)
        && responses_endpoint == ResponsesEndpoint::Responses)
        .then(|| codex_preturn_reroute::switch_compaction_thread(&body, &headers))
        .flatten()
        .map(|thread_id| PreturnSwitchReplay {
            thread_id,
            client_model: body
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            headers: headers.clone(),
            extensions: extensions.clone(),
            bytes: body_bytes.clone(),
        });
    let endpoint = endpoint_with_query(&uri, responses_endpoint.path());
    let is_stream = body
        .get("stream")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let forwarded = match resolve_stack_target(&state, &app_type, &mut body) {
        // 上一轮的聚合模型解不出来（成员被移除、删除，或已经退出聚合）：这次压缩哪儿也
        // 发不出去，同样改发给新模型；不是这种请求、或改投不成，照旧报「模型不存在」。
        // 读不出路由状态（500）不算：那时也不知道该改发给谁。
        Err(rejected) => {
            let rerouted = match preturn_switch {
                Some(replay) if rejected.status() == StatusCode::BAD_REQUEST => {
                    let failed = FailedPreturnCompaction {
                        tag,
                        app_type_str,
                        target: None,
                    };
                    reroute_preturn_switch_compaction(&state, replay, failed, &endpoint, is_stream)
                        .await
                }
                _ => None,
            };
            match rerouted {
                Some(rerouted) => rerouted,
                None => return Ok(*rejected),
            }
        }
        Ok(stack) => {
            let mut ctx = RequestContext::new_with_stack(
                &state,
                &body,
                &headers,
                app_type.clone(),
                tag,
                app_type_str,
                stack,
            )
            .await?;
            let tool_context = transform_codex_chat::build_codex_tool_context_from_request(&body);
            let namespace_restore_map =
                transform_codex_responses_namespace::namespace_restore_map(&body);

            let forwarder = ctx.create_forwarder(&state);
            match forwarder
                .forward_with_retry(
                    &app_type,
                    &endpoint,
                    ForwardBody::from_parsed(body, body_bytes),
                    headers,
                    extensions,
                    ctx.get_providers(),
                )
                .await
            {
                Ok(result) => ForwardedResponses {
                    ctx,
                    result,
                    tool_context,
                    namespace_restore_map,
                },
                Err(mut err) => {
                    if let Some(provider) = err.provider.take() {
                        ctx.provider = provider;
                    }
                    ctx.outbound_model = err.outbound_model.take();
                    log_forward_error(&state, &ctx, is_stream, &err.error).await;
                    let rerouted = match preturn_switch {
                        Some(replay) if codex_preturn_reroute::worth_rerouting(&err.error) => {
                            let failed = FailedPreturnCompaction {
                                tag,
                                app_type_str,
                                target: Some((&ctx.provider, ctx.outbound_model.as_deref())),
                            };
                            reroute_preturn_switch_compaction(
                                &state, replay, failed, &endpoint, is_stream,
                            )
                            .await
                        }
                        _ => None,
                    };
                    // 改投也没成：报上一轮那家的错，那才是会话卡住的原因。
                    match rerouted {
                        Some(rerouted) => rerouted,
                        None => {
                            if app_type == AppType::Codex {
                                if let Some(response) = codex_context_overflow_response(
                                    &ctx.request_model,
                                    &endpoint,
                                    &err.error,
                                    is_stream,
                                ) {
                                    return Ok(response);
                                }
                            }
                            return Err(err.error);
                        }
                    }
                }
            }
        }
    };
    let ForwardedResponses {
        mut ctx,
        mut result,
        tool_context: codex_tool_context,
        namespace_restore_map,
    } = forwarded;
    // V2 压缩回合走的是普通 `/responses`；`/responses/compact` 原样透传。
    let compaction_request = responses_endpoint == ResponsesEndpoint::Responses
        && codex_tool_context.is_compaction_request();

    let connection_guard = result.connection_guard.take();
    let codex_upstream_format = result.codex_upstream_format;
    ctx.outbound_model = result.outbound_model.take();
    ctx.provider = result.provider;
    let response = result.response;

    // 跟随上游 cc-switch 1c82b8a3：如果该 Codex provider 的真实上游走 OpenAI
    // Chat Completions，把上游回来的 Chat 响应/SSE 翻译回 Responses 格式再返给客户端。
    // 按这次请求实际用的上游格式（托管 Copilot 按模型选），不按静态 apiFormat 推断。
    if codex_upstream_format == Some(CodexUpstreamFormat::ChatCompletions) {
        return handle_codex_chat_to_responses_transform(
            response,
            &ctx,
            &state,
            is_stream,
            codex_tool_context,
            connection_guard,
        )
        .await;
    }
    if codex_upstream_format == Some(CodexUpstreamFormat::Anthropic) {
        return handle_codex_anthropic_to_responses_transform(
            response,
            &ctx,
            &state,
            is_stream,
            codex_tool_context,
            connection_guard,
        )
        .await;
    }
    if codex_upstream_format == Some(CodexUpstreamFormat::GeminiNative) {
        return handle_codex_gemini_to_responses_transform(
            response,
            &ctx,
            &state,
            is_stream,
            codex_tool_context,
            responses_endpoint,
            connection_guard,
        )
        .await;
    }
    if compaction_request
        && matches!(app_type, AppType::Codex)
        && !super::providers::is_codex_official_provider(&ctx.provider)
    {
        return handle_codex_native_compaction_response(response, &ctx, &state, connection_guard)
            .await;
    }
    // 原生 Responses 直连需要改写响应的三种情况：xAI 或经 OpenCode 的 Muse 还原展开的
    // function-call 名称；xAI 改写整数值浮点工具参数（请求没有 namespace 工具时同样需要）；
    // Grok Build（含第三方卡）补 Grok CLI 必需的字段（annotations、arguments、sequence_number）。
    let restore_namespaces = super::providers::provider_needs_responses_namespace_flatten(
        &ctx.provider,
        ctx.outbound_model.as_deref(),
    );
    let xai_sanitize = super::providers::provider_needs_xai_responses_sanitize(
        &ctx.provider,
        ctx.outbound_model.as_deref(),
    );
    let rewrite_options = NativeResponsesRewriteOptions {
        restore_namespaces,
        xai_sanitize,
        grokbuild_compat: matches!(app_type, AppType::GrokBuild),
    };
    if should_use_native_responses_compat(
        rewrite_options.restore_namespaces || rewrite_options.xai_sanitize,
        rewrite_options.grokbuild_compat,
    ) {
        return handle_codex_xai_native_responses_rewrite(
            response,
            &ctx,
            &state,
            is_stream,
            connection_guard,
            namespace_restore_map,
            rewrite_options,
        )
        .await;
    }

    if super::providers::provider_needs_responses_late_arguments_repair(&ctx.provider) {
        return handle_codex_late_arguments_repair(
            response,
            &ctx,
            &state,
            is_stream,
            connection_guard,
        )
        .await;
    }

    process_response(
        response,
        &ctx,
        &state,
        &CODEX_PARSER_CONFIG,
        is_stream,
        connection_guard,
    )
    .await
}

/// 处理 /v1/responses/compact 请求（OpenAI Responses Compact API - Codex CLI 透传）
pub async fn handle_responses_compact(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_responses_for_app(
        state,
        request,
        AppType::Codex,
        "Codex",
        "codex",
        ResponsesEndpoint::Compact,
    )
    .await
}

/// Codex 独立 Alpha Search 协议透传。
///
/// 该请求不能转换为 Chat Completions 或 Anthropic Messages，因此只复用
/// Provider 选择、模型映射、认证、故障转移和用量日志链路。
pub async fn handle_alpha_search(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_codex_standalone_passthrough(state, request, "/alpha/search").await
}

/// Handle Codex's legacy Images API endpoint for built-in ImageGen.
pub async fn handle_images_generations(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_codex_standalone_passthrough(state, request, "/images/generations").await
}

/// Codex 内置 ImageGen 的 Images API 编辑端点。
///
/// ImageGen 引用已有图片（显式文件路径或最近生成的 N 张）时改走 `/images/edits`，
/// 请求体同样是带 data-URL 图片的普通 JSON，因此复用独立透传链路，仅上游路径不同。
pub async fn handle_images_edits(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_codex_standalone_passthrough(state, request, "/images/edits").await
}

async fn handle_codex_standalone_passthrough(
    state: ProxyState,
    request: axum::extract::Request,
    canonical_endpoint: &'static str,
) -> Result<axum::response::Response, ProxyError> {
    let (parts, req_body) = request.into_parts();
    let uri = parts.uri;
    let headers = parts.headers;
    let extensions = parts.extensions;
    let body_bytes = read_request_body_limited(req_body, MAX_REQUEST_BODY_BYTES).await?;
    let body: Value = serde_json::from_slice(&body_bytes)
        .map_err(|e| ProxyError::InvalidRequest(format!("Failed to parse request body: {e}")))?;

    let mut body = body;
    let stack = match resolve_stack_target(&state, &AppType::Codex, &mut body) {
        Ok(stack) => stack,
        Err(response) => return Ok(*response),
    };
    let mut ctx = RequestContext::new_with_stack(
        &state,
        &body,
        &headers,
        AppType::Codex,
        "Codex",
        "codex",
        stack,
    )
    .await?;
    let endpoint = endpoint_with_query(&uri, canonical_endpoint);

    let forwarder = ctx.create_forwarder(&state);
    let mut result = match forwarder
        .forward_with_retry(
            &AppType::Codex,
            &endpoint,
            ForwardBody::from_parsed(body, body_bytes),
            headers,
            extensions,
            ctx.get_providers(),
        )
        .await
    {
        Ok(result) => result,
        Err(mut err) => {
            if let Some(provider) = err.provider.take() {
                ctx.provider = provider;
            }
            ctx.outbound_model = err.outbound_model.take();
            log_forward_error(&state, &ctx, false, &err.error).await;
            return Err(err.error);
        }
    };

    let connection_guard = result.connection_guard.take();
    ctx.provider = result.provider;
    process_response(
        result.response,
        &ctx,
        &state,
        &CODEX_PARSER_CONFIG,
        false,
        connection_guard,
    )
    .await
}

pub async fn handle_grokbuild_responses_compact(
    State(state): State<ProxyState>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    handle_responses_for_app(
        state,
        request,
        AppType::GrokBuild,
        "Grok Build",
        "grokbuild",
        ResponsesEndpoint::Compact,
    )
    .await
}

/// Copilot 原生 Responses 流会给同一 output_index 换不同 item ID，Codex 会把流式文本和
/// 完成项当成两条消息；只对 Copilot 卡按 output_index 固定首个 ID（见 #7977）。
fn codex_native_responses_stream(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
) -> std::pin::Pin<Box<dyn futures::Stream<Item = Result<Bytes, std::io::Error>> + Send>> {
    let stream = response.bytes_stream();
    if ctx.app_type_str == "codex"
        && ProviderKind::declared(&ctx.provider) == Some(ProviderKind::GitHubCopilot)
    {
        Box::pin(super::providers::copilot_responses::create_stable_item_id_stream(stream))
    } else {
        Box::pin(stream)
    }
}

async fn handle_codex_native_compaction_response(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Result<axum::response::Response, ProxyError> {
    let status = response.status();
    // 错误体和非流式响应照常透传：Codex 的压缩请求总是流式，错误交给它按原样重试。
    if !status.is_success() || !response.is_sse() {
        return process_response(
            response,
            ctx,
            state,
            &CODEX_PARSER_CONFIG,
            false,
            connection_guard,
        )
        .await;
    }

    let mut headers = response.headers().clone();
    strip_entity_headers_for_rebuilt_body(&mut headers);
    let mut builder = axum::response::Response::builder().status(status);
    for (key, value) in &headers {
        builder = builder.header(key, value);
    }
    let builder = builder.header(axum::http::header::CONTENT_TYPE, "text/event-stream");

    let (response, terminal_hook) = response.take_success_terminal_hook();
    let compaction_stream = super::providers::codex_compaction::create_native_compaction_sse_stream(
        codex_native_responses_stream(response, ctx),
    );
    let usage_collector = create_usage_collector(ctx, state, status.as_u16(), &CODEX_PARSER_CONFIG);
    let logged_stream = create_logged_passthrough_stream_with_terminal_hook(
        compaction_stream,
        ctx.tag,
        Some(usage_collector),
        ctx.streaming_timeout_config(),
        connection_guard,
        terminal_hook,
    );

    builder
        .body(axum::body::Body::from_stream(logged_stream))
        .map_err(|e| {
            log::error!("[{}] 构建压缩回合流式响应失败: {e}", ctx.tag);
            ProxyError::Internal(format!("Failed to build streaming response: {e}"))
        })
}

/// Repair tool-call identity (name / call_id) and empty arguments on native third-party
/// Responses stream end events.
async fn handle_codex_late_arguments_repair(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    is_stream: bool,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Result<axum::response::Response, ProxyError> {
    let status = response.status();
    if !status.is_success() || !response.is_sse() {
        return process_response(
            response,
            ctx,
            state,
            &CODEX_PARSER_CONFIG,
            is_stream,
            connection_guard,
        )
        .await;
    }
    let mut headers = response.headers().clone();
    strip_entity_headers_for_rebuilt_body(&mut headers);
    let mut builder = axum::response::Response::builder().status(status);
    for (key, value) in &headers {
        builder = builder.header(key, value);
    }
    let (response, terminal_hook) = response.take_success_terminal_hook();
    let stream = super::providers::responses_late_arguments::create_late_arguments_repair_stream(
        codex_native_responses_stream(response, ctx),
    );
    let usage_collector = create_usage_collector(ctx, state, status.as_u16(), &CODEX_PARSER_CONFIG);
    let logged_stream = create_logged_passthrough_stream_with_terminal_hook(
        stream,
        ctx.tag,
        Some(usage_collector),
        ctx.streaming_timeout_config(),
        connection_guard,
        terminal_hook,
    );
    builder
        .body(axum::body::Body::from_stream(logged_stream))
        .map_err(|e| ProxyError::Internal(format!("Failed to build streaming response: {e}")))
}

/// 原生 Responses 响应要做哪些改写。
#[derive(Clone, Copy, Debug)]
struct NativeResponsesRewriteOptions {
    /// 还原展开的 `function_call` 名称（xAI 或经 OpenCode 的 Muse）。
    restore_namespaces: bool,
    /// xAI 专用：改写整数值浮点工具参数。
    xai_sanitize: bool,
    /// 补 Grok CLI 必需的字段（annotations、arguments、sequence_number）。
    grokbuild_compat: bool,
}

/// 原生 Responses 上游（xAI 直连或经 Copilot、经 OpenCode 的 Muse）与 Grok Build 的响应处理，
/// 按 [`NativeResponsesRewriteOptions`] 改写。错误响应原样透传，用量统计与
/// `process_response` 一致。
async fn handle_codex_xai_native_responses_rewrite(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    is_stream: bool,
    connection_guard: Option<ActiveConnectionGuard>,
    restore_map: std::collections::HashMap<
        String,
        transform_codex_responses_namespace::NamespacedName,
    >,
    options: NativeResponsesRewriteOptions,
) -> Result<axum::response::Response, ProxyError> {
    let NativeResponsesRewriteOptions {
        restore_namespaces,
        xai_sanitize,
        grokbuild_compat,
    } = options;
    let status = response.status();
    if !status.is_success() {
        return process_response(
            response,
            ctx,
            state,
            &CODEX_PARSER_CONFIG,
            is_stream,
            connection_guard,
        )
        .await;
    }

    let (response, mut terminal_hook) = response.take_success_terminal_hook();

    // 流式请求的上游没给 Content-Type 时仍是 SSE：当 JSON 缓冲会卡住客户端，也跳过全部改写。
    if is_sse_response(&response, is_stream) {
        // 改写后的流长度会变：去掉 content-length 等实体头再转发。
        let mut headers = response.headers().clone();
        strip_entity_headers_for_rebuilt_body(&mut headers);
        let mut builder = axum::response::Response::builder().status(status);
        for (key, value) in &headers {
            builder = builder.header(key, value);
        }

        // Copilot：先固定 item ID，再补迟到的工具参数，最后还原 Grok 工具名；
        // 直连 xAI 保持原有处理链。为补必需字段进来的非 xAI 第三方 Grok Build 卡
        // 也要保留迟到参数修复（原本由 handle_codex_late_arguments_repair 处理）。
        let stream = codex_native_responses_stream(response, ctx);
        let needs_late_arguments_repair = (ctx.app_type_str == "codex"
            && ctx.provider.is_github_copilot())
            || (!xai_sanitize
                && super::providers::provider_needs_responses_late_arguments_repair(&ctx.provider));
        let stream: std::pin::Pin<
            Box<dyn futures::Stream<Item = Result<Bytes, std::io::Error>> + Send>,
        > = if needs_late_arguments_repair {
            Box::pin(
                super::providers::responses_late_arguments::create_late_arguments_repair_stream(
                    stream,
                ),
            )
        } else {
            stream
        };
        let stream = transform_codex_responses_xai_sanitize::create_xai_native_responses_sse_stream(
            stream,
            restore_map,
            restore_namespaces,
            xai_sanitize,
            grokbuild_compat,
        );
        let usage_collector =
            create_usage_collector(ctx, state, status.as_u16(), &CODEX_PARSER_CONFIG);
        let stream = create_logged_passthrough_stream_with_terminal_hook(
            stream,
            ctx.tag,
            Some(usage_collector),
            ctx.streaming_timeout_config(),
            connection_guard,
            terminal_hook,
        );
        return builder
            .body(axum::body::Body::from_stream(stream))
            .map_err(|e| ProxyError::Internal(format!("Failed to build streaming response: {e}")));
    }

    let body_timeout =
        if ctx.app_config.auto_failover_enabled && ctx.app_config.non_streaming_timeout > 0 {
            std::time::Duration::from_secs(ctx.app_config.non_streaming_timeout as u64)
        } else {
            std::time::Duration::ZERO
        };
    let (mut headers, status, body) = read_decoded_body(response, ctx.tag, body_timeout).await?;
    if crate::proxy::response_processor::terminal_json_response_succeeded(&body) {
        if let Some(hook) = terminal_hook.take() {
            hook().await;
        }
    }
    let body = match serde_json::from_slice::<Value>(&body) {
        Ok(mut value) => {
            if restore_namespaces {
                transform_codex_responses_namespace::restore_response_namespaces(
                    &mut value,
                    &restore_map,
                );
            }
            if xai_sanitize {
                transform_codex_responses_xai_sanitize::normalize_xai_function_call_integer_arguments(
                    &mut value,
                );
            }
            if grokbuild_compat {
                super::providers::transform_native_responses::ensure_required_response_fields(
                    &mut value,
                );
            }
            Bytes::from(serde_json::to_vec(&value).map_err(|e| {
                ProxyError::TransformError(format!(
                    "Failed to serialize compatible Responses response: {e}"
                ))
            })?)
        }
        Err(_) => body,
    };
    strip_entity_headers_for_rebuilt_body(&mut headers);
    process_response(
        super::hyper_client::ProxyResponse::buffered(status, headers, body),
        ctx,
        state,
        &CODEX_PARSER_CONFIG,
        false,
        connection_guard,
    )
    .await
}

fn should_use_native_responses_compat(native_compat: bool, grokbuild_compat: bool) -> bool {
    native_compat || grokbuild_compat
}

// ---------------------------------------------------------------------------
// Codex Chat Completions ↔ Responses 翻译（跟随上游 cc-switch 1c82b8a3 + 79d6486e + 09f67c1b）
//
// 触发条件：Codex provider 配置为 `apiFormat=openai_chat` 或 base_url 直接是
// /chat/completions，并且客户端访问的是 Responses 端点。forwarder 已经在出站
// 时把请求 body 从 Responses 转成 Chat、把 endpoint 改写到 /chat/completions；
// 这里负责把上游回来的 Chat 响应（JSON 或 SSE）再翻译成 Responses 格式给客户端。
//
// 简化点（vs 上游 src-tauri）：
// - 暂不接入 usage 收集（先走透传），待后续在 SseUsageCollector 上补 codex 流
//   事件解析器 + 非流式 TokenUsage 记录
// ---------------------------------------------------------------------------
/// Codex 只把 `response.failed` 流里的上下文超限当成要压缩的信号：光是 HTTP 400，即使错误码
/// 对，在它看来也只是无效请求。上游输入超限（HTTP 400，错误体规整后是
/// `context_length_exceeded`，见 [`transform_codex_chat::chat_error_to_response_error`]）时，
/// 流式的 Responses 请求改回一个失败的流，让 Codex 裁掉历史后重试。别的错误、非流式请求和
/// 其他端点照旧透传上游错误。
fn codex_context_overflow_response(
    model: &str,
    endpoint: &str,
    error: &ProxyError,
    is_stream: bool,
) -> Option<axum::response::Response> {
    let ProxyError::UpstreamError {
        status: 400,
        body: Some(body),
    } = error
    else {
        return None;
    };
    if !is_stream
        || !matches!(
            endpoint.split('?').next(),
            Some("/responses" | "/v1/responses")
        )
    {
        return None;
    }
    let parsed = serde_json::from_str::<Value>(body).unwrap_or_else(|_| json!(body));
    let mut normalized = transform_codex_chat::chat_error_to_response_error(Some(&parsed));
    if normalized.pointer("/error/code").and_then(Value::as_str) != Some("context_length_exceeded")
    {
        return None;
    }
    normalized["error"]["upstream_status"] = json!(400);
    let response = json!({
        "id": format!("resp_{}", uuid::Uuid::new_v4().simple()),
        "object": "response",
        "created_at": chrono::Utc::now().timestamp(),
        "status": "failed",
        "model": model,
        "output": [],
        "error": normalized["error"],
    });
    Some(
        (
            StatusCode::OK,
            [
                (axum::http::header::CONTENT_TYPE, "text/event-stream"),
                (axum::http::header::CACHE_CONTROL, "no-cache"),
            ],
            super::providers::codex_responses_sse::response_failed(&response),
        )
            .into_response(),
    )
}

async fn handle_codex_chat_to_responses_transform(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    is_stream: bool,
    codex_tool_context: transform_codex_chat::CodexToolContext,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Result<axum::response::Response, ProxyError> {
    let status = response.status();

    // 失败响应原样透传（让客户端看到真实上游错误）
    if !status.is_success() {
        return process_response(
            response,
            ctx,
            state,
            &CODEX_PARSER_CONFIG,
            false,
            connection_guard,
        )
        .await;
    }
    let (response, mut terminal_hook) = response.take_success_terminal_hook();

    if is_stream || response.is_sse() {
        let stream = response.bytes_stream();
        let sse_stream =
            create_responses_sse_stream_from_chat_with_context(stream, codex_tool_context);
        let sse_stream = stamp_sequence_numbers(sse_stream);

        let usage_collector = Some(create_usage_collector(
            ctx,
            state,
            status.as_u16(),
            &CODEX_PARSER_CONFIG,
        ));

        let logged_stream = create_logged_passthrough_stream_with_terminal_hook(
            sse_stream,
            ctx.tag,
            usage_collector,
            ctx.streaming_timeout_config(),
            connection_guard,
            terminal_hook,
        );

        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            "Content-Type",
            axum::http::HeaderValue::from_static("text/event-stream"),
        );
        headers.insert(
            "Cache-Control",
            axum::http::HeaderValue::from_static("no-cache"),
        );

        let body = axum::body::Body::from_stream(logged_stream);
        return Ok((headers, body).into_response());
    }

    // 非流式：读 body → 解析 Chat JSON → 转 Responses JSON → 返回；guard 持有到转换完成。
    let _connection_guard = connection_guard;
    let body_timeout =
        if ctx.app_config.auto_failover_enabled && ctx.app_config.non_streaming_timeout > 0 {
            std::time::Duration::from_secs(ctx.app_config.non_streaming_timeout as u64)
        } else {
            std::time::Duration::ZERO
        };
    let (mut response_headers, status, body_bytes) =
        read_decoded_body(response, ctx.tag, body_timeout).await?;
    let body_str = String::from_utf8_lossy(&body_bytes);
    let chat_response: Value = serde_json::from_slice(&body_bytes).map_err(|e| {
        log::error!("[Codex] 解析 Chat 上游响应失败: {e}, body: {body_str}");
        ProxyError::TransformError(format!("Failed to parse upstream chat response: {e}"))
    })?;
    let successful_terminal =
        terminal_hook.is_some() && terminal_value_response_succeeded(&chat_response);
    // 上游 #8528：上游已经为这次请求计费，即使输出转换失败（只有推理、截断或空回合）
    // 也要记下用量；转换失败时同步写入再返回错误，成功时照常后台写入。
    let chat_response = transform::unwrap_chat_completion_envelope(chat_response);
    let usage = chat_response.get("usage").and_then(|usage| {
        TokenUsage::from_codex_response(&json!({
            "id": chat_response["id"].as_str().filter(|id| !id.is_empty())
                .map(|id| transform_codex_chat::response_id_from_chat_id(Some(id))),
            "model": chat_response.get("model"),
            "usage": transform_codex_chat::chat_usage_to_responses_usage(Some(usage)),
        }))
    });
    // 转换会消费 chat_response，先取上游回报的速度档
    let speed = response_speed(&chat_response).unwrap_or(ctx.requested_speed);
    let converted = transform_codex_chat::chat_completion_to_response_with_context(
        chat_response,
        &codex_tool_context,
    );

    if let Some(usage) = usage.filter(TokenUsage::has_billable_tokens) {
        let model = usage
            .model
            .clone()
            .filter(|model| !model.is_empty())
            .or_else(|| ctx.outbound_model.clone())
            .unwrap_or_else(|| ctx.request_model.clone());
        let request_model = ctx.request_model.clone();
        let reasoning_effort = ctx.reasoning_effort.clone();
        let app_type_str = ctx.app_type_str;
        let write = {
            let state = state.clone();
            let provider_id = ctx.provider.id.clone();
            let rates = crate::provider::billing_rates(&ctx.provider);
            let latency_ms = ctx.latency_ms();
            async move {
                log_usage(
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
                    None,
                    false,
                    status.as_u16(),
                )
                .await;
            }
        };
        if converted.is_err() {
            write.await;
        } else {
            tokio::spawn(write);
        }
    }
    let responses_response = converted.inspect_err(|error| {
        log::error!("[Codex] Chat → Responses 响应转换失败: {error}");
    })?;
    if successful_terminal {
        if let Some(hook) = terminal_hook.take() {
            hook().await;
        }
    }

    strip_entity_headers_for_rebuilt_body(&mut response_headers);

    let mut builder = axum::response::Response::builder().status(status);
    for (key, value) in response_headers.iter() {
        builder = builder.header(key, value);
    }
    builder = builder.header("content-type", "application/json");

    let response_body = serde_json::to_vec(&responses_response).map_err(|e| {
        log::error!("[Codex] 序列化 Responses 响应失败: {e}");
        ProxyError::TransformError(format!("Failed to serialize responses response: {e}"))
    })?;

    builder
        .body(axum::body::Body::from(response_body))
        .map_err(|e| {
            log::error!("[Codex] 构建 Responses 响应失败: {e}");
            ProxyError::Internal(format!("Failed to build response: {e}"))
        })
}

async fn handle_codex_anthropic_to_responses_transform(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    is_stream: bool,
    codex_tool_context: transform_codex_chat::CodexToolContext,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Result<axum::response::Response, ProxyError> {
    let status = response.status();
    if !status.is_success() {
        return process_response(
            response,
            ctx,
            state,
            &CODEX_PARSER_CONFIG,
            false,
            connection_guard,
        )
        .await;
    }
    let (response, mut terminal_hook) = response.take_success_terminal_hook();

    if response.is_sse() || (is_stream && !response.is_json()) {
        let stream = response.bytes_stream();
        let sse_stream =
            create_responses_sse_stream_from_anthropic_with_context(stream, codex_tool_context);
        let sse_stream = stamp_sequence_numbers(sse_stream);
        let logged_stream = create_logged_passthrough_stream_with_terminal_hook(
            sse_stream,
            ctx.tag,
            Some(create_usage_collector(
                ctx,
                state,
                status.as_u16(),
                &CODEX_PARSER_CONFIG,
            )),
            ctx.streaming_timeout_config(),
            connection_guard,
            terminal_hook,
        );
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("text/event-stream"),
        );
        headers.insert(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-cache"),
        );
        return Ok((headers, axum::body::Body::from_stream(logged_stream)).into_response());
    }

    let body_timeout =
        if ctx.app_config.auto_failover_enabled && ctx.app_config.non_streaming_timeout > 0 {
            std::time::Duration::from_secs(ctx.app_config.non_streaming_timeout as u64)
        } else {
            std::time::Duration::ZERO
        };
    let (mut response_headers, status, body_bytes) =
        read_decoded_body(response, ctx.tag, body_timeout).await?;
    let body_text = String::from_utf8_lossy(&body_bytes);
    let anthropic_response: Value = match serde_json::from_slice(&body_bytes) {
        Ok(value) => value,
        Err(_)
            if body_text.lines().any(|line| {
                line.trim_start().starts_with("event:") || line.trim_start().starts_with("data:")
            }) =>
        {
            transform_codex_anthropic::anthropic_sse_to_message_value(&body_text)?
        }
        Err(error) => {
            log::error!(
                "[Codex] 解析 Anthropic 上游响应失败: {error}, body_bytes={}",
                body_bytes.len()
            );
            return Err(ProxyError::TransformError(format!(
                "Failed to parse upstream anthropic response: {error}"
            )));
        }
    };

    if is_stream {
        let events =
            responses_sse_events_from_anthropic_message(&anthropic_response, codex_tool_context);
        let sse_stream = futures::stream::iter(events.into_iter().map(Ok::<Bytes, std::io::Error>));
        let sse_stream = stamp_sequence_numbers(sse_stream);
        let logged_stream = create_logged_passthrough_stream_with_terminal_hook(
            sse_stream,
            ctx.tag,
            Some(create_usage_collector(
                ctx,
                state,
                status.as_u16(),
                &CODEX_PARSER_CONFIG,
            )),
            ctx.streaming_timeout_config(),
            connection_guard,
            terminal_hook,
        );
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("text/event-stream"),
        );
        headers.insert(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-cache"),
        );
        return Ok((headers, axum::body::Body::from_stream(logged_stream)).into_response());
    }

    // 非流式：guard 持有到转换完成。
    let _connection_guard = connection_guard;
    let successful_terminal =
        terminal_hook.is_some() && terminal_value_response_succeeded(&anthropic_response);
    let responses_response =
        transform_codex_anthropic::anthropic_response_to_responses_with_context(
            anthropic_response,
            &codex_tool_context,
        )?;
    if successful_terminal {
        if let Some(hook) = terminal_hook.take() {
            hook().await;
        }
    }
    strip_entity_headers_for_rebuilt_body(&mut response_headers);

    let mut builder = axum::response::Response::builder().status(status);
    for (key, value) in response_headers.iter() {
        builder = builder.header(key, value);
    }
    builder
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            serde_json::to_vec(&responses_response).map_err(|error| {
                ProxyError::TransformError(format!(
                    "Failed to serialize responses response: {error}"
                ))
            })?,
        ))
        .map_err(|error| ProxyError::Internal(format!("Failed to build response: {error}")))
}

/// 换模型触发的回合前压缩失败后，重发这次请求要用的东西（见 `codex_preturn_reroute`）。
struct PreturnSwitchReplay {
    thread_id: String,
    /// 客户端发来的模型名：上一轮的模型，聚合成员带着 `ccs-` 前缀。
    client_model: String,
    headers: axum::http::HeaderMap,
    extensions: axum::http::Extensions,
    bytes: Bytes,
}

/// 一次 `/responses` 请求转发成功后，接着处理响应要用的东西。改投过的话，都是按新模型那份
/// 请求算的。
struct ForwardedResponses {
    ctx: RequestContext,
    result: ForwardResult,
    tool_context: transform_codex_chat::CodexToolContext,
    namespace_restore_map:
        std::collections::HashMap<String, transform_codex_responses_namespace::NamespacedName>,
}

/// 失败的那次回合前压缩：日志标签，以及它发给了谁（解析模型时就被拒的没有）。
struct FailedPreturnCompaction<'a> {
    tag: &'static str,
    app_type_str: &'static str,
    target: Option<(&'a crate::provider::Provider, Option<&'a str>)>,
}

/// 把失败的回合前压缩改发给用户新选的模型（上游 #8911，原理见 `codex_preturn_reroute`）。
///
/// 聚合模式下，旧的那家用不了或已移出聚合都改投。退出聚合之后只管一种：上一轮用的是聚合
/// 模型，带 `ccs-` 前缀的名字解析时就被拒了，这次压缩哪儿也发不出去；改发给当前路由的那家，
/// 也就是这一轮接着要去的地方。普通模型名已经发给了当前路由，失败了没有别处可改投。
///
/// 查不到新模型、新模型解不出来、或它就是刚失败的那一个时返回 `None`，调用方照旧报原来的错。
async fn reroute_preturn_switch_compaction(
    state: &ProxyState,
    replay: PreturnSwitchReplay,
    failed: FailedPreturnCompaction<'_>,
    endpoint: &str,
    is_stream: bool,
) -> Option<ForwardedResponses> {
    let app_type = AppType::Codex;
    if failed.target.is_some() && !crate::mode::stack::stack_mode_now(&app_type) {
        return None;
    }
    let thread_id = replay.thread_id.clone();
    let selected =
        tokio::task::spawn_blocking(move || codex_preturn_reroute::selected_model(&thread_id))
            .await
            .ok()
            .flatten();
    let Some(selected) = selected else {
        log::info!(
            "[{}] 回合前压缩失败，但查不到会话 {} 新选的模型，不改投",
            failed.tag,
            replay.thread_id
        );
        return None;
    };
    if selected == replay.client_model {
        return None;
    }

    let mut body: Value = serde_json::from_slice(&replay.bytes).ok()?;
    body["model"] = Value::String(selected.clone());
    // 新模型是聚合成员就解到那一家，普通模型名走默认那家；解不出来（成员已移除）就不改投。
    let stack = resolve_stack_target(state, &app_type, &mut body).ok()?;
    let mut ctx = RequestContext::new_with_stack(
        state,
        &body,
        &replay.headers,
        app_type.clone(),
        failed.tag,
        failed.app_type_str,
        stack,
    )
    .await
    .ok()?;
    let upstream_model = body.get("model").and_then(Value::as_str);
    if failed.target.is_some_and(|(provider, model)| {
        provider.id == ctx.provider.id && model.is_some() && model == upstream_model
    }) {
        // 两个名字落到同一家的同一个模型上：再发一次也是同样的结果。
        return None;
    }
    if !super::providers::is_codex_official_provider(&ctx.provider) {
        codex_preturn_reroute::drop_previous_model_tool_carriers(&mut body);
    }
    log::info!(
        "[{}] 回合前压缩在上一轮的模型 {}{} 失败，改发给会话新选的模型 {}（{}）",
        failed.tag,
        replay.client_model,
        failed
            .target
            .map(|(provider, _)| format!("（{}）", provider.name))
            .unwrap_or_default(),
        selected,
        ctx.provider.name
    );

    let tool_context = transform_codex_chat::build_codex_tool_context_from_request(&body);
    let namespace_restore_map = transform_codex_responses_namespace::namespace_restore_map(&body);
    // 重试时从字节重建请求体，所以字节也要是改过的这一份。
    let bytes = Bytes::from(serde_json::to_vec(&body).ok()?);
    let forwarder = ctx.create_forwarder(state);
    let outcome = forwarder
        .forward_with_retry(
            &app_type,
            endpoint,
            ForwardBody::from_parsed(body, bytes),
            replay.headers,
            replay.extensions,
            ctx.get_providers(),
        )
        .await;
    match outcome {
        Ok(result) => Some(ForwardedResponses {
            ctx,
            result,
            tool_context,
            namespace_restore_map,
        }),
        Err(mut err) => {
            if let Some(provider) = err.provider.take() {
                ctx.provider = provider;
            }
            ctx.outbound_model = err.outbound_model.take();
            log::warn!(
                "[{}] 回合前压缩改发给 {} 也失败: {}",
                ctx.tag,
                selected,
                err.error
            );
            log_forward_error(state, &ctx, is_stream, &err.error).await;
            None
        }
    }
}

/// Codex / Grok Build（Responses）↔ Gemini Native 上游的响应转换。
///
/// 独立压缩（`/responses/compact`）固定走非流式；上游没给出完整摘要时先记用量再报错。
async fn handle_codex_gemini_to_responses_transform(
    response: super::hyper_client::ProxyResponse,
    ctx: &RequestContext,
    state: &ProxyState,
    is_stream: bool,
    mut codex_tool_context: transform_codex_chat::CodexToolContext,
    responses_endpoint: ResponsesEndpoint,
    connection_guard: Option<ActiveConnectionGuard>,
) -> Result<axum::response::Response, ProxyError> {
    let standalone_compaction = responses_endpoint == ResponsesEndpoint::Compact;
    let is_stream = is_stream && !standalone_compaction;
    if standalone_compaction {
        codex_tool_context.mark_compaction_request();
    }
    let status = response.status();
    if !status.is_success() {
        return process_response(
            response,
            ctx,
            state,
            &CODEX_PARSER_CONFIG,
            false,
            connection_guard,
        )
        .await;
    }
    let (response, mut terminal_hook) = response.take_success_terminal_hook();

    let fallback_model = ctx
        .outbound_model
        .clone()
        .or_else(|| (!ctx.request_model.is_empty()).then(|| ctx.request_model.clone()));
    // 会话 ID 不是客户端给的就不存 thoughtSignature，避免串到别的会话。
    let shadow_session_id = ctx.session_client_provided.then(|| ctx.session_id.clone());

    let upstream_is_sse = response.is_sse();
    if is_stream && (upstream_is_sse || !response.is_json()) {
        let sse_stream = create_responses_sse_stream_from_gemini(
            response.bytes_stream(),
            codex_tool_context,
            Some(state.gemini_shadow.clone()),
            Some(ctx.provider.id.clone()),
            shadow_session_id,
            fallback_model,
        );
        return Ok(build_codex_gemini_sse_response(
            sse_stream,
            ctx,
            state,
            status,
            connection_guard,
            terminal_hook,
            CodexGeminiStreamTiming::Streamed,
        ));
    }

    let body_timeout =
        if ctx.app_config.auto_failover_enabled && ctx.app_config.non_streaming_timeout > 0 {
            std::time::Duration::from_secs(ctx.app_config.non_streaming_timeout as u64)
        } else {
            std::time::Duration::ZERO
        };
    let (mut response_headers, status, body_bytes) =
        read_decoded_body(response, ctx.tag, body_timeout).await?;
    let body_str = String::from_utf8_lossy(&body_bytes);
    let gemini_response: Value = match serde_json::from_slice(&body_bytes) {
        Ok(value) => value,
        Err(_) if upstream_is_sse || body_looks_like_sse(&body_str) => {
            if !upstream_is_sse {
                log::warn!("[Codex] 上游的 Gemini SSE 没有标 Content-Type，改为聚合后再转换");
            }
            transform_codex_gemini::gemini_sse_to_response_value(&body_str).inspect_err(|e| {
                log::error!("[Codex] 聚合 Gemini SSE 响应失败: {e}");
            })?
        }
        Err(e) => {
            log::error!(
                "[Codex] 解析 Gemini 上游响应失败: {e}, body_bytes={}",
                body_bytes.len()
            );
            return Err(ProxyError::TransformError(format!(
                "Failed to parse upstream gemini response: {e}"
            )));
        }
    };

    if is_stream {
        let events = responses_sse_events_from_gemini_response(
            gemini_response,
            &codex_tool_context,
            Some(state.gemini_shadow.as_ref()),
            Some(&ctx.provider.id),
            shadow_session_id.as_deref(),
            fallback_model.as_deref(),
        )?;
        let sse_stream = futures::stream::iter(events.into_iter().map(Ok::<Bytes, std::io::Error>));
        return Ok(build_codex_gemini_sse_response(
            sse_stream,
            ctx,
            state,
            status,
            connection_guard,
            terminal_hook,
            CodexGeminiStreamTiming::Buffered,
        ));
    }

    // 非流式：guard 持有到转换完成。
    let _connection_guard = connection_guard;
    let mut responses_response = transform_codex_gemini::gemini_response_to_responses_with_shadow(
        gemini_response,
        &codex_tool_context,
        Some(state.gemini_shadow.as_ref()),
        Some(&ctx.provider.id),
        shadow_session_id.as_deref(),
        fallback_model.as_deref(),
    )
    .inspect_err(|e| {
        log::error!("[Codex] Gemini → Responses 响应转换失败: {e}");
    })?;

    let succeeded = terminal_value_response_succeeded(&responses_response);
    let failed_compaction = standalone_compaction && !succeeded;
    if let Some(usage) = TokenUsage::from_codex_response_auto(&responses_response)
        .filter(TokenUsage::has_billable_tokens)
    {
        let model = responses_response
            .get("model")
            .and_then(Value::as_str)
            .filter(|model| !model.is_empty())
            .map(str::to_string)
            .or_else(|| ctx.outbound_model.clone())
            .unwrap_or_else(|| ctx.request_model.clone());
        let request_model = ctx.request_model.clone();
        let reasoning_effort = ctx.reasoning_effort.clone();
        let app_type_str = ctx.app_type_str;
        let write = {
            let state = state.clone();
            let provider_id = ctx.provider.id.clone();
            let rates = crate::provider::billing_rates(&ctx.provider);
            let latency_ms = ctx.latency_ms();
            async move {
                log_usage(
                    &state,
                    &provider_id,
                    rates,
                    SpeedTier::Standard,
                    app_type_str,
                    &model,
                    &request_model,
                    reasoning_effort.as_deref(),
                    usage,
                    latency_ms,
                    None,
                    false,
                    status.as_u16(),
                )
                .await;
            }
        };
        if failed_compaction {
            write.await;
        } else {
            tokio::spawn(write);
        }
    }

    if failed_compaction {
        return Err(ProxyError::TransformError(
            "Gemini did not complete the compaction summary".to_string(),
        ));
    }
    if standalone_compaction {
        responses_response["object"] = json!("response.compaction");
        responses_response["created_at"] = json!(chrono::Utc::now().timestamp());
    }
    if succeeded {
        if let Some(hook) = terminal_hook.take() {
            hook().await;
        }
    }

    strip_entity_headers_for_rebuilt_body(&mut response_headers);
    strip_hop_by_hop_response_headers(&mut response_headers);
    // Builder::header 是追加语义，不先删会和上游的 Content-Type 重复。
    response_headers.remove(axum::http::header::CONTENT_TYPE);

    let mut builder = axum::response::Response::builder().status(status);
    for (key, value) in response_headers.iter() {
        builder = builder.header(key, value);
    }
    builder
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            serde_json::to_vec(&responses_response).map_err(|error| {
                ProxyError::TransformError(format!(
                    "Failed to serialize responses response: {error}"
                ))
            })?,
        ))
        .map_err(|error| ProxyError::Internal(format!("Failed to build response: {error}")))
}

/// Gemini 上游转换后的流怎么算首字时间。
#[derive(Clone, Copy)]
enum CodexGeminiStreamTiming {
    /// 上游真的在流式输出。
    Streamed,
    /// 上游回了整包 JSON，事件是一次性合成的，没有首字时间可言。
    Buffered,
}

impl CodexGeminiStreamTiming {
    fn first_token_ms(self, events: &[Value], measured_ms: Option<u64>) -> Option<u64> {
        match self {
            Self::Buffered => None,
            // 转换后的流只看得到可见输出：隐藏思考照样计费，工具调用在流末尾一次性发出。
            // 两者都照常计费，但只有纯文本回答才计生成速度。
            Self::Streamed => measured_ms.filter(|_| {
                events.iter().any(|event| {
                    let Some(response) = event.get("response") else {
                        return false;
                    };
                    response.get("status").and_then(Value::as_str) == Some("completed")
                        && response
                            .pointer("/usage/output_tokens_details/reasoning_tokens")
                            .and_then(Value::as_u64)
                            == Some(0)
                        && response
                            .get("output")
                            .and_then(Value::as_array)
                            .is_some_and(|items| {
                                !items.is_empty()
                                    && items.iter().all(|item| {
                                        item.get("type").and_then(Value::as_str) == Some("message")
                                    })
                            })
                })
            }),
        }
    }
}

fn build_codex_gemini_sse_response(
    sse_stream: impl futures::Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static,
    ctx: &RequestContext,
    state: &ProxyState,
    status: StatusCode,
    connection_guard: Option<ActiveConnectionGuard>,
    terminal_hook: Option<super::hyper_client::SuccessTerminalHook>,
    timing: CodexGeminiStreamTiming,
) -> axum::response::Response {
    let logging_enabled = state
        .config
        .try_read()
        .map(|config| config.enable_logging)
        .unwrap_or(true);
    let usage_collector = logging_enabled.then(|| {
        let state = state.clone();
        let provider_id = ctx.provider.id.clone();
        let rates = crate::provider::billing_rates(&ctx.provider);
        let request_model = ctx.request_model.clone();
        let reasoning_effort = ctx.reasoning_effort.clone();
        let fallback_model = ctx
            .outbound_model
            .clone()
            .unwrap_or_else(|| ctx.request_model.clone());
        let app_type_str = ctx.app_type_str;
        let start_time = ctx.start_time;
        SseUsageCollector::new_for_converted_stream(
            start_time,
            Some(codex_stream_usage_event_filter),
            move |events, first_token_ms| {
                let first_token_ms = timing.first_token_ms(&events, first_token_ms);
                let usage = TokenUsage::from_codex_stream_events_auto(&events).unwrap_or_default();
                if !usage.has_billable_tokens() {
                    log::debug!("[Codex] 转换后的流没有用量，不记录");
                    return;
                }
                let model = usage
                    .model
                    .clone()
                    .filter(|model| !model.is_empty())
                    .unwrap_or_else(|| fallback_model.clone());
                let latency_ms = start_time.elapsed().as_millis() as u64;
                let state = state.clone();
                let provider_id = provider_id.clone();
                let request_model = request_model.clone();
                let reasoning_effort = reasoning_effort.clone();
                tokio::spawn(async move {
                    log_usage(
                        &state,
                        &provider_id,
                        rates,
                        SpeedTier::Standard,
                        app_type_str,
                        &model,
                        &request_model,
                        reasoning_effort.as_deref(),
                        usage,
                        latency_ms,
                        first_token_ms,
                        true,
                        status.as_u16(),
                    )
                    .await;
                });
            },
        )
    });
    let logged_stream = create_logged_passthrough_stream_with_terminal_hook(
        stamp_sequence_numbers(sse_stream),
        ctx.tag,
        usage_collector,
        ctx.streaming_timeout_config(),
        connection_guard,
        terminal_hook,
    );
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/event-stream"),
            (axum::http::header::CACHE_CONTROL, "no-cache"),
        ],
        axum::body::Body::from_stream(logged_stream),
    )
        .into_response()
}

// ============================================================================
// Gemini API 处理器
// ============================================================================

/// 处理 Gemini API 请求（透传，包括查询参数）
pub async fn handle_gemini(
    State(state): State<ProxyState>,
    uri: axum::http::Uri,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    let (parts, req_body) = request.into_parts();
    let headers = parts.headers;
    let extensions = parts.extensions;
    let body_bytes = read_request_body_limited(req_body, MAX_REQUEST_BODY_BYTES).await?;
    let body: Value = serde_json::from_slice(&body_bytes)
        .map_err(|e| ProxyError::InvalidRequest(format!("Failed to parse request body: {e}")))?;

    // Gemini 的模型名称在 URI 中
    let mut ctx = RequestContext::new(&state, &body, &headers, AppType::Gemini, "Gemini", "gemini")
        .await?
        .with_model_from_uri(&uri);
    // 提取完整的路径和查询参数
    let endpoint = uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or(uri.path());

    let is_stream = body
        .get("stream")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let forwarder = ctx.create_forwarder(&state);
    let mut result = match forwarder
        .forward_with_retry(
            &AppType::Gemini,
            endpoint,
            ForwardBody::from_parsed(body, body_bytes),
            headers,
            extensions,
            ctx.get_providers(),
        )
        .await
    {
        Ok(result) => result,
        Err(mut err) => {
            if let Some(provider) = err.provider.take() {
                ctx.provider = provider;
            }
            ctx.outbound_model = err.outbound_model.take();
            log_forward_error(&state, &ctx, is_stream, &err.error).await;
            return Err(err.error);
        }
    };

    let connection_guard = result.connection_guard.take();
    ctx.provider = result.provider;
    let response = result.response;

    process_response(
        response,
        &ctx,
        &state,
        &GEMINI_PARSER_CONFIG,
        is_stream,
        connection_guard,
    )
    .await
}

/// genai 路径里的模型名（`.../models/<模型>:<动作>`），没有时为 `None`。
fn gemini_model_from_path(path: &str) -> Option<String> {
    let rest = path.split_once("/models/")?.1;
    let model = rest.split([':', '/', '?']).next().unwrap_or(rest);
    (!model.is_empty()).then(|| model.to_string())
}

/// Antigravity 路由模式的入口（`/agy/v1beta/*`、`/agy/v1/*`）：去掉 `/agy` 前缀后原样转给
/// 路由那家，genai 和 openai 两种协议都不转格式。
///
/// 路由那家限定了模型时，genai 的 `GET /v1beta/models` 由代理按那家的模型表现场回答：
/// 契约里不写 `models`（写了 agy 不再问上游，换一家就得改客户端文件），换路由时 agy
/// 下次刷新模型就看到新的一份。openai 协议的模型表写在契约里；没填模型时契约里没有，agy 会问
/// `GET /v1/models`，聚合模式下由代理接上其余成员的模型。
///
/// 与上游的差异：Web 的 `forward_with_retry` 不带 HTTP 方法，用转发器的
/// [`super::forwarder::RequestForwarder::method`] 原样转 GET 等请求。
pub async fn handle_agy(
    State(state): State<ProxyState>,
    uri: axum::http::Uri,
    request: axum::extract::Request,
) -> Result<axum::response::Response, ProxyError> {
    use crate::live::project::agy as agy_project;

    let (parts, req_body) = request.into_parts();
    let method = parts.method.clone();
    let headers = parts.headers;
    let extensions = parts.extensions;
    let body_bytes = read_request_body_limited(req_body, MAX_REQUEST_BODY_BYTES).await?;
    let mut body: Value = if body_bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body_bytes)
            .map_err(|e| ProxyError::InvalidRequest(format!("Failed to parse request body: {e}")))?
    };
    let mut body_bytes = body_bytes;

    let mut path = uri
        .path()
        .strip_prefix(agy_project::PROXY_PREFIX)
        .unwrap_or(uri.path())
        .to_string();
    // 聚合模型：先换成成员的上游模型名（可能还带着变体的 `@effort-<档位>`），下面再处理变体。
    let stack = match resolve_agy_stack_target(&state, &mut path, &mut body) {
        Ok(stack) => stack,
        Err(rejected) => return Ok(*rejected),
    };
    let mut body_changed = stack.is_some() && !path.starts_with("/v1beta/");
    // 客户端选的模型（变体还带着 `@effort-<档位>`），用量的 `request_model` 记它，看得出选了哪档
    // （和会话导入一致）。genai 在路径里，openai 在请求体里。
    let client_model = if path.starts_with("/v1beta/") {
        gemini_model_from_path(&path)
    } else {
        body.get("model")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    // 推理强度变体：去掉 `@effort-<档位>`、覆盖强度。只有改过才重写 body 字节（重试按字节重放）。
    if let Some((rewritten, level)) =
        crate::proxy::providers::agy::rewrite_effort_variant(&path, &mut body)
    {
        log::debug!("[agy] effort variant {level}: {path} -> {rewritten}");
        path = rewritten;
        body_changed = true;
    }
    if body_changed && !body.is_null() {
        body_bytes = serde_json::to_vec(&body)
            .map_err(|e| ProxyError::Internal(format!("Failed to encode request body: {e}")))?
            .into();
    }
    let path = path.as_str();
    let genai = path.starts_with("/v1beta/");
    let endpoint = endpoint_with_query(&uri, path);

    let mut ctx = RequestContext::new_with_stack(
        &state,
        &body,
        &headers,
        AppType::Agy,
        "Antigravity",
        "agy",
        stack,
    )
    .await?;
    // genai 发往上游的模型（改写后的路径里，变体已去掉标记）。请求体里没有 `model`，转发器
    // 取不到出站模型，用量按它记；`request_model` 是客户端选的（聚合请求留着 `ccs-` id）。
    let genai_upstream_model = if genai {
        gemini_model_from_path(path)
    } else {
        None
    };
    if !ctx.is_stack {
        if let Some(model) = client_model {
            ctx.request_model = model;
        } else if genai {
            ctx.request_model = genai_upstream_model
                .clone()
                .unwrap_or_else(|| "unknown".to_string());
        }
    }
    if genai {
        // 用量记成会话日志里的那一步，会话导入见到同 ID 就跳过（openai 请求没有会话标识，
        // 成功的不记，见 `log_usage_internal`）
        ctx.usage_request_id = crate::proxy::providers::agy::session_usage_id(path, &body);
    }

    if method == axum::http::Method::GET
        && (path == "/v1beta/models"
            || (path == "/v1/models"
                && agy_project::openai_uses_discovery(&ctx.provider.settings_config)))
    {
        // 聚合模式下其余成员的模型接在后面。路由那家没限定模型时，先照常取上游的列表再接。
        let stack_models = agy_stack_model_entries(&state);
        if genai {
            if let Some(mut list) = agy_project::genai_model_list(&ctx.provider.settings_config) {
                append_genai_models(&mut list, &stack_models);
                return Ok(Json(list).into_response());
            }
        }
        if !stack_models.is_empty() {
            return agy_upstream_model_list_with(
                &state,
                ctx,
                &endpoint,
                headers,
                extensions,
                stack_models,
            )
            .await;
        }
    }

    let is_stream = super::upstream_stream_mode::client_wants_streaming(&endpoint, &body);

    let forwarder = ctx.create_forwarder(&state).method(method);
    let mut result = match forwarder
        .forward_with_retry(
            &AppType::Agy,
            &endpoint,
            ForwardBody::from_parsed(body, body_bytes),
            headers,
            extensions,
            ctx.get_providers(),
        )
        .await
    {
        Ok(result) => result,
        Err(mut err) => {
            if let Some(provider) = err.provider.take() {
                ctx.provider = provider;
            }
            // genai 请求体没有 `model`，失败行也要记上游名，不然会落回带 `@effort-<档位>` 的
            // `request_model`，按模型统计多出一行
            ctx.outbound_model = err
                .outbound_model
                .take()
                .or_else(|| genai_upstream_model.clone());
            log_forward_error(&state, &ctx, is_stream, &err.error).await;
            return Err(err.error);
        }
    };

    let connection_guard = result.connection_guard.take();
    ctx.outbound_model = result.outbound_model.take().or(genai_upstream_model);
    ctx.provider = result.provider;
    let response = result.response;

    let parser = if genai {
        &GEMINI_PARSER_CONFIG
    } else {
        &OPENAI_PARSER_CONFIG
    };
    process_response(response, &ctx, &state, parser, is_stream, connection_guard).await
}

/// Antigravity 的聚合模型（`mode::stack`）：请求带 `ccs-<key>--<模型>` 时查出成员，把路径
/// （genai）或请求体的 `model`（openai）换成上游名。解不出来按客户端的协议直接返回错误，
/// 不回落到默认路由。普通模型名不读任何状态。
fn resolve_agy_stack_target(
    state: &ProxyState,
    path: &mut String,
    body: &mut Value,
) -> Result<Option<crate::mode::stack::StackTarget>, Box<axum::response::Response>> {
    use crate::mode::stack::{self, Decoded, Resolved};
    use crate::proxy::providers::agy;

    let Some(model) = agy::request_model_id(path, body) else {
        return Ok(None);
    };
    if matches!(stack::decode(&AppType::Agy, &model), Decoded::Plain) {
        return Ok(None);
    }
    let resolved = stack::resolve(
        &state.db,
        &crate::live::engine::DeviceStore::for_device(),
        &AppType::Agy,
        &model,
    )
    .map_err(|error| Box::new(ProxyError::DatabaseError(error.to_string()).into_response()))?;
    match resolved {
        Resolved::Plain => Ok(None),
        Resolved::Hit(target) => {
            *path = agy::replace_request_model(path, body, &target.upstream_model);
            Ok(Some(*target))
        }
        Resolved::Miss(miss) => {
            let message = miss.message(&AppType::Agy, &model);
            log::warn!("[agy] {message}");
            // genai 用 Google API 的错误信封，openai 用 OpenAI 的
            let body = if path.starts_with("/v1beta/") {
                json!({"error": {"code": 400, "message": message, "status": "INVALID_ARGUMENT"}})
            } else {
                stack_miss_body(&AppType::Agy, &message)
            };
            Err(Box::new(
                (StatusCode::BAD_REQUEST, Json(body)).into_response(),
            ))
        }
    }
}

/// 聚合模式下其余成员的模型（契约条目的形状，接到列表里时再按协议转换）。不在聚合模式时为空。
fn agy_stack_model_entries(state: &ProxyState) -> Vec<Value> {
    crate::mode::stack::agy_published_now(&state.db).unwrap_or_else(|error| {
        log::warn!("[agy] 读取聚合模型失败，只返回默认供应商的: {error}");
        Vec::new()
    })
}

fn append_genai_models(list: &mut Value, entries: &[Value]) {
    if let Some(list) = list.get_mut("models").and_then(Value::as_array_mut) {
        list.extend(crate::live::project::agy::genai_models_of(entries.iter()));
    }
}

/// 聚合模式下向默认那家取模型列表的总时限。agy 1.5.25 总共只等 15 秒，留出余量把成员的模型
/// 返回给它。
const AGY_MODEL_LIST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// 路由那家没限定模型、聚合模式又有成员时：向上游取模型列表，把成员的模型接在后面。
///
/// genai 的取法和 agy 直连时一样：先问 `/v1beta/models`，失败、为空或读不懂再问 `/v1/models`，
/// 两种返回形状都认。openai 只问原来的 `/v1/models`（保留查询参数）。都取不到时只返回成员的模型：
/// 成员和这家的上游无关，不该跟着一起消失（agy 拿不到列表会退回自带的 Gemini 3，上游 #10238）。
async fn agy_upstream_model_list_with(
    state: &ProxyState,
    ctx: RequestContext,
    endpoint: &str,
    headers: axum::http::HeaderMap,
    extensions: axum::http::Extensions,
    stack_models: Vec<Value>,
) -> Result<axum::response::Response, ProxyError> {
    let genai = endpoint.starts_with("/v1beta/");
    let fetch = async {
        for endpoint in std::iter::once(endpoint).chain(genai.then_some("/v1/models")) {
            let result = ctx
                .create_forwarder(state)
                .method(axum::http::Method::GET)
                .forward_with_retry(
                    &AppType::Agy,
                    endpoint,
                    ForwardBody::from_parsed(Value::Null, Bytes::new()),
                    headers.clone(),
                    extensions.clone(),
                    ctx.get_providers(),
                )
                .await;
            let decoded = match result {
                Ok(result) => {
                    read_decoded_body(result.response, ctx.tag, std::time::Duration::ZERO).await
                }
                Err(err) => {
                    log_forward_error(state, &ctx, false, &err.error).await;
                    Err(err.error)
                }
            };
            match decoded {
                Ok((_, _, bytes)) => {
                    let list = if genai {
                        genai_list_from_upstream(&bytes)
                    } else {
                        serde_json::from_slice(&bytes).ok()
                    };
                    if let Some(list) = list {
                        return Some(list);
                    }
                    log::warn!("[agy] {endpoint} 返回的不是模型列表");
                }
                Err(error) => log::warn!("[agy] 取默认供应商的模型列表失败: {error}"),
            }
        }
        None
    };
    let mut list = tokio::time::timeout(AGY_MODEL_LIST_TIMEOUT, fetch)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            log::warn!("[agy] 默认供应商的模型列表取不到，只返回聚合成员的模型");
            if genai {
                json!({ "models": [] })
            } else {
                json!({ "object": "list", "data": [] })
            }
        });
    if genai {
        append_genai_models(&mut list, &stack_models);
    } else {
        append_openai_models(&mut list, &stack_models);
    }
    Ok(Json(list).into_response())
}

/// agy 1.6.1 读 `/v1/models` 时也优先认 Gemini 的 `models[].name`，其次才是 `data[].id`；有一个
/// ID 不是字符串就丢掉整张表。所以只留有效条目，上游的其他字段照旧保留。
fn append_openai_models(list: &mut Value, entries: &[Value]) {
    let has_id = |entry: &Value, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|id| !id.trim().is_empty())
    };
    if let Some(models) = list
        .get_mut("models")
        .and_then(Value::as_array_mut)
        .filter(|models| models.iter().any(|entry| has_id(entry, "name")))
    {
        models.retain(|entry| has_id(entry, "name"));
        models.extend(crate::live::project::agy::genai_models_of(entries.iter()));
        return;
    }
    let members = entries.iter().filter_map(|entry| {
        let id = entry.get("modelId")?.as_str()?;
        Some(json!({ "id": id, "object": "model" }))
    });
    if let Some(data) = list.get_mut("data").and_then(Value::as_array_mut) {
        data.retain(|entry| has_id(entry, "id"));
        data.extend(members);
        list["object"] = json!("list");
    } else {
        log::warn!("[agy] /v1/models 返回的不是模型列表，只返回聚合成员的模型");
        *list = json!({ "object": "list", "data": members.collect::<Vec<_>>() });
    }
}

/// 上游的模型列表：Gemini 的 `models` 原样用，OpenAI 的 `data[].id` 换成 Gemini 的形状。
/// 空列表和别的形状返回 `None`。
fn genai_list_from_upstream(bytes: &[u8]) -> Option<Value> {
    let list: Value = serde_json::from_slice(bytes).ok()?;
    let non_empty = |key| list.get(key)?.as_array().filter(|items| !items.is_empty());
    if non_empty("models").is_some() {
        return Some(list);
    }
    let models: Vec<Value> = non_empty("data")?
        .iter()
        .filter_map(|entry| Some(json!({"name": format!("models/{}", entry.get("id")?.as_str()?)})))
        .collect();
    (!models.is_empty()).then(|| json!({ "models": models }))
}

// ============================================================================
// 使用量记录（保留用于 Claude 转换逻辑）
// ============================================================================

async fn log_forward_error(
    state: &ProxyState,
    ctx: &RequestContext,
    is_streaming: bool,
    error: &ProxyError,
) {
    use super::usage::logger::UsageLogger;

    let status_code = map_proxy_error_to_status(error);
    let error_message = get_error_message(error);
    let request_id = uuid::Uuid::new_v4().to_string();

    // #7818：错误行的写入同样要拿 Database 的阻塞锁并做磁盘 IO，
    // 移到阻塞线程池执行，避免卡住 tokio worker。
    let db = state.db.clone();
    let provider_id = ctx.provider.id.clone();
    let app_type = ctx.app_type_str.to_string();
    let request_model = ctx.request_model.clone();
    let reasoning_effort = ctx.reasoning_effort.clone();
    // 记实际发往上游的模型名（与成功行同口径），映射前就失败的回落到请求名。
    let model = ctx
        .outbound_model
        .clone()
        .unwrap_or_else(|| request_model.clone());
    let session_id = ctx.session_id.clone();
    let latency_ms = ctx.latency_ms();
    let write = tokio::task::spawn_blocking(move || {
        UsageLogger::new(&db)
            .with_reasoning_effort(reasoning_effort.as_deref())
            .log_error_with_context(
                request_id,
                provider_id,
                app_type,
                model,
                request_model,
                status_code,
                error_message,
                latency_ms,
                is_streaming,
                Some(session_id),
                None,
            )
    });
    if let Err(e) = write.await.unwrap_or_else(|e| {
        Err(crate::error::AppError::Database(format!(
            "usage 记录任务失败: {e}"
        )))
    }) {
        log::warn!("记录失败请求日志失败: {e}");
    }
}

/// 记录请求使用量
#[allow(clippy::too_many_arguments)]
async fn log_usage(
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
) {
    use super::usage::logger::UsageLogger;

    let dedup_scope = super::usage::parser::dedup_scope_for_app(app_type, provider_id);
    let request_id = usage.dedup_request_id(dedup_scope);

    // #7818：使用量写入要拿 Database 的单把 std::sync::Mutex<Connection> 并做磁盘 IO，
    // 移到阻塞线程池执行；计费模式读取走同一把锁，一并移入。
    let db = state.db.clone();
    let provider_id = provider_id.to_string();
    let app_type = app_type.to_string();
    let model = model.to_string();
    let request_model = request_model.to_string();
    let reasoning_effort = reasoning_effort.map(str::to_owned);
    let write = tokio::task::spawn_blocking(move || {
        let logger = UsageLogger::new(&db)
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
            None,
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

/// Codex 拉模型列表（`GET /models`）：有 CC Switch 的目录就回它。没有目录、路由的是官方卡时，
/// 转给官方上游（见 [`super::codex_models_passthrough`]）：官方列表按账号返回，Codex 自带的
/// 列表缺账号专属的模型和 Daybreak 权限。
///
/// Claude Code 的模型发现也打到这里：按 [`is_claude_model_discovery`] 认出来，返回
/// Anthropic 形状的 Stack 模型列表。
pub async fn handle_models(
    State(state): State<ProxyState>,
    uri: axum::http::Uri,
    headers: axum::http::HeaderMap,
) -> Result<axum::response::Response, ProxyError> {
    if is_claude_model_discovery(&uri, &headers) {
        return Ok(Json(claude_model_discovery(&state)).into_response());
    }
    let config_dir = crate::codex_config::get_codex_config_dir();
    let active_catalog_path = match crate::codex_config::read_codex_config_text() {
        Ok(config_text) => {
            crate::codex_config::resolve_cc_switch_catalog_path(&config_text, &config_dir)
        }
        Err(_) => None,
    };

    let catalog = if let Some(catalog_path) =
        active_catalog_path.as_ref().filter(|path| path.exists())
    {
        match crate::codex_config::read_codex_model_catalog_text(catalog_path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                log::warn!("[models] 目录文件不是合法 JSON，返回空目录: {error}");
                json!({"models": []})
            }),
            Err(error) => {
                log::warn!("[models] 拒绝读取越界或过大的目录文件: {error}");
                json!({"models": []})
            }
        }
    } else {
        if let Some(response) =
            super::codex_models_passthrough::forward_if_official_route(&state.db, &uri, &headers)
                .await
        {
            return Ok(response);
        }
        if let Some(catalog_path) = active_catalog_path.as_ref() {
            log::warn!(
                "[models] 目录文件不存在，返回空目录: {}",
                catalog_path.display()
            );
        } else {
            log::info!(
                "[models] stale guard: catalog not served (model_catalog_json not set to cc-switch catalog)"
            );
        }
        json!({"models": []})
    };
    Ok(Json(catalog).into_response())
}

// ============================================================================
// Stack 模型
// ============================================================================

/// Claude Code 的模型发现请求：`GET /v1/models?limit=1000`，经 Anthropic SDK 发出，带
/// `anthropic-version`。Codex 取目录时两者都没有（它带的是 `client_version`）。
fn is_claude_model_discovery(uri: &axum::http::Uri, headers: &axum::http::HeaderMap) -> bool {
    if headers.contains_key("anthropic-version") {
        return true;
    }
    let query = uri.query().unwrap_or_default();
    let has = |name: &str| {
        query
            .split('&')
            .any(|pair| pair.split('=').next() == Some(name))
    };
    has("limit") && !has("client_version")
}

/// Claude Code 的 Stack 模型列表（Anthropic 形状）。只读数据库和 `live-state.json`，不做网络
/// 请求：客户端只等 3 秒。不在代理模式、名单为空时返回空列表。
fn claude_model_discovery(state: &ProxyState) -> Value {
    let models = crate::mode::stack::claude_published_now(&state.db).unwrap_or_else(|error| {
        log::warn!("[Claude] 读取 Stack 模型失败，返回空列表: {error}");
        Vec::new()
    });
    let data: Vec<Value> = models
        .into_iter()
        .map(|model| {
            json!({
                "type": "model",
                "id": model.id,
                "display_name": model.display_name,
                "description": model.description,
            })
        })
        .collect();
    json!({
        "data": data,
        "has_more": false,
    })
}

/// Stack 模型（`mode::stack`）：请求带保留前缀的模型 id 时，查出 Stack 里的那一家，把请求体的
/// `model` 换成上游名。解不出来（成员已移除、供应商已删除、key 没登记）就按客户端的协议
/// 直接返回错误，不回落到默认路由。
///
/// 只对 Claude Code 和 Codex 生效：同一个 handler 也服务 Claude Desktop、Grok Build，
/// 它们的模型名不解码。普通模型名不读任何状态，路由请求的路径不变。
///
/// `Err` 是在进入路由之前就拒绝的请求，直接返回给客户端（装箱：`Response` 太大）。
fn resolve_stack_target(
    state: &ProxyState,
    app_type: &AppType,
    body: &mut Value,
) -> Result<Option<crate::mode::stack::StackTarget>, Box<axum::response::Response>> {
    use crate::mode::stack::{self, Decoded, Resolved};

    let Some(model) = body.get("model").and_then(Value::as_str) else {
        return Ok(None);
    };
    if matches!(stack::decode(app_type, model), Decoded::Plain) {
        return Ok(None);
    }
    let model = model.to_string();
    let resolved = stack::resolve(
        &state.db,
        &crate::live::engine::DeviceStore::for_device(),
        app_type,
        &model,
    )
    .map_err(|error| Box::new(ProxyError::DatabaseError(error.to_string()).into_response()))?;
    match resolved {
        Resolved::Plain => Ok(None),
        Resolved::Hit(target) => {
            body["model"] = Value::String(target.upstream_model.clone());
            Ok(Some(*target))
        }
        Resolved::Miss(miss) => {
            let message = miss.message(app_type, &model);
            log::warn!("[{}] {message}", app_type.as_str());
            let body = stack_miss_body(app_type, &message);
            Err(Box::new(
                (StatusCode::BAD_REQUEST, Json(body)).into_response(),
            ))
        }
    }
}

/// Stack 模型解不出来时的错误体：Claude Code、Claude Desktop 用 Anthropic 的错误信封，
/// Codex、Antigravity 用 OpenAI 的。
fn stack_miss_body(app_type: &AppType, message: &str) -> Value {
    match app_type {
        AppType::Claude | AppType::ClaudeDesktop => json!({
            "type": "error",
            "error": { "type": "invalid_request_error", "message": message },
        }),
        _ => json!({
            "error": {
                "message": message,
                "type": "invalid_request_error",
                "param": "model",
                "code": "model_not_found",
            }
        }),
    }
}

#[cfg(test)]
mod agy_model_list_tests {
    use super::*;
    use crate::database::Database;
    use crate::provider::Provider;
    use std::sync::{Arc, Mutex};

    const GEMINI: &str = r#"{"models":[{"name":"gemini-a","displayName":"gemini-a","supportedGenerationMethods":null}],"nextPageToken":null}"#;
    const OPENAI: &str = r#"{"object":"list","data":[{"id":"gemini-a"},{"object":"model"}]}"#;
    const ERROR: &str = r#"{"error":{"message":"The model '' does not exist"}}"#;

    /// 默认那家的上游对一个地址的回答。
    #[derive(Clone, Copy)]
    enum Answer {
        Plain(u16, &'static str),
        Gzip(&'static str),
        Hang,
    }

    impl Answer {
        async fn respond(self) -> axum::response::Response {
            match self {
                Answer::Plain(status, body) => {
                    (StatusCode::from_u16(status).unwrap(), body).into_response()
                }
                Answer::Gzip(body) => {
                    let mut encoder =
                        flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                    std::io::Write::write_all(&mut encoder, body.as_bytes()).unwrap();
                    (
                        [(axum::http::header::CONTENT_ENCODING, "gzip")],
                        encoder.finish().unwrap(),
                    )
                        .into_response()
                }
                Answer::Hang => std::future::pending().await,
            }
        }
    }

    /// 取一次列表（成员只有 `ccs-b--m`），返回响应和上游收到的请求。
    /// 请求上下文会读写进程共用的设置，所以用临时目录，调用它的用例都要串行。
    async fn discover(endpoint: &str, v1beta: Answer, v1: Answer) -> (Value, Vec<String>) {
        let _home = crate::test_support::TestHome::new();
        let _ = rustls::crypto::ring::default_provider().install_default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
            log.lock().unwrap().push(uri.to_string());
            async move {
                match uri.path() {
                    "/v1beta/models" => v1beta.respond().await,
                    "/v1/models" => v1.respond().await,
                    _ => StatusCode::NOT_FOUND.into_response(),
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        let protocol = if endpoint == V1BETA {
            "genai"
        } else {
            "openai"
        };
        let provider = Provider::with_id(
            "a".into(),
            "A".into(),
            json!({"env": {"GEMINI_API_KEY": "k", "GOOGLE_GEMINI_BASE_URL": format!("http://{addr}")},
                "gateway": {"wireProtocol": protocol}}),
            None,
        );
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("accept-encoding", "gzip".parse().unwrap());
        // 直接指定默认那家，不用搭聚合模式的设备状态
        let target = crate::mode::stack::StackTarget {
            provider,
            upstream_model: String::new(),
            original_model: String::new(),
        };
        let ctx = RequestContext::new_with_stack(
            &state,
            &Value::Null,
            &headers,
            AppType::Agy,
            "Antigravity",
            "agy",
            Some(target),
        )
        .await
        .unwrap();
        let response = agy_upstream_model_list_with(
            &state,
            ctx,
            endpoint,
            headers,
            axum::http::Extensions::new(),
            vec![json!({"modelId": "ccs-b--m"})],
        )
        .await
        .unwrap();
        server.abort();

        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response
            .headers()
            .contains_key(axum::http::header::CONTENT_ENCODING));
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&body).expect("agy gets plain JSON");
        let seen = seen.lock().unwrap().clone();
        (body, seen)
    }

    /// genai 的列表：返回模型名和上游收到的请求。
    async fn list(v1beta: Answer, v1: Answer) -> (Vec<String>, Vec<String>) {
        let (body, seen) = discover(V1BETA, v1beta, v1).await;
        let names = body["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|model| model["name"].as_str().unwrap().to_string())
            .collect();
        (names, seen)
    }

    const V1BETA: &str = "/v1beta/models?pageSize=1000";
    const V1: &str = "/v1/models?limit=20";

    /// 上游的字段照旧保留；agy 见到不是字符串的 ID 会丢掉整张表，所以无效的去掉。
    #[tokio::test]
    #[serial_test::serial]
    async fn openai_discovery_keeps_valid_rows_and_queries_the_original_endpoint_once() {
        let upstream = r#"{"data":[{"id":"a","owned_by":"relay"},{"id":42},{"id":" "},{"id":"b"}],"has_more":false}"#;
        let (body, seen) = discover(V1, Answer::Plain(404, ERROR), Answer::Gzip(upstream)).await;
        assert_eq!(seen, [V1]);
        assert_eq!(
            body,
            json!({"object": "list", "has_more": false, "data": [
                {"id": "a", "owned_by": "relay"}, {"id": "b"},
                {"id": "ccs-b--m", "object": "model"},
            ]})
        );
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn openai_discovery_uses_the_gemini_list_when_agy_would_read_it_first() {
        let upstream = r#"{"models":[{"name":"models/a","displayName":"A"}],"data":[{"id":"b"}]}"#;
        let (body, seen) =
            discover(V1, Answer::Plain(404, ERROR), Answer::Plain(200, upstream)).await;
        assert_eq!(seen, [V1]);
        assert_eq!(body["models"][0]["displayName"], "A");
        assert_eq!(body["models"][1]["name"], "models/ccs-b--m");
        assert_eq!(body["data"], json!([{"id": "b"}]));
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn a_gzipped_upstream_list_is_decoded_before_members_are_appended() {
        for answer in [Answer::Plain(200, GEMINI), Answer::Gzip(GEMINI)] {
            let (names, seen) = list(answer, Answer::Plain(200, ERROR)).await;
            assert_eq!(names, ["gemini-a", "models/ccs-b--m"]);
            assert_eq!(seen, [V1BETA]);
        }
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn the_openai_list_is_used_when_the_gemini_one_is_not_available() {
        // 和 agy 直连时一样：404、空列表、读不懂都再问 /v1/models
        for v1beta in [
            Answer::Plain(404, ERROR),
            Answer::Plain(200, r#"{"models":[]}"#),
            Answer::Plain(200, "<html></html>"),
        ] {
            let (names, seen) = list(v1beta, Answer::Gzip(OPENAI)).await;
            assert_eq!(names, ["models/gemini-a", "models/ccs-b--m"]);
            assert_eq!(seen, [V1BETA, "/v1/models"]);
        }
        // /v1beta/models 直接回 OpenAI 的形状也认，不用再问
        let (names, seen) = list(Answer::Plain(200, OPENAI), Answer::Plain(404, ERROR)).await;
        assert_eq!(names, ["models/gemini-a", "models/ccs-b--m"]);
        assert_eq!(seen, [V1BETA]);
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn members_stay_listed_when_the_default_provider_has_no_usable_list() {
        for answer in [
            Answer::Plain(401, ERROR),
            Answer::Plain(502, ERROR),
            Answer::Plain(200, ERROR),
            Answer::Plain(200, r#"{"data":{}}"#),
            Answer::Plain(200, "<html></html>"),
        ] {
            let (names, seen) = list(answer, answer).await;
            assert_eq!(names, ["models/ccs-b--m"]);
            assert_eq!(seen, [V1BETA, "/v1/models"]);

            let (body, seen) = discover(V1, Answer::Plain(200, GEMINI), answer).await;
            assert_eq!(seen, [V1]);
            assert_eq!(
                body,
                json!({"object": "list", "data": [{"id": "ccs-b--m", "object": "model"}]})
            );
        }
    }

    /// 时钟暂停：空等时自动快进，不真等 10 秒。
    #[tokio::test(start_paused = true)]
    #[serial_test::serial]
    async fn members_are_returned_before_agy_gives_up_on_a_hanging_upstream() {
        let started = tokio::time::Instant::now();
        let (names, _) = list(Answer::Hang, Answer::Hang).await;
        assert_eq!(names, ["models/ccs-b--m"]);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(15),
            "agy waits 15 seconds in total, took {:?}",
            started.elapsed()
        );

        let started = tokio::time::Instant::now();
        let (body, _) = discover(V1, Answer::Hang, Answer::Hang).await;
        assert_eq!(body["data"][0]["id"], "ccs-b--m");
        assert!(started.elapsed() < std::time::Duration::from_secs(15));
    }
}

#[cfg(test)]
mod stack_tests {
    //! Stack 模型的入口：解不出来的带前缀 id 按客户端协议报错，不回落到默认路由；
    //! `/v1/models` 按请求方返回各自的形状。
    use super::*;
    use crate::database::Database;
    use std::sync::Arc;

    #[tokio::test]
    async fn empty_choices_are_accepted_only_for_single_token_requests() {
        use crate::app_config::AppType;
        use crate::mode::stack::StackTarget;
        use crate::provider::Provider;
        use crate::proxy::{
            handler_context::RequestContext, hyper_client::ProxyResponse, server::ProxyState,
        };
        use axum::http::{HeaderMap, StatusCode};
        use http_body_util::BodyExt;
        use serde_json::json;

        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        state.config.write().await.enable_logging = false;
        for (max_tokens, accepted) in [(1, true), (16, false)] {
            let request = json!({
                "model": "m", "stream": false, "max_tokens": max_tokens,
                "messages": [{"role": "user", "content": "Hi"}]
            });
            let ctx = RequestContext::new_with_stack(
                &state,
                &request,
                &HeaderMap::new(),
                AppType::Claude,
                "Claude",
                "claude",
                Some(StackTarget {
                    provider: Provider::with_id("p".into(), "P".into(), json!({}), None),
                    upstream_model: "m".into(),
                    original_model: "m".into(),
                }),
            )
            .await
            .unwrap();
            let upstream = ProxyResponse::buffered(
                StatusCode::OK,
                HeaderMap::new(),
                Bytes::from_static(
                    br#"{"id":"c","model":"m","choices":[],"usage":{"prompt_tokens":9,"completion_tokens":1}}"#,
                ),
            );
            let result = super::handle_claude_transform(
                upstream,
                &ctx,
                &state,
                super::ClaudeResponseContext::from_request(&request),
                false,
                "openai_chat",
                None,
            )
            .await;
            if !accepted {
                assert!(matches!(result, Err(ProxyError::TransformError(_))));
                continue;
            }
            let bytes = result
                .unwrap()
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["content"], json!([]));
            assert_eq!(body["stop_reason"], "max_tokens");
            assert_eq!(body["usage"]["input_tokens"], 9);
        }
    }

    fn proxy_state() -> ProxyState {
        ProxyState::for_test(Arc::new(Database::memory().expect("memory db")))
    }

    fn post(path: &str, model: &str) -> axum::extract::Request {
        axum::http::Request::builder()
            .method("POST")
            .uri(path)
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({ "model": model, "messages": [], "input": [] }).to_string(),
            ))
            .unwrap()
    }

    async fn json_of(response: axum::response::Response) -> (StatusCode, Value) {
        let _home = crate::mode::controller::tests::Fixture::new();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    /// 上游输入超限：流式 Responses 请求拿到 `response.failed`，Codex 才会压缩历史后重试
    /// （上游 a94f997f）。非流式、别的端点和别的 400 照旧透传。
    #[tokio::test]
    async fn gemini_http_overflow_reaches_codex_as_a_failed_stream() {
        let model = "ccs-gemini/gemini-3.8-flash-high";
        let error = ProxyError::UpstreamError {
            status: 400,
            body: Some(json!({ "error": {
                "code": 400, "status": "INVALID_ARGUMENT",
                "message": "The input token count exceeds the maximum number of tokens allowed 1048576."
            } }).to_string()),
        };
        for endpoint in ["/responses", "/v1/responses?beta=true"] {
            let response = codex_context_overflow_response(model, endpoint, &error, true).unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["content-type"], "text/event-stream");
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let sse = String::from_utf8(bytes.to_vec()).unwrap();
            assert!(sse.starts_with("event: response.failed\n"), "{sse}");
            let data = sse
                .lines()
                .find_map(|line| line.strip_prefix("data: "))
                .unwrap();
            let event: Value = serde_json::from_str(data).unwrap();
            assert_eq!(event["type"], "response.failed");
            assert_eq!(event["response"]["status"], "failed");
            assert_eq!(event["response"]["model"], model);
            assert_eq!(
                event["response"]["error"]["code"],
                "context_length_exceeded"
            );
            assert_eq!(event["response"]["error"]["upstream_status"], 400);
            assert!(!sse.contains("response.completed"));
        }
        for (endpoint, stream) in [
            ("/responses", false),
            ("/responses/compact", true),
            ("/chat/completions", true),
        ] {
            assert!(codex_context_overflow_response(model, endpoint, &error, stream).is_none());
        }
        let unrelated = ProxyError::UpstreamError {
            status: 400,
            body: Some(
                json!({ "error": { "code": 400, "message": "Invalid API key" } }).to_string(),
            ),
        };
        assert!(codex_context_overflow_response(model, "/responses", &unrelated, true).is_none());
        // OpenAI 原生的超限错误码同样转成失败的流。
        let native = ProxyError::UpstreamError {
            status: 400,
            body: Some(
                json!({ "error": {
                    "code": "context_length_exceeded",
                    "type": "invalid_request_error",
                    "message": "Your input exceeds the context window of this model."
                } })
                .to_string(),
            ),
        };
        assert!(codex_context_overflow_response(model, "/responses", &native, true).is_some());
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn unresolvable_stacked_ids_are_rejected_in_the_clients_protocol() {
        let _home = crate::mode::controller::tests::Fixture::new();
        // 名单为空、没有任何供应商：回落到默认路由的话会报「没有供应商」，而不是 400。
        let _home = crate::mode::controller::tests::Fixture::new();
        let state = proxy_state();

        let response = handle_messages(
            State(state.clone()),
            post("/v1/messages", "ccs-claude-kimi--kimi-k3"),
        )
        .await
        .expect("response");
        let (status, body) = json_of(response).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["type"], "error");
        assert_eq!(body["error"]["type"], "invalid_request_error");
        assert!(body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("ccs-claude-kimi--kimi-k3"));

        for response in [
            handle_responses(
                State(state.clone()),
                post("/v1/responses", "ccs-kimi/kimi-k3"),
            )
            .await
            .expect("responses"),
            handle_responses_compact(
                State(state.clone()),
                post("/v1/responses/compact", "ccs-kimi/kimi-k3"),
            )
            .await
            .expect("compact"),
            handle_chat_completions(
                State(state.clone()),
                post("/v1/chat/completions", "ccs-kimi/kimi-k3"),
            )
            .await
            .expect("chat"),
        ] {
            let (status, body) = json_of(response).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(body["error"]["type"], "invalid_request_error");
            assert_eq!(body["error"]["code"], "model_not_found");
        }

        // 普通模型名照旧走代理路由（这里没有供应商，所以是路由那边的错误）。
        let routed = handle_messages(
            State(state.clone()),
            post("/v1/messages", "claude-sonnet-5"),
        )
        .await;
        assert!(routed.is_err());
        let routed = handle_grokbuild_responses(
            State(state),
            post("/grokbuild/v1/responses", "ccs-kimi/kimi-k3"),
        )
        .await;
        assert!(routed.is_err(), "Grok Build model ids are not decoded");
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn stacked_requests_go_to_one_provider_without_failover_timeouts() {
        let _home = crate::mode::controller::tests::Fixture::new();
        let state = proxy_state();
        // 应用开了故障转移、配了很短的超时，队列里还有别家。
        let mut config = state
            .db
            .get_proxy_config_for_app(&AppType::Claude)
            .await
            .unwrap();
        config.auto_failover_enabled = true;
        config.max_retries = 3;
        config.non_streaming_timeout = 1;
        config.streaming_first_byte_timeout = 1;
        config.streaming_idle_timeout = 1;
        state.db.update_proxy_config_for_app(config).await.unwrap();
        let kimi = crate::provider::Provider::with_id(
            "kimi".to_string(),
            "Kimi".to_string(),
            json!({ "env": { "ANTHROPIC_MODEL": "kimi-k3" } }),
            None,
        );
        let target = crate::mode::stack::StackTarget {
            provider: kimi,
            upstream_model: "kimi-k3".to_string(),
            original_model: "ccs-claude-kimi--kimi-k3".to_string(),
        };
        let body = json!({ "model": "kimi-k3", "messages": [] });

        let ctx = RequestContext::new_with_stack(
            &state,
            &body,
            &axum::http::HeaderMap::new(),
            AppType::Claude,
            "Claude",
            "claude",
            Some(target),
        )
        .await
        .expect("context");

        assert!(ctx.is_stack);
        assert_eq!(
            ctx.get_providers()
                .iter()
                .map(|provider| provider.id.as_str())
                .collect::<Vec<_>>(),
            vec!["kimi"]
        );
        assert_eq!(ctx.request_model, "ccs-claude-kimi--kimi-k3");
        assert!(!ctx.app_config.auto_failover_enabled);
        let streaming = ctx.streaming_timeout_config();
        assert_eq!(
            (streaming.first_byte_timeout, streaming.idle_timeout),
            (0, 0)
        );
    }

    #[test]
    fn claude_model_discovery_is_told_apart_from_the_codex_catalog_probe() {
        let uri = |text: &str| text.parse::<axum::http::Uri>().unwrap();
        let mut anthropic = axum::http::HeaderMap::new();
        anthropic.insert("anthropic-version", "2023-06-01".parse().unwrap());
        let none = axum::http::HeaderMap::new();

        assert!(is_claude_model_discovery(
            &uri("/v1/models?limit=1000"),
            &anthropic
        ));
        assert!(is_claude_model_discovery(&uri("/v1/models"), &anthropic));
        assert!(is_claude_model_discovery(
            &uri("/v1/models?limit=1000"),
            &none
        ));
        assert!(!is_claude_model_discovery(
            &uri("/v1/models?client_version=0.158.0"),
            &none
        ));
        assert!(!is_claude_model_discovery(&uri("/v1/models"), &none));
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn claude_model_discovery_lists_nothing_outside_proxy_mode() {
        let _home = crate::mode::controller::tests::Fixture::new();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("anthropic-version", "2023-06-01".parse().unwrap());
        let response = handle_models(
            State(proxy_state()),
            "/v1/models?limit=1000".parse().unwrap(),
            headers,
        )
        .await
        .expect("models");
        let (_, body) = json_of(response).await;
        assert_eq!(body, json!({ "data": [], "has_more": false }));
    }

    #[test]
    fn codex_gemini_usage_keeps_billing_when_generation_timing_is_unavailable() {
        let event = |output_type, reasoning_tokens| {
            json!({
                "type": "response.completed",
                "response": {
                    "status": "completed",
                    "output": [{ "type": output_type }],
                    "usage": {
                        "input_tokens": 120000,
                        "input_tokens_details": { "cached_tokens": 100000 },
                        "output_tokens": 250,
                        "output_tokens_details": { "reasoning_tokens": reasoning_tokens }
                    }
                }
            })
        };
        let plain_text = [event("message", 0)];
        let hidden_thinking = [event("message", 230)];
        let tool_only = [event("function_call", 0)];
        assert_eq!(
            CodexGeminiStreamTiming::Streamed.first_token_ms(&plain_text, Some(250)),
            Some(250)
        );
        assert_eq!(
            CodexGeminiStreamTiming::Buffered.first_token_ms(&plain_text, Some(250)),
            None
        );
        for events in [hidden_thinking, tool_only] {
            assert_eq!(
                CodexGeminiStreamTiming::Streamed.first_token_ms(&events, Some(250)),
                None
            );
            let usage = TokenUsage::from_codex_stream_events_auto(&events).unwrap();
            assert_eq!(usage.input_tokens, 120000);
            assert_eq!(usage.cache_read_tokens, 100000);
            assert_eq!(usage.output_tokens, 250);
        }
    }

    /// `handle_responses` → 转发器 → 本地假 Gemini Native 上游的整条链路：
    /// - 网址是 `/v1beta/models/{model}:streamGenerateContent?alt=sse`，用 `x-goog-api-key` 鉴权；
    /// - 去掉 Codex 客户端指纹头；
    /// - 多轮工具调用回放 `thoughtSignature`；
    /// - 会话中途的 `developer` 消息留在原位（前缀缓存的字节不变）；
    /// - `cachedContentTokenCount` 换成 `cached_tokens`。
    #[tokio::test]
    #[serial_test::serial]
    async fn e2e_codex_gemini_native_streaming_replay_and_buffered_responses() {
        use axum::{extract::State as AxumState, routing::post, Router};
        use std::sync::Mutex;

        type Recorded = Arc<Mutex<Vec<(String, axum::http::HeaderMap, Value)>>>;

        let _home = crate::mode::controller::tests::Fixture::new();
        let recorded = Recorded::default();
        let app = Router::new()
            .route(
                "/v1beta/models/:model_action",
                post(
                    |AxumState(rec): AxumState<Recorded>,
                     uri: axum::http::Uri,
                     headers: axum::http::HeaderMap,
                     Json(body): Json<Value>| async move {
                        let turn_idx = {
                            let mut guard = rec.lock().unwrap();
                            guard.push((uri.to_string(), headers, body));
                            guard.len()
                        };
                        // 有的中转收到流式请求也回整包 JSON。
                        if turn_idx == 2 {
                            return Json(json!({
                                "candidates": [{ "content": { "parts": [{ "text": "All done." }] }, "finishReason": "STOP" }],
                                "usageMetadata": { "promptTokenCount": 205000, "cachedContentTokenCount": 201000,
                                    "candidatesTokenCount": 15, "thoughtsTokenCount": 10, "totalTokenCount": 205025 }
                            })).into_response();
                        }
                        if turn_idx == 5 {
                            return Json(json!({
                                "responseId": "failed-compact",
                                "candidates": [],
                                "usageMetadata": { "promptTokenCount": 123, "thoughtsTokenCount": 7 }
                            })).into_response();
                        }
                        let sse = if turn_idx == 1 {
                            concat!(
                                "data: {\"responseId\":\"gem_1\",\"modelVersion\":\"gemini-4-pro\",\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"thought\":true,\"text\":\"Plan\"}]}}]}\n\n",
                                "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"functionCall\":{\"name\":\"read_file\",\"args\":{\"path\":\"README.md\"}},\"thoughtSignature\":\"sig-turn-1\"}]},\"finishReason\":\"STOP\"}]}\n\n",
                                "data: {\"candidates\":[],\"usageMetadata\":{\"promptTokenCount\":120000,\"cachedContentTokenCount\":0,\"candidatesTokenCount\":25,\"thoughtsTokenCount\":40,\"totalTokenCount\":120065}}\n\n"
                            )
                        } else {
                            concat!(
                                "data: {\"responseId\":\"gem_2\",\"modelVersion\":\"gemini-4-pro\",\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"All done.\"}]},\"finishReason\":\"STOP\"}]}\n\n",
                                "data: {\"candidates\":[],\"usageMetadata\":{\"promptTokenCount\":205000,\"cachedContentTokenCount\":201000,\"candidatesTokenCount\":15,\"thoughtsTokenCount\":10,\"totalTokenCount\":205025}}\n\n"
                            )
                        };
                        (
                            [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                            sse,
                        )
                            .into_response()
                    },
                ),
            )
            .with_state(recorded.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let state = proxy_state();
        let mut provider = crate::provider::Provider::with_id(
            "codex-gemini-native-e2e".to_string(),
            "Gemini Native Relay".to_string(),
            json!({
                "auth": { "OPENAI_API_KEY": "gem-relay-secret-key" },
                "config": format!(
                    "model_provider = \"custom\"\nmodel = \"gemini-4-pro\"\n\n[model_providers.custom]\nname = \"custom\"\nbase_url = \"http://{addr}\"\nwire_api = \"responses\"\n"
                )
            }),
            None,
        );
        provider.meta = Some(crate::provider::ProviderMeta {
            api_format: Some("gemini_native".to_string()),
            ..Default::default()
        });
        state.db.save_provider(&AppType::Codex, &provider).unwrap();
        state
            .db
            .set_current_provider(&AppType::Codex, &provider.id)
            .unwrap();
        let mut proxy_cfg = state
            .db
            .get_proxy_config_for_app(&AppType::Codex)
            .await
            .unwrap();
        proxy_cfg.enabled = true;
        state
            .db
            .update_proxy_config_for_app(proxy_cfg)
            .await
            .unwrap();

        let parse_sse = |body: Bytes| -> Vec<Value> {
            let mut events = Vec::new();
            for block in SseBlocks::new(std::str::from_utf8(&body).unwrap()) {
                let data = block
                    .lines()
                    .filter_map(|line| strip_sse_field(line, "data"))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !data.is_empty() && data.trim() != "[DONE]" {
                    let event: Value = serde_json::from_str(&data).unwrap();
                    assert_eq!(event["sequence_number"], events.len());
                    events.push(event);
                }
            }
            events
        };

        let session_id = "01950000-0000-7000-8000-000000000001";
        let make_req = |path: &str, body: Value| {
            axum::http::Request::builder()
                .method(axum::http::Method::POST)
                .uri(path)
                .header("content-type", "application/json")
                .header("accept", "text/event-stream")
                .header("authorization", "Bearer PROXY_MANAGED")
                .header("session_id", session_id)
                .header("originator", "codex_cli_rs")
                .header("x-codex-turn", "1")
                .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap()
        };
        let turn = |extra: Vec<Value>| {
            let mut input = vec![
                json!({ "type": "message", "role": "developer", "content": [{ "type": "input_text", "text": "Repo rules" }] }),
                json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "Read README" }] }),
            ];
            input.extend(extra);
            json!({
                "model": "gpt-5.4",
                "stream": true,
                "instructions": "You are Codex.",
                "reasoning": { "effort": "medium" },
                "tools": [{
                    "type": "function",
                    "name": "read_file",
                    "parameters": {
                        "type": "object",
                        "properties": { "path": { "type": "string" } },
                        "required": ["path"]
                    }
                }],
                "input": input
            })
        };

        // 第一轮：流式工具调用
        let resp1 = handle_responses(
            State(state.clone()),
            make_req("/v1/responses", turn(Vec::new())),
        )
        .await
        .expect("turn 1 response");
        assert_eq!(resp1.status(), StatusCode::OK);
        let events1 = parse_sse(resp1.into_body().collect().await.unwrap().to_bytes());
        let completed1 = events1
            .iter()
            .find(|e| e["type"] == "response.completed")
            .expect("turn 1 completed event");
        let fn_call = completed1["response"]["output"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["type"] == "function_call")
            .expect("function_call item");
        let call_id = fn_call["call_id"].as_str().unwrap().to_string();
        assert_eq!(fn_call["name"], "read_file");

        // 第二轮：带回工具调用和结果，后面跟一条会话中途的 developer 消息
        let turn2 = turn(vec![
            json!({ "type": "function_call", "call_id": call_id, "name": "read_file", "arguments": "{\"path\":\"README.md\"}" }),
            json!({ "type": "function_call_output", "call_id": call_id, "output": "# CC Switch" }),
            json!({ "type": "message", "role": "developer", "content": [{ "type": "input_text", "text": "<turn_budget>5000</turn_budget>" }] }),
        ]);
        let resp2 = handle_responses(State(state.clone()), make_req("/v1/responses", turn2))
            .await
            .expect("turn 2 response");
        assert_eq!(resp2.status(), StatusCode::OK);
        let events2 = parse_sse(resp2.into_body().collect().await.unwrap().to_bytes());
        let completed2 = events2
            .iter()
            .find(|e| e["type"] == "response.completed")
            .expect("turn 2 completed event");
        let usage2 = &completed2["response"]["usage"];
        assert_eq!(usage2["input_tokens"], 205000);
        assert_eq!(usage2["input_tokens_details"]["cached_tokens"], 201000);
        assert_eq!(usage2["output_tokens"], 25);
        assert_eq!(usage2["output_tokens_details"]["reasoning_tokens"], 10);

        let captured = recorded.lock().unwrap().clone();
        assert_eq!(captured.len(), 2);
        // 网址里的模型换成了供应商配置的那个
        assert_eq!(
            captured[0].0,
            "/v1beta/models/gemini-4-pro:streamGenerateContent?alt=sse"
        );
        assert_eq!(
            captured[0].1.get("x-goog-api-key").unwrap(),
            "gem-relay-secret-key"
        );
        assert!(captured[0].1.get("originator").is_none());
        assert!(captured[0].1.get("x-codex-turn").is_none());
        assert_eq!(
            captured[0].2["generationConfig"]["thinkingConfig"],
            json!({ "thinkingLevel": "medium" })
        );
        // 前缀缓存：两轮的 systemInstruction 和 contents[0] 一样
        assert_eq!(
            captured[0].2["systemInstruction"],
            captured[1].2["systemInstruction"]
        );
        assert_eq!(captured[0].2["contents"][0], captured[1].2["contents"][0]);
        assert_eq!(
            captured[1].2["contents"][1]["parts"][0]["thoughtSignature"],
            "sig-turn-1"
        );
        assert_eq!(captured[1].2["contents"][3]["role"], "user");
        assert_eq!(
            captured[1].2["contents"][3]["parts"][0]["text"],
            "<turn_budget>5000</turn_budget>"
        );

        // 非流式
        let response = handle_responses(
            State(state.clone()),
            make_req(
                "/v1/responses",
                json!({ "model": "gpt-5.4", "input": "Say hello" }),
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            response.headers()[axum::http::header::CONTENT_TYPE],
            "application/json"
        );
        let (_, response) = json_of(response).await;
        assert_eq!(response["output"][0]["content"][0]["text"], "All done.");
        assert_eq!(
            response["usage"]["input_tokens_details"]["cached_tokens"],
            201000
        );

        // 独立压缩
        let compact = handle_responses_compact(
            State(state.clone()),
            make_req(
                "/v1/responses/compact",
                json!({
                    "model": "gpt-5.4",
                    "input": "Work in progress",
                    "tools": [{ "type": "function", "name": "read_file" }]
                }),
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            compact.headers()[axum::http::header::CONTENT_TYPE],
            "application/json"
        );
        let (_, compact) = json_of(compact).await;
        assert_eq!(compact["object"], "response.compaction");
        assert_eq!(compact["output"].as_array().unwrap().len(), 1);
        assert_eq!(compact["output"][0]["type"], "compaction");
        assert_eq!(
            crate::proxy::providers::codex_compaction::decode_compaction_summary(
                compact["output"][0]["encrypted_content"].as_str().unwrap()
            )
            .as_deref(),
            Some("All done.")
        );

        // 压缩没写完：报错，但上游已经计费的用量照记
        state.config.write().await.enable_logging = true;
        let failed = handle_responses_compact(
            State(state.clone()),
            make_req(
                "/v1/responses/compact",
                json!({ "model": "gpt-5.4", "input": "More work" }),
            ),
        )
        .await;
        assert!(matches!(failed, Err(ProxyError::TransformError(_))));
        let billed: u32 = state
            .db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM proxy_request_logs WHERE input_tokens = 123 AND output_tokens = 7",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(billed, 1);

        let captured = recorded.lock().unwrap();
        assert_eq!(captured[2].0, "/v1beta/models/gemini-4-pro:generateContent");
        assert_eq!(captured[3].0, "/v1beta/models/gemini-4-pro:generateContent");
        assert_eq!(
            captured[3].2["toolConfig"]["functionCallingConfig"]["mode"],
            "NONE"
        );
        assert_eq!(
            captured[3].2["contents"][1]["parts"][0]["text"],
            crate::proxy::providers::codex_compaction::COMPACT_PROMPT
        );

        server_task.abort();
    }

    /// 上游 #8911：聚合里换了模型，Codex 先用上一轮的模型压缩；那家不可用时改发给会话新选的
    /// 模型。状态库建在临时主目录里，不碰本机真实的 `~/.codex`。
    #[tokio::test]
    #[serial_test::serial]
    async fn failed_switch_compaction_is_rerouted_to_the_newly_selected_model() {
        use axum::{extract::State as AxumState, Router};
        use std::sync::Mutex;

        let _env = crate::test_support::EnvVars::new().remove("CODEX_SQLITE_HOME");
        let _home = crate::mode::controller::tests::Fixture::new();
        let codex_dir = crate::codex_config::get_codex_config_dir();
        assert!(
            codex_dir.starts_with(std::env::var_os("CC_SWITCH_TEST_HOME").unwrap()),
            "{codex_dir:?}"
        );

        // 一个假上游：/old 下的那家额度用完，/new 下的那家正常写摘要。
        type Seen = Arc<Mutex<Vec<(String, Value)>>>;
        let seen: Seen = Arc::default();
        let app = Router::new()
            .fallback(
                |AxumState(seen): AxumState<Seen>, uri: axum::http::Uri, Json(body): Json<Value>| async move {
                    let path = uri.path().to_string();
                    seen.lock().unwrap().push((path.clone(), body));
                    if path.starts_with("/old") {
                        return (
                            StatusCode::PAYMENT_REQUIRED,
                            Json(json!({ "error": { "message": "insufficient balance" } })),
                        )
                            .into_response();
                    }
                    (
                        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                        concat!(
                            "event: response.output_text.delta\n",
                            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"SUMMARY\"}\n\n",
                            "event: response.completed\n",
                            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"status\":\"completed\",\"output\":[],\"usage\":{\"input_tokens\":10,\"output_tokens\":2,\"total_tokens\":12}}}\n\n",
                        ),
                    )
                        .into_response()
                },
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let state = proxy_state();
        let row = |id: &str, model: &str, prefix: &str| {
            crate::provider::Provider::with_id(
                id.to_string(),
                id.to_string(),
                json!({
                    "auth": { "OPENAI_API_KEY": "test-key" },
                    "config": format!(
                        "model_provider = \"custom\"\nmodel = \"{model}\"\n\n[model_providers.custom]\nname = \"custom\"\nbase_url = \"http://{addr}/{prefix}/v1\"\nwire_api = \"responses\"\n"
                    )
                }),
                None,
            )
        };
        for provider in [row("old", "gpt-old", "old"), row("kimi", "k3", "new")] {
            state.db.save_provider(&AppType::Codex, &provider).unwrap();
        }
        state
            .db
            .set_current_provider(&AppType::Codex, "old")
            .unwrap();
        let set_stack = |enabled: bool| {
            crate::mode::state::update(&crate::live::engine::DeviceStore::for_device(), |live| {
                let codex = live.apps.entry("codex".to_string()).or_default();
                codex.mode = Some(crate::mode::state::Mode::Proxy);
                codex.proxy_route = Some("old".to_string());
                codex.stack.enabled = enabled;
                codex.stack.members = vec!["old".to_string(), "kimi".to_string()];
                codex
                    .stack
                    .keys
                    .insert("kimi".to_string(), "kimi".to_string());
            })
            .unwrap();
        };
        set_stack(true);

        // Codex 的状态库：这个会话已经选了 Kimi。
        std::fs::create_dir_all(&codex_dir).unwrap();
        let threads = rusqlite::Connection::open(
            codex_dir.join(crate::codex_state_db::CODEX_STATE_DB_FILENAME),
        )
        .unwrap();
        threads
            .execute_batch(
                "CREATE TABLE threads (id TEXT PRIMARY KEY, model TEXT);
                 INSERT INTO threads VALUES ('thread-switched', 'ccs-kimi/k3');
                 INSERT INTO threads VALUES ('thread-same', 'gpt-old');",
            )
            .unwrap();

        let compaction = |model: &str, thread_id: &str| {
            let metadata = json!({
                "thread_id": thread_id,
                "request_kind": "compaction",
                "compaction": {
                    "trigger": "auto",
                    "reason": "comp_hash_changed",
                    "implementation": "responses",
                    "phase": "pre_turn",
                },
            })
            .to_string();
            let body = json!({
                "model": model,
                "stream": true,
                "tools": [],
                "client_metadata": { "x-codex-turn-metadata": metadata },
                "input": [
                    { "type": "additional_tools", "role": "developer", "tools": [{ "type": "custom", "name": "exec" }] },
                    { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "remember violet-harbor-42" }] },
                ],
            });
            axum::http::Request::builder()
                .method(axum::http::Method::POST)
                .uri("/v1/responses")
                .header("content-type", "application/json")
                .header("accept", "text/event-stream")
                .header("authorization", "Bearer PROXY_MANAGED")
                .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap()
        };
        let input_types = |body: &Value| -> Vec<String> {
            body["input"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["type"].as_str().unwrap().to_string())
                .collect()
        };

        // 旧的那家 402 → 改发给 Kimi，Codex 拿到的是成功的摘要。
        let response = handle_responses(
            State(state.clone()),
            compaction("gpt-old", "thread-switched"),
        )
        .await
        .expect("rerouted response");
        assert_eq!(response.status(), StatusCode::OK);
        let text = response.into_body().collect().await.unwrap().to_bytes();
        assert!(std::str::from_utf8(&text).unwrap().contains("SUMMARY"));
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 2, "{seen:?}");
            // 第一次是正常路径：原样发给旧的那家。
            assert!(seen[0].0.starts_with("/old"));
            assert_eq!(seen[0].1["model"], "gpt-old");
            assert_eq!(input_types(&seen[0].1), ["additional_tools", "message"]);
            // 第二次发给新模型那家：模型名换成它的，上一轮模型的工具声明去掉，其余不动。
            assert!(seen[1].0.starts_with("/new"));
            assert_eq!(seen[1].1["model"], "k3");
            assert_eq!(input_types(&seen[1].1), ["message"]);
            assert_eq!(seen[1].1["client_metadata"], seen[0].1["client_metadata"]);
        }

        // 会话记的还是失败的那个模型、查不到会话、聚合关着：都不改投，报旧那家的错。
        for (thread_id, stack_on) in [
            ("thread-same", true),
            ("thread-unknown", true),
            ("thread-switched", false),
        ] {
            set_stack(stack_on);
            seen.lock().unwrap().clear();
            // Web 的转发错误以 `Err` 返回，由框架转成响应。
            let response = handle_responses(State(state.clone()), compaction("gpt-old", thread_id))
                .await
                .into_response();
            assert_eq!(
                response.status(),
                StatusCode::PAYMENT_REQUIRED,
                "{thread_id}/{stack_on}"
            );
            let seen = seen.lock().unwrap();
            assert!(
                seen.iter().all(|(path, _)| path.starts_with("/old")),
                "{thread_id}/{stack_on}: {seen:?}"
            );
        }

        // 上一轮的模型那家已经移出聚合：请求在解析模型时就被拒，同样改发给新模型。
        set_stack(true);
        seen.lock().unwrap().clear();
        let response = handle_responses(
            State(state.clone()),
            compaction("ccs-removed/gpt-old", "thread-switched"),
        )
        .await
        .expect("rerouted response");
        assert_eq!(response.status(), StatusCode::OK);
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 1, "{seen:?}");
            assert!(seen[0].0.starts_with("/new"));
            assert_eq!(seen[0].1["model"], "k3");
            assert_eq!(input_types(&seen[0].1), ["message"]);
        }
        // 查不到新模型时，还是原来那个「模型不存在」。
        seen.lock().unwrap().clear();
        let response = handle_responses(
            State(state.clone()),
            compaction("ccs-removed/gpt-old", "thread-unknown"),
        )
        .await
        .expect("miss response");
        let (status, body) = json_of(response).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "model_not_found");
        assert!(seen.lock().unwrap().is_empty());

        // 退出聚合、留在路由模式：上一轮的聚合模型名解析时就被拒，改发给当前路由的那家。
        set_stack(false);
        threads
            .execute_batch("INSERT INTO threads VALUES ('thread-left-stack', 'gpt-new');")
            .unwrap();
        crate::mode::state::update(&crate::live::engine::DeviceStore::for_device(), |live| {
            live.apps.get_mut("codex").unwrap().proxy_route = Some("kimi".to_string());
        })
        .unwrap();
        state
            .db
            .set_current_provider(&AppType::Codex, "kimi")
            .unwrap();
        seen.lock().unwrap().clear();
        let response = handle_responses(
            State(state.clone()),
            compaction("ccs-old/gpt-old", "thread-left-stack"),
        )
        .await
        .expect("rerouted response");
        assert_eq!(response.status(), StatusCode::OK);
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 1, "{seen:?}");
            assert!(seen[0].0.starts_with("/new"));
            assert_eq!(seen[0].1["model"], "gpt-new");
            assert_eq!(input_types(&seen[0].1), ["message"]);
        }
        // 会话选的还是聚合模型、查不到会话：不改投，报错里带恢复步骤。
        for thread_id in ["thread-switched", "thread-unknown"] {
            seen.lock().unwrap().clear();
            let response = handle_responses(
                State(state.clone()),
                compaction("ccs-old/gpt-old", thread_id),
            )
            .await
            .expect("miss response");
            let (status, body) = json_of(response).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{thread_id}");
            let message = body["error"]["message"].as_str().unwrap();
            assert!(message.contains("/compact"), "{message}");
            assert!(seen.lock().unwrap().is_empty(), "{thread_id}");
        }

        server_task.abort();
    }
}

#[cfg(test)]
mod gemini_stream_logging_tests {
    use super::*;
    use crate::database::Database;
    use crate::provider::Provider;
    use std::convert::Infallible;
    use std::sync::{Arc, Mutex};

    const THOUGHT: &str = r#"data: {"candidates":[{"content":{"role":"model","parts":[{"text":"checking","thought":true}]}}]}"#;
    const ANSWER: &str =
        r#"data: {"candidates":[{"content":{"role":"model","parts":[{"text":"hi"}]}}]}"#;
    const USAGE: &str = r#"data: {"candidates":[],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":2,"totalTokenCount":12}}"#;
    const ERROR: &str =
        r#"data: {"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"Mock exhausted"}}"#;

    /// 请求日志的一行：ID、状态码、输入 / 输出 Token、错误内容。
    type Row = (String, u16, u32, u32, Option<String>);

    /// 假上游按顺序回答 `replies`（都是 HTTP 200），每个回答请求一次；返回记下的请求日志。
    async fn logged(app: AppType, replies: &[String]) -> Vec<Row> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let _home = crate::mode::controller::tests::Fixture::new();
        let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(
            replies.to_vec(),
        )));
        let upstream = axum::Router::new().fallback(move || {
            let reply: String = queue.lock().unwrap().pop_front().unwrap();
            // 分块发，不带 Content-Length，和真实网关一样
            let body =
                axum::body::Body::from_stream(futures::stream::iter([Ok::<_, Infallible>(reply)]));
            async move { ([(http::header::CONTENT_TYPE, "text/event-stream")], body) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        let provider = Provider::with_id(
            "a".into(),
            "A".into(),
            json!({"env": {"GEMINI_API_KEY": "k", "GOOGLE_GEMINI_BASE_URL": format!("http://{addr}")},
                "gateway": {"wireProtocol": "genai"}}),
            None,
        );
        state.db.save_provider(&app, &provider).unwrap();
        state.db.set_current_provider(&app, &provider.id).unwrap();
        let mut config = state.db.get_proxy_config_for_app(&app).await.unwrap();
        config.enabled = true;
        state.db.update_proxy_config_for_app(config).await.unwrap();

        let agy = app == AppType::Agy;
        let prefix = if agy { "/agy" } else { "" };
        let uri: axum::http::Uri =
            format!("{prefix}/v1beta/models/gemini-4-hydrogen:streamGenerateContent?alt=sse")
                .parse()
                .unwrap();
        let body = json!({"contents": [], "labels": {"cascade_id": "s", "last_step_index": "0"}});
        for (index, reply) in replies.iter().enumerate() {
            let request = axum::http::Request::post(uri.clone())
                .body(axum::body::Body::from(body.to_string()))
                .unwrap();
            let response = if agy {
                handle_agy(State(state.clone()), uri.clone(), request).await
            } else {
                handle_gemini(State(state.clone()), uri.clone(), request).await
            }
            .unwrap();
            // 外层状态和内容原样交给客户端
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(bytes, reply.as_bytes());
            // 日志在后台写
            for _ in 0..200 {
                if rows(&state).len() > index {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
        server.abort();
        rows(&state)
    }

    fn rows(state: &ProxyState) -> Vec<Row> {
        let conn = state.db.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT request_id, status_code, input_tokens, output_tokens, error_message
                 FROM proxy_request_logs ORDER BY rowid",
            )
            .unwrap();
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    /// #10960：HTTP 200 的流里报 429 时，Gemini CLI 也记成失败请求，不再是成功的 0 Token。
    #[tokio::test]
    #[serial_test::serial]
    async fn gemini_cli_logs_an_error_inside_a_200_stream_as_failed() {
        let failed = format!("{THOUGHT}\n\n{ERROR}\n\n");
        // 已经给了用量的仍记成功：会话导入按 Token 去重，只认成功的行
        let billed = format!("{THOUGHT}\n\n{USAGE}\n\n{ERROR}\n\n");
        let rows = logged(AppType::Gemini, &[failed, billed]).await;
        assert_eq!(rows.len(), 2, "{rows:?}");
        let (_, status, input, output, error) = &rows[0];
        assert_eq!((*status, *input, *output), (429, 0, 0));
        assert_eq!(error.as_deref(), Some("HTTP 200 / SSE 429"));
        let (_, status, input, output, error) = &rows[1];
        assert_eq!((*status, *input, *output), (200, 10, 2));
        assert_eq!(*error, None);
    }

    /// 上游在末尾事件后面少发一个空行，里面的用量和错误也要读得到。
    #[tokio::test]
    #[serial_test::serial]
    async fn an_unterminated_last_event_is_logged() {
        for end in ["\n", ""] {
            let rows = logged(AppType::Agy, &[format!("{ANSWER}\n\n{USAGE}{end}")]).await;
            assert_eq!(rows, [("agy:s:1".to_string(), 200, 10, 2, None)]);
            let rows = logged(AppType::Agy, &[format!("{THOUGHT}\n\n{ERROR}{end}")]).await;
            let error = Some("HTTP 200 / SSE 429".to_string());
            assert_eq!(rows, [("agy:s:1".to_string(), 429, 0, 0, error)]);
            // 末尾事件里的 STOP 没读到，就会误判成只有思考便断流
            let stop = r#"data: {"candidates":[{"finishReason":"STOP"}]}"#;
            let rows = logged(AppType::Agy, &[format!("{THOUGHT}\n\n{stop}{end}")]).await;
            assert_eq!(rows, [("agy:s:1".to_string(), 200, 0, 0, None)]);
        }
    }

    /// #10984：上游只发了思考就关闭流，agy 会重试，这一次记成失败。
    #[tokio::test]
    #[serial_test::serial]
    async fn a_stream_that_ends_after_thoughts_alone_is_logged_as_failed() {
        let early = Some("HTTP 200 / SSE ended without finishReason".to_string());
        let thought = format!("{THOUGHT}\n\n");
        for app in [AppType::Agy, AppType::Gemini] {
            let rows = logged(app, std::slice::from_ref(&thought)).await;
            let (_, status, input, output, error) = &rows[0];
            assert_eq!((*status, *input, *output), (502, 0, 0));
            assert_eq!(*error, early);
        }
        // 有的网关会带上空的占位字段
        let empty = r#"data: {"error":null,"promptFeedback":{"blockReason":null},"candidates":[{"finishReason":""}]}"#;
        let rows = logged(AppType::Agy, &[format!("{THOUGHT}\n\n{empty}\n\n")]).await;
        assert_eq!(rows, [("agy:s:1".to_string(), 502, 0, 0, early)]);
        // 已经给了用量的 Gemini CLI 请求仍记成功，否则会话导入会再计一遍
        let billed = format!("{THOUGHT}\n\n{USAGE}\n\n");
        let rows = logged(AppType::Gemini, &[billed]).await;
        let (_, status, input, output, error) = &rows[0];
        assert_eq!((*status, *input, *output), (200, 10, 2));
        assert_eq!(*error, None);
    }

    /// 缺 finishReason 不等于失败：已经有正文、工具调用或拦截原因的不标。
    #[tokio::test]
    #[serial_test::serial]
    async fn other_streams_without_finish_reason_stay_successful() {
        for last in [
            ANSWER,
            r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"name":"f","args":{}}}]}}]}"#,
            r#"data: {"candidates":[{"content":{"parts":[{"thought":true,"functionCall":{"name":"f","args":{}}}]}}]}"#,
            r#"data: {"candidates":[{},{"index":1,"finishReason":"STOP"}]}"#,
            r#"data: {"promptFeedback":{"blockReason":"SAFETY"}}"#,
        ] {
            let rows = logged(AppType::Agy, &[format!("{THOUGHT}\n\n{last}\n\n")]).await;
            assert_eq!(rows, [("agy:s:1".to_string(), 200, 0, 0, None)], "{last}");
        }
    }
}

#[cfg(test)]
mod gateway_token_tests {
    use super::{
        extract_gateway_token, validate_claude_desktop_gateway_auth_for_db,
        validate_claude_desktop_gateway_token,
    };
    use crate::database::Database;
    use crate::proxy::ProxyError;
    use axum::{
        http::{header::AUTHORIZATION, HeaderMap, HeaderValue, StatusCode},
        response::IntoResponse,
    };
    use http_body_util::BodyExt;

    #[test]
    fn extract_gateway_token_accepts_authorization_bearer() {
        let mut h = axum::http::HeaderMap::new();
        h.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer ccs-test-token-123".parse().unwrap(),
        );
        assert_eq!(
            extract_gateway_token(&h).as_deref(),
            Some("ccs-test-token-123")
        );
    }

    #[test]
    fn extract_gateway_token_accepts_lowercase_bearer() {
        let mut h = axum::http::HeaderMap::new();
        h.insert(
            axum::http::header::AUTHORIZATION,
            "bearer ccs-test-token-123".parse().unwrap(),
        );
        assert_eq!(
            extract_gateway_token(&h).as_deref(),
            Some("ccs-test-token-123")
        );
    }

    #[test]
    fn extract_gateway_token_accepts_authorization_without_prefix() {
        // Lenient parsing: if the client doesn't include the Bearer prefix,
        // treat the whole value as the token.
        let mut h = axum::http::HeaderMap::new();
        h.insert(
            axum::http::header::AUTHORIZATION,
            "ccs-test-token-123".parse().unwrap(),
        );
        assert_eq!(
            extract_gateway_token(&h).as_deref(),
            Some("ccs-test-token-123")
        );
    }

    #[test]
    fn extract_gateway_token_accepts_x_api_key() {
        // This is what the Claude desktop app actually sends.
        let mut h = axum::http::HeaderMap::new();
        h.insert("x-api-key", "ccs-test-token-123".parse().unwrap());
        assert_eq!(
            extract_gateway_token(&h).as_deref(),
            Some("ccs-test-token-123")
        );
    }

    #[test]
    fn extract_gateway_token_prefers_authorization_over_x_api_key() {
        // If both are present, Authorization wins. The desktop app only
        // sends one or the other; a client that sends both is checked
        // against Authorization only, and x-api-key is ignored.
        let mut h = axum::http::HeaderMap::new();
        h.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer ccs-from-auth".parse().unwrap(),
        );
        h.insert("x-api-key", "ccs-from-x-api-key".parse().unwrap());
        assert_eq!(extract_gateway_token(&h).as_deref(), Some("ccs-from-auth"));
    }

    #[test]
    fn extract_gateway_token_trims_whitespace() {
        let mut h = axum::http::HeaderMap::new();
        h.insert("x-api-key", "  ccs-test-token-123  ".parse().unwrap());
        assert_eq!(
            extract_gateway_token(&h).as_deref(),
            Some("ccs-test-token-123")
        );
    }

    #[test]
    fn extract_gateway_token_returns_none_when_no_auth_header() {
        let h = axum::http::HeaderMap::new();
        assert_eq!(extract_gateway_token(&h), None);
    }

    const TEST_GATEWAY_TOKEN: &str = "ccs-0123456789abcdef0123456789abcdef";

    fn authorization_headers(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        headers
    }

    fn assert_gateway_auth_rejected(result: Result<(), ProxyError>) {
        assert!(
            matches!(result, Err(ProxyError::AuthError(message)) if message == "Claude Desktop gateway authentication failed")
        );
    }

    #[test]
    fn claude_desktop_gateway_auth_accepts_exact_token() {
        let headers = authorization_headers(&format!("Bearer {TEST_GATEWAY_TOKEN}"));
        assert!(validate_claude_desktop_gateway_token(&headers, TEST_GATEWAY_TOKEN).is_ok());

        let mut api_key = HeaderMap::new();
        api_key.insert("x-api-key", HeaderValue::from_static(TEST_GATEWAY_TOKEN));
        assert!(validate_claude_desktop_gateway_token(&api_key, TEST_GATEWAY_TOKEN).is_ok());
        api_key.insert("x-api-key", HeaderValue::from_static("wrong-token"));
        assert_gateway_auth_rejected(validate_claude_desktop_gateway_token(
            &api_key,
            TEST_GATEWAY_TOKEN,
        ));
    }

    #[test]
    fn claude_desktop_gateway_auth_rejects_wrong_prefix_and_length() {
        let prefix = &TEST_GATEWAY_TOKEN[..TEST_GATEWAY_TOKEN.len() / 2];
        let shorter = &TEST_GATEWAY_TOKEN[..TEST_GATEWAY_TOKEN.len() - 1];
        let longer = format!("{TEST_GATEWAY_TOKEN}0");

        for token in ["wrong-token", prefix, shorter, longer.as_str()] {
            let headers = authorization_headers(&format!("Bearer {token}"));
            assert_gateway_auth_rejected(validate_claude_desktop_gateway_token(
                &headers,
                TEST_GATEWAY_TOKEN,
            ));
        }
    }

    #[test]
    fn claude_desktop_gateway_auth_rejects_missing_malformed_and_non_utf8_headers() {
        assert_gateway_auth_rejected(validate_claude_desktop_gateway_token(
            &HeaderMap::new(),
            TEST_GATEWAY_TOKEN,
        ));

        for value in ["", "Basic abc", "Bearer", "Bearer wrong-token"] {
            assert_gateway_auth_rejected(validate_claude_desktop_gateway_token(
                &authorization_headers(value),
                TEST_GATEWAY_TOKEN,
            ));
        }

        let mut non_utf8 = HeaderMap::new();
        non_utf8.insert(AUTHORIZATION, HeaderValue::from_bytes(b"\xff").unwrap());
        assert_gateway_auth_rejected(validate_claude_desktop_gateway_token(
            &non_utf8,
            TEST_GATEWAY_TOKEN,
        ));
    }

    #[test]
    fn claude_desktop_gateway_auth_preserves_bearer_case_and_whitespace_behavior() {
        for value in [
            format!("bearer {TEST_GATEWAY_TOKEN}"),
            format!("Bearer   {TEST_GATEWAY_TOKEN}  "),
        ] {
            assert!(validate_claude_desktop_gateway_token(
                &authorization_headers(&value),
                TEST_GATEWAY_TOKEN
            )
            .is_ok());
        }

        assert_gateway_auth_rejected(validate_claude_desktop_gateway_token(
            &authorization_headers(&format!("BEARER {TEST_GATEWAY_TOKEN}")),
            TEST_GATEWAY_TOKEN,
        ));
    }

    #[tokio::test]
    async fn claude_desktop_gateway_auth_entry_uses_uniform_401_response() {
        let db = Database::memory().expect("in-memory database");
        db.set_setting("claude_desktop_gateway_token", TEST_GATEWAY_TOKEN)
            .expect("seed gateway token");

        assert!(validate_claude_desktop_gateway_auth_for_db(
            &db,
            &authorization_headers(&format!("Bearer {TEST_GATEWAY_TOKEN}"))
        )
        .is_ok());

        let mut non_utf8 = HeaderMap::new();
        non_utf8.insert(AUTHORIZATION, HeaderValue::from_bytes(b"\xff").unwrap());

        let invalid_headers = [
            HeaderMap::new(),
            authorization_headers(""),
            authorization_headers("Basic abc"),
            authorization_headers("Bearer wrong-token"),
            authorization_headers(&format!("Bearer {}", &TEST_GATEWAY_TOKEN[..4])),
            non_utf8,
        ];

        let mut expected_body = None;
        for headers in invalid_headers {
            let response = validate_claude_desktop_gateway_auth_for_db(&db, &headers)
                .expect_err("invalid authentication must fail")
                .into_response();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

            let body = response
                .into_body()
                .collect()
                .await
                .expect("collect error response body")
                .to_bytes();
            let body: serde_json::Value =
                serde_json::from_slice(&body).expect("parse error response body");
            assert!(!body.to_string().contains(TEST_GATEWAY_TOKEN));
            if let Some(expected_body) = &expected_body {
                assert_eq!(&body, expected_body);
            } else {
                expected_body = Some(body);
            }
        }
    }
}

#[cfg(test)]
mod sse_aggregation_tests {
    use super::{body_looks_like_sse, chat_sse_to_response_value, responses_sse_to_response_value};
    use crate::proxy::ProxyError;

    #[test]
    fn body_looks_like_sse_detects_unlabeled_sse_prefixes() {
        assert!(body_looks_like_sse("data: {\"id\":\"1\"}\n\n"));
        assert!(body_looks_like_sse("event: message\ndata: {}\n\n"));
        // SSE 规范的另两种字段行也可能打头
        assert!(body_looks_like_sse("id: 1\ndata: {}\n\n"));
        assert!(body_looks_like_sse("retry: 3000\ndata: {}\n\n"));
        // OpenRouter 会在流前发注释行
        assert!(body_looks_like_sse(
            ": OPENROUTER PROCESSING\n\ndata: {}\n\n"
        ));
        // BOM + 前导空白
        assert!(body_looks_like_sse("\u{feff}\n  data: {}\n\n"));
        // HTML 拦截页与普通文本不应误判为 SSE
        assert!(!body_looks_like_sse("<html><body>blocked</body></html>"));
        assert!(!body_looks_like_sse("Bad Gateway"));
        assert!(!body_looks_like_sse(""));
    }

    #[test]
    fn chat_sse_to_response_value_collects_reasoning_alias() {
        // OpenRouter/Kimi 用 reasoning（字符串），部分网关用对象形态
        let sse = "data: {\"id\":\"c1\",\"model\":\"kimi-k2.6\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\"think\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":{\"content\":\"ing\"},\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(
            response["choices"][0]["message"]["reasoning_content"],
            "thinking"
        );
        assert_eq!(response["choices"][0]["message"]["content"], "ok");
    }

    #[test]
    fn chat_sse_to_response_value_collects_reasoning_details() {
        // MiMo/OpenRouter 等只发 reasoning_details（数组形态）的 provider，
        // 经公共提取器兜底，不能丢思考内容
        let sse = "data: {\"id\":\"c1\",\"model\":\"mimo\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\"think\"}]},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\"ing\"}],\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(
            response["choices"][0]["message"]["reasoning_content"],
            "thinking"
        );
        assert_eq!(response["choices"][0]["message"]["content"], "ok");
    }

    #[test]
    fn responses_sse_to_response_value_edge_cases() {
        for (case, sse, id) in [
            // 错标 SSE 兜底/非规范上游：最后的 response.completed 后没有空行分隔
            (
                "responses_sse_to_response_value_handles_missing_trailing_blank_line",
                "event: response.completed\n\
data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_tail\",\"status\":\"completed\",\"model\":\"gpt-5.4\",\"output\":[],\"usage\":{\"input_tokens\":3,\"output_tokens\":1}}}\n",
                "resp_tail",
            ),
            // 截断的残余尾块不能破坏已聚合好的完整响应（codex_oauth 路径复用本函数）
            (
                "responses_sse_to_response_value_ignores_truncated_trailing_block",
                "event: response.completed\n\
data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_ok\",\"status\":\"completed\",\"model\":\"gpt-5.4\",\"output\":[],\"usage\":{\"input_tokens\":3,\"output_tokens\":1}}}\n\
\n\
event: response.extra\n\
data: {\"type\":\"resp",
                "resp_ok",
            ),
        ] {
            let response = responses_sse_to_response_value(sse).unwrap();

            assert_eq!(response["id"], id, "{case}");
        }
    }

    #[test]
    fn chat_sse_to_response_value_skips_azure_placeholder_envelope() {
        // Azure content-filter 前置块带 ""/0 占位，不能冻结 envelope 字段
        let sse = "data: {\"id\":\"\",\"model\":\"\",\"created\":0,\"object\":\"\",\"choices\":[],\"prompt_filter_results\":[]}\n\n\
data: {\"id\":\"chatcmpl-real\",\"model\":\"gpt-5.4\",\"created\":42,\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["id"], "chatcmpl-real");
        assert_eq!(response["model"], "gpt-5.4");
        assert_eq!(response["created"], 42);
    }

    #[test]
    fn chat_sse_to_response_value_tolerates_null_error_field() {
        // one-api 系网关每个 chunk 都带 "error": null，不能误判为上游错误
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"error\":null,\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["message"]["content"], "hi");
    }

    #[test]
    fn chat_sse_to_response_value_first_finish_reason_wins() {
        // kimi-k2.6 等会在 tool_use 后再发带 finish_reason 的尾块，
        // 尾块 "stop" 不能覆盖先到的 "tool_calls"（对齐 streaming.rs first-wins）
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"f\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["finish_reason"], "tool_calls");
    }

    #[test]
    fn chat_sse_to_response_value_unwraps_message_shaped_fake_stream() {
        // 假流式中转把完整 chat.completion 包成单个 SSE 事件（message 而非 delta）
        let sse = "data: {\"id\":\"c1\",\"object\":\"chat.completion\",\"model\":\"m\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":\"full answer\"},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["message"]["content"], "full answer");
        assert_eq!(response["choices"][0]["finish_reason"], "stop");
    }

    #[test]
    fn chat_sse_to_response_value_message_snapshot_overrides_deltas() {
        // 混合形态：先发增量再发完整 message 快照时，快照覆盖增量（防双计）
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"par\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":\"full\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["message"]["content"], "full");
    }

    #[test]
    fn chat_sse_to_response_value_backfills_sparse_tool_call_ids() {
        // index 空洞的空壳被丢弃；缺 id 的按原始 index 回填 tool_call_{idx}
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":1,\"function\":{\"name\":\"f2\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        let tool_calls = response["choices"][0]["message"]["tool_calls"]
            .as_array()
            .unwrap();
        assert_eq!(tool_calls.len(), 1, "index 0 的空壳应被丢弃");
        assert_eq!(tool_calls[0]["id"], "tool_call_1");
        assert_eq!(tool_calls[0]["function"]["name"], "f2");
    }

    #[test]
    fn chat_sse_to_response_value_strips_bom_before_parsing() {
        // 嗅探器接受 BOM，块解析也必须剥掉它，否则首个 data 行静默丢失
        let sse = "\u{feff}data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["message"]["content"], "hi");
    }

    #[test]
    fn chat_sse_to_response_value_aggregates_text_finish_reason_and_usage() {
        let sse = "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":123,\"model\":\"gpt-5.4\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hel\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"chatcmpl-1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"lo\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"chatcmpl-1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2,\"total_tokens\":12}}\n\n\
data: [DONE]\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["id"], "chatcmpl-1");
        assert_eq!(response["object"], "chat.completion");
        assert_eq!(response["model"], "gpt-5.4");
        assert_eq!(response["choices"][0]["message"]["role"], "assistant");
        assert_eq!(response["choices"][0]["message"]["content"], "Hello");
        assert_eq!(response["choices"][0]["finish_reason"], "stop");
        assert_eq!(response["usage"]["prompt_tokens"], 10);
    }

    #[test]
    fn chat_sse_to_response_value_merges_tool_call_argument_fragments() {
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"get_weather\",\"arguments\":\"\"}}]},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"city\\\":\"}}]},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"SF\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        let tool_call = &response["choices"][0]["message"]["tool_calls"][0];
        assert_eq!(tool_call["id"], "call_1");
        assert_eq!(tool_call["function"]["name"], "get_weather");
        assert_eq!(tool_call["function"]["arguments"], "{\"city\":\"SF\"}");
        assert_eq!(response["choices"][0]["finish_reason"], "tool_calls");
    }

    #[test]
    fn chat_sse_to_response_value_collects_reasoning_content() {
        let sse = "data: {\"id\":\"c1\",\"model\":\"deepseek-r2\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"think\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"ing\",\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(
            response["choices"][0]["message"]["reasoning_content"],
            "thinking"
        );
        assert_eq!(response["choices"][0]["message"]["content"], "ok");
    }

    #[test]
    fn chat_sse_to_response_value_handles_missing_trailing_blank_line() {
        // 非规范上游/半截流：最后一个事件后没有空行分隔
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["message"]["content"], "hi");
    }

    #[test]
    fn chat_sse_to_response_value_handles_crlf_delimiters() {
        // 真实 HTTP SSE 按规范使用 \r\n\r\n 分隔事件
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":null}]}\r\n\
\r\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\r\n\
\r\n\
data: [DONE]\r\n\
\r\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["message"]["content"], "hi");
        assert_eq!(response["choices"][0]["finish_reason"], "stop");
    }

    #[test]
    fn chat_sse_to_response_value_propagates_upstream_error_event() {
        let sse = "data: {\"error\":{\"message\":\"rate limited by gateway\",\"code\":429}}\n\n";

        let err = chat_sse_to_response_value(sse).unwrap_err();
        match err {
            ProxyError::TransformError(msg) => assert!(msg.contains("rate limited by gateway")),
            other => panic!("expected TransformError, got {other:?}"),
        }
    }

    #[test]
    fn chat_sse_to_response_value_rejects_truncated_stream() {
        // 只有内容增量、无 finish_reason 也无 [DONE]：close-delimited 截断不可
        // 在字节层检测，必须按截断报错而非静默返回半截内容
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"par\"},\"finish_reason\":null}]}\n\n";

        let err = chat_sse_to_response_value(sse).unwrap_err();
        match err {
            ProxyError::TransformError(msg) => assert!(msg.contains("truncated")),
            other => panic!("expected TransformError, got {other:?}"),
        }
    }

    #[test]
    fn chat_sse_to_response_value_accepts_done_marker_without_finish_reason() {
        // 非规范上游可能不发 finish_reason 但正常收尾 [DONE]：视为完成
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":null}]}\n\n\
data: [DONE]\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();

        assert_eq!(response["choices"][0]["message"]["content"], "hi");
        assert_eq!(
            response["choices"][0]["finish_reason"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn chat_sse_to_response_value_rejects_stream_without_chunks() {
        let err = chat_sse_to_response_value(": keepalive\n\ndata: [DONE]\n\n").unwrap_err();
        match err {
            ProxyError::TransformError(msg) => {
                assert!(msg.contains("No chat completion choices"))
            }
            other => panic!("expected TransformError, got {other:?}"),
        }
    }

    #[test]
    fn chat_sse_to_response_value_rejects_choiceless_stream_despite_done() {
        // metadata/usage-only chunk + [DONE]、全程无 choice payload：
        // 不能凭 [DONE] 包装成空内容假成功（saw_choice 必须以 choice 为证据）
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":0,\"total_tokens\":1}}\n\n\
data: [DONE]\n\n";

        let err = chat_sse_to_response_value(sse).unwrap_err();
        match err {
            ProxyError::TransformError(msg) => {
                assert!(msg.contains("No chat completion choices"), "{msg}")
            }
            other => panic!("expected TransformError, got {other:?}"),
        }
    }

    #[test]
    fn chat_sse_to_response_value_huge_tool_call_index_does_not_oom() {
        // C1：上游可控的巨大 index 不得 densify 数组（旧实现会 OOM 整个进程）；
        // BTreeMap 只占一个槽，且原始 index 用于回填合成 id
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":4000000000,\"function\":{\"name\":\"f\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        let tool_calls = response["choices"][0]["message"]["tool_calls"]
            .as_array()
            .unwrap();
        assert_eq!(tool_calls.len(), 1);
        assert_eq!(tool_calls[0]["id"], "tool_call_4000000000");
        assert_eq!(tool_calls[0]["function"]["name"], "f");
    }

    #[test]
    fn chat_sse_to_response_value_empty_delta_falls_back_to_message_snapshot() {
        // C3：同一 choice 同时带空 delta:{} 与完整 message 快照——不能因 delta 键
        // 存在就短路到空 delta、丢掉 message 内容（finish_reason 还会击穿守卫）
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{},\"message\":{\"role\":\"assistant\",\"content\":\"full answer\"},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        assert_eq!(response["choices"][0]["message"]["content"], "full answer");
        assert_eq!(response["choices"][0]["finish_reason"], "stop");
    }

    #[test]
    fn chat_sse_to_response_value_empty_delta_scaffold_does_not_wipe_real_content() {
        // C3 反向陷阱：每个 chunk 都带真内容 delta + 空 message 壳时，不能让空
        // message 触发 clear 抹掉累计内容（delta 非空则优先 delta，不走快照覆盖）
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"message\":{},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" there\"},\"message\":{},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        assert_eq!(response["choices"][0]["message"]["content"], "hi there");
    }

    #[test]
    fn chat_sse_to_response_value_object_form_tool_arguments_preserved() {
        // C16：message 快照里 arguments 作对象回传时序列化保留，不能丢成空输入
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"tool_calls\":[{\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"get_weather\",\"arguments\":{\"city\":\"SF\"}}}]},\"finish_reason\":\"tool_calls\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        let args = response["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(args).unwrap();
        assert_eq!(parsed["city"], "SF");
    }

    #[test]
    fn chat_sse_to_response_value_collects_refusal() {
        // C15：delta.refusal 字符串并入可见内容，避免拒绝响应变空消息假成功
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"refusal\":\"I can't help with that.\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        assert_eq!(
            response["choices"][0]["message"]["content"],
            "I can't help with that."
        );
    }

    #[test]
    fn chat_sse_to_response_value_maps_legacy_function_call() {
        // C17：legacy function_call → 单个 tool_call，避免 finish_reason
        // function_call 映射成 tool_use 却零工具块卡死 agent
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":null,\"function_call\":{\"name\":\"get_weather\",\"arguments\":\"{\\\"city\\\":\\\"SF\\\"}\"}},\"finish_reason\":\"function_call\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        let tc = &response["choices"][0]["message"]["tool_calls"][0];
        assert_eq!(tc["function"]["name"], "get_weather");
        assert_eq!(tc["function"]["arguments"], "{\"city\":\"SF\"}");
    }

    #[test]
    fn chat_sse_to_response_value_event_error_fails_even_after_complete_choice() {
        // C18：event:error（data 无 error 键）即便跟在完整 choice 后也判失败，
        // 不能伪装成成功
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"},\"finish_reason\":\"stop\"}]}\n\n\
event: error\n\
data: {\"message\":\"insufficient_user_quota\",\"code\":429}\n\n";

        let err = chat_sse_to_response_value(sse).unwrap_err();
        match err {
            ProxyError::TransformError(msg) => {
                assert!(msg.contains("insufficient_user_quota"), "{msg}")
            }
            other => panic!("expected TransformError, got {other:?}"),
        }
    }

    #[test]
    fn chat_sse_to_response_value_tolerates_empty_error_placeholder() {
        // C12：error 为空对象 / 空消息等占位形状不得误杀成功流
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"error\":{},\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        assert_eq!(response["choices"][0]["message"]["content"], "hi");
    }

    #[test]
    fn chat_sse_to_response_value_tolerates_truncated_residual_after_complete() {
        // C2：完整 finish_reason 块后尾块被掐断（半截 JSON），不能误杀已完整的聚合
        let sse = "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n\
data: {\"usage\":{\"prompt_to";

        let response = chat_sse_to_response_value(sse).unwrap();
        assert_eq!(response["choices"][0]["message"]["content"], "hi");
    }

    #[test]
    fn chat_sse_to_response_value_float_zero_does_not_freeze_envelope() {
        // C14：浮点 0.0 占位的 created 不得冻结 envelope，真值应能覆盖
        let sse = "data: {\"id\":\"\",\"model\":\"\",\"created\":0.0,\"choices\":[]}\n\n\
data: {\"id\":\"chatcmpl-real\",\"model\":\"m\",\"created\":42,\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        assert_eq!(response["created"], 42);
        assert_eq!(response["id"], "chatcmpl-real");
    }

    #[test]
    fn chat_sse_to_response_value_synthesizes_id_when_absent() {
        // C9：上游无 id 时合成非空唯一 id，避免下游 dedup 退化成常量碰撞覆盖
        let sse = "data: {\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n";

        let r1 = chat_sse_to_response_value(sse).unwrap();
        let r2 = chat_sse_to_response_value(sse).unwrap();
        let id1 = r1["id"].as_str().unwrap();
        let id2 = r2["id"].as_str().unwrap();
        assert!(!id1.is_empty());
        assert_ne!(id1, id2, "两次无 id 聚合应产出不同 id 以避免 dedup 碰撞");
    }

    #[test]
    fn chat_sse_to_response_value_accepts_indented_data_lines() {
        // C4：行首缩进的 data 行（嗅探器宽容接受）也应能被聚合，不静默丢失
        let sse = "  data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n";

        let response = chat_sse_to_response_value(sse).unwrap();
        assert_eq!(response["choices"][0]["message"]["content"], "hi");
    }

    #[test]
    fn responses_sse_to_response_value_collects_output_items() {
        let sse = r#"event: response.output_item.done
data: {"type":"response.output_item.done","item":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"hello"}]}}

event: response.completed
data: {"type":"response.completed","response":{"id":"resp_1","status":"completed","model":"gpt-5.4","output":[],"usage":{"input_tokens":10,"output_tokens":2}}}

"#;

        let response = responses_sse_to_response_value(sse).unwrap();

        assert_eq!(response["id"], "resp_1");
        assert_eq!(response["output"][0]["type"], "message");
        assert_eq!(response["output"][0]["content"][0]["text"], "hello");
    }

    #[test]
    fn responses_sse_to_response_value_handles_crlf_delimiters() {
        // SseBlocks 支持 LF/CRLF 任意组合形成的四种事件分隔符；
        // 此处覆盖 \r\n\r\n，避免 CRLF 上游响应触发 TransformError。
        let sse = "event: response.output_item.done\r\n\
data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"hi\"}]}}\r\n\
\r\n\
event: response.completed\r\n\
data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_crlf\",\"status\":\"completed\",\"model\":\"gpt-5.4\",\"output\":[],\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}\r\n\
\r\n";

        let response = responses_sse_to_response_value(sse).unwrap();

        assert_eq!(response["id"], "resp_crlf");
        assert_eq!(response["output"][0]["type"], "message");
        assert_eq!(response["output"][0]["content"][0]["text"], "hi");
    }

    #[test]
    fn responses_sse_to_response_value_returns_err_on_response_failed() {
        let sse = "event: response.failed\n\
data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"message\":\"upstream blew up\"}}}\n\n";

        let err = responses_sse_to_response_value(sse).unwrap_err();
        match err {
            ProxyError::TransformError(msg) => assert!(msg.contains("upstream blew up")),
            other => panic!("expected TransformError, got {other:?}"),
        }
    }

    #[test]
    fn responses_sse_to_response_value_errors_when_no_terminal_event() {
        let sse = "event: response.output_item.done\n\
data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"message\"}}\n\n";

        assert!(responses_sse_to_response_value(sse).is_err());
    }

    #[test]
    fn responses_sse_to_response_value_accepts_incomplete_terminal_event() {
        let sse = concat!(
            "event: response.incomplete\n",
            "data: {\"type\":\"response.incomplete\",\"response\":{\"id\":\"resp_incomplete\",\"status\":\"incomplete\",\"incomplete_details\":{\"reason\":\"max_output_tokens\"},\"output\":[],\"usage\":{\"input_tokens\":7,\"output_tokens\":16}}}\n"
        );

        let response = responses_sse_to_response_value(sse).unwrap();
        assert_eq!(response["id"], "resp_incomplete");
        assert_eq!(response["status"], "incomplete");
        assert_eq!(
            response["incomplete_details"]["reason"],
            "max_output_tokens"
        );
        assert_eq!(response["usage"]["input_tokens"], 7);
        assert_eq!(response["usage"]["output_tokens"], 16);
    }

    #[test]
    fn responses_sse_to_response_value_uses_payload_type_without_event_names() {
        let sse = concat!(
            "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Hi\"}]}}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_data_only\",\"status\":\"completed\",\"output\":[]}}\n\n"
        );

        let response = responses_sse_to_response_value(sse).unwrap();
        assert_eq!(response["id"], "resp_data_only");
        assert_eq!(response["output"][0]["content"][0]["text"], "Hi");
    }

    #[test]
    fn responses_sse_to_response_value_preserves_data_only_failure() {
        let sse = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"message\":\"upstream failed\"}}}\n\n";

        let err = responses_sse_to_response_value(sse).unwrap_err();
        assert!(matches!(err, ProxyError::TransformError(message) if message == "upstream failed"));
    }

    #[test]
    fn responses_sse_to_response_value_prefers_explicit_event_name() {
        let sse = concat!(
            "event: response.failed\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"error\":{\"message\":\"upstream failed\"}}}\n\n"
        );

        let err = responses_sse_to_response_value(sse).unwrap_err();
        assert!(matches!(err, ProxyError::TransformError(message) if message == "upstream failed"));
    }

    /// 上游 9403960f：响应转换按这次请求解析出的格式，不按供应商级默认
    #[test]
    fn claude_response_transform_follows_the_resolved_format() {
        use super::claude_response_needs_transform;

        // Copilot defaults to converting, but a request resolved to native Messages
        // gets an Anthropic response back and must pass through untouched.
        assert!(!claude_response_needs_transform(Some("anthropic"), true));
        assert!(claude_response_needs_transform(Some("openai_chat"), true));
        assert!(claude_response_needs_transform(
            Some("openai_responses"),
            false
        ));
        assert!(claude_response_needs_transform(None, true));
        assert!(!claude_response_needs_transform(None, false));
    }

    async fn claude_responses_ctx(
        request: &serde_json::Value,
    ) -> (
        crate::proxy::server::ProxyState,
        crate::proxy::handler_context::RequestContext,
    ) {
        use crate::app_config::AppType;
        use crate::database::Database;
        use crate::mode::stack::StackTarget;
        use crate::provider::Provider;
        use crate::proxy::{handler_context::RequestContext, server::ProxyState};
        use std::sync::Arc;

        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        state.config.write().await.enable_logging = false;
        let ctx = RequestContext::new_with_stack(
            &state,
            request,
            &axum::http::HeaderMap::new(),
            AppType::Claude,
            "Claude",
            "claude",
            Some(StackTarget {
                provider: Provider::with_id(
                    "responses-error-test".into(),
                    "Test Provider".into(),
                    serde_json::json!({}),
                    None,
                ),
                upstream_model: "test-model".into(),
                original_model: "test-model".into(),
            }),
        )
        .await
        .unwrap();
        (state, ctx)
    }

    fn buffered(
        content_type: &'static str,
        body: &'static str,
    ) -> crate::proxy::hyper_client::ProxyResponse {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            "content-type",
            axum::http::HeaderValue::from_static(content_type),
        );
        crate::proxy::hyper_client::ProxyResponse::buffered(
            axum::http::StatusCode::OK,
            headers,
            bytes::Bytes::from_static(body.as_bytes()),
        )
    }

    /// 上游 #10286：网关把 Responses SSE 聚合成 JSON、却保留了 SSE 响应头时，按 JSON 转换。
    #[tokio::test]
    async fn non_streaming_responses_accepts_json_body_with_sse_header() {
        use http_body_util::BodyExt;

        let request = serde_json::json!({
            "model": "test-model", "stream": false, "max_tokens": 16,
            "messages": [{"role": "user", "content": "Hi"}]
        });
        let (state, ctx) = claude_responses_ctx(&request).await;
        let responses_json = r#"{"id":"resp-validation","model":"test-model","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hi"}]}],"usage":{"input_tokens":7,"output_tokens":1}}"#;
        let response = super::handle_claude_transform(
            buffered("text/event-stream", responses_json),
            &ctx,
            &state,
            super::ClaudeResponseContext::from_request(&request),
            false,
            "openai_responses",
            None,
        )
        .await
        .unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let anthropic: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(anthropic["content"][0]["text"], "Hi");
        assert_eq!(anthropic["stop_reason"], "end_turn");
        assert_eq!(anthropic["usage"]["output_tokens"], 1);
    }

    /// 上游 #10286：失败 / 取消的 JSON、错误信封与没有终止事件的 SSE，不管带哪种
    /// Content-Type 都报转换错误，不静默当成功。
    #[tokio::test]
    async fn non_streaming_responses_rejects_failed_json_and_unterminated_sse() {
        let request = serde_json::json!({
            "model": "test-model", "stream": false, "max_tokens": 16,
            "messages": [{"role": "user", "content": "Hi"}]
        });
        let (state, ctx) = claude_responses_ctx(&request).await;

        for (body, expected_error) in [
            (
                r#"{"id":"resp-failed","status":"failed","output":[],"error":{"message":"synthetic JSON failure"}}"#,
                "synthetic JSON failure",
            ),
            (
                r#"{"id":"resp-cancelled","status":"cancelled","output":[],"error":{"message":"synthetic cancellation"}}"#,
                "synthetic cancellation",
            ),
            (
                r#"{"error":{"message":"synthetic error envelope"}}"#,
                "synthetic error envelope",
            ),
            (
                "event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"partial\"}]}}\n\n",
                "No response.completed or response.incomplete event",
            ),
            (
                "event: response.failed\ndata: {\"type\":\"response.failed\",\"response\":{\"error\":{\"message\":\"synthetic SSE failure\"}}}\n\n",
                "synthetic SSE failure",
            ),
        ] {
            for content_type in ["application/json", "text/event-stream"] {
                let error = super::handle_claude_transform(
                    buffered(content_type, body),
                    &ctx,
                    &state,
                    super::ClaudeResponseContext::from_request(&request),
                    false,
                    "openai_responses",
                    None,
                )
                .await
                .unwrap_err();

                match error {
                    ProxyError::TransformError(message) => assert!(
                        message.contains(expected_error),
                        "{content_type}: expected {expected_error:?}, got {message:?}"
                    ),
                    other => panic!("expected TransformError, got {other:?}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod copilot_native_responses_tests {
    use super::*;
    use crate::{
        database::Database,
        mode::stack::StackTarget,
        provider::{Provider, ProviderMeta},
        proxy::hyper_client::ProxyResponse,
    };
    use futures::StreamExt;
    use std::sync::Arc;

    async fn context(copilot: bool) -> (ProxyState, RequestContext) {
        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        let mut provider = Provider::with_id(
            "native".to_string(),
            "Native Responses".to_string(),
            json!({}),
            None,
        );
        if copilot {
            provider.meta = Some(ProviderMeta {
                provider_type: Some("github_copilot".to_string()),
                ..Default::default()
            });
        }
        let ctx = RequestContext::new_with_stack(
            &state,
            &json!({ "model": "gpt-test", "stream": true }),
            &axum::http::HeaderMap::new(),
            AppType::Codex,
            "Codex",
            "codex",
            Some(StackTarget {
                provider,
                upstream_model: "gpt-test".to_string(),
                original_model: "gpt-test".to_string(),
            }),
        )
        .await
        .unwrap();
        (state, ctx)
    }

    fn changing_message_ids() -> String {
        [
            json!({ "type": "response.created", "response": { "id": "resp_1" } }),
            json!({ "type": "response.output_item.added", "output_index": 0,
                "item": { "type": "message", "id": "copilot_added", "role": "assistant",
                    "phase": "commentary", "status": "in_progress", "content": [] } }),
            json!({ "type": "response.content_part.added", "output_index": 0,
                "content_index": 0, "item_id": "copilot_part",
                "part": { "type": "output_text", "text": "" } }),
            json!({ "type": "response.output_text.delta", "output_index": 0,
                "content_index": 0, "item_id": "copilot_delta", "delta": "Hello" }),
            json!({ "type": "response.output_text.done", "output_index": 0,
                "content_index": 0, "item_id": "copilot_text_done", "text": "Hello" }),
            json!({ "type": "response.content_part.done", "output_index": 0,
                "content_index": 0, "item_id": "copilot_part_done",
                "part": { "type": "output_text", "text": "Hello" } }),
            json!({ "type": "response.output_item.done", "output_index": 0,
                "item": { "type": "message", "id": "copilot_done", "role": "assistant",
                    "phase": "commentary", "status": "completed",
                    "content": [{ "type": "output_text", "text": "Hello" }] } }),
            json!({ "type": "response.completed", "response": {
                "id": "resp_1", "status": "completed", "model": "gpt-test",
                "output": [{ "type": "message", "id": "copilot_done", "role": "assistant",
                    "phase": "commentary", "status": "completed",
                    "content": [{ "type": "output_text", "text": "Hello" }] }],
                "usage": { "input_tokens": 3, "output_tokens": 1 } } }),
        ]
        .into_iter()
        .map(|event| {
            format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            )
        })
        .collect()
    }

    fn upstream(body: &str) -> ProxyResponse {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("content-type", "text/event-stream".parse().unwrap());
        headers.insert("content-length", body.len().to_string().parse().unwrap());
        ProxyResponse::buffered(
            StatusCode::OK,
            headers,
            Bytes::copy_from_slice(body.as_bytes()),
        )
    }

    async fn body_and_events(response: axum::response::Response) -> (Bytes, Vec<Value>) {
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get("content-length").is_none());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let mut events = Vec::new();
        for block in SseBlocks::new(std::str::from_utf8(&body).unwrap()) {
            let data = block
                .lines()
                .filter_map(|line| strip_sse_field(line, "data"))
                .collect::<Vec<_>>()
                .join("\n");
            if !data.is_empty() && data.trim() != "[DONE]" {
                events.push(serde_json::from_str(&data).unwrap());
            }
        }
        (body, events)
    }

    #[tokio::test]
    async fn copilot_messages_keep_the_original_id_until_completion() {
        let (state, ctx) = context(true).await;
        let response = handle_codex_late_arguments_repair(
            upstream(&changing_message_ids()),
            &ctx,
            &state,
            true,
            None,
        )
        .await
        .unwrap();
        let (_, events) = body_and_events(response).await;

        assert_eq!(events.len(), 8);
        assert_eq!(events[1]["item"]["id"], "copilot_added");
        assert_eq!(events[2]["item_id"], "copilot_added");
        assert_eq!(events[3]["item_id"], "copilot_added");
        assert_eq!(events[3]["delta"], "Hello");
        assert_eq!(events[4]["item_id"], "copilot_added");
        assert_eq!(events[5]["item_id"], "copilot_added");
        assert_eq!(events[6]["item"]["id"], "copilot_added");
        assert_eq!(events[6]["item"]["phase"], "commentary");
        assert_eq!(events[6]["item"]["content"][0]["text"], "Hello");
        assert_eq!(events[7]["response"]["output"][0]["id"], "copilot_added");
        assert_eq!(events[7]["response"]["id"], "resp_1");
        assert_eq!(events[7]["response"]["usage"]["output_tokens"], 1);
    }

    #[tokio::test]
    async fn other_native_providers_keep_their_original_events() {
        let (state, ctx) = context(false).await;
        let input = changing_message_ids();
        let response =
            handle_codex_late_arguments_repair(upstream(&input), &ctx, &state, true, None)
                .await
                .unwrap();
        let (body, _) = body_and_events(response).await;

        assert_eq!(body.as_ref(), input.as_bytes());
    }

    #[tokio::test]
    async fn copilot_auto_compaction_hook_requires_a_successful_summary_after_repair_or_conversion()
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (state, ctx) = context(true).await;
        for (chat, success) in [(true, true), (true, false), (false, true), (false, false)] {
            let fired = Arc::new(AtomicBool::new(false));
            let hook = fired.clone();
            let wire = if chat {
                let finish = if success { "stop" } else { "length" };
                let event = json!({"id":"chat", "choices":[{"index":0,
                    "delta":{"content":"A summary"}, "finish_reason":finish}]});
                format!("data: {event}\n\ndata: [DONE]\n\n")
            } else {
                let status = if success { "completed" } else { "incomplete" };
                let event = json!({"type":"response.completed", "response": {
                    "id":"compact", "status":status, "output":[{"type":"compaction",
                    "id":"cmp_1","encrypted_content":"opaque-summary"}]
                }});
                format!("data: {event}\n\n")
            };
            let upstream = upstream(&wire).with_success_terminal_hook(Box::new(move || {
                Box::pin(async move { hook.store(true, Ordering::Relaxed) })
            }));
            let response = if chat {
                let tools = transform_codex_chat::build_codex_tool_context_from_request(
                    &json!({"input":[{"type":"compaction_trigger"}]}),
                );
                handle_codex_chat_to_responses_transform(upstream, &ctx, &state, true, tools, None)
                    .await
            } else {
                handle_codex_late_arguments_repair(upstream, &ctx, &state, true, None).await
            }
            .unwrap();
            let (_, events) = body_and_events(response).await;
            assert!(!events.is_empty());
            assert_eq!(
                fired.load(Ordering::Relaxed),
                success,
                "chat={chat}, success={success}"
            );
        }
    }

    /// 上游 #8528：只有推理、正文为空的非流式 Chat 回合转换失败时，用量照样记一次。
    #[tokio::test]
    async fn reasoning_only_chat_error_records_nonstreaming_usage_once() {
        let (state, ctx) = context(false).await;
        state.config.write().await.enable_logging = true;
        let chat = json!({"data":{
            "id":"chatcmpl_123", "model":"gpt-test",
            "choices":[{"message":{"role":"assistant","reasoning_content":"thinking","content":"\n"},"finish_reason":"stop"}],
            "usage":{"prompt_tokens":32,"completion_tokens":12,"prompt_tokens_details":{"cached_tokens":8}}
        }});
        let upstream = ProxyResponse::buffered(
            StatusCode::OK,
            axum::http::HeaderMap::new(),
            Bytes::from(chat.to_string()),
        );
        let error = handle_codex_chat_to_responses_transform(
            upstream,
            &ctx,
            &state,
            false,
            Default::default(),
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ProxyError::TransformError(_)));
        let totals: (u32, u32, u32, u32) = state
            .db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*), SUM(input_tokens), SUM(output_tokens), SUM(cache_read_tokens) FROM proxy_request_logs",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(totals, (1, 32, 12, 8));
    }

    #[tokio::test]
    async fn claude_chat_auto_compaction_requires_an_unfiltered_summary() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (state, ctx) = context(true).await;
        for (finish, done) in [
            ("stop", "data: [DONE]\n\n"),
            ("content_filter", "data: [DONE]\n\n"),
            ("stop", ""),
        ] {
            let fired = Arc::new(AtomicBool::new(false));
            let flag = fired.clone();
            let chunk = json!({"id":"chat", "model":"chat-model", "choices":[{"index":0,
                "delta":{"role":"assistant", "content":"Partial summary"}, "finish_reason":finish}]});
            let stream = upstream(&format!("data: {chunk}\n\n{done}")).with_success_terminal_hook(
                Box::new(move || {
                    Box::pin(async move {
                        flag.store(true, Ordering::Relaxed);
                    })
                }),
            );
            let response = handle_claude_transform(
                stream,
                &ctx,
                &state,
                ClaudeResponseContext::from_request(&json!({})),
                true,
                "openai_chat",
                None,
            )
            .await
            .unwrap();
            let (_, events) = body_and_events(response).await;
            assert!(events.iter().any(|e| e["type"] == "message_stop"));
            assert_eq!(fired.load(Ordering::Relaxed), finish == "stop");
        }
    }

    #[tokio::test]
    async fn copilot_compaction_also_keeps_message_ids_stable() {
        let (state, ctx) = context(true).await;
        let response = handle_codex_native_compaction_response(
            upstream(&changing_message_ids()),
            &ctx,
            &state,
            None,
        )
        .await
        .unwrap();
        let (_, events) = body_and_events(response).await;
        let message = events
            .iter()
            .find(|event| {
                event["type"] == "response.output_item.done" && event["item"]["type"] == "message"
            })
            .unwrap();

        assert_eq!(message["item"]["id"], "copilot_added");
        assert_eq!(
            events
                .iter()
                .filter(|event| event["type"] == "response.output_item.done"
                    && event["item"]["type"] == "compaction")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn interleaved_items_keep_separate_ids_without_changing_tool_call_ids() {
        let (state, ctx) = context(true).await;
        let input: String = [
            json!({ "type": "response.output_item.added", "output_index": 0,
                "item": { "type": "message", "id": "message_start", "role": "assistant", "content": [] } }),
            json!({ "type": "response.output_item.added", "output_index": 1,
                "item": { "type": "reasoning", "id": "reasoning_start", "summary": [] } }),
            json!({ "type": "response.output_item.added", "output_index": 2,
                "item": { "type": "function_call", "id": "tool_start", "call_id": "call_1",
                    "name": "read_file", "arguments": "" } }),
            json!({ "type": "response.output_text.delta", "output_index": 0,
                "item_id": "message_delta", "content_index": 0, "delta": "Checking." }),
            json!({ "type": "response.reasoning_summary_text.delta", "output_index": 1,
                "item_id": "reasoning_delta", "summary_index": 0, "delta": "Need a file." }),
            json!({ "type": "response.function_call_arguments.delta", "output_index": 2,
                "item_id": "tool_delta", "delta": "{}" }),
            json!({ "type": "response.output_item.done", "output_index": 2,
                "item": { "type": "function_call", "id": "tool_done", "call_id": "call_1",
                    "name": "read_file", "arguments": "{}" } }),
            json!({ "type": "response.output_item.done", "output_index": 1,
                "item": { "type": "reasoning", "id": "reasoning_done",
                    "summary": [{ "type": "summary_text", "text": "Need a file." }],
                    "encrypted_content": "upstream-signed-reasoning" } }),
            json!({ "type": "response.output_item.done", "output_index": 0,
                "item": { "type": "message", "id": "message_done", "role": "assistant",
                    "content": [{ "type": "output_text", "text": "Checking." }] } }),
            json!({ "type": "response.completed", "response": { "id": "resp_1", "output": [
                { "type": "message", "id": "message_snapshot" },
                { "type": "reasoning", "id": "reasoning_snapshot", "encrypted_content": "upstream-signed-reasoning" },
                { "type": "function_call", "id": "tool_snapshot", "call_id": "call_1", "arguments": "{}" }
            ] } }),
        ]
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
        let response =
            handle_codex_late_arguments_repair(upstream(&input), &ctx, &state, true, None)
                .await
                .unwrap();
        let (_, events) = body_and_events(response).await;

        assert_eq!(events.len(), 10);
        assert_eq!(events[3]["item_id"], "message_start");
        assert_eq!(events[4]["item_id"], "reasoning_start");
        assert_eq!(events[5]["item_id"], "tool_start");
        assert_eq!(events[6]["item"]["id"], "tool_start");
        assert_eq!(events[6]["item"]["call_id"], "call_1");
        assert_eq!(events[6]["item"]["arguments"], "{}");
        assert_eq!(events[7]["item"]["id"], "reasoning_start");
        assert_eq!(
            events[7]["item"]["encrypted_content"],
            "upstream-signed-reasoning"
        );
        assert_eq!(events[8]["item"]["id"], "message_start");
        assert_eq!(events[9]["response"]["output"][0]["id"], "message_start");
        assert_eq!(events[9]["response"]["output"][1]["id"], "reasoning_start");
        assert_eq!(events[9]["response"]["output"][2]["id"], "tool_start");
        assert_eq!(events[9]["response"]["output"][2]["call_id"], "call_1");
    }

    #[tokio::test]
    async fn fragmented_utf8_and_unterminated_final_events_keep_stable_ids() {
        let (state, ctx) = context(true).await;
        let input = concat!(
            "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"start\",\"role\":\"assistant\",\"content\":[]}}\r\n\r\n",
            "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"delta\",\"delta\":\"你好\"}\r\n\r\n",
            "data: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"done\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"你好\"}]}}"
        );
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("content-type", "text/event-stream".parse().unwrap());
        let chunks: Vec<_> = input
            .as_bytes()
            .chunks(1)
            .map(|chunk| Ok::<_, std::io::Error>(Bytes::copy_from_slice(chunk)))
            .collect();
        let response = handle_codex_late_arguments_repair(
            ProxyResponse::streamed(StatusCode::OK, headers, futures::stream::iter(chunks)),
            &ctx,
            &state,
            true,
            None,
        )
        .await
        .unwrap();
        let (_, events) = body_and_events(response).await;

        assert_eq!(events.len(), 3);
        assert_eq!(events[1]["item_id"], "start");
        assert_eq!(events[1]["delta"], "你好");
        assert_eq!(events[2]["item"]["id"], "start");
        assert_eq!(events[2]["item"]["content"][0]["text"], "你好");
    }

    #[tokio::test]
    async fn copilot_stable_ids_and_sse_metadata_are_preserved() {
        let (state, ctx) = context(true).await;
        let input = concat!(
            ": keepalive\n\n",
            "id: upstream-event-1\nretry: 1000\nevent: response.output_item.added\n",
            "data: { \"type\": \"response.output_item.added\", \"output_index\": 0, \"item\": { \"type\": \"message\", \"id\": \"stable\" } }\n\n",
            "event: response.output_item.done\n",
            "data: { \"type\": \"response.output_item.done\", \"output_index\": 0, \"item\": { \"type\": \"message\", \"id\": \"stable\" } }\n\n",
            "data: [DONE]\n\n"
        );
        let response =
            handle_codex_late_arguments_repair(upstream(input), &ctx, &state, true, None)
                .await
                .unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();

        assert_eq!(body.as_ref(), input.as_bytes());
    }

    #[tokio::test]
    async fn copilot_text_is_streamed_before_the_item_finishes() {
        let (state, ctx) = context(true).await;
        let added = "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"start\"}}\n\n";
        let delta = "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"delta\",\"delta\":\"Hello\"}\n\n";
        let stream = futures::stream::iter([
            Ok::<_, std::io::Error>(Bytes::from_static(added.as_bytes())),
            Ok(Bytes::from_static(delta.as_bytes())),
        ])
        .chain(futures::stream::pending());
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("content-type", "text/event-stream".parse().unwrap());
        let response = handle_codex_late_arguments_repair(
            ProxyResponse::streamed(StatusCode::OK, headers, stream),
            &ctx,
            &state,
            true,
            None,
        )
        .await
        .unwrap();
        let mut body = response.into_body();

        for expected in ["response.output_item.added", "response.output_text.delta"] {
            let frame = tokio::time::timeout(std::time::Duration::from_secs(1), body.frame())
                .await
                .expect("must not wait for the completed item")
                .unwrap()
                .unwrap()
                .into_data()
                .unwrap();
            let text = std::str::from_utf8(&frame).unwrap();
            let data = text
                .lines()
                .find_map(|line| strip_sse_field(line, "data"))
                .unwrap();
            let event: Value = serde_json::from_str(data).unwrap();
            assert_eq!(event["type"], expected);
        }
    }

    #[tokio::test]
    async fn copilot_stream_errors_are_not_converted_to_completion() {
        let (state, ctx) = context(true).await;
        let added = "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"start\"}}\n\n";
        let stream = futures::stream::iter([
            Ok(Bytes::from_static(added.as_bytes())),
            Err(std::io::Error::other("upstream disconnected")),
        ]);
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("content-type", "text/event-stream".parse().unwrap());
        let response = handle_codex_late_arguments_repair(
            ProxyResponse::streamed(StatusCode::OK, headers, stream),
            &ctx,
            &state,
            true,
            None,
        )
        .await
        .unwrap();
        let mut body = response.into_body();

        assert!(body.frame().await.unwrap().is_ok());
        let error = body.frame().await.unwrap().unwrap_err();
        assert!(error.to_string().contains("upstream disconnected"));
        assert!(body.frame().await.is_none());
    }

    #[tokio::test]
    async fn identical_text_in_distinct_message_items_is_not_deduplicated() {
        let (state, ctx) = context(true).await;
        let input: String = [
            json!({ "type": "response.output_item.added", "output_index": 0,
                "item": { "type": "message", "id": "commentary_start", "phase": "commentary" } }),
            json!({ "type": "response.output_text.delta", "output_index": 0,
                "item_id": "commentary_delta", "delta": "Hello" }),
            json!({ "type": "response.output_item.done", "output_index": 0,
                "item": { "type": "message", "id": "commentary_done", "phase": "commentary",
                    "content": [{ "type": "output_text", "text": "Hello" }] } }),
            json!({ "type": "response.output_item.added", "output_index": 1,
                "item": { "type": "message", "id": "final_start", "phase": "final_answer" } }),
            json!({ "type": "response.output_text.delta", "output_index": 1,
                "item_id": "final_delta", "delta": "Hello" }),
            json!({ "type": "response.output_item.done", "output_index": 1,
                "item": { "type": "message", "id": "final_done", "phase": "final_answer",
                    "content": [{ "type": "output_text", "text": "Hello" }] } }),
        ]
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
        let response =
            handle_codex_late_arguments_repair(upstream(&input), &ctx, &state, true, None)
                .await
                .unwrap();
        let (_, events) = body_and_events(response).await;

        assert_eq!(events.len(), 6);
        assert_eq!(events[2]["item"]["id"], "commentary_start");
        assert_eq!(events[2]["item"]["phase"], "commentary");
        assert_eq!(events[2]["item"]["content"][0]["text"], "Hello");
        assert_eq!(events[5]["item"]["id"], "final_start");
        assert_eq!(events[5]["item"]["phase"], "final_answer");
        assert_eq!(events[5]["item"]["content"][0]["text"], "Hello");
    }

    #[tokio::test]
    async fn changed_tool_ids_are_stabilized_before_late_arguments_are_repaired() {
        let (state, ctx) = context(true).await;
        let input: String = [
            json!({ "type": "response.output_item.added", "output_index": 0,
                "item": { "type": "function_call", "id": "tool_start", "call_id": "call_1",
                    "name": "read_file", "arguments": "" } }),
            json!({ "type": "response.function_call_arguments.done", "output_index": 0,
                "item_id": "arguments_done", "arguments": "" }),
            json!({ "type": "response.output_item.done", "output_index": 0,
                "item": { "type": "function_call", "id": "tool_done", "call_id": "call_1",
                    "name": "read_file", "arguments": "" } }),
            json!({ "type": "response.function_call_arguments.delta", "output_index": 0,
                "item_id": "arguments_delta", "delta": "{\"path\":\"README.md\"}" }),
            json!({ "type": "response.completed", "response": { "id": "resp_1", "output": [] } }),
        ]
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
        let response =
            handle_codex_late_arguments_repair(upstream(&input), &ctx, &state, true, None)
                .await
                .unwrap();
        let (_, events) = body_and_events(response).await;

        assert_eq!(events.len(), 5);
        assert_eq!(events[1]["type"], "response.function_call_arguments.delta");
        assert_eq!(events[1]["item_id"], "tool_start");
        assert_eq!(events[2]["type"], "response.function_call_arguments.done");
        assert_eq!(events[2]["item_id"], "tool_start");
        assert_eq!(events[2]["arguments"], "{\"path\":\"README.md\"}");
        assert_eq!(events[3]["item"]["id"], "tool_start");
        assert_eq!(events[3]["item"]["call_id"], "call_1");
        assert_eq!(events[3]["item"]["arguments"], "{\"path\":\"README.md\"}");
    }

    #[tokio::test]
    async fn rewritten_events_preserve_sse_metadata_and_sequence_numbers() {
        let (state, ctx) = context(true).await;
        let input = concat!(
            "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"start\"}}\n\n",
            "id: upstream-event-2\nretry: 1000\n: heartbeat\nevent: response.output_item.done\n",
            "data: {\"type\":\"response.output_item.done\",\"sequence_number\":7,\n",
            "data: \"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"done\"}}\n\n"
        );
        let response =
            handle_codex_late_arguments_repair(upstream(input), &ctx, &state, true, None)
                .await
                .unwrap();
        let (body, events) = body_and_events(response).await;
        let text = std::str::from_utf8(&body).unwrap();

        assert!(text.contains("id: upstream-event-2\nretry: 1000\n: heartbeat\n"));
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["item"]["id"], "start");
        assert_eq!(events[1]["sequence_number"], 7);
    }
}

#[cfg(test)]
mod copilot_grok_responses_tests {
    use super::*;
    use crate::{
        database::Database,
        mode::stack::StackTarget,
        provider::{Provider, ProviderMeta},
        proxy::hyper_client::ProxyResponse,
    };
    use std::sync::Arc;

    async fn context(copilot: bool) -> (ProxyState, RequestContext) {
        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        let mut provider = Provider::with_id(
            "native".to_string(),
            "Native Responses".to_string(),
            json!({}),
            None,
        );
        if copilot {
            provider.meta = Some(ProviderMeta {
                provider_type: Some("github_copilot".to_string()),
                ..Default::default()
            });
        }
        let ctx = RequestContext::new_with_stack(
            &state,
            &json!({ "model": "gpt-test", "stream": true }),
            &axum::http::HeaderMap::new(),
            AppType::Codex,
            "Codex",
            "codex",
            Some(StackTarget {
                provider,
                upstream_model: "gpt-test".to_string(),
                original_model: "gpt-test".to_string(),
            }),
        )
        .await
        .unwrap();
        (state, ctx)
    }

    fn upstream(body: &str) -> ProxyResponse {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("content-type", "text/event-stream".parse().unwrap());
        headers.insert("content-length", body.len().to_string().parse().unwrap());
        ProxyResponse::buffered(
            StatusCode::OK,
            headers,
            Bytes::copy_from_slice(body.as_bytes()),
        )
    }

    async fn body_and_events(response: axum::response::Response) -> (Bytes, Vec<Value>) {
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get("content-length").is_none());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let mut events = Vec::new();
        for block in SseBlocks::new(std::str::from_utf8(&body).unwrap()) {
            let data = block
                .lines()
                .filter_map(|line| strip_sse_field(line, "data"))
                .collect::<Vec<_>>()
                .join("\n");
            if !data.is_empty() && data.trim() != "[DONE]" {
                events.push(serde_json::from_str(&data).unwrap());
            }
        }
        (body, events)
    }

    #[tokio::test]
    async fn copilot_grok_rewrite_restores_late_tool_arguments() {
        let (state, mut ctx) = context(true).await;
        // The client-facing route can have a different name from the resolved model.
        ctx.outbound_model = Some("grok-4.7".to_string());
        assert!(
            super::super::providers::provider_needs_responses_namespace_flatten(
                &ctx.provider,
                ctx.outbound_model.as_deref(),
            )
        );
        let restore_map = grok_namespace_restore_map();
        let call = |id: &str, arguments: &str| {
            json!({
                "type": "function_call", "id": id, "call_id": "call_1",
                "name": "diagnostic__ping", "arguments": arguments
            })
        };
        let input: String = [
            json!({"type": "response.output_item.added", "output_index": 0,
                "item": call("start", "")}),
            json!({"type": "response.function_call_arguments.done", "output_index": 0,
                "item_id": "start", "arguments": ""}),
            json!({"type": "response.output_item.done", "output_index": 0,
                "item": call("start", "")}),
            json!({"type": "response.function_call_arguments.delta", "output_index": 0,
                "item_id": "start", "delta": "{\"count\":2.0,\"ratio\":0.5}"}),
            json!({"type": "response.completed", "response": {
                "id": "resp_1", "status": "completed", "model": "grok-4.7",
                "output": [call("start", "{\"count\":2.0,\"ratio\":0.5}")],
                "usage": {"input_tokens": 3, "output_tokens": 1}
            }}),
        ]
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
        let response = handle_codex_xai_native_responses_rewrite(
            upstream(&input),
            &ctx,
            &state,
            true,
            None,
            restore_map,
            NativeResponsesRewriteOptions {
                restore_namespaces: true,
                xai_sanitize: true,
                grokbuild_compat: false,
            },
        )
        .await
        .unwrap();
        let (_, events) = body_and_events(response).await;

        assert_eq!(events.len(), 5);
        assert_eq!(events[0]["item"]["name"], "ping");
        assert_eq!(events[0]["item"]["namespace"], "diagnostic");
        assert_eq!(events[1]["type"], "response.function_call_arguments.delta");
        assert_eq!(events[1]["item_id"], "start");
        assert_eq!(events[1]["delta"], "{\"count\":2.0,\"ratio\":0.5}");
        assert_eq!(events[2]["arguments"], "{\"count\":2,\"ratio\":0.5}");
        assert_eq!(events[2]["item_id"], "start");
        for item in [&events[3]["item"], &events[4]["response"]["output"][0]] {
            assert_eq!(item["id"], "start");
            assert_eq!(item["call_id"], "call_1");
            assert_eq!(item["name"], "ping");
            assert_eq!(item["namespace"], "diagnostic");
            assert_eq!(item["arguments"], "{\"count\":2,\"ratio\":0.5}");
        }
        assert_eq!(events[4]["response"]["usage"]["input_tokens"], 3);
    }

    #[tokio::test]
    async fn copilot_grok_rewrite_stabilizes_item_ids_before_restoring_names() {
        let (state, mut ctx) = context(true).await;
        ctx.outbound_model = Some("grok-4.7".to_string());
        let call = |id: &str, arguments: &str| {
            json!({
                "type": "function_call", "id": id, "call_id": "call_1",
                "name": "diagnostic__ping", "arguments": arguments
            })
        };
        // Copilot reissues the item ID on every lifecycle event.
        let input: String = [
            json!({"type": "response.output_item.added", "output_index": 0,
                "item": call("fc_a", "")}),
            json!({"type": "response.function_call_arguments.delta", "output_index": 0,
                "item_id": "fc_b", "delta": "{\"count\":2.0}"}),
            json!({"type": "response.function_call_arguments.done", "output_index": 0,
                "item_id": "fc_c", "arguments": "{\"count\":2.0}"}),
            json!({"type": "response.output_item.done", "output_index": 0,
                "item": call("fc_d", "{\"count\":2.0}")}),
            json!({"type": "response.completed", "response": {
                "id": "resp_1", "status": "completed", "model": "grok-4.7",
                "output": [call("fc_e", "{\"count\":2.0}")],
                "usage": {"input_tokens": 3, "output_tokens": 1}
            }}),
        ]
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
        let response = handle_codex_xai_native_responses_rewrite(
            upstream(&input),
            &ctx,
            &state,
            true,
            None,
            grok_namespace_restore_map(),
            NativeResponsesRewriteOptions {
                restore_namespaces: true,
                xai_sanitize: true,
                grokbuild_compat: false,
            },
        )
        .await
        .unwrap();
        let (_, events) = body_and_events(response).await;

        assert_eq!(events.len(), 5);
        assert_eq!(events[1]["item_id"], "fc_a");
        assert_eq!(events[2]["item_id"], "fc_a");
        assert_eq!(events[2]["arguments"], "{\"count\":2}");
        for item in [
            &events[0]["item"],
            &events[3]["item"],
            &events[4]["response"]["output"][0],
        ] {
            assert_eq!(item["id"], "fc_a");
            assert_eq!(item["name"], "ping");
            assert_eq!(item["namespace"], "diagnostic");
        }
    }

    fn grok_namespace_restore_map(
    ) -> std::collections::HashMap<String, transform_codex_responses_namespace::NamespacedName>
    {
        transform_codex_responses_namespace::namespace_restore_map(&json!({
            "tools": [{"type": "namespace", "name": "diagnostic", "tools": [
                {"type": "function", "name": "ping",
                 "parameters": {"type": "object", "properties": {"count": {"type": "integer"}}}}
            ]}]
        }))
    }

    #[tokio::test]
    async fn copilot_grok_nonstream_restores_names_and_preserves_usage() {
        let (state, mut ctx) = context(true).await;
        ctx.outbound_model = Some("grok-4.7".to_string());
        let input = json!({
            "model": "grok-4.7", "status": "completed",
            "output": [{"type": "function_call", "id": "upstream",
                "call_id": "call_1", "name": "diagnostic__ping", "arguments": "{\"count\":2.0}"}],
            "usage": {"input_tokens": 3, "output_tokens": 1}
        });
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("content-type", "application/json".parse().unwrap());
        headers.insert("content-length", input.to_string().len().into());
        headers.insert("x-request-id", "upstream-request".parse().unwrap());
        let response = handle_codex_xai_native_responses_rewrite(
            ProxyResponse::buffered(StatusCode::OK, headers, Bytes::from(input.to_string())),
            &ctx,
            &state,
            false,
            None,
            grok_namespace_restore_map(),
            NativeResponsesRewriteOptions {
                restore_namespaces: true,
                xai_sanitize: true,
                grokbuild_compat: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["x-request-id"], "upstream-request");
        assert!(response.headers().get("content-length").is_none());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let output: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(output["output"][0]["name"], "ping");
        assert_eq!(output["output"][0]["namespace"], "diagnostic");
        assert_eq!(output["output"][0]["arguments"], "{\"count\":2}");
        assert_eq!(output["output"][0]["call_id"], "call_1");
        assert_eq!(output["usage"], input["usage"]);
    }

    #[tokio::test]
    async fn copilot_grok_rewrite_passes_error_bodies_through() {
        let (state, ctx) = context(true).await;
        let input = Bytes::from_static(br#"{"error":{"message":"upstream rejected request"}}"#);
        let response = handle_codex_xai_native_responses_rewrite(
            ProxyResponse::buffered(
                StatusCode::UNPROCESSABLE_ENTITY,
                axum::http::HeaderMap::new(),
                input.clone(),
            ),
            &ctx,
            &state,
            false,
            None,
            grok_namespace_restore_map(),
            NativeResponsesRewriteOptions {
                restore_namespaces: true,
                xai_sanitize: true,
                grokbuild_compat: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            response.into_body().collect().await.unwrap().to_bytes(),
            input
        );
    }

    #[test]
    fn grokbuild_dispatch_uses_responses_compat_without_xai_provider_gate() {
        assert!(should_use_native_responses_compat(false, true));
        assert!(should_use_native_responses_compat(true, false));
        assert!(!should_use_native_responses_compat(false, false));
    }

    /// `content_type: None` answers with no Content-Type header at all.
    async fn spawn_mock_responses_upstream(
        content_type: Option<&'static str>,
        body: String,
    ) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
        use axum::{routing::post, Router};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new().route(
            "/v1/responses",
            post(move || {
                let body = body.clone();
                async move {
                    let mut response = axum::response::Response::new(axum::body::Body::from(body));
                    if let Some(content_type) = content_type {
                        response.headers_mut().insert(
                            axum::http::header::CONTENT_TYPE,
                            axum::http::HeaderValue::from_static(content_type),
                        );
                    }
                    response
                }
            }),
        );
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (addr, handle)
    }

    async fn state_with_third_party_grokbuild_provider(
        addr: std::net::SocketAddr,
    ) -> (ProxyState, Provider) {
        let state = ProxyState::for_test(Arc::new(Database::memory().unwrap()));
        let provider = Provider::with_id(
            "third-party-grokbuild".to_string(),
            "Third-Party GrokBuild".to_string(),
            json!({
                "auth": { "OPENAI_API_KEY": "sk-test" },
                "config": format!(
                    "model_provider = \"third_party\"\n[model_providers.third_party]\nbase_url = \"http://{addr}/v1\"\nwire_api = \"responses\"\n"
                ),
            }),
            None,
        );
        state
            .db
            .save_provider(&AppType::GrokBuild, &provider)
            .expect("save grokbuild provider");
        state
            .db
            .set_current_provider(&AppType::GrokBuild, &provider.id)
            .expect("set current grokbuild provider");
        (state, provider)
    }

    /// 上游 #6820：第三方 Grok Build 卡的原生 Responses 流也补 `annotations`，
    /// 且仍做迟到参数修复（不做 xAI 的整数改写）。
    #[tokio::test]
    #[serial_test::serial]
    async fn grokbuild_third_party_streaming_fills_annotations_and_preserves_late_arguments_repair()
    {
        let _home = crate::mode::controller::tests::Fixture::new();
        let call = |arguments: &str| {
            json!({
                "type": "function_call", "id": "fc_1", "call_id": "call_1",
                "name": "read_file", "arguments": arguments
            })
        };
        let upstream_sse: String = [
            json!({"type": "response.content_part.added", "output_index": 0, "content_index": 0,
                "item_id": "msg_1", "part": {"type": "output_text", "text": ""}}),
            json!({"type": "response.output_text.delta", "output_index": 0, "content_index": 0,
                "item_id": "msg_1", "delta": "hi"}),
            json!({"type": "response.content_part.done", "output_index": 0, "content_index": 0,
                "item_id": "msg_1", "part": {"type": "output_text", "text": "hi"}}),
            json!({"type": "response.output_item.added", "output_index": 1, "item": call("")}),
            json!({"type": "response.function_call_arguments.done", "output_index": 1,
                "item_id": "fc_1", "arguments": ""}),
            json!({"type": "response.output_item.done", "output_index": 1, "item": call("")}),
            json!({"type": "response.function_call_arguments.delta", "output_index": 1,
                "item_id": "fc_1", "delta": "{\"count\":2.0}"}),
            json!({"type": "response.completed", "response": {
                "id": "resp_1", "status": "completed", "model": "gpt-5",
                "output": [
                    {"type": "message", "id": "msg_1", "role": "assistant", "status": "completed",
                        "content": [{"type": "output_text", "text": "hi"}]},
                    call("{\"count\":2.0}")
                ],
                "usage": {"input_tokens": 3, "output_tokens": 2}
            }}),
        ]
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();

        let (addr, server) =
            spawn_mock_responses_upstream(Some("text/event-stream"), upstream_sse).await;
        let (state, provider) = state_with_third_party_grokbuild_provider(addr).await;
        assert!(
            !super::super::providers::provider_needs_responses_namespace_flatten(
                &provider,
                Some("gpt-5"),
            )
        );
        assert!(super::super::providers::provider_needs_responses_late_arguments_repair(&provider));

        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/grokbuild/v1/responses")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({"model": "gpt-5", "input": "hello", "stream": true}).to_string(),
            ))
            .unwrap();
        let response = handle_grokbuild_responses(State(state), req).await.unwrap();
        let (_, events) = body_and_events(response).await;
        server.abort();

        assert_eq!(events.len(), 8);
        // Sequence numbers are filled after the reorder, so they follow emitted order.
        for (index, event) in events.iter().enumerate() {
            assert_eq!(event["sequence_number"], index, "{event}");
        }
        assert_eq!(events[0]["part"]["annotations"], json!([]));
        assert_eq!(events[2]["part"]["annotations"], json!([]));
        // Late arguments repair reorders the late delta before done and populates arguments,
        // while keeping whole floats untouched because the xAI sanitize gate is off.
        assert_eq!(events[4]["type"], "response.function_call_arguments.delta");
        assert_eq!(events[4]["delta"], "{\"count\":2.0}");
        assert_eq!(events[5]["type"], "response.function_call_arguments.done");
        assert_eq!(events[5]["arguments"], "{\"count\":2.0}");
        assert_eq!(events[6]["type"], "response.output_item.done");
        assert_eq!(events[6]["item"]["arguments"], "{\"count\":2.0}");
        assert_eq!(
            events[7]["response"]["output"][0]["content"][0]["annotations"],
            json!([])
        );
        assert_eq!(
            events[7]["response"]["output"][1]["arguments"],
            "{\"count\":2.0}"
        );
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn grokbuild_third_party_nonstream_fills_annotations_without_xai_float_rewrite() {
        let _home = crate::mode::controller::tests::Fixture::new();
        let upstream_json = json!({
            "id": "resp_2",
            "status": "completed",
            "model": "gpt-5",
            "output": [
                {
                    "type": "message",
                    "id": "msg_1",
                    "role": "assistant",
                    "status": "completed",
                    "content": [{"type": "output_text", "text": "hello"}]
                },
                {
                    "type": "function_call",
                    "id": "fc_1",
                    "call_id": "call_1",
                    "name": "read_file",
                    "arguments": "{\"count\":2.0}"
                }
            ],
            "usage": {"input_tokens": 4, "output_tokens": 2}
        });

        let (addr, server) =
            spawn_mock_responses_upstream(Some("application/json"), upstream_json.to_string())
                .await;
        let (state, provider) = state_with_third_party_grokbuild_provider(addr).await;
        assert!(
            !super::super::providers::provider_needs_responses_namespace_flatten(
                &provider,
                Some("gpt-5"),
            )
        );

        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/grokbuild/v1/responses")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({"model": "gpt-5", "input": "hello", "stream": false}).to_string(),
            ))
            .unwrap();
        let response = handle_grokbuild_responses(State(state), req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        server.abort();

        let output: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(output["output"][0]["content"][0]["annotations"], json!([]));
        assert_eq!(output["output"][1]["arguments"], "{\"count\":2.0}");
    }

    async fn grokbuild_request(stream: bool) -> axum::http::Request<axum::body::Body> {
        axum::http::Request::builder()
            .method("POST")
            .uri("/grokbuild/v1/responses")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({"model": "gpt-5", "input": "hello", "stream": stream}).to_string(),
            ))
            .unwrap()
    }

    fn sse_body(events: impl IntoIterator<Item = Value>) -> String {
        events
            .into_iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect()
    }

    /// #8387: an upstream node that drops `arguments` and `sequence_number`.
    /// Late-arguments repair still recovers what the deltas carry; only what
    /// nothing can recover falls back to an empty string.
    #[tokio::test]
    async fn grokbuild_third_party_streaming_fills_missing_arguments_and_sequence_numbers() {
        let call = |id: &str, name: &str| json!({"type": "function_call", "id": id, "call_id": format!("call_{id}"), "name": name});
        let upstream_sse = sse_body([
            json!({"type": "response.created", "response": {"id": "resp_1", "status": "in_progress"}}),
            json!({"type": "response.output_item.added", "output_index": 0, "item": call("fc_1", "shell")}),
            json!({"type": "response.function_call_arguments.delta", "output_index": 0,
                "item_id": "fc_1", "delta": "{\"cmd\":\"ls\"}"}),
            json!({"type": "response.function_call_arguments.done", "output_index": 0, "item_id": "fc_1"}),
            json!({"type": "response.output_item.done", "output_index": 0, "item": call("fc_1", "shell")}),
            json!({"type": "response.output_item.added", "output_index": 1, "sequence_number": 40,
                "item": call("fc_2", "noop")}),
            json!({"type": "response.output_item.done", "output_index": 1, "item": call("fc_2", "noop")}),
            json!({"type": "response.completed", "response": {
                "id": "resp_1", "status": "completed", "model": "gpt-5",
                "output": [call("fc_1", "shell"), call("fc_2", "noop")],
                "usage": {"input_tokens": 3, "output_tokens": 2}
            }}),
        ]);

        let (addr, server) =
            spawn_mock_responses_upstream(Some("text/event-stream"), upstream_sse).await;
        let (state, _) = state_with_third_party_grokbuild_provider(addr).await;
        let response = handle_grokbuild_responses(State(state), grokbuild_request(true).await)
            .await
            .unwrap();
        let (_, events) = body_and_events(response).await;
        server.abort();

        let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert_eq!(
            types,
            [
                "response.created",
                "response.output_item.added",
                "response.function_call_arguments.delta",
                "response.function_call_arguments.done",
                "response.output_item.done",
                "response.output_item.added",
                "response.output_item.done",
                "response.completed",
            ]
        );
        // fc_1: repaired from its delta before the empty-string fallback runs.
        assert_eq!(events[1]["item"]["arguments"], "");
        assert_eq!(events[3]["arguments"], "{\"cmd\":\"ls\"}");
        assert_eq!(events[4]["item"]["arguments"], "{\"cmd\":\"ls\"}");
        // fc_2: nothing to recover from, so the required field becomes "".
        assert_eq!(events[5]["item"]["arguments"], "");
        assert_eq!(events[6]["item"]["arguments"], "");
        // `response.completed` carries no arguments for either call; fill both.
        assert_eq!(events[7]["response"]["output"][0]["arguments"], "");
        assert_eq!(events[7]["response"]["output"][1]["arguments"], "");
        // The upstream's own number is kept and later fills continue after it.
        let sequence: Vec<Value> = events
            .iter()
            .map(|e| e["sequence_number"].clone())
            .collect();
        assert_eq!(
            sequence,
            [0, 1, 2, 3, 4, 40, 41, 42].map(|n| json!(n)).to_vec()
        );
    }

    /// #6820 follow-up: a streaming upstream without Content-Type is still
    /// SSE. It used to be buffered as JSON, fail to parse and reach Grok CLI
    /// with no compatibility fields filled.
    #[tokio::test]
    async fn grokbuild_third_party_streaming_without_content_type_is_still_rewritten() {
        let upstream_sse = sse_body([
            json!({"type": "response.content_part.added", "output_index": 0, "content_index": 0,
                "item_id": "msg_1", "part": {"type": "output_text", "text": ""}}),
            json!({"type": "response.output_text.delta", "output_index": 0, "content_index": 0,
                "item_id": "msg_1", "delta": "hi"}),
            json!({"type": "response.completed", "response": {
                "id": "resp_1", "status": "completed", "model": "gpt-5",
                "output": [{"type": "message", "id": "msg_1", "role": "assistant",
                    "status": "completed", "content": [{"type": "output_text", "text": "hi"}]}],
                "usage": {"input_tokens": 3, "output_tokens": 2}
            }}),
        ]);

        let (addr, server) = spawn_mock_responses_upstream(None, upstream_sse).await;
        let (state, _) = state_with_third_party_grokbuild_provider(addr).await;
        let response = handle_grokbuild_responses(State(state), grokbuild_request(true).await)
            .await
            .unwrap();
        let (_, events) = body_and_events(response).await;
        server.abort();

        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["part"]["annotations"], json!([]));
        assert_eq!(
            events[2]["response"]["output"][0]["content"][0]["annotations"],
            json!([])
        );
        for (index, event) in events.iter().enumerate() {
            assert_eq!(event["sequence_number"], index, "{event}");
        }
    }

    #[tokio::test]
    async fn grokbuild_third_party_nonstream_fills_missing_function_call_arguments() {
        let upstream_json = json!({
            "id": "resp_3",
            "status": "completed",
            "model": "gpt-5",
            "output": [
                {"type": "function_call", "id": "fc_1", "call_id": "call_1", "name": "noop"},
                {"type": "function_call", "id": "fc_2", "call_id": "call_2", "name": "shell",
                    "arguments": "{\"cmd\":\"ls\"}"}
            ],
            "usage": {"input_tokens": 4, "output_tokens": 2}
        });

        let (addr, server) =
            spawn_mock_responses_upstream(Some("application/json"), upstream_json.to_string())
                .await;
        let (state, _) = state_with_third_party_grokbuild_provider(addr).await;
        let response = handle_grokbuild_responses(State(state), grokbuild_request(false).await)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        server.abort();

        let output: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(output["output"][0]["arguments"], "");
        assert_eq!(output["output"][1]["arguments"], "{\"cmd\":\"ls\"}");
        // Non-stream bodies are not SSE events and get no sequence number.
        assert!(output.get("sequence_number").is_none());
    }
}

#[cfg(test)]
mod request_body_limit_tests {
    use super::*;

    #[tokio::test]
    async fn read_request_body_limited_rejects_oversized_body_with_413() {
        let ok = read_request_body_limited(axum::body::Body::from(vec![b'a'; 1024]), 1024)
            .await
            .expect("body within limit succeeds");
        assert_eq!(ok.len(), 1024);

        let err = read_request_body_limited(axum::body::Body::from(vec![b'a'; 1025]), 1024)
            .await
            .expect_err("body exceeding limit must be rejected");
        assert!(matches!(err, ProxyError::RequestBodyTooLarge(1024)));
        assert_eq!(err.into_response().status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// 客户端发来的请求体不是合法 JSON 属于请求错误（400），不是代理内部错误（500）：
    /// 5xx 会让 Claude Code / Codex 反复重试，还会被当成代理故障记录。
    #[tokio::test]
    #[serial_test::serial]
    async fn malformed_json_request_body_is_rejected_with_400() {
        fn malformed(path: &str) -> axum::extract::Request {
            axum::http::Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/json")
                .body(axum::body::Body::from("{\"model\":"))
                .unwrap()
        }
        let _home = crate::mode::controller::tests::Fixture::new();
        let state = ProxyState::for_test(std::sync::Arc::new(
            crate::database::Database::memory().unwrap(),
        ));
        let results = [
            (
                "messages",
                handle_messages(State(state.clone()), malformed("/v1/messages")).await,
            ),
            (
                "responses",
                handle_responses(State(state.clone()), malformed("/v1/responses")).await,
            ),
            (
                "chat",
                handle_chat_completions(State(state.clone()), malformed("/v1/chat/completions"))
                    .await,
            ),
            (
                "gemini",
                handle_gemini(
                    State(state.clone()),
                    "/v1beta/models/gemini-x:generateContent".parse().unwrap(),
                    malformed("/v1beta/models/gemini-x:generateContent"),
                )
                .await,
            ),
            (
                "agy",
                handle_agy(
                    State(state),
                    "/agy/v1beta/models/gemini-x:generateContent"
                        .parse()
                        .unwrap(),
                    malformed("/agy/v1beta/models/gemini-x:generateContent"),
                )
                .await,
            ),
        ];
        for (name, result) in results {
            let err = result.expect_err(name);
            assert!(
                matches!(err, ProxyError::InvalidRequest(_)),
                "{name}: expected InvalidRequest, got {err:?}"
            );
            assert_eq!(
                err.into_response().status(),
                StatusCode::BAD_REQUEST,
                "{name}"
            );
        }
    }
}
