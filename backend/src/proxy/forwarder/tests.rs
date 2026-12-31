use super::send::upstream_header_timeout;
use super::*;
use axum::http::header::{HeaderValue, ACCEPT};
use axum::http::HeaderMap;
use serde_json::json;

fn encrypted_sub_agent_request() -> Value {
    json!({
        "model": "listed",
        "stream": true,
        "input": [{
            "type": "agent_message",
            "author": "/root",
            "recipient": "/root/worker",
            "content": [
                { "type": "input_text", "text": "Message Type: NEW_TASK\nTask name: /root/worker\nSender: /root\nPayload:\n" },
                { "type": "encrypted_content", "encrypted_content": "gAAAAB-task-from-main" }
            ]
        }]
    })
}

fn sse_block(event: &Value) -> String {
    format!("event: {}\ndata: {event}", event["type"].as_str().unwrap())
}

#[test]
fn opaque_state_stream_start_waits_for_first_meaningful_event() {
    let request = encrypted_sub_agent_request();
    assert!(super::super::opaque_state_rectifier::carries_encrypted_agent_task(&request));
    assert!(super::super::opaque_state_rectifier::carries_opaque_state(
        &request
    ));

    let created = json!({ "type": "response.created", "response": { "id": "r1" } });
    assert!(matches!(
        opaque_state_stream_start(&sse_block(&created), &request),
        StreamStart::Pending
    ));

    let output = json!({ "type": "response.output_item.added", "output_index": 0,
            "item": { "type": "message", "id": "msg_1", "role": "assistant", "content": [] } });
    assert!(matches!(
        opaque_state_stream_start(&sse_block(&output), &request),
        StreamStart::Commit
    ));

    // 输出之前上游自证解不开任务密文：回到重试循环
    let rejected = json!({ "type": "response.failed", "response": { "id": "r1", "status": "failed",
            "error": { "code": "server_error",
                       "message": "Encrypted function output content could not be decrypted or decoded." } } });
    assert!(matches!(
        opaque_state_stream_start(&sse_block(&rejected), &request),
        StreamStart::Rejected(_)
    ));

    // 与密文无关的失败照常交给客户端
    let other = json!({ "type": "response.failed", "response": { "id": "r1", "status": "failed",
            "error": { "code": "server_error", "message": "overloaded" } } });
    assert!(matches!(
        opaque_state_stream_start(&sse_block(&other), &request),
        StreamStart::Commit
    ));
}

/// 普通会话换了一家续接（#9476）：历史里有别家签发的推理和函数输出密文，上游先回 200、
/// 再在输出前说解不开（中转转述时加了自己的前缀，照样认）。这种请求要压流，判成上游错误
/// 回到重试循环整流；新会话不带这些状态，不压流。
/// （上游用模拟上游验证整条重试；Web 的 forwarder 测试没有模拟上游，改为验压流判定与流内判错。）
#[test]
fn resumed_thread_rejected_in_stream_is_held_and_rejected() {
    let request = json!({
        "model": "listed",
        "stream": true,
        "input": [
            { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "hi" }] },
            { "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "gAAAA-provider-a" },
            { "type": "function_call", "call_id": "call_1", "name": "shell", "arguments": "{}" },
            { "type": "function_call_output", "call_id": "call_1", "output": [
                { "type": "input_text", "text": "ok" },
                { "type": "encrypted_content", "encrypted_content": "enc-provider-a" }
            ] },
            { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "again" }] }
        ]
    });
    assert!(!super::super::opaque_state_rectifier::carries_encrypted_agent_task(&request));
    assert!(super::super::opaque_state_rectifier::carries_opaque_state(
        &request
    ));

    let relayed = json!({ "type": "response.failed", "response": { "id": "r1", "status": "failed",
            "error": { "code": "server_error",
                       "message": "OpenAI Responses bad request: Encrypted function output content could not be decrypted or decoded." } } });
    assert!(matches!(
        opaque_state_stream_start(&sse_block(&relayed), &request),
        StreamStart::Rejected(_)
    ));

    let fresh = json!({
        "model": "listed",
        "stream": true,
        "input": [{ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "hi" }] }]
    });
    assert!(!super::super::opaque_state_rectifier::carries_opaque_state(
        &fresh
    ));
}

#[test]
fn opencode_upstream_host_matching() {
    // With or without a port, and subdomains, count as OpenCode; other
    // upstreams must not (they would otherwise gain a stray header).
    for host in ["opencode.ai", "opencode.ai:443", "zen.opencode.ai"] {
        assert!(
            is_opencode_upstream(Some(host)),
            "{host} should be recognised as OpenCode"
        );
    }
    for host in [
        "api.anthropic.com",
        "notopencode.ai",
        "example.com",
        "127.0.0.1:15721",
    ] {
        assert!(
            !is_opencode_upstream(Some(host)),
            "{host} must not be recognised as OpenCode"
        );
    }
    assert!(!is_opencode_upstream(None));
}

#[test]
fn command_code_upstream_host_matching() {
    for host in [
        "commandcode.ai",
        "api.commandcode.ai",
        "API.commandcode.ai:443",
    ] {
        assert!(is_command_code_upstream(Some(host)), "{host}");
    }
    for host in [
        "notcommandcode.ai",
        "commandcode.ai.example.com",
        "opencode.ai",
    ] {
        assert!(!is_command_code_upstream(Some(host)), "{host}");
    }
    assert!(!is_command_code_upstream(None));
}

#[test]
fn command_code_session_only_fills_a_missing_id() {
    let session = || Some("ccsw-1".to_string());

    // Claude Desktop's availability probe sends no session id at all.
    let mut bare = HeaderMap::new();
    fill_command_code_session(&mut bare, session());
    assert_eq!(bare["commandcode-session-id"], "ccsw-1");

    // A recognised header goes out unchanged, with nothing added beside it.
    for name in COMMAND_CODE_SESSION_HEADERS {
        let mut headers = HeaderMap::new();
        headers.insert(*name, HeaderValue::from_static("client"));
        let before = headers.clone();
        fill_command_code_session(&mut headers, session());
        assert_eq!(headers, before, "{name}");
    }

    // Command Code treats an empty value as missing and does not know this name.
    let mut unusable = HeaderMap::new();
    unusable.insert("session-id", HeaderValue::from_static(" "));
    unusable.insert("x-conversation-id", HeaderValue::from_static("client"));
    fill_command_code_session(&mut unusable, session());
    assert_eq!(unusable["commandcode-session-id"], "ccsw-1");

    // Other upstreams resolve no session, so nothing is added.
    let mut other = HeaderMap::new();
    fill_command_code_session(&mut other, None);
    assert!(other.is_empty());
}

#[test]
fn conversation_fingerprint_is_stable_per_conversation() {
    let turn1 = json!({
        "system": "You are an assistant.",
        "messages": [{"role": "user", "content": "first question"}]
    });
    // Later turns of the same conversation append messages; system and the
    // first user message stay put.
    let turn2 = json!({
        "system": "You are an assistant.",
        "messages": [
            {"role": "user", "content": "first question"},
            {"role": "assistant", "content": "answer"},
            {"role": "user", "content": "follow-up"}
        ]
    });
    let other = json!({
        "system": "You are an assistant.",
        "messages": [{"role": "user", "content": "another conversation"}]
    });

    let a = conversation_fingerprint(&turn1).expect("fingerprint");
    let b = conversation_fingerprint(&turn2).expect("fingerprint");
    let c = conversation_fingerprint(&other).expect("fingerprint");
    assert_eq!(a, b, "one conversation must keep a single session id");
    assert_ne!(a, c, "different conversations must not share a session id");
    assert!(
        a.starts_with("ccsw-"),
        "prefix keeps the origin recognisable: {a}"
    );
}

#[test]
fn conversation_fingerprint_requires_conversation_content() {
    assert!(conversation_fingerprint(&json!({"model": "x"})).is_none());
}

#[test]
fn conversation_fingerprint_ignores_cache_control() {
    // Clients move `cache_control` between messages as a conversation grows
    // (Claude Code puts it on the first user message, then on the last one);
    // the session id must not change with it.
    let first = json!({
        "system": "You are an assistant.",
        "messages": [{
            "role": "user",
            "content": [
                {"type": "text", "text": "hello", "cache_control": {"type": "ephemeral"}}
            ]
        }]
    });
    let later = json!({
        "system": "You are an assistant.",
        "messages": [
            {"role": "user", "content": [{"type": "text", "text": "hello"}]},
            {"role": "assistant", "content": "hi"},
            {"role": "user", "content": [
                {"type": "text", "text": "again", "cache_control": {"type": "ephemeral"}}
            ]}
        ]
    });
    assert_eq!(
        conversation_fingerprint(&first),
        conversation_fingerprint(&later),
        "cache_control placement must not change the session id"
    );
}

#[test]
fn gateway_session_precedence() {
    // native client header > client-provided id > fingerprint > generated id
    assert_eq!(
        pick_gateway_session(Some("native"), Some("client"), Some("fp"), "gen").as_deref(),
        Some("native")
    );
    assert_eq!(
        pick_gateway_session(None, Some("client"), Some("fp"), "gen").as_deref(),
        Some("client")
    );
    assert_eq!(
        pick_gateway_session(None, None, Some("fp"), "gen").as_deref(),
        Some("fp")
    );
    assert_eq!(
        pick_gateway_session(None, None, None, "gen").as_deref(),
        Some("gen")
    );
    // Blank candidates are skipped, and nothing is sent when all are blank.
    assert_eq!(
        pick_gateway_session(Some("   "), None, None, "gen").as_deref(),
        Some("gen")
    );
    assert_eq!(pick_gateway_session(None, None, None, "  "), None);
}

#[test]
fn native_session_header_recognises_real_client_headers() {
    // Claude Code and Codex each send one of these; unknown headers do not count.
    for name in [
        "x-claude-code-session-id",
        "session-id",
        "session_id",
        "x-session-id",
    ] {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            http::HeaderName::from_static(name),
            http::HeaderValue::from_static("abc123"),
        );
        assert_eq!(native_session_header(&headers), Some("abc123"), "{name}");
    }

    let mut blank = http::HeaderMap::new();
    blank.insert(
        http::HeaderName::from_static("session_id"),
        http::HeaderValue::from_static("  "),
    );
    assert_eq!(native_session_header(&blank), None);

    let mut other = http::HeaderMap::new();
    other.insert(
        http::HeaderName::from_static("x-request-id"),
        http::HeaderValue::from_static("ignored"),
    );
    assert_eq!(native_session_header(&other), None);
    assert_eq!(native_session_header(&http::HeaderMap::new()), None);
}

fn managed_codex_provider(account_id: &str) -> Provider {
    let mut provider = Provider::with_id(
        "follow-login".to_string(),
        "Follow Login".to_string(),
        json!({}),
        None,
    );
    provider.meta = Some(crate::provider::ProviderMeta {
        auth_binding: Some(crate::provider::AuthBinding {
            source: crate::provider::AuthBindingSource::ManagedAccount,
            auth_provider: Some("codex_oauth".to_string()),
            account_id: Some(account_id.to_string()),
        }),
        ..Default::default()
    });
    provider
}

#[test]
fn managed_codex_provider_requires_matching_session_account() {
    // 本地账号 ID 与 workspace ID 分离：请求头比对 workspace（上游 c2ec78dd）。
    let provider = managed_codex_provider("local-account-one");
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_static("Bearer access-token"),
    );

    let missing = validate_codex_official_authorization(
        &headers,
        &provider,
        Some("workspace-one"),
        Some(true),
    )
    .unwrap_err();
    assert!(matches!(missing, ProxyError::AuthError(_)));

    headers.insert(
        "chatgpt-account-id",
        HeaderValue::from_static("workspace-two"),
    );
    let mismatch = validate_codex_official_authorization(
        &headers,
        &provider,
        Some("workspace-one"),
        Some(true),
    )
    .unwrap_err();
    assert!(matches!(mismatch, ProxyError::AuthError(_)));

    headers.insert(
        "chatgpt-account-id",
        HeaderValue::from_static("local-account-one"),
    );
    assert!(validate_codex_official_authorization(
        &headers,
        &provider,
        Some("workspace-one"),
        Some(true),
    )
    .is_err());

    headers.insert(
        "chatgpt-account-id",
        HeaderValue::from_static("workspace-one"),
    );
    assert!(validate_codex_official_authorization(
        &headers,
        &provider,
        Some("workspace-one"),
        Some(true),
    )
    .is_ok());
}

#[test]
fn managed_codex_official_rejects_a_different_session_account() {
    let provider = managed_codex_provider("local-account-b");

    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_static("Bearer account-a-token"),
    );
    headers.insert(
        "chatgpt-account-id",
        HeaderValue::from_static("workspace-shared"),
    );
    let error = validate_codex_official_authorization(
        &headers,
        &provider,
        Some("workspace-shared"),
        Some(false),
    )
    .expect_err("another user's bearer in the same workspace must be rejected");
    assert!(matches!(error, ProxyError::AuthError(message) if message.contains("重启 Codex")));

    validate_codex_official_authorization(
        &headers,
        &provider,
        Some("workspace-shared"),
        Some(true),
    )
    .expect("the selected account may pass through");
}

#[test]
fn codex_bearer_access_token_requires_single_bearer_token() {
    let mut headers = HeaderMap::new();
    assert_eq!(codex_bearer_access_token(&headers), None);
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_static("bearer  token-one "),
    );
    assert_eq!(codex_bearer_access_token(&headers), Some("token-one"));
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_static("Basic token-one"),
    );
    assert_eq!(codex_bearer_access_token(&headers), None);
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_static("Bearer token-one extra"),
    );
    assert_eq!(codex_bearer_access_token(&headers), None);
}

#[test]
fn single_provider_retryable_log_uses_single_provider_code() {
    let error = ProxyError::UpstreamError {
        status: 429,
        body: Some(r#"{"error":{"message":"rate limit exceeded"}}"#.to_string()),
    };

    let (code, message) = build_retryable_failure_log("PackyCode-response", 1, 1, &error);

    assert_eq!(code, log_fwd::SINGLE_PROVIDER_FAILED);
    assert!(message.contains("Provider PackyCode-response 请求失败"));
    assert!(message.contains("上游 HTTP 429"));
    assert!(message.contains("rate limit exceeded"));
    assert!(!message.contains("切换下一个"));
}

#[test]
fn multi_provider_retryable_log_keeps_failover_wording() {
    let error = ProxyError::Timeout("upstream timed out after 30s".to_string());

    let (code, message) = build_retryable_failure_log("primary", 1, 3, &error);

    assert_eq!(code, log_fwd::PROVIDER_FAILED_RETRY);
    assert!(message.contains("继续尝试下一个 (1/3)"));
    assert!(message.contains("请求超时"));
}

#[test]
fn xai_oauth_token_auth_failures_are_not_retryable() {
    let mut provider =
        Provider::with_id("xai".to_string(), "xAI OAuth".to_string(), json!({}), None);
    provider.meta = Some(crate::provider::ProviderMeta {
        provider_type: Some("xai_oauth".to_string()),
        ..Default::default()
    });

    assert_eq!(
        RequestForwarder::categorize_proxy_error(
            &ProxyError::AuthError("xAI OAuth 认证失败".to_string()),
            &provider,
        ),
        ErrorCategory::NonRetryable
    );
    assert_eq!(
        RequestForwarder::categorize_proxy_error(
            &ProxyError::UpstreamError {
                status: 401,
                body: None,
            },
            &provider,
        ),
        ErrorCategory::Retryable
    );
}

#[test]
fn single_provider_has_no_terminal_all_failed_log() {
    assert!(build_terminal_failure_log(1, 1, None).is_none());
}

#[test]
fn multi_provider_terminal_log_contains_last_error_summary() {
    let error = ProxyError::ForwardFailed("connection reset by peer".to_string());

    let (code, message) =
        build_terminal_failure_log(2, 2, Some(&error)).expect("expected terminal log");

    assert_eq!(code, log_fwd::ALL_PROVIDERS_FAILED);
    assert!(message.contains("已尝试 2/2 个 Provider，均失败"));
    assert!(message.contains("connection reset by peer"));
}

#[test]
fn summarize_upstream_body_prefers_json_message() {
    let body = json!({
        "error": {
            "message": "invalid_request_error: unsupported field"
        },
        "request_id": "req_123"
    });

    let summary = summarize_upstream_body(&body.to_string());

    assert_eq!(summary, "invalid_request_error: unsupported field");
}

#[test]
fn summarize_text_for_log_collapses_whitespace_and_truncates() {
    let summary = summarize_text_for_log("line1\n\n line2   line3", 12);

    assert_eq!(summary, "line1 line2...");
}

#[test]
fn local_proxy_body_overrides_deep_merge_final_body_without_stream() {
    let mut body = json!({
        "model": "before",
        "stream": false,
        "metadata": { "keep": true, "temperature": 1 },
        "messages": [{ "role": "user", "content": "hello" }]
    });
    let overrides = LocalProxyRequestOverrides {
        headers: std::collections::HashMap::new(),
        body: Some(json!({
            "model": "after",
            "stream": true,
            "metadata": { "temperature": 0.2, "top_p": 0.9 },
            "messages": []
        })),
    };

    assert!(apply_local_proxy_body_overrides(&mut body, &overrides));
    assert_eq!(body["model"], "after");
    assert_eq!(body["stream"], false);
    assert_eq!(body["metadata"]["keep"], true);
    assert_eq!(body["metadata"]["temperature"], 0.2);
    assert_eq!(body["metadata"]["top_p"], 0.9);
    assert_eq!(body["messages"], json!([]));
}

#[test]
fn provider_http_headers_follow_the_selected_provider() {
    let mut configured = Provider::with_id(
        "p".into(),
        "P".into(),
        json!({
            "config": "model_provider='custom'\n[model_providers.custom.http_headers]\nx-openai-actor-authorization='own-marker'\nX-Tenant='team-a'"
        }),
        None,
    );
    for official in [false, true] {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            "x-openai-actor-authorization",
            "route-marker".parse().unwrap(),
        );
        apply_codex_provider_header_overrides(&mut headers, &configured, official, false);
        if official {
            assert!(!headers.contains_key("x-openai-actor-authorization"));
            assert!(!headers.contains_key("x-tenant"));
        } else {
            assert_eq!(headers["x-openai-actor-authorization"], "own-marker");
            assert_eq!(headers["x-tenant"], "team-a");
        }
    }
    configured.settings_config = json!({});
    let mut headers = http::HeaderMap::new();
    headers.insert(
        "x-openai-actor-authorization",
        "route-marker".parse().unwrap(),
    );
    apply_codex_provider_header_overrides(&mut headers, &configured, false, false);
    assert!(headers.is_empty());
}

#[test]
fn local_proxy_header_overrides_replace_allowed_headers_only() {
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::USER_AGENT,
        http::HeaderValue::from_static("original"),
    );
    headers.insert(
        http::header::AUTHORIZATION,
        http::HeaderValue::from_static("Bearer good"),
    );
    headers.insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("application/json"),
    );
    let overrides = LocalProxyRequestOverrides {
        headers: std::collections::HashMap::from([
            ("User-Agent".to_string(), "custom".to_string()),
            ("X-Test".to_string(), "ok".to_string()),
            ("Authorization".to_string(), "Bearer bad".to_string()),
            ("Content-Type".to_string(), "text/plain".to_string()),
            ("X-Bad".to_string(), "bad\nvalue".to_string()),
        ]),
        body: None,
    };

    apply_local_proxy_header_overrides(&mut headers, Some(&overrides), false);
    assert_eq!(
        headers
            .get(http::header::USER_AGENT)
            .and_then(|value| value.to_str().ok()),
        Some("custom")
    );
    assert_eq!(
        headers
            .get(http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok()),
        Some("Bearer good")
    );
    assert_eq!(
        headers
            .get(http::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("application/json")
    );
    assert_eq!(
        headers.get("x-test").and_then(|value| value.to_str().ok()),
        Some("ok")
    );
    assert!(headers.get("x-bad").is_none());

    let mut provider = Provider::with_id(
        "relay".to_string(),
        "Relay".to_string(),
        json!({"config": r#"
model_provider = "relay"
[model_providers.other.http_headers]
x-other = "must-not-leak"
[model_providers.relay.http_headers]
x-openai-actor-authorization = "local-image-extension"
Authorization = "Bearer bad"
x-bad = "bad\nvalue"
x-non-string = 1
"#}),
        None,
    );
    apply_codex_provider_header_overrides(&mut headers, &provider, false, false);
    assert_eq!(
        headers["x-openai-actor-authorization"],
        "local-image-extension"
    );
    assert_eq!(headers[http::header::AUTHORIZATION], "Bearer good");
    assert!(headers.get("x-other").is_none());
    assert!(headers.get("x-bad").is_none());
    assert!(headers.get("x-non-string").is_none());

    // Selecting another row reads only that row; no header is cached.
    provider.settings_config["config"] = json!(
        "model_provider = \"other\"\n[model_providers.other.http_headers]\nx-other = \"selected\""
    );
    let mut other_headers = http::HeaderMap::new();
    other_headers.insert(
        "x-openai-actor-authorization",
        http::HeaderValue::from_static("outgoing-route-marker"),
    );
    apply_codex_provider_header_overrides(&mut other_headers, &provider, false, false);
    assert_eq!(other_headers["x-other"], "selected");
    assert!(other_headers.get("x-openai-actor-authorization").is_none());
    let mut copilot_headers = http::HeaderMap::new();
    apply_codex_provider_header_overrides(&mut copilot_headers, &provider, false, true);
    assert!(copilot_headers.is_empty());

    // An official account never receives the route's marker or a row's headers.
    let mut official_headers = http::HeaderMap::new();
    official_headers.insert(
        "x-openai-actor-authorization",
        http::HeaderValue::from_static("outgoing-route-marker"),
    );
    apply_codex_provider_header_overrides(&mut official_headers, &provider, true, false);
    assert!(official_headers.is_empty());
}

#[test]
fn local_proxy_header_overrides_are_skipped_for_copilot() {
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::USER_AGENT,
        http::HeaderValue::from_static("copilot"),
    );
    let overrides = LocalProxyRequestOverrides {
        headers: std::collections::HashMap::from([(
            "User-Agent".to_string(),
            "custom".to_string(),
        )]),
        body: None,
    };

    apply_local_proxy_header_overrides(&mut headers, Some(&overrides), true);
    assert_eq!(
        headers
            .get(http::header::USER_AGENT)
            .and_then(|value| value.to_str().ok()),
        Some("copilot")
    );
}

#[test]
fn rewrite_claude_transform_endpoint_strips_beta_for_chat_completions() {
    let (endpoint, passthrough_query) = rewrite_claude_transform_endpoint(
        "/v1/messages?beta=true&foo=bar",
        "openai_chat",
        false,
        &serde_json::json!({}),
    );

    assert_eq!(endpoint, "/v1/chat/completions?foo=bar");
    assert_eq!(passthrough_query.as_deref(), Some("foo=bar"));
}

#[test]
fn rewrite_claude_transform_endpoint_strips_beta_for_responses() {
    let (endpoint, passthrough_query) = rewrite_claude_transform_endpoint(
        "/claude/v1/messages?beta=true&x-id=1",
        "openai_responses",
        false,
        &serde_json::json!({}),
    );

    assert_eq!(endpoint, "/v1/responses?x-id=1");
    assert_eq!(passthrough_query.as_deref(), Some("x-id=1"));
}

#[test]
fn rewrite_claude_transform_endpoint_uses_copilot_path() {
    let (endpoint, passthrough_query) = rewrite_claude_transform_endpoint(
        "/v1/messages?beta=true&x-id=1",
        "anthropic",
        true,
        &serde_json::json!({}),
    );

    assert_eq!(endpoint, "/chat/completions?x-id=1");
    assert_eq!(passthrough_query.as_deref(), Some("x-id=1"));
}

#[test]
fn rewrite_claude_transform_endpoint_uses_copilot_responses_path() {
    let (endpoint, passthrough_query) = rewrite_claude_transform_endpoint(
        "/v1/messages?beta=true&x-id=1",
        "openai_responses",
        true,
        &serde_json::json!({}),
    );

    assert_eq!(endpoint, "/v1/responses?x-id=1");
    assert_eq!(passthrough_query.as_deref(), Some("x-id=1"));
}

#[test]
fn append_query_to_full_url_preserves_existing_query_string() {
    let url = append_query_to_full_url("https://relay.example/api?foo=bar", Some("x-id=1"));

    assert_eq!(url, "https://relay.example/api?foo=bar&x-id=1");
}

#[test]
fn alpha_search_rewrites_known_full_responses_urls() {
    let cases = [
            (
                "https://relay.example/Gateway/%2F/v1/Responses/Compact/?api-version=CaseValue#fragment",
                "https://relay.example/Gateway/%2F/v1/alpha/search?api-version=CaseValue&client_version=0.144.6",
            ),
            (
                "https://relay.example/v1/responses",
                "https://relay.example/v1/alpha/search?client_version=0.144.6",
            ),
            (
                "https://relay.example/backend-api/codex/responses/compact/",
                "https://relay.example/backend-api/codex/alpha/search?client_version=0.144.6",
            ),
            (
                "https://relay.example/custom/%2F/v1/responses?api-version=2026-07",
                "https://relay.example/custom/%2F/v1/alpha/search?api-version=2026-07&client_version=0.144.6",
            ),
        ];

    for (base_url, expected) in cases {
        assert_eq!(
            rewrite_codex_standalone_full_url(
                base_url,
                Some("client_version=0.144.6"),
                CodexStandaloneEndpoint::AlphaSearch,
            )
            .expect("known Responses full URL should be rewritable"),
            expected
        );
    }
}

#[test]
fn images_generations_rewrites_known_full_codex_urls() {
    let cases = [
            (
                "https://relay.example/Gateway/v1/Images/Edits/?api-version=CaseValue#fragment",
                "https://relay.example/Gateway/v1/images/generations?api-version=CaseValue&client_version=0.145.0",
            ),
            (
                "https://relay.example/v1/responses",
                "https://relay.example/v1/images/generations?client_version=0.145.0",
            ),
            (
                "https://relay.example/backend-api/codex/responses/compact/",
                "https://relay.example/backend-api/codex/images/generations?client_version=0.145.0",
            ),
            (
                "https://relay.example/custom/%2F/v1/responses?api-version=2026-07",
                "https://relay.example/custom/%2F/v1/images/generations?api-version=2026-07&client_version=0.145.0",
            ),
            (
                "https://relay.example/v1/chat/completions?api-version=2026-07",
                "https://relay.example/v1/images/generations?api-version=2026-07&client_version=0.145.0",
            ),
            (
                "https://relay.example/v1/images/edits",
                "https://relay.example/v1/images/generations?client_version=0.145.0",
            ),
        ];

    for (base_url, expected) in cases {
        assert_eq!(
            rewrite_codex_standalone_full_url(
                base_url,
                Some("client_version=0.145.0"),
                CodexStandaloneEndpoint::ImagesGenerations,
            )
            .expect("known Codex full URL should be rewritable"),
            expected
        );
    }
}

#[test]
fn images_generations_preserves_existing_full_images_url() {
    let url = rewrite_codex_standalone_full_url(
        "https://relay.example/v1/images/generations?api-version=2026-07",
        Some("client_version=0.145.0"),
        CodexStandaloneEndpoint::ImagesGenerations,
    )
    .expect("full Images URL should be preserved");

    assert_eq!(
        url,
        "https://relay.example/v1/images/generations?api-version=2026-07&client_version=0.145.0"
    );
}

#[test]
fn images_generations_rejects_opaque_full_url_instead_of_misrouting_payload() {
    let error = rewrite_codex_standalone_full_url(
        "https://relay.example/custom/rpc-endpoint",
        Some("client_version=0.145.0"),
        CodexStandaloneEndpoint::ImagesGenerations,
    )
    .expect_err("opaque endpoint must fail closed");

    assert!(matches!(
        error,
        ProxyError::ConfigError(message)
            if message.contains("cannot derive /images/generations")
    ));
}

#[test]
fn codex_standalone_endpoint_recognizes_images_edits() {
    assert!(matches!(
        CodexStandaloneEndpoint::from_effective_endpoint("/images/edits?client_version=0.145.0"),
        Some(CodexStandaloneEndpoint::ImagesEdits)
    ));
    // Codex ImageGen never calls the variations route; keep it unrouted.
    assert!(CodexStandaloneEndpoint::from_effective_endpoint("/images/variations").is_none());
}

#[test]
fn images_edits_rewrites_known_full_codex_urls() {
    let cases = [
            (
                "https://relay.example/Gateway/v1/Chat/Completions/?api-version=CaseValue#fragment",
                "https://relay.example/Gateway/v1/images/edits?api-version=CaseValue&client_version=0.145.0",
            ),
            (
                "https://relay.example/v1/responses",
                "https://relay.example/v1/images/edits?client_version=0.145.0",
            ),
            (
                "https://relay.example/backend-api/codex/responses/compact/",
                "https://relay.example/backend-api/codex/images/edits?client_version=0.145.0",
            ),
            (
                "https://relay.example/v1/chat/completions?api-version=2026-07",
                "https://relay.example/v1/images/edits?api-version=2026-07&client_version=0.145.0",
            ),
            (
                "https://relay.example/v1/images/generations?api-version=2026-07",
                "https://relay.example/v1/images/edits?api-version=2026-07&client_version=0.145.0",
            ),
        ];

    for (base_url, expected) in cases {
        assert_eq!(
            rewrite_codex_standalone_full_url(
                base_url,
                Some("client_version=0.145.0"),
                CodexStandaloneEndpoint::ImagesEdits,
            )
            .expect("known Codex full URL should be rewritable"),
            expected
        );
    }
}

#[test]
fn images_edits_preserves_existing_full_edits_url() {
    let url = rewrite_codex_standalone_full_url(
        "https://relay.example/v1/images/edits?api-version=2026-07",
        Some("client_version=0.145.0"),
        CodexStandaloneEndpoint::ImagesEdits,
    )
    .expect("full Images edits URL should be preserved");

    assert_eq!(
        url,
        "https://relay.example/v1/images/edits?api-version=2026-07&client_version=0.145.0"
    );
}

#[test]
fn images_edits_rejects_opaque_full_url_instead_of_misrouting_payload() {
    let error = rewrite_codex_standalone_full_url(
        "https://relay.example/custom/rpc-endpoint",
        Some("client_version=0.145.0"),
        CodexStandaloneEndpoint::ImagesEdits,
    )
    .expect_err("opaque endpoint must fail closed");

    assert!(matches!(
        error,
        ProxyError::ConfigError(message)
            if message.contains("cannot derive /images/edits")
    ));
}

#[test]
fn alpha_search_rejects_opaque_full_url_instead_of_misrouting_payload() {
    let error = rewrite_codex_standalone_full_url(
        "https://relay.example/custom/rpc-endpoint",
        Some("client_version=0.144.6"),
        CodexStandaloneEndpoint::AlphaSearch,
    )
    .expect_err("opaque endpoint must fail closed");

    assert!(matches!(
        error,
        ProxyError::ConfigError(message)
            if message.contains("cannot derive /alpha/search")
    ));
}

#[test]
fn force_identity_for_stream_flag_requests() {
    let headers = HeaderMap::new();

    assert!(should_force_identity_encoding(
        "/v1/responses",
        &json!({ "stream": true }),
        &headers
    ));
}

#[test]
fn force_identity_for_gemini_stream_endpoints() {
    let headers = HeaderMap::new();

    assert!(should_force_identity_encoding(
        "/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse",
        &json!({ "model": "gemini-2.5-pro" }),
        &headers
    ));
}

#[test]
fn force_identity_for_sse_accept_header() {
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));

    assert!(should_force_identity_encoding(
        "/v1/responses",
        &json!({ "model": "gpt-5" }),
        &headers
    ));
}

#[test]
fn non_streaming_requests_allow_automatic_compression() {
    let headers = HeaderMap::new();

    assert!(!should_force_identity_encoding(
        "/v1/responses",
        &json!({ "model": "gpt-5" }),
        &headers
    ));
}

#[test]
fn rewrite_codex_responses_endpoint_to_chat_preserves_query() {
    let (endpoint, passthrough_query) =
        rewrite_codex_responses_endpoint_to_chat("/v1/responses?foo=bar");

    assert_eq!(endpoint, "/chat/completions?foo=bar");
    assert_eq!(passthrough_query.as_deref(), Some("foo=bar"));
}

#[test]
fn rewrite_codex_responses_compact_endpoint_to_chat_preserves_query() {
    let (endpoint, passthrough_query) =
        rewrite_codex_responses_endpoint_to_chat("/v1/responses/compact?foo=bar");

    assert_eq!(endpoint, "/chat/completions?foo=bar");
    assert_eq!(passthrough_query.as_deref(), Some("foo=bar"));
}

#[test]
fn managed_account_upstream_rejects_proxy_managed_placeholder_header() {
    let mut headers = HeaderMap::new();
    headers.insert(
        "authorization",
        HeaderValue::from_static("Bearer PROXY_MANAGED"),
    );

    let err = reject_proxy_placeholder_for_managed_account_upstream(
        "https://api.githubcopilot.com/chat/completions",
        &headers,
    )
    .expect_err("placeholder should be rejected before upstream");

    assert!(matches!(
        err,
        ProxyError::AuthError(message) if message.contains("PROXY_MANAGED")
    ));

    let xai_err = reject_proxy_placeholder_for_managed_account_upstream(
        "https://api.x.ai/v1/responses",
        &headers,
    )
    .expect_err("xAI placeholder should be rejected before upstream");
    assert!(matches!(
        xai_err,
        ProxyError::AuthError(message) if message.contains("PROXY_MANAGED")
    ));
}

#[test]
fn codex_oauth_upstream_rejects_proxy_managed_placeholder_header() {
    let mut headers = HeaderMap::new();
    headers.insert(
        "authorization",
        HeaderValue::from_static("Bearer PROXY_MANAGED"),
    );

    let err = reject_proxy_placeholder_for_managed_account_upstream(
        "https://chatgpt.com/backend-api/codex/responses",
        &headers,
    )
    .expect_err("placeholder should be rejected before upstream");

    assert!(matches!(
        err,
        ProxyError::AuthError(message) if message.contains("PROXY_MANAGED")
    ));
}

#[test]
fn non_managed_upstream_allows_proxy_managed_placeholder_guard() {
    let mut headers = HeaderMap::new();
    headers.insert(
        "authorization",
        HeaderValue::from_static("Bearer PROXY_MANAGED"),
    );

    reject_proxy_placeholder_for_managed_account_upstream(
        "https://api.example.com/v1/messages",
        &headers,
    )
    .expect("guard is scoped to managed-account upstreams");
}

#[test]
fn codex_anthropic_routing_helpers_preserve_query_and_strip_fingerprints() {
    let (endpoint, query) = rewrite_codex_responses_endpoint_to_anthropic("/responses?beta=true");
    assert_eq!(endpoint, "/v1/messages?beta=true");
    assert_eq!(query.as_deref(), Some("beta=true"));
    assert!(base_url_is_full_endpoint(
        "https://example.com/api/v1/messages?x=1",
        "/v1/messages"
    ));
    assert!(is_codex_client_fingerprint_header("x-stainless-runtime"));
    assert!(!is_codex_client_fingerprint_header("anthropic-version"));
    assert!(is_codex_client_fingerprint_header("version"));
    // 转 Anthropic 时剥掉全部 Codex 指纹（路由与聚合一致）
    for key in [
        "x-codex-beta-features",
        "x-codex-turn-state",
        "session_id",
        "originator",
        "chatgpt-account-id",
    ] {
        assert!(
            should_strip_codex_client_fingerprint_header(key, true, false, false),
            "{key} must not reach an Anthropic upstream"
        );
    }
    assert_eq!(strip_one_m_suffix("claude-opus-4-6[1m]"), "claude-opus-4-6");
}

/// 上游 #10155：路由与聚合发往第三方 Responses / Chat 时都保留 Codex 会话头（缓存亲和、
/// 协议协商用），只剥 ChatGPT 账号身份。上游用模拟上游跑两种 api_format × 是否聚合，
/// Web 的转发判断已不区分聚合，改写成函数级用例。
#[test]
fn routing_and_stack_preserve_codex_session_headers_for_third_parties() {
    for key in [
        "session_id",
        "session-id",
        "thread-id",
        "conversation_id",
        "x-client-request-id",
        "originator",
        "x-codex-turn-state",
        "x-codex-beta-features",
        "openai-beta",
    ] {
        assert!(
            !should_strip_codex_client_fingerprint_header(key, false, false, true),
            "{key} must retain its client value"
        );
    }
    for key in [
        "chatgpt-account-id",
        "openai-organization",
        "openai-project",
        "version",
        "x-oai-attestation",
        "x-openai-fedramp",
        "x-responsesapi-include-timing-metrics",
    ] {
        assert!(
            should_strip_codex_client_fingerprint_header(key, false, false, true),
            "{key} reached a third party"
        );
    }
}

#[test]
fn anthropic_2xx_error_envelope_is_detected_for_failover() {
    let body = br#"{"type":"error","error":{"type":"overloaded_error","message":"busy"}}"#;
    let envelope = codex_anthropic_failure_envelope(body).expect("failure envelope");
    assert_eq!(envelope.error_type, "overloaded_error");
    assert_eq!(envelope.message, "busy");
    assert!(codex_anthropic_failure_envelope(br#"{"type":"message","content":[]}"#).is_none());
}

#[test]
fn responses_2xx_failure_is_detected_for_failover() {
    let envelope = responses_failure_envelope(
        br#"{"status":"failed","error":{"type":"server_error","message":"busy"},"output":[]}"#,
    )
    .expect("failure envelope");
    assert_eq!(envelope.error_type, "server_error");
    assert_eq!(envelope.message, "busy");

    let cancelled = responses_failure_envelope(br#"{"status":"cancelled","output":[]}"#)
        .expect("failure envelope");
    assert_eq!(cancelled.error_type, "cancelled");
    assert_eq!(cancelled.message, "response generation was cancelled");

    assert!(responses_failure_envelope(
        br#"{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[]}"#
    )
    .is_none());
    assert!(
        responses_failure_envelope(br#"{"status":"completed","error":null,"output":[]}"#).is_none()
    );
}

#[test]
fn upstream_failure_on_success_path_carries_type_and_message_at_502() {
    let envelope = UpstreamFailureEnvelope {
        error_type: "upstream_error".to_string(),
        message: "Upstream service temporarily unavailable".to_string(),
    };
    let ProxyError::UpstreamError { status, body } = upstream_failure_on_success_path(&envelope)
    else {
        panic!("expected an upstream error");
    };
    assert_eq!(status, 502);
    let parsed: Value =
        serde_json::from_str(&body.expect("envelope body")).expect("valid json body");
    assert_eq!(
        parsed.pointer("/error/type").and_then(Value::as_str),
        Some("upstream_error")
    );
    assert_eq!(
        parsed.pointer("/error/message").and_then(Value::as_str),
        Some("Upstream service temporarily unavailable")
    );
}

#[test]
fn responses_stream_start_semantic_failure_maps_to_retryable_upstream_error() {
    let created = concat!(
        "event: response.created\n",
        "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\"}}"
    );
    assert!(inspect_responses_start_event(created).is_none());

    let failed = concat!(
        "event: response.failed\n",
        "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"type\":\"server_error\",\"message\":\"boom\"}}}"
    );
    match inspect_responses_start_event(failed) {
        Some(Err(ProxyError::UpstreamError {
            status: 502,
            body: Some(body),
        })) => {
            assert!(body.contains("\"type\":\"server_error\""));
            assert!(body.contains("boom"));
        }
        other => panic!("expected an upstream 502, got {other:?}"),
    }
    // The upstream failure must keep failover semantics: 502 stays retryable.
    let provider = test_provider_with_type(None);
    assert_eq!(
        RequestForwarder::categorize_proxy_error(
            &ProxyError::UpstreamError {
                status: 502,
                body: None,
            },
            &provider,
        ),
        ErrorCategory::Retryable
    );

    let delta = concat!(
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}"
    );
    assert!(matches!(inspect_responses_start_event(delta), Some(Ok(()))));
}

/// 输出前说验不了密文（#9424）：改成上游 400，回到重试循环做密文整流，不当转换错误换家。
#[test]
fn responses_stream_start_opaque_rejection_becomes_upstream_error() {
    let foreign_resource = concat!(
        "event: response.failed\n",
        "data: {\"type\":\"response.failed\",\"response\":{\"status\":\"failed\",\"error\":{\"type\":\"invalid_request_error\",\"message\":\"The requested item was created under a different Azure OpenAI resource.\"}}}"
    );
    let Some(Err(ProxyError::UpstreamError {
        status: 400,
        body: Some(body),
    })) = inspect_responses_start_event(foreign_resource)
    else {
        panic!("expected an upstream 400");
    };
    assert!(body.contains("different Azure OpenAI resource"));

    let error_event = concat!(
        "event: error\n",
        "data: {\"type\":\"error\",\"error\":{\"code\":\"invalid_encrypted_content\",\"message\":\"bad\"}}"
    );
    assert!(matches!(
        inspect_responses_start_event(error_event),
        Some(Err(ProxyError::UpstreamError { status: 400, .. }))
    ));

    assert!(matches!(
        inspect_responses_json_document(
            r#"{"status":"failed","error":{"code":"invalid_encrypted_content","message":"bad"}}"#
        ),
        Some(Err(ProxyError::UpstreamError { status: 400, .. }))
    ));
}

/// 上游 4151bc33 的模拟上游用例里「先回 200、在 Response 对象里说验不了密文」那一段：Web 没有
/// 模拟上游，改为直接验两步——2xx 失败信封被改成上游 400，这个 400 又被 Claude 路径识别为密文
/// 拒绝，整流后的请求体去掉带推理信封的 thinking 块（重试与「只重试一次」由重试循环负责）。
#[test]
fn claude_responses_2xx_opaque_failure_is_rectified_like_http_400() {
    use crate::proxy::providers::reasoning_bridge::encode_openai_reasoning_item;

    let failed_ok = json!({
        "id": "r0", "object": "response", "status": "failed",
        "error": { "code": "invalid_encrypted_content",
            "message": "The encrypted content gAAAA could not be verified." }
    })
    .to_string();
    assert!(responses_failure_envelope(failed_ok.as_bytes()).is_some());
    let error = responses_envelope_opaque_rejection(failed_ok.as_bytes())
        .expect("2xx opaque failure becomes an upstream 400");
    assert!(matches!(
        error,
        ProxyError::UpstreamError { status: 400, .. }
    ));

    let envelope = encode_openai_reasoning_item(&json!({
        "type": "reasoning", "id": "rs_1", "summary": [],
        "encrypted_content": "gAAAA-resource-a"
    }))
    .unwrap();
    let mut request = json!({
        "model": "gpt-6.1-sol",
        "max_tokens": 64,
        "stream": false,
        "messages": [
            { "role": "user", "content": "hi" },
            { "role": "assistant", "content": [
                { "type": "thinking", "thinking": "", "signature": envelope },
                { "type": "text", "text": "a" }
            ] },
            { "role": "user", "content": "again" }
        ]
    });
    let rejection = crate::proxy::opaque_state_rectifier::detect_opaque_state_rejection(
        &error,
        &RectifierConfig::default(),
        Some(&request),
        false,
    )
    .expect("Claude path recognises the synthesized 400");
    let rectified = crate::proxy::opaque_state_rectifier::rectify_claude_responses_replay(
        &mut request,
        rejection,
    );
    assert!(rectified.applied);
    let assistant = request["messages"][1]["content"].as_array().unwrap();
    assert_eq!(assistant.len(), 1);
    assert_eq!(assistant[0]["type"], "text");

    // 其他 2xx 失败照旧当转换错误，可以换下一家。
    assert!(responses_envelope_opaque_rejection(
        br#"{"status":"failed","error":{"type":"server_error","message":"busy"}}"#
    )
    .is_none());
}

#[test]
fn responses_stream_start_accepts_unlabelled_whole_json() {
    assert!(matches!(
        inspect_responses_json_document(
            r#"{
                "status": "completed",

                "output": []
            }"#
        ),
        Some(Ok(()))
    ));
    assert!(inspect_responses_json_document(r#"{"status":"completed""#).is_none());

    let failed = inspect_responses_json_document(
        r#"{"status":"failed","error":{"message":"backend unavailable"}}"#,
    );
    assert!(matches!(
        failed,
        Some(Err(ProxyError::UpstreamError { status: 502, body: Some(body) }))
            if body.contains("backend unavailable")
    ));
}

#[test]
fn codex_anthropic_cache_is_default_on_but_honors_sub_switch() {
    let default = codex_anthropic_cache_config(&OptimizerConfig::default());
    assert!(default.enabled);
    assert!(default.cache_injection);
    assert_eq!(default.cache_ttl, "1h");

    let disabled = codex_anthropic_cache_config(&OptimizerConfig {
        cache_injection: false,
        ..OptimizerConfig::default()
    });
    assert!(disabled.enabled);
    assert!(!disabled.cache_injection);
}

#[test]
fn invalid_client_history_is_not_retryable() {
    let provider = Provider::with_id(
        "third-party".to_string(),
        "Third Party".to_string(),
        json!({}),
        None,
    );
    assert_eq!(
        RequestForwarder::categorize_proxy_error(
            &ProxyError::InvalidRequest("invalid historical tool arguments".to_string()),
            &provider,
        ),
        ErrorCategory::NonRetryable
    );
}

#[test]
fn official_codex_rejects_placeholder_and_auth_failures_do_not_failover() {
    let mut provider = Provider::with_id(
        crate::database::CODEX_OFFICIAL_PROVIDER_ID.to_string(),
        "OpenAI Official".to_string(),
        json!({ "auth": {}, "config": "" }),
        None,
    );
    provider.category = Some("official".to_string());
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_static("Bearer PROXY_MANAGED"),
    );
    assert!(matches!(
        validate_codex_official_authorization(&headers, &provider, None, None),
        Err(ProxyError::AuthError(message)) if message.contains("重启 Codex")
    ));
    assert_eq!(
        RequestForwarder::categorize_proxy_error(
            &ProxyError::UpstreamError {
                status: 401,
                body: None,
            },
            &provider,
        ),
        ErrorCategory::NonRetryable
    );
}

/// Codex → Copilot 用例（上游 f9db9f70、9403960f）：只测纯函数，不构造转发器。
fn copilot_test_provider(provider_type: Option<&str>) -> Provider {
    let mut provider = Provider::with_id(
        "copilot-test".to_string(),
        "Copilot".to_string(),
        json!({}),
        None,
    );
    provider.meta = provider_type.map(|provider_type| crate::provider::ProviderMeta {
        provider_type: Some(provider_type.to_string()),
        ..Default::default()
    });
    provider
}

#[test]
fn anthropic_rectifiers_cover_copilot_native_messages() {
    for provider_type in [
        ProviderType::Claude,
        ProviderType::ClaudeAuth,
        ProviderType::GitHubCopilot,
    ] {
        assert!(uses_anthropic_rectifiers(Some(provider_type)));
    }
    for provider_type in [ProviderType::OpenRouter, ProviderType::CodexOAuth] {
        assert!(!uses_anthropic_rectifiers(Some(provider_type)));
    }
    assert!(!uses_anthropic_rectifiers(None));
}

#[test]
fn thinking_rectifiers_allow_openrouter_but_signature_gate_unchanged() {
    // OpenRouter 走 Anthropic Messages 透传：budget/disabled 整流放行，
    // 签名整流维持原门控（不放行 OpenRouter）。
    assert!(thinking_rectifiers_allowed(Some(ProviderType::OpenRouter)));
    assert!(!uses_anthropic_rectifiers(Some(ProviderType::OpenRouter)));
    for ty in [
        ProviderType::Claude,
        ProviderType::ClaudeAuth,
        ProviderType::GitHubCopilot,
    ] {
        assert!(thinking_rectifiers_allowed(Some(ty)), "{ty:?}");
        assert!(uses_anthropic_rectifiers(Some(ty)), "{ty:?}");
    }
    for ty in [
        ProviderType::Gemini,
        ProviderType::GeminiCli,
        ProviderType::CodexOAuth,
        ProviderType::XaiOAuth,
    ] {
        assert!(!thinking_rectifiers_allowed(Some(ty)), "{ty:?}");
    }
    assert!(!thinking_rectifiers_allowed(None));
}

#[test]
fn copilot_transport_selects_protocol_by_vendor_and_endpoints() {
    let messages = vec!["/v1/messages".to_string(), "/chat/completions".to_string()];
    let chat_only = vec!["/chat/completions".to_string()];
    assert_eq!(
        copilot_api_format_for_model(None, Some("OpenAI"), &chat_only),
        "openai_responses"
    );
    assert_eq!(
        copilot_api_format_for_model(None, Some("Anthropic"), &messages),
        "anthropic"
    );
    assert_eq!(
        copilot_api_format_for_model(None, Some("Anthropic"), &chat_only),
        "openai_chat"
    );
    assert_eq!(
        copilot_api_format_for_model(None, Some("Anthropic"), &[]),
        "openai_chat"
    );
    assert_eq!(
        copilot_api_format_for_model(None, None, &messages),
        "openai_chat"
    );
    for responses_only in [["/responses"], ["/v1/responses"]] {
        let endpoints = responses_only.map(String::from);
        assert_eq!(
            copilot_api_format_for_model(None, Some("xAI"), &endpoints),
            "openai_responses"
        );
    }
    let both = ["/v1/chat/completions", "/responses"].map(String::from);
    assert_eq!(
        copilot_api_format_for_model(Some("grok-code-fast-1"), Some("xAI"), &both),
        "openai_chat"
    );
    // MAI Code lists chat completions too, but Copilot only serves it on /responses.
    let both = ["/chat/completions", "/responses"].map(String::from);
    for model in ["mai-code-2", "MAI-Code-2-Flash"] {
        assert_eq!(
            copilot_api_format_for_model(Some(model), Some("Microsoft"), &both),
            "openai_responses"
        );
    }
    let chat_only = ["/chat/completions"].map(String::from);
    assert_eq!(
        copilot_api_format_for_model(Some("mai-code-2"), Some("Microsoft"), &chat_only),
        "openai_chat"
    );
}

#[test]
fn copilot_unversioned_url_does_not_add_v1_prefix() {
    assert_eq!(
        build_copilot_unversioned_url(
            "https://api.githubcopilot.com/",
            "/chat/completions?client_version=0.149"
        ),
        "https://api.githubcopilot.com/chat/completions?client_version=0.149"
    );
    assert_eq!(
        build_copilot_unversioned_url(
            "https://api.githubcopilot.com",
            "/responses?client_version=0.149"
        ),
        "https://api.githubcopilot.com/responses?client_version=0.149"
    );
}

#[test]
fn codex_copilot_lookup_errors_preserve_cause_and_allow_failover() {
    let copilot = copilot_test_provider(Some("github_copilot"));
    for (cause, expected_kind) in [
        (CopilotAuthError::AuthorizationPending, "auth"),
        (CopilotAuthError::AccessDenied, "auth"),
        (CopilotAuthError::ExpiredToken, "auth"),
        (CopilotAuthError::GitHubTokenInvalid, "auth"),
        (CopilotAuthError::NoCopilotSubscription, "auth"),
        (CopilotAuthError::AccountNotFound("missing".into()), "auth"),
        (
            CopilotAuthError::NetworkError("connection reset".into()),
            "upstream",
        ),
        (
            CopilotAuthError::CopilotTokenFetchFailed("models HTTP 503".into()),
            "upstream",
        ),
        (
            CopilotAuthError::ParseError("invalid models JSON".into()),
            "config",
        ),
        (
            CopilotAuthError::IoError("permission denied".into()),
            "config",
        ),
    ] {
        let cause_text = cause.to_string();
        let error = codex_copilot_lookup_error("gpt-5.5", cause);
        let (kind, message) = match &error {
            ProxyError::AuthError(message) => ("auth", message),
            ProxyError::ForwardFailed(message) => ("upstream", message),
            ProxyError::ConfigError(message) => ("config", message),
            _ => panic!("unexpected capability error: {error}"),
        };
        assert_eq!(kind, expected_kind, "{error}");
        assert!(message.contains(&cause_text), "{message}");
        assert!(message.contains("gpt-5.5"), "{message}");
        assert!(!message.contains("unavailable"), "{message}");
        assert_eq!(
            RequestForwarder::categorize_proxy_error(&error, &copilot),
            ErrorCategory::Retryable
        );
    }
}

#[test]
fn codex_copilot_unavailable_model_is_provider_scoped() {
    let copilot = copilot_test_provider(Some("github_copilot"));
    for api_format in [
        CodexCopilotApiFormat::Auto,
        CodexCopilotApiFormat::OpenaiResponses,
        CodexCopilotApiFormat::OpenaiChat,
    ] {
        let mut body = json!({"model": "gpt-6-astra"});
        let error = apply_codex_copilot_model(&mut body, None, api_format).unwrap_err();
        assert!(matches!(&error, ProxyError::ConfigError(message)
                if message.contains("gpt-6-astra") && message.contains("unavailable")));
        assert_eq!(
            RequestForwarder::categorize_proxy_error(&error, &copilot),
            ErrorCategory::Retryable
        );
        assert_eq!(body["model"], "gpt-6-astra");
    }
}

#[test]
fn native_responses_rewrites_call_id_less_outputs_for_non_xai_providers() {
    let provider = test_provider_with_type(None);
    for call_id in [None, Some(json!(null)), Some(json!("")), Some(json!("  "))] {
        let mut receipt = json!({
            "type": "function_call_output", "id": "fco_receipt",
            "name": "send_message_to_thread", "namespace": "codex_app",
            "output": "<codex_delegation>Review the diff.</codex_delegation>"
        });
        if let Some(call_id) = call_id {
            receipt["call_id"] = call_id;
        }
        let mut body = json!({
            "model": "gpt-example", "previous_response_id": "resp_previous",
            "input": [receipt, {
                "type": "function_call_output", "call_id": "call_previous", "output": "kept"
            }]
        });
        let previous_output = body["input"][1].clone();
        apply_native_responses_request_compat(&provider, &mut body, false).unwrap();
        assert_eq!(body["input"][0]["type"], "message");
        assert_eq!(
                body["input"][0]["content"][0]["text"],
                "[tool_result without a matching tool_call]\n<codex_delegation>Review the diff.</codex_delegation>"
            );
        assert_eq!(body["input"][1], previous_output);
        assert_eq!(body["model"], "gpt-example");
        assert_eq!(body["previous_response_id"], "resp_previous");
        let once = body.clone();
        apply_native_responses_request_compat(&provider, &mut body, false).unwrap();
        assert_eq!(body, once);
    }
}

#[test]
fn native_responses_keeps_official_call_id_less_outputs() {
    let mut provider = test_provider_with_type(None);
    provider.category = Some("official".to_string());
    provider.settings_config = json!({"auth": {}, "config": ""});
    assert!(super::super::providers::is_codex_official_provider(
        &provider
    ));
    let original = json!({
        "model": "gpt-example",
        "input": [{"type": "function_call_output", "name": "automation_update", "output": "receipt"}]
    });
    let mut body = original.clone();
    apply_native_responses_request_compat(&provider, &mut body, false).unwrap();
    assert_eq!(body, original);
}

#[test]
fn native_responses_keeps_hosted_search_and_async_history() {
    let provider = test_provider_with_type(None);
    let original = json!({"input": [
        {"type": "tool_search_output", "execution": "server", "call_id": null,
         "status": "completed", "tools": [{"type": "function", "name": "lookup"}]},
        {"type": "function_call", "call_id": "slow", "name": "shell", "arguments": "{}", "async": true},
        {"type": "message", "role": "assistant", "content": "Still working."},
        {"type": "message", "role": "user", "content": "Query the flight as well."},
        {"type": "function_call", "call_id": "fast", "name": "lookup", "arguments": "{}"},
        {"type": "function_call_output", "call_id": "fast", "output": "flight"},
        {"type": "function_call_output", "call_id": "slow", "output": "done"}
    ]});
    let mut body = original.clone();
    apply_native_responses_request_compat(&provider, &mut body, false).unwrap();
    assert_eq!(body, original);
}

/// 官方 ChatGPT 后端认这些字段；转 Chat / Anthropic / Gemini Native 的路径本来就不带它们。
/// 都跳过，其余原生 Responses 的 Codex 请求都要去掉（#9042）。
#[test]
fn openai_only_fields_gate_skips_official_and_converted_requests() {
    let mut third_party = test_provider_with_type(None);
    third_party.settings_config = json!({
        "config": "base_url = \"https://relay.example.com/v1\""
    });
    let mut official = third_party.clone();
    official.id = crate::database::CODEX_OFFICIAL_PROVIDER_ID.to_string();
    official.category = Some("official".to_string());

    assert!(should_strip_codex_openai_only_fields(
        &AppType::Codex,
        &third_party,
        false,
        false,
        false
    ));
    assert!(!should_strip_codex_openai_only_fields(
        &AppType::Codex,
        &official,
        false,
        false,
        false
    ));
    // ChatGPT 托管账号发往 ChatGPT 后端，同样认这些字段。
    let managed = test_provider_with_type(Some("codex_oauth"));
    assert!(!should_strip_codex_openai_only_fields(
        &AppType::Codex,
        &managed,
        false,
        false,
        false
    ));
    // 转 Chat / 转 Anthropic / 转 Gemini Native 的路径不带原生 Responses 字段。
    for (chat, anthropic, gemini) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        assert!(!should_strip_codex_openai_only_fields(
            &AppType::Codex,
            &third_party,
            chat,
            anthropic,
            gemini
        ));
    }
    // Grok Build 走 xAI 自己的清洗，不归这里管。
    assert!(!should_strip_codex_openai_only_fields(
        &AppType::GrokBuild,
        &third_party,
        false,
        false,
        false
    ));
}

fn test_provider_with_type(provider_type: Option<&str>) -> Provider {
    let mut provider = Provider::with_id(
        "provider-1".to_string(),
        "Provider 1".to_string(),
        json!({}),
        None,
    );
    provider.meta = provider_type.map(|value| crate::provider::ProviderMeta {
        provider_type: Some(value.to_string()),
        ..Default::default()
    });
    provider
}

#[test]
fn copilot_grok_native_request_reuses_xai_compat_without_model_fallback() {
    let mut copilot = test_provider_with_type(Some("github_copilot"));
    copilot.settings_config = json!({
        "config": "model = \"gpt-6.1-sol\"",
        "modelCatalog": {"models": [{"model": "gpt-6.1-sol"}]}
    });
    let mut body = grok_desktop_request("grok-4.7");
    let reasoning = body["reasoning"].clone();
    apply_native_responses_request_compat(&copilot, &mut body, false).unwrap();

    assert_eq!(body["model"], "grok-4.7");
    assert_eq!(body["reasoning"], reasoning);
    assert!(body.get("safety_identifier").is_none());
    assert!(body.get("prompt_cache_retention").is_none());
    assert_eq!(body["tools"].as_array().unwrap().len(), 1);
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["name"], "diagnostic__ping");
    assert_eq!(body["tools"][0]["parameters"]["type"], "object");
    assert!(body["tools"][0]["parameters"].get("anyOf").is_none());
    assert!(body["tools"][0].get("external_web_access").is_none());
    assert_eq!(body["input"][0]["name"], "diagnostic__ping");
    assert!(body["input"][0].get("namespace").is_none());
    assert_eq!(body["input"][0]["call_id"], "call_1");
    assert_eq!(body["input"][1]["output"], "pong");
    assert_eq!(body["input"][2]["type"], "message");
    assert_eq!(body["input"][2]["content"][0]["text"], "Continue.");

    let sanitized = body.clone();
    apply_native_responses_request_compat(&copilot, &mut body, false).unwrap();
    assert_eq!(body, sanitized);
}

fn grok_desktop_request(model: &str) -> Value {
    json!({
        "model": model,
        "stream": true,
        "reasoning": {"effort": "high"},
        "safety_identifier": "diagnostic",
        "prompt_cache_retention": "24h",
        "tools": [
            {"type": "namespace", "name": "diagnostic", "tools": [
                {"type": "function", "name": "ping", "external_web_access": false,
                 "parameters": {"anyOf": [
                     {"type": "object", "properties": {"count": {"type": "integer"}}},
                     {"type": "null"}
                 ]}}
            ]},
            {"type": "tool_search"}
        ],
        "input": [
            {"type": "function_call", "namespace": "diagnostic", "name": "ping",
             "call_id": "call_1", "arguments": "{\"count\":1}"},
            {"type": "function_call_output", "call_id": "call_1", "output": "pong"},
            {"type": "agent_message", "content": [{"type": "input_text", "text": "Continue."}]}
        ]
    })
}

#[test]
fn native_grok_compat_leaves_other_copilot_models_and_providers_unchanged() {
    for provider_type in [Some("github_copilot"), None] {
        let provider = test_provider_with_type(provider_type);
        for model in ["gpt-6.1-sol", "claude-sonnet-4.6", "grok-4.7"] {
            if provider_type == Some("github_copilot") && model == "grok-4.7" {
                continue;
            }
            let original = grok_desktop_request(model);
            let mut body = original.clone();
            apply_native_responses_request_compat(&provider, &mut body, false).unwrap();
            assert_eq!(body, original, "{provider_type:?}: {model}");
        }
    }
}

#[test]
fn native_opencode_muse_flattens_namespaces_without_xai_sanitization() {
    let mut zen = test_provider_with_type(None);
    zen.settings_config = json!({
        "auth": { "OPENAI_API_KEY": "sk-x" },
        "config": "model_provider = \"custom\"\n[model_providers.custom]\nbase_url = \"https://opencode.ai/zen/go/v1\"\nwire_api = \"responses\"\n"
    });

    let mut muse = grok_desktop_request("muse-ember-1.1-free");
    muse["presence_penalty"] = json!(1);
    apply_native_responses_request_compat(&zen, &mut muse, false).unwrap();

    // The Muse route needs namespace flattening...
    assert_eq!(muse["tools"].as_array().unwrap().len(), 2);
    assert_eq!(muse["tools"][0]["type"], "function");
    assert_eq!(muse["tools"][0]["name"], "diagnostic__ping");
    assert_eq!(muse["tools"][1]["type"], "tool_search");
    assert_eq!(muse["input"][0]["name"], "diagnostic__ping");
    assert!(muse["input"][0].get("namespace").is_none());
    // ...but must not inherit any xAI-only request rewriting.
    assert_eq!(muse["model"], "muse-ember-1.1-free");
    assert_eq!(muse["reasoning"], json!({"effort": "high"}));
    assert_eq!(muse["presence_penalty"], 1);
    assert_eq!(muse["safety_identifier"], "diagnostic");
    assert_eq!(muse["prompt_cache_retention"], "24h");
    assert_eq!(muse["tools"][0]["external_web_access"], false);
    assert!(muse["tools"][0]["parameters"].get("anyOf").is_some());

    // DeepSeek on the same route already preserves namespace calls natively.
    let deepseek = grok_desktop_request("deepseek-v4.1-flash");
    let mut deepseek_after = deepseek.clone();
    apply_native_responses_request_compat(&zen, &mut deepseek_after, false).unwrap();
    assert_eq!(deepseek_after, deepseek);
}

#[test]
fn direct_xai_model_fallback_and_stack_preservation_are_unchanged() {
    let mut xai = test_provider_with_type(Some("xai_oauth"));
    xai.settings_config = json!({"config": "model = \"grok-4.5\""});
    for keep_resolved_model in [false, true] {
        let mut body = grok_desktop_request("gpt-subagent");
        body["presence_penalty"] = json!(1);
        apply_native_responses_request_compat(&xai, &mut body, keep_resolved_model).unwrap();
        assert_eq!(body["tools"][0]["type"], "function");
        if keep_resolved_model {
            assert_eq!(body["model"], "gpt-subagent");
            assert_eq!(body["presence_penalty"], 1);
        } else {
            assert_eq!(body["model"], "grok-4.5");
            assert!(body.get("presence_penalty").is_none());
        }
    }
}

#[test]
fn copilot_grok_namespace_collisions_keep_the_existing_error() {
    let copilot = test_provider_with_type(Some("github_copilot"));
    let mut body = grok_desktop_request("grok-4.7");
    body["tools"].as_array_mut().unwrap().push(json!({
        "type": "function", "name": "diagnostic__ping",
        "parameters": {"type": "object", "properties": {}}
    }));
    let original = body.clone();
    let error = apply_native_responses_request_compat(&copilot, &mut body, false).unwrap_err();
    assert!(matches!(error, ProxyError::TransformError(message) if message.contains("collides")));
    assert_eq!(body, original);
}

#[test]
fn codex_failover_model_mapping_skips_standalone_endpoints() {
    assert!(!maps_codex_failover_model(
        false,
        &AppType::Codex,
        "/responses"
    ));
    for endpoint in ["/responses", "/responses/compact", "/chat/completions"] {
        assert!(
            maps_codex_failover_model(true, &AppType::Codex, endpoint),
            "{endpoint}"
        );
    }
    for endpoint in [
        "/images/generations",
        "/images/edits",
        "/images/generations?client_version=0.145.0",
        "/alpha/search",
    ] {
        assert!(
            !maps_codex_failover_model(true, &AppType::Codex, endpoint),
            "{endpoint}"
        );
    }
    assert!(!maps_codex_failover_model(
        true,
        &AppType::GrokBuild,
        "/responses"
    ));
}

#[test]
fn chatgpt_identity_reaches_only_official_or_managed_account_upstreams() {
    let strip = |key: &str, passthrough: bool, unmanaged: bool| {
        should_strip_codex_client_fingerprint_header(key, false, passthrough, unmanaged)
    };
    for key in ["chatgpt-account-id", "x-oai-attestation", "version"] {
        assert!(strip(key, false, true), "{key} to a third party");
        assert!(!strip(key, true, true), "{key} to the official upstream");
        assert!(
            !strip(key, false, false),
            "{key} to a managed ChatGPT account"
        );
    }
    for key in [
        "session_id",
        "originator",
        "x-codex-turn-state",
        "openai-beta",
    ] {
        assert!(!strip(key, false, true), "{key} is not account identity");
    }
}

#[test]
fn codex_copilot_metadata_selects_advertised_transport_at_forwarding_seam() {
    use super::super::providers::copilot_auth::CopilotModel;
    use super::super::providers::copilot_model_map::resolve_model_with_format;
    use crate::provider::ProviderMeta;

    let copilot = copilot_test_provider(Some("github_copilot"));
    for (metadata, endpoints, expected) in [
        (
            json!({}),
            vec!["/responses", "/chat/completions"],
            Some((CopilotProtocol::Responses, "/responses")),
        ),
        (
            json!({"apiFormat": "openai_chat"}),
            vec!["/v1/chat/completions", "/v1/responses"],
            Some((CopilotProtocol::Responses, "/v1/responses")),
        ),
        (
            json!({"apiFormat": "openai_responses"}),
            vec!["/chat/completions"],
            Some((CopilotProtocol::Chat, "/chat/completions")),
        ),
        (
            json!({"codexCopilotApiFormat": "auto"}),
            vec!["/chat/completions", "/responses"],
            Some((CopilotProtocol::Responses, "/responses")),
        ),
        (
            json!({"codexCopilotApiFormat": "auto"}),
            vec!["/v1/messages", "/v1/chat/completions"],
            Some((CopilotProtocol::Chat, "/v1/chat/completions")),
        ),
        (
            json!({"codexCopilotApiFormat": "openai_chat"}),
            vec!["/responses", "/chat/completions"],
            Some((CopilotProtocol::Chat, "/chat/completions")),
        ),
        (
            json!({"apiFormat": "openai_responses", "codexCopilotApiFormat": "openai_chat"}),
            vec!["/v1/responses", "/v1/chat/completions"],
            Some((CopilotProtocol::Chat, "/v1/chat/completions")),
        ),
        (
            json!({"codexCopilotApiFormat": "openai_responses"}),
            vec!["/chat/completions", "/responses"],
            Some((CopilotProtocol::Responses, "/responses")),
        ),
        (
            json!({"apiFormat": "openai_chat", "codexCopilotApiFormat": "openai_responses"}),
            vec!["/v1/chat/completions", "/v1/responses/"],
            Some((CopilotProtocol::Responses, "/v1/responses")),
        ),
        (
            json!({"codexCopilotApiFormat": "openai_chat"}),
            vec!["/responses"],
            None,
        ),
        (
            json!({"codexCopilotApiFormat": "openai_responses"}),
            vec!["/v1/chat/completions"],
            None,
        ),
        (
            json!({"codexCopilotApiFormat": "auto"}),
            vec!["/v1/messages"],
            None,
        ),
        (
            json!({"codexCopilotApiFormat": "openai_chat"}),
            vec!["/v1/messages"],
            None,
        ),
        (
            json!({"codexCopilotApiFormat": "openai_responses"}),
            vec![],
            None,
        ),
    ] {
        let meta: ProviderMeta = serde_json::from_value(metadata.clone()).unwrap();
        let api_format = CodexCopilotApiFormat::from_meta(Some(&meta));
        let models = [CopilotModel {
            id: "gpt-5.6".to_string(),
            name: "GPT-5.6".to_string(),
            vendor: "OpenAI".to_string(),
            model_picker_enabled: false,
            context_window: Some(400_000),
            supported_endpoints: endpoints.into_iter().map(str::to_string).collect(),
            supports_parallel_tool_calls: None,
            supports_vision: None,
            reasoning_effort: None,
            billing: None,
        }];
        let mut body = json!({"model": "GPT-5.6", "input": "Hello"});
        let resolved = resolve_model_with_format("GPT-5.6", &models, api_format);
        let result = apply_codex_copilot_model(&mut body, resolved, api_format);
        if let Some((protocol, endpoint)) = expected {
            let transport = result.unwrap();
            assert_eq!(transport.protocol, protocol, "{metadata}");
            assert_eq!(transport.endpoint, endpoint, "{metadata}");
            assert_eq!(body["model"], "gpt-5.6");
            assert_eq!(body["input"], "Hello");
            let expected_compact = if protocol == CopilotProtocol::Responses {
                "/compact"
            } else {
                ""
            };
            assert_eq!(
                rewrite_codex_endpoint_for_copilot(
                    "/v1/responses/compact?x=1",
                    &transport.endpoint
                ),
                (
                    format!("{endpoint}{expected_compact}?x=1"),
                    Some("x=1".to_string())
                ),
                "{metadata}"
            );
        } else {
            let error = result.unwrap_err();
            assert_eq!(
                RequestForwarder::categorize_proxy_error(&error, &copilot),
                ErrorCategory::Retryable,
                "{metadata}: {error}"
            );
            let ProxyError::ConfigError(message) = error else {
                panic!("expected provider ConfigError for {metadata}");
            };
            assert!(message.contains("gpt-5.6"), "{message}");
            assert!(message.contains("does not advertise"), "{message}");
            if api_format != CodexCopilotApiFormat::Auto {
                assert!(
                    message.contains(metadata["codexCopilotApiFormat"].as_str().unwrap()),
                    "{message}"
                );
            }
            assert_eq!(body["model"], "GPT-5.6");
        }
    }
}

#[test]
fn copilot_endpoint_rewrite_preserves_advertised_version_and_compact() {
    assert_eq!(
        rewrite_codex_endpoint_for_copilot("/v1/responses?x=1", "/responses"),
        ("/responses?x=1".to_string(), Some("x=1".to_string()))
    );
    assert_eq!(
        rewrite_codex_endpoint_for_copilot("/responses", "/v1/responses"),
        ("/v1/responses".to_string(), None)
    );
    assert_eq!(
        rewrite_codex_endpoint_for_copilot("/v1/responses/compact", "/responses"),
        ("/responses/compact".to_string(), None)
    );
}

#[test]
fn copilot_detection_via_provider_type() {
    let provider = copilot_test_provider(Some("github_copilot"));
    assert!(is_managed_copilot_request(
        &AppType::Codex,
        &provider,
        "https://copilot-api.corp.example.com"
    ));
}

#[test]
fn copilot_detection_via_base_url() {
    let ordinary = copilot_test_provider(None);
    assert!(is_managed_copilot_request(
        &AppType::Claude,
        &ordinary,
        "https://api.githubcopilot.com"
    ));
    assert!(!is_managed_copilot_request(
        &AppType::Codex,
        &ordinary,
        "https://api.githubcopilot.com"
    ));
    assert!(!is_managed_copilot_request(
        &AppType::Codex,
        &ordinary,
        "https://copilot-api.example.com"
    ));
    assert!(!is_managed_copilot_request(
        &AppType::Claude,
        &ordinary,
        "https://api.anthropic.com"
    ));
}

/// 请求路径只看 providerType 和解析后的请求 URL：旧数据的 env.ANTHROPIC_BASE_URL
/// 让 `Provider::is_github_copilot` 为真，但这里不算。
#[test]
fn copilot_request_detection_ignores_legacy_env_url() {
    let mut legacy = copilot_test_provider(None);
    legacy.settings_config =
        json!({ "env": { "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com" } });
    assert!(legacy.is_github_copilot());
    for app_type in [AppType::Claude, AppType::Codex] {
        assert!(!is_managed_copilot_request(
            &app_type,
            &legacy,
            "https://relay.example.com"
        ));
    }
}

/// 上游 fcff029c：首次发送交出正文，出错后同一家的整流器共用一份按需重建的正文（从客户端
/// 原始字节重新解析）。
#[test]
fn retry_body_prepares_one_shared_replay_without_touching_the_client_body() {
    let state = crate::proxy::server::ProxyState::for_test(Arc::new(
        crate::database::Database::memory().expect("memory db"),
    ));
    let forwarder = RequestForwarder::new(
        state.provider_router.clone(),
        0,
        state.status.clone(),
        state.current_providers.clone(),
        state.gemini_shadow.clone(),
        state.failover_manager.clone(),
        state.copilot_auth_state.clone(),
        state.codex_oauth_state.clone(),
        state.xai_oauth_state.clone(),
        String::new(),
        "session".to_string(),
        false,
        0,
        0,
        RectifierConfig::default(),
        OptimizerConfig::default(),
    );
    let provider = Provider::with_id("p".to_string(), "P".to_string(), json!({}), None);
    let original = json!({
        "model": "m",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    let body = ForwardBody::from_value(original.clone());

    let mut retry = RetryBody::new(&forwarder, &body, &provider);
    assert_eq!(*retry.get().unwrap(), original);
    retry.get().unwrap()["messages"][0]["content"] = json!("rectified");
    // 后面的整流器看得到前面的改写，而且共用一份重建（只解析一次）；客户端正文不动，
    // 下一家仍从原文准备。
    assert_eq!(retry.get().unwrap()["messages"][0]["content"], "rectified");
    assert_eq!(
        body.replay_count.load(std::sync::atomic::Ordering::Relaxed),
        1
    );
    assert_eq!(body.replay().unwrap(), original);
}

/// 上游 fcff029c：首次发送直接拿走 handler 解析好的正文（不复制），之后从原始字节重建，
/// 并带回 handler 转发前改过的 `model`（Stack 解析）。
#[test]
fn owned_attempt_moves_history_and_replay_restores_the_resolved_model() {
    let original = json!({"model": "stack-alias", "messages": [{"role":"user", "content": "x".repeat(1024 * 1024)}]});
    let bytes = Bytes::from(serde_json::to_vec(&original).unwrap());
    let mut resolved = original.clone();
    resolved["model"] = json!("upstream-model");
    let pointer = resolved["messages"][0]["content"]
        .as_str()
        .unwrap()
        .as_ptr();
    let mut replay = ForwardBody::from_parsed(resolved, bytes);
    let mut first = replay.next().unwrap();
    assert_eq!(
        first["messages"][0]["content"].as_str().unwrap().as_ptr(),
        pointer,
        "the first attempt must take the original allocation"
    );
    first["messages"][0]["content"] = json!("rewritten for the first provider");
    first["model"] = json!("provider-specific-model");
    let retried = replay.next().unwrap();
    assert_eq!(retried["model"], "upstream-model");
    assert_eq!(retried["messages"], original["messages"]);
    let mut empty = ForwardBody::from_parsed(Value::Null, Bytes::new());
    assert_eq!(empty.next().unwrap(), Value::Null);
    assert_eq!(empty.next().unwrap(), Value::Null);
}

/// `OutboundHeaderPlan` 从 `forward()` 抽出（上游 3493be84）后行为不变：托管头在客户端
/// 原位替换，客户端没发的补在末尾，追踪 / CDN 头丢掉。
#[test]
fn outbound_header_plan_rewrites_headers_in_client_order() {
    let mut headers = HeaderMap::new();
    headers.insert("host", HeaderValue::from_static("127.0.0.1:15721"));
    headers.insert("x-api-key", HeaderValue::from_static("client-key"));
    headers.insert("anthropic-beta", HeaderValue::from_static("tools-2024"));
    headers.insert("x-request-id", HeaderValue::from_static("trace"));
    headers.insert("x-custom", HeaderValue::from_static("kept"));
    let auth = [(
        http::HeaderName::from_static("x-api-key"),
        http::HeaderValue::from_static("upstream-key"),
    )];
    let built = OutboundHeaderPlan {
        upstream_host: Some("api.example.com".to_string()),
        auth_headers: &auth,
        codex_official_auth_passthrough: false,
        codex_impersonate_claude_code: false,
        codex_responses_to_anthropic: false,
        codex_responses_to_gemini_native: false,
        codex_unmanaged_upstream: false,
        force_identity_encoding: true,
        is_copilot: false,
        custom_user_agent: None,
        opencode_fallback_user_agent: None,
        anthropic_beta_value: anthropic_beta_value(&headers, true, false, false),
        should_send_anthropic_headers: true,
        copilot_auto_session_token: None,
    }
    .build(&headers);

    let names: Vec<&str> = built.keys().map(|name| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "host",
            "x-api-key",
            "anthropic-beta",
            "x-custom",
            "accept-encoding",
            "anthropic-version"
        ]
    );
    assert_eq!(built["host"], "api.example.com");
    assert_eq!(built["x-api-key"], "upstream-key");
    assert_eq!(built["anthropic-beta"], "claude-code-20250219,tools-2024");
    assert_eq!(built["accept-encoding"], "identity");
    assert_eq!(built["anthropic-version"], "2023-06-01");
}

#[test]
fn outbound_header_plan_drops_client_copilot_fingerprint_headers() {
    let mut headers = HeaderMap::new();
    headers.insert("user-agent", HeaderValue::from_static("client-ua"));
    headers.insert("editor-version", HeaderValue::from_static("client-editor"));
    headers.insert("x-custom", HeaderValue::from_static("kept"));
    let auth = [
        (
            http::HeaderName::from_static("authorization"),
            http::HeaderValue::from_static("Bearer copilot"),
        ),
        (
            http::HeaderName::from_static("editor-version"),
            http::HeaderValue::from_static("vscode/1.0"),
        ),
    ];
    let built = OutboundHeaderPlan {
        upstream_host: None,
        auth_headers: &auth,
        codex_official_auth_passthrough: false,
        codex_impersonate_claude_code: false,
        codex_responses_to_anthropic: false,
        codex_responses_to_gemini_native: false,
        codex_unmanaged_upstream: false,
        force_identity_encoding: false,
        is_copilot: true,
        custom_user_agent: None,
        opencode_fallback_user_agent: None,
        anthropic_beta_value: None,
        should_send_anthropic_headers: false,
        copilot_auto_session_token: None,
    }
    .build(&headers);

    assert!(built.get("user-agent").is_none());
    assert_eq!(built["x-custom"], "kept");
    assert_eq!(built["authorization"], "Bearer copilot");
    let editor: Vec<_> = built.get_all("editor-version").iter().collect();
    assert_eq!(editor, ["vscode/1.0"]);
    assert!(built.get("anthropic-version").is_none());
}

/// 上游 03a0f966：Claude 转 OpenAI / Gemini 格式时不把 Anthropic 专有头发给非 Anthropic
/// 上游——客户端的 `anthropic-beta` / `anthropic-version` 都丢掉，也不补默认值。
#[test]
fn outbound_header_plan_drops_anthropic_headers_for_non_anthropic_formats() {
    let mut headers = HeaderMap::new();
    headers.insert("anthropic-beta", HeaderValue::from_static("tools-2024"));
    headers.insert("anthropic-version", HeaderValue::from_static("2023-01-01"));
    headers.insert("x-custom", HeaderValue::from_static("kept"));
    let auth = [(
        http::HeaderName::from_static("authorization"),
        http::HeaderValue::from_static("Bearer upstream"),
    )];
    let plan = |send_anthropic: bool| OutboundHeaderPlan {
        upstream_host: None,
        auth_headers: &auth,
        codex_official_auth_passthrough: false,
        codex_impersonate_claude_code: false,
        codex_responses_to_anthropic: false,
        codex_responses_to_gemini_native: false,
        codex_unmanaged_upstream: false,
        force_identity_encoding: true,
        is_copilot: false,
        custom_user_agent: None,
        opencode_fallback_user_agent: None,
        anthropic_beta_value: anthropic_beta_value(&headers, send_anthropic, false, false),
        should_send_anthropic_headers: send_anthropic,
        copilot_auto_session_token: None,
    };

    let openai = plan(false).build(&headers);
    assert!(openai.get("anthropic-beta").is_none());
    assert!(openai.get("anthropic-version").is_none());
    assert_eq!(openai["x-custom"], "kept");

    let anthropic = plan(true).build(&headers);
    assert_eq!(
        anthropic["anthropic-beta"],
        "claude-code-20250219,tools-2024"
    );
    assert_eq!(anthropic["anthropic-version"], "2023-01-01");
}

#[test]
fn upstream_header_timeout_uses_first_byte_timeout_only_for_streaming() {
    use std::time::Duration;
    let ten = Duration::from_secs(10);
    let first_byte = Duration::from_millis(300);
    assert_eq!(upstream_header_timeout(ten, first_byte, true), first_byte);
    assert_eq!(upstream_header_timeout(ten, first_byte, false), ten);
    // 首包超时为 0：流式沿用非流式超时；非流式超时为 0：默认 600 秒
    assert_eq!(upstream_header_timeout(ten, Duration::ZERO, true), ten);
    assert_eq!(
        upstream_header_timeout(Duration::ZERO, Duration::ZERO, true),
        Duration::from_secs(600)
    );
    assert_eq!(
        upstream_header_timeout(Duration::ZERO, first_byte, false),
        Duration::from_secs(600)
    );
}

/// 流式请求在 hyper 路径上必须用 `streaming_first_byte_timeout` 等响应头，
/// 不能沿用非流式超时：否则 Claude 供应商会卡到 10 分钟才触发故障转移。
/// （上游 43a825fc 的同名用例经 `send_upstream` 驱动；Web 的 forwarder 测试没有构造
/// `RequestForwarder` 的夹具，这里用 `send_upstream` 里同一个超时值直接驱动 hyper 路径。）
#[tokio::test]
async fn streaming_header_wait_uses_first_byte_timeout_on_hyper_path() {
    use std::time::Duration;
    // 接受连接、读完请求后一直不写响应头，直到客户端超时断开。
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            // 不写响应头，并且保持连接超过非流式超时，确保「拿不到响应头」时只能由
            // 首包超时结束，而不是服务端主动断开。有界等待后退出。
            std::thread::sleep(Duration::from_secs(15));
        }
    });

    let header_timeout =
        upstream_header_timeout(Duration::from_secs(10), Duration::from_millis(300), true);
    let started = std::time::Instant::now();
    let error = tokio::time::timeout(
        Duration::from_secs(12),
        crate::proxy::hyper_client::send_request(
            format!("http://{addr}/v1/messages").parse().unwrap(),
            http::Method::POST,
            http::HeaderMap::new(),
            http::Extensions::new(),
            b"{}".to_vec(),
            header_timeout,
            None,
        ),
    )
    .await
    .expect("send_request must not hang")
    .err()
    .expect("stalled upstream must time out");
    assert!(
        matches!(error, ProxyError::Timeout(_)),
        "expected timeout, got {error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "streaming header wait should use the 300ms first-byte timeout, took {:?}",
        started.elapsed()
    );
    // 不 join：服务端连接可能仍被客户端连接池保活，有界等待结束后线程自行退出。
    drop(server);
}

fn timeout_test_forwarder(
    non_streaming_timeout_secs: u64,
    streaming_first_byte_timeout_secs: u64,
) -> RequestForwarder {
    let state = crate::proxy::server::ProxyState::for_test(Arc::new(
        crate::database::Database::memory().expect("memory db"),
    ));
    RequestForwarder::new(
        state.provider_router.clone(),
        non_streaming_timeout_secs,
        state.status.clone(),
        state.current_providers.clone(),
        state.gemini_shadow.clone(),
        state.failover_manager.clone(),
        state.copilot_auth_state.clone(),
        state.codex_oauth_state.clone(),
        state.xai_oauth_state.clone(),
        String::new(),
        "session".to_string(),
        false,
        streaming_first_byte_timeout_secs,
        0,
        RectifierConfig::default(),
        OptimizerConfig::default(),
    )
}

// 上游 b642ef06：成功只看响应头不够，非流式先读完 body、流式先等到首包，读失败回到重试循环。
#[tokio::test]
async fn non_streaming_success_is_buffered_before_marking_provider_successful() {
    let forwarder = timeout_test_forwarder(1, 1);
    let response = ProxyResponse::streamed(
        http::StatusCode::OK,
        HeaderMap::new(),
        futures::stream::once(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            Ok::<Bytes, std::io::Error>(Bytes::from_static(b"{\"ok\":true}"))
        }),
    );

    let prepared = forwarder
        .prepare_success_response_for_failover(response, false, None)
        .await
        .expect("response should be buffered");

    assert!(matches!(prepared, ProxyResponse::Buffered { .. }));
    assert_eq!(
        prepared.bytes_with_limit(usize::MAX).await.unwrap(),
        Bytes::from_static(b"{\"ok\":true}")
    );
}

#[tokio::test]
async fn non_streaming_body_read_error_is_retryable_before_success_record() {
    let forwarder = timeout_test_forwarder(1, 1);
    let response = ProxyResponse::streamed(
        http::StatusCode::OK,
        HeaderMap::new(),
        futures::stream::once(async {
            Err::<Bytes, std::io::Error>(std::io::Error::other("body boom"))
        }),
    );

    let err = match forwarder
        .prepare_success_response_for_failover(response, false, None)
        .await
    {
        Ok(_) => panic!("body read errors should fail the attempt"),
        Err(err) => err,
    };

    assert!(matches!(err, ProxyError::ForwardFailed(_)));
}

#[tokio::test]
async fn streaming_success_primes_first_chunk_and_replays_it() {
    let forwarder = timeout_test_forwarder(1, 1);
    let response = ProxyResponse::streamed(
        http::StatusCode::OK,
        HeaderMap::new(),
        futures::stream::iter(vec![
            Ok::<Bytes, std::io::Error>(Bytes::from_static(b"first")),
            Ok::<Bytes, std::io::Error>(Bytes::from_static(b"second")),
        ]),
    );

    let prepared = forwarder
        .prepare_success_response_for_failover(response, true, None)
        .await
        .expect("stream should be primed");

    assert_eq!(
        prepared.bytes_with_limit(usize::MAX).await.unwrap(),
        Bytes::from_static(b"firstsecond")
    );
}

#[tokio::test]
async fn streaming_first_chunk_error_is_retryable_before_success_record() {
    let forwarder = timeout_test_forwarder(1, 1);
    let response = ProxyResponse::streamed(
        http::StatusCode::OK,
        HeaderMap::new(),
        futures::stream::once(async {
            Err::<Bytes, std::io::Error>(std::io::Error::other("first chunk boom"))
        }),
    );

    let err = match forwarder
        .prepare_success_response_for_failover(response, true, None)
        .await
    {
        Ok(_) => panic!("first chunk errors should fail the attempt"),
        Err(err) => err,
    };

    assert!(matches!(err, ProxyError::ForwardFailed(_)));
}

#[tokio::test(start_paused = true)]
async fn responses_stream_start_deadline_is_absolute_across_lifecycle_events() {
    use std::time::Duration;
    let forwarder = timeout_test_forwarder(1, 1);
    let response = ProxyResponse::streamed(
        http::StatusCode::OK,
        HeaderMap::new(),
        async_stream::stream! {
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_millis(400)).await;
                yield Ok::<Bytes, std::io::Error>(Bytes::from_static(
                    b"event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\"}}\n\n",
                ));
            }
        },
    );

    let started = tokio::time::Instant::now();
    let error = match forwarder.validate_responses_stream_start(response).await {
        Ok(_) => panic!("lifecycle events must not keep resetting the priming deadline"),
        Err(error) => error,
    };

    assert!(
        matches!(error, ProxyError::Timeout(_)),
        "expected priming timeout, got {error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_millis(1100),
        "priming deadline should expire once after one second, elapsed {:?}",
        started.elapsed()
    );
}

/// 上游 1a0e8c7a：非 2xx 的错误体按 content-encoding 解压后再取文本，压缩过的限流 / 鉴权
/// 详情不再因非 UTF-8 被丢掉；不支持的编码退回原始字节。
#[tokio::test]
async fn upstream_error_decodes_compressed_error_body() {
    let payload = br#"{"error":{"type":"rate_limit_error","message":"slow down"}}"#;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut encoder, payload).unwrap();
    let compressed = encoder.finish().unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("content-encoding", HeaderValue::from_static("gzip"));

    let error = upstream_error(
        ProxyResponse::buffered(
            http::StatusCode::TOO_MANY_REQUESTS,
            headers,
            Bytes::from(compressed),
        ),
        None,
    )
    .await
    .unwrap();
    match error {
        ProxyError::UpstreamError { status, body } => {
            assert_eq!(status, 429);
            assert_eq!(body.as_deref().map(str::as_bytes), Some(&payload[..]));
        }
        other => panic!("expected upstream error, got {other:?}"),
    }

    let mut headers = HeaderMap::new();
    headers.insert("content-encoding", HeaderValue::from_static("snappy"));
    let error = upstream_error(
        ProxyResponse::buffered(
            http::StatusCode::BAD_REQUEST,
            headers,
            Bytes::from_static(b"plain"),
        ),
        None,
    )
    .await
    .unwrap();
    assert!(matches!(
        error,
        ProxyError::UpstreamError { status: 400, body: Some(ref body) } if body == "plain"
    ));
}

/// 没有总截止时间时，错误体卡住最多等 10 秒，按状态码报错、不带正文，好尽快换下一家。
#[tokio::test(start_paused = true)]
async fn stalled_error_body_without_auto_deadline_keeps_status() {
    let stalled = ProxyResponse::streamed(
        http::StatusCode::SERVICE_UNAVAILABLE,
        HeaderMap::new(),
        futures::stream::pending::<Result<Bytes, std::io::Error>>(),
    );
    let err = tokio::time::timeout(
        std::time::Duration::from_secs(11),
        upstream_error(stalled, None),
    )
    .await
    .expect("error details must not block failover")
    .unwrap();
    assert!(matches!(
        err,
        ProxyError::UpstreamError {
            status: 503,
            body: None
        }
    ));
}

/// 上游 #10171：Copilot Auto 读错误体也受总截止时间约束，错误体卡住时按超时返回。
#[tokio::test]
async fn upstream_error_respects_auto_deadline_on_stalled_body() {
    let stalled = ProxyResponse::streamed(
        http::StatusCode::UNAUTHORIZED,
        HeaderMap::new(),
        futures::stream::pending::<Result<Bytes, std::io::Error>>(),
    );
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(10);
    let err = upstream_error(stalled, Some(deadline))
        .await
        .expect_err("stalled error body must time out at deadline");
    assert!(matches!(err, ProxyError::Timeout(_)), "{err:?}");
}

#[test]
fn rejected_optional_sampling_param_filters_errors() {
    for (status, body, expected) in [
        (
            400,
            Some(
                json!({"error": {"type": "invalid_request_error", "param": "temperature", "message": "Unsupported parameter: temperature"}})
                    .to_string(),
            ),
            Some("temperature"),
        ),
        (
            422,
            Some(json!({"error": {"param": "top_p", "code": "unsupported_parameter"}}).to_string()),
            Some("top_p"),
        ),
        (
            500,
            Some(
                json!({"error": {"param": "temperature", "message": "Unsupported parameter: temperature"}})
                    .to_string(),
            ),
            None,
        ),
        (
            400,
            Some(
                json!({"error": {"param": "max_tokens", "message": "Unsupported parameter: max_tokens"}})
                    .to_string(),
            ),
            None,
        ),
        (
            400,
            Some(
                json!({"error": {"param": "temperature", "code": "invalid_value", "message": "temperature must be <= 1.0"}})
                    .to_string(),
            ),
            None,
        ),
        (
            400,
            Some(
                json!({"error": {"param": "temperature", "code": "unsupported_value", "message": "'temperature' does not support 0.2 with this model"}})
                    .to_string(),
            ),
            None,
        ),
        (
            400,
            Some(
                json!({"error": {"param": "temperature", "message": "Unsupported parameter value: temperature must be between 0 and 1"}})
                    .to_string(),
            ),
            None,
        ),
        (
            400,
            Some(
                json!({"error": {"param": "temperature", "message": "The temperature parameter is not supported with value 0.2; only 1 is allowed."}})
                    .to_string(),
            ),
            None,
        ),
        (
            400,
            Some(format!(
                r#"{{"error":{{"param":"temperature","message":"Unsupported parameter: temperature"}},"pad":"{}"}}"#,
                "x".repeat(65 * 1024)
            )),
            None,
        ),
        (400, Some("bad gateway".to_string()), None),
        (400, None, None),
    ] {
        assert_eq!(
            rejected_optional_sampling_param(status, body.as_deref()),
            expected,
            "status={status} body={body:?}"
        );
    }
}

/// 按顺序回放 `(状态码, JSON)` 的 Responses 上游（用完后重复最后一个），记下收到的请求体。
async fn scripted_responses_upstream(
    replies: Vec<(u16, Value)>,
) -> (
    Provider,
    Arc<tokio::sync::Mutex<Vec<Value>>>,
    tokio::task::JoinHandle<()>,
) {
    let requests = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let seen = requests.clone();
    let replies = Arc::new(replies);
    let router = axum::Router::new().fallback(move |body: axum::body::Bytes| {
        let seen = seen.clone();
        let replies = replies.clone();
        async move {
            let mut seen = seen.lock().await;
            seen.push(serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null));
            let (status, reply) = replies[(seen.len() - 1).min(replies.len() - 1)].clone();
            (
                http::StatusCode::from_u16(status).unwrap(),
                [(http::header::CONTENT_TYPE, "application/json")],
                reply.to_string(),
            )
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let mut provider = Provider::with_id(
        "p-responses".to_string(),
        "p-responses".to_string(),
        json!({"env": {
            "ANTHROPIC_BASE_URL": format!("http://{address}"),
            "ANTHROPIC_AUTH_TOKEN": "test-key"
        }}),
        None,
    );
    provider.meta = Some(crate::provider::ProviderMeta {
        api_format: Some("openai_responses".to_string()),
        ..Default::default()
    });
    (provider, requests, task)
}

async fn forward_claude_responses(
    provider: Provider,
    body: Value,
) -> Result<ForwardResult, ForwardError> {
    forward_to_scripted(&AppType::Claude, "/v1/messages", provider, body).await
}

async fn forward_to_scripted(
    app_type: &AppType,
    endpoint: &str,
    provider: Provider,
    body: Value,
) -> Result<ForwardResult, ForwardError> {
    let state = crate::proxy::server::ProxyState::for_test(Arc::new(
        crate::database::Database::memory().expect("memory db"),
    ));
    let forwarder = RequestForwarder::new(
        state.provider_router.clone(),
        5,
        state.status.clone(),
        state.current_providers.clone(),
        state.gemini_shadow.clone(),
        state.failover_manager.clone(),
        state.copilot_auth_state.clone(),
        state.codex_oauth_state.clone(),
        state.xai_oauth_state.clone(),
        "p-responses".to_string(),
        "session".to_string(),
        false,
        5,
        0,
        RectifierConfig::default(),
        OptimizerConfig::default(),
    );
    forwarder
        .forward_with_retry(
            app_type,
            endpoint,
            ForwardBody::from_value(body),
            HeaderMap::new(),
            Extensions::new(),
            vec![provider],
        )
        .await
}

const MINIMAX_DISABLED_ERROR: &str = r#"invalid params, model "MiniMax-M3.1-Flash" requires adaptive thinking; thinking.type="disabled" (including reasoning.effort=none) is not allowed (2013)"#;
const SONNET_ADAPTIVE_ERROR: &str = "claude-sonnet-5-5 requires adaptive thinking or thinking.type=between_tools; omit thinking or use one of those modes";

fn anthropic_error_reply(message: &str) -> (u16, Value) {
    (
        400,
        json!({ "type": "error", "error": { "type": "invalid_request_error", "message": message } }),
    )
}

/// 上游拒绝 `thinking: disabled`（#8887、#9671、#10460、#10446）：去掉后重试一次，其余请求体不变。
/// Claude 与 Claude Desktop 路由都走，OpenRouter 也放行。
#[tokio::test]
#[serial_test::serial]
async fn thinking_disabled_rejection_retries_without_thinking() {
    let _home = crate::mode::controller::tests::Fixture::new();
    for (app_type, openrouter, message) in [
        (AppType::Claude, false, MINIMAX_DISABLED_ERROR),
        (AppType::ClaudeDesktop, false, MINIMAX_DISABLED_ERROR),
        (
            AppType::ClaudeDesktop,
            false,
            "claude-opus-5-5 requires adaptive thinking; omit thinking or use thinking.type=adaptive and output_config.effort",
        ),
        (AppType::ClaudeDesktop, false, SONNET_ADAPTIVE_ERROR),
        (
            AppType::Claude,
            true,
            "Reasoning is mandatory for this endpoint and cannot be disabled.",
        ),
    ] {
        let (mut provider, requests, task) = scripted_responses_upstream(vec![
            anthropic_error_reply(message),
            (200, json!({ "type": "message", "content": [] })),
        ])
        .await;
        provider.meta = None;
        if openrouter {
            // OpenRouter 按地址里的 openrouter.ai 识别，放进路径里就能指向本机的假上游。
            let base = provider.settings_config["env"]["ANTHROPIC_BASE_URL"]
                .as_str()
                .unwrap()
                .to_string();
            provider.settings_config["env"]["ANTHROPIC_BASE_URL"] =
                json!(format!("{base}/openrouter.ai"));
            assert_eq!(
                ClaudeAdapter::new().provider_type(&provider),
                ProviderType::OpenRouter
            );
        }
        let result = forward_to_scripted(
            &app_type,
            "/v1/messages",
            provider,
            json!({
                "model": "claude-sonnet-5-5",
                "max_tokens": 64,
                "thinking": { "type": "disabled" },
                "messages": [{ "role": "user", "content": "hi" }]
            }),
        )
        .await
        .map_err(|error| error.error.to_string());
        assert!(result.is_ok(), "{app_type:?} {message}: {:?}", result.err());

        let requests = requests.lock().await;
        assert_eq!(requests.len(), 2, "{app_type:?} {message}");
        assert_eq!(requests[0]["thinking"]["type"], "disabled");
        let mut expected = requests[0].clone();
        expected.as_object_mut().unwrap().remove("thinking");
        assert_eq!(requests[1], expected);
        task.abort();
    }
}

#[tokio::test]
#[serial_test::serial]
async fn thinking_disabled_rejection_without_disabled_thinking_is_not_retried() {
    let _home = crate::mode::controller::tests::Fixture::new();
    let (mut provider, requests, task) =
        scripted_responses_upstream(vec![anthropic_error_reply(SONNET_ADAPTIVE_ERROR)]).await;
    provider.meta = None;
    let result = forward_claude_responses(
        provider,
        json!({
            "model": "claude-sonnet-5-5",
            "max_tokens": 64,
            "messages": [{ "role": "user", "content": "hi" }]
        }),
    )
    .await;
    assert!(result.is_err());
    assert_eq!(requests.lock().await.len(), 1);
    task.abort();
}

/// 经 LiteLLM 转发的 Bedrock 验不了别家的推理密文（#10421）：同样去掉推理条目，只重试一次。
#[tokio::test]
#[serial_test::serial]
async fn litellm_bedrock_invalid_encrypted_reasoning_is_retried_once() {
    let _home = crate::mode::controller::tests::Fixture::new();
    let rejection = (
        400,
        json!({ "error": {
            "message": "litellm.BadRequestError: BedrockException - {\"error\":{\"message\":\"invalid encrypted reasoning\",\"type\":\"invalid_request_error\",\"param\":null,\"code\":\"validation_error\"}}",
            "type": null, "param": null, "code": "400"
        } }),
    );
    let accepted = (
        200,
        json!({ "id": "r1", "object": "response", "status": "completed", "output": [] }),
    );
    let carries_reasoning = |body: &Value| {
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["type"] == "reasoning")
    };
    for (second, succeeds) in [(accepted, true), (rejection.clone(), false)] {
        let (mut provider, requests, task) =
            scripted_responses_upstream(vec![rejection.clone(), second]).await;
        let base = provider.settings_config["env"]["ANTHROPIC_BASE_URL"]
            .as_str()
            .unwrap()
            .to_string();
        provider.settings_config = json!({
            "base_url": format!("{base}/v1"),
            "auth": { "OPENAI_API_KEY": "test-key" }
        });
        let result = forward_to_scripted(
            &AppType::Codex,
            "/responses",
            provider,
            json!({
                "model": "m",
                "input": [
                    { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "hi" }] },
                    { "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "gAAAAB-foreign" },
                    { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "go" }] }
                ]
            }),
        )
        .await;
        assert_eq!(result.is_ok(), succeeds);
        let requests = requests.lock().await;
        assert_eq!(requests.len(), 2);
        assert!(carries_reasoning(&requests[0]));
        assert!(!carries_reasoning(&requests[1]));
        task.abort();
    }
}

/// 上游 #10171（#6394）：Responses 网关拒收 temperature / top_p 时，去掉该字段同路由重试一次。
#[tokio::test]
#[serial_test::serial]
async fn retries_once_without_a_rejected_optional_sampling_param() {
    let _home = crate::mode::controller::tests::Fixture::new();
    let (provider, requests, task) = scripted_responses_upstream(vec![
        (
            400,
            json!({
                "error": {
                    "type": "invalid_request_error",
                    "param": "temperature",
                    "message": "Unsupported parameter: temperature"
                }
            }),
        ),
        (
            200,
            json!({ "id": "resp_1", "object": "response", "output": [] }),
        ),
    ])
    .await;

    let result = forward_claude_responses(
        provider,
        json!({
            "model": "claude-sonnet-4-5",
            "max_tokens": 16,
            "temperature": 0.2,
            "messages": [{ "role": "user", "content": "hi" }]
        }),
    )
    .await
    .map_err(|error| error.error.to_string());

    assert!(result.is_ok(), "{:?}", result.err());
    let requests = requests.lock().await;
    assert_eq!(
        requests.len(),
        2,
        "one retry without the rejected parameter"
    );
    assert_eq!(
        requests[0].get("temperature").and_then(Value::as_f64),
        Some(0.2)
    );
    assert!(requests[1].get("temperature").is_none(), "{}", requests[1]);
    task.abort();
}

#[tokio::test]
#[serial_test::serial]
async fn does_not_retry_when_the_optional_param_error_is_a_value_error() {
    let _home = crate::mode::controller::tests::Fixture::new();
    for (temperature, code, message) in [
        (2.0, Some("invalid_value"), "temperature must be <= 1.0"),
        (
            0.2,
            Some("unsupported_value"),
            "'temperature' does not support 0.2 with this model",
        ),
        (
            2.0,
            None,
            "Unsupported parameter value: temperature must be between 0 and 1",
        ),
    ] {
        let mut error_obj = json!({
            "type": "invalid_request_error",
            "param": "temperature",
            "message": message
        });
        if let Some(code) = code {
            error_obj["code"] = json!(code);
        }
        let (provider, requests, task) =
            scripted_responses_upstream(vec![(400, json!({ "error": error_obj }))]).await;

        let error = forward_claude_responses(
            provider,
            json!({
                "model": "claude-sonnet-4-5",
                "max_tokens": 16,
                "temperature": temperature,
                "messages": [{ "role": "user", "content": "hi" }]
            }),
        )
        .await
        .err()
        .expect("value errors must be surfaced without retry");

        assert!(
            matches!(error.error, ProxyError::UpstreamError { status: 400, .. }),
            "{code:?}: {:?}",
            error.error
        );
        assert_eq!(requests.lock().await.len(), 1, "{code:?}");
        task.abort();
    }
}

/// 把一条 Codex 请求发给原生 Responses 第三方，返回上游收到的请求体。
async fn send_codex_to_native_third_party(endpoint: &str, body: Value) -> Value {
    let (mut provider, requests, task) = scripted_responses_upstream(vec![(
        200,
        json!({ "id": "r1", "object": "response", "status": "completed", "output": [] }),
    )])
    .await;
    let base = provider.settings_config["env"]["ANTHROPIC_BASE_URL"]
        .as_str()
        .unwrap()
        .to_string();
    provider.settings_config = json!({
        "base_url": format!("{base}/v1"),
        "auth": { "OPENAI_API_KEY": "test-key" }
    });
    let result = forward_to_scripted(&AppType::Codex, endpoint, provider, body).await;
    assert!(result.is_ok(), "{endpoint}");
    let requests = requests.lock().await;
    assert_eq!(requests.len(), 1, "{endpoint}");
    task.abort();
    requests[0].clone()
}

/// Chat / Anthropic 转换合成的推理 id（`rs_resp_…`）别家查不到，会报 400 / 404（#10613）：
/// 发往原生 Responses 第三方前去掉。上游自己签发的 id 原样发。
#[tokio::test]
#[serial_test::serial]
async fn native_third_party_strips_converted_reasoning_ids() {
    let _home = crate::mode::controller::tests::Fixture::new();
    let request = json!({
        "model": "m",
        "store": false,
        "input": [
            {
                "type": "reasoning",
                "id": "rs_resp_deepseek_0",
                "summary": [{ "type": "summary_text", "text": "kept summary" }],
                "content": [{ "type": "reasoning_text", "text": "kept reasoning" }],
                "encrypted_content": null
            },
            {
                "type": "function_call",
                "id": "fc_call_1",
                "call_id": "call_1",
                "name": "exec_command",
                "arguments": "{}"
            },
            {
                "type": "function_call_output",
                "id": "fco_output_1",
                "call_id": "call_1",
                "output": "ok"
            },
            {
                "type": "reasoning",
                "id": "070fee_rs",
                "summary": [],
                "content": [{ "type": "reasoning_text", "text": "native reasoning" }]
            },
            {
                "type": "reasoning",
                "id": "rs_encrypted_1",
                "summary": [],
                "encrypted_content": "gAAAA-upstream-state"
            }
        ]
    });
    let mut expected = request["input"].clone();
    expected[0].as_object_mut().unwrap().remove("id");

    let seen = send_codex_to_native_third_party("/responses", request).await;
    assert_eq!(seen["input"], expected);
}

/// Codex 本地压缩固定带 `tools: []` + `tool_choice: "auto"`，严格的第三方会拒绝
/// （#10850）：发往第三方前去掉；带工具的普通回合原样转发。
#[tokio::test]
#[serial_test::serial]
async fn native_third_party_local_compaction_omits_tool_choice_without_tools() {
    let _home = crate::mode::controller::tests::Fixture::new();
    let request = |tools: Value| {
        json!({
            "model": "m",
            "input": [{ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "hi" }] }],
            "tools": tools,
            "tool_choice": "auto",
            "parallel_tool_calls": false
        })
    };
    for endpoint in ["/responses", "/v1/responses"] {
        let mut expected = request(json!([]));
        let obj = expected.as_object_mut().unwrap();
        obj.remove("tool_choice");
        obj.remove("parallel_tool_calls");
        let seen = send_codex_to_native_third_party(endpoint, request(json!([]))).await;
        assert_eq!(seen, expected, "{endpoint}");

        let with_tools = request(json!([{ "type": "function", "name": "shell" }]));
        let seen = send_codex_to_native_third_party(endpoint, with_tools.clone()).await;
        assert_eq!(seen, with_tools, "{endpoint}");
    }
}

/// Claude Code 转 Responses（#10930）：DeepSeek 类网关签发的推理条目带着思考原文，会话中途
/// 换到 OpenAI 时报「array too long」，同样去掉推理条目重试一次；历史里没有原文就不重试。
#[tokio::test]
#[serial_test::serial]
async fn claude_responses_replay_with_plaintext_reasoning_is_retried_once() {
    use crate::proxy::providers::reasoning_bridge::encode_openai_reasoning_item;

    let _home = crate::mode::controller::tests::Fixture::new();
    let content = json!([{ "type": "reasoning_text", "text": "Need to call lookup." }]);
    let cases = [
        (
            json!({ "type": "reasoning", "id": "rs_1", "summary": [],
                "encrypted_content": "uuid-placeholder", "content": content }),
            true,
        ),
        (
            json!({ "type": "reasoning", "id": "rs_1", "summary": [], "content": content }),
            true,
        ),
        (
            json!({ "type": "reasoning", "id": "rs_1", "summary": [],
                "encrypted_content": "gAAAA" }),
            false,
        ),
    ];
    for (item, retried) in cases {
        let request = json!({
            "model": "gpt-6.1-sol",
            "max_tokens": 64,
            "stream": false,
            "messages": [
                { "role": "user", "content": "hi" },
                { "role": "assistant", "content": [
                    { "type": "thinking", "thinking": "Need to call lookup.",
                      "signature": encode_openai_reasoning_item(&item).unwrap() },
                    { "type": "tool_use", "id": "c1", "name": "lookup", "input": {} }
                ] },
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "c1", "content": "ok" }
                ] }
            ]
        });
        let (provider, requests, task) = scripted_responses_upstream(vec![
            (
                400,
                json!({ "error": { "type": "invalid_request_error", "code": "array_above_max_length",
                    "message": "Invalid 'input[1].content': array too long. Expected an array with maximum length 0, but got an array with length 1 instead." } }),
            ),
            (
                200,
                json!({ "id": "resp_1", "object": "response", "output": [] }),
            ),
        ])
        .await;
        let result = forward_claude_responses(provider, request).await;

        assert_eq!(result.is_ok(), retried, "{item}");
        let requests = requests.lock().await;
        assert_eq!(requests.len(), if retried { 2 } else { 1 }, "{item}");
        assert_eq!(requests[0]["input"][1], item);
        if retried {
            let input = requests[1]["input"].as_array().unwrap();
            assert!(input.iter().all(|entry| entry["type"] != "reasoning"));
            assert_eq!(input[1]["type"], "function_call");
        }
        task.abort();
    }
}

/// Claude Desktop 的请求应用供应商的 body 覆写，直连卡也一样（#10358）。
#[tokio::test]
#[serial_test::serial]
async fn claude_desktop_requests_apply_local_body_overrides() {
    use crate::provider::{ClaudeDesktopMode, ClaudeDesktopModelRoute, LocalProxyRequestOverrides};

    let _home = crate::mode::controller::tests::Fixture::new();
    for (mode, upstream_model) in [
        (ClaudeDesktopMode::Proxy, "kimi-k2"),
        (ClaudeDesktopMode::Direct, "claude-sonnet-5"),
    ] {
        let (mut provider, requests, task) = scripted_responses_upstream(vec![(
            200,
            json!({
                "id": "msg_1", "type": "message", "role": "assistant",
                "content": [{ "type": "text", "text": "ok" }],
                "usage": { "input_tokens": 1, "output_tokens": 1 }
            }),
        )])
        .await;
        provider.meta = Some(crate::provider::ProviderMeta {
            claude_desktop_mode: Some(mode),
            claude_desktop_model_routes: [(
                "claude-sonnet-5".to_string(),
                ClaudeDesktopModelRoute {
                    model: upstream_model.to_string(),
                    label_override: None,
                    supports_1m: None,
                },
            )]
            .into_iter()
            .collect(),
            local_proxy_request_overrides: Some(LocalProxyRequestOverrides {
                headers: Default::default(),
                body: Some(json!({ "temperature": 1, "top_p": 0.95 })),
            }),
            ..Default::default()
        });

        forward_to_scripted(
            &AppType::ClaudeDesktop,
            "/v1/messages",
            provider,
            json!({
                "model": "claude-sonnet-5",
                "max_tokens": 16,
                "temperature": 0.3,
                "messages": [{ "role": "user", "content": "hi" }]
            }),
        )
        .await
        .map_err(|e| e.error)
        .expect("sent");

        let requests = requests.lock().await;
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["model"], upstream_model);
        assert_eq!(requests[0]["temperature"], 1);
        assert_eq!(requests[0]["top_p"], 0.95);
        task.abort();
    }
}

/// 起一个只回固定状态码的 Anthropic 上游，返回它的 Claude 供应商与收到的请求数。
async fn claude_status_upstream(
    id: &str,
    status: http::StatusCode,
) -> (
    Provider,
    Arc<std::sync::atomic::AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = hits.clone();
    let router = axum::Router::new().fallback(move || {
        let counter = counter.clone();
        async move {
            counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            (
                status,
                [(http::header::CONTENT_TYPE, "application/json")],
                r#"{"id":"m","type":"message","role":"assistant","content":[{"type":"text","text":"ok"}],"usage":{"input_tokens":1,"output_tokens":1}}"#,
            )
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let provider = Provider::with_id(
        id.to_string(),
        id.to_string(),
        json!({"env": {
            "ANTHROPIC_BASE_URL": format!("http://{address}"),
            "ANTHROPIC_AUTH_TOKEN": "test-key"
        }}),
        None,
    );
    (provider, hits, task)
}

/// 上游 206125b4e：`active_connections` 从进入转发起加一，成功时 guard 随响应交给调用方
/// （流式响应要等 body 读完），响应丢掉才减回；失败时随返回值归还。上游 fcff029c：普通失败
/// 只在换到下一家时才从原始字节重建一次正文，没有下一家就不重建。
#[tokio::test]
#[serial_test::serial]
async fn active_connection_guard_follows_the_response_and_failures_replay_only_for_failover() {
    let _home = crate::mode::controller::tests::Fixture::new();
    for failover in [false, true] {
        let (failed, failed_hits, failed_task) =
            claude_status_upstream("p1", http::StatusCode::BAD_GATEWAY).await;
        let (healthy, healthy_hits, healthy_task) =
            claude_status_upstream("p2", http::StatusCode::OK).await;
        let state = crate::proxy::server::ProxyState::for_test(Arc::new(
            crate::database::Database::memory().expect("memory db"),
        ));
        let forwarder = RequestForwarder::new(
            state.provider_router.clone(),
            5,
            state.status.clone(),
            state.current_providers.clone(),
            state.gemini_shadow.clone(),
            state.failover_manager.clone(),
            state.copilot_auth_state.clone(),
            state.codex_oauth_state.clone(),
            state.xai_oauth_state.clone(),
            "p1".to_string(),
            "session".to_string(),
            false,
            5,
            0,
            RectifierConfig::default(),
            OptimizerConfig::default(),
        );
        let mut providers = vec![failed];
        if failover {
            providers.push(healthy);
        }
        let body = ForwardBody::from_value(json!({
            "model": "claude-test",
            "max_tokens": 16,
            "messages": [{"role": "user", "content": "x".repeat(64 * 1024)}]
        }));
        let replay_count = body.replay_count.clone();

        let result = forwarder
            .forward_with_retry(
                &AppType::Claude,
                "/v1/messages",
                body,
                HeaderMap::new(),
                Extensions::new(),
                providers,
            )
            .await;

        assert_eq!(result.is_ok(), failover);
        assert_eq!(
            replay_count.load(std::sync::atomic::Ordering::Relaxed),
            usize::from(failover),
            "failover={failover}"
        );
        assert_eq!(failed_hits.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(
            healthy_hits.load(std::sync::atomic::Ordering::Relaxed),
            usize::from(failover)
        );
        // 用户 2026-12-03 定下跟上游（f2ae9823c / c26e6ec3）：总数与失败数按客户端请求计。
        // 换到第二家才成功也只算一个请求、一次成功；只有一家且失败时算一次失败。
        {
            let status = state.status.read().await;
            assert_eq!(status.total_requests, 1, "failover={failover}");
            assert_eq!(status.success_requests, u64::from(failover));
            assert_eq!(status.failed_requests, u64::from(!failover));
            assert_eq!(
                status.success_rate,
                if failover { 100.0 } else { 0.0 },
                "failover={failover}"
            );
            assert!(status.last_request_at.is_some());
        }
        if let Ok(result) = result {
            assert!(result.connection_guard.is_some());
            assert_eq!(state.status.read().await.active_connections, 1);
            drop(result);
        }
        assert_eq!(state.status.read().await.active_connections, 0);
        failed_task.abort();
        healthy_task.abort();
    }
}

/// Stack 模型的请求不碰代理状态，也不计活动连接。
#[tokio::test]
#[serial_test::serial]
async fn stack_requests_do_not_count_active_connections() {
    let _home = crate::mode::controller::tests::Fixture::new();
    let (provider, hits, task) = claude_status_upstream("stack", http::StatusCode::OK).await;
    let state = crate::proxy::server::ProxyState::for_test(Arc::new(
        crate::database::Database::memory().expect("memory db"),
    ));
    let forwarder = RequestForwarder::new(
        state.provider_router.clone(),
        5,
        state.status.clone(),
        state.current_providers.clone(),
        state.gemini_shadow.clone(),
        state.failover_manager.clone(),
        state.copilot_auth_state.clone(),
        state.codex_oauth_state.clone(),
        state.xai_oauth_state.clone(),
        String::new(),
        "session".to_string(),
        false,
        5,
        0,
        RectifierConfig::default(),
        OptimizerConfig::default(),
    )
    .stack_request(true);
    let result = forwarder
        .forward_with_retry(
            &AppType::Claude,
            "/v1/messages",
            ForwardBody::from_value(
                json!({"model": "claude-test", "max_tokens": 16, "messages": []}),
            ),
            HeaderMap::new(),
            Extensions::new(),
            vec![provider],
        )
        .await;
    let result = match result {
        Ok(result) => result,
        Err(error) => panic!("stack request should succeed: {:?}", error.error),
    };
    assert!(result.connection_guard.is_none());
    assert_eq!(state.status.read().await.active_connections, 0);
    assert_eq!(hits.load(std::sync::atomic::Ordering::Relaxed), 1);
    task.abort();
}

/// Codex OAuth 上游 401：作废存着的 access_token，刷新一次，用原请求再发一次；换到的新 token
/// 落盘，重启后直接用。换到的新 token 也被拒时，照常把 401 交给客户端，不再刷新。
#[tokio::test]
#[serial_test::serial]
async fn codex_oauth_401_invalidates_persisted_token_and_retries_once() {
    use crate::proxy::providers::codex_oauth_auth::tests::{
        new_mock_test_manager, seed_mock_account_with_persisted_token, spawn_mock_oauth_server,
    };
    use axum::{extract::Request, response::IntoResponse, Json, Router};

    let _home = crate::test_support::TestHome::new();
    let _ = rustls::crypto::ring::default_provider().install_default();

    for always_rejected in [false, true] {
        let (oauth_url, oauth_mock, oauth_server) =
            spawn_mock_oauth_server(std::time::Duration::ZERO).await;
        let temp = tempfile::tempdir().unwrap();
        let oauth_path = temp.path().to_path_buf();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let account = seed_mock_account_with_persisted_token(
            &new_mock_test_manager(oauth_path.clone(), oauth_url.clone()),
            "fwd401",
            "rt-initial",
            Some((
                "at-stale",
                now_ms + 5 * 24 * 3_600_000,
                now_ms - 24 * 3_600_000,
            )),
        )
        .await;

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let upstream_base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = Arc::new(std::sync::Mutex::new(
            Vec::<(String, Option<String>, Bytes)>::new(),
        ));
        let upstream_app = Router::new().fallback({
            let seen = Arc::clone(&seen);
            move |req: Request| {
                let seen = Arc::clone(&seen);
                async move {
                    let (parts, body) = req.into_parts();
                    let header = |name: &str| {
                        parts
                            .headers
                            .get(name)
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_string)
                    };
                    let bearer = header("authorization").unwrap_or_default();
                    let account = header("chatgpt-account-id");
                    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
                    seen.lock().unwrap().push((bearer.clone(), account, body));
                    if always_rejected || bearer == "Bearer at-stale" {
                        http::StatusCode::UNAUTHORIZED.into_response()
                    } else {
                        Json(json!({
                            "id": "resp_1",
                            "object": "response",
                            "status": "completed",
                            "model": "gpt-5.4",
                            "output": []
                        }))
                        .into_response()
                    }
                }
            }
        });
        let upstream_server = tokio::spawn(async move {
            axum::serve(listener, upstream_app).await.unwrap();
        });

        let mut forwarder = timeout_test_forwarder(5, 5);
        forwarder.codex_oauth_state = Arc::new(RwLock::new(new_mock_test_manager(
            oauth_path.clone(),
            oauth_url.clone(),
        )));
        forwarder.test_codex_oauth_base_url = Some(upstream_base);

        let mut provider = test_provider_with_type(Some("codex_oauth"));
        provider.meta.as_mut().unwrap().auth_binding = Some(crate::provider::AuthBinding {
            source: crate::provider::AuthBindingSource::ManagedAccount,
            auth_provider: Some("codex_oauth".to_string()),
            account_id: Some(account.id.clone()),
        });
        forwarder
            .current_provider_id_at_start
            .clone_from(&provider.id);

        let result = forwarder
            .forward_with_retry(
                &AppType::Claude,
                "/v1/messages",
                ForwardBody::from_value(json!({
                    "model": "gpt-5.4",
                    "max_tokens": 64,
                    "stream": false,
                    "messages": [{"role": "user", "content": "hi"}]
                })),
                HeaderMap::new(),
                Extensions::new(),
                vec![provider],
            )
            .await;
        match result {
            Ok(result) => {
                assert!(!always_rejected);
                assert_eq!(result.response.status(), http::StatusCode::OK);
            }
            Err(failure) => {
                assert!(always_rejected, "401 后应当恢复: {:?}", failure.error);
                assert!(matches!(
                    failure.error,
                    ProxyError::UpstreamError { status: 401, .. }
                ));
            }
        }

        {
            let seen = seen.lock().unwrap();
            let sent: Vec<_> = seen
                .iter()
                .map(|(bearer, account, _)| (bearer.as_str(), account.as_deref()))
                .collect();
            assert_eq!(
                sent,
                [
                    ("Bearer at-stale", Some("ws-fwd401")),
                    ("Bearer at-rotated-1", Some("ws-fwd401")),
                ]
            );
            assert_eq!(seen[0].2, seen[1].2, "重试要用原来的请求体");
        }
        assert_eq!(oauth_mock.hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        let reloaded = new_mock_test_manager(oauth_path, oauth_url);
        assert_eq!(
            reloaded
                .get_valid_token_for_account(&account.id)
                .await
                .unwrap(),
            "at-rotated-1"
        );
        assert_eq!(oauth_mock.hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        oauth_server.abort();
        upstream_server.abort();
    }
}

/// 流式响应：guard 被移进透传流，流读完（或丢掉）时才归还。
#[tokio::test]
async fn passthrough_stream_holds_the_connection_guard_until_dropped() {
    let status = Arc::new(RwLock::new(ProxyStatus::default()));
    let guard = ActiveConnectionGuard::acquire(status.clone()).await;
    assert_eq!(status.read().await.active_connections, 1);
    let stream =
        crate::proxy::response_processor::create_logged_passthrough_stream_with_terminal_hook(
            futures::stream::iter(vec![Ok::<Bytes, std::io::Error>(Bytes::from_static(
                b"data: {}\n\n",
            ))]),
            "test",
            None,
            crate::proxy::handler_context::StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            },
            Some(guard),
            None,
        );
    futures::pin_mut!(stream);
    assert!(stream.next().await.is_some());
    assert_eq!(status.read().await.active_connections, 1);
    assert!(stream.next().await.is_none());
    drop(stream);
    assert_eq!(status.read().await.active_connections, 0);
}

/// 上游 6da092fa 的 `copilot_auto_forwarding_pairs_model_and_session_and_recovers_from_401s`。
/// Web 的 Claude 侧转发器没有接 Copilot 优化器，上游第一轮 warmup 降级（不走 Auto）这一步
/// 不适用，其余轮次与断言照上游：选模与 session token 成对发出、会话粘连、`/models` 与
/// `/auto` 与上游 401 后换令牌重来、压缩回合成功后作废会话、选到没有可用端点的模型时报错。
#[tokio::test]
async fn copilot_auto_forwarding_pairs_model_and_session_and_recovers_from_401s() {
    use crate::proxy::response_processor::create_logged_passthrough_stream_with_terminal_hook;
    use axum::{body::to_bytes, extract::Request, response::IntoResponse, Json};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let _ = rustls::crypto::ring::default_provider().install_default();

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let tokens = Arc::new(AtomicUsize::new(0));
    let server = tokio::spawn({
        let requests = requests.clone();
        let tokens = tokens.clone();
        async move {
            let app = axum::Router::new().fallback(move |request: Request| {
                let requests = requests.clone();
                let tokens = tokens.clone();
                async move {
                    let (parts, body) = request.into_parts();
                    let path = parts.uri.path();
                    let body: Value = serde_json::from_slice(&to_bytes(body, 64 * 1024).await.unwrap())
                        .unwrap_or(Value::Null);
                    let bearer = parts.headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
                    let session = parts.headers.get("copilot-session-token").and_then(|v| v.to_str().ok());
                    let expires_at = chrono::Utc::now().timestamp() + 3600;
                    requests.lock().await.push((path.to_owned(), parts.headers.clone(), body.clone()));
                    match path {
                        "/copilot_internal/v2/token" => {
                            let n = tokens.fetch_add(1, Ordering::Relaxed) + 1;
                            Json(json!({"token": format!("bearer-{n}"), "expires_at": expires_at})).into_response()
                        }
                        "/models" if bearer == "Bearer bearer-1" && parts.headers["x-github-api-version"] == "2026-08-01" =>
                            http::StatusCode::UNAUTHORIZED.into_response(),
                        "/models" => {
                            let auto_contract = parts.headers["x-github-api-version"] == "2026-08-01";
                            let mut models = vec![json!({
                                "id": "claude-haiku-4.5", "name": "Haiku", "vendor": "Anthropic",
                                "supported_endpoints": ["/v1/messages"], "model_picker_enabled": true,
                                "capabilities": { "limits": { "max_context_window_tokens": 200000 } }
                            })];
                            if auto_contract {
                                models.push(json!({"id":"kimi-k3", "name":"Kimi K3", "vendor":"Moonshot", "supported_endpoints":["/v1/messages"]}));
                                models.push(json!({"id":"embed", "name":"Embeddings", "vendor":"Example", "supported_endpoints":["/embeddings"]}));
                                models.push(json!({
                                    "id": "claude-haiku-4.6", "name": "Hidden", "vendor": "Anthropic",
                                    "supported_endpoints": ["/v1/messages"], "model_picker_enabled": false,
                                    "billing": { "auto_discount": 0 }
                                }));
                            }
                            Json(json!({"data": models})).into_response()
                        }
                        "/auto" if bearer == "Bearer bearer-2" && body["prompt"] != "unsupported" => http::StatusCode::UNAUTHORIZED.into_response(),
                        "/auto" => {
                            let count = requests.lock().await.iter().filter(|(path, _, _)| path == "/auto").count();
                            let selected = match body["prompt"].as_str() {
                                Some("unsupported") => "embed",
                                Some("after") => "kimi-k3",
                                _ => "claude-haiku-4.6",
                            };
                            Json(json!({"selected_model": selected, "session_token": format!("session-{count}"), "expires_at": expires_at})).into_response()
                        }
                        "/v1/messages" if session == Some("session-3") && body["messages"][0]["content"] == "retry" =>
                            http::StatusCode::UNAUTHORIZED.into_response(),
                        "/v1/messages" if body["stream"] == true => {
                            let text = body["messages"][0]["content"].as_str().filter(|text| *text != "empty").unwrap_or("");
                            let events = [
                                json!({"type": "message_start", "message": {"model": body["model"]}}),
                                json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}),
                                json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
                                json!({"type": "message_stop"})
                            ].map(|event| format!("data: {event}\n\n")).concat();
                            ([("content-type", "text/event-stream")], events).into_response()
                        }
                        "/v1/messages" => Json(json!({"type": "message", "content": []})).into_response(),
                        _ => http::StatusCode::NOT_FOUND.into_response(),
                    }
                }
            });
            axum::serve(listener, app).await.unwrap();
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let auth = CopilotAuthManager::with_mock_server(tmp.path().to_path_buf(), &base).await;
    let state = crate::proxy::server::ProxyState::for_test(Arc::new(
        crate::database::Database::memory().expect("memory db"),
    ));
    let mut provider = test_provider_with_type(Some("github_copilot"));
    provider.settings_config = json!({"env": {
        "ANTHROPIC_BASE_URL": base,
        "ANTHROPIC_MODEL": "copilot-fusion-auto"
    }});
    let forwarder = RequestForwarder::new(
        state.provider_router.clone(),
        5,
        state.status.clone(),
        state.current_providers.clone(),
        state.gemini_shadow.clone(),
        state.failover_manager.clone(),
        Arc::new(RwLock::new(auth)),
        state.codex_oauth_state.clone(),
        state.xai_oauth_state.clone(),
        provider.id.clone(),
        "client-session".to_string(),
        true,
        5,
        0,
        RectifierConfig::default(),
        OptimizerConfig::default(),
    );

    for (text, stream, expected_model) in [
        ("unsupported", false, "embed"),
        ("ordinary", false, "claude-haiku-4.6"),
        ("retry", false, "claude-haiku-4.6"),
        ("empty", true, "claude-haiku-4.6"),
        ("summary", true, "claude-haiku-4.6"),
        ("after", false, "kimi-k3"),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert("session-token", HeaderValue::from_static("client-alias"));
        headers.insert(
            "copilot-session-token",
            HeaderValue::from_static("client-canonical"),
        );
        let mut body = json!({"model": "claude-haiku-4-5", "max_tokens": 128, "stream": stream,
            "messages": [{"role": "user", "content": text}]});
        if stream {
            body["system"] =
                json!("You are a helpful AI assistant tasked with summarizing conversations");
        }
        let body = ForwardBody::from_value(body);
        let replay_count = body.replay_count.clone();
        let result = forwarder
            .forward_with_retry(
                &AppType::Claude,
                "/v1/messages",
                body,
                headers,
                Extensions::new(),
                vec![provider.clone()],
            )
            .await;
        if text == "unsupported" {
            assert!(
                matches!(result, Err(ref failure) if matches!(failure.error, ProxyError::ConfigError(ref msg) if msg.contains("embed")))
            );
            continue;
        }
        let result = result.unwrap_or_else(|failure| panic!("{text}: {}", failure.error));
        assert_eq!(
            replay_count.load(Ordering::Relaxed),
            usize::from(matches!(text, "ordinary" | "retry")),
            "{text}"
        );
        assert_eq!(
            result.outbound_model.as_deref(),
            Some(expected_model),
            "{text}"
        );
        if stream {
            let (response, hook) = result.response.take_success_terminal_hook();
            assert!(hook.is_some());
            let chunks: Vec<_> = create_logged_passthrough_stream_with_terminal_hook(
                response.bytes_stream(),
                "test",
                None,
                crate::proxy::handler_context::StreamingTimeoutConfig {
                    first_byte_timeout: 5,
                    idle_timeout: 5,
                },
                None,
                hook,
            )
            .collect()
            .await;
            assert!(chunks.into_iter().all(|chunk| chunk.is_ok()));
        }
    }

    let mut plain = provider.clone();
    plain.meta = None;
    plain.settings_config["env"]["ANTHROPIC_MODEL"] = json!("plain-model");
    let mut headers = HeaderMap::new();
    headers.insert("session-token", HeaderValue::from_static("hyphen"));
    headers.insert("session_token", HeaderValue::from_static("underscore"));
    forwarder
        .forward_with_retry(
            &AppType::Claude,
            "/v1/messages",
            ForwardBody::from_value(
                json!({"model":"plain-model", "messages":[{"role":"user","content":"plain"}]}),
            ),
            headers,
            Extensions::new(),
            vec![plain],
        )
        .await
        .unwrap_or_else(|failure| panic!("plain provider: {}", failure.error));

    let requests = requests.lock().await;
    let sent: Vec<_> = requests
        .iter()
        .filter(|(p, _, _)| p == "/v1/messages")
        .map(|(_, headers, _)| {
            headers
                .get("copilot-session-token")
                .map(|v| v.to_str().unwrap())
        })
        .collect();
    assert_eq!(
        sent,
        [
            Some("session-3"),
            Some("session-3"),
            Some("session-4"),
            Some("session-4"),
            Some("session-4"),
            Some("session-5"),
            None,
        ]
    );
    let (_, headers, _) = requests.last().unwrap();
    assert_eq!(headers["session-token"], "hyphen");
    assert_eq!(headers["session_token"], "underscore");
    assert_eq!(tokens.load(Ordering::Relaxed), 4);
    let paths: Vec<_> = requests.iter().map(|(path, _, _)| path.as_str()).collect();
    assert_eq!(
        &paths[..3],
        ["/copilot_internal/v2/token", "/models", "/models"]
    );
    assert_eq!(paths.iter().filter(|&&path| path == "/auto").count(), 5);
    assert!(!is_copilot_auto_messages_endpoint(
        "/v1/messages/count_tokens"
    ));
    server.abort();
}

#[test]
fn copilot_auto_prefers_responses_for_non_anthropic_models() {
    use crate::proxy::providers::copilot_model_map::CopilotProtocol;
    let protocol = |vendor: &str, endpoints: &[&str]| {
        let endpoints: Vec<String> = endpoints.iter().map(|e| e.to_string()).collect();
        copilot_auto_claude_transport(vendor, &endpoints).map(|t| t.protocol)
    };
    // Free 账号的 Auto 会话只在 /responses 上有效，两个都支持时不能选 chat。
    assert_eq!(
        protocol("Microsoft", &["/chat/completions", "/responses"]),
        Some(CopilotProtocol::Responses)
    );
    assert_eq!(
        protocol("OpenAI", &["/responses", "ws:/responses"]),
        Some(CopilotProtocol::Responses)
    );
    assert_eq!(
        protocol("Moonshot", &["/chat/completions"]),
        Some(CopilotProtocol::Chat)
    );
    assert_eq!(
        protocol("Anthropic", &["/chat/completions", "/v1/messages"]),
        Some(CopilotProtocol::Messages)
    );
    assert_eq!(protocol("Example", &["/embeddings"]), None);
}

/// pooled reqwest 路径遇上过期的系统代理：只有连接被拒才值得换客户端重试
mod stale_system_proxy_refusal {
    use super::super::send::is_stale_system_proxy_refusal;
    use std::sync::Arc;
    use std::time::Duration;

    /// 连接超时在 reqwest 里也是连接错误，但上游丢包不可达和系统代理无关，
    /// 重试只会把 failover 前的等待翻倍
    #[tokio::test]
    async fn connect_timeout_is_not_treated_as_stale_system_proxy() {
        // DNS 永不返回：连接阶段一直挂着，直到 connect_timeout
        struct HangingResolver;
        impl reqwest::dns::Resolve for HangingResolver {
            fn resolve(&self, _: reqwest::dns::Name) -> reqwest::dns::Resolving {
                Box::pin(std::future::pending())
            }
        }
        let error = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_millis(50))
            .dns_resolver(Arc::new(HangingResolver))
            .build()
            .expect("build client")
            .get("http://upstream.invalid/")
            .send()
            .await
            .expect_err("connect must time out");
        assert!(
            error.is_connect() && error.is_timeout(),
            "a connect timeout is both: {error}"
        );
        assert!(!is_stale_system_proxy_refusal(
            &error,
            "http://upstream.invalid/"
        ));

        // 连接被拒才值得换客户端重试
        let refused = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build client")
            .get("http://127.0.0.1:1/")
            .send()
            .await
            .expect_err("port 1 refuses");
        assert!(is_stale_system_proxy_refusal(
            &refused,
            "https://api.example.com/v1"
        ));
        // 本机上游走直连客户端，与系统代理无关
        assert!(!is_stale_system_proxy_refusal(
            &refused,
            "http://127.0.0.1:1/"
        ));
    }
}

/// 系统代理在应用运行期间退出时的端到端行为
///
/// 用 `0.0.0.0` 访问本机服务：它不算本机地址（本机地址走直连客户端，碰不到这个问题），
/// Unix 上连接它会落到本机，所以整个模块只在 Unix 上编译。
#[cfg(unix)]
mod system_proxy_quit {
    use super::super::RequestForwarder;
    use super::timeout_test_forwarder;
    use crate::proxy::error::ProxyError;
    use crate::proxy::http_client::test_support::{self, SystemProxyEnv};
    use crate::proxy::http_client::{self, is_loopback_url};
    use crate::proxy::hyper_client::ProxyResponse;
    use std::time::Duration;

    fn non_loopback_url(server: &str) -> String {
        let url = format!("{}/v1/messages", server.replacen("127.0.0.1", "0.0.0.0", 1));
        assert!(!is_loopback_url(&url));
        url
    }

    async fn send(
        forwarder: &RequestForwarder,
        url: &str,
        streaming: bool,
    ) -> Result<ProxyResponse, ProxyError> {
        // Web 的 send_upstream 按供应商取单独代理；这里用不带代理配置的供应商，走全局客户端
        let provider = crate::provider::Provider::with_id(
            "upstream".into(),
            "upstream".into(),
            serde_json::json!({}),
            None,
        );
        forwarder
            .send_upstream(
                url,
                &provider,
                http::HeaderMap::new(),
                &http::Extensions::new(),
                b"{}".to_vec(),
                streaming,
                false, // preserve_exact_header_case → pooled reqwest path
                None,
            )
            .await
    }

    /// 全局客户端还往旧代理端口连、立刻被拒。转发器要用按当前系统代理状态新建的
    /// 客户端重试一次，成功后替换全局客户端
    #[tokio::test]
    #[serial_test::serial]
    async fn retries_with_client_built_after_system_proxy_quit() {
        for streaming in [false, true] {
            let env = SystemProxyEnv::enter();
            let url = non_loopback_url(&test_support::spawn_ok_server());

            // 代理还在时构建的全局客户端固化了它，代理随后退出
            env.set(Some("http://127.0.0.1:1"));
            http_client::apply_proxy(None).expect("build global client while proxy is running");
            env.set(None);
            let generation = http_client::generation();

            let forwarder = timeout_test_forwarder(10, 10);
            let response = send(&forwarder, &url, streaming)
                .await
                .unwrap_or_else(|error| panic!("streaming={streaming}: {error}"));
            assert_eq!(response.status().as_u16(), 200, "streaming={streaming}");

            // 重试成功后全局客户端被替换：别的调用方也直接连得上
            assert_eq!(http_client::generation(), generation.wrapping_add(1));
            let healed = http_client::get()
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .expect("global client no longer tunnels to the quit proxy");
            assert_eq!(healed.status().as_u16(), 200);
        }
    }

    /// 重试也被拒，说明连不上与系统代理无关：如实报错，不替换全局客户端
    /// （否则一个上游挂了，别的上游的连接池也跟着遭殃）
    #[tokio::test]
    #[serial_test::serial]
    async fn keeps_global_client_when_retry_is_refused_too() {
        let _env = SystemProxyEnv::enter();
        http_client::apply_proxy(None).expect("apply system proxy");
        let generation = http_client::generation();
        let forwarder = timeout_test_forwarder(10, 10);

        // 端口 1 要 root 才能监听，连接一定被拒
        let error = send(&forwarder, "http://0.0.0.0:1/v1/messages", false)
            .await
            .err()
            .expect("upstream is down");
        assert!(
            matches!(&error, ProxyError::ForwardFailed(message) if message.starts_with("连接失败")),
            "unexpected error: {error:?}"
        );
        assert_eq!(http_client::generation(), generation);
    }

    /// 系统还配置着代理、只是代理进程没在监听：候选客户端照样跟着系统设置走代理，
    /// 不静默直连（用户可能靠代理做流量隔离），重试也被拒就如实报错
    #[tokio::test]
    #[serial_test::serial]
    async fn never_bypasses_system_proxy_that_is_still_configured() {
        let env = SystemProxyEnv::enter();
        let url = non_loopback_url(&test_support::spawn_ok_server());
        env.set(Some("http://127.0.0.1:1"));
        http_client::apply_proxy(None).expect("build global client behind the proxy");
        let generation = http_client::generation();
        let forwarder = timeout_test_forwarder(10, 10);

        let error = send(&forwarder, &url, false)
            .await
            .err()
            .expect("proxy is configured but not listening");
        assert!(
            matches!(&error, ProxyError::ForwardFailed(_)),
            "request must not bypass the configured system proxy: {error:?}"
        );
        assert_eq!(http_client::generation(), generation);
    }

    /// 用户显式配置的代理不通时不绕过它：上游直连本来能通，也不该偷偷换成直连
    #[tokio::test]
    #[serial_test::serial]
    async fn never_bypasses_explicit_proxy() {
        let _env = SystemProxyEnv::enter();
        let url = non_loopback_url(&test_support::spawn_ok_server());
        http_client::apply_proxy(Some("http://127.0.0.1:1")).expect("apply explicit proxy");
        let generation = http_client::generation();
        let forwarder = timeout_test_forwarder(10, 10);

        let error = send(&forwarder, &url, false)
            .await
            .err()
            .expect("explicit proxy is unreachable");
        assert!(
            matches!(&error, ProxyError::ForwardFailed(_)),
            "request must not bypass the explicit proxy: {error:?}"
        );
        assert_eq!(http_client::generation(), generation);
    }

    /// 全局未配置代理、但供应商配置了代理且代理不通时，同样不能触发系统代理候选重试而静默直连
    #[tokio::test]
    #[serial_test::serial]
    async fn never_bypasses_provider_proxy() {
        let _env = SystemProxyEnv::enter();
        let url = non_loopback_url(&test_support::spawn_ok_server());
        http_client::apply_proxy(None).expect("clear global proxy");
        let generation = http_client::generation();
        let forwarder = timeout_test_forwarder(10, 10);

        let mut provider = crate::provider::Provider::with_id(
            "p".into(),
            "P".into(),
            serde_json::json!({}),
            None,
        );
        provider.meta = Some(crate::provider::ProviderMeta {
            proxy_url: Some("socks5://127.0.0.1:1".into()),
            ..Default::default()
        });
        let error = forwarder
            .send_upstream(
                &url,
                &provider,
                http::HeaderMap::new(),
                &http::Extensions::new(),
                b"{}".to_vec(),
                false,
                false, // preserve_exact_header_case → pooled reqwest path
                None,
            )
            .await
            .err()
            .expect("provider proxy is unreachable");
        assert!(
            matches!(&error, ProxyError::ForwardFailed(_)),
            "request must not bypass the provider proxy: {error:?}"
        );
        assert_eq!(http_client::generation(), generation);
    }
}

/// 发往 ChatGPT 官方上游的请求体 zstd 压缩与原文重发。
mod request_compression {
    use super::super::request_compression::{accepts_zstd_request, is_compression_rejection};
    use super::*;
    use crate::proxy::content_encoding::get_content_encoding;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct Seen {
        encoding: Option<String>,
        body: Bytes,
    }

    struct Upstream {
        url: String,
        seen: Arc<Mutex<Vec<Seen>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Upstream {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl Upstream {
        fn encodings(&self) -> Vec<Option<String>> {
            let seen = self.seen.lock().unwrap();
            seen.iter().map(|seen| seen.encoding.clone()).collect()
        }
    }

    /// 按顺序回 `script` 里的响应，用完后一律回 200。
    async fn upstream(script: Vec<(u16, Value)>) -> Upstream {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let script = Arc::new(Mutex::new(VecDeque::from(script)));
        let app = {
            let seen = seen.clone();
            axum::Router::new()
                .fallback(move |headers: HeaderMap, body: Bytes| {
                    seen.lock().unwrap().push(Seen {
                        encoding: get_content_encoding(&headers),
                        body,
                    });
                    let (status, reply) = script
                        .lock()
                        .unwrap()
                        .pop_front()
                        .unwrap_or((200, json!({ "id": "r1" })));
                    async move {
                        (
                            http::StatusCode::from_u16(status).unwrap(),
                            [(http::header::CONTENT_TYPE, "application/json")],
                            reply.to_string(),
                        )
                    }
                })
                .layer(axum::extract::DefaultBodyLimit::disable())
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Upstream {
            url: format!("http://{address}/backend-api/codex/responses"),
            seen,
            task,
        }
    }

    fn forwarder(session: Option<&str>) -> RequestForwarder {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut forwarder = timeout_test_forwarder(5, 5);
        if let Some(session) = session {
            forwarder.session_id = session.to_string();
            forwarder.session_client_provided = true;
        }
        forwarder
    }

    /// 不带单独代理配置的供应商，走全局客户端。
    fn provider() -> Provider {
        Provider::with_id("upstream".into(), "upstream".into(), json!({}), None)
    }

    fn body(len: usize) -> Vec<u8> {
        let text: String = (0..)
            .map(|n: u32| format!("line {n}\n"))
            .take(len / 8)
            .collect();
        serde_json::to_vec(&json!({ "input": text })).unwrap()
    }

    async fn send_with(
        forwarder: &RequestForwarder,
        upstream: &Upstream,
        compress: bool,
        headers: HeaderMap,
        body: Vec<u8>,
    ) -> ProxyResponse {
        forwarder
            .send_maybe_compressed(
                compress,
                &upstream.url,
                &provider(),
                headers,
                &Extensions::new(),
                body,
                true,
                false,
                None,
            )
            .await
            .expect("send")
    }

    async fn send(
        forwarder: &RequestForwarder,
        upstream: &Upstream,
        body: Vec<u8>,
    ) -> ProxyResponse {
        send_with(forwarder, upstream, true, HeaderMap::new(), body).await
    }

    fn zstd() -> Option<String> {
        Some("zstd".to_string())
    }

    fn bad_request() -> (u16, Value) {
        (400, json!({ "detail": "Bad Request" }))
    }

    #[test]
    fn only_the_chatgpt_responses_endpoint_is_compressed() {
        for url in [
            "https://chatgpt.com/backend-api/codex/responses",
            "https://chatgpt.com/backend-api/codex/responses?client_version=0.179.0",
        ] {
            assert!(accepts_zstd_request(url), "{url}");
        }
        for url in [
            "https://chatgpt.com/backend-api/codex/responses/compact",
            "https://chatgpt.com/backend-api/codex/images/generations",
            "https://chatgpt.com/backend-api/codex/alpha/search",
            "https://chatgpt.com.example.com/backend-api/codex/responses",
            "https://relay.example/backend-api/codex/responses",
            "http://chatgpt.com/backend-api/codex/responses",
            "https://api.openai.com/v1/responses",
            "https://api.anthropic.com/v1/messages",
            "not a url",
        ] {
            assert!(!accepts_zstd_request(url), "{url}");
        }
    }

    #[test]
    fn compression_rejections_are_told_apart_from_request_errors() {
        for body in [
            json!({ "detail": "Bad Request" }),
            json!({ "error": { "code": "request_body_encoding_invalid", "message": "bad" } }),
            json!({ "error": { "message": "Failed to decompress request body" } }),
            json!({ "detail": "Unsupported Content-Encoding" }),
        ] {
            assert!(
                is_compression_rejection(body.to_string().as_bytes()),
                "{body}"
            );
        }
        for body in [
            json!({ "detail": "The model is not supported" }),
            json!({ "error": { "code": "invalid_encrypted_content", "message": "could not be verified" } }),
            json!({ "error": { "message": "Bad Request" } }),
            json!("Bad Request"),
        ] {
            assert!(
                !is_compression_rejection(body.to_string().as_bytes()),
                "{body}"
            );
        }
        assert!(!is_compression_rejection(b"Bad Request"));
        assert!(!is_compression_rejection(b""));
    }

    /// 两个大小分别走当前线程和阻塞线程池。
    #[tokio::test]
    #[serial_test::serial]
    async fn compressed_body_decodes_to_the_same_bytes() {
        for len in [100 * 1024, 2 * 1024 * 1024] {
            let upstream = upstream(vec![]).await;
            let plain = body(len);
            let response = send(&forwarder(None), &upstream, plain.clone()).await;

            assert_eq!(response.status(), 200);
            let seen = upstream.seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].encoding, zstd());
            assert!(seen[0].body.len() < plain.len() / 2);
            let decoded = crate::proxy::content_encoding::decompress_body("zstd", &seen[0].body)
                .unwrap()
                .unwrap();
            assert!(decoded == plain, "len={len}");
        }
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn rejected_compression_is_resent_plain_and_remembered_for_the_session() {
        for (session, rejection) in [
            ("zstd-rejected-400", bad_request()),
            ("zstd-rejected-415", (415, json!({ "detail": "x" }))),
        ] {
            let upstream = upstream(vec![rejection]).await;
            let plain = body(100 * 1024);
            let response = send(&forwarder(Some(session)), &upstream, plain.clone()).await;
            assert_eq!(response.status(), 200, "{session}");
            assert_eq!(upstream.encodings(), [zstd(), None], "{session}");
            assert!(upstream.seen.lock().unwrap()[1].body == plain, "{session}");

            // 同一会话的下一轮直接发原文，别的会话照常压
            send(&forwarder(Some(session)), &upstream, plain.clone()).await;
            let other = format!("{session}-other");
            send(&forwarder(Some(&other)), &upstream, plain).await;
            assert_eq!(upstream.encodings()[2..], [None, zstd()], "{session}");
        }
    }

    /// 原文也被拒说明问题不在压缩：把原文那次的错误交出去，下一轮照常压。
    #[tokio::test]
    #[serial_test::serial]
    async fn plain_resend_that_also_fails_keeps_compression_on() {
        let upstream = upstream(vec![bad_request(), bad_request()]).await;
        let forwarder = forwarder(Some("zstd-both-rejected"));
        let response = send(&forwarder, &upstream, body(100 * 1024)).await;
        assert_eq!(response.status(), 400);

        send(&forwarder, &upstream, body(100 * 1024)).await;
        assert_eq!(upstream.encodings(), [zstd(), None, zstd()]);
    }

    /// 普通错误不重发，正文原样留给后面的错误处理。
    #[tokio::test]
    #[serial_test::serial]
    async fn ordinary_errors_are_returned_untouched() {
        for status in [400, 401, 413, 429, 500] {
            let error = json!({ "error": { "code": "nope", "message": "try again" } });
            let upstream = upstream(vec![(status, error.clone())]).await;
            let response = send(&forwarder(None), &upstream, body(100 * 1024)).await;
            assert_eq!(upstream.encodings(), [zstd()], "{status}");
            match upstream_error(response, None).await.unwrap() {
                ProxyError::UpstreamError {
                    status: seen,
                    body: Some(body),
                } => {
                    assert_eq!(seen, status);
                    assert_eq!(body, error.to_string());
                }
                other => panic!("{status}: {other:?}"),
            }
        }
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn small_already_encoded_and_unlisted_requests_are_sent_as_is() {
        let upstream = upstream(vec![]).await;
        let forwarder = forwarder(None);
        let large = body(100 * 1024);
        let mut encoded = HeaderMap::new();
        encoded.insert(http::header::CONTENT_ENCODING, "gzip".parse().unwrap());

        send(&forwarder, &upstream, b"{}".to_vec()).await;
        send_with(&forwarder, &upstream, true, encoded, large.clone()).await;
        send_with(
            &forwarder,
            &upstream,
            false,
            HeaderMap::new(),
            large.clone(),
        )
        .await;
        // `send_upstream` 按地址判断：本机上游不在名单里
        forwarder
            .send_upstream(
                &upstream.url,
                &provider(),
                HeaderMap::new(),
                &Extensions::new(),
                large.clone(),
                true,
                false,
                None,
            )
            .await
            .expect("send");

        assert_eq!(
            upstream.encodings(),
            [None, Some("gzip".to_string()), None, None]
        );
        let seen = upstream.seen.lock().unwrap();
        assert!(seen[1..].iter().all(|seen| seen.body == large));
    }
}

#[tokio::test]
#[serial_test::serial]
async fn compaction_opaque_retry_preserves_tool_choice_removal() {
    use crate::proxy::providers::codex_compaction::{COMPACT_PROMPT, OPAQUE_COMPACTION_NOTE};

    let _home = crate::mode::controller::tests::Fixture::new();
    let (mut provider, requests, task) = scripted_responses_upstream(vec![
        (
            400,
            json!({ "error": { "message": "Invalid request Error" } }),
        ),
        (
            400,
            json!({ "error": { "message": "input.0: item type \"compaction\" is not supported" } }),
        ),
        (
            200,
            json!({ "id":"r1", "object":"response", "status":"completed", "output":[] }),
        ),
    ])
    .await;
    let base = provider.settings_config["env"]["ANTHROPIC_BASE_URL"]
        .as_str()
        .unwrap()
        .to_string();
    provider.settings_config =
        json!({"base_url":format!("{base}/v1"),"auth":{"OPENAI_API_KEY":"test-key"}});
    let mut request =
        json!({"model":"listed","tools":[{"type":"function","name":"shell"}],"store":false});
    request["input"] = json!([
        { "type": "compaction", "encrypted_content": "gAAAA-openai" },
        { "role": "user", "content": [{ "type": "input_text", "text": "hi" }] },
        { "type": "compaction_trigger" }
    ]);
    forward_to_scripted(&AppType::Codex, "/responses", provider, request)
        .await
        .map_err(|e| e.error)
        .expect("retried");
    let seen = requests.lock().await;
    task.abort();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0]["tool_choice"], "none");
    assert!(seen[1].get("tool_choice").is_none());
    assert_eq!(seen[1]["input"][0]["type"], "compaction");
    let last = &seen[2];
    assert!(last.get("tool_choice").is_none());
    assert_eq!(last["tools"], seen[0]["tools"]);
    assert_eq!(
        last["input"][0]["content"][0]["text"],
        OPAQUE_COMPACTION_NOTE
    );
    assert_eq!(last["input"][1], seen[0]["input"][1]);
    assert_eq!(last["input"][2]["content"][0]["text"], COMPACT_PROMPT);
}
