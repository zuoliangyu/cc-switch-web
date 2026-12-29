//! 流式健康检查服务
//!
//! 使用流式 API 进行快速健康检查，只需接收首个 chunk 即判定成功。

use futures::StreamExt;
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Instant;

use crate::app_config::AppType;
use crate::error::AppError;
use crate::provider::Provider;
use crate::proxy::error::NetworkErrorKind;
use crate::proxy::gemini_url::{normalize_gemini_model_id, resolve_gemini_native_url};
use crate::proxy::providers::copilot_auth;
use crate::proxy::providers::transform::anthropic_to_openai_with_reasoning_content;
use crate::proxy::providers::transform_gemini::anthropic_to_gemini_with_shadow;
use crate::proxy::providers::transform_responses::anthropic_to_responses;
use crate::proxy::providers::{
    get_adapter, AuthInfo, AuthStrategy, ClaudeAdapter, ProviderAdapter,
};

/// 健康状态枚举
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Operational,
    Degraded,
    Failed,
}

/// 流式检查配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamCheckConfig {
    pub timeout_secs: u64,
    pub max_retries: u32,
    pub degraded_threshold_ms: u64,
    /// Claude 测试模型
    pub claude_model: String,
    /// Codex 测试模型
    pub codex_model: String,
    /// Gemini 测试模型
    pub gemini_model: String,
    /// 检查提示词
    #[serde(default = "default_test_prompt")]
    pub test_prompt: String,
}

fn default_test_prompt() -> String {
    "Who are you?".to_string()
}

impl Default for StreamCheckConfig {
    fn default() -> Self {
        Self {
            timeout_secs: 45,
            max_retries: 2,
            degraded_threshold_ms: 6000,
            claude_model: "claude-haiku-4-5-20251001".to_string(),
            codex_model: "gpt-5.4@low".to_string(),
            gemini_model: "gemini-3-flash-preview".to_string(),
            test_prompt: default_test_prompt(),
        }
    }
}

/// 流式检查结果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamCheckResult {
    pub status: HealthStatus,
    pub success: bool,
    pub message: String,
    pub response_time_ms: Option<u64>,
    pub http_status: Option<u16>,
    pub model_used: String,
    pub tested_at: i64,
    pub retry_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_category: Option<String>,
    /// 连不上时的原因分类，前端据此挑提示；连上了或不是网络错误时为空
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<NetworkErrorKind>,
}

/// 流式健康检查服务
pub struct StreamCheckService;

impl StreamCheckService {
    /// 执行流式健康检查（带重试）
    ///
    /// 如果 Provider 配置了单独的测试配置（meta.testConfig），则使用该配置覆盖全局配置
    pub async fn check_with_retry(
        app_type: &AppType,
        provider: &Provider,
        config: &StreamCheckConfig,
        auth_override: Option<AuthInfo>,
        base_url_override: Option<String>,
        claude_api_format_override: Option<String>,
    ) -> Result<StreamCheckResult, AppError> {
        // 合并供应商单独配置和全局配置
        let effective_config = Self::merge_provider_config(provider, config);
        let mut last_result = None;

        for attempt in 0..=effective_config.max_retries {
            let result = Self::check_once(
                app_type,
                provider,
                &effective_config,
                auth_override.clone(),
                base_url_override.clone(),
                claude_api_format_override.clone(),
            )
            .await;

            match &result {
                Ok(r) if r.success => {
                    return Ok(StreamCheckResult {
                        retry_count: attempt,
                        ..r.clone()
                    });
                }
                Ok(r) => {
                    // 失败但非异常，判断是否重试
                    if Self::should_retry(r) && attempt < effective_config.max_retries {
                        last_result = Some(r.clone());
                        continue;
                    }
                    return Ok(StreamCheckResult {
                        retry_count: attempt,
                        ..r.clone()
                    });
                }
                Err(e) => {
                    if Self::is_timeout_message(&e.to_string())
                        && attempt < effective_config.max_retries
                    {
                        continue;
                    }
                    return Err(AppError::Message(e.to_string()));
                }
            }
        }

        Ok(last_result.unwrap_or_else(|| StreamCheckResult {
            status: HealthStatus::Failed,
            success: false,
            message: "Check failed".to_string(),
            response_time_ms: None,
            http_status: None,
            model_used: String::new(),
            tested_at: chrono::Utc::now().timestamp(),
            retry_count: effective_config.max_retries,
            error_category: None,
            error_kind: None,
        }))
    }

    /// 合并供应商单独配置和全局配置
    ///
    /// 如果供应商配置了 meta.testConfig 且 enabled 为 true，则使用供应商配置覆盖全局配置
    fn merge_provider_config(
        provider: &Provider,
        global_config: &StreamCheckConfig,
    ) -> StreamCheckConfig {
        let test_config = provider
            .meta
            .as_ref()
            .and_then(|m| m.test_config.as_ref())
            .filter(|tc| tc.enabled);

        match test_config {
            Some(tc) => StreamCheckConfig {
                timeout_secs: tc.timeout_secs.unwrap_or(global_config.timeout_secs),
                max_retries: tc.max_retries.unwrap_or(global_config.max_retries),
                degraded_threshold_ms: tc
                    .degraded_threshold_ms
                    .unwrap_or(global_config.degraded_threshold_ms),
                claude_model: tc
                    .test_model
                    .clone()
                    .unwrap_or_else(|| global_config.claude_model.clone()),
                codex_model: tc
                    .test_model
                    .clone()
                    .unwrap_or_else(|| global_config.codex_model.clone()),
                gemini_model: tc
                    .test_model
                    .clone()
                    .unwrap_or_else(|| global_config.gemini_model.clone()),
                test_prompt: tc
                    .test_prompt
                    .clone()
                    .unwrap_or_else(|| global_config.test_prompt.clone()),
            },
            None => global_config.clone(),
        }
    }

    fn custom_user_agent(provider: &Provider) -> Option<reqwest::header::HeaderValue> {
        provider
            .meta
            .as_ref()
            .and_then(|meta| meta.custom_user_agent_header().ok().flatten())
    }

    /// 单次流式检查
    async fn check_once(
        app_type: &AppType,
        provider: &Provider,
        config: &StreamCheckConfig,
        auth_override: Option<AuthInfo>,
        base_url_override: Option<String>,
        claude_api_format_override: Option<String>,
    ) -> Result<StreamCheckResult, AppError> {
        let start = Instant::now();

        // MiniMax Code 由其原生运行时直连上游，界面不提供连通性测试（上游 06082e18）。
        if matches!(app_type, AppType::Mcode) {
            return Err(AppError::InvalidInput(
                "MiniMax Code providers do not support stream checks".to_string(),
            ));
        }
        // Kimi Code 同样由原生运行时直连，上游没有为它提供连通性测试（e4873bc8）。
        if matches!(app_type, AppType::Kimi) {
            return Err(AppError::InvalidInput(
                "Kimi Code providers do not support stream checks".to_string(),
            ));
        }
        // WorkBuddy 的模型由桌面端自己直连，同样不做连通性测试。
        if matches!(app_type, AppType::WorkBuddy) {
            return Err(AppError::InvalidInput(
                "WorkBuddy providers do not support stream checks".to_string(),
            ));
        }
        // CodeBuddy 同样由 CLI 自己直连模型（前端 supportsConnectivityCheck 也排除了它）。
        if matches!(app_type, AppType::Codebuddy) {
            return Err(AppError::InvalidInput(
                "CodeBuddy providers do not support stream checks".to_string(),
            ));
        }
        // Step Code 官方卡由 `step` 用自己的登录直连，没有可检测的端点；自带模型卡照常检测。
        if matches!(app_type, AppType::StepCode)
            && crate::stepcode_config::is_official_provider(provider)
        {
            return Err(AppError::InvalidInput(
                "Step Code official accounts do not support stream checks".to_string(),
            ));
        }

        if matches!(
            app_type,
            AppType::OpenCode
                | AppType::OpenClaw
                | AppType::Hermes
                | AppType::Pi
                | AppType::Omp
                | AppType::ZCode
                | AppType::Qoder
                | AppType::StepCode
        ) {
            return Self::check_once_without_adapter(app_type, provider, config, start).await;
        }

        // GitHub Copilot CLI：官方卡走 Copilot 自己的 GitHub 登录，没有可检测的端点（上游同样
        // 拒绝）；自带模型卡按 `provider` 节点的协议直接检测那个地址。
        if matches!(app_type, AppType::Copilot) {
            if crate::services::provider::copilot_direct::is_official(provider) {
                return Err(AppError::Message(
                    "Official providers do not expose a reachability-check target".to_string(),
                ));
            }
            return Self::check_once_without_adapter(app_type, provider, config, start).await;
        }

        // DeepSeek Harness 没有代理适配器，上游同样不做连通检测。
        if matches!(app_type, AppType::Dsh) {
            return Err(AppError::InvalidInput(
                "dsh does not support proxy adapters".to_string(),
            ));
        }

        // Antigravity 的官方登录卡走 agy 自己的登录，没有可检测的端点（上游同样拒绝）。
        if matches!(app_type, AppType::Agy)
            && crate::services::provider::agy_direct::is_official(provider)
        {
            return Err(AppError::Message(
                "Official providers do not expose a reachability-check target".to_string(),
            ));
        }

        let adapter = get_adapter(app_type);

        let base_url = match base_url_override {
            Some(base_url) => base_url,
            // agy 的 settings 与 Gemini 同形；未配置端点时 agy 自身走 Google 默认端点，这里保持一致
            None if matches!(app_type, AppType::Agy) => adapter
                .extract_base_url(provider)
                .ok()
                .filter(|url| !url.trim().is_empty())
                .unwrap_or_else(|| "https://generativelanguage.googleapis.com".to_string()),
            None => adapter
                .extract_base_url(provider)
                .map_err(|e| AppError::Message(format!("Failed to extract base_url: {e}")))?,
        };

        let auth = auth_override
            .or_else(|| adapter.extract_auth(provider))
            .ok_or_else(|| AppError::Message("API Key not found".to_string()))?;

        // 获取 HTTP 客户端：优先使用供应商单独代理配置，否则使用全局客户端（本机地址直连）
        let proxy_config = provider.meta.as_ref().and_then(|m| m.proxy_config.as_ref());
        let client = crate::proxy::http_client::get_for_provider_url(proxy_config, &base_url);
        let request_timeout = std::time::Duration::from_secs(config.timeout_secs);

        let model_to_test = Self::resolve_test_model(app_type, provider, config);
        let test_prompt = &config.test_prompt;

        let result = match app_type {
            // C-Phase0 脚手架：claude-desktop 运行时尚未实现（Phase 0 下不可达）
            AppType::ClaudeDesktop => {
                unreachable!("claude-desktop 运行时尚未实现（C-Phase0 脚手架）")
            }
            AppType::Claude => {
                Self::check_claude_stream(
                    &client,
                    &base_url,
                    &auth,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                    provider,
                    claude_api_format_override.as_deref(),
                    None,
                )
                .await
            }
            AppType::Codex => {
                Self::check_codex_stream(
                    &client,
                    &base_url,
                    &auth,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                    provider,
                )
                .await
            }
            AppType::GrokBuild => {
                Self::check_codex_stream(
                    &client,
                    &base_url,
                    &auth,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                    provider,
                )
                .await
            }
            AppType::Gemini | AppType::Agy => {
                Self::check_gemini_stream(
                    &client,
                    &base_url,
                    &auth,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                    None,
                )
                .await
            }
            AppType::OpenCode
            | AppType::OpenClaw
            | AppType::Hermes
            | AppType::Pi
            | AppType::Mcode
            | AppType::Kimi
            | AppType::Omp
            | AppType::StepCode => {
                unreachable!("累加模式应用已通过 check_once_without_adapter 处理")
            }
            AppType::Dsh => {
                unreachable!("DeepSeek Harness 在入口处已拒绝")
            }
            AppType::WorkBuddy => {
                unreachable!("WorkBuddy 在入口处已拒绝")
            }
            AppType::Codebuddy => {
                unreachable!("CodeBuddy 在入口处已拒绝")
            }
            AppType::ZCode => {
                unreachable!("ZCode 已通过 check_once_without_adapter 处理")
            }
            AppType::Qoder => {
                unreachable!("Qoder CLI 已通过 check_once_without_adapter 处理")
            }
            AppType::Copilot => {
                unreachable!("Copilot CLI 已通过 check_once_without_adapter 处理")
            }
        };

        let response_time = start.elapsed().as_millis() as u64;
        Ok(Self::build_stream_check_result(
            result,
            response_time,
            config.degraded_threshold_ms,
            &model_to_test,
        ))
    }

    /// Claude 流式检查
    ///
    /// 根据供应商的 api_format 选择请求格式：
    /// - "anthropic" (默认): Anthropic Messages API (/v1/messages)
    /// - "openai_chat": OpenAI Chat Completions API (/v1/chat/completions)
    #[allow(clippy::too_many_arguments)]
    async fn check_claude_stream(
        client: &Client,
        base_url: &str,
        auth: &AuthInfo,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
        provider: &Provider,
        claude_api_format_override: Option<&str>,
        extra_headers: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Result<(u16, String), AppError> {
        let base = base_url.trim_end_matches('/');
        let is_github_copilot = auth.strategy == AuthStrategy::GitHubCopilot;

        // Detect api_format: meta.api_format > settings_config.api_format > default "anthropic"
        let api_format = provider
            .meta
            .as_ref()
            .and_then(|m| m.api_format.as_deref())
            .or_else(|| {
                provider
                    .settings_config
                    .get("api_format")
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("anthropic");

        let effective_api_format = claude_api_format_override.unwrap_or(api_format);

        let is_full_url = provider
            .meta
            .as_ref()
            .and_then(|meta| meta.is_full_url)
            .unwrap_or(false);
        let is_openai_chat = effective_api_format == "openai_chat";
        let is_openai_responses = effective_api_format == "openai_responses";
        let is_gemini_native = effective_api_format == "gemini_native";
        let url = Self::resolve_claude_stream_url(
            base,
            auth.strategy,
            effective_api_format,
            is_full_url,
            model,
        );

        let max_tokens = if is_openai_responses { 16 } else { 1 };

        // Build from Anthropic-native shape first, then convert for configured targets.
        let anthropic_body = json!({
            "model": model,
            "max_tokens": max_tokens,
            "messages": [{ "role": "user", "content": test_prompt }],
            "stream": true
        });
        let is_codex_oauth = provider.is_codex_oauth();

        let body = if is_openai_responses {
            anthropic_to_responses(anthropic_body, Some(&provider.id), is_codex_oauth, false)
                .map_err(|e| AppError::Message(format!("Failed to build test request: {e}")))?
        } else if is_gemini_native {
            anthropic_to_gemini_with_shadow(anthropic_body, None, None, None)
                .map_err(|e| AppError::Message(format!("Failed to build test request: {e}")))?
        } else if is_openai_chat {
            anthropic_to_openai_with_reasoning_content(anthropic_body, false)
                .map_err(|e| AppError::Message(format!("Failed to build test request: {e}")))?
        } else {
            anthropic_body
        };

        let mut request_builder = client.post(&url);

        if is_github_copilot {
            request_builder = request_builder
                .header("authorization", format!("Bearer {}", auth.api_key))
                .header("content-type", "application/json")
                .header("accept", "text/event-stream")
                .header("accept-encoding", "identity")
                .header("user-agent", copilot_auth::COPILOT_USER_AGENT)
                .header("editor-version", copilot_auth::COPILOT_EDITOR_VERSION)
                .header(
                    "editor-plugin-version",
                    copilot_auth::COPILOT_PLUGIN_VERSION,
                )
                .header(
                    "copilot-integration-id",
                    copilot_auth::COPILOT_INTEGRATION_ID,
                )
                .header("x-github-api-version", copilot_auth::COPILOT_API_VERSION)
                .header("openai-intent", "conversation-panel");
        } else if is_gemini_native {
            request_builder = match auth.strategy {
                AuthStrategy::GoogleOAuth => {
                    let token = auth.access_token.as_ref().unwrap_or(&auth.api_key);
                    request_builder
                        .header("authorization", format!("Bearer {token}"))
                        .header("x-goog-api-client", "GeminiCLI/1.0")
                        .header("content-type", "application/json")
                        .header("accept", "text/event-stream")
                        .header("accept-encoding", "identity")
                }
                _ => request_builder
                    .header("x-goog-api-key", &auth.api_key)
                    .header("content-type", "application/json")
                    .header("accept", "text/event-stream")
                    .header("accept-encoding", "identity"),
            };
        } else if is_openai_chat || is_openai_responses {
            // OpenAI-compatible targets: Bearer auth + SSE headers only
            request_builder = request_builder
                .header("authorization", format!("Bearer {}", auth.api_key))
                .header("content-type", "application/json")
                .header("accept", "text/event-stream")
                .header("accept-encoding", "identity");
        } else {
            // Anthropic native: full Claude CLI headers
            let os_name = Self::get_os_name();
            let arch_name = Self::get_arch_name();

            // 鉴权头复用 ClaudeAdapter::get_auth_headers，与代理路径（forwarder）保持单一真理来源。
            // - AuthStrategy::Anthropic  → x-api-key
            // - AuthStrategy::ClaudeAuth → Authorization: Bearer
            // - AuthStrategy::Bearer     → Authorization: Bearer
            // 避免之前“无条件 Bearer + 条件 x-api-key 双发”导致的假阴性 / auth conflict。
            for (name, value) in ClaudeAdapter::new().get_auth_headers(auth) {
                request_builder = request_builder.header(name, value);
            }

            request_builder = request_builder
                // Anthropic required headers
                .header("anthropic-version", "2023-06-01")
                .header(
                    "anthropic-beta",
                    "claude-code-20250219,interleaved-thinking-2025-05-14",
                )
                .header("anthropic-dangerous-direct-browser-access", "true")
                // Content type headers
                .header("content-type", "application/json")
                .header("accept", "application/json")
                .header("accept-encoding", "identity")
                .header("accept-language", "*")
                // Client identification headers
                .header("user-agent", "claude-cli/2.1.2 (external, cli)")
                .header("x-app", "cli")
                // x-stainless SDK headers (dynamic local system info)
                .header("x-stainless-lang", "js")
                .header("x-stainless-package-version", "0.70.0")
                .header("x-stainless-os", os_name)
                .header("x-stainless-arch", arch_name)
                .header("x-stainless-runtime", "node")
                .header("x-stainless-runtime-version", "v22.20.0")
                .header("x-stainless-retry-count", "0")
                .header("x-stainless-timeout", "600")
                // Other headers
                .header("sec-fetch-mode", "cors")
                .header("connection", "keep-alive");
        }

        if let Some(headers) = extra_headers {
            for (key, value) in headers {
                if let Some(v) = value.as_str() {
                    request_builder = request_builder.header(key.as_str(), v);
                }
            }
        }

        if !is_github_copilot {
            if let Some(user_agent) = Self::custom_user_agent(provider) {
                request_builder = request_builder.header("user-agent", user_agent);
            }
        }

        let response = request_builder
            .timeout(timeout)
            .json(&body)
            .send()
            .await
            .map_err(Self::map_request_error)?;

        let status = response.status().as_u16();

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(Self::http_status_error(status, error_text));
        }

        // 流式读取：只需首个 chunk
        let mut stream = response.bytes_stream();
        if let Some(chunk) = stream.next().await {
            match chunk {
                Ok(_) => Ok((status, model.to_string())),
                Err(e) => Err(AppError::Message(format!("Stream read failed: {e}"))),
            }
        } else {
            Err(AppError::Message("No response data received".to_string()))
        }
    }

    /// Codex 流式检查
    ///
    /// 严格按照 Codex CLI 真实请求格式构建请求 (Responses API)
    async fn check_codex_stream(
        client: &Client,
        base_url: &str,
        auth: &AuthInfo,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
        provider: &Provider,
    ) -> Result<(u16, String), AppError> {
        let is_full_url = provider
            .meta
            .as_ref()
            .and_then(|meta| meta.is_full_url)
            .unwrap_or(false);
        let urls = Self::resolve_codex_stream_urls(base_url, is_full_url);

        // 解析模型名和推理等级 (支持 model@level 或 model#level 格式)
        let (actual_model, reasoning_effort) = Self::parse_model_with_effort(model);

        // 获取本地系统信息
        let os_name = Self::get_os_name();
        let arch_name = Self::get_arch_name();
        let user_agent = Self::custom_user_agent(provider).unwrap_or_else(|| {
            reqwest::header::HeaderValue::from_str(&format!(
                "codex_cli_rs/0.80.0 ({os_name} 15.7.2; {arch_name}) Terminal"
            ))
            .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static("codex_cli_rs/0.80.0"))
        });

        // Responses API 请求体格式 (input 必须是数组)
        let mut body = json!({
            "model": actual_model,
            "input": [{ "role": "user", "content": test_prompt }],
            "stream": true
        });

        // 如果是推理模型，添加 reasoning_effort
        if let Some(effort) = reasoning_effort {
            body["reasoning"] = json!({ "effort": effort });
        }

        for (i, url) in urls.iter().enumerate() {
            // 严格按照 Codex CLI 请求格式设置 headers
            let response = client
                .post(url)
                .header("authorization", format!("Bearer {}", auth.api_key))
                .header("content-type", "application/json")
                .header("accept", "text/event-stream")
                .header("accept-encoding", "identity")
                .header("user-agent", user_agent.clone())
                .header(
                    "originator",
                    crate::proxy::providers::codex_oauth_auth::CODEX_OAUTH_ORIGINATOR,
                )
                .header(
                    "version",
                    crate::proxy::providers::codex_oauth_auth::CODEX_OAUTH_CLIENT_VERSION,
                )
                .timeout(timeout)
                .json(&body)
                .send()
                .await
                .map_err(Self::map_request_error)?;

            let status = response.status().as_u16();

            if !response.status().is_success() {
                let error_text = response.text().await.unwrap_or_default();
                // 回退策略：仅当首选 URL 返回 404 时尝试下一个
                if i == 0 && status == 404 && urls.len() > 1 {
                    continue;
                }
                return Err(Self::http_status_error(status, error_text));
            }

            let mut stream = response.bytes_stream();
            if let Some(chunk) = stream.next().await {
                match chunk {
                    Ok(_) => return Ok((status, actual_model)),
                    Err(e) => return Err(AppError::Message(format!("Stream read failed: {e}"))),
                }
            }

            return Err(AppError::Message("No response data received".to_string()));
        }

        Err(AppError::Message(
            "No valid Codex responses endpoint found".to_string(),
        ))
    }

    /// Gemini 流式检查
    ///
    /// 使用 Gemini 原生 API 格式 (streamGenerateContent)
    async fn check_gemini_stream(
        client: &Client,
        base_url: &str,
        auth: &AuthInfo,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
        extra_headers: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Result<(u16, String), AppError> {
        let base = base_url.trim_end_matches('/');
        let normalized_model = normalize_gemini_model_id(model);
        // Gemini 原生 API: /v1beta/models/{model}:streamGenerateContent?alt=sse
        // 智能处理 /v1beta 路径：如果 base_url 不包含版本路径，则添加 /v1beta
        // alt=sse 参数使 API 返回 SSE 格式（text/event-stream）而非 JSON 数组
        let url = if base.contains("/v1beta") || base.contains("/v1/") {
            format!("{base}/models/{normalized_model}:streamGenerateContent?alt=sse")
        } else {
            format!("{base}/v1beta/models/{normalized_model}:streamGenerateContent?alt=sse")
        };

        // Gemini 原生请求体格式
        let body = json!({
            "contents": [{
                "role": "user",
                "parts": [{ "text": test_prompt }]
            }]
        });

        let mut request_builder = client
            .post(&url)
            .header("x-goog-api-key", &auth.api_key)
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream");

        if let Some(headers) = extra_headers {
            for (key, value) in headers {
                if let Some(v) = value.as_str() {
                    request_builder = request_builder.header(key.as_str(), v);
                }
            }
        }

        let response = request_builder
            .timeout(timeout)
            .json(&body)
            .send()
            .await
            .map_err(Self::map_request_error)?;

        let status = response.status().as_u16();

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(Self::http_status_error(status, error_text));
        }

        let mut stream = response.bytes_stream();
        if let Some(chunk) = stream.next().await {
            match chunk {
                Ok(_) => Ok((status, model.to_string())),
                Err(e) => Err(AppError::Message(format!("Stream read failed: {e}"))),
            }
        } else {
            Err(AppError::Message("No response data received".to_string()))
        }
    }

    async fn check_once_without_adapter(
        app_type: &AppType,
        provider: &Provider,
        config: &StreamCheckConfig,
        start: Instant,
    ) -> Result<StreamCheckResult, AppError> {
        let proxy_config = provider.meta.as_ref().and_then(|m| m.proxy_config.as_ref());
        let client = crate::proxy::http_client::get_for_provider(proxy_config);
        let request_timeout = std::time::Duration::from_secs(config.timeout_secs);
        let model_to_test = Self::resolve_test_model(app_type, provider, config);
        let test_prompt = &config.test_prompt;

        let result = match app_type {
            AppType::OpenClaw => {
                Self::check_openclaw_stream(
                    &client,
                    provider,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                )
                .await
            }
            AppType::OpenCode => {
                Self::check_opencode_stream(
                    &client,
                    provider,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                )
                .await
            }
            AppType::Hermes => {
                Self::check_hermes_stream(
                    &client,
                    provider,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                )
                .await
            }
            AppType::Copilot => {
                Self::check_copilot_stream(
                    &client,
                    provider,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                )
                .await
            }
            // Oh My Pi 的 models.yml、Step Code 的 models.json 节点与 Pi 的同形（baseUrl、apiKey、api）
            AppType::Pi | AppType::Omp | AppType::StepCode => {
                Self::check_openclaw_stream(
                    &client,
                    provider,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                )
                .await
            }
            AppType::ZCode => {
                Self::check_zcode_stream(
                    &client,
                    provider,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                )
                .await
            }
            AppType::Qoder => {
                Self::check_qoder_stream(
                    &client,
                    provider,
                    &model_to_test,
                    test_prompt,
                    request_timeout,
                )
                .await
            }
            _ => unreachable!("check_once_without_adapter 只处理累加模式应用"),
        };

        let response_time = start.elapsed().as_millis() as u64;
        Ok(Self::build_stream_check_result(
            result,
            response_time,
            config.degraded_threshold_ms,
            &model_to_test,
        ))
    }

    fn build_stream_check_result(
        result: Result<(u16, String), AppError>,
        response_time: u64,
        degraded_threshold_ms: u64,
        model_tested: &str,
    ) -> StreamCheckResult {
        let tested_at = chrono::Utc::now().timestamp();
        match result {
            Ok((status_code, model)) => StreamCheckResult {
                status: Self::determine_status(response_time, degraded_threshold_ms),
                success: true,
                message: "Check succeeded".to_string(),
                response_time_ms: Some(response_time),
                http_status: Some(status_code),
                model_used: model,
                tested_at,
                retry_count: 0,
                error_category: None,
                error_kind: None,
            },
            Err(e) => {
                let (http_status, message, error_category, error_kind) = match &e {
                    AppError::HttpStatus { status, body } => {
                        let category = Self::detect_error_category(*status, body);
                        (
                            Some(*status),
                            Self::classify_http_status(*status).to_string(),
                            category.map(str::to_string),
                            None,
                        )
                    }
                    AppError::Network { message, kind } => {
                        (None, message.clone(), None, Some(*kind))
                    }
                    _ => (None, e.to_string(), None, None),
                };

                StreamCheckResult {
                    status: HealthStatus::Failed,
                    success: false,
                    message,
                    response_time_ms: Some(response_time),
                    http_status,
                    model_used: model_tested.to_string(),
                    tested_at,
                    retry_count: 0,
                    error_category,
                    error_kind,
                }
            }
        }
    }

    pub(crate) fn detect_error_category(status: u16, body: &str) -> Option<&'static str> {
        if !(400..500).contains(&status) {
            return None;
        }

        let lower = body.to_lowercase();
        let qianfan_quota_indicators = [
            "coding_plan_hour_quota_exceeded",
            "coding_plan_week_quota_exceeded",
            "coding_plan_month_quota_exceeded",
        ];
        if qianfan_quota_indicators.iter().any(|s| lower.contains(s)) {
            return Some("quotaExceeded");
        }

        if !lower.contains("model") {
            return None;
        }

        let indicators = [
            "model_not_found",
            "model not found",
            "does not exist",
            "invalid_model",
            "invalid model",
            "unknown_model",
            "unknown model",
            "is not a valid model",
            "not_found_error",
        ];

        indicators
            .iter()
            .any(|indicator| lower.contains(indicator))
            .then_some("modelNotFound")
    }

    async fn check_openclaw_stream(
        client: &Client,
        provider: &Provider,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
    ) -> Result<(u16, String), AppError> {
        if Self::openclaw_uses_auth_header(provider) {
            return Err(AppError::localized(
                "openclaw_auth_header_not_supported",
                "该供应商使用自定义认证头，暂不支持流式健康检查。建议直接通过 OpenClaw 测试。",
                "This provider uses a custom auth header; stream health check is not supported. Please test it directly via OpenClaw.",
            ));
        }

        let base_url = Self::extract_openclaw_base_url(provider)?;
        let api_key = Self::extract_openclaw_api_key(provider)?;
        let api = Self::extract_openclaw_protocol(provider);
        let extra_headers = Self::extract_openclaw_headers(provider);

        match api.as_deref() {
            Some("openai-completions") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::Bearer);
                Self::check_claude_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    provider,
                    Some("openai_chat"),
                    extra_headers,
                )
                .await
            }
            Some("openai-responses") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::Bearer);
                Self::check_claude_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    provider,
                    Some("openai_responses"),
                    extra_headers,
                )
                .await
            }
            Some("anthropic-messages") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::ClaudeAuth);
                Self::check_claude_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    provider,
                    Some("anthropic"),
                    extra_headers,
                )
                .await
            }
            Some("google-generative-ai") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::Google);
                Self::check_gemini_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    extra_headers,
                )
                .await
            }
            Some("bedrock-converse-stream") => Err(AppError::localized(
                "openclaw_bedrock_not_supported",
                "AWS Bedrock 需要 SigV4 签名，当前不支持健康检查。请通过 AWS 控制台或 OpenClaw 验证连通性。",
                "AWS Bedrock requires SigV4 signing and is not supported by stream health check. Please verify connectivity via AWS console or OpenClaw.",
            )),
            Some(other) => Err(AppError::localized(
                "openclaw_protocol_not_yet_supported",
                format!("OpenClaw 暂不支持协议: {other}"),
                format!("OpenClaw protocol not yet supported: {other}"),
            )),
            None => Err(AppError::localized(
                "openclaw_protocol_missing",
                "OpenClaw 供应商缺少 api 字段",
                "OpenClaw provider is missing the `api` field",
            )),
        }
    }

    async fn check_hermes_stream(
        client: &Client,
        provider: &Provider,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
    ) -> Result<(u16, String), AppError> {
        let base_url = Self::extract_hermes_string(provider, "base_url")?;
        let api_key = Self::extract_hermes_string(provider, "api_key")?;
        let api_mode = Self::extract_hermes_string(provider, "api_mode")?;
        let (strategy, api_format) = Self::resolve_hermes_api_mode(&api_mode)?;

        Self::check_claude_stream(
            client,
            &base_url,
            &AuthInfo::new(api_key, strategy),
            model,
            test_prompt,
            timeout,
            provider,
            Some(api_format),
            None,
        )
        .await
    }

    fn resolve_hermes_api_mode(api_mode: &str) -> Result<(AuthStrategy, &'static str), AppError> {
        match api_mode {
            "anthropic_messages" => Ok((AuthStrategy::Anthropic, "anthropic")),
            "chat_completions" => Ok((AuthStrategy::Bearer, "openai_chat")),
            "codex_responses" => Ok((AuthStrategy::Bearer, "openai_responses")),
            other => Err(AppError::localized(
                "hermes_api_mode_not_supported",
                format!("Hermes 暂不支持 API 模式: {other}"),
                format!("Hermes API mode is not supported: {other}"),
            )),
        }
    }

    fn extract_hermes_string(provider: &Provider, field: &str) -> Result<String, AppError> {
        provider
            .settings_config
            .get(field)
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                AppError::localized(
                    "hermes_config_field_missing",
                    format!("Hermes 供应商缺少 {field}"),
                    format!("Hermes provider is missing `{field}`"),
                )
            })
    }

    fn openclaw_uses_auth_header(provider: &Provider) -> bool {
        provider
            .settings_config
            .get("authHeader")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Copilot CLI 自带模型卡的 `provider` 节点（旧版环境变量形状先转换）：`type` /
    /// `wireApi` 决定协议，`headers` 作附加请求头。Azure OpenAI 的地址按部署名和
    /// api-version 拼，这里不做检测。
    async fn check_copilot_stream(
        client: &Client,
        provider: &Provider,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
    ) -> Result<(u16, String), AppError> {
        let card = Self::copilot_card(provider);
        let node = card.get("provider");
        let get = |key: &str| {
            node.and_then(|node| node.get(key))
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let base_url = get("baseUrl")
            .ok_or_else(|| {
                AppError::Message(
                    "The bring-your-own-model endpoint (provider.baseUrl) is empty".to_string(),
                )
            })?
            .to_string();
        let api_key = get("apiKey")
            .or_else(|| get("bearerToken"))
            .unwrap_or_default()
            .to_string();
        let headers = Self::copilot_headers(node.and_then(|node| node.get("headers")));
        let extra_headers = (!headers.is_empty()).then_some(&headers);
        let (format, strategy) = match (
            get("type").unwrap_or("openai"),
            get("wireApi").unwrap_or("completions"),
        ) {
            ("anthropic", _) => ("anthropic", AuthStrategy::ClaudeAuth),
            ("azure", _) => {
                return Err(AppError::Message(
                    "Stream checks are not supported for Azure OpenAI Copilot CLI providers"
                        .to_string(),
                ))
            }
            (_, "responses") => ("openai_responses", AuthStrategy::Bearer),
            _ => ("openai_chat", AuthStrategy::Bearer),
        };
        Self::check_claude_stream(
            client,
            &base_url,
            &AuthInfo::new(api_key, strategy),
            model,
            test_prompt,
            timeout,
            provider,
            Some(format),
            extra_headers,
        )
        .await
    }

    /// 自带模型卡的设置：新形状 `{provider, models}` 原样返回，旧版环境变量形状先转换。
    fn copilot_card(provider: &Provider) -> serde_json::Value {
        crate::copilot_config::convert_legacy_settings(&provider.settings_config)
            .unwrap_or_else(|| provider.settings_config.clone())
    }

    /// 发往上游的模型名：第一个模型的 `wireModel`，没有时用它的 `id`。
    fn copilot_test_model(provider: &Provider) -> Option<String> {
        let card = Self::copilot_card(provider);
        let model = card.pointer("/models/0")?;
        ["wireModel", "id"].into_iter().find_map(|key| {
            model
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
    }

    fn copilot_headers(
        headers: Option<&serde_json::Value>,
    ) -> serde_json::Map<String, serde_json::Value> {
        headers
            .and_then(|headers| headers.as_object())
            .map(|headers| {
                headers
                    .iter()
                    .filter(|(name, value)| !name.trim().is_empty() && value.is_string())
                    .map(|(name, value)| (name.trim().to_string(), value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn extract_openclaw_headers(
        provider: &Provider,
    ) -> Option<&serde_json::Map<String, serde_json::Value>> {
        provider
            .settings_config
            .get("headers")
            .and_then(|v| v.as_object())
            .filter(|m| !m.is_empty())
    }

    fn extract_openclaw_base_url(provider: &Provider) -> Result<String, AppError> {
        provider
            .settings_config
            .get("baseUrl")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::localized(
                    "openclaw_base_url_missing",
                    "OpenClaw 供应商缺少 baseUrl",
                    "OpenClaw provider is missing `baseUrl`",
                )
            })
    }

    fn extract_openclaw_api_key(provider: &Provider) -> Result<String, AppError> {
        provider
            .settings_config
            .get("apiKey")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::localized(
                    "openclaw_api_key_missing",
                    "OpenClaw 供应商缺少 apiKey",
                    "OpenClaw provider is missing `apiKey`",
                )
            })
    }

    fn extract_openclaw_protocol(provider: &Provider) -> Option<String> {
        provider
            .settings_config
            .get("api")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    async fn check_opencode_stream(
        client: &Client,
        provider: &Provider,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
    ) -> Result<(u16, String), AppError> {
        let npm = Self::extract_opencode_npm(provider);
        let base_url = Self::resolve_opencode_base_url(provider, npm.as_deref())?;
        let api_key = Self::extract_opencode_api_key(provider)?;
        let extra_headers = Self::extract_opencode_headers(provider);

        match npm.as_deref() {
            Some("@ai-sdk/openai-compatible") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::Bearer);
                Self::check_claude_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    provider,
                    Some("openai_chat"),
                    extra_headers,
                )
                .await
            }
            Some("@ai-sdk/openai") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::Bearer);
                Self::check_claude_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    provider,
                    Some("openai_responses"),
                    extra_headers,
                )
                .await
            }
            Some("@ai-sdk/anthropic") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::ClaudeAuth);
                Self::check_claude_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    provider,
                    Some("anthropic"),
                    extra_headers,
                )
                .await
            }
            Some("@ai-sdk/google") => {
                let auth = AuthInfo::new(api_key, AuthStrategy::Google);
                Self::check_gemini_stream(
                    client,
                    &base_url,
                    &auth,
                    model,
                    test_prompt,
                    timeout,
                    extra_headers,
                )
                .await
            }
            Some("@ai-sdk/amazon-bedrock") => Err(AppError::localized(
                "opencode_bedrock_not_supported",
                "AWS Bedrock 需要 SigV4 签名，当前不支持健康检查。请通过 AWS 控制台或 OpenCode 验证连通性。",
                "AWS Bedrock requires SigV4 signing and is not supported by stream health check. Please verify connectivity via AWS console or OpenCode.",
            )),
            Some(other) => Err(AppError::localized(
                "opencode_npm_not_yet_supported",
                format!("OpenCode 暂不支持 SDK 包: {other}"),
                format!("OpenCode SDK package not yet supported: {other}"),
            )),
            None => Err(AppError::localized(
                "opencode_npm_missing",
                "OpenCode 供应商缺少 npm 字段",
                "OpenCode provider is missing the `npm` field",
            )),
        }
    }

    /// ZCode：`kind` 决定协议（`anthropic` / `openai-compatible` / `openai`），凭据在
    /// `options.baseURL` / `options.apiKey`（同 OpenCode V1）。上游此处已改为只探测 baseURL
    /// 可达；Web 仍做真实流式请求，按 `kind` 选择请求格式。
    async fn check_zcode_stream(
        client: &Client,
        provider: &Provider,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
    ) -> Result<(u16, String), AppError> {
        let settings = &provider.settings_config;
        let base_url = settings
            .pointer("/options/baseURL")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string())
            .ok_or_else(|| AppError::Message("ZCode provider is missing options.baseURL".into()))?;
        let api_key = settings
            .pointer("/options/apiKey")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| AppError::Message("ZCode provider is missing options.apiKey".into()))?;
        let extra_headers = settings
            .pointer("/options/headers")
            .and_then(|v| v.as_object())
            .filter(|m| !m.is_empty());
        let (strategy, api_format) =
            match settings.get("kind").and_then(|v| v.as_str()).unwrap_or("") {
                "openai-compatible" => (AuthStrategy::Bearer, "openai_chat"),
                "openai" => (AuthStrategy::Bearer, "openai_responses"),
                _ => (AuthStrategy::ClaudeAuth, "anthropic"),
            };
        let auth = AuthInfo::new(api_key, strategy);
        Self::check_claude_stream(
            client,
            &base_url,
            &auth,
            model,
            test_prompt,
            timeout,
            provider,
            Some(api_format),
            extra_headers,
        )
        .await
    }

    /// Qoder CLI 的卡片就是 settings.json 里 `providers` 的一条：顶层 `baseUrl` / `apiKey`
    /// （可写成 `${ENV}`）/ `protocol`。上游流式检查只探测 baseUrl；Web 仍发真实请求，按协议
    /// 走 Anthropic / Chat / Responses。
    async fn check_qoder_stream(
        client: &Client,
        provider: &Provider,
        model: &str,
        test_prompt: &str,
        timeout: std::time::Duration,
    ) -> Result<(u16, String), AppError> {
        let settings = &provider.settings_config;
        let base_url = Self::qoder_base_url(provider)?;
        let api_key = settings
            .get("apiKey")
            .and_then(|v| v.as_str())
            .map(crate::qoder_config::resolve_credential)
            .map(|key| key.trim().to_string())
            .filter(|key| !key.is_empty())
            .ok_or_else(|| AppError::Message("Qoder provider is missing apiKey".into()))?;
        let (strategy, api_format) = match settings
            .get("protocol")
            .and_then(|v| v.as_str())
            .unwrap_or("")
        {
            "anthropic" => (AuthStrategy::ClaudeAuth, "anthropic"),
            "openai-responses" => (AuthStrategy::Bearer, "openai_responses"),
            _ => (AuthStrategy::Bearer, "openai_chat"),
        };
        let auth = AuthInfo::new(api_key, strategy);
        Self::check_claude_stream(
            client,
            &base_url,
            &auth,
            model,
            test_prompt,
            timeout,
            provider,
            Some(api_format),
            None,
        )
        .await
    }

    fn qoder_base_url(provider: &Provider) -> Result<String, AppError> {
        provider
            .settings_config
            .get("baseUrl")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string())
            .ok_or_else(|| AppError::Message("Qoder provider is missing baseUrl".into()))
    }

    /// OpenCode 供应商是否按 V2 原生格式（`package` + `settings`）存储（#8969）。
    fn opencode_is_native(provider: &Provider) -> bool {
        crate::opencode_config::provider_format(
            &provider.settings_config,
            provider.opencode_config_format(),
        ) == crate::provider::OpenCodeConfigFormat::V2
    }

    /// 先读本格式的字段，取不到再读另一种格式的同名字段。
    fn opencode_str<'a>(provider: &'a Provider, v1: &str, v2: &str) -> Option<&'a str> {
        let pointers = if Self::opencode_is_native(provider) {
            [v2, v1]
        } else {
            [v1, v2]
        };
        pointers.into_iter().find_map(|pointer| {
            provider
                .settings_config
                .pointer(pointer)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
    }

    /// OpenCode V1: `{ npm, options: { baseURL, apiKey }, ... }`；
    /// V2（原生）: `{ package, settings: { baseURL, apiKey }, ... }`。
    ///
    /// 用户未显式填地址时，按 SDK 包回退到包自带默认端点；
    /// openai-compatible 这类包没有默认端点，必须显式填。
    fn resolve_opencode_base_url(
        provider: &Provider,
        npm: Option<&str>,
    ) -> Result<String, AppError> {
        if let Some(explicit) = Self::extract_opencode_base_url(provider) {
            return Ok(explicit);
        }

        let fallback = match npm {
            Some("@ai-sdk/openai") => Some("https://api.openai.com/v1"),
            Some("@ai-sdk/anthropic") => Some("https://api.anthropic.com"),
            Some("@ai-sdk/google") => Some("https://generativelanguage.googleapis.com"),
            _ => None,
        };

        fallback.map(|s| s.to_string()).ok_or_else(|| {
            AppError::localized(
                "opencode_base_url_missing",
                "OpenCode 供应商缺少 baseURL（V1 为 options.baseURL，V2 为 settings.baseURL），且当前 SDK 包没有默认端点",
                "OpenCode provider is missing a base URL (`options.baseURL` in V1, `settings.baseURL` in V2) and the SDK package has no default endpoint",
            )
        })
    }

    fn extract_opencode_base_url(provider: &Provider) -> Option<String> {
        Self::opencode_str(provider, "/options/baseURL", "/settings/baseURL").map(str::to_string)
    }

    fn extract_opencode_headers(
        provider: &Provider,
    ) -> Option<&serde_json::Map<String, serde_json::Value>> {
        let settings = &provider.settings_config;
        let v1 = settings.pointer("/options/headers");
        let v2 = settings.get("headers");
        let ordered = if Self::opencode_is_native(provider) {
            [v2, v1]
        } else {
            [v1, v2]
        };
        ordered
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_object())
            .find(|m| !m.is_empty())
    }

    fn extract_opencode_api_key(provider: &Provider) -> Result<String, AppError> {
        Self::opencode_str(provider, "/options/apiKey", "/settings/apiKey")
            .map(str::to_string)
            .ok_or_else(|| {
                AppError::localized(
                    "opencode_api_key_missing",
                    "OpenCode 供应商缺少 apiKey（V1 为 options.apiKey，V2 为 settings.apiKey）",
                    "OpenCode provider is missing an API key (`options.apiKey` in V1, `settings.apiKey` in V2)",
                )
            })
    }

    /// SDK 包：V1 读 `npm`，V2 读 `package`，并把 V2 的包名归一到对应的 AI SDK 包。
    fn extract_opencode_npm(provider: &Provider) -> Option<String> {
        let raw = Self::opencode_str(provider, "/npm", "/package")?;
        let raw = raw.strip_prefix("aisdk:").unwrap_or(raw);
        let normalized = match raw {
            "@opencode/ai/providers/openai-compatible" | "@opencode/ai/providers/openai/chat" => {
                "@ai-sdk/openai-compatible"
            }
            "@opencode/ai/providers/openai" | "@opencode/ai/providers/openai/responses" => {
                "@ai-sdk/openai"
            }
            "@opencode/ai/providers/anthropic" => "@ai-sdk/anthropic",
            "@opencode/ai/providers/google" => "@ai-sdk/google",
            other => other,
        };
        Some(normalized.to_string())
    }

    fn determine_status(latency_ms: u64, threshold: u64) -> HealthStatus {
        if latency_ms <= threshold {
            HealthStatus::Operational
        } else {
            HealthStatus::Degraded
        }
    }

    /// 解析模型名和推理等级 (支持 model@level 或 model#level 格式)
    /// 返回 (实际模型名, Option<推理等级>)
    fn parse_model_with_effort(model: &str) -> (String, Option<String>) {
        if let Some(pos) = model.find('@').or_else(|| model.find('#')) {
            let actual_model = model[..pos].to_string();
            let effort = model[pos + 1..].to_string();
            if !effort.is_empty() {
                return (actual_model, Some(effort));
            }
        }
        (model.to_string(), None)
    }

    fn should_retry(result: &StreamCheckResult) -> bool {
        result.error_kind == Some(NetworkErrorKind::Timeout)
            || Self::is_timeout_message(&result.message)
    }

    fn is_timeout_message(msg: &str) -> bool {
        let lower = msg.to_lowercase();
        lower.contains("timeout") || lower.contains("abort") || lower.contains("timed out")
    }

    /// 消息带上原因链（「error sending request」本身看不出是被拦、被拒还是解析失败），
    /// 并去掉 URL（查询参数里可能有 Key）；没拿到 HTTP 响应时附带原因分类。
    fn map_request_error(e: reqwest::Error) -> AppError {
        let kind = crate::proxy::error::classify_reqwest_error(&e);
        let message = if e.is_timeout() {
            "Request timeout".to_string()
        } else if e.is_connect() {
            format!(
                "Connection failed: {}",
                crate::proxy::error::describe_reqwest_error(e)
            )
        } else {
            crate::proxy::error::describe_reqwest_error(e)
        };
        AppError::Network { message, kind }
    }

    fn http_status_error(status: u16, body: String) -> AppError {
        let body = if body.len() > 200 {
            let mut end = 200;
            while end > 0 && !body.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}…", &body[..end])
        } else {
            body
        };

        AppError::HttpStatus { status, body }
    }

    pub(crate) fn classify_http_status(status: u16) -> &'static str {
        match status {
            400 => "Bad request (400)",
            401 => "Auth rejected (401)",
            402 => "Payment required (402)",
            403 => "Access denied (403)",
            404 => "Not found (404)",
            429 => "Rate limited (429)",
            500 => "Internal server error (500)",
            502 => "Bad gateway (502)",
            503 => "Service unavailable (503)",
            504 => "Gateway timeout (504)",
            s if (500..600).contains(&s) => "Server error",
            _ => "HTTP error",
        }
    }

    fn resolve_test_model(
        app_type: &AppType,
        provider: &Provider,
        config: &StreamCheckConfig,
    ) -> String {
        match app_type {
            AppType::Claude | AppType::ClaudeDesktop => {
                Self::extract_env_model(provider, "ANTHROPIC_MODEL")
                    .unwrap_or_else(|| config.claude_model.clone())
            }
            AppType::Codex => {
                Self::extract_codex_model(provider).unwrap_or_else(|| config.codex_model.clone())
            }
            AppType::GrokBuild => crate::grok_config::extract_model_config(
                provider
                    .settings_config
                    .get("config")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default(),
            )
            .map(|model| model.model)
            .unwrap_or_else(|| config.codex_model.clone()),
            AppType::Gemini | AppType::Agy => Self::extract_env_model(provider, "GEMINI_MODEL")
                .unwrap_or_else(|| config.gemini_model.clone()),
            AppType::Copilot => {
                Self::copilot_test_model(provider).unwrap_or_else(|| config.codex_model.clone())
            }
            AppType::OpenCode => {
                // OpenCode uses models map in settings_config
                // Try to extract first model from the models object
                Self::extract_opencode_model(provider).unwrap_or_else(|| "gpt-4o".to_string())
            }
            // ZCode 与 OpenCode V1 同形：`models` 是以模型 ID 为键的对象
            AppType::ZCode => Self::extract_opencode_model(provider)
                .unwrap_or_else(|| config.claude_model.clone()),
            // Qoder：卡片自己的默认模型（`model`），没有时取 `models` 的第一个
            AppType::Qoder => crate::qoder_models::default_model(&provider.settings_config)
                .map(str::to_string)
                .unwrap_or_else(|| config.codex_model.clone()),
            AppType::OpenClaw => {
                // OpenClaw uses models array in settings_config
                // Try to extract first model from the models array
                Self::extract_openclaw_model(provider).unwrap_or_else(|| "gpt-4o".to_string())
            }
            AppType::Hermes => {
                Self::extract_openclaw_model(provider).unwrap_or_else(|| config.codex_model.clone())
            }
            AppType::Pi
            | AppType::Mcode
            | AppType::Kimi
            | AppType::Dsh
            | AppType::Omp
            | AppType::StepCode
            | AppType::WorkBuddy
            | AppType::Codebuddy => {
                Self::extract_openclaw_model(provider).unwrap_or_else(|| config.codex_model.clone())
            }
        }
    }

    fn extract_opencode_model(provider: &Provider) -> Option<String> {
        let models = provider
            .settings_config
            .get("models")
            .and_then(|m| m.as_object())?;

        // Return the first model ID from the models map
        models.keys().next().map(|s| s.to_string())
    }

    fn extract_openclaw_model(provider: &Provider) -> Option<String> {
        // OpenClaw uses models array: [{ "id": "model-id", "name": "Model Name" }]
        let models = provider
            .settings_config
            .get("models")
            .and_then(|m| m.as_array())?;

        // Return the first model ID from the models array
        models
            .first()
            .and_then(|m| m.get("id"))
            .and_then(|id| id.as_str())
            .map(|s| s.to_string())
    }

    fn extract_env_model(provider: &Provider, key: &str) -> Option<String> {
        provider
            .settings_config
            .get("env")
            .and_then(|env| env.get(key))
            .and_then(|value| value.as_str())
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn extract_codex_model(provider: &Provider) -> Option<String> {
        let config_text = provider
            .settings_config
            .get("config")
            .and_then(|value| value.as_str())?;
        if config_text.trim().is_empty() {
            return None;
        }

        let re = Regex::new(r#"^model\s*=\s*["']([^"']+)["']"#).ok()?;
        re.captures(config_text)
            .and_then(|caps| caps.get(1))
            .map(|m| m.as_str().trim().to_string())
            .filter(|value| !value.is_empty())
    }

    /// 获取操作系统名称（映射为 Claude CLI 使用的格式）
    fn get_os_name() -> &'static str {
        match std::env::consts::OS {
            "macos" => "MacOS",
            "linux" => "Linux",
            "windows" => "Windows",
            other => other,
        }
    }

    /// 获取 CPU 架构名称（映射为 Claude CLI 使用的格式）
    fn get_arch_name() -> &'static str {
        match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "x86_64",
            "x86" => "x86",
            other => other,
        }
    }

    fn resolve_claude_stream_url(
        base_url: &str,
        auth_strategy: AuthStrategy,
        api_format: &str,
        is_full_url: bool,
        model: &str,
    ) -> String {
        if api_format == "gemini_native" {
            let normalized_model = normalize_gemini_model_id(model);
            let endpoint =
                format!("/v1beta/models/{normalized_model}:streamGenerateContent?alt=sse");
            return resolve_gemini_native_url(base_url, &endpoint, is_full_url);
        }

        if is_full_url {
            return base_url.to_string();
        }

        let base = base_url.trim_end_matches('/');
        let is_github_copilot = auth_strategy == AuthStrategy::GitHubCopilot;

        if is_github_copilot && api_format == "openai_responses" {
            format!("{base}/v1/responses")
        } else if is_github_copilot {
            format!("{base}/chat/completions")
        } else if api_format == "openai_responses" {
            if base.ends_with("/v1") {
                format!("{base}/responses")
            } else {
                format!("{base}/v1/responses")
            }
        } else if api_format == "openai_chat" {
            if base.ends_with("/v1") {
                format!("{base}/chat/completions")
            } else {
                format!("{base}/v1/chat/completions")
            }
        } else if base.ends_with("/v1") {
            format!("{base}/messages")
        } else {
            format!("{base}/v1/messages")
        }
    }

    fn resolve_codex_stream_urls(base_url: &str, is_full_url: bool) -> Vec<String> {
        if is_full_url {
            return vec![base_url.to_string()];
        }

        let base = base_url.trim_end_matches('/');

        if base.ends_with("/v1") {
            vec![format!("{base}/responses")]
        } else {
            vec![format!("{base}/responses"), format!("{base}/v1/responses")]
        }
    }

    pub(crate) fn resolve_effective_test_model(
        app_type: &AppType,
        provider: &Provider,
        config: &StreamCheckConfig,
    ) -> String {
        let effective_config = Self::merge_provider_config(provider, config);
        Self::resolve_test_model(app_type, provider, &effective_config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_native_provider_reads_settings_and_package() {
        let mut p = Provider::with_id(
            "native".into(),
            "Native".into(),
            serde_json::json!({
                "package": "@opencode/ai/providers/anthropic",
                "settings": {"baseURL": "https://native.example", "apiKey": "sk-native"},
                "headers": {"X-Tenant": "t"}
            }),
            None,
        );
        p.meta = Some(crate::provider::ProviderMeta {
            opencode_config_format: Some(crate::provider::OpenCodeConfigFormat::V2),
            ..Default::default()
        });
        let npm = StreamCheckService::extract_opencode_npm(&p);
        assert_eq!(npm.as_deref(), Some("@ai-sdk/anthropic"));
        assert_eq!(
            StreamCheckService::resolve_opencode_base_url(&p, npm.as_deref()).unwrap(),
            "https://native.example"
        );
        assert_eq!(
            StreamCheckService::extract_opencode_api_key(&p).unwrap(),
            "sk-native"
        );
        assert!(StreamCheckService::extract_opencode_headers(&p).is_some());
    }

    fn make_provider(settings_config: serde_json::Value) -> Provider {
        Provider::with_id(
            "test".to_string(),
            "Test".to_string(),
            settings_config,
            None,
        )
    }

    #[test]
    fn test_openclaw_uses_auth_header_true() {
        let provider = make_provider(serde_json::json!({
            "baseUrl": "https://api.longcat.chat/v1",
            "apiKey": "k",
            "api": "openai-completions",
            "authHeader": true,
        }));
        assert!(StreamCheckService::openclaw_uses_auth_header(&provider));
    }

    #[test]
    fn test_openclaw_uses_auth_header_default_false() {
        let provider = make_provider(serde_json::json!({
            "baseUrl": "https://api.deepseek.com/v1",
            "apiKey": "k",
            "api": "openai-completions",
        }));
        assert!(!StreamCheckService::openclaw_uses_auth_header(&provider));
    }

    #[test]
    fn custom_user_agent_trims_empty_and_invalid_values() {
        use crate::provider::ProviderMeta;

        let mut provider = make_provider(serde_json::json!({}));
        assert!(StreamCheckService::custom_user_agent(&provider).is_none());

        provider.meta = Some(ProviderMeta {
            custom_user_agent: Some("  claude-cli/2.1.161  ".to_string()),
            ..Default::default()
        });
        assert_eq!(
            StreamCheckService::custom_user_agent(&provider)
                .unwrap()
                .to_str()
                .unwrap(),
            "claude-cli/2.1.161"
        );

        provider.meta = Some(ProviderMeta {
            custom_user_agent: Some("   ".to_string()),
            ..Default::default()
        });
        assert!(StreamCheckService::custom_user_agent(&provider).is_none());

        provider.meta = Some(ProviderMeta {
            custom_user_agent: Some("claude-cli/2.1.161 中文".to_string()),
            ..Default::default()
        });
        assert!(StreamCheckService::custom_user_agent(&provider).is_some());

        provider.meta = Some(ProviderMeta {
            custom_user_agent: Some("claude-cli/2.1.161\nX".to_string()),
            ..Default::default()
        });
        assert!(StreamCheckService::custom_user_agent(&provider).is_none());
    }

    #[test]
    fn test_resolve_opencode_base_url_explicit_wins() {
        let provider = make_provider(serde_json::json!({
            "npm": "@ai-sdk/openai",
            "options": { "baseURL": "https://proxy.local/v1", "apiKey": "k" },
            "models": {},
        }));
        let resolved =
            StreamCheckService::resolve_opencode_base_url(&provider, Some("@ai-sdk/openai"))
                .expect("base url should resolve");
        assert_eq!(resolved, "https://proxy.local/v1");
    }

    #[test]
    fn test_resolve_opencode_base_url_falls_back_for_known_npm() {
        let provider = make_provider(serde_json::json!({
            "npm": "@ai-sdk/openai",
            "options": { "apiKey": "k" },
            "models": {},
        }));
        let resolved =
            StreamCheckService::resolve_opencode_base_url(&provider, Some("@ai-sdk/openai"))
                .expect("openai fallback should resolve");
        assert_eq!(resolved, "https://api.openai.com/v1");
    }

    #[test]
    fn hermes_api_modes_use_matching_wire_formats() {
        assert_eq!(
            StreamCheckService::resolve_hermes_api_mode("anthropic_messages").unwrap(),
            (AuthStrategy::Anthropic, "anthropic")
        );
        assert_eq!(
            StreamCheckService::resolve_hermes_api_mode("chat_completions").unwrap(),
            (AuthStrategy::Bearer, "openai_chat")
        );
        assert_eq!(
            StreamCheckService::resolve_hermes_api_mode("codex_responses").unwrap(),
            (AuthStrategy::Bearer, "openai_responses")
        );
        assert!(StreamCheckService::resolve_hermes_api_mode("unknown").is_err());
    }

    #[test]
    fn test_extract_openclaw_headers_preserves_map() {
        let provider = make_provider(serde_json::json!({
            "baseUrl": "https://example.com/v1",
            "apiKey": "k",
            "api": "openai-completions",
            "headers": { "User-Agent": "MyBot/1.0", "X-Trace": "abc" },
        }));
        let headers =
            StreamCheckService::extract_openclaw_headers(&provider).expect("headers should exist");
        assert_eq!(
            headers.get("User-Agent").and_then(|v| v.as_str()),
            Some("MyBot/1.0")
        );
        assert_eq!(headers.get("X-Trace").and_then(|v| v.as_str()), Some("abc"));
    }

    #[test]
    fn test_determine_status() {
        assert_eq!(
            StreamCheckService::determine_status(3000, 6000),
            HealthStatus::Operational
        );
        assert_eq!(
            StreamCheckService::determine_status(6000, 6000),
            HealthStatus::Operational
        );
        assert_eq!(
            StreamCheckService::determine_status(6001, 6000),
            HealthStatus::Degraded
        );
    }

    #[test]
    fn test_should_retry() {
        assert!(StreamCheckService::is_timeout_message("Request timeout"));
        assert!(StreamCheckService::is_timeout_message("request timed out"));
        assert!(StreamCheckService::is_timeout_message("connection abort"));
        assert!(!StreamCheckService::is_timeout_message("API Key invalid"));
        // 连接被拒 / DNS 失败不重试
        assert!(!StreamCheckService::is_timeout_message(
            "Connection failed: dns error"
        ));
    }

    #[test]
    fn test_should_retry_os_timeout_with_localized_text() {
        // 中文 Windows 上连接超时的系统文本不含 timeout 字样，靠分类重试
        let r = StreamCheckService::build_stream_check_result(
            Err(AppError::Network {
                message: "Connection failed: 由于连接方在一段时间后没有正确答复".to_string(),
                kind: NetworkErrorKind::Timeout,
            }),
            8000,
            1500,
            "model",
        );
        assert!(StreamCheckService::should_retry(&r));
    }

    #[test]
    fn test_build_result_network_error_carries_kind() {
        let r = StreamCheckService::build_stream_check_result(
            Err(AppError::Network {
                message: "Connection failed: refused".to_string(),
                kind: NetworkErrorKind::Refused,
            }),
            5,
            1500,
            "model",
        );
        assert!(!r.success);
        assert_eq!(r.status, HealthStatus::Failed);
        assert!(r.http_status.is_none());
        assert_eq!(r.message, "Connection failed: refused");
        assert_eq!(r.error_kind, Some(NetworkErrorKind::Refused));
        assert!(!StreamCheckService::should_retry(&r));
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["errorKind"], "refused");
    }

    #[test]
    fn test_default_config() {
        let config = StreamCheckConfig::default();
        assert_eq!(config.timeout_secs, 45);
        assert_eq!(config.max_retries, 2);
        assert_eq!(config.degraded_threshold_ms, 6000);
    }

    /// Copilot CLI：官方卡没有可检测的端点；自带模型卡的模型与请求头取自 `COPILOT_*` 环境变量。
    #[tokio::test]
    async fn test_copilot_checks_only_byok_endpoints() {
        let config = StreamCheckConfig::default();
        let login = make_provider(serde_json::json!({ "env": { "COPILOT_MODEL": "auto" } }));
        let error =
            StreamCheckService::check_once(&AppType::Copilot, &login, &config, None, None, None)
                .await
                .unwrap_err();
        assert!(error.to_string().contains("Official providers"), "{error}");

        // 新形状：第一个模型的 wireModel（没有时用 id）就是发往上游的模型
        let custom = make_provider(serde_json::json!({
            "provider": { "baseUrl": "https://relay.example/v1" },
            "models": [{ "id": "relay", "wireModel": "relay-model" }, { "id": "other" }]
        }));
        assert_eq!(
            StreamCheckService::resolve_test_model(&AppType::Copilot, &custom, &config),
            "relay-model"
        );
        // 旧版环境变量形状的卡先转换再取
        let legacy = make_provider(serde_json::json!({ "env": {
            "COPILOT_PROVIDER_BASE_URL": "https://relay.example/v1",
            "COPILOT_PROVIDER_MODEL_ID": "relay-model"
        } }));
        assert_eq!(
            StreamCheckService::resolve_test_model(&AppType::Copilot, &legacy, &config),
            "relay-model"
        );
        let headers = StreamCheckService::copilot_headers(Some(&serde_json::json!({
            "X-A": "1",
            "X-B": "two words",
            " ": "blank name",
            "X-C": 3
        })));
        assert_eq!(headers.len(), 2);
        assert_eq!(headers["X-A"], "1");
        assert_eq!(headers["X-B"], "two words");
    }

    #[test]
    fn test_parse_model_with_effort() {
        // 带 @ 分隔符
        let (model, effort) = StreamCheckService::parse_model_with_effort("gpt-5.1-codex@low");
        assert_eq!(model, "gpt-5.1-codex");
        assert_eq!(effort, Some("low".to_string()));

        // 带 # 分隔符
        let (model, effort) = StreamCheckService::parse_model_with_effort("o1-preview#high");
        assert_eq!(model, "o1-preview");
        assert_eq!(effort, Some("high".to_string()));

        // 无分隔符
        let (model, effort) = StreamCheckService::parse_model_with_effort("gpt-4o-mini");
        assert_eq!(model, "gpt-4o-mini");
        assert_eq!(effort, None);
    }

    #[test]
    fn test_detect_model_not_found() {
        let openai_404 = r#"{"error":{"message":"The model `gpt-5.4` does not exist or you do not have access to it","type":"invalid_request_error","param":null,"code":"model_not_found"}}"#;
        assert_eq!(
            StreamCheckService::detect_error_category(404, openai_404),
            Some("modelNotFound")
        );

        let anthropic_404 = r#"{"type":"error","error":{"type":"not_found_error","message":"model: claude-deprecated"}}"#;
        assert_eq!(
            StreamCheckService::detect_error_category(404, anthropic_404),
            Some("modelNotFound")
        );

        let generic_404 = r#"{"error":"Not Found"}"#;
        assert_eq!(
            StreamCheckService::detect_error_category(404, generic_404),
            None
        );
    }

    #[test]
    fn test_detect_qianfan_coding_plan_quota_errors() {
        let cases = [
            r#"{"error":{"code":"coding_plan_hour_quota_exceeded","message":"hour quota exceeded"}}"#,
            r#"{"error":{"code":"coding_plan_week_quota_exceeded","message":"week quota exceeded"}}"#,
            r#"{"error":{"code":"coding_plan_month_quota_exceeded","message":"month quota exceeded"}}"#,
        ];

        for body in cases {
            assert_eq!(
                StreamCheckService::detect_error_category(429, body),
                Some("quotaExceeded")
            );
        }
    }

    #[test]
    fn test_get_os_name() {
        let os_name = StreamCheckService::get_os_name();
        // 确保返回非空字符串
        assert!(!os_name.is_empty());
        // 在 macOS 上应该返回 "MacOS"
        #[cfg(target_os = "macos")]
        assert_eq!(os_name, "MacOS");
        // 在 Linux 上应该返回 "Linux"
        #[cfg(target_os = "linux")]
        assert_eq!(os_name, "Linux");
        // 在 Windows 上应该返回 "Windows"
        #[cfg(target_os = "windows")]
        assert_eq!(os_name, "Windows");
    }

    #[test]
    fn test_get_arch_name() {
        let arch_name = StreamCheckService::get_arch_name();
        // 确保返回非空字符串
        assert!(!arch_name.is_empty());
        // 在 ARM64 上应该返回 "arm64"
        #[cfg(target_arch = "aarch64")]
        assert_eq!(arch_name, "arm64");
        // 在 x86_64 上应该返回 "x86_64"
        #[cfg(target_arch = "x86_64")]
        assert_eq!(arch_name, "x86_64");
    }

    #[test]
    fn test_auth_strategy_imports() {
        // 验证 AuthStrategy 枚举可以正常使用
        let anthropic = AuthStrategy::Anthropic;
        let claude_auth = AuthStrategy::ClaudeAuth;
        let bearer = AuthStrategy::Bearer;

        // 验证不同的策略是不相等的
        assert_ne!(anthropic, claude_auth);
        assert_ne!(anthropic, bearer);
        assert_ne!(claude_auth, bearer);

        // 验证相同策略是相等的
        assert_eq!(anthropic, AuthStrategy::Anthropic);
        assert_eq!(claude_auth, AuthStrategy::ClaudeAuth);
        assert_eq!(bearer, AuthStrategy::Bearer);
    }

    #[test]
    fn test_resolve_claude_stream_url_for_full_url_mode() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://relay.example/v1/chat/completions",
            AuthStrategy::Bearer,
            "openai_chat",
            true,
            "gpt-5.4",
        );

        assert_eq!(url, "https://relay.example/v1/chat/completions");
    }

    #[test]
    fn test_resolve_claude_stream_url_for_gemini_native_cloudflare_vertex_full_url() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://gateway.ai.cloudflare.com/v1/account/gateway/google-vertex-ai/v1/projects/project/locations/us-central1/publishers/google/models/gemini-3.1-pro-preview:streamGenerateContent",
            AuthStrategy::Google,
            "gemini_native",
            true,
            "gemini-2.5-flash",
        );

        assert_eq!(
            url,
            "https://gateway.ai.cloudflare.com/v1/account/gateway/google-vertex-ai/v1/projects/project/locations/us-central1/publishers/google/models/gemini-3.1-pro-preview:streamGenerateContent?alt=sse"
        );
    }

    #[test]
    fn test_resolve_claude_stream_url_for_github_copilot() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://api.githubcopilot.com",
            AuthStrategy::GitHubCopilot,
            "openai_chat",
            false,
            "gpt-5.4",
        );

        assert_eq!(url, "https://api.githubcopilot.com/chat/completions");
    }

    #[test]
    fn test_resolve_claude_stream_url_for_github_copilot_responses() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://api.githubcopilot.com",
            AuthStrategy::GitHubCopilot,
            "openai_responses",
            false,
            "gpt-5.4",
        );

        assert_eq!(url, "https://api.githubcopilot.com/v1/responses");
    }

    #[test]
    fn test_resolve_claude_stream_url_for_openai_chat() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://example.com/v1",
            AuthStrategy::Bearer,
            "openai_chat",
            false,
            "gpt-5.4",
        );

        assert_eq!(url, "https://example.com/v1/chat/completions");
    }

    #[test]
    fn test_resolve_claude_stream_url_for_openai_responses() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://example.com/v1",
            AuthStrategy::Bearer,
            "openai_responses",
            false,
            "gpt-5.4",
        );

        assert_eq!(url, "https://example.com/v1/responses");
    }

    #[test]
    fn test_resolve_claude_stream_url_for_anthropic() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://api.anthropic.com",
            AuthStrategy::Anthropic,
            "anthropic",
            false,
            "claude-sonnet-4",
        );

        assert_eq!(url, "https://api.anthropic.com/v1/messages");
    }

    #[test]
    fn test_resolve_claude_stream_url_for_gemini_native() {
        let url = StreamCheckService::resolve_claude_stream_url(
            "https://generativelanguage.googleapis.com",
            AuthStrategy::Google,
            "gemini_native",
            false,
            "models/gemini-2.5-flash",
        );

        assert_eq!(
            url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
    }

    #[test]
    fn test_resolve_codex_stream_urls_for_full_url_mode() {
        let urls = StreamCheckService::resolve_codex_stream_urls(
            "https://relay.example/custom/responses",
            true,
        );

        assert_eq!(urls, vec!["https://relay.example/custom/responses"]);
    }

    #[test]
    fn test_resolve_codex_stream_urls_for_v1_base() {
        let urls =
            StreamCheckService::resolve_codex_stream_urls("https://api.openai.com/v1", false);

        assert_eq!(urls, vec!["https://api.openai.com/v1/responses"]);
    }

    #[test]
    fn test_resolve_codex_stream_urls_for_origin_base() {
        let urls = StreamCheckService::resolve_codex_stream_urls("https://api.openai.com", false);

        assert_eq!(
            urls,
            vec![
                "https://api.openai.com/responses",
                "https://api.openai.com/v1/responses",
            ]
        );
    }
}
