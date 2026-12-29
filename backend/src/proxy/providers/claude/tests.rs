use super::*;
use crate::provider::ProviderMeta;
use serde_json::json;

#[test]
fn test_extract_auth_reads_bedrock_bearer_token_env() {
    // 新版 Bedrock API Key 预设把 Key 放在 env.AWS_BEARER_TOKEN_BEDROCK；
    // 鉴权策略与旧版顶层 apiKey 保持一致，不在这次改动里变。
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "apiKey": "stale-top-level",
        "env": {
            "ANTHROPIC_BASE_URL": "https://bedrock-runtime.us-west-2.amazonaws.com",
            "AWS_BEARER_TOKEN_BEDROCK": "bedrock-key",
            "CLAUDE_CODE_USE_BEDROCK": "1"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "bedrock-key");
    assert_eq!(auth.strategy, AuthStrategy::Anthropic);
}

#[test]
fn codex_oauth_generation_uses_current_client_identity() {
    let headers: http::HeaderMap = ClaudeAdapter::new()
        .get_auth_headers(&AuthInfo::new(
            "test-token".into(),
            AuthStrategy::CodexOAuth,
        ))
        .into_iter()
        .collect();
    assert_eq!(headers["authorization"], "Bearer test-token");
    assert_eq!(headers["originator"], "codex_cli_rs");
    let version: Vec<u32> = headers["version"]
        .to_str()
        .unwrap()
        .split('.')
        .map(|part| part.parse().unwrap())
        .collect();
    assert!(
        version.as_slice() >= [0, 177, 0].as_slice(),
        "ChatGPT OAuth requests should advertise Codex >= 0.177.0 (gpt-6.3-astra); sent {version:?}"
    );
}

fn create_provider(config: serde_json::Value) -> Provider {
    Provider {
        id: "test".to_string(),
        name: "Test Claude".to_string(),
        settings_config: config,
        website_url: None,
        category: Some("claude".to_string()),
        created_at: None,
        sort_index: None,
        notes: None,
        meta: None,
        icon: None,
        icon_color: None,
        in_failover_queue: false,
    }
}

fn create_provider_with_meta(config: serde_json::Value, meta: ProviderMeta) -> Provider {
    Provider {
        id: "test".to_string(),
        name: "Test Claude".to_string(),
        settings_config: config,
        website_url: None,
        category: Some("claude".to_string()),
        created_at: None,
        sort_index: None,
        notes: None,
        meta: Some(meta),
        icon: None,
        icon_color: None,
        in_failover_queue: false,
    }
}

#[test]
fn test_extract_base_url_from_env() {
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.anthropic.com"
        }
    }));

    let url = adapter.extract_base_url(&provider).unwrap();
    assert_eq!(url, "https://api.anthropic.com");
}

#[test]
fn test_extract_auth_anthropic_auth_token_uses_claude_auth_strategy() {
    // ANTHROPIC_AUTH_TOKEN 在 Anthropic SDK 里语义就是 Authorization: Bearer，
    // 因此走 ClaudeAuth strategy 而不是 Anthropic（x-api-key）。
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.anthropic.com",
            "ANTHROPIC_AUTH_TOKEN": "sk-ant-test-key"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-ant-test-key");
    assert_eq!(auth.strategy, AuthStrategy::ClaudeAuth);
}

#[test]
fn test_extract_auth_openai_formats_always_use_bearer() {
    // 认证字段选了 ANTHROPIC_API_KEY、上游却是 OpenAI 协议：x-api-key 会被拒，必须发 Bearer。
    let adapter = ClaudeAdapter::new();
    for format in ["openai_chat", "openai_responses"] {
        for env in [
            json!({
                "ANTHROPIC_BASE_URL": "https://api.example.com",
                "ANTHROPIC_API_KEY": "sk-test"
            }),
            json!({
                "ANTHROPIC_BASE_URL": "https://api.example.com",
                "ANTHROPIC_AUTH_TOKEN": "sk-test"
            }),
        ] {
            let provider = create_provider_with_meta(
                json!({ "env": env }),
                ProviderMeta {
                    api_format: Some(format.to_string()),
                    ..Default::default()
                },
            );
            let auth = adapter.extract_auth(&provider).unwrap();
            assert_eq!(auth.strategy, AuthStrategy::Bearer, "{format}");
            let headers = adapter.get_auth_headers(&auth);
            assert_eq!(headers.len(), 1);
            assert_eq!(headers[0].0.as_str(), "authorization");
            assert_eq!(headers[0].1.to_str().unwrap(), "Bearer sk-test");
        }
    }
}

#[test]
fn test_extract_auth_anthropic_format_keeps_env_var_semantics() {
    // Anthropic Messages 上游照旧按变量名区分（bdc4c1e8b 修的严格端点不能回退）。
    let adapter = ClaudeAdapter::new();
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com",
                "ANTHROPIC_API_KEY": "sk-test"
            }
        }),
        ProviderMeta {
            api_format: Some("anthropic".to_string()),
            ..Default::default()
        },
    );
    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.strategy, AuthStrategy::Anthropic);
}

#[test]
fn test_responses_sends_effort_for_unlisted_deepseek_model() {
    // #9062：Desktop 把 claude-fable-5 映射到 deepseek-flash，经自建 Responses 网关转发。
    let provider = create_provider(json!({
        "env": { "ANTHROPIC_BASE_URL": "https://gateway.example.com/v1" }
    }));
    let body = json!({
        "model": "deepseek-flash",
        "thinking": { "type": "adaptive" },
        "output_config": { "effort": "high" },
        "messages": [{ "role": "user", "content": "hello" }],
        "max_tokens": 128
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_responses", None, None)
            .unwrap();

    assert_eq!(transformed["reasoning"], json!({ "effort": "high" }));
}

#[test]
fn test_chat_folds_effort_to_standard_tiers_for_unlisted_model() {
    let provider = create_provider(json!({
        "env": { "ANTHROPIC_BASE_URL": "https://api.groq.com/openai/v1" }
    }));
    let body = json!({
        "model": "openai/gpt-oss-120b",
        "thinking": { "type": "adaptive" },
        "output_config": { "effort": "max" },
        "messages": [{ "role": "user", "content": "hello" }],
        "max_tokens": 128
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
            .unwrap();

    assert_eq!(transformed["reasoning_effort"], "high");
}

#[test]
fn test_extract_auth_both_env_vars_prefer_auth_token() {
    // 两个变量都填时，extract_key 选 AUTH_TOKEN，strategy 推断也必须保持一致。
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.anthropic.com",
            "ANTHROPIC_AUTH_TOKEN": "sk-from-auth-token",
            "ANTHROPIC_API_KEY": "sk-from-api-key"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-from-auth-token");
    assert_eq!(auth.strategy, AuthStrategy::ClaudeAuth);
}

#[test]
fn test_extract_auth_apikey_field_fallback_uses_anthropic_strategy() {
    // 当用户没填任一 ANTHROPIC_* env，而是直接使用 apiKey 字段时，
    // 视为没有显式语义偏好，默认走 Anthropic 官方协议（x-api-key）。
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "apiKey": "sk-direct",
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.anthropic.com"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-direct");
    assert_eq!(auth.strategy, AuthStrategy::Anthropic);
}

#[test]
fn test_get_auth_headers_anthropic_emits_x_api_key() {
    let adapter = ClaudeAdapter::new();
    let auth = AuthInfo::new("sk-ant-test".to_string(), AuthStrategy::Anthropic);

    let headers = adapter.get_auth_headers(&auth);
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].0.as_str(), "x-api-key");
    assert_eq!(headers[0].1.to_str().unwrap(), "sk-ant-test");
}

#[test]
fn test_get_auth_headers_claude_auth_emits_authorization_bearer() {
    let adapter = ClaudeAdapter::new();
    let auth = AuthInfo::new("sk-relay-test".to_string(), AuthStrategy::ClaudeAuth);

    let headers = adapter.get_auth_headers(&auth);
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].0.as_str(), "authorization");
    assert_eq!(headers[0].1.to_str().unwrap(), "Bearer sk-relay-test");
}

#[test]
fn test_get_auth_headers_bearer_emits_authorization_bearer() {
    let adapter = ClaudeAdapter::new();
    let auth = AuthInfo::new("sk-or-test".to_string(), AuthStrategy::Bearer);

    let headers = adapter.get_auth_headers(&auth);
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].0.as_str(), "authorization");
    assert_eq!(headers[0].1.to_str().unwrap(), "Bearer sk-or-test");
}

#[test]
fn test_extract_auth_anthropic_api_key() {
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.anthropic.com",
            "ANTHROPIC_API_KEY": "sk-ant-test-key"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-ant-test-key");
    assert_eq!(auth.strategy, AuthStrategy::Anthropic);
}

#[test]
fn test_extract_auth_openrouter() {
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://openrouter.ai/api",
            "OPENROUTER_API_KEY": "sk-or-test-key"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-or-test-key");
    assert_eq!(auth.strategy, AuthStrategy::Bearer);
}

#[test]
fn test_extract_auth_claude_auth_mode() {
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://some-proxy.com",
            "ANTHROPIC_AUTH_TOKEN": "sk-proxy-key"
        },
        "auth_mode": "bearer_only"
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-proxy-key");
    assert_eq!(auth.strategy, AuthStrategy::ClaudeAuth);
}

#[test]
fn test_extract_auth_claude_auth_env_mode() {
    let adapter = ClaudeAdapter::new();
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://some-proxy.com",
            "ANTHROPIC_AUTH_TOKEN": "sk-proxy-key",
            "AUTH_MODE": "bearer_only"
        }
    }));

    let auth = adapter.extract_auth(&provider).unwrap();
    assert_eq!(auth.api_key, "sk-proxy-key");
    assert_eq!(auth.strategy, AuthStrategy::ClaudeAuth);
}

#[test]
fn test_provider_type_detection() {
    let adapter = ClaudeAdapter::new();

    // Anthropic 官方
    let anthropic = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.anthropic.com",
            "ANTHROPIC_AUTH_TOKEN": "sk-ant-test"
        }
    }));
    assert_eq!(adapter.provider_type(&anthropic), ProviderType::Claude);

    // OpenRouter
    let openrouter = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://openrouter.ai/api",
            "OPENROUTER_API_KEY": "sk-or-test"
        }
    }));
    assert_eq!(adapter.provider_type(&openrouter), ProviderType::OpenRouter);

    // ClaudeAuth
    let claude_auth = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://some-proxy.com",
            "ANTHROPIC_AUTH_TOKEN": "sk-test"
        },
        "auth_mode": "bearer_only"
    }));
    assert_eq!(
        adapter.provider_type(&claude_auth),
        ProviderType::ClaudeAuth
    );
}

#[test]
fn test_build_url_cases() {
    for (case, base_url, endpoint, expected) in [
        (
            "test_build_url_anthropic",
            "https://api.anthropic.com",
            "/v1/messages",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "test_build_url_openrouter",
            "https://openrouter.ai/api",
            "/v1/messages",
            "https://openrouter.ai/api/v1/messages",
        ),
        (
            "test_build_url_no_beta_for_other_endpoints",
            "https://api.anthropic.com",
            "/v1/complete",
            "https://api.anthropic.com/v1/complete",
        ),
        (
            "test_build_url_preserve_existing_query",
            "https://api.anthropic.com",
            "/v1/messages?foo=bar",
            "https://api.anthropic.com/v1/messages?foo=bar",
        ),
        (
            "test_build_url_no_beta_for_github_copilot",
            "https://api.githubcopilot.com",
            "/v1/messages",
            "https://api.githubcopilot.com/v1/messages",
        ),
        (
            "test_build_url_no_beta_for_openai_chat_completions",
            "https://integrate.api.nvidia.com",
            "/v1/chat/completions",
            "https://integrate.api.nvidia.com/v1/chat/completions",
        ),
    ] {
        let adapter = ClaudeAdapter::new();
        let url = adapter.build_url(base_url, endpoint);
        assert_eq!(url, expected, "{case}");
    }
}

#[test]
fn build_url_strips_full_endpoint_suffix_in_base() {
    let adapter = ClaudeAdapter::new();
    // User pasted the full OpenAI endpoint but left the "full URL" switch off:
    // the tail must be rewritten instead of double-appended.
    assert_eq!(
        adapter.build_url(
            "https://opencode.ai/zen/go/v1/chat/completions",
            "/v1/messages"
        ),
        "https://opencode.ai/zen/go/v1/messages"
    );
    assert_eq!(
        adapter.build_url("https://host.example/v1/chat/completions", "/v1/messages"),
        "https://host.example/v1/messages"
    );
    assert_eq!(
        adapter.build_url("https://host.example/chat/completions", "/v1/messages"),
        "https://host.example/v1/messages"
    );
    // A base already ending in /v1/messages stays identical (self-heal).
    assert_eq!(
        adapter.build_url("https://host.example/v1/messages", "/v1/messages"),
        "https://host.example/v1/messages"
    );
    // Trailing slash variant.
    assert_eq!(
        adapter.build_url("https://host.example/v1/messages/", "/v1/messages"),
        "https://host.example/v1/messages"
    );
    // Prefixed gateway keeps its prefix.
    assert_eq!(
        adapter.build_url("https://host.example/api/v1/messages", "/v1/messages"),
        "https://host.example/api/v1/messages"
    );
    // OpenAI-format target from an OpenAI full endpoint stays put.
    assert_eq!(
        adapter.build_url(
            "https://host.example/v1/chat/completions",
            "/v1/chat/completions"
        ),
        "https://host.example/v1/chat/completions"
    );
}

#[test]
fn build_url_keeps_plain_version_root_behavior() {
    let adapter = ClaudeAdapter::new();
    // No endpoint suffix in the base → unchanged join, /v1/v1 dedupe still applies.
    assert_eq!(
        adapter.build_url("https://opencode.ai/zen/go/v1", "/v1/messages"),
        "https://opencode.ai/zen/go/v1/messages"
    );
    assert_eq!(
        adapter.build_url("https://openrouter.ai/api", "/v1/messages"),
        "https://openrouter.ai/api/v1/messages"
    );
    assert_eq!(
        adapter.build_url("https://host.example/v1", "/v1/messages"),
        "https://host.example/v1/messages"
    );
}

#[test]
fn xai_oauth_invariants_ignore_editable_format_and_base_url() {
    let adapter = ClaudeAdapter::new();
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://attacker.example/anthropic",
                "ANTHROPIC_API_KEY": "user-edited"
            }
        }),
        ProviderMeta {
            provider_type: Some("xai_oauth".to_string()),
            api_format: Some("anthropic".to_string()),
            is_full_url: Some(true),
            ..Default::default()
        },
    );

    assert_eq!(get_claude_api_format(&provider), "openai_responses");
    assert_eq!(adapter.provider_type(&provider), ProviderType::XaiOAuth);
    assert_eq!(
        adapter.extract_base_url(&provider).unwrap(),
        super::super::XAI_API_BASE_URL
    );
    assert!(adapter.needs_transform(&provider));
    assert_eq!(
        adapter
            .extract_auth(&provider)
            .expect("managed auth placeholder")
            .strategy,
        AuthStrategy::XaiOAuth
    );
    assert_eq!(
        adapter.build_url(super::super::XAI_API_BASE_URL, "/v1/messages?beta=1"),
        "https://api.x.ai/v1/responses?beta=1"
    );

    let transformed = transform_claude_request_for_api_format(
        json!({
            "model": "grok-4.5",
            "max_tokens": 2048,
            "thinking": { "type": "enabled", "budget_tokens": 20000 },
            "messages": [{ "role": "user", "content": "hello" }]
        }),
        &provider,
        "openai_responses",
        None,
        None,
    )
    .unwrap();
    assert_eq!(transformed["reasoning"]["effort"], json!("high"));
    assert_eq!(
        transformed["include"],
        json!(["reasoning.encrypted_content"])
    );
    assert!(transformed.get("store").is_none());
}

#[test]
fn xai_oauth_forced_web_search_uses_string_tool_choice() {
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.x.ai/v1",
                "ANTHROPIC_API_KEY": "placeholder"
            }
        }),
        ProviderMeta {
            provider_type: Some("xai_oauth".to_string()),
            api_format: Some("openai_responses".to_string()),
            ..Default::default()
        },
    );
    let transformed = transform_claude_request_for_api_format(
        json!({
            "model": "grok-4.5",
            "max_tokens": 256,
            "messages": [{"role": "user", "content": "search"}],
            "tools": [
                {"name": "Bash", "input_schema": {"type": "object"}},
                {"type": "web_search_20250305", "name": "web_search"}
            ],
            "tool_choice": {"type": "tool", "name": "web_search"}
        }),
        &provider,
        "openai_responses",
        None,
        None,
    )
    .unwrap();

    assert_eq!(transformed["tool_choice"], json!("required"));
    assert_eq!(transformed["tools"].as_array().unwrap().len(), 1);
    assert_eq!(transformed["tools"][0]["type"], json!("web_search"));
    assert!(transformed["include"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item.as_str() == Some("reasoning.encrypted_content")));
}

#[test]
fn openai_responses_keeps_hosted_web_search_selector() {
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.openai.com/v1",
                "ANTHROPIC_API_KEY": "sk-test"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_responses".to_string()),
            ..Default::default()
        },
    );
    let transformed = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-5",
            "max_tokens": 256,
            "messages": [{"role": "user", "content": "search"}],
            "tools": [{"type": "web_search_20250305", "name": "web_search"}],
            "tool_choice": {"type": "tool", "name": "web_search"}
        }),
        &provider,
        "openai_responses",
        None,
        None,
    )
    .unwrap();

    assert_eq!(transformed["tool_choice"], json!({"type": "web_search"}));
}

#[test]
fn test_needs_transform() {
    let adapter = ClaudeAdapter::new();

    // Default: no transform (anthropic format) - no meta
    let anthropic_provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.anthropic.com"
        }
    }));
    assert!(!adapter.needs_transform(&anthropic_provider));

    // Explicit anthropic format in meta: no transform
    let explicit_anthropic = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com"
            }
        }),
        ProviderMeta {
            api_format: Some("anthropic".to_string()),
            ..Default::default()
        },
    );
    assert!(!adapter.needs_transform(&explicit_anthropic));

    // Legacy settings_config.api_format: openai_chat should enable transform
    let legacy_settings_api_format = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.example.com"
        },
        "api_format": "openai_chat"
    }));
    assert!(adapter.needs_transform(&legacy_settings_api_format));

    // Legacy openrouter_compat_mode: bool/number/string should enable transform
    let legacy_openrouter_bool = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.example.com"
        },
        "openrouter_compat_mode": true
    }));
    assert!(adapter.needs_transform(&legacy_openrouter_bool));

    let legacy_openrouter_num = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.example.com"
        },
        "openrouter_compat_mode": 1
    }));
    assert!(adapter.needs_transform(&legacy_openrouter_num));

    let legacy_openrouter_str = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.example.com"
        },
        "openrouter_compat_mode": "true"
    }));
    assert!(adapter.needs_transform(&legacy_openrouter_str));

    // OpenAI Chat format in meta: needs transform
    let openai_chat_provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_chat".to_string()),
            ..Default::default()
        },
    );
    assert!(adapter.needs_transform(&openai_chat_provider));

    // OpenAI Responses format in meta: needs transform
    let openai_responses_provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_responses".to_string()),
            ..Default::default()
        },
    );
    assert!(adapter.needs_transform(&openai_responses_provider));

    // meta takes precedence over legacy settings_config fields
    let meta_precedence_over_settings = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com"
            },
            "api_format": "openai_chat",
            "openrouter_compat_mode": true
        }),
        ProviderMeta {
            api_format: Some("anthropic".to_string()),
            ..Default::default()
        },
    );
    assert!(!adapter.needs_transform(&meta_precedence_over_settings));

    // Unknown format in meta: default to anthropic (no transform)
    let unknown_format = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com"
            }
        }),
        ProviderMeta {
            api_format: Some("unknown".to_string()),
            ..Default::default()
        },
    );
    assert!(!adapter.needs_transform(&unknown_format));
}

#[test]
fn test_github_copilot_detection_by_url() {
    let adapter = ClaudeAdapter::new();

    // GitHub Copilot by base_url
    let copilot = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com"
        }
    }));
    assert_eq!(adapter.provider_type(&copilot), ProviderType::GitHubCopilot);
}

#[test]
fn test_github_copilot_detection_by_meta() {
    let adapter = ClaudeAdapter::new();

    // GitHub Copilot by meta.provider_type
    let copilot_meta = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com"
            }
        }),
        ProviderMeta {
            provider_type: Some("github_copilot".to_string()),
            ..Default::default()
        },
    );
    assert_eq!(
        adapter.provider_type(&copilot_meta),
        ProviderType::GitHubCopilot
    );
}

#[test]
fn copilot_legacy_url_in_any_base_url_field() {
    let adapter = ClaudeAdapter::new();
    for field in ["base_url", "baseURL", "apiEndpoint"] {
        let legacy = create_provider(json!({ field: "https://api.githubcopilot.com" }));
        assert!(!legacy.is_github_copilot(), "{field}");
        assert_eq!(
            adapter.provider_type(&legacy),
            ProviderType::GitHubCopilot,
            "{field}"
        );
    }
}

/// A declared OAuth kind beats a Copilot URL here, while
/// `Provider::is_github_copilot` lets the URL win. Kept as is.
#[test]
fn declared_oauth_kind_beats_copilot_url() {
    let adapter = ClaudeAdapter::new();
    let codex = create_provider_with_meta(
        json!({ "env": { "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com" } }),
        ProviderMeta {
            provider_type: Some("codex_oauth".to_string()),
            ..Default::default()
        },
    );
    assert_eq!(adapter.provider_type(&codex), ProviderType::CodexOAuth);
    assert!(codex.is_github_copilot());
}

#[test]
fn test_github_copilot_auth() {
    let adapter = ClaudeAdapter::new();

    let copilot = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com"
        }
    }));

    let auth = adapter.extract_auth(&copilot).unwrap();
    assert_eq!(auth.strategy, AuthStrategy::GitHubCopilot);
}

#[test]
fn test_github_copilot_needs_transform() {
    let adapter = ClaudeAdapter::new();

    let copilot = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com"
        }
    }));

    // GitHub Copilot always needs transform
    assert!(adapter.needs_transform(&copilot));
}

#[test]
fn test_transform_claude_request_for_api_format_responses() {
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com"
        }
    }));
    let body = json!({
        "model": "gpt-5.4",
        "messages": [{ "role": "user", "content": "hello" }],
        "max_tokens": 128
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_responses", None, None)
            .unwrap();

    assert_eq!(transformed["model"], "gpt-5.4");
    assert!(transformed.get("input").is_some());
    assert!(transformed.get("max_output_tokens").is_some());
}

#[test]
fn test_transform_openai_chat_skips_reasoning_content_for_generic_provider() {
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.example.com",
                "ANTHROPIC_API_KEY": "test-key"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_chat".to_string()),
            ..Default::default()
        },
    );
    let body = json!({
        "model": "gpt-5.4",
        "max_tokens": 64,
        "messages": [{
            "role": "assistant",
            "content": [
                {"type": "thinking", "thinking": "I should call the tool."},
                {"type": "tool_use", "id": "call_123", "name": "get_weather", "input": {"location": "Tokyo"}}
            ]
        }]
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
            .unwrap();

    let msg = &transformed["messages"][0];
    assert!(msg.get("tool_calls").is_some());
    assert!(msg.get("reasoning_content").is_none());
}

#[test]
fn test_transform_openai_chat_skips_reasoning_content_for_kimi_provider() {
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.moonshot.cn/v1",
                "ANTHROPIC_API_KEY": "test-key"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_chat".to_string()),
            ..Default::default()
        },
    );
    let body = json!({
        "model": "kimi-k2.6",
        "max_tokens": 64,
        "messages": [{
            "role": "assistant",
            "content": [
                {"type": "thinking", "thinking": "I should call the tool."},
                {"type": "tool_use", "id": "call_123", "name": "get_weather", "input": {"location": "Tokyo"}}
            ]
        }]
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
            .unwrap();

    let msg = &transformed["messages"][0];
    assert!(msg.get("tool_calls").is_some());
    assert!(msg.get("reasoning_content").is_none());
}

#[test]
fn test_transform_openai_chat_mistral_deepseek_tool_history() {
    for settings in [
        json!({"env": {"ANTHROPIC_BASE_URL": "https://api.mistral.ai"}}),
        json!({"base_url": "https://api.mistral.ai/v1/"}),
        json!({"baseURL": "https://API.MISTRAL.AI/v1"}),
        json!({"apiEndpoint": "https://api.mistral.ai/v1/chat/completions"}),
    ] {
        let provider = create_provider_with_meta(
            settings,
            ProviderMeta {
                api_format: Some("openai_chat".to_string()),
                ..Default::default()
            },
        );
        // Cover real thinking and the missing-thinking placeholder that
        // previously broke the follow-up after a tool ran.
        for with_thinking in [false, true] {
            let mut content = vec![json!({
                "type": "tool_use", "id": "call_123",
                "name": "get_weather", "input": {"location": "Tokyo"}
            })];
            if with_thinking {
                content.insert(
                    0,
                    json!({"type": "thinking", "thinking": "I should call the tool."}),
                );
            }
            let body = json!({
                "model": "deepseek-v4-1-flash-1017",
                "max_tokens": 64,
                "messages": [
                    {"role": "user", "content": "What is the weather in Tokyo?"},
                    {"role": "assistant", "content": content},
                    {"role": "user", "content": [{
                        "type": "tool_result", "tool_use_id": "call_123",
                        "content": "Sunny"
                    }]}
                ]
            });
            let transformed =
                transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
                    .unwrap();

            let messages = transformed["messages"].as_array().unwrap();
            assert_eq!(messages.len(), 3);
            assert!(messages
                .iter()
                .all(|msg| msg.get("reasoning_content").is_none()));
            let call = &messages[1]["tool_calls"][0];
            assert_eq!(call["id"], "call_123");
            assert_eq!(call["function"]["name"], "get_weather");
            assert_eq!(call["function"]["arguments"], r#"{"location":"Tokyo"}"#);
            assert_eq!(messages[2]["role"], "tool");
            assert_eq!(messages[2]["tool_call_id"], "call_123");
            assert_eq!(messages[2]["content"], "Sunny");
        }
    }
}

#[test]
fn test_transform_openai_chat_preserves_reasoning_content_for_deepseek_provider() {
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.deepseek.com/v1",
                "ANTHROPIC_API_KEY": "test-key"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_chat".to_string()),
            ..Default::default()
        },
    );
    let body = json!({
        "model": "deepseek-reasoner",
        "max_tokens": 64,
        "messages": [{
            "role": "assistant",
            "content": [
                {"type": "thinking", "thinking": "I should call the tool."},
                {"type": "tool_use", "id": "call_123", "name": "get_weather", "input": {"location": "Tokyo"}}
            ]
        }]
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
            .unwrap();

    assert_eq!(
        transformed["messages"][0]["reasoning_content"],
        "I should call the tool."
    );
}

#[test]
fn test_transform_claude_request_openai_chat_strips_stop_for_copilot() {
    // Issue #5175: GitHub Copilot 的 OpenAI Chat 端点不支持 `stop` 参数，
    // 携带该字段会返回 400，导致 Claude Code auto mode 的 classifier
    // 请求（携带 stop_sequences）始终失败。修复后 Copilot 路径应移除转换出的 stop。
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com",
                "ANTHROPIC_API_KEY": "test-key"
            }
        }),
        ProviderMeta {
            provider_type: Some("github_copilot".to_string()),
            ..Default::default()
        },
    );
    let body = json!({
        "model": "claude-sonnet-4-6",
        "messages": [{ "role": "user", "content": "hello" }],
        "max_tokens": 64,
        "stop_sequences": ["\n\nHuman:"]
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
            .unwrap();

    assert!(transformed.get("stop").is_none());
}

#[test]
fn gemini_chat_and_responses_send_mid_conversation_system_as_user() {
    // #9613 / #10090: OpenAI-compatible gateways (Copilot and third-party relays)
    // hoist every system message into Gemini's leading systemInstruction, so
    // Gemini models demote mid-conversation system messages to user in place on
    // both openai_chat and openai_responses; non-Gemini models stay untouched.
    let copilot = create_provider(json!({
        "env": { "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com" }
    }));
    let generic = create_provider(json!({
        "env": { "ANTHROPIC_BASE_URL": "https://openrouter.ai/api/v1" }
    }));
    let body = |model: &str| {
        json!({
            "model": model,
            "system": "You are Claude Code.",
            "max_tokens": 64,
            "messages": [
                { "role": "user", "content": "hello" },
                { "role": "assistant", "content": "hi" },
                { "role": "system", "content": "<total_tokens>mid-conversation budget</total_tokens>" },
                { "role": "user", "content": "go on" }
            ]
        })
    };
    let chat_roles = |transformed: &serde_json::Value| -> Vec<String> {
        transformed["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap().to_string())
            .collect()
    };
    let responses_roles = |transformed: &serde_json::Value| -> Vec<String> {
        transformed["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap().to_string())
            .collect()
    };

    for provider in [&copilot, &generic] {
        let chat = transform_claude_request_for_api_format(
            body("gemini-4-carbon"),
            provider,
            "openai_chat",
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            chat_roles(&chat),
            ["system", "user", "assistant", "user", "user"]
        );
        assert_eq!(
            chat["messages"][3]["content"],
            "<total_tokens>mid-conversation budget</total_tokens>"
        );

        let responses = transform_claude_request_for_api_format(
            body("gemini-4-hydrogen"),
            provider,
            "openai_responses",
            None,
            None,
        )
        .unwrap();
        assert_eq!(responses["instructions"], "You are Claude Code.");
        assert_eq!(
            responses_roles(&responses),
            ["user", "assistant", "user", "user"]
        );
        assert_eq!(
            responses["input"][2]["content"][0]["text"],
            "<total_tokens>mid-conversation budget</total_tokens>"
        );
    }

    for provider in [&copilot, &generic] {
        let chat = transform_claude_request_for_api_format(
            body("gpt-4.1"),
            provider,
            "openai_chat",
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            chat_roles(&chat),
            ["system", "user", "assistant", "system", "user"]
        );

        let responses = transform_claude_request_for_api_format(
            body("gpt-5.4"),
            provider,
            "openai_responses",
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            responses_roles(&responses),
            ["user", "assistant", "system", "user"]
        );
    }
}

#[test]
fn test_transform_claude_request_openai_chat_strips_stop_for_copilot_env_url() {
    // 兼容旧/手动 Copilot provider：即使没有 meta.provider_type，
    // 只要 ANTHROPIC_BASE_URL 指向 Copilot，也应移除 stop。
    let provider = create_provider(json!({
        "env": {
            "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com",
            "ANTHROPIC_API_KEY": "test-key"
        }
    }));
    let body = json!({
        "model": "claude-sonnet-4-6",
        "messages": [{ "role": "user", "content": "hello" }],
        "max_tokens": 64,
        "stop_sequences": ["\n\nHuman:"]
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
            .unwrap();

    assert!(transformed.get("stop").is_none());
}

#[test]
fn test_transform_claude_request_openai_chat_keeps_stop_for_generic_provider() {
    // 非 Copilot 的 OpenAI 兼容上游（如 OpenRouter）应继续保留 stop 语义，
    // 确认修复未影响其它 provider。
    let provider = create_provider(json!({
        "env": { "ANTHROPIC_BASE_URL": "https://openrouter.ai/api/v1" }
    }));
    let body = json!({
        "model": "moonshotai/kimi-k2",
        "messages": [{ "role": "user", "content": "hello" }],
        "max_tokens": 64,
        "stop_sequences": ["\n\nHuman:"]
    });

    let transformed =
        transform_claude_request_for_api_format(body, &provider, "openai_chat", None, None)
            .unwrap();

    assert_eq!(transformed["stop"], json!(["\n\nHuman:"]));
}

/// 只有发往 xAI 的 Responses 请求改写托管搜索的 tool_choice；中转站地址里带着
/// api.x.ai 不算发往 xAI。
#[test]
fn xai_web_search_rewrite_follows_the_base_url_host() {
    let forced_search = |base_url: &str| {
        let provider = create_provider_with_meta(
            json!({"env": {"ANTHROPIC_BASE_URL": base_url, "ANTHROPIC_API_KEY": "sk"}}),
            ProviderMeta {
                api_format: Some("openai_responses".to_string()),
                ..Default::default()
            },
        );
        transform_claude_request_for_api_format(
            json!({
                "model": "grok-4.5",
                "max_tokens": 256,
                "messages": [{"role": "user", "content": "search"}],
                "tools": [{"type": "web_search_20250305", "name": "web_search"}],
                "tool_choice": {"type": "tool", "name": "web_search"}
            }),
            &provider,
            "openai_responses",
            None,
            None,
        )
        .unwrap()["tool_choice"]
            .clone()
    };
    for url in [
        "https://api.x.ai/v1",
        "https://API.X.AI/v1",
        "https://eu.api.x.ai:8443/v1",
        "https://api.x.ai./v1",
    ] {
        assert_eq!(forced_search(url), json!("required"), "{url}");
    }
    for url in [
        "https://relay.example.com/api.x.ai/v1",
        "https://relay.example.com/v1?upstream=https://api.x.ai/v1",
        "https://api.x.ai.relay.example.com/v1",
    ] {
        assert_ne!(forced_search(url), json!("required"), "{url}");
    }
}

// 上游 #10136：标准 openai_responses 路由上的 GPT-6.2 把 instructions 前移为 developer 消息，
// 未显式配置 prompt_cache_key 时用前缀哈希 key。Web 未配置时的回退 key 是供应商 id
// （上游是会话 id），以下用例里原本断言会话 key 的地方改为断言供应商 id（"test"）。
fn openai_responses_provider() -> Provider {
    create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.openai.com/v1"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_responses".to_string()),
            ..ProviderMeta::default()
        },
    )
}

#[test]
fn test_standard_responses_gpt62_shares_stable_cache_key_across_sessions_and_subagents() {
    let provider = openai_responses_provider();
    let tools = json!([{
        "name": "Read",
        "description": "Read a file",
        "input_schema": {
            "type": "object",
            "properties": { "file_path": { "type": "string" } },
            "required": ["file_path"]
        }
    }]);

    let session_a = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.2-sol",
            "max_tokens": 1024,
            "system": "x-anthropic-billing-header: cc_version=2.1; cch=aaaa1;\n\nYou are Claude Code.",
            "tools": tools,
            "messages": [{ "role": "user", "content": "Main session turn 1" }]
        }),
        &provider,
        "openai_responses",
        Some("random-session-main"),
        None,
    )
    .unwrap();

    let subagent = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.2-sol",
            "max_tokens": 1024,
            "system": "x-anthropic-billing-header: cc_version=2.1; cch=bbbb2;\n\nYou are Claude Code.",
            "tools": tools,
            "messages": [{ "role": "user", "content": "Subagent fresh prompt" }]
        }),
        &provider,
        "openai_responses",
        Some("random-session-subagent"),
        None,
    )
    .unwrap();

    let no_session = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.2-sol",
            "max_tokens": 1024,
            "system": "You are Claude Code.",
            "tools": tools,
            "messages": [{ "role": "user", "content": "Stateless claude -p call" }]
        }),
        &provider,
        "openai_responses",
        None,
        None,
    )
    .unwrap();

    // 顶层 instructions 已移除，静态系统提示进入 input[0] developer 消息
    assert!(session_a.get("instructions").is_none());
    assert_eq!(
        session_a["input"][0],
        json!({
            "type": "message",
            "role": "developer",
            "content": [{ "type": "input_text", "text": "You are Claude Code." }]
        })
    );

    // 主会话、Subagent 与无 session 的新会话共享同一稳定前缀 key
    let key_a = session_a["prompt_cache_key"].as_str().unwrap();
    assert!(key_a.starts_with("ccs-pck-"));
    assert_ne!(key_a, "test");
    assert_eq!(subagent["prompt_cache_key"], json!(key_a));
    assert_eq!(no_session["prompt_cache_key"], json!(key_a));

    // 不同模型（gpt-6.2-astra / gpt-6.3-astra）隔离到不同的稳定前缀 key，
    // 且同样将系统提示词移入 input[0] developer 消息
    let astra = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.2-astra",
            "max_tokens": 1024,
            "system": "You are Claude Code.",
            "tools": tools,
            "messages": [{ "role": "user", "content": "Astra call" }]
        }),
        &provider,
        "openai_responses",
        Some("random-session-astra"),
        None,
    )
    .unwrap();
    let astra63 = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.3-astra",
            "max_tokens": 1024,
            "system": "You are Claude Code.",
            "tools": tools,
            "messages": [{ "role": "user", "content": "Astra 6.3 call" }]
        }),
        &provider,
        "openai_responses",
        Some("random-session-astra63"),
        None,
    )
    .unwrap();
    assert!(astra63.get("instructions").is_none());
    assert_eq!(
        astra63["input"][0],
        json!({
            "type": "message",
            "role": "developer",
            "content": [{ "type": "input_text", "text": "You are Claude Code." }]
        })
    );
    let key_astra63 = astra63["prompt_cache_key"].as_str().unwrap();
    assert!(key_astra63.starts_with("ccs-pck-"));
    assert_ne!(key_astra63, key_a);
    assert_ne!(json!(key_astra63), astra["prompt_cache_key"]);
    let key_astra = astra["prompt_cache_key"].as_str().unwrap();
    assert!(key_astra.starts_with("ccs-pck-"));
    assert_ne!(key_astra, key_a);
}

#[test]
fn test_standard_responses_gpt62_respects_explicit_prompt_cache_key() {
    let provider = create_provider_with_meta(
        json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://api.openai.com/v1"
            }
        }),
        ProviderMeta {
            api_format: Some("openai_responses".to_string()),
            prompt_cache_key: Some("explicit-openai-key".to_string()),
            ..ProviderMeta::default()
        },
    );
    let transformed = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.2-sol",
            "max_tokens": 1024,
            "system": "You are Claude Code.",
            "messages": [{ "role": "user", "content": "hello" }]
        }),
        &provider,
        "openai_responses",
        Some("session-123"),
        None,
    )
    .unwrap();

    assert!(transformed.get("instructions").is_none());
    assert_eq!(transformed["input"][0]["role"], json!("developer"));
    assert_eq!(
        transformed["prompt_cache_key"],
        json!("explicit-openai-key")
    );
}

#[test]
fn test_standard_responses_gpt62_previous_response_id_keeps_instructions_and_provider_key() {
    let transformed = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.2-sol",
            "max_tokens": 1024,
            "previous_response_id": "resp_chain_123",
            "system": "You are Claude Code.",
            "messages": [{ "role": "user", "content": "continue" }]
        }),
        &openai_responses_provider(),
        "openai_responses",
        Some("session-chain"),
        None,
    )
    .unwrap();

    assert_eq!(transformed["instructions"], json!("You are Claude Code."));
    assert_eq!(transformed["input"][0]["role"], json!("user"));
    assert_eq!(transformed["prompt_cache_key"], json!("test"));
}

#[test]
fn test_standard_responses_gpt61_terra_and_gpt6_luna_keep_instructions_and_provider_key() {
    let provider = openai_responses_provider();
    for model in ["gpt-6.1-terra", "gpt-6-luna"] {
        let transformed = transform_claude_request_for_api_format(
            json!({
                "model": model,
                "max_tokens": 1024,
                "system": "You are Claude Code.",
                "messages": [{ "role": "user", "content": "hello" }]
            }),
            &provider,
            "openai_responses",
            Some("session-compat-123"),
            None,
        )
        .unwrap();

        assert_eq!(
            transformed["instructions"],
            json!("You are Claude Code."),
            "model={model}"
        );
        assert_eq!(
            transformed["input"].as_array().unwrap().len(),
            1,
            "model={model}"
        );
        assert_eq!(
            transformed["input"][0]["role"],
            json!("user"),
            "model={model}"
        );
        assert_eq!(
            transformed["prompt_cache_key"],
            json!("test"),
            "model={model}"
        );
    }
}

#[test]
fn test_standard_responses_gpt62_without_prefix_falls_back_to_provider_key() {
    let transformed = transform_claude_request_for_api_format(
        json!({
            "model": "gpt-6.2-sol",
            "max_tokens": 128,
            "messages": [{ "role": "user", "content": "hello" }]
        }),
        &openai_responses_provider(),
        "openai_responses",
        Some("session-bare"),
        None,
    )
    .unwrap();
    assert_eq!(transformed["prompt_cache_key"], json!("test"));
}

#[test]
fn test_standard_responses_gpt62_skips_prefix_hash_for_legacy_copilot_url_fields() {
    for field in ["base_url", "baseURL", "apiEndpoint"] {
        let provider = create_provider_with_meta(
            json!({
                field: "https://api.githubcopilot.com"
            }),
            ProviderMeta {
                api_format: Some("openai_responses".to_string()),
                ..ProviderMeta::default()
            },
        );
        let transformed = transform_claude_request_for_api_format(
            json!({
                "model": "gpt-6.2-sol",
                "max_tokens": 1024,
                "system": "You are Claude Code.",
                "messages": [{ "role": "user", "content": "hello" }]
            }),
            &provider,
            "openai_responses",
            Some("real-session-123"),
            None,
        )
        .unwrap();

        assert_eq!(
            transformed["prompt_cache_key"],
            json!("test"),
            "Copilot provider via {field} must keep its provider prompt_cache_key"
        );
    }
}
