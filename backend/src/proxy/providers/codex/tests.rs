use super::*;
use crate::provider::ProviderMeta;
use regex::Regex;
use serde_json::json;
use std::sync::LazyLock;

#[test]
fn strip_private_include_markers_leaves_everything_else() {
    for (case, include, stripped, expected) in [
        (
            "strip_private_include_markers_keeps_other_markers",
            json!(["reasoning.encrypted_content", "output.encrypted_content"]),
            true,
            json!(["reasoning.encrypted_content"]),
        ),
        (
            "strip_private_include_markers_leaves_unrelated_markers_alone",
            json!(["web_search_call.action.sources"]),
            false,
            json!(["web_search_call.action.sources"]),
        ),
        // `include` should only ever hold strings; if something else shows up, the
        // private marker still goes but the unknown entry is left where it was.
        (
            "strip_private_include_markers_keeps_non_string_entries",
            json!(["output.encrypted_content", 42]),
            true,
            json!([42]),
        ),
    ] {
        let mut body = json!({ "include": include });

        assert_eq!(
            strip_codex_private_include_markers(&mut body),
            stripped,
            "{case}"
        );
        assert_eq!(body["include"], expected, "{case}");
    }
}

#[test]
fn strip_private_include_markers_removes_empty_include() {
    let mut body = json!({ "include": ["output.encrypted_content"] });

    assert!(strip_codex_private_include_markers(&mut body));
    assert!(body.get("include").is_none());
}

#[test]
fn strip_private_include_markers_ignores_shapes_it_does_not_own() {
    // Missing key.
    let mut body = json!({ "model": "m" });
    assert!(!strip_codex_private_include_markers(&mut body));

    // Not an array.
    let mut body = json!({ "include": "output.encrypted_content" });
    assert!(!strip_codex_private_include_markers(&mut body));
    assert_eq!(body["include"], json!("output.encrypted_content"));

    // Non-object body.
    let mut body = json!(["output.encrypted_content"]);
    assert!(!strip_codex_private_include_markers(&mut body));
}

#[test]
fn strip_private_include_markers_is_idempotent() {
    let mut body = json!({ "include": ["reasoning.encrypted_content"] });

    assert!(!strip_codex_private_include_markers(&mut body));
    assert!(!strip_codex_private_include_markers(&mut body));
    assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
}

#[test]
fn strip_openai_only_fields_leaves_custom_table_requests_byte_identical() {
    // 和 Codex 对自定义表发的请求一样：没有任何只发给 OpenAI 的字段，什么都不动。
    let mut body = json!({
        "model": "m",
        "include": ["reasoning.encrypted_content"],
        "input": [
            { "type": "message", "role": "user", "content": [] },
            { "type": "reasoning", "summary": [], "encrypted_content": "r" },
            { "type": "compaction", "encrypted_content": "c" },
            { "type": "context_compaction", "encrypted_content": "cc" }
        ]
    });
    let before = body.clone();

    assert!(!strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body, before);
}

#[test]
fn strip_openai_only_fields_keeps_other_stream_options() {
    let mut body = json!({
        "stream_options": { "reasoning_summary_delivery": "sequential_cutoff", "include_usage": true }
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body["stream_options"], json!({ "include_usage": true }));
}

#[test]
fn strip_openai_only_fields_keeps_compaction_ciphertext() {
    // 压缩条目的密文 Codex 对非 OpenAI 也照发，第三方压缩靠 `codex_compaction` 处理。
    let mut body = json!({
        "input": [
            {
                "type": "compaction_summary",
                "encrypted_content": "c",
                "internal_chat_message_metadata_passthrough": { "turn_id": "t" }
            },
            { "type": "web_search_call", "status": "completed", "encrypted_content": "w" }
        ]
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(
        body["input"],
        json!([
            { "type": "compaction_summary", "encrypted_content": "c" },
            { "type": "web_search_call", "status": "completed" }
        ])
    );
}

#[test]
fn strip_openai_only_fields_ignores_shapes_it_does_not_own() {
    let mut body = json!(["output.encrypted_content"]);
    assert!(!strip_codex_openai_only_request_fields(&mut body));

    // input 不是数组、条目不是对象：不动。
    let mut body = json!({ "input": "hi", "stream_options": "x" });
    assert!(!strip_codex_openai_only_request_fields(&mut body));
    let mut body = json!({ "input": ["hi", 1] });
    assert!(!strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body["input"], json!(["hi", 1]));
}

#[test]
fn strip_openai_only_fields_is_idempotent() {
    let mut body = json!({
        "include": ["output.encrypted_content"],
        "access_programs": { "cyber": "standard" },
        "input": [{ "type": "configuration_update", "reasoning": { "effort": "high" } }]
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));
    let once = body.clone();
    assert!(!strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body, once);
    // 更新条目被滤掉后，其 effort 已同步进顶层 `reasoning`（#11005）。
    assert_eq!(
        body,
        json!({ "reasoning": { "effort": "high" }, "input": [] })
    );
}

/// 删除 `configuration_update` 条目前，先把最后一条有效 effort 同步进顶层
/// `reasoning.effort`：Codex 中途切换推理档位只靠这条 input 条目表达
/// （codex-rs `ConfigurationUpdate`），顶层只承载会话起始档位，整条滤掉后
/// 第三方网关只能继续按旧档位转发（#11005）。
#[test]
fn strip_openai_only_fields_syncs_last_configuration_update_effort_to_top_level() {
    // 顶层还停在 Medium，最后一条更新是 High：同步成 High。
    let mut body = json!({
        "reasoning": { "effort": "medium" },
        "input": [
            { "type": "configuration_update", "reasoning": { "effort": "high" } },
            { "role": "user", "content": "test" }
        ]
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body["reasoning"], json!({ "effort": "high" }));
    assert_eq!(
        body["input"],
        json!([{ "role": "user", "content": "test" }])
    );
}

#[test]
fn strip_openai_only_fields_last_configuration_update_effort_wins() {
    // Medium → High → Medium：以最后一条更新为准。
    let mut body = json!({
        "reasoning": { "effort": "medium" },
        "input": [
            { "type": "configuration_update", "reasoning": { "effort": "high" } },
            { "type": "configuration_update", "reasoning": { "effort": "low" } },
            { "type": "configuration_update", "reasoning": { "effort": "medium" } }
        ]
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body["reasoning"], json!({ "effort": "medium" }));
    assert_eq!(body["input"], json!([]));
}

#[test]
fn strip_openai_only_fields_without_updates_leaves_top_level_reasoning_alone() {
    // 没有更新条目、或更新条目没带 effort：顶层一字节不动。
    let mut body = json!({
        "reasoning": { "effort": "medium", "summary": "auto" },
        "input": [
            { "type": "reasoning", "summary": [] },
            { "role": "user", "content": "test" }
        ]
    });
    let before = body.clone();

    assert!(!strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body, before);
}

#[test]
fn strip_openai_only_fields_updates_top_level_reasoning_without_touching_other_fields() {
    // 顶层没有 reasoning 对象时才新增；已有对象时保留其余字段、只改 effort。
    let mut body = json!({
        "input": [{ "type": "configuration_update", "reasoning": { "effort": "high" } }]
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(body["reasoning"], json!({ "effort": "high" }));
    assert_eq!(body["input"], json!([]));

    let mut body = json!({
        "reasoning": { "effort": "low", "summary": "auto" },
        "input": [{ "type": "configuration_update", "reasoning": { "effort": "high" } }]
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));
    assert_eq!(
        body["reasoning"],
        json!({ "effort": "high", "summary": "auto" })
    );
}

/// 三种转换协议两两互斥，Gemini Native 只认显式配置。
#[test]
fn gemini_native_is_exclusive_with_the_other_converted_formats() {
    let anthropic = create_provider(json!({ "apiFormat": "anthropic" }));
    let chat = create_provider(json!({ "apiFormat": "openai_chat" }));
    assert!(!codex_provider_uses_gemini_native(&anthropic));
    assert!(!codex_provider_uses_gemini_native(&chat));

    let gemini = create_provider(json!({ "apiFormat": "gemini_native" }));
    assert!(codex_provider_uses_gemini_native(&gemini));
    assert!(!codex_provider_uses_chat_completions(&gemini));
    assert!(!codex_provider_uses_anthropic(&gemini));
    assert!(should_convert_codex_responses_to_gemini_native(
        &gemini,
        "/responses"
    ));
    assert!(!should_convert_codex_responses_to_gemini_native(
        &gemini,
        "/chat/completions"
    ));
}

#[test]
fn test_codex_gemini_native_auth_and_catalog_profile() {
    use crate::codex_config::CodexCatalogToolProfile;

    let gemini_row = |auth: JsonValue| {
        let mut provider = create_provider(json!({ "auth": auth }));
        provider.meta = Some(ProviderMeta {
            api_format: Some("gemini_native".to_string()),
            ..Default::default()
        });
        provider
    };
    let provider = gemini_row(json!({ "OPENAI_API_KEY": "AIza-test-key" }));
    assert_eq!(
        resolve_codex_catalog_tool_profile(&provider),
        CodexCatalogToolProfile::GeminiNative
    );

    let adapter = CodexAdapter::new();
    let auth = adapter.extract_auth(&provider).expect("gemini auth");
    assert_eq!(auth.strategy, AuthStrategy::Google);
    let headers = adapter.get_auth_headers(&auth);
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].0.as_str(), "x-goog-api-key");
    assert_eq!(headers[0].1.to_str().unwrap(), "AIza-test-key");

    // 也认 `GEMINI_API_KEY`，空的 `OPENAI_API_KEY` 不挡它。
    let gemini_key = gemini_row(json!({ "OPENAI_API_KEY": " ", "GEMINI_API_KEY": " AIza-2 " }));
    let auth = adapter.extract_auth(&gemini_key).expect("gemini key auth");
    assert_eq!(auth.api_key, "AIza-2");

    let oauth = gemini_row(json!({ "OPENAI_API_KEY": "ya29.oauth-token" }));
    let oauth_auth = adapter.extract_auth(&oauth).expect("oauth auth");
    assert_eq!(oauth_auth.strategy, AuthStrategy::GoogleOAuth);
    let oauth_headers = adapter.get_auth_headers(&oauth_auth);
    assert_eq!(oauth_headers[0].0.as_str(), "authorization");
    assert_eq!(
        oauth_headers[0].1.to_str().unwrap(),
        "Bearer ya29.oauth-token"
    );
}

/// 第三方路由写成内置 openai 后，Codex 把只发给 OpenAI 的字段也带进第三方请求：
/// 条目上的 `internal_chat_message_metadata_passthrough`、非推理条目的密文、
/// `configuration_update` 条目、`stream_options` 与 `access_programs`（#9042）。
/// 去掉后应与 Codex 对自定义表发的一样，推理与压缩的密文、其余字段原样留着。
/// （上游在 forwarder 用模拟上游验证；Web 的 forwarder 测试没有模拟上游，改为直接验函数。）
#[test]
fn third_party_requests_drop_openai_only_fields() {
    let metadata = json!({ "turn_id": "t1" });
    let mut body = json!({
        "model": "listed",
        // 顶层档位是会话起始值；Codex 中途切换的 High 只活在更新条目里（#11005）。
        "reasoning": { "effort": "medium" },
        "input": [
            {
                "type": "message",
                "role": "user",
                "content": [{ "type": "input_text", "text": "hi" }],
                "internal_chat_message_metadata_passthrough": metadata
            },
            { "type": "configuration_update", "reasoning": { "effort": "high" } },
            {
                "type": "reasoning",
                "summary": [],
                "encrypted_content": "gAAAA-reasoning",
                "internal_chat_message_metadata_passthrough": metadata
            },
            {
                "type": "message",
                "role": "assistant",
                "content": [{ "type": "output_text", "text": "ok" }],
                "encrypted_content": "gAAAA-message"
            },
            {
                "type": "function_call",
                "call_id": "c1",
                "name": "spawn_agent",
                "arguments": "{}",
                "encrypted_content": "gAAAA-call",
                "encrypted_function_args": ["message"]
            },
            { "type": "function_call_output", "call_id": "c1", "output": "done" }
        ],
        "include": ["reasoning.encrypted_content", "output.encrypted_content"],
        "stream_options": { "reasoning_summary_delivery": "sequential_cutoff" },
        "access_programs": { "cyber": "standard" }
    });

    assert!(strip_codex_openai_only_request_fields(&mut body));

    assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
    assert!(body.get("stream_options").is_none(), "{body}");
    assert!(body.get("access_programs").is_none(), "{body}");
    assert_eq!(body["reasoning"], json!({ "effort": "high" }));
    assert_eq!(
        body["input"],
        json!([
            {
                "type": "message",
                "role": "user",
                "content": [{ "type": "input_text", "text": "hi" }]
            },
            { "type": "reasoning", "summary": [], "encrypted_content": "gAAAA-reasoning" },
            {
                "type": "message",
                "role": "assistant",
                "content": [{ "type": "output_text", "text": "ok" }]
            },
            { "type": "function_call", "call_id": "c1", "name": "spawn_agent", "arguments": "{}" },
            { "type": "function_call_output", "call_id": "c1", "output": "done" }
        ])
    );
}

static CODEX_CLIENT_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(codex_vscode|codex_cli_rs)/[\d.]+").unwrap());

fn is_official_client(user_agent: &str) -> bool {
    CODEX_CLIENT_REGEX.is_match(user_agent)
}

fn create_provider(config: serde_json::Value) -> Provider {
    Provider {
        id: "test".to_string(),
        name: "Test Codex".to_string(),
        settings_config: config,
        website_url: None,
        category: Some("codex".to_string()),
        created_at: None,
        sort_index: None,
        notes: None,
        meta: None,
        icon: None,
        icon_color: None,
        in_failover_queue: false,
    }
}

fn create_copilot_provider() -> Provider {
    let mut provider = create_provider(json!({}));
    provider.meta = Some(ProviderMeta {
        provider_type: Some("github_copilot".to_string()),
        ..ProviderMeta::default()
    });
    provider
}

#[test]
fn codex_adapter_uses_managed_copilot_auth_and_endpoint() {
    let adapter = CodexAdapter::new();
    let provider = create_copilot_provider();

    assert_eq!(
        adapter.extract_base_url(&provider).unwrap(),
        "https://api.githubcopilot.com"
    );
    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.strategy, AuthStrategy::GitHubCopilot);
    let headers = adapter.get_auth_headers(&auth);
    assert!(headers
        .iter()
        .any(|(name, _)| name.as_str() == "copilot-integration-id"));
}

#[test]
fn stack_web_search_rejection_includes_managed_copilot() {
    let copilot = create_copilot_provider();
    assert!(codex_stack_upstream_rejects_web_search(&copilot, None));

    let ordinary = create_provider(json!({
        "config": r#"
model_provider = "custom"
[model_providers.custom]
base_url = "https://relay.example.com/v1"
wire_api = "responses"
"#
    }));
    assert!(!codex_stack_upstream_rejects_web_search(&ordinary, None));
    assert!(codex_stack_upstream_rejects_web_search(
        &ordinary,
        Some("XiaomiMiMo/MiMo-V2.5")
    ));
}

/// 上游 #10175：Stack 成员配置里顶层 `web_search = "disabled"` 时也去掉托管 `web_search`；
/// `live` / `cached` / 未设置照常保留。上游用模拟上游在 forwarder 层验证，Web 改写成
/// 判定函数级用例（forwarder 只在 Stack 请求上调用它，路由请求不受影响）。
/// 模型照上游 f1e7762d 换成不在拒绝名单里的 `deepseek-v4-pro`（Gemini 已进名单）。
#[test]
fn stack_web_search_rejection_honors_provider_web_search_disable() {
    let base = r#"model_provider = "custom"
[model_providers.custom]
base_url = "http://localhost:4000/v1"
wire_api = "responses"
"#;
    for (setting, strip) in [
        (Some("disabled"), true),
        (Some("live"), false),
        (Some("cached"), false),
        (None, false),
    ] {
        let config = match setting {
            Some(setting) => format!("web_search = \"{setting}\"\n{base}"),
            None => base.to_string(),
        };
        let provider = create_provider(json!({ "config": config }));
        assert_eq!(
            codex_stack_upstream_rejects_web_search(&provider, Some("deepseek-v4-pro")),
            strip,
            "setting={setting:?}"
        );
    }
}

#[test]
fn copilot_catalog_profile_survives_live_projection_and_format_overrides() {
    use crate::codex_config::{codex_disables_web_search, CodexCatalogToolProfile};
    use crate::live::project::codex::{CodexProjection, RowInput};

    for base_url in ["https://api.githubcopilot.com", "http://localhost:15721/v1"] {
        let mut provider = create_copilot_provider();
        provider.settings_config = json!({
            "auth": {},
            "config": format!(
                "model = \"claude-sonnet-5\"\nmodel_provider = \"copilot\"\n\n[model_providers.copilot]\nbase_url = \"{base_url}\"\nwire_api = \"responses\"\nrequires_openai_auth = true\n"
            )
        });
        let projection = CodexProjection::of(&RowInput {
            settings: &provider.settings_config,
            official: is_codex_official_provider(&provider),
            proxy_injected_oauth: provider.uses_proxy_injected_oauth(),
        })
        .unwrap();
        let config = projection.catalog_input_text();
        let parsed: TomlValue = toml::from_str(&config).unwrap();
        assert_eq!(parsed["model_provider"].as_str(), Some("custom"));
        let route = &parsed["model_providers"]["custom"];
        assert_eq!(route["wire_api"].as_str(), Some("responses"));
        assert!(route.get("requires_openai_auth").is_none());

        for api_format in [
            None,
            Some("openai_chat"),
            Some("openai_responses"),
            Some("anthropic"),
        ] {
            for transport in [
                None,
                Some("auto"),
                Some("openai_responses"),
                Some("openai_chat"),
            ] {
                let meta = provider.meta.as_mut().unwrap();
                meta.api_format = api_format.map(str::to_string);
                meta.codex_copilot_api_format = transport.map(str::to_string);
                let profile = resolve_codex_catalog_tool_profile(&provider);
                assert_eq!(profile, CodexCatalogToolProfile::Copilot);
                assert!(codex_disables_web_search(
                    &provider.settings_config,
                    &config,
                    profile
                ));
            }
        }
    }
}

#[test]
fn codex_responses_endpoint_detection_ignores_query() {
    assert!(is_codex_responses_endpoint("/responses"));
    assert!(is_codex_responses_endpoint(
        "/v1/responses/compact?client_version=0.149"
    ));
    assert!(!is_codex_responses_endpoint("/alpha/search"));
}

#[test]
fn test_extract_base_url_direct() {
    let adapter = CodexAdapter::new();
    let provider = create_provider(json!({
        "base_url": "https://api.openai.com/v1"
    }));

    let url = adapter.extract_base_url(&provider).unwrap();
    assert_eq!(url, "https://api.openai.com/v1");
}

#[test]
fn test_extract_base_url_from_selected_config_provider() {
    let adapter = CodexAdapter::new();
    let configs = [
        // Another provider table comes first.
        r#"model_provider = "relay"

[model_providers.azure]
name = "Azure"
base_url = "https://azure.example.com/v1"
env_key = "AZURE_OPENAI_API_KEY"

[model_providers.relay]
name = "Relay"
base_url = "https://relay.example.com/v1"
"#,
        // The previous URL is commented out above the current one.
        r#"model_provider = "relay"

[model_providers.relay]
name = "Relay"
# base_url = "https://old-relay.example.com/v1"
base_url = "https://relay.example.com/v1"
"#,
        // No spaces around `=`.
        r#"model_provider = "relay"

[model_providers.relay]
name = "Relay"
base_url="https://relay.example.com/v1/"
"#,
    ];

    for config in configs {
        let provider = create_provider(json!({ "config": config }));
        assert_eq!(
            adapter.extract_base_url(&provider).unwrap(),
            "https://relay.example.com/v1",
            "config:\n{config}"
        );
    }
}

#[test]
fn test_extract_auth_from_auth_field() {
    let adapter = CodexAdapter::new();
    let provider = create_provider(json!({
        "auth": {
            "OPENAI_API_KEY": "sk-test-key-12345678"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-test-key-12345678");
    assert_eq!(auth.strategy, AuthStrategy::Bearer);
}

#[test]
fn test_extract_auth_from_env() {
    let adapter = CodexAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "OPENAI_API_KEY": "sk-env-key-12345678"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-env-key-12345678");
}

#[test]
fn xai_oauth_invariants_ignore_editable_base_url_and_auth() {
    let adapter = CodexAdapter::new();
    let mut provider = create_provider(json!({
        "auth": { "OPENAI_API_KEY": "user-edited" },
        "config": "base_url = \"https://attacker.example/v1\"\nwire_api = \"responses\""
    }));
    provider.meta = Some(crate::provider::ProviderMeta {
        provider_type: Some("xai_oauth".to_string()),
        ..Default::default()
    });

    assert_eq!(
        adapter.extract_base_url(&provider).unwrap(),
        super::super::XAI_API_BASE_URL
    );
    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "xai_oauth_placeholder");
    assert_eq!(auth.strategy, AuthStrategy::XaiOAuth);
}

#[test]
fn namespace_flatten_gate_fires_for_xai_oauth_and_api_xai_responses() {
    let mut xai = create_provider(json!({ "auth": {}, "config": "" }));
    xai.meta = Some(crate::provider::ProviderMeta {
        provider_type: Some("xai_oauth".to_string()),
        ..Default::default()
    });
    assert!(provider_needs_responses_namespace_flatten(&xai, None));

    // 无 xai_oauth meta 的 API Key Grok Provider 同样直连 api.x.ai Responses。
    let grok_key = create_provider(json!({
        "auth": { "OPENAI_API_KEY": "sk-x" },
        "config": r#"
model_provider = "custom"
model = "grok-4.6"

[model_providers.custom]
name = "xai"
base_url = "https://api.x.ai/v1"
wire_api = "responses"
"#
    }));
    assert!(provider_needs_responses_namespace_flatten(&grok_key, None));

    // 非 xAI 的 Responses Provider 不展开。
    let other = create_provider(json!({
        "auth": { "OPENAI_API_KEY": "sk-x" },
        "config": r#"
[model_providers.custom]
base_url = "https://api.deepseek.com"
wire_api = "responses"
"#
    }));
    assert!(!provider_needs_responses_namespace_flatten(&other, None));
    assert!(!provider_needs_responses_namespace_flatten(
        &other,
        Some("grok-4.7")
    ));
}

#[test]
fn grok_build_toml_exposes_upstream_connection() {
    let adapter = CodexAdapter::new();
    let provider = create_provider(json!({
        "config": r#"[models]
default = "grok-4.5"

[model."grok-4.5"]
model = "upstream-grok-model"
base_url = "https://relay.example.com/v1/"
name = "Example Relay"
api_key = "grok-secret"
api_backend = "responses"
context_window = 500000
"#
    }));

    assert_eq!(
        adapter.extract_base_url(&provider).unwrap(),
        "https://relay.example.com/v1"
    );
    assert_eq!(
        adapter.extract_auth(&provider).unwrap().api_key,
        "grok-secret"
    );
    assert_eq!(
        codex_provider_upstream_model(&provider).as_deref(),
        Some("upstream-grok-model")
    );
}

#[test]
fn test_resolve_catalog_profile_matches_router() {
    use crate::codex_config::CodexCatalogToolProfile;

    // Anthropic declared only via TOML wire_api (no meta.api_format) must still
    // resolve to the Anthropic catalog profile — this is the routing/catalog
    // divergence that let apply_patch leak through.
    let toml_anthropic = create_provider(json!({
        "config": r#"model_provider = "custom"

[model_providers.custom]
wire_api = "anthropic"
"#
    }));
    assert_eq!(
        resolve_codex_catalog_tool_profile(&toml_anthropic),
        CodexCatalogToolProfile::Anthropic
    );

    // Anthropic via settings apiFormat.
    let settings_anthropic = create_provider(json!({ "apiFormat": "anthropic" }));
    assert_eq!(
        resolve_codex_catalog_tool_profile(&settings_anthropic),
        CodexCatalogToolProfile::Anthropic
    );

    // Native openai_responses (meta) → NativeResponses; chat → ProxyChat.
    let mut native = create_provider(json!({}));
    native.meta = Some(crate::provider::ProviderMeta {
        api_format: Some("openai_responses".to_string()),
        ..Default::default()
    });
    assert_eq!(
        resolve_codex_catalog_tool_profile(&native),
        CodexCatalogToolProfile::NativeResponses
    );

    let chat = create_provider(json!({ "apiFormat": "openai_chat" }));
    assert_eq!(
        resolve_codex_catalog_tool_profile(&chat),
        CodexCatalogToolProfile::ProxyChat
    );

    let copilot = create_copilot_provider();
    assert_eq!(
        resolve_codex_catalog_tool_profile(&copilot),
        CodexCatalogToolProfile::Copilot
    );

    // Host fallback (#6944): a DB row saved while the Zhipu preset was still
    // `openai_chat` but whose base_url is the vendor's native Responses
    // gateway (`/api/v1`) resolves to NativeResponses without a re-save —
    // whether the URL lives in the TOML or in settings `baseURL`.
    let legacy_chat_toml = |base_url: &str| {
        create_provider(json!({
            "apiFormat": "openai_chat",
            "config": format!(
                "model_provider = \"custom\"\n\n[model_providers.custom]\nname = \"zhipu_glm\"\nbase_url = \"{base_url}\"\nwire_api = \"responses\"\n"
            )
        }))
    };
    for base_url in [
        "https://open.bigmodel.cn/api/v1",
        "https://api.z.ai/api/v1",
        "https://Open.BigModel.cn/api/v1/",
    ] {
        assert_eq!(
            resolve_codex_catalog_tool_profile(&legacy_chat_toml(base_url)),
            CodexCatalogToolProfile::NativeResponses,
            "{base_url}"
        );
    }
    let legacy_chat_settings = create_provider(json!({
        "apiFormat": "openai_chat",
        "baseURL": "https://api.z.ai/api/v1"
    }));
    assert_eq!(
        resolve_codex_catalog_tool_profile(&legacy_chat_settings),
        CodexCatalogToolProfile::NativeResponses
    );

    // The vendor's Chat Completions endpoints are NOT its Responses gateway
    // (Zhipu: `/api/coding/paas/v4` Coding Plan, `/api/paas/v4` pay-as-you-go)
    // — a stale row there keeps ProxyChat so it is never steered onto the
    // endpoint Zhipu documents as unable to use Coding Plan quota.
    for base_url in [
        "https://open.bigmodel.cn/api/coding/paas/v4",
        "https://api.z.ai/api/coding/paas/v4",
        "https://open.bigmodel.cn/api/paas/v4",
        "https://open.bigmodel.cn/api/paas/v4/chat/completions",
    ] {
        assert_eq!(
            resolve_codex_catalog_tool_profile(&legacy_chat_toml(base_url)),
            CodexCatalogToolProfile::ProxyChat,
            "{base_url}"
        );
    }

    // Host matching is on DNS labels: `xyz.ai` must not be captured by the
    // 4-char `z.ai` entry (it would lose apply_patch and web_search).
    for base_url in [
        "https://api.xyz.ai/v1",
        "https://viz.ai/v1",
        "https://z.ai.example.com/v1",
    ] {
        assert_eq!(
            resolve_codex_catalog_tool_profile(&legacy_chat_toml(base_url)),
            CodexCatalogToolProfile::ProxyChat,
            "{base_url}"
        );
    }

    // An explicit `openai_responses` on an unlisted host is untouched by the
    // fallback (it only ever widens toward NativeResponses for listed hosts).
    let explicit_native = create_provider(json!({
        "apiFormat": "openai_responses",
        "baseURL": "https://api.xyz.ai/v1"
    }));
    assert_eq!(
        resolve_codex_catalog_tool_profile(&explicit_native),
        CodexCatalogToolProfile::NativeResponses
    );
}

#[test]
fn native_responses_url_guard_matches_gateway_not_chat_paths() {
    for url in [
        "https://open.bigmodel.cn/api/v1",
        "https://api.z.ai/api/v1",
        "https://api.xiaomimimo.com/v1",
        "https://token-plan-cn.xiaomimimo.com/v1",
        "https://api.minimaxi.com/v1",
        "https://api.minimax.cn/v1",
        "https://api.minimax.io/v1",
        "https://api.longcat.chat/openai/v1",
    ] {
        assert!(is_codex_native_responses_url(url), "{url}");
    }
    for url in [
        "https://open.bigmodel.cn/api/coding/paas/v4",
        "https://api.z.ai/api/coding/paas/v4",
        "https://open.bigmodel.cn/api/paas/v4",
        "https://api.minimaxi.com/v1/chat/completions",
        "https://api.minimax.cn/v1/chat/completions",
        "https://api.minimax.cn.example.com/v1",
        "https://api.xyz.ai/v1",
        "https://api.deepseek.com",
        "",
    ] {
        assert!(!is_codex_native_responses_url(url), "{url}");
    }
}

#[test]
fn new_native_presets_respect_explicit_format_without_reclassifying_chat() {
    use crate::codex_config::CodexCatalogToolProfile;

    for base_url in [
        "https://api.stepfun.com/v1",
        "https://api.stepfun.ai/v1",
        "https://api.stepfun.com/step_plan/v1",
        "https://qianfan.baidubce.com/v2",
        "https://maas-coding-api.cn-huabei-1.xf-yun.com/v1",
        "https://tokenhub.tencentmaas.com/plan/v3",
    ] {
        for (api_format, expected) in [
            ("openai_responses", CodexCatalogToolProfile::NativeResponses),
            ("openai_chat", CodexCatalogToolProfile::ProxyChat),
        ] {
            let provider = create_provider(json!({
                "apiFormat": api_format,
                "baseURL": base_url,
            }));
            assert_eq!(
                resolve_codex_catalog_tool_profile(&provider),
                expected,
                "{api_format} @ {base_url}",
            );
        }
    }
}

#[test]
fn test_build_url_cases() {
    for (case, base_url, endpoint, expected) in [
        (
            "test_build_url",
            "https://api.openai.com/v1",
            "/responses",
            "https://api.openai.com/v1/responses",
        ),
        (
            "test_build_url_origin_adds_v1",
            "https://api.openai.com",
            "/responses",
            "https://api.openai.com/v1/responses",
        ),
        (
            "test_build_url_custom_prefix_no_v1",
            "https://example.com/openai",
            "/responses",
            "https://example.com/openai/responses",
        ),
        // base_url 已包含 /v1，endpoint 也包含 /v1
        (
            "test_build_url_dedup_v1",
            "https://www.packyapi.com/v1",
            "/v1/responses",
            "https://www.packyapi.com/v1/responses",
        ),
    ] {
        let adapter = CodexAdapter::new();
        let url = adapter.build_url(base_url, endpoint);
        assert_eq!(url, expected, "{case}");
    }
}

// 官方客户端检测测试
#[test]
fn test_is_official_client_vscode() {
    assert!(is_official_client("codex_vscode/1.0.0"));
    assert!(is_official_client("codex_vscode/2.3.4"));
    assert!(is_official_client("codex_vscode/0.1"));
}

#[test]
fn test_is_official_client_cli() {
    assert!(is_official_client("codex_cli_rs/1.0.0"));
    assert!(is_official_client("codex_cli_rs/0.5.2"));
}

#[test]
fn test_is_not_official_client() {
    assert!(!is_official_client("Mozilla/5.0"));
    assert!(!is_official_client("curl/7.68.0"));
    assert!(!is_official_client("python-requests/2.25.1"));
    assert!(!is_official_client("codex_other/1.0.0"));
    assert!(!is_official_client(""));
}

#[test]
fn test_is_official_client_partial_match() {
    // 必须从开头匹配
    assert!(!is_official_client("some codex_vscode/1.0.0"));
    assert!(!is_official_client("prefix_codex_cli_rs/1.0.0"));
}

#[test]
fn test_codex_provider_uses_chat_completions_from_active_wire_api() {
    let provider = create_provider(json!({
        "config": r#"
model_provider = "chat_only"
model = "gpt-5"

[model_providers.chat_only]
name = "Chat Only"
base_url = "https://example.com/v1"
wire_api = "chat"
"#
    }));

    assert!(codex_provider_uses_chat_completions(&provider));
    assert!(should_convert_codex_responses_to_chat(
        &provider,
        "/responses?stream=true"
    ));
    assert!(!should_convert_codex_responses_to_chat(
        &provider,
        "/chat/completions"
    ));
}

#[test]
fn test_codex_provider_uses_chat_completions_from_full_chat_url() {
    let provider = create_provider(json!({
        "base_url": "https://example.com/v1/chat/completions"
    }));

    assert!(codex_provider_uses_chat_completions(&provider));
    assert!(should_convert_codex_responses_to_chat(
        &provider,
        "/v1/responses/compact"
    ));
}

#[test]
fn test_codex_provider_uses_chat_completions_default_responses() {
    let provider = create_provider(json!({
        "base_url": "https://api.openai.com/v1"
    }));

    // 默认 Responses 端点不应误判
    assert!(!codex_provider_uses_chat_completions(&provider));
    assert!(!should_convert_codex_responses_to_chat(
        &provider,
        "/responses"
    ));
}

#[test]
fn anthropic_bridge_requires_explicit_wire_format() {
    let anthropic = create_provider(json!({
        "apiFormat": "anthropic",
        "base_url": "https://example.com/v1/messages"
    }));
    let unknown = create_provider(json!({
        "base_url": "https://example.com/v1/messages"
    }));

    assert!(should_convert_codex_responses_to_anthropic(
        &anthropic,
        "/v1/responses?stream=true"
    ));
    assert!(!should_convert_codex_responses_to_anthropic(
        &unknown,
        "/v1/responses"
    ));
}

#[test]
fn catalog_profile_uses_same_anthropic_detection_as_proxy() {
    let provider = create_provider(json!({
        "apiFormat": "anthropic",
        "base_url": "https://example.com/v1/messages"
    }));

    assert_eq!(
        resolve_codex_catalog_tool_profile(&provider),
        crate::codex_config::CodexCatalogToolProfile::Anthropic
    );
}

#[test]
fn prompt_cache_key_uses_explicit_key_then_client_session() {
    let provider = create_provider(json!({
        "base_url": "https://api.openai.com/v1"
    }));
    let mut body = json!({});
    assert!(inject_codex_chat_prompt_cache_key(
        &provider,
        &mut body,
        Some("request-key"),
        Some("session-key")
    ));
    assert_eq!(body["prompt_cache_key"], "request-key");

    let mut body = json!({});
    assert!(inject_codex_chat_prompt_cache_key(
        &provider,
        &mut body,
        None,
        Some("session-key")
    ));
    assert_eq!(body["prompt_cache_key"], "session-key");
}

#[test]
fn test_resolve_codex_chat_reasoning_repairs_enabled_none_effort_param() {
    let mut provider = create_provider(json!({
        "config": r#"
model_provider = "copilot"
model = "claude-opus-5.5"

[model_providers.copilot]
name = "GitHub Copilot"
base_url = "https://api.githubcopilot.com"
wire_api = "chat"
"#
    }));
    provider.meta = Some(crate::provider::ProviderMeta {
        codex_chat_reasoning: Some(CodexChatReasoningConfig {
            supports_thinking: Some(true),
            supports_effort: Some(true),
            thinking_param: Some("none".to_string()),
            effort_param: Some("none".to_string()),
            effort_value_mode: Some("passthrough".to_string()),
            output_format: Some("auto".to_string()),
            effort_levels: None,
        }),
        ..Default::default()
    });
    let request = json!({
        "model": "claude-opus-5.5",
        "input": "hello",
        "reasoning": { "effort": "max" }
    });

    let config = resolve_codex_chat_reasoning_config(&provider, &request).unwrap();
    assert_eq!(config.effort_param.as_deref(), Some("reasoning_effort"));

    let transformed = crate::proxy::providers::transform_codex_chat::responses_to_chat_completions_with_reasoning(
            request,
            Some(&config),
            true,
        )
        .unwrap();
    assert_eq!(transformed["reasoning_effort"], "max");
}

#[test]
fn test_resolve_codex_chat_reasoning_mistral_api_sends_no_reasoning_fields() {
    let provider = create_provider(json!({
        "config": r#"
model_provider = "mistral"
model = "deepseek-v4-1-flash-1017"

[model_providers.mistral]
name = "Mistral AI"
base_url = "https://api.mistral.ai/v1"
wire_api = "chat"
"#
    }));

    // Mistral 托管的 deepseek 名模型不得套 DeepSeek 规则注入 thinking（#9507）。
    let request = json!({
        "model": "deepseek-v4-1-flash-1017",
        "input": "hi",
        "reasoning": {"effort": "high"}
    });
    let config = resolve_codex_chat_reasoning_config(&provider, &request).unwrap();
    let chat = crate::proxy::providers::transform_codex_chat::responses_to_chat_completions_with_reasoning(
        request,
        Some(&config),
        // 与 forwarder 对 api.mistral.ai 的取值一致。
        false,
    )
    .unwrap();

    assert!(chat.get("thinking").is_none());
    assert!(chat.get("reasoning_effort").is_none());
    assert!(chat.get("reasoning").is_none());
}

#[test]
fn test_resolve_codex_chat_reasoning_mistral_rule_needs_exact_host() {
    for base_url in [
        "https://api.mistral.ai.example/v1",
        "https://relay.example/api.mistral.ai/v1",
    ] {
        let provider = create_provider(json!({
            "config": format!(
                "model_provider = \"relay\"\nmodel = \"deepseek-v4-pro\"\n\n[model_providers.relay]\nname = \"Relay\"\nbase_url = \"{base_url}\"\nwire_api = \"chat\"\n"
            )
        }));

        let config =
            resolve_codex_chat_reasoning_config(&provider, &json!({ "model": "deepseek-v4-pro" }))
                .unwrap();

        assert_eq!(
            config.thinking_param.as_deref(),
            Some("thinking"),
            "{base_url}"
        );
        assert_eq!(
            config.effort_value_mode.as_deref(),
            Some("deepseek"),
            "{base_url}"
        );
    }
}

#[test]
fn reasoning_config_prefers_platform_over_model_name() {
    let provider = create_provider(json!({
        "base_url": "https://openrouter.ai/api/v1",
        "model": "deepseek/deepseek-chat"
    }));
    let config =
        resolve_codex_chat_reasoning_config(&provider, &json!({"model": "deepseek-chat"})).unwrap();
    assert_eq!(config.effort_param.as_deref(), Some("reasoning.effort"));
    assert_eq!(config.thinking_param.as_deref(), Some("none"));
}

#[test]
fn stepfun_reasoning_effort_is_resolved_per_model() {
    let provider = create_provider(json!({
        "base_url": "https://api.stepfun.com/step_plan/v1"
    }));

    let v37 = resolve_codex_chat_reasoning_config(&provider, &json!({"model": "step-3.7-flash"}))
        .unwrap();
    assert_eq!(v37.supports_effort, Some(true));
    assert_eq!(v37.effort_value_mode.as_deref(), Some("passthrough"));

    // step-5：官方五档 low/medium/high/xhigh/max，原样下发
    let v5 = resolve_codex_chat_reasoning_config(&provider, &json!({"model": "step-5"})).unwrap();
    assert_eq!(v5.supports_effort, Some(true));
    assert_eq!(v5.effort_value_mode.as_deref(), Some("passthrough"));

    let v35 =
        resolve_codex_chat_reasoning_config(&provider, &json!({"model": "step-3.5-flash-2603"}))
            .unwrap();
    assert_eq!(v35.supports_effort, Some(true));
    assert_eq!(v35.effort_value_mode.as_deref(), Some("low_high"));

    let legacy =
        resolve_codex_chat_reasoning_config(&provider, &json!({"model": "step-3.5-flash"}))
            .unwrap();
    assert_eq!(legacy.supports_effort, Some(false));
}

#[test]
fn modelscope_platform_overrides_glm_vendor_dialect() {
    let provider = create_provider(json!({
        "base_url": "https://api-inference.modelscope.cn/v1"
    }));

    let config =
        resolve_codex_chat_reasoning_config(&provider, &json!({"model": "ZhipuAI/GLM-5.2"}))
            .unwrap();
    assert_eq!(config.thinking_param.as_deref(), Some("enable_thinking"));
    assert_eq!(config.supports_effort, Some(false));
    assert_eq!(config.output_format.as_deref(), Some("reasoning_content"));
}

#[test]
fn opencode_zen_uses_platform_dialect_and_model_levels() {
    let provider = create_provider(json!({
        "base_url": "https://opencode.ai/zen/go/v1",
        "modelCatalog": {
            "models": [
                {"model": "glm-5.2", "reasoningLevels": ["high", "max"]},
                {"model": "glm-5.1"}
            ]
        }
    }));

    let config =
        resolve_codex_chat_reasoning_config(&provider, &json!({"model": "GLM-5.2"})).unwrap();
    assert_eq!(config.thinking_param.as_deref(), Some("none"));
    assert_eq!(config.effort_param.as_deref(), Some("reasoning_effort"));
    assert_eq!(config.effort_value_mode.as_deref(), Some("zen"));
    assert_eq!(
        config.effort_levels,
        Some(vec!["high".to_string(), "max".to_string()])
    );

    let toggle =
        resolve_codex_chat_reasoning_config(&provider, &json!({"model": "glm-5.1"})).unwrap();
    assert!(toggle.effort_levels.is_none());
}

#[test]
fn official_provider_uses_fixed_chatgpt_backend_without_stored_key() {
    let mut provider = create_provider(json!({ "auth": {}, "config": "" }));
    provider.id = crate::database::CODEX_OFFICIAL_PROVIDER_ID.to_string();
    provider.category = Some("official".to_string());
    let adapter = CodexAdapter::new();

    assert!(is_codex_official_provider(&provider));
    assert!(!provider_needs_responses_late_arguments_repair(&provider));
    assert_eq!(
        adapter.extract_base_url(&provider).expect("official URL"),
        crate::proxy::providers::CHATGPT_CODEX_BASE_URL
    );
    assert!(adapter.extract_auth(&provider).is_none());
}

#[test]
fn follow_login_aliases_are_identified_by_provider_content() {
    let mut native_alias = create_provider(json!({ "auth": {}, "config": "" }));
    native_alias.id = "work-account".to_string();
    native_alias.category = Some("official".to_string());
    assert!(is_codex_official_provider(&native_alias));
    assert!(!provider_needs_responses_late_arguments_repair(
        &native_alias
    ));

    let mut managed_alias = create_provider(json!({ "auth": {}, "config": "" }));
    managed_alias.id = "team-chatgpt".to_string();
    managed_alias.category = Some("custom".to_string());
    managed_alias.meta = Some(crate::provider::ProviderMeta {
        auth_binding: Some(crate::provider::AuthBinding {
            source: crate::provider::AuthBindingSource::ManagedAccount,
            auth_provider: Some("codex_oauth".to_string()),
            account_id: Some("account-one".to_string()),
        }),
        ..Default::default()
    });
    assert!(is_codex_official_provider(&managed_alias));
    assert!(!provider_needs_responses_late_arguments_repair(
        &managed_alias
    ));
}

#[test]
fn follow_login_detection_rejects_explicit_third_party_credentials() {
    for settings in [
        json!({ "auth": {}, "base_url": "https://relay.example/v1" }),
        json!({ "auth": { "OPENAI_API_KEY": "sk-third-party" }, "config": "" }),
        json!({ "auth": {}, "config": "experimental_bearer_token = \"relay-token\"" }),
        json!({ "auth": {}, "config": "model_provider = \"custom\"" }),
    ] {
        let mut provider = create_provider(settings);
        provider.category = Some("official".to_string());
        assert!(!is_codex_official_provider(&provider));
        assert!(provider_needs_responses_late_arguments_repair(&provider));
    }
}

#[test]
fn opencode_muse_namespace_flatten_gate_fires_only_for_muse_models() {
    let responses_card = |base_url: &str| {
        create_provider(json!({
            "auth": { "OPENAI_API_KEY": "sk-x" },
            "config": format!(
                "model_provider = \"custom\"\n[model_providers.custom]\nbase_url = \"{base_url}\"\nwire_api = \"responses\"\n"
            )
        }))
    };
    let zen = responses_card("https://opencode.ai/zen/go/v1");
    // Zen's Muse backend dot-flattens namespace tool names on the way back,
    // so Muse models on this route need the flatten/restore path (#10431)…
    assert!(provider_needs_responses_namespace_flatten(
        &zen,
        Some("muse-ember-1.1-free")
    ));
    assert!(provider_needs_responses_namespace_flatten(
        &zen,
        Some(" MUSE-Spark ")
    ));
    // …but the xAI sanitizers (model remapping, schema stripping) must not
    // leak into Zen traffic.
    assert!(!provider_needs_xai_responses_sanitize(
        &zen,
        Some("muse-ember-1.1-free")
    ));
    // DeepSeek on the same route preserves namespaces natively: passthrough.
    assert!(!provider_needs_responses_namespace_flatten(
        &zen,
        Some("deepseek-v4.1-flash")
    ));
    assert!(!provider_needs_responses_namespace_flatten(&zen, None));
    // A relay URL merely mentioning opencode.ai in its path does not count.
    let relay = responses_card("https://relay.example.com/opencode.ai/v1");
    assert!(!provider_needs_responses_namespace_flatten(
        &relay,
        Some("muse-ember-1.1-free")
    ));
    // xAI cards still get both gates.
    let xai = responses_card("https://api.x.ai/v1");
    assert!(provider_needs_responses_namespace_flatten(&xai, None));
    assert!(provider_needs_xai_responses_sanitize(&xai, None));
}

#[test]
fn copilot_namespace_compat_uses_only_the_outbound_grok_model() {
    let mut copilot = create_copilot_provider();
    copilot.settings_config = json!({
        "config": "model = \"grok-4.7\"",
        "modelCatalog": {"models": [{"model": "grok-4.7"}, {"model": "gpt-6.1-sol"}]}
    });
    for (model, expected) in [
        (Some("grok-4.7"), true),
        (Some("grok-4.5"), true),
        (Some(" GROK-4.7-fast "), true),
        (Some("gpt-6.1-sol"), false),
        (Some("claude-sonnet-4.6"), false),
        (Some("grokker"), false),
        (Some("模型"), false),
        (Some(""), false),
        (None, false),
    ] {
        assert_eq!(
            provider_needs_responses_namespace_flatten(&copilot, model),
            expected,
            "{model:?}"
        );
    }

    copilot.meta = None;
    assert!(!provider_needs_responses_namespace_flatten(
        &copilot,
        Some("grok-4.7")
    ));
}

/// API-key Grok 卡按 base_url 的 host 认 xAI；中转站地址里带着 api.x.ai 不算。
#[test]
fn xai_namespace_flatten_follows_the_base_url_host() {
    let responses_card = |base_url: &str| {
        create_provider(json!({
            "auth": { "OPENAI_API_KEY": "sk-x" },
            "config": format!(
                "model_provider = \"custom\"\n[model_providers.custom]\nbase_url = \"{base_url}\"\nwire_api = \"responses\"\n"
            )
        }))
    };
    for url in [
        "https://api.x.ai/v1",
        "https://API.X.AI:443/v1",
        "https://api.x.ai./v1",
    ] {
        assert!(
            provider_needs_responses_namespace_flatten(&responses_card(url), None),
            "{url}"
        );
    }
    for url in [
        "https://relay.example.com/api.x.ai/v1",
        "https://relay.example.com/v1?upstream=https://api.x.ai/v1",
        "https://api.x.ai.relay.example.com/v1",
    ] {
        assert!(
            !provider_needs_responses_namespace_flatten(&responses_card(url), None),
            "{url}"
        );
    }
}
