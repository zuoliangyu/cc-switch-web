//! Claude (Anthropic) Provider Adapter
//!
//! 支持透传模式和 OpenAI 格式转换模式
//!
//! ## API 格式
//! - **anthropic** (默认): Anthropic Messages API 格式，直接透传
//! - **openai_chat**: OpenAI Chat Completions 格式，需要 Anthropic ↔ OpenAI 转换
//! - **openai_responses**: OpenAI Responses API 格式，需要 Anthropic ↔ Responses 转换
//! - **gemini_native**: Google Gemini Native generateContent 格式，需要 Anthropic ↔ Gemini 转换
//!
//! ## 认证模式
//! - **Claude**: Anthropic 官方 API (x-api-key + anthropic-version)
//! - **ClaudeAuth**: 中转服务 (仅 Bearer 认证，无 x-api-key)
//! - **OpenRouter**: 已支持 Claude Code 兼容接口，默认透传
//! - **GitHubCopilot**: GitHub Copilot (OAuth + Copilot Token)

use super::{AuthInfo, AuthStrategy, ProviderAdapter, ProviderType};
use crate::provider::Provider;
use crate::provider_kind::is_copilot_url;
use crate::proxy::error::ProxyError;

/// 获取 Claude 供应商的 API 格式
///
/// 供 handler/forwarder 外部使用的公开函数。
/// 优先级：meta.apiFormat > settings_config.api_format > openrouter_compat_mode > 默认 "anthropic"
pub fn get_claude_api_format(provider: &Provider) -> &'static str {
    // 0) 托管 Responses OAuth 强制使用 openai_responses（不可被覆盖）
    if let Some(meta) = provider.meta.as_ref() {
        if matches!(
            meta.provider_type.as_deref(),
            Some("codex_oauth" | "xai_oauth")
        ) {
            return "openai_responses";
        }
    }

    // 1) Preferred: meta.apiFormat (SSOT, never written to Claude Code config)
    if let Some(meta) = provider.meta.as_ref() {
        if let Some(api_format) = meta.api_format.as_deref() {
            return match api_format {
                "openai_chat" => "openai_chat",
                "openai_responses" => "openai_responses",
                "gemini_native" => "gemini_native",
                _ => "anthropic",
            };
        }
    }

    // 2) Backward compatibility: legacy settings_config.api_format
    if let Some(api_format) = provider
        .settings_config
        .get("api_format")
        .and_then(|v| v.as_str())
    {
        return match api_format {
            "openai_chat" => "openai_chat",
            "openai_responses" => "openai_responses",
            "gemini_native" => "gemini_native",
            _ => "anthropic",
        };
    }

    // 3) Backward compatibility: legacy openrouter_compat_mode (bool/number/string)
    let raw = provider.settings_config.get("openrouter_compat_mode");
    let enabled = match raw {
        Some(serde_json::Value::Bool(v)) => *v,
        Some(serde_json::Value::Number(num)) => num.as_i64().unwrap_or(0) != 0,
        Some(serde_json::Value::String(value)) => {
            let normalized = value.trim().to_lowercase();
            normalized == "true" || normalized == "1"
        }
        _ => false,
    };

    if enabled {
        "openai_chat"
    } else {
        "anthropic"
    }
}

pub fn claude_api_format_needs_transform(api_format: &str) -> bool {
    matches!(
        api_format,
        "openai_chat" | "openai_responses" | "gemini_native"
    )
}

fn is_reasoning_vendor_identifier(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["deepseek", "mimo", "xiaomimimo"]
        .iter()
        .any(|hint| value.contains(hint))
}

fn should_preserve_reasoning_content_for_openai_chat(
    provider: &Provider,
    body: &serde_json::Value,
) -> bool {
    // Mistral hosts DeepSeek models but rejects the non-standard field on
    // assistant history (HTTP 422). The endpoint contract takes precedence
    // over model-name hints; retain the existing behavior for other gateways.
    if ClaudeAdapter::new()
        .extract_base_url(provider)
        .is_ok_and(|base_url| super::is_mistral_api(&base_url))
    {
        return false;
    }

    if body
        .get("model")
        .and_then(|m| m.as_str())
        .is_some_and(is_reasoning_vendor_identifier)
    {
        return true;
    }

    let settings = &provider.settings_config;
    let base_urls = [
        settings
            .get("env")
            .and_then(|env| env.get("ANTHROPIC_BASE_URL"))
            .and_then(|v| v.as_str()),
        settings.get("base_url").and_then(|v| v.as_str()),
        settings.get("baseURL").and_then(|v| v.as_str()),
        settings.get("apiEndpoint").and_then(|v| v.as_str()),
    ];

    base_urls
        .into_iter()
        .flatten()
        .any(is_reasoning_vendor_identifier)
}

/// Copilot 判定：托管 Copilot 账号、`env.ANTHROPIC_BASE_URL` 或 `baseUrl` 指向 githubcopilot.com。
fn is_github_copilot_upstream(provider: &Provider) -> bool {
    provider.is_github_copilot()
        || provider
            .settings_config
            .get("baseUrl")
            .and_then(|v| v.as_str())
            .is_some_and(is_copilot_url)
}

/// 发往 xAI Responses 的请求。OAuth 卡的地址可被改写，不能只看 base URL。
fn claude_responses_targets_xai(provider: &Provider) -> bool {
    if provider.is_xai_oauth() {
        return true;
    }
    [
        provider.settings_config.pointer("/env/ANTHROPIC_BASE_URL"),
        provider.settings_config.get("base_url"),
        provider.settings_config.get("baseURL"),
        provider.settings_config.get("apiEndpoint"),
    ]
    .into_iter()
    .flatten()
    .filter_map(serde_json::Value::as_str)
    .any(|url| crate::codex_config::codex_url_host_matches_any(url, &["api.x.ai"]))
}

fn is_gemini_model_in_body(body: &serde_json::Value) -> bool {
    body.get("model")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|model| model.to_ascii_lowercase().contains("gemini"))
}

pub fn transform_claude_request_for_api_format(
    body: serde_json::Value,
    provider: &Provider,
    api_format: &str,
    session_id: Option<&str>,
    shadow_store: Option<&super::gemini_shadow::GeminiShadowStore>,
) -> Result<serde_json::Value, ProxyError> {
    let cache_key = provider
        .meta
        .as_ref()
        .and_then(|m| m.prompt_cache_key.as_deref())
        .unwrap_or(&provider.id);

    // 转换层只给认得的模型写思考档位，其余模型由 claude_reasoning 补判（#9062）。
    let effort_plan = if matches!(api_format, "openai_chat" | "openai_responses") {
        let base_url = ClaudeAdapter::new()
            .extract_base_url(provider)
            .unwrap_or_default();
        super::claude_reasoning::plan(&body, provider, &base_url)
    } else {
        super::claude_reasoning::EffortPlan::Unchanged
    };
    match api_format {
        "openai_responses" => {
            let is_codex_oauth = provider.is_codex_oauth();
            let targets_xai = claude_responses_targets_xai(provider);
            let targets_copilot = is_github_copilot_upstream(provider)
                || ClaudeAdapter::new().is_github_copilot(provider);
            let body_has_previous_response_id =
                super::transform_responses::has_non_empty_previous_response_id(&body);
            let mut result = super::transform_responses::anthropic_to_responses(
                body,
                Some(cache_key),
                is_codex_oauth,
                false,
            )?;
            // 上游 #10136：标准 openai_responses 路由上的 GPT-6.2，未显式配置 prompt_cache_key
            // 时按 model + tools + developer 前缀哈希生成稳定 key。Web 未配置时原本用供应商 id，
            // 同一家的不同客户端 / 提示词共用一个 key；前缀哈希让它们各自命中已预热的前缀缓存。
            let explicit_cache_key = provider
                .meta
                .as_ref()
                .and_then(|m| m.prompt_cache_key.as_deref());
            let mut cache_key_source = if explicit_cache_key.is_some() {
                "provider_meta"
            } else {
                "provider_id"
            };
            if explicit_cache_key.is_none()
                && !is_codex_oauth
                && !targets_copilot
                && !targets_xai
                && !body_has_previous_response_id
            {
                if let Some(stable_key) =
                    super::transform_responses::derive_stable_responses_prompt_cache_key(&result)
                {
                    result["prompt_cache_key"] = serde_json::json!(stable_key);
                    cache_key_source = "prefix_hash";
                }
            }
            log::debug!(
                "[Cache] OpenAI Responses prompt_cache_key source={cache_key_source}, provider={}, codex_oauth={is_codex_oauth}, has_key={}",
                provider.id,
                result.get("prompt_cache_key").is_some()
            );
            // xAI 不认 Responses 的托管搜索选择器。只改发往 xAI 的请求，
            // OpenAI 自己的 `{"type":"web_search"}` 保持不动。
            if targets_xai {
                super::transform_responses::rewrite_xai_hosted_web_search_tool_choice(&mut result);
            }
            if provider.is_xai_oauth() {
                const REASONING_MARKER: &str = "reasoning.encrypted_content";
                let mut include = result
                    .get("include")
                    .and_then(serde_json::Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if !include
                    .iter()
                    .any(|item| item.as_str() == Some(REASONING_MARKER))
                {
                    include.push(serde_json::json!(REASONING_MARKER));
                }
                result["include"] = serde_json::Value::Array(include);
            }
            if is_gemini_model_in_body(&result) {
                super::transform_responses::demote_mid_conversation_system_messages(&mut result);
            }
            super::claude_reasoning::apply(&mut result, api_format, effort_plan);
            Ok(result)
        }
        "openai_chat" => {
            let preserve_reasoning_content =
                should_preserve_reasoning_content_for_openai_chat(provider, &body);
            let mut result = super::transform::anthropic_to_openai_with_reasoning_content(
                body,
                preserve_reasoning_content,
            )?;
            // GitHub Copilot 的 OpenAI Chat 端点不支持 `stop` 参数，携带该字段会直接返回 400。
            // Claude Code auto mode 的 classifier 请求会带 stop_sequences（转换后即为 stop），
            // 仅在 Copilot 路径移除该字段，其它 OpenAI 兼容上游继续保留 stop 语义（上游 #5175）。
            if is_github_copilot_upstream(provider) {
                if let Some(obj) = result.as_object_mut() {
                    obj.remove("stop");
                }
            }
            // OpenAI 兼容网关（Copilot、第三方中转站等）给 Gemini 模型转格式时，
            // 会把所有 system 消息提进开头的 systemInstruction；Claude Code /
            // Desktop 每轮追加的中途 system 消息于是改写请求开头，打穿前缀缓存
            // （#9613 / #10090）。对所有 Gemini 模型把中途 system 原位改成 user。
            if is_gemini_model_in_body(&result) {
                super::transform::demote_mid_conversation_system_messages(&mut result);
            }
            super::claude_reasoning::apply(&mut result, api_format, effort_plan);
            Ok(result)
        }
        "gemini_native" => super::transform_gemini::anthropic_to_gemini_with_shadow(
            body,
            shadow_store,
            Some(&provider.id),
            session_id,
        ),
        _ => Ok(body),
    }
}

/// Claude 适配器
pub struct ClaudeAdapter;

impl ClaudeAdapter {
    pub fn new() -> Self {
        Self
    }

    /// 获取供应商类型
    ///
    /// 根据 base_url 和 auth_mode 检测具体的供应商类型：
    /// - CodexOAuth: meta.provider_type 为 codex_oauth
    /// - GitHubCopilot: meta.provider_type 为 github_copilot 或 base_url 包含 githubcopilot.com
    /// - OpenRouter: base_url 包含 openrouter.ai
    /// - ClaudeAuth: auth_mode 为 bearer_only
    /// - Claude: 默认 Anthropic 官方
    pub fn provider_type(&self, provider: &Provider) -> ProviderType {
        if self.get_api_format(provider) == "gemini_native" {
            return match self.extract_key(provider) {
                Some(key) if key.starts_with("ya29.") || key.starts_with('{') => {
                    ProviderType::GeminiCli
                }
                _ => ProviderType::Gemini,
            };
        }

        if provider.is_codex_oauth() {
            return ProviderType::CodexOAuth;
        }

        if provider.is_xai_oauth() {
            return ProviderType::XaiOAuth;
        }

        if self.is_github_copilot(provider) {
            return ProviderType::GitHubCopilot;
        }

        // 检测 OpenRouter
        if self.is_openrouter(provider) {
            return ProviderType::OpenRouter;
        }

        // 检测 ClaudeAuth (仅 Bearer 认证)
        if self.is_bearer_only_mode(provider) {
            return ProviderType::ClaudeAuth;
        }

        ProviderType::Claude
    }

    /// `Provider::is_github_copilot`, plus old data whose Copilot URL sits in
    /// `base_url` / `baseURL` / `apiEndpoint` instead of `env.ANTHROPIC_BASE_URL`.
    fn is_github_copilot(&self, provider: &Provider) -> bool {
        provider.is_github_copilot()
            || self
                .extract_base_url(provider)
                .is_ok_and(|base_url| is_copilot_url(&base_url))
    }

    /// 检测是否使用 OpenRouter
    fn is_openrouter(&self, provider: &Provider) -> bool {
        if let Ok(base_url) = self.extract_base_url(provider) {
            return base_url.contains("openrouter.ai");
        }
        false
    }

    /// 获取 API 格式
    ///
    /// 从 provider.meta.api_format 读取格式设置：
    /// - "anthropic" (默认): Anthropic Messages API 格式，直接透传
    /// - "openai_chat": OpenAI Chat Completions 格式，需要格式转换
    /// - "openai_responses": OpenAI Responses API 格式，需要格式转换
    fn get_api_format(&self, provider: &Provider) -> &'static str {
        get_claude_api_format(provider)
    }

    /// 检测是否为仅 Bearer 认证模式
    fn is_bearer_only_mode(&self, provider: &Provider) -> bool {
        // 检查 settings_config 中的 auth_mode
        if let Some(auth_mode) = provider
            .settings_config
            .get("auth_mode")
            .and_then(|v| v.as_str())
        {
            if auth_mode == "bearer_only" {
                return true;
            }
        }

        // 检查 env 中的 AUTH_MODE
        if let Some(env) = provider.settings_config.get("env") {
            if let Some(auth_mode) = env.get("AUTH_MODE").and_then(|v| v.as_str()) {
                if auth_mode == "bearer_only" {
                    return true;
                }
            }
        }

        false
    }

    /// 从 Provider 配置中提取 API Key
    fn extract_key(&self, provider: &Provider) -> Option<String> {
        if let Some(env) = provider.settings_config.get("env") {
            // Anthropic 标准 key
            if let Some(key) = env
                .get("ANTHROPIC_AUTH_TOKEN")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                log::debug!("[Claude] 使用 ANTHROPIC_AUTH_TOKEN");
                return Some(key.to_string());
            }
            if let Some(key) = env
                .get("ANTHROPIC_API_KEY")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                log::debug!("[Claude] 使用 ANTHROPIC_API_KEY");
                return Some(key.to_string());
            }
            // OpenRouter key
            if let Some(key) = env
                .get("OPENROUTER_API_KEY")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                log::debug!("[Claude] 使用 OPENROUTER_API_KEY");
                return Some(key.to_string());
            }
            // 备选 OpenAI key (用于 OpenRouter)
            if let Some(key) = env
                .get("OPENAI_API_KEY")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                log::debug!("[Claude] 使用 OPENAI_API_KEY");
                return Some(key.to_string());
            }
            // Bedrock 原生 API Key；旧行仍通过下面的顶层 apiKey 兼容。
            if let Some(key) = env
                .get("AWS_BEARER_TOKEN_BEDROCK")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(key.to_string());
            }
        }

        // 尝试直接获取
        if let Some(key) = provider
            .settings_config
            .get("apiKey")
            .or_else(|| provider.settings_config.get("api_key"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            log::debug!("[Claude] 使用 apiKey/api_key");
            return Some(key.to_string());
        }

        log::warn!("[Claude] 未找到有效的 API Key");
        None
    }

    /// 根据 env 中填写的变量名推断 Anthropic 默认走哪种鉴权策略。
    ///
    /// 与 Anthropic SDK 原生语义保持一致：
    /// - `ANTHROPIC_AUTH_TOKEN` → `ClaudeAuth`（发送 `Authorization: Bearer`）
    /// - `ANTHROPIC_API_KEY`    → `Anthropic` （发送 `x-api-key`）
    ///
    /// 优先级与 [`extract_key`] 一致；两者都缺时返回 `None` 由调用方决定 fallback。
    fn infer_anthropic_auth_strategy(&self, provider: &Provider) -> Option<AuthStrategy> {
        let env = provider.settings_config.get("env")?;

        let has_value = |key: &str| -> bool {
            env.get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_some()
        };

        if has_value("ANTHROPIC_AUTH_TOKEN") {
            return Some(AuthStrategy::ClaudeAuth);
        }
        if has_value("ANTHROPIC_API_KEY") {
            return Some(AuthStrategy::Anthropic);
        }
        None
    }
}

impl Default for ClaudeAdapter {
    fn default() -> Self {
        Self::new()
    }
}

/// 完整 API 端点路径后缀。`base_url` 以其中之一结尾时，说明用户粘贴的是完整
/// 端点地址（即使 `isFullUrl` 开关未开启也可能发生）。`build_url` 必须先剥离
/// 再拼接，否则会产出 `.../chat/completions/v1/messages` 一类的双重路径（404）。
/// 必须小写；匹配时忽略大小写、尾部斜杠与 query/fragment。
const FULL_ENDPOINT_SUFFIXES: [&str; 4] = [
    "/v1/chat/completions",
    "/chat/completions",
    "/v1/messages",
    "/claude/v1/messages",
];

/// 剥离 `base_url` 尾部的完整端点路径，返回可用于拼接的根地址。
/// 未命中任何已知后缀时原样返回。
fn strip_full_endpoint_suffix(base_url: &str) -> &str {
    let path = base_url
        .split_once(['?', '#'])
        .map(|(head, _)| head)
        .unwrap_or(base_url);
    let trimmed = path.trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    for suffix in FULL_ENDPOINT_SUFFIXES {
        if lower.ends_with(suffix) {
            return &trimmed[..trimmed.len() - suffix.len()];
        }
    }
    base_url
}

impl ProviderAdapter for ClaudeAdapter {
    fn name(&self) -> &'static str {
        "Claude"
    }

    fn extract_base_url(&self, provider: &Provider) -> Result<String, ProxyError> {
        if provider.is_codex_oauth() {
            return Ok("https://chatgpt.com/backend-api/codex".to_string());
        }

        if provider.is_xai_oauth() {
            return Ok(super::XAI_API_BASE_URL.to_string());
        }

        // 1. 从 env 中获取
        if let Some(env) = provider.settings_config.get("env") {
            if let Some(url) = env.get("ANTHROPIC_BASE_URL").and_then(|v| v.as_str()) {
                return Ok(url.trim_end_matches('/').to_string());
            }
        }

        // 2. 尝试直接获取
        if let Some(url) = provider
            .settings_config
            .get("base_url")
            .and_then(|v| v.as_str())
        {
            return Ok(url.trim_end_matches('/').to_string());
        }

        if let Some(url) = provider
            .settings_config
            .get("baseURL")
            .and_then(|v| v.as_str())
        {
            return Ok(url.trim_end_matches('/').to_string());
        }

        if let Some(url) = provider
            .settings_config
            .get("apiEndpoint")
            .and_then(|v| v.as_str())
        {
            return Ok(url.trim_end_matches('/').to_string());
        }

        Err(ProxyError::ConfigError(
            "Claude Provider 缺少 base_url 配置".to_string(),
        ))
    }

    fn extract_auth(&self, provider: &Provider) -> Option<AuthInfo> {
        let provider_type = self.provider_type(provider);

        // GitHub Copilot 使用特殊的认证策略
        // 实际的 token 会在代理请求时动态获取
        if provider_type == ProviderType::GitHubCopilot {
            // 返回一个占位符，实际 token 由 CopilotAuthManager 动态提供
            return Some(AuthInfo::new(
                "copilot_placeholder".to_string(),
                AuthStrategy::GitHubCopilot,
            ));
        }

        if provider_type == ProviderType::CodexOAuth {
            return Some(AuthInfo::new(
                "codex_oauth_placeholder".to_string(),
                AuthStrategy::CodexOAuth,
            ));
        }

        if provider_type == ProviderType::XaiOAuth {
            return Some(AuthInfo::new(
                "xai_oauth_placeholder".to_string(),
                AuthStrategy::XaiOAuth,
            ));
        }

        let key = self.extract_key(provider)?;

        match provider_type {
            ProviderType::GeminiCli => {
                match super::gemini::GeminiAdapter::new().parse_oauth_credentials(&key) {
                    Some(creds) if !creds.access_token.is_empty() => {
                        Some(AuthInfo::with_access_token(key, creds.access_token))
                    }
                    Some(_) => {
                        log::warn!(
                            "[Gemini OAuth] access_token missing or empty for provider `{}`; bearer auth may fail with 401",
                            provider.id
                        );
                        Some(AuthInfo::new(key, AuthStrategy::GoogleOAuth))
                    }
                    None => Some(AuthInfo::new(key, AuthStrategy::GoogleOAuth)),
                }
            }
            ProviderType::Gemini => Some(AuthInfo::new(key, AuthStrategy::Google)),
            ProviderType::OpenRouter => Some(AuthInfo::new(key, AuthStrategy::Bearer)),
            ProviderType::ClaudeAuth => Some(AuthInfo::new(key, AuthStrategy::ClaudeAuth)),
            _ => {
                // OpenAI Chat / Responses 协议只认 Authorization: Bearer；变量名推断只对
                // Anthropic Messages 上游有意义，选了 ANTHROPIC_API_KEY 也不能发 x-api-key。
                if matches!(
                    self.get_api_format(provider),
                    "openai_chat" | "openai_responses"
                ) {
                    return Some(AuthInfo::new(key, AuthStrategy::Bearer));
                }
                // 按 env 中的变量名推断鉴权策略，对齐 Anthropic SDK 语义：
                // ANTHROPIC_AUTH_TOKEN → Authorization: Bearer
                // ANTHROPIC_API_KEY    → x-api-key
                // 其他来源（apiKey 直填等）默认走 x-api-key（Anthropic 官方协议）。
                let strategy = self
                    .infer_anthropic_auth_strategy(provider)
                    .unwrap_or(AuthStrategy::Anthropic);
                Some(AuthInfo::new(key, strategy))
            }
        }
    }

    fn build_url(&self, base_url: &str, endpoint: &str) -> String {
        if base_url == "https://chatgpt.com/backend-api/codex" {
            let _ = endpoint;
            return "https://chatgpt.com/backend-api/codex/responses".to_string();
        }

        if base_url == super::XAI_API_BASE_URL {
            let query = endpoint.split_once('?').map(|(_, query)| query);
            return match query {
                Some(query) if !query.is_empty() => {
                    format!("{}/responses?{query}", super::XAI_API_BASE_URL)
                }
                _ => format!("{}/responses", super::XAI_API_BASE_URL),
            };
        }

        // NOTE:
        // 过去 OpenRouter 只有 OpenAI Chat Completions 兼容接口，需要把 Claude 的 `/v1/messages`
        // 映射到 `/v1/chat/completions`，并做 Anthropic ↔ OpenAI 的格式转换。
        //
        // 现在 OpenRouter 已推出 Claude Code 兼容接口，因此默认直接透传 endpoint。
        // 如需回退旧逻辑，可在 forwarder 中根据 needs_transform 改写 endpoint。
        //
        // base_url 若已以完整端点路径结尾（如粘贴了 `.../v1/chat/completions`），
        // 先剥离再拼接，避免双重路径（`.../chat/completions/v1/messages` → 404）。
        let mut base = format!(
            "{}/{}",
            strip_full_endpoint_suffix(base_url).trim_end_matches('/'),
            endpoint.trim_start_matches('/')
        );

        // 去除重复的 /v1/v1（可能由 base_url 与 endpoint 都带版本导致）
        while base.contains("/v1/v1") {
            base = base.replace("/v1/v1", "/v1");
        }

        base
    }

    fn get_auth_headers(&self, auth: &AuthInfo) -> Vec<(http::HeaderName, http::HeaderValue)> {
        use http::{HeaderName, HeaderValue};
        // 注意：anthropic-version 由 forwarder.rs 统一处理（透传客户端值或设置默认值）
        let bearer = format!("Bearer {}", auth.api_key);
        match auth.strategy {
            AuthStrategy::Anthropic => {
                vec![(
                    HeaderName::from_static("x-api-key"),
                    HeaderValue::from_str(&auth.api_key).unwrap(),
                )]
            }
            AuthStrategy::ClaudeAuth | AuthStrategy::Bearer => {
                vec![(
                    HeaderName::from_static("authorization"),
                    HeaderValue::from_str(&bearer).unwrap(),
                )]
            }
            AuthStrategy::Google | AuthStrategy::GoogleWithBearer => vec![(
                HeaderName::from_static("x-goog-api-key"),
                HeaderValue::from_str(&auth.api_key).unwrap(),
            )],
            AuthStrategy::GoogleOAuth => {
                let token = auth.access_token.as_ref().unwrap_or(&auth.api_key);
                vec![
                    (
                        HeaderName::from_static("authorization"),
                        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
                    ),
                    (
                        HeaderName::from_static("x-goog-api-client"),
                        HeaderValue::from_static("GeminiCLI/1.0"),
                    ),
                ]
            }
            AuthStrategy::CodexOAuth => {
                vec![
                    (
                        HeaderName::from_static("authorization"),
                        HeaderValue::from_str(&bearer).unwrap(),
                    ),
                    (
                        HeaderName::from_static("originator"),
                        HeaderValue::from_static(super::codex_oauth_auth::CODEX_OAUTH_ORIGINATOR),
                    ),
                    (
                        HeaderName::from_static("version"),
                        HeaderValue::from_static(
                            super::codex_oauth_auth::CODEX_OAUTH_CLIENT_VERSION,
                        ),
                    ),
                ]
            }
            AuthStrategy::XaiOAuth => vec![(
                HeaderName::from_static("authorization"),
                HeaderValue::from_str(&bearer).unwrap(),
            )],
            AuthStrategy::GitHubCopilot => {
                vec![
                    (
                        HeaderName::from_static("authorization"),
                        HeaderValue::from_str(&bearer).unwrap(),
                    ),
                    (
                        HeaderName::from_static("editor-version"),
                        HeaderValue::from_static(super::copilot_auth::COPILOT_EDITOR_VERSION),
                    ),
                    (
                        HeaderName::from_static("editor-plugin-version"),
                        HeaderValue::from_static(super::copilot_auth::COPILOT_PLUGIN_VERSION),
                    ),
                    (
                        HeaderName::from_static("copilot-integration-id"),
                        HeaderValue::from_static(super::copilot_auth::COPILOT_INTEGRATION_ID),
                    ),
                    (
                        HeaderName::from_static("user-agent"),
                        HeaderValue::from_static(super::copilot_auth::COPILOT_USER_AGENT),
                    ),
                    (
                        HeaderName::from_static("x-github-api-version"),
                        HeaderValue::from_static(super::copilot_auth::COPILOT_API_VERSION),
                    ),
                    (
                        HeaderName::from_static("openai-intent"),
                        HeaderValue::from_static("conversation-panel"),
                    ),
                ]
            }
        }
    }

    fn needs_transform(&self, provider: &Provider) -> bool {
        if provider.is_codex_oauth() {
            return true;
        }

        if provider.is_xai_oauth() {
            return true;
        }

        // GitHub Copilot 总是需要格式转换 (Anthropic → OpenAI)
        if self.is_github_copilot(provider) {
            return true;
        }

        // 根据 api_format 配置决定是否需要格式转换
        // - "anthropic" (默认): 直接透传，无需转换
        // - "openai_chat": 需要 Anthropic ↔ OpenAI Chat Completions 格式转换
        // - "openai_responses": 需要 Anthropic ↔ OpenAI Responses API 格式转换
        matches!(
            self.get_api_format(provider),
            "openai_chat" | "openai_responses" | "gemini_native"
        )
    }

    fn transform_request(
        &self,
        body: serde_json::Value,
        provider: &Provider,
    ) -> Result<serde_json::Value, ProxyError> {
        transform_claude_request_for_api_format(
            body,
            provider,
            self.get_api_format(provider),
            None,
            None,
        )
    }
}

#[cfg(test)]
mod tests;
