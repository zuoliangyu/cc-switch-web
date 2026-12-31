//! 请求转发器
//!
//! 负责将请求转发到上游Provider，支持故障转移

mod copilot;
mod diagnostics;
mod endpoint;
mod headers;
mod managed_auth;
mod opencode;
mod request_body;
mod request_compression;
mod response_check;
mod send;

pub use request_body::ForwardBody;

use super::hyper_client::ProxyResponse;
use super::{
    body_filter::filter_private_params_with_whitelist,
    error::*,
    failover_switch::FailoverSwitchManager,
    log_codes::fwd as log_fwd,
    provider_router::ProviderRouter,
    providers::{
        gemini_shadow::GeminiShadowStore, get_adapter, AuthInfo, AuthStrategy, ClaudeAdapter,
        ProviderAdapter, ProviderType,
    },
    thinking_budget_rectifier::{
        rectify_thinking_budget, rectify_thinking_disabled, should_rectify_thinking_budget,
        should_rectify_thinking_disabled,
    },
    thinking_rectifier::{
        normalize_thinking_type, rectify_anthropic_request, should_rectify_thinking_signature,
    },
    types::{OptimizerConfig, PrivacyFilterConfig, ProxyStatus, RectifierConfig},
    upstream_stream_mode::{self, UpstreamStreamMode, UpstreamWire},
    ProxyError,
};
use crate::proxy::providers::codex_oauth_auth::CodexOAuthManager;
use crate::proxy::providers::copilot_auth::{CopilotAuthError, CopilotAuthManager};
use crate::proxy::providers::copilot_model_map::{
    transport_for, CopilotProtocol, CopilotTransport, ResolvedCopilotModel,
};
use crate::proxy::providers::xai_oauth_auth::XaiOAuthManager;
use crate::sync_utils::MutexExt;
use crate::{
    app_config::AppType,
    provider::{CodexCopilotApiFormat, LocalProxyRequestOverrides, Provider},
};
use bytes::Bytes;
use copilot::*;
use diagnostics::*;
use endpoint::*;
use futures::StreamExt;
use headers::*;
use http::Extensions;
use opencode::*;
use request_body::*;
use response_check::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::sync::RwLock;

/// 出站请求中如果发现这个占位符，说明上游 token 注入失败 —— 必须拒发，
/// 避免把 PROXY_MANAGED 字面量带到上游（特别是托管账号上游 `*.githubcopilot.com`
/// 和 `chatgpt.com/backend-api/codex`）。跟随上游 cc-switch 61e68d75。
const PROXY_AUTH_PLACEHOLDER: &str = "PROXY_MANAGED";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexUpstreamFormat {
    NativeResponses,
    ChatCompletions,
    Anthropic,
    GeminiNative,
}

pub struct ForwardResult {
    pub response: ProxyResponse,
    pub provider: Provider,
    pub claude_api_format: Option<String>,
    /// Wire format selected for this specific Codex Responses request.
    ///
    /// Copilot chooses this per model, so response handlers must consume this
    /// value rather than re-deriving the format from static provider metadata.
    pub codex_upstream_format: Option<CodexUpstreamFormat>,
    /// 本次实际发往上游的模型（请求体定稿后的 `model`）。同一张 Copilot 卡可能按模型
    /// 走不同的兼容处理，响应侧要按它判断，而不是按卡片默认模型。
    pub outbound_model: Option<String>,
    /// 活跃连接 RAII guard：随响应一起流转到 response_processor / handle_claude_transform，
    /// 最终被 move 进流式 body future（或非流式响应作用域），覆盖整个响应生命周期。
    pub(crate) connection_guard: Option<ActiveConnectionGuard>,
}

pub struct ForwardError {
    pub error: ProxyError,
    pub provider: Option<Provider>,
    /// 最后一次尝试发往上游的模型名（映射之后）。错误行记这个，不记客户端别名：
    /// 路由下 Desktop 的 claude-haiku-* 实际发的是映射后的模型，记别名会被当成调错了模型。
    pub outbound_model: Option<String>,
}

/// 活跃连接 RAII guard（上游 `206125b4e`）
///
/// 构造时把 `ProxyStatus.active_connections` +1；Drop 时优先直接 -1，锁被占用才调度
/// 异步任务，从而支持把 guard move 进流式 body future（stream 自然结束时 guard 与
/// future 一起 drop）。
///
/// 构造时还按客户端请求记一次 `total_requests` / `last_request_at`（上游 `f2ae9823c`，
/// 终态取上游 `5eeac32c`）：一个客户端请求不论试了几家都只计一次；配合
/// [`RequestForwarder::record_failed_request`]（上游 `c26e6ec3`），失败数也只在这个请求
/// 最终失败时加一，成功率 = 成功请求数 / 客户端请求数。
pub(crate) struct ActiveConnectionGuard {
    status: Arc<RwLock<ProxyStatus>>,
}

impl ActiveConnectionGuard {
    pub(crate) async fn acquire(status: Arc<RwLock<ProxyStatus>>) -> Self {
        let last_request_at = chrono::Utc::now().to_rfc3339();
        {
            let mut s = status.write().await;
            s.active_connections = s.active_connections.saturating_add(1);
            s.total_requests = s.total_requests.saturating_add(1);
            s.last_request_at = Some(last_request_at);
        }
        Self { status }
    }
}

impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        if let Ok(mut status) = self.status.try_write() {
            status.active_connections = status.active_connections.saturating_sub(1);
            return;
        }
        // Drop 不能 await：把减量操作调度到 tokio runtime
        let status = self.status.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let mut s = status.write().await;
                s.active_connections = s.active_connections.saturating_sub(1);
            });
        }
        // 没有 runtime 时静默丢失计数（仅 UI 展示用，可接受最终一致性）
    }
}

/// The provider and client request one failover attempt sends; the attempt
/// and its rectifier retries differ only in the body.
///
/// Web 的转发默认发 POST，方法放在转发器上（[`RequestForwarder::method`]），比上游少 `method`。
#[derive(Clone, Copy)]
struct Attempt<'a> {
    app_type: &'a AppType,
    provider: &'a Provider,
    endpoint: &'a str,
    headers: &'a axum::http::HeaderMap,
    extensions: &'a Extensions,
    adapter: &'a dyn ProviderAdapter,
}

pub struct RequestForwarder {
    stack_request: bool,
    /// 发往上游的 HTTP 方法。Web 的 `forward_with_retry` 不带 `method`，默认 POST；
    /// Antigravity 路由模式要原样转 GET（`/v1beta/models` 等），由 handler 用
    /// [`Self::method`] 设置。
    method: http::Method,
    /// 这个请求走故障转移队列（故障转移开着）。Codex 换家时据此按目标家改模型名，见
    /// [`super::model_mapper::map_codex_failover_model`]。
    failover_chain: bool,
    /// 共享的 ProviderRouter（持有熔断器状态）
    router: Arc<ProviderRouter>,
    status: Arc<RwLock<ProxyStatus>>,
    current_providers: Arc<RwLock<std::collections::HashMap<String, (String, String)>>>,
    gemini_shadow: Arc<GeminiShadowStore>,
    /// 故障转移切换管理器
    failover_manager: Arc<FailoverSwitchManager>,
    /// Copilot 鉴权状态（显式注入，避免依赖旧运行时容器状态）
    copilot_auth_state: Arc<RwLock<CopilotAuthManager>>,
    /// Codex OAuth 鉴权状态
    codex_oauth_state: Arc<RwLock<CodexOAuthManager>>,
    /// xAI OAuth 鉴权状态
    xai_oauth_state: Arc<RwLock<XaiOAuthManager>>,
    /// 请求开始时的"当前供应商 ID"（用于判断是否需要同步前端状态）
    current_provider_id_at_start: String,
    /// 请求开始时的应用路由版本号；None 表示不写回故障转移结果
    route_revision: Option<u64>,
    /// 代理会话 ID（用于 Gemini Native shadow replay）
    session_id: String,
    /// Session ID 是否由客户端提供；生成值不能作为上游缓存身份。
    session_client_provided: bool,
    /// 整流器配置
    rectifier_config: RectifierConfig,
    /// 优化器配置
    optimizer_config: OptimizerConfig,
    /// 非流式请求超时（秒）
    non_streaming_timeout: std::time::Duration,
    /// 流式首包超时。Claude 转 Responses 的流在重试循环里等首个有效事件时，每读一块都按它计时
    /// （0 表示不限）；带密文状态的流压住等首个事件时，最多按它与 10 秒中较小的一个计时；
    /// 流式请求等上游响应头（reqwest 与 hyper 两条路径）也按它计时，见
    /// [`send::upstream_header_timeout`]。
    streaming_first_byte_timeout: std::time::Duration,
    /// 最近一次 `forward` 实际选用的 Codex 上游格式（每个请求一个转发器实例）
    last_codex_upstream_format: std::sync::Mutex<Option<CodexUpstreamFormat>>,
    last_outbound_model: std::sync::Mutex<Option<String>>,
    /// 隐私过滤配置。在 [`Self::forward`] 里对定稿的上游请求体执行，每次尝试都会执行。
    privacy_filter: PrivacyFilterConfig,
    /// Copilot Auto 会话（`/auto` 选模结果与 session token），跨请求复用；由 handler 从
    /// `ProxyState` 注入，测试用转发器各自一份。
    pub(crate) copilot_auto_sessions: Arc<super::copilot_auto_session::AutoSessionManager>,
    /// 用例把 Codex OAuth 的上游换成本机服务器
    #[cfg(test)]
    test_codex_oauth_base_url: Option<String>,
}

impl RequestForwarder {
    pub fn copilot_auto_sessions(
        mut self,
        sessions: Arc<super::copilot_auto_session::AutoSessionManager>,
    ) -> Self {
        self.copilot_auto_sessions = sessions;
        self
    }

    /// Copilot Auto 一次尝试（含 /auto 选模、401 后重来一次）的总时限。
    fn copilot_auto_timeout_budget(&self, streaming: bool) -> std::time::Duration {
        let configured = if streaming && !self.streaming_first_byte_timeout.is_zero() {
            self.streaming_first_byte_timeout
        } else {
            self.non_streaming_timeout
        };
        if configured.is_zero() {
            std::time::Duration::from_secs(600)
        } else {
            configured
        }
    }

    fn last_codex_upstream_format(&self) -> Option<CodexUpstreamFormat> {
        *self.last_codex_upstream_format.lock_recover()
    }

    fn last_outbound_model(&self) -> Option<String> {
        self.last_outbound_model.lock_recover().clone()
    }

    fn record_outbound_model(&self, model: Option<String>) {
        *self.last_outbound_model.lock_recover() = model;
    }

    fn record_codex_upstream_format(&self, format: Option<CodexUpstreamFormat>) {
        *self.last_codex_upstream_format.lock_recover() = format;
    }

    pub fn stack_request(mut self, value: bool) -> Self {
        self.stack_request = value;
        self
    }

    /// 发往上游的 HTTP 方法（默认 POST）。
    pub fn method(mut self, method: http::Method) -> Self {
        self.method = method;
        self
    }

    /// 这个请求走故障转移队列（故障转移开着）。
    pub fn failover_chain(mut self, failover_chain: bool) -> Self {
        self.failover_chain = failover_chain;
        self
    }

    /// 请求开始（读路由策略之前）时取到的应用路由版本号，见 [`Database::route_revision`]。
    ///
    /// [`Database::route_revision`]: crate::database::Database::route_revision
    pub(crate) fn route_revision(mut self, route_revision: u64) -> Self {
        self.route_revision = Some(route_revision);
        self
    }

    /// 记下这个应用实际用的供应商（界面「当前目标」显示用）。路由在请求途中被改过时，
    /// 旧请求的上游不再覆盖显示。
    async fn note_active_provider(
        &self,
        app_type: &AppType,
        app_type_str: &str,
        provider: &Provider,
    ) {
        if !self.routing_state_enabled() {
            return;
        }
        if self
            .route_revision
            .is_some_and(|revision| revision != self.router.route_revision(app_type))
        {
            return;
        }
        let mut current_providers = self.current_providers.write().await;
        current_providers.insert(
            app_type_str.to_string(),
            (provider.id.clone(), provider.name.clone()),
        );
    }

    /// 故障转移换到别家成功后，后台把路由写回成这一家。只有走故障转移队列、并带着路由
    /// 版本号的请求才写回；写回时版本号变了或故障转移已关就作废（见 `record_failover`）。
    fn spawn_failover_writeback(&self, app_type_str: &str, provider: &Provider) {
        let Some(revision) = self.route_revision.filter(|_| self.failover_chain) else {
            return;
        };
        let fm = self.failover_manager.clone();
        let pid = provider.id.clone();
        let pname = provider.name.clone();
        let at = app_type_str.to_string();
        tokio::spawn(async move {
            let _ = fm.try_switch(&at, &pid, &pname, revision).await;
        });
    }

    /// 设置隐私过滤配置
    pub fn privacy_filter(mut self, config: PrivacyFilterConfig) -> Self {
        self.privacy_filter = config;
        self
    }

    /// 隐私过滤：开关打开时脱敏请求体。[`Self::forward`] 每次尝试都会调用：
    ///
    /// 1. `client`：模型映射之后、主要的协议转换之前，请求体还是客户端格式，分得清用户文本
    ///    和工具结果。更早的 Bedrock 预处理、分类器重试检查只在本地读写，不外发内容。
    /// 2. `override`（只有供应商配置了本地 body 覆写时）：合并前过滤覆写的临时副本，见
    ///    [`Self::privacy_filtered_overrides`]。
    /// 3. `upstream`（正文在 `client` 那一遍之后又被改写时）：所有变换（格式转换、历史回填、
    ///    压缩摘要回放、本地 body 覆写）之后、
    ///    日志哈希和序列化之前，兜住代理自己补进请求的内容。转换会把孤儿工具结果降级成用户
    ///    文本，这些内容在这一遍按用户文本过滤（宁可多脱敏）。
    ///
    /// 上游另有 Copilot 优化器的 `copilot` 一遍（孤儿 tool_result 降级、合并之后）；Web 的
    /// 转发器没有接 Claude 侧 Copilot 优化器，这一遍不适用。
    ///
    /// 内容派生的标识（OpenCode 会话指纹）仍是对已过滤正文算 SHA-256。替换结果与原文相同的
    /// 命中不改写、不计数。占位符跟随界面语言（见
    /// [`super::privacy_filter::placeholder_language`]）。
    fn apply_privacy_filter(&self, app_type: &AppType, body: &mut Value, stage: &str) {
        if !self.privacy_filter.enabled {
            return;
        }
        let language = super::privacy_filter::placeholder_language();
        let placeholders = super::privacy_filter::Placeholders::for_language(&language);
        let count = super::privacy_filter::redact_request_body_with_config(
            body,
            placeholders,
            &self.privacy_filter,
        );
        if count > 0 {
            log::info!(
                "[{}] Privacy filter redacted {} item(s) in {} body, session: {}",
                app_type.as_str(),
                count,
                stage,
                self.session_id
            );
        }
    }

    /// 本地 body 覆写是在客户端那一遍之后才合并进请求体的内容，合并前先过滤一份临时副本。
    /// 持久化的供应商配置不改；只用到 body，headers 不参与合并。
    fn privacy_filtered_overrides(
        &self,
        app_type: &AppType,
        overrides: &LocalProxyRequestOverrides,
    ) -> LocalProxyRequestOverrides {
        let mut body = overrides.body.clone();
        if let Some(body) = body.as_mut() {
            self.apply_privacy_filter(app_type, body, "override");
        }
        LocalProxyRequestOverrides {
            headers: Default::default(),
            body,
        }
    }
    fn routing_state_enabled(&self) -> bool {
        !self.stack_request
    }

    fn apply_media_prevention(&self, body: &mut Value, provider: &Provider) -> usize {
        if !(self.rectifier_config.enabled && self.rectifier_config.request_media_fallback) {
            return 0;
        }
        super::media_sanitizer::replace_images_for_text_only_model(
            body,
            provider,
            self.rectifier_config.request_media_heuristic,
        )
    }

    /// `provider_body = None` 只检查错误和开关，让调用方按需重建正文。
    fn media_retry_should_trigger(
        &self,
        adapter_name: &str,
        already_retried: bool,
        provider_body: Option<&Value>,
        error: &ProxyError,
    ) -> bool {
        matches!(adapter_name, "Claude" | "Codex")
            && self.rectifier_config.enabled
            && self.rectifier_config.request_media_fallback
            && !already_retried
            && super::media_sanitizer::is_unsupported_image_error(error)
            && provider_body.is_none_or(super::media_sanitizer::contains_image_blocks)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        router: Arc<ProviderRouter>,
        non_streaming_timeout: u64,
        status: Arc<RwLock<ProxyStatus>>,
        current_providers: Arc<RwLock<std::collections::HashMap<String, (String, String)>>>,
        gemini_shadow: Arc<GeminiShadowStore>,
        failover_manager: Arc<FailoverSwitchManager>,
        copilot_auth_state: Arc<RwLock<CopilotAuthManager>>,
        codex_oauth_state: Arc<RwLock<CodexOAuthManager>>,
        xai_oauth_state: Arc<RwLock<XaiOAuthManager>>,
        current_provider_id_at_start: String,
        session_id: String,
        session_client_provided: bool,
        streaming_first_byte_timeout: u64,
        _streaming_idle_timeout: u64,
        rectifier_config: RectifierConfig,
        optimizer_config: OptimizerConfig,
    ) -> Self {
        Self {
            stack_request: false,
            method: http::Method::POST,
            failover_chain: false,
            router,
            status,
            current_providers,
            gemini_shadow,
            failover_manager,
            copilot_auth_state,
            codex_oauth_state,
            xai_oauth_state,
            current_provider_id_at_start,
            route_revision: None,
            session_id,
            session_client_provided,
            rectifier_config,
            optimizer_config,
            non_streaming_timeout: std::time::Duration::from_secs(non_streaming_timeout),
            streaming_first_byte_timeout: std::time::Duration::from_secs(
                streaming_first_byte_timeout,
            ),
            last_codex_upstream_format: std::sync::Mutex::new(None),
            last_outbound_model: std::sync::Mutex::new(None),
            privacy_filter: PrivacyFilterConfig::default(),
            copilot_auto_sessions: Arc::new(
                super::copilot_auto_session::AutoSessionManager::default(),
            ),
            #[cfg(test)]
            test_codex_oauth_base_url: None,
        }
    }

    /// Claude / Claude Desktop 转 Responses 时，上游的推理条目藏在 thinking 签名里回放
    /// （#9424），请求体是 Anthropic Messages，整流用 `rectify_claude_responses_replay`。
    /// 这条路径不看上游格式：只有 Responses 上游会签发推理信封，也只有它会用这些措辞拒绝。
    /// `request = None` 做预判；命中后必须带实际正文再次确认。
    fn opaque_state_retry_rejection(
        &self,
        app_type: &AppType,
        provider: &Provider,
        already_retried: bool,
        request: Option<&Value>,
        error: &ProxyError,
    ) -> Option<super::opaque_state_rectifier::OpaqueStateRejection> {
        if already_retried {
            return None;
        }
        if matches!(app_type, AppType::Claude | AppType::ClaudeDesktop) {
            return super::opaque_state_rectifier::detect_opaque_state_rejection(
                error,
                &self.rectifier_config,
                request,
                false,
            );
        }
        if !matches!(app_type, AppType::Codex | AppType::GrokBuild)
            || self.last_codex_upstream_format() != Some(CodexUpstreamFormat::NativeResponses)
        {
            return None;
        }
        let codex_third_party = matches!(app_type, AppType::Codex)
            && !super::providers::is_codex_official_provider(provider);
        super::opaque_state_rectifier::detect_opaque_state_rejection(
            error,
            &self.rectifier_config,
            request,
            codex_third_party,
        )
    }

    /// 压缩回合被原生 Responses 第三方以 400 拒绝时，去掉 `tool_choice` 的重试请求体。
    fn compaction_tool_choice_retry_body(
        &self,
        app_type: &AppType,
        provider: &Provider,
        codex_upstream_format: Option<CodexUpstreamFormat>,
        request: &Value,
        error: &ProxyError,
    ) -> Option<Value> {
        if !Self::compaction_tool_choice_retry_applicable(
            app_type,
            provider,
            codex_upstream_format,
            error,
        ) {
            return None;
        }
        super::providers::codex_compaction::compaction_retry_without_tool_choice(request)
    }

    fn compaction_tool_choice_retry_applicable(
        app_type: &AppType,
        provider: &Provider,
        codex_upstream_format: Option<CodexUpstreamFormat>,
        error: &ProxyError,
    ) -> bool {
        matches!(app_type, AppType::Codex)
            && codex_upstream_format == Some(CodexUpstreamFormat::NativeResponses)
            && !super::providers::is_codex_official_provider(provider)
            && matches!(error, ProxyError::UpstreamError { status: 400, .. })
    }

    /// 每家供应商发出前的正文准备：Bedrock 的 PRE-SEND 优化器（每家独立决定，优化字段不
    /// 漏给别家）与图片预防。首次发送和整流重试（[`RetryBody`]）共用。
    fn prepare_provider_body(&self, body: &mut Value, provider: &Provider) {
        if self.optimizer_config.enabled && is_bedrock_provider(provider) {
            if self.optimizer_config.thinking_optimizer {
                super::thinking_optimizer::optimize(body, &self.optimizer_config);
            }
            if self.optimizer_config.cache_injection {
                super::cache_injector::inject(body, &self.optimizer_config);
            }
        }
        self.apply_media_prevention(body, provider);
    }

    /// 客户端兼容性导致的失败：不计入熔断，这个请求记为失败后直接返回。
    /// 占用的 HalfOpen 名额随这次尝试的 guard 归还。
    async fn finish_neutral_failure(&self, error: ProxyError, provider: &Provider) -> ForwardError {
        self.record_failed_request(error.to_string()).await;
        ForwardError {
            error,
            provider: Some(provider.clone()),
            outbound_model: self.last_outbound_model(),
        }
    }

    /// 这个客户端请求最终失败：失败数加一，记下错误，重算成功率（上游 `c26e6ec3`）。
    /// 换下一家之前的单次尝试失败只更新最近错误，不在这里计数。
    async fn record_failed_request(&self, last_error: String) {
        if !self.routing_state_enabled() {
            return;
        }
        let mut status = self.status.write().await;
        status.failed_requests += 1;
        status.last_error = Some(last_error);
        refresh_success_rate(&mut status);
    }

    /// 转发请求（带故障转移）
    ///
    /// 这是 thin wrapper：在客户端请求维度挂上 [`ActiveConnectionGuard`]，成功时把它交给
    /// 响应（流式响应在 body 读完时才归还），失败时随返回值落地归还。Stack 模型的请求不碰
    /// 代理状态（[`Self::routing_state_enabled`]），也不计活动连接。
    ///
    /// # Arguments
    /// * `app_type` - 应用类型
    /// * `endpoint` - API 端点
    /// * `body` - 请求体
    /// * `headers` - 请求头
    /// * `providers` - 已选择的 Provider 列表（由 RequestContext 提供，避免重复调用 select_providers）
    pub async fn forward_with_retry(
        &self,
        app_type: &AppType,
        endpoint: &str,
        body: ForwardBody,
        headers: axum::http::HeaderMap,
        extensions: Extensions,
        providers: Vec<Provider>,
    ) -> Result<ForwardResult, ForwardError> {
        if !self.routing_state_enabled() {
            return self
                .forward_with_retry_inner(app_type, endpoint, body, headers, extensions, providers)
                .await;
        }
        let guard = ActiveConnectionGuard::acquire(self.status.clone()).await;
        let result = self
            .forward_with_retry_inner(app_type, endpoint, body, headers, extensions, providers)
            .await;
        // 把 guard 注入到 Ok 结果，让它随响应一起流转到 response_processor，
        // 在流式 body 的 future 内才真正 drop。
        // Err 路径：guard 在函数 scope 内随返回值落地时自动 drop。
        result.map(|mut fr| {
            fr.connection_guard = Some(guard);
            fr
        })
    }

    /// 实际转发逻辑（不包含客户端维度的活动连接计数）
    async fn forward_with_retry_inner(
        &self,
        app_type: &AppType,
        endpoint: &str,
        mut body: ForwardBody,
        headers: axum::http::HeaderMap,
        extensions: Extensions,
        providers: Vec<Provider>,
    ) -> Result<ForwardResult, ForwardError> {
        // 连续三轮工具结果都报 auto mode 安全分类器不可用：本地直接 400，不再发往上游，
        // 避免坏掉的分类器映射驱动高额重试循环；用户发新消息即可恢复。
        if matches!(app_type, AppType::Claude | AppType::ClaudeDesktop)
            && super::classifier_guard::classifier_retry_loop(body.initial())
        {
            let error = ProxyError::InvalidRequest(
                super::classifier_guard::CLASSIFIER_LOOP_MESSAGE.to_string(),
            );
            self.record_failed_request(error.to_string()).await;
            return Err(ForwardError {
                error,
                provider: providers.first().cloned(),
                outbound_model: None,
            });
        }
        // 获取适配器
        let adapter = get_adapter(app_type);
        let app_type_str = app_type.as_str();

        if providers.is_empty() {
            return Err(ForwardError {
                error: ProxyError::NoAvailableProvider,
                provider: None,
                outbound_model: self.last_outbound_model(),
            });
        }

        let mut last_error = None;
        let mut last_provider = None;
        let mut attempted_providers = 0usize;

        // 整流器重试标记：确保整流最多触发一次
        let mut rectifier_retried = false;
        let mut budget_rectifier_retried = false;
        let mut media_retried = false;
        let mut opaque_rectifier_retried = false;

        // 单 Provider 场景下跳过熔断器检查（故障转移关闭时）
        let bypass_circuit_breaker = providers.len() == 1 || !self.routing_state_enabled();

        // 依次尝试每个供应商
        for provider in providers.iter() {
            // 发起请求前先获取熔断器放行许可（HalfOpen 会占用探测名额）
            // 单 Provider 场景下跳过此检查，避免熔断器阻塞所有请求
            // 占用了 HalfOpen 名额时，`_half_open_permit` 一直持有到这次尝试结束（continue /
            // return，或客户端断开把整个 future 丢掉），drop 时归还名额。
            let (allowed, _half_open_permit) = if bypass_circuit_breaker {
                (true, None)
            } else {
                let permit = self
                    .router
                    .allow_provider_request(&provider.id, app_type)
                    .await;
                (permit.allowed, Some(permit))
            };

            if !allowed {
                // 熔断器没放行（Open 未到恢复时间，或 HalfOpen 的探测名额被占用）：
                // 这家没有发出请求，留一行日志，和「试了但失败」区分开。
                log::info!(
                    "[{app_type_str}] [{}] Provider {} ({}) 熔断器未放行，跳过",
                    log_fwd::CIRCUIT_SKIPPED,
                    provider.name,
                    provider.id
                );
                continue;
            }

            // PRE-SEND 准备：每个 provider 独立决定是否优化（首家直接用 handler 解析好的正文，
            // 之后各家从客户端原始字节重新解析一份，Bedrock 优化字段不漏给故障转移的下一家），
            // 再做图片预防。
            let mut provider_body = body.next().map_err(|error| ForwardError {
                error,
                provider: Some(provider.clone()),
                outbound_model: None,
            })?;
            self.prepare_provider_body(&mut provider_body, provider);

            attempted_providers += 1;

            // 更新状态中的当前 Provider 信息（只是「正在尝试哪家」的展示字段）。
            // total_requests / last_request_at 已由 `ActiveConnectionGuard::acquire` 按客户端
            // 请求记过一次。
            if self.routing_state_enabled() {
                let mut status = self.status.write().await;
                status.current_provider = Some(provider.name.clone());
                status.current_provider_id = Some(provider.id.clone());
            }

            let attempt = Attempt {
                app_type,
                provider,
                endpoint,
                headers: &headers,
                extensions: &extensions,
                adapter: adapter.as_ref(),
            };

            // 转发请求（每个 Provider 只尝试一次，重试由客户端控制）。首次发送交出准备好的正文；
            // 出错后只在某个整流器按错误预判命中时才重建一份（见 `RetryBody`），普通失败直接
            // 换下一家。
            let mut forwarded = self
                .forward_with_original(&attempt, provider_body, Some(&body))
                .await;
            let mut provider_body = RetryBody::new(self, &body, provider);
            let replay_error = |error| ForwardError {
                error,
                provider: Some(provider.clone()),
                outbound_model: None,
            };
            // 压缩回合被原生 Responses 第三方拒绝：有的上游不收 `tool_choice: "none"`
            // （见 `compaction_retry_without_tool_choice`），去掉它对同一家重试一次。
            if let Err(error) = &forwarded {
                let compaction_body = if Self::compaction_tool_choice_retry_applicable(
                    app_type,
                    provider,
                    self.last_codex_upstream_format(),
                    error,
                ) {
                    self.compaction_tool_choice_retry_body(
                        app_type,
                        provider,
                        self.last_codex_upstream_format(),
                        provider_body.get().map_err(replay_error)?,
                        error,
                    )
                } else {
                    None
                };
                if let Some(retry_body) = compaction_body {
                    log::info!(
                        "[{app_type_str}] [RECT-030] provider={} 拒绝了压缩请求，去掉 tool_choice 后重试一次",
                        provider.id
                    );
                    // 后续重试沿用已去掉 tool_choice 的请求。
                    let replay = provider_body.get().map_err(replay_error)?;
                    *replay = retry_body;
                    forwarded = self.forward(&attempt, replay.clone()).await;
                    match &forwarded {
                        Ok(_) => log::info!("[{app_type_str}] [RECT-031] 压缩重试成功"),
                        // 重试仍失败：按这次的错误走常规分类。
                        Err(retry_err) => {
                            log::warn!("[{app_type_str}] [RECT-032] 压缩重试仍失败: {retry_err}")
                        }
                    }
                }
            }
            // 同一家原生 Responses 上游明确拒绝历史状态时，最多清理后重试一次。
            // 在统一结果处理前重试，成功/失败仍沿用既有统计与故障转移语义。
            if let Err(error) = &forwarded {
                let opaque_rejection = if self
                    .opaque_state_retry_rejection(
                        app_type,
                        provider,
                        opaque_rectifier_retried,
                        None,
                        error,
                    )
                    .is_some()
                {
                    self.opaque_state_retry_rejection(
                        app_type,
                        provider,
                        opaque_rectifier_retried,
                        Some(provider_body.get().map_err(replay_error)?),
                        error,
                    )
                } else {
                    None
                };
                if let Some(rejection) = opaque_rejection {
                    // 这一轮是派给子 agent 的加密任务：整流不动它（见
                    // `opaque_state_rectifier`），去掉别家的状态后仍被拒，就是任务本身解不开。
                    let agent_task = super::opaque_state_rectifier::carries_encrypted_agent_task(
                        provider_body.get().map_err(replay_error)?,
                    );
                    let mut retry_body = provider_body.get().map_err(replay_error)?.clone();
                    let rectified = if matches!(app_type, AppType::Claude | AppType::ClaudeDesktop)
                    {
                        super::opaque_state_rectifier::rectify_claude_responses_replay(
                            &mut retry_body,
                            rejection,
                        )
                    } else {
                        super::opaque_state_rectifier::rectify_opaque_state(
                            &mut retry_body,
                            rejection,
                        )
                    };
                    if !rectified.applied && agent_task {
                        log::warn!(
                            "[{app_type_str}] [RECT-023] provider={} 解不开子 agent 任务的密文（主、子 agent 不在同一家），不重试",
                            provider.id
                        );
                        return Err(self
                            .finish_neutral_failure(
                                super::opaque_state_rectifier::unreadable_agent_task_error(),
                                provider,
                            )
                            .await);
                    }
                    if rectified.applied {
                        opaque_rectifier_retried = true;
                        log::info!(
                            "[{app_type_str}] [RECT-020] 历史状态整流后对同一供应商重试一次"
                        );
                        // 留着这份少见的重试正文，给下面的拒绝分类用。
                        forwarded = self.forward(&attempt, retry_body.clone()).await;
                        if let Err(retry_err) = &forwarded {
                            if agent_task
                                && self
                                    .opaque_state_retry_rejection(
                                        app_type,
                                        provider,
                                        false,
                                        Some(&retry_body),
                                        retry_err,
                                    )
                                    .is_some()
                            {
                                log::warn!(
                                    "[{app_type_str}] [RECT-023] provider={} 解不开子 agent 任务的密文（主、子 agent 不在同一家），不再重试",
                                    provider.id
                                );
                                return Err(self
                                    .finish_neutral_failure(
                                        super::opaque_state_rectifier::unreadable_agent_task_error(
                                        ),
                                        provider,
                                    )
                                    .await);
                            }
                        }
                    }
                }
            }
            match forwarded {
                Ok((response, claude_api_format)) => {
                    // 成功：记录成功并更新熔断器
                    if self.routing_state_enabled() {
                        let _ = self
                            .router
                            .record_result(
                                &provider.id,
                                app_type,
                                false, // 名额由这次尝试的 HalfOpenPermitGuard 归还，这里只记结果
                                true,
                                None,
                            )
                            .await;
                    }

                    // 更新当前应用类型使用的 provider
                    self.note_active_provider(app_type, app_type_str, provider)
                        .await;

                    // 更新成功统计
                    if self.routing_state_enabled() {
                        let mut status = self.status.write().await;
                        status.success_requests += 1;
                        status.last_error = None;
                        let should_switch =
                            self.current_provider_id_at_start.as_str() != provider.id.as_str();
                        if should_switch {
                            status.failover_count += 1;

                            // 异步触发供应商切换，并把“当前供应商”同步为实际使用的 provider
                            self.spawn_failover_writeback(app_type_str, provider);
                        }
                        // 重新计算成功率
                        refresh_success_rate(&mut status);
                    }

                    return Ok(ForwardResult {
                        response,
                        provider: provider.clone(),
                        claude_api_format,
                        codex_upstream_format: self.last_codex_upstream_format(),
                        outbound_model: self.last_outbound_model(),
                        connection_guard: None,
                    });
                }
                Err(mut e) => {
                    if self.media_retry_should_trigger(adapter.name(), media_retried, None, &e)
                        && super::media_sanitizer::contains_image_blocks(
                            provider_body.get().map_err(replay_error)?,
                        )
                    {
                        media_retried = true;
                        let replaced = super::media_sanitizer::replace_image_blocks_with_marker(
                            provider_body.get().map_err(replay_error)?,
                        );
                        log::info!(
                            "[{app_type_str}] 图片输入被上游拒绝，替换 {replaced} 个图片块后重试"
                        );
                        match self
                            .forward(&attempt, provider_body.get().map_err(replay_error)?.clone())
                            .await
                        {
                            Ok((response, claude_api_format)) => {
                                if self.routing_state_enabled() {
                                    let _ = self
                                        .router
                                        .record_result(
                                            &provider.id,
                                            app_type,
                                            false, // 名额由这次尝试的 HalfOpenPermitGuard 归还，这里只记结果
                                            true,
                                            None,
                                        )
                                        .await;
                                }
                                if self.routing_state_enabled() {
                                    self.current_providers.write().await.insert(
                                        app_type_str.to_string(),
                                        (provider.id.clone(), provider.name.clone()),
                                    );
                                }
                                if self.routing_state_enabled() {
                                    let mut status = self.status.write().await;
                                    status.success_requests += 1;
                                    status.last_error = None;
                                    refresh_success_rate(&mut status);
                                }
                                return Ok(ForwardResult {
                                    response,
                                    provider: provider.clone(),
                                    claude_api_format,
                                    codex_upstream_format: self.last_codex_upstream_format(),
                                    outbound_model: self.last_outbound_model(),
                                    connection_guard: None,
                                });
                            }
                            Err(retry_error) => e = retry_error,
                        }
                    }

                    // 检测是否需要触发整流器（上游为 Anthropic Messages 的供应商）
                    let provider_type =
                        matches!(app_type, AppType::Claude | AppType::ClaudeDesktop)
                            .then(|| ClaudeAdapter::new().provider_type(provider));
                    let is_anthropic_provider = uses_anthropic_rectifiers(provider_type);
                    // OpenRouter 的 /v1/messages 同样是 Anthropic Messages 透传：budget / 关思考
                    // 整流一并放行，签名整流仍只走 uses_anthropic_rectifiers 的原门控。
                    let thinking_rectifier_provider = thinking_rectifiers_allowed(provider_type);
                    let mut signature_rectifier_non_retryable_client_error = false;

                    // 密文整流已经去掉推理块重试过一次：签名整流的「invalid request」兜底
                    // 拿的还是没整流的请求体，再命中就会发第三次（#9424），这里不再叠加。
                    if is_anthropic_provider && !opaque_rectifier_retried {
                        let error_message = extract_error_message(&e);
                        if should_rectify_thinking_signature(
                            error_message.as_deref(),
                            &self.rectifier_config,
                        ) {
                            // 已经重试过：直接返回错误（不可重试客户端错误）
                            if rectifier_retried {
                                log::warn!("[{app_type_str}] [RECT-005] 整流器已触发过，不再重试");
                                // 不记录熔断器，这是客户端兼容性问题（HalfOpen 名额随 guard 归还）
                                self.record_failed_request(e.to_string()).await;
                                return Err(ForwardError {
                                    error: e,
                                    provider: Some(provider.clone()),
                                    outbound_model: self.last_outbound_model(),
                                });
                            }

                            // 首次触发：整流请求体
                            let rectified = rectify_anthropic_request(
                                provider_body.get().map_err(replay_error)?,
                            );

                            // 整流未生效：继续尝试 budget 整流路径，避免误判后短路
                            if !rectified.applied {
                                log::warn!(
                                    "[{app_type_str}] [RECT-006] thinking 签名整流器触发但无可整流内容，继续检查 budget；若 budget 也未命中则按客户端错误返回"
                                );
                                signature_rectifier_non_retryable_client_error = true;
                            } else {
                                log::info!(
                                    "[{}] [RECT-001] thinking 签名整流器触发, 移除 {} thinking blocks, {} redacted_thinking blocks, {} signature fields",
                                    app_type_str,
                                    rectified.removed_thinking_blocks,
                                    rectified.removed_redacted_thinking_blocks,
                                    rectified.removed_signature_fields
                                );

                                // 标记已重试（当前逻辑下重试后必定 return，保留标记以备将来扩展）
                                let _ = std::mem::replace(&mut rectifier_retried, true);

                                // 使用同一供应商重试（不计入熔断器）
                                match self
                                    .forward(
                                        &attempt,
                                        provider_body.get().map_err(replay_error)?.clone(),
                                    )
                                    .await
                                {
                                    Ok((response, claude_api_format)) => {
                                        log::info!("[{app_type_str}] [RECT-002] 整流重试成功");
                                        // 记录成功
                                        if self.routing_state_enabled() {
                                            let _ = self
                                                .router
                                                .record_result(
                                                    &provider.id,
                                                    app_type,
                                                    false, // 名额由这次尝试的 HalfOpenPermitGuard 归还，这里只记结果
                                                    true,
                                                    None,
                                                )
                                                .await;
                                        }

                                        // 更新当前应用类型使用的 provider
                                        self.note_active_provider(app_type, app_type_str, provider)
                                            .await;

                                        // 更新成功统计
                                        if self.routing_state_enabled() {
                                            let mut status = self.status.write().await;
                                            status.success_requests += 1;
                                            status.last_error = None;
                                            let should_switch =
                                                self.current_provider_id_at_start.as_str()
                                                    != provider.id.as_str();
                                            if should_switch {
                                                status.failover_count += 1;

                                                // 异步触发供应商切换，更新当前供应商状态
                                                self.spawn_failover_writeback(
                                                    app_type_str,
                                                    provider,
                                                );
                                            }
                                            refresh_success_rate(&mut status);
                                        }

                                        return Ok(ForwardResult {
                                            response,
                                            provider: provider.clone(),
                                            claude_api_format,
                                            codex_upstream_format: self
                                                .last_codex_upstream_format(),
                                            outbound_model: self.last_outbound_model(),
                                            connection_guard: None,
                                        });
                                    }
                                    Err(retry_err) => {
                                        // 整流重试仍失败：区分错误类型决定是否记录熔断器
                                        log::warn!(
                                            "[{app_type_str}] [RECT-003] 整流重试仍失败: {retry_err}"
                                        );

                                        // 区分错误类型：Provider 问题记录失败，客户端问题仅释放 permit
                                        let is_provider_error = match &retry_err {
                                            ProxyError::Timeout(_)
                                            | ProxyError::ForwardFailed(_) => true,
                                            ProxyError::UpstreamError { status, .. } => {
                                                *status >= 500
                                            }
                                            _ => false,
                                        };

                                        if is_provider_error {
                                            // Provider 问题：记录失败到熔断器
                                            if self.routing_state_enabled() {
                                                let _ = self
                                                    .router
                                                    .record_result(
                                                        &provider.id,
                                                        app_type,
                                                        false, // 名额由这次尝试的 HalfOpenPermitGuard 归还，这里只记结果
                                                        false,
                                                        Some(retry_err.to_string()),
                                                    )
                                                    .await;
                                            }
                                        } else {
                                            // 客户端问题：不记录熔断器（HalfOpen 名额随 guard 归还）
                                            if self.routing_state_enabled() {}
                                        }

                                        self.record_failed_request(retry_err.to_string()).await;
                                        return Err(ForwardError {
                                            error: retry_err,
                                            provider: Some(provider.clone()),
                                            outbound_model: self.last_outbound_model(),
                                        });
                                    }
                                }
                            }
                        }
                    }

                    // 检测是否需要触发 budget 整流器（上游为 Anthropic Messages 的供应商，
                    // 以及透传该协议的 OpenRouter）；
                    // 上游拒绝关思考（#8887、#9671）也走这条重试路径
                    if thinking_rectifier_provider {
                        let error_message = extract_error_message(&e);
                        let budget_hit = should_rectify_thinking_budget(
                            error_message.as_deref(),
                            &self.rectifier_config,
                        );
                        let disabled_hit = !budget_hit
                            && should_rectify_thinking_disabled(
                                error_message.as_deref(),
                                &self.rectifier_config,
                            );
                        if budget_hit || disabled_hit {
                            // 已经重试过：直接返回错误（不可重试客户端错误）
                            if budget_rectifier_retried {
                                log::warn!(
                                    "[{app_type_str}] [RECT-013] budget 整流器已触发过，不再重试"
                                );
                                self.record_failed_request(e.to_string()).await;
                                return Err(ForwardError {
                                    error: e,
                                    provider: Some(provider.clone()),
                                    outbound_model: self.last_outbound_model(),
                                });
                            }

                            let budget_rectified = if budget_hit {
                                rectify_thinking_budget(provider_body.get().map_err(replay_error)?)
                            } else {
                                rectify_thinking_disabled(
                                    provider_body.get().map_err(replay_error)?,
                                )
                            };
                            if !budget_rectified.applied {
                                log::warn!(
                                    "[{app_type_str}] [RECT-014] budget 整流器触发但无可整流内容，不做无意义重试"
                                );
                                self.record_failed_request(e.to_string()).await;
                                return Err(ForwardError {
                                    error: e,
                                    provider: Some(provider.clone()),
                                    outbound_model: self.last_outbound_model(),
                                });
                            }

                            log::info!(
                                "[{}] [RECT-010] thinking {} 整流器触发, before={:?}, after={:?}",
                                app_type_str,
                                if budget_hit { "budget" } else { "disabled" },
                                budget_rectified.before,
                                budget_rectified.after
                            );

                            let _ = std::mem::replace(&mut budget_rectifier_retried, true);

                            // 使用同一供应商重试（不计入熔断器）
                            match self
                                .forward(
                                    &attempt,
                                    provider_body.get().map_err(replay_error)?.clone(),
                                )
                                .await
                            {
                                Ok((response, claude_api_format)) => {
                                    log::info!("[{app_type_str}] [RECT-011] budget 整流重试成功");
                                    if self.routing_state_enabled() {
                                        let _ = self
                                            .router
                                            .record_result(
                                                &provider.id,
                                                app_type,
                                                false, // 名额由这次尝试的 HalfOpenPermitGuard 归还，这里只记结果
                                                true,
                                                None,
                                            )
                                            .await;
                                    }

                                    self.note_active_provider(app_type, app_type_str, provider)
                                        .await;

                                    if self.routing_state_enabled() {
                                        let mut status = self.status.write().await;
                                        status.success_requests += 1;
                                        status.last_error = None;
                                        let should_switch =
                                            self.current_provider_id_at_start.as_str()
                                                != provider.id.as_str();
                                        if should_switch {
                                            status.failover_count += 1;
                                            self.spawn_failover_writeback(app_type_str, provider);
                                        }
                                        refresh_success_rate(&mut status);
                                    }

                                    return Ok(ForwardResult {
                                        response,
                                        provider: provider.clone(),
                                        claude_api_format,
                                        codex_upstream_format: self.last_codex_upstream_format(),
                                        outbound_model: self.last_outbound_model(),
                                        connection_guard: None,
                                    });
                                }
                                Err(retry_err) => {
                                    log::warn!(
                                        "[{app_type_str}] [RECT-012] budget 整流重试仍失败: {retry_err}"
                                    );

                                    let is_provider_error = match &retry_err {
                                        ProxyError::Timeout(_) | ProxyError::ForwardFailed(_) => {
                                            true
                                        }
                                        ProxyError::UpstreamError { status, .. } => *status >= 500,
                                        _ => false,
                                    };

                                    if is_provider_error {
                                        if self.routing_state_enabled() {
                                            let _ = self
                                                .router
                                                .record_result(
                                                    &provider.id,
                                                    app_type,
                                                    false, // 名额由这次尝试的 HalfOpenPermitGuard 归还，这里只记结果
                                                    false,
                                                    Some(retry_err.to_string()),
                                                )
                                                .await;
                                        }
                                    } else {
                                        if self.routing_state_enabled() {}
                                    }

                                    self.record_failed_request(retry_err.to_string()).await;
                                    return Err(ForwardError {
                                        error: retry_err,
                                        provider: Some(provider.clone()),
                                        outbound_model: self.last_outbound_model(),
                                    });
                                }
                            }
                        }
                    }

                    if signature_rectifier_non_retryable_client_error {
                        self.record_failed_request(e.to_string()).await;
                        return Err(ForwardError {
                            error: e,
                            provider: Some(provider.clone()),
                            outbound_model: self.last_outbound_model(),
                        });
                    }

                    // 失败：记录失败并更新熔断器
                    if self.routing_state_enabled() {
                        let _ = self
                            .router
                            .record_result(
                                &provider.id,
                                app_type,
                                false, // 名额由这次尝试的 HalfOpenPermitGuard 归还，这里只记结果
                                false,
                                Some(e.to_string()),
                            )
                            .await;
                    }

                    // 分类错误
                    let category = Self::categorize_proxy_error(&e, provider);

                    match category {
                        ErrorCategory::Retryable => {
                            // 可重试：更新错误信息，继续尝试下一个供应商
                            if self.routing_state_enabled() {
                                let mut status = self.status.write().await;
                                status.last_error =
                                    Some(format!("Provider {} 失败: {}", provider.name, e));
                            }

                            let (log_code, log_message) = build_retryable_failure_log(
                                &provider.name,
                                attempted_providers,
                                providers.len(),
                                &e,
                            );
                            log::warn!("[{app_type_str}] [{log_code}] {log_message}");

                            last_error = Some(e);
                            last_provider = Some(provider.clone());
                            // 继续尝试下一个供应商
                            continue;
                        }
                        ErrorCategory::NonRetryable => {
                            // 不可重试：直接返回错误
                            self.record_failed_request(e.to_string()).await;
                            return Err(ForwardError {
                                error: e,
                                provider: Some(provider.clone()),
                                outbound_model: self.last_outbound_model(),
                            });
                        }
                    }
                }
            }
        }

        if attempted_providers == 0 {
            // providers 列表非空，但全部被熔断器拒绝（典型：HalfOpen 探测名额被占用）
            self.record_failed_request("所有供应商暂时不可用（熔断器限制）".to_string())
                .await;
            return Err(ForwardError {
                error: ProxyError::NoAvailableProvider,
                provider: None,
                outbound_model: self.last_outbound_model(),
            });
        }

        // 所有供应商都失败了
        self.record_failed_request("所有供应商都失败".to_string())
            .await;

        if let Some((log_code, log_message)) =
            build_terminal_failure_log(attempted_providers, providers.len(), last_error.as_ref())
        {
            log::warn!("[{app_type_str}] [{log_code}] {log_message}");
        }

        Err(ForwardError {
            error: last_error.unwrap_or(ProxyError::MaxRetriesExceeded),
            provider: last_provider,
            outbound_model: self.last_outbound_model(),
        })
    }

    /// 整流后的重试正文走这里（没有可从原始字节重建的正文）。
    async fn forward(
        &self,
        attempt: &Attempt<'_>,
        body: Value,
    ) -> Result<(ProxyResponse, Option<String>), ProxyError> {
        self.forward_with_original(attempt, body, None).await
    }

    /// 发一次请求。Copilot Auto 的选模或上游报 401 时，换一份新的路由（重新取令牌、重新
    /// 选模）再发一次；重发的正文从 `original_body` 的原始字节重建，没有时（整流后的正文）
    /// 只在 Copilot 路径上留一份副本。
    async fn forward_with_original(
        &self,
        attempt: &Attempt<'_>,
        body: Value,
        original_body: Option<&ForwardBody>,
    ) -> Result<(ProxyResponse, Option<String>), ProxyError> {
        let started = tokio::time::Instant::now();
        // A rectified body cannot be recovered from the original wire bytes.
        // Keep it only on Copilot paths, which can retry after a 401.
        let rectified_replay = (original_body.is_none()
            && attempt
                .adapter
                .extract_base_url(attempt.provider)
                .is_ok_and(|url| {
                    is_managed_copilot_request(attempt.app_type, attempt.provider, &url)
                }))
        .then(|| body.clone());
        let mut retry_auto = false;
        let result = self
            .forward_once(attempt, body, started, &mut retry_auto)
            .await;
        if retry_auto {
            let body = if let Some(original) = original_body {
                let mut replay = original.replay()?;
                self.prepare_provider_body(&mut replay, attempt.provider);
                replay
            } else {
                rectified_replay.ok_or_else(|| {
                    ProxyError::Internal("Missing rectified Copilot retry body".into())
                })?
            };
            log::info!("[Copilot/Auto] Upstream returned 401, retrying with a fresh route");
            self.forward_once(attempt, body, started, &mut false).await
        } else {
            result
        }
    }

    async fn forward_once(
        &self,
        attempt: &Attempt<'_>,
        body: Value,
        attempt_started: tokio::time::Instant,
        retry_auto: &mut bool,
    ) -> Result<(ProxyResponse, Option<String>), ProxyError> {
        let Attempt {
            app_type,
            provider,
            endpoint,
            headers,
            extensions,
            adapter,
        } = *attempt;
        self.record_codex_upstream_format(None);
        self.record_outbound_model(None);

        // 卡片选了上游流式模式（#10139、#8884）：在任何协议转换之前改 `stream`
        // （Gemini 原生改端点），成功响应在下方还原成客户端要的形态。
        let stream_mode = UpstreamStreamMode::for_provider(provider)
            .filter(|_| upstream_stream_mode::is_conversation_endpoint(app_type, endpoint));
        let client_streaming = upstream_stream_mode::client_wants_streaming(endpoint, &body);
        let mut body = body;
        let stream_mode_endpoint;
        let endpoint: &str = match stream_mode {
            Some(mode) => {
                stream_mode_endpoint =
                    upstream_stream_mode::rewrite_request(mode, endpoint, &mut body);
                &stream_mode_endpoint
            }
            None => endpoint,
        };

        // 使用适配器提取 base_url
        let mut base_url = adapter.extract_base_url(provider)?;
        #[cfg(test)]
        if provider.is_codex_oauth() {
            if let Some(test_base_url) = &self.test_codex_oauth_base_url {
                base_url.clone_from(test_base_url);
            }
        }
        // GitHub Copilot API 使用 /chat/completions（无 /v1 前缀）。Codex 只按供应商类型认
        // 托管 Copilot，自建中转（地址里带 githubcopilot.com）保留自己的 Key 和地址。
        let is_copilot = is_managed_copilot_request(app_type, provider, &base_url);
        let copilot_request_is_streaming =
            is_copilot && should_force_identity_encoding(endpoint, &body, headers);
        // Codex 上游转换方式：托管 Copilot 下面按模型改写
        let mut codex_responses_to_anthropic =
            matches!(app_type, AppType::Codex | AppType::GrokBuild)
                && super::providers::should_convert_codex_responses_to_anthropic(
                    provider, endpoint,
                );
        let mut codex_responses_to_gemini_native =
            matches!(app_type, AppType::Codex | AppType::GrokBuild)
                && super::providers::should_convert_codex_responses_to_gemini_native(
                    provider, endpoint,
                );
        // 跟随上游 cc-switch 1c82b8a3：Codex provider 通过 wire_api=chat /
        // apiFormat=openai_chat / base_url 直指 /chat/completions 等信号决定
        // 是否需要把 Responses 请求改写成 Chat Completions 发到上游。
        let mut codex_responses_to_chat = matches!(app_type, AppType::Codex | AppType::GrokBuild)
            && super::providers::should_convert_codex_responses_to_chat(provider, endpoint);
        let mut copilot_endpoint_override: Option<String> = None;

        let is_full_url = provider
            .meta
            .as_ref()
            .and_then(|meta| meta.is_full_url)
            .unwrap_or(false)
            && !provider.is_xai_oauth()
            && !provider.is_github_copilot();

        // 正文在下面的模型映射里交出所有权（不再整段复制）；之后还要用客户端原模型名的地方
        // （官方额度保护、默认 adaptive thinking 补全）先记下来。
        let original_model = body.get("model").cloned();

        // 应用模型映射（独立于格式转换）
        // Claude Desktop proxy 模式必须先把 Desktop 可见的 claude-* route
        // 映射成真实上游模型名，未知 route 直接报错，不走默认模型兜底。
        // 聚合模型的请求已经解出了上游名，不再查映射表（查不到会报错，按档位回落会发错模型），
        // Desktop 只做和上游有关的整形（MiMo 的 thinking 历史）。
        let mapped_body = if self.stack_request && matches!(app_type, AppType::ClaudeDesktop) {
            crate::claude_desktop_config::normalize_upstream_request(body, provider)
        } else if self.stack_request {
            body
        } else if matches!(app_type, AppType::ClaudeDesktop) {
            crate::claude_desktop_config::map_proxy_request_model(body, provider)
                .map_err(|e| ProxyError::ConfigError(e.to_string()))?
        } else {
            let (mapped_body, _original_model, _mapped_model) =
                super::model_mapper::apply_model_mapping(body, provider);
            // Codex 行没有档位映射，客户端发的是路由那家的模型名：故障转移换到不认这个名字的
            // 那家时，换成它自己的模型。
            if maps_codex_failover_model(self.failover_chain, app_type, endpoint) {
                super::model_mapper::map_codex_failover_model(mapped_body, provider)
            } else {
                mapped_body
            }
        };

        // 与 CCH 对齐：请求前不做 thinking 主动改写（仅保留兼容入口）
        let mut mapped_body = normalize_thinking_type(mapped_body);
        // 隐私过滤第一遍：必须在协议转换和内容派生的会话指纹之前
        self.apply_privacy_filter(app_type, &mut mapped_body, "client");
        // 这一遍之后正文又被改写（格式转换、历史回填、本地 body 覆写等）才需要 `upstream`
        // 那一遍；只改模型名、删字段、重排条目不会带进新内容，不再重复过滤。
        let mut privacy_dirty = false;
        let is_copilot_codex_responses = matches!(app_type, AppType::Codex)
            && is_copilot
            && super::providers::is_codex_responses_endpoint(endpoint);
        let is_copilot_claude_body = is_copilot && !matches!(app_type, AppType::Codex);

        // The OpenCode gateway wants a stable per-conversation session id (see the
        // injection site below). It has to be derived here: `mapped_body` is moved
        // by the format conversion further down.
        //
        // Only OpenCode and Command Code consume it, and only when the client neither sent
        // `x-opencode-session` nor supplied a session id, so guard the work: the
        // digest serialises the system prompt plus the first user message, which
        // routinely carry files and images and can reach megabytes. The host check
        // uses `base_url` - none of the URL-construction branches below rewrites the
        // authority (the only one that replaces the host wholesale is Copilot's
        // dynamic endpoint, which points at GitHub, never at either gateway).
        let base_url_host = base_url
            .parse::<http::Uri>()
            .ok()
            .and_then(|u| u.authority().map(|a| a.to_string()));
        let gateway_conversation_fingerprint = if !self.session_client_provided
            && !headers.contains_key("x-opencode-session")
            && native_session_header(headers).is_none()
            && (is_opencode_upstream(base_url_host.as_deref())
                || is_command_code_upstream(base_url_host.as_deref()))
        {
            conversation_fingerprint(&mapped_body)
        } else {
            None
        };

        // Copilot 账号级 Auto：模型名是虚拟的 `copilot-fusion-auto` 时，先经 `/auto` 选出
        // 真实模型与 session token（会话粘连、过期与被拒恢复见 `copilot_auto_session`）。
        // Web 的 Claude 侧转发器没有接 Copilot 优化器，没有 warmup 降级这一层（上游 warmup
        // 请求不走 Auto）。
        let auto_requested = is_copilot
            && mapped_body
                .get("model")
                .and_then(Value::as_str)
                .map(super::model_mapper::strip_one_m_suffix_for_upstream)
                == Some(super::providers::copilot_auto::COPILOT_AUTO_VIRTUAL_MODEL_ID);
        let auto_deadline = (auto_requested
            && (is_copilot_codex_responses
                || is_copilot_auto_messages_endpoint(endpoint)
                || is_copilot_auto_chat_endpoint(endpoint)))
        .then(|| attempt_started + self.copilot_auto_timeout_budget(copilot_request_is_streaming));
        let auto_route = if let Some(deadline) = auto_deadline {
            let route = self
                .resolve_copilot_auto_route(attempt, &mapped_body, deadline, retry_auto)
                .await?;
            base_url.clone_from(&route.key.api_base);
            mapped_body["model"] = Value::String(route.model_id.clone());
            Some(route)
        } else {
            None
        };

        // Copilot 在格式转换前先做 model ID 归一化与 live /models 解析。
        // 客户端发的 dash 形式（claude-sonnet-4-6）与 [1m] 后缀必须改写成 dot 形式
        // 才能被 Copilot upstream 接受，否则直接 400 model_not_supported。
        // Codex → Copilot 另按账号的 /models 能力解析（见下）。
        // Auto 选出的模型原样保留到协议选择（不再归一化 / 解析）。
        if auto_route.is_none() {
            if is_copilot_claude_body {
                mapped_body =
                    super::providers::copilot_model_map::apply_copilot_model_normalization(
                        mapped_body,
                    );
                self.apply_copilot_live_model_resolution(provider, &mut mapped_body)
                    .await;
            }
            // Strip the [1M] context marker after Copilot normalization/resolve.
            // A user's mapped value (e.g. "gpt-5.6-sol[1M]") carries [1M] as a
            // Claude Code context-capability declaration that upstream APIs reject
            // as part of the model name. The preceding normalization step already
            // rewrites claude-xxx[1M] into the "-1m" dash form Copilot accepts, and
            // the strip helper only touches the "[1m]" bracket form, so "-1m"
            // variants pass through unchanged.
            // Skip on the Codex→Anthropic path: stripping [1m] here would break both the
            // model-catalog match (apply_codex_upstream_model) and the transform's own
            // strip+`context-1m` beta detection. The marker is stripped later, on the
            // final anthropic_body. Codex → Copilot keeps it until the transport resolves.
            if is_copilot_claude_body
                || (!is_copilot_codex_responses && !codex_responses_to_anthropic)
            {
                mapped_body =
                    super::model_mapper::strip_one_m_suffix_for_upstream_from_body(mapped_body);
            }
        }

        let copilot_request_context =
            self.codex_copilot_request_context(is_copilot_codex_responses, &mapped_body);

        // Codex always speaks Responses to the local proxy. Resolve the final
        // Copilot model after every model rewrite, then select only a protocol
        // that the model advertises. Messages is intentionally not supported
        // on the Codex bridge. Only auto mode may fall back from Responses to Chat.
        if is_copilot_codex_responses {
            let api_format = CodexCopilotApiFormat::from_meta(provider.meta.as_ref());
            let transport = if let Some(route) = &auto_route {
                route.transport.clone()
            } else {
                let resolved = self
                    .resolve_codex_copilot_model(provider, &mapped_body, api_format)
                    .await?;
                apply_codex_copilot_model(&mut mapped_body, resolved, api_format)?
            };
            copilot_endpoint_override = Some(transport.endpoint);
            codex_responses_to_chat = matches!(transport.protocol, CopilotProtocol::Chat);
            codex_responses_to_anthropic = false;
            codex_responses_to_gemini_native = false;
        }

        let codex_upstream_format = if matches!(app_type, AppType::Codex | AppType::GrokBuild)
            && super::providers::is_codex_responses_endpoint(endpoint)
        {
            Some(if codex_responses_to_gemini_native {
                CodexUpstreamFormat::GeminiNative
            } else if codex_responses_to_anthropic {
                CodexUpstreamFormat::Anthropic
            } else if codex_responses_to_chat {
                CodexUpstreamFormat::ChatCompletions
            } else {
                CodexUpstreamFormat::NativeResponses
            })
        } else {
            None
        };
        self.record_codex_upstream_format(codex_upstream_format);

        let resolved_claude_api_format = if adapter.name() != "Claude" {
            None
        } else if let Some(route) = &auto_route {
            Some(
                match route.transport.protocol {
                    CopilotProtocol::Messages => "anthropic",
                    CopilotProtocol::Responses => "openai_responses",
                    CopilotProtocol::Chat => "openai_chat",
                }
                .to_string(),
            )
        } else {
            Some(
                self.resolve_claude_api_format(provider, &mapped_body, is_copilot)
                    .await,
            )
        };
        let needs_transform = match resolved_claude_api_format.as_deref() {
            Some(api_format) => super::providers::claude_api_format_needs_transform(api_format),
            None => adapter.needs_transform(provider),
        };
        let codex_official_auth_passthrough = matches!(app_type, AppType::Codex)
            && super::providers::is_codex_official_provider(provider);
        // 官方请求的账号令牌和模型：额度保护按它们放行，并从响应头记下这个账号的用量。
        let mut quota_request = None;
        if codex_official_auth_passthrough {
            // 暂停使用官方登录时 Codex 带的是占位 Key，没有官方凭据可透传：本地拒绝并说明
            // 怎么恢复，不发往上游。
            if crate::settings::codex_proxy_without_official_login() {
                return Err(ProxyError::CodexOfficialLoginPaused);
            }
            // 共享 workspace 下本地账号 ID 与 ChatGPT workspace ID 分离：请求头比对
            // workspace，bearer 必须与该账号记录的 live 会话一致（上游 c2ec78dd）。
            let (expected_chatgpt_account_id, managed_session_matches) = match provider
                .meta
                .as_ref()
                .and_then(|meta| meta.managed_account_id_for("codex_oauth"))
            {
                Some(local_account_id) => {
                    let chatgpt_account_id = self
                        .codex_oauth_state
                        .read()
                        .await
                        .chatgpt_account_id_for_account(&local_account_id)
                        .await
                        .map_err(|error| {
                            ProxyError::AuthError(format!("Codex OAuth 账号解析失败: {error}"))
                        })?;
                    let session_matches = match codex_bearer_access_token(headers) {
                        Some(access_token) => {
                            crate::codex_config::codex_live_auth_matches_managed_request(
                                &local_account_id,
                                access_token,
                            )
                            .map_err(|error| {
                                ProxyError::AuthError(format!("Codex OAuth 会话校验失败: {error}"))
                            })?
                        }
                        None => false,
                    };
                    (Some(chatgpt_account_id), Some(session_matches))
                }
                None => (None, None),
            };
            validate_codex_official_authorization(
                headers,
                provider,
                expected_chatgpt_account_id.as_deref(),
                managed_session_matches,
            )?;
            // forward 只发 POST：每个官方请求都过一遍额度保护（关着或用量未知时直接放行）。
            let token = codex_bearer_access_token(headers).ok_or_else(|| {
                ProxyError::AuthError("Codex official route requires a bearer token".to_string())
            })?;
            let request_model = original_model.as_ref().and_then(|value| value.as_str());
            super::codex_quota_protection::admit(token, headers, request_model).await?;
            quota_request = Some((token, request_model.map(str::to_owned)));
        }
        let codex_impersonate_claude_code = codex_responses_to_anthropic
            && provider
                .meta
                .as_ref()
                .and_then(|meta| meta.impersonate_claude_code)
                == Some(true);
        // Gemini Native 的模型名在请求地址里，所以要在算出 `effective_endpoint` 和 `url` 之前
        // 先换成这家的上游模型。
        if codex_responses_to_gemini_native {
            // 聚合模型的请求已经是上游名，不再换成行里配置的模型。
            if !self.stack_request {
                super::providers::apply_codex_upstream_model(provider, &mut mapped_body);
            }
            if split_endpoint_and_query(endpoint).0.ends_with("/compact") {
                super::providers::transform_codex_gemini::prepare_standalone_compaction(
                    &mut mapped_body,
                )?;
            }
        }

        let (effective_endpoint, passthrough_query) =
            if let Some(copilot_endpoint) = copilot_endpoint_override.as_deref() {
                rewrite_codex_endpoint_for_copilot(endpoint, copilot_endpoint)
            } else if codex_responses_to_chat {
                rewrite_codex_responses_endpoint_to_chat(endpoint)
            } else if codex_responses_to_anthropic {
                rewrite_codex_responses_endpoint_to_anthropic(endpoint)
            } else if codex_responses_to_gemini_native {
                rewrite_codex_responses_endpoint_to_gemini_native(endpoint, &mapped_body)
            } else if needs_transform && adapter.name() == "Claude" {
                let api_format = resolved_claude_api_format
                    .as_deref()
                    .unwrap_or_else(|| super::providers::get_claude_api_format(provider));
                rewrite_claude_transform_endpoint(endpoint, api_format, is_copilot, &mapped_body)
            } else {
                (
                    endpoint.to_string(),
                    split_endpoint_and_query(endpoint)
                        .1
                        .map(ToString::to_string),
                )
            };

        // 如果 base_url 本身就是 /chat/completions 完整端点（不带 v1 后缀的供应商常见配置），
        // 上面 effective_endpoint 已经是 /chat/completions，直接拼 query 即可，不再走 adapter.build_url。
        let codex_chat_base_is_full_endpoint = codex_responses_to_chat
            && base_url
                .trim_end_matches('/')
                .to_ascii_lowercase()
                .ends_with("/chat/completions");
        let codex_anthropic_base_is_full_endpoint =
            codex_responses_to_anthropic && base_url_is_full_endpoint(&base_url, "/v1/messages");

        let codex_standalone_endpoint = matches!(app_type, AppType::Codex)
            .then(|| CodexStandaloneEndpoint::from_effective_endpoint(&effective_endpoint))
            .flatten();
        let is_copilot_unversioned_endpoint = is_copilot
            && matches!(
                split_endpoint_and_query(&effective_endpoint).0,
                "/chat/completions" | "/responses" | "/responses/compact"
            );

        let url = if matches!(resolved_claude_api_format.as_deref(), Some("gemini_native"))
            || codex_responses_to_gemini_native
        {
            super::gemini_url::resolve_gemini_native_url(
                &base_url,
                &effective_endpoint,
                is_full_url,
            )
        } else if is_full_url {
            if let Some(endpoint) = codex_standalone_endpoint {
                rewrite_codex_standalone_full_url(
                    &base_url,
                    passthrough_query.as_deref(),
                    endpoint,
                )?
            } else {
                append_query_to_full_url(&base_url, passthrough_query.as_deref())
            }
        } else if let Some(endpoint) = codex_standalone_endpoint
            .filter(|endpoint| endpoint.base_url_is_source_endpoint(&base_url))
        {
            // Same tolerance as `codex_chat_base_is_full_endpoint` below: a base URL
            // pasted as a complete endpoint with the full-URL switch off would
            // otherwise become `.../chat/completions/images/generations`.
            rewrite_codex_standalone_full_url(&base_url, passthrough_query.as_deref(), endpoint)?
        } else if codex_chat_base_is_full_endpoint || codex_anthropic_base_is_full_endpoint {
            append_query_to_full_url(&base_url, passthrough_query.as_deref())
        } else if is_copilot_unversioned_endpoint {
            build_copilot_unversioned_url(&base_url, &effective_endpoint)
        } else {
            adapter.build_url(&base_url, &effective_endpoint)
        };

        let (listen_address, listen_port) = {
            let status = self.status.read().await;
            (status.address.clone(), status.port)
        };
        super::upstream_guard::reject_self_forwarding(&url, &listen_address, listen_port).await?;

        // Grok Build 客户端使用稳定 profile；转发前替换为当前供应商真实模型。
        if matches!(app_type, AppType::GrokBuild) {
            super::providers::apply_codex_upstream_model(provider, &mut mapped_body);
        }

        // Gemini Native 的模型在请求地址里，转换后的正文没有 `model`：先记下映射后的模型名，
        // 定稿时正文里没有再用它。
        let model_before_transform = mapped_body
            .get("model")
            .and_then(Value::as_str)
            .filter(|model| !model.is_empty())
            .map(str::to_string);

        // 转换请求体（如果需要）
        let mut codex_anthropic_one_m = false;
        privacy_dirty |= codex_responses_to_chat
            || codex_responses_to_anthropic
            || codex_responses_to_gemini_native
            || needs_transform;
        let mut request_body = if codex_responses_to_chat {
            let explicit_prompt_cache_key = mapped_body
                .get("prompt_cache_key")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            // Copilot 的模型已按账号目录解析过，不再换成行里配置的模型
            if !is_copilot_codex_responses {
                super::providers::apply_codex_chat_upstream_model(provider, &mut mapped_body);
            }
            let reasoning_config =
                super::providers::resolve_codex_chat_reasoning_config(provider, &mapped_body);
            // Mistral 的 Chat 端点对未知字段是 `extra_forbidden`：assistant 历史里带
            // reasoning_content 会整条 422。该字段只是 DeepSeek / Kimi 经第三方网关时的兼容
            // 约定，按端点契约优先于模型名；Claude → Chat 路径用的是同一个判断。
            let preserve_reasoning_content = !super::providers::is_mistral_api(&base_url);
            let mut chat_body =
                super::providers::transform_codex_chat::responses_to_chat_completions_with_reasoning(
                    mapped_body,
                    reasoning_config.as_ref(),
                    preserve_reasoning_content,
                )?;
            let signature_fallbacks =
                super::providers::codex_chat_common::fill_gemini_thought_signature_fallback(
                    &mut chat_body,
                );
            // Gemini 经 Chat 网关时工具参数落到只认字符串 enum 的旧字段，布尔 enum 会让整轮 400
            // （#9168 / #10032）。只对 Gemini 模型改写，其他模型的工具定义逐字节不变。
            let gemini_schema_tools =
                super::providers::transform_codex_chat_gemini_schema::adapt_chat_tools_for_gemini(
                    &mut chat_body,
                );
            if gemini_schema_tools > 0 {
                log::debug!(
                    "[Codex] Dropped non-string enums from {gemini_schema_tools} tool schema(s) for a Gemini model"
                );
            }
            if signature_fallbacks > 0 {
                log::debug!(
                    "[Codex] Filled {signature_fallbacks} missing Gemini thought signature(s) with the skip placeholder"
                );
            }
            super::providers::inject_codex_chat_prompt_cache_key(
                provider,
                &mut chat_body,
                explicit_prompt_cache_key.as_deref(),
                self.session_client_provided
                    .then_some(self.session_id.as_str()),
            );
            chat_body
        } else if codex_responses_to_anthropic {
            super::providers::apply_codex_upstream_model(provider, &mut mapped_body);
            if let Some(max_output_tokens) = provider
                .meta
                .as_ref()
                .and_then(|meta| meta.max_output_tokens)
                .filter(|value| *value > 0)
            {
                mapped_body["max_output_tokens"] = Value::from(max_output_tokens);
            }
            // Anthropic requires max_tokens, and Codex never sends max_output_tokens,
            // so this default applies to every request without a provider override.
            let mut anthropic_body =
                super::providers::transform_codex_anthropic::responses_request_to_anthropic(
                    mapped_body,
                    super::providers::transform_codex_anthropic::DEFAULT_CODEX_ANTHROPIC_MAX_TOKENS,
                )?;
            if let Some(model) = anthropic_body
                .get("model")
                .and_then(Value::as_str)
                .map(ToString::to_string)
            {
                let stripped = strip_one_m_suffix(&model);
                if stripped != model {
                    codex_anthropic_one_m = true;
                    anthropic_body["model"] = Value::String(stripped);
                }
            }
            if codex_impersonate_claude_code {
                prepend_claude_code_system_prompt(&mut anthropic_body);
            }
            super::cache_injector::inject(
                &mut anthropic_body,
                &codex_anthropic_cache_config(&self.optimizer_config),
            );
            anthropic_body
        } else if codex_responses_to_gemini_native {
            super::providers::transform_codex_gemini::responses_request_to_gemini_with_shadow(
                mapped_body,
                Some(self.gemini_shadow.as_ref()),
                Some(&provider.id),
                self.session_client_provided
                    .then_some(self.session_id.as_str()),
            )?
        } else if needs_transform {
            if adapter.name() == "Claude" {
                let api_format = resolved_claude_api_format
                    .as_deref()
                    .unwrap_or_else(|| super::providers::get_claude_api_format(provider));
                let mut mapped_body = mapped_body;
                // 映射后的模型名不再带「省略 thinking 仍默认开思考」的语义（5.x 的
                // Fable / Mythos / Opus / Sonnet），按客户端原模型补成显式 adaptive，
                // effort 换算才不会当成关闭。
                if matches!(
                    api_format,
                    "openai_chat" | "openai_responses" | "gemini_native"
                ) {
                    super::providers::transform::make_default_adaptive_thinking_explicit(
                        &mut mapped_body,
                        original_model.as_ref().and_then(|m| m.as_str()),
                    );
                }
                super::providers::transform_claude_request_for_api_format(
                    mapped_body,
                    provider,
                    api_format,
                    Some(&self.session_id),
                    Some(self.gemini_shadow.as_ref()),
                )?
            } else {
                adapter.transform_request(mapped_body, provider)?
            }
        } else {
            mapped_body
        };

        // Codex 远程压缩，以及同一线程里别家回合留下的状态（见 `codex_compaction`）。
        // Chat / Anthropic 转换在转换器里处理；这里管原样转发的两种上游：官方清掉
        // CC Switch 产出、官方一定会拒的条目，原生 Responses 第三方把压缩触发和
        // CC Switch 包装的压缩摘要改成普通消息。看不出来源的密文原样发出，被拒后由
        // `opaque_state_rectifier` 处理。请求里没有这些条目时逐字节不变。
        if matches!(app_type, AppType::Codex)
            && !codex_responses_to_chat
            && !codex_responses_to_anthropic
            && !codex_responses_to_gemini_native
        {
            if codex_official_auth_passthrough {
                if super::providers::codex_compaction::scrub_ccswitch_state_for_official(
                    &mut request_body,
                ) {
                    privacy_dirty = true;
                    log::debug!(
                        "[Codex] Scrubbed third-party turn state before the official upstream (provider={})",
                        provider.id
                    );
                }
            } else {
                if super::providers::codex_compaction::prepare_native_third_party_request(
                    &mut request_body,
                ) {
                    privacy_dirty = true;
                    log::debug!(
                        "[Codex] Rewrote compaction items for a native Responses upstream (provider={})",
                        provider.id
                    );
                }

                // 只去掉编号，内容没变，不用再过一遍隐私过滤。
                let stripped = super::providers::codex_compaction::strip_converted_reasoning_ids(
                    &mut request_body,
                );
                if stripped > 0 {
                    log::debug!(
                        "[Codex] Dropped {stripped} converted reasoning id(s) for a native Responses upstream (provider={})",
                        provider.id
                    );
                }
            }

            // Kimi 会在工具调用后再吐一条空助手消息，下一轮又拒收这段历史；DeepSeek 同样
            // 拒收，别家留在同一线程里的这种排列续到它就会中（见
            // `transform_codex_responses_kimi_history`）。只对这几家上游、只在出现这种排列
            // 时改写。
            if !codex_official_auth_passthrough
                && super::providers::transform_codex_responses_kimi_history::upstream_rejects_messages_inside_tool_calls(
                    &base_url,
                )
                && super::providers::transform_codex_responses_kimi_history::repair_tool_history(
                    &mut request_body,
                )
            {
                log::debug!(
                    "[Codex] Reordered assistant messages inside tool-call groups (provider={})",
                    provider.id
                );
            }
            if !codex_official_auth_passthrough
                && super::providers::transform_codex_responses_reorder::normalize_tool_output_grouping(
                    &mut request_body,
                )
            {
                log::debug!(
                    "[Codex] Regrouped tool outputs with their call batch for a native Responses upstream (provider={})",
                    provider.id
                );
            }

            // 原生 Responses 直连：历史里的 `function_call.arguments` 是模型产出的原始字符串。
            // 模型偶尔会在一个参数对象里重复写同一个键（实测 `_web_run` 的 `time` 两次），
            // 宽松解析（Codex / serde_json）取后值照常执行，但严格校验的上游（火山方舟实测）
            // 会以 `input[189].arguments ... duplicate field "time"` 拒掉整条请求；这条历史
            // 每轮都重放，线程从此不可用。只合并真正含重复键的条目，其余字节不变。
            //
            // 不按厂商收窄：Chat / Anthropic 转换路径对**所有**上游都会 canonical 化
            // `arguments`（见 `transform_codex_chat::responses_function_call_to_chat_tool_call`），
            // 原生透传只是补齐同一层规范化；按域名判断反而会漏掉中转站、BytePlus 和自定义域名。
            // 官方上游不参与：OpenAI 接受重复键，保持请求逐字节原样。
            if !codex_official_auth_passthrough {
                let repaired =
                    super::providers::codex_responses_arguments::dedupe_duplicate_argument_keys(
                        &mut request_body,
                    );
                if repaired > 0 {
                    privacy_dirty = true;
                    log::debug!(
                        "[Codex] Merged repeated JSON keys in {repaired} replayed function_call argument object(s) (provider={})",
                        provider.id
                    );
                }
            }
        }

        // Codex 以为在跟内置 openai 说话时才发的字段（ChatGPT 后端私有）：第三方与本地原生
        // Responses 网关收到会整条 400（#9042），去掉后和 Codex 对自定义表发的一样。
        if should_strip_codex_openai_only_fields(
            app_type,
            provider,
            codex_responses_to_chat,
            codex_responses_to_anthropic,
            codex_responses_to_gemini_native,
        ) {
            if super::providers::strip_codex_openai_only_request_fields(&mut request_body) {
                log::debug!(
                    "[Codex] Dropped OpenAI-only request fields for a third-party upstream (provider={})",
                    provider.id
                );
            }
            // 本地压缩的 `tools: []` + `tool_choice: "auto"` 会被严格的上游拒绝（#10850）。
            // 官方和 ChatGPT 托管账号不进这里；带工具的请求逐字节不变。
            if super::providers::is_codex_responses_endpoint(endpoint)
                && super::providers::codex_compaction::drop_auto_tool_choice_without_tools(
                    &mut request_body,
                )
            {
                log::debug!(
                    "[Codex] Dropped tool_choice from a request without tools (provider={})",
                    provider.id
                );
            }
        }

        // Stack 请求发往禁用或拒收托管 `web_search` 的原生 Responses 上游时，去掉这个工具，
        // 和 Chat、Anthropic 转换丢掉托管工具是同一件事。仅检查 Stack 成员的配置和兼容性规则；
        // 路由请求和其他 Stack 请求逐字节不变。
        if self.stack_request
            && matches!(app_type, AppType::Codex)
            && !codex_responses_to_chat
            && !codex_responses_to_anthropic
            && !codex_responses_to_gemini_native
        {
            let model = request_body.get("model").and_then(Value::as_str);
            if super::providers::codex_stack_upstream_rejects_web_search(provider, model) {
                super::providers::strip_codex_hosted_web_search(&mut request_body);
            }
        }

        // Native Responses passthrough to xAI, directly or via Copilot/Grok.
        // One gate so rebase conflicts stay here plus the isolate file, not
        // scattered across sanitizers. Flatten namespaces first; then apply
        // xAI request rewrites (schema, agent_message, unknown models).
        if matches!(app_type, AppType::Codex | AppType::GrokBuild)
            && !codex_responses_to_chat
            && !codex_responses_to_anthropic
            && !codex_responses_to_gemini_native
            && (!provider.is_github_copilot() || is_copilot_codex_responses)
        {
            privacy_dirty |= apply_native_responses_request_compat(
                provider,
                &mut request_body,
                self.stack_request,
            )?;
        }

        // Moonshot / Kimi Chat Completions reject `$ref` nodes that carry sibling
        // keywords, which Codex Desktop's built-in tool schemas do (#6867). Move
        // each such `$ref` into `allOf` for that upstream only; every other
        // provider keeps byte-identical tool schemas (prompt-cache prefix intact).
        if codex_responses_to_chat
            && super::providers::transform_codex_chat_moonshot_schema::upstream_requires_ref_sibling_all_of(
                &base_url,
            )
        {
            let rewritten =
                super::providers::transform_codex_chat_moonshot_schema::wrap_ref_siblings_in_chat_tools(
                    &mut request_body,
                );
            if rewritten > 0 {
                log::debug!(
                    "[Codex] Moved `$ref` siblings into allOf for {rewritten} tool schema(s) (Moonshot upstream, provider={})",
                    provider.id
                );
            }
        }

        let mut filtered_body = request_body;
        if !is_copilot {
            if let Some(overrides) = provider
                .meta
                .as_ref()
                .and_then(|meta| meta.local_proxy_request_overrides.as_ref())
            {
                let redacted_overrides;
                let overrides = if self.privacy_filter.enabled && overrides.body.is_some() {
                    redacted_overrides = self.privacy_filtered_overrides(app_type, overrides);
                    &redacted_overrides
                } else {
                    overrides
                };
                privacy_dirty |= apply_local_proxy_body_overrides(&mut filtered_body, overrides);
            }
        }
        // 过滤私有参数（以 `_` 开头的字段），防止内部信息泄露到上游；本地 body 覆写合并之后
        // 只过滤一次。默认使用空白名单，过滤所有 _ 前缀字段。
        let mut filtered_body = filter_private_params_with_whitelist(filtered_body, &[]);
        // 请求体到这里定稿；之后只读不改（日志哈希、序列化）
        if privacy_dirty {
            self.apply_privacy_filter(app_type, &mut filtered_body, "upstream");
        }
        self.record_outbound_model(
            filtered_body
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or(model_before_transform),
        );
        // 选了模式时以它为准：客户端的 `Accept: text/event-stream` 头会原样带给
        // 上游，不能让它把强制非流式的请求又算成流式（超时按流式首包算）。
        let request_is_streaming = match stream_mode {
            Some(mode) => mode.upstream_streaming(),
            None => should_force_identity_encoding(&effective_endpoint, &filtered_body, headers),
        };
        // 还原响应要读正文，压缩过的上游响应省得再解一遍。
        let force_identity_encoding = needs_transform
            || codex_responses_to_chat
            || codex_responses_to_anthropic
            || codex_responses_to_gemini_native
            || request_is_streaming
            || stream_mode.is_some();
        let stream_mode_wire = stream_mode.and_then(|_| {
            stream_mode_wire(
                app_type,
                resolved_claude_api_format.as_deref(),
                codex_upstream_format,
                &effective_endpoint,
            )
        });

        let mut codex_oauth_account_id: Option<String> = None;
        // Codex OAuth 上游 401 时原地重试要用：（本地账号 ID, 这次用的 access_token）
        let mut codex_oauth_retry_ctx: Option<(String, String)> = None;

        // 获取认证头（提前准备，用于内联替换）
        let mut auth_headers = if let Some(mut auth) = adapter.extract_auth(provider) {
            // GitHub Copilot 特殊处理：从 CopilotAuthManager 获取真实 token
            if auth.strategy == AuthStrategy::GitHubCopilot {
                let token = match &auto_route {
                    Some(route) => route.access_token.clone(),
                    None => self.copilot_access_token(provider).await?,
                };
                auth = AuthInfo::new(token, AuthStrategy::GitHubCopilot);
            }

            // Codex OAuth 特殊处理：从 CodexOAuthManager 获取真实 access_token
            if auth.strategy == AuthStrategy::CodexOAuth {
                let resolved = self.codex_oauth_access_token(provider).await?;
                codex_oauth_retry_ctx =
                    Some((resolved.local_account_id, resolved.access_token.clone()));
                auth = AuthInfo::new(resolved.access_token, AuthStrategy::CodexOAuth);
                codex_oauth_account_id = Some(resolved.chatgpt_account_id);
            }

            // xAI OAuth: resolve a managed account token immediately before
            // sending the request.
            if auth.strategy == AuthStrategy::XaiOAuth {
                let token = self.xai_oauth_access_token(provider).await?;
                auth = AuthInfo::new(token, AuthStrategy::XaiOAuth);
            }
            adapter.get_auth_headers(&auth)
        } else {
            Vec::new()
        };

        // Codex → Copilot：按请求分类改写身份头（工具续写不按用户请求计）
        if let Some(context) = copilot_request_context {
            context.apply_headers(&mut auth_headers, true)?;
        }

        // Copilot 的指纹 UA 不允许覆盖；其他供应商的非法值在运行时静默忽略。
        let custom_user_agent = if is_copilot {
            None
        } else {
            provider
                .meta
                .as_ref()
                .and_then(|meta| meta.custom_user_agent_header().ok().flatten())
        };
        let custom_user_agent = if custom_user_agent.is_none() && codex_impersonate_claude_code {
            Some(http::HeaderValue::from_static(CLAUDE_CODE_USER_AGENT))
        } else {
            custom_user_agent
        };

        // 预计算上游 host 值（用于在原位替换 host header）
        let upstream_host = url
            .parse::<http::Uri>()
            .ok()
            .and_then(|u| u.authority().map(|a| a.to_string()));

        // OpenCode Go places two hard requirements on clients
        // (<https://opencode.ai/docs/go/>); satisfy both, only for its upstream.
        //
        // 1) User-Agent: a client that identifies itself is passed through
        //    untouched (Claude Code, Codex, ...). Only a request that carries no
        //    UA at all gets this fallback - the gateway sits behind Cloudflare and
        //    rejects unidentified clients (403 Access denied; a UA clears it).
        //    The fallback is therefore applied after the header loop, next to the
        //    custom UA. An explicitly configured custom UA still wins.
        let opencode_fallback_user_agent =
            if custom_user_agent.is_none() && is_opencode_upstream(upstream_host.as_deref()) {
                Some(http::HeaderValue::from_static(concat!(
                    "cc-switch/",
                    env!("CARGO_PKG_VERSION")
                )))
            } else {
                None
            };

        // 2) Session header: without `x-opencode-session` the gateway answers
        //    400 MissingSessionID. Pass it through when the client already sends
        //    one, otherwise send the most stable identity we have
        //    (`pick_gateway_session`) - a native client header, the client's
        //    session id, the conversation fingerprint, or the generated id.
        let gateway_session = || {
            pick_gateway_session(
                native_session_header(headers),
                self.session_client_provided
                    .then_some(self.session_id.as_str()),
                gateway_conversation_fingerprint.as_deref(),
                &self.session_id,
            )
        };
        if is_opencode_upstream(upstream_host.as_deref())
            && !headers.contains_key("x-opencode-session")
        {
            if let Some(session) = gateway_session() {
                if let Ok(value) = http::HeaderValue::from_str(&session) {
                    auth_headers.push((http::HeaderName::from_static("x-opencode-session"), value));
                }
            }
        }
        // Command Code has the same rule under another name, filled in below once
        // the outbound headers are final.
        let command_code_session = is_command_code_upstream(upstream_host.as_deref())
            .then(gateway_session)
            .flatten();

        // 只有发往 Anthropic 格式上游时才带 anthropic-beta / anthropic-version（上游 03a0f966）。
        let should_send_anthropic_headers = adapter.name() == "Claude"
            && matches!(resolved_claude_api_format.as_deref(), Some("anthropic"));
        let anthropic_beta_value = anthropic_beta_value(
            headers,
            should_send_anthropic_headers,
            codex_impersonate_claude_code,
            codex_anthropic_one_m,
        );

        let mut ordered_headers = OutboundHeaderPlan {
            upstream_host,
            auth_headers: &auth_headers,
            codex_official_auth_passthrough,
            codex_impersonate_claude_code,
            codex_responses_to_anthropic,
            codex_responses_to_gemini_native,
            codex_unmanaged_upstream: matches!(app_type, AppType::Codex)
                && !provider.is_codex_oauth(),
            force_identity_encoding,
            is_copilot,
            custom_user_agent,
            opencode_fallback_user_agent,
            anthropic_beta_value,
            should_send_anthropic_headers,
            copilot_auto_session_token: auto_route
                .as_ref()
                .map(|route| http::HeaderValue::from_str(&route.session_token))
                .transpose()
                .map_err(|_| {
                    ProxyError::ConfigError("Invalid Copilot Auto session token".into())
                })?,
        }
        .build(headers);

        // 序列化请求体
        let body_bytes = serde_json::to_vec(&filtered_body)
            .map_err(|e| ProxyError::Internal(format!("Failed to serialize request body: {e}")))?;

        // 确保 content-type 存在
        if !ordered_headers.contains_key(http::header::CONTENT_TYPE) {
            ordered_headers.insert(
                http::header::CONTENT_TYPE,
                http::HeaderValue::from_static("application/json"),
            );
        }

        if matches!(app_type, AppType::Codex) {
            apply_codex_provider_header_overrides(
                &mut ordered_headers,
                provider,
                codex_official_auth_passthrough,
                is_copilot,
            );
        }

        apply_local_proxy_header_overrides(
            &mut ordered_headers,
            provider
                .meta
                .as_ref()
                .and_then(|meta| meta.local_proxy_request_overrides.as_ref()),
            is_copilot,
        );

        if matches!(app_type, AppType::Agy) {
            apply_agy_row_headers(
                &mut ordered_headers,
                crate::proxy::providers::agy::upstream_headers(provider),
            );
        }

        // After the user's own header overrides, so a session id set there wins.
        fill_command_code_session(&mut ordered_headers, command_code_session);

        // 托管 OAuth 的 workspace 由账号绑定决定，覆盖客户端或本地代理配置的旧值。
        if let Some(ref account_id) = codex_oauth_account_id {
            if let Ok(value) = http::HeaderValue::from_str(account_id) {
                ordered_headers.insert("chatgpt-account-id", value);
            }
        }

        // 跟随上游 cc-switch 61e68d75：出站前最后一道防线 ——
        // 如果发往托管账号上游（GitHub Copilot / Codex OAuth / xAI）
        // 的请求 header 还含有 PROXY_MANAGED 字面量，说明 OAuth 注入失败，
        // 立刻拒绝，避免把占位符泄露到上游 / 留在上游日志里。
        reject_proxy_placeholder_for_managed_account_upstream(&url, &ordered_headers)?;

        // 输出请求信息日志
        let tag = adapter.name();
        let request_model = filtered_body
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("<none>");
        log::info!("[{tag}] >>> 请求 URL: {url} (model={request_model})");
        if let Ok(body_str) = serde_json::to_string(&filtered_body) {
            log::debug!(
                "[{tag}] >>> 请求体内容 ({}字节): {}",
                body_str.len(),
                body_str
            );
        }

        // 上游 #10171：Claude→Responses 带可选采样参数时，400/422 拒参可同路由去参重试一次；
        // 重试沿用这次的出站请求头。
        let mut optional_param_retry_headers = (adapter.name() == "Claude"
            && resolved_claude_api_format.as_deref() == Some("openai_responses")
            && (filtered_body.get("temperature").is_some()
                || filtered_body.get("top_p").is_some()))
        .then(|| ordered_headers.clone());

        let codex_oauth_retry = codex_oauth_retry_ctx.map(|(account_id, failed_token)| {
            (
                account_id,
                failed_token,
                ordered_headers.clone(),
                body_bytes.clone(),
            )
        });

        let mut response = self
            .send_upstream(
                &url,
                provider,
                ordered_headers,
                extensions,
                body_bytes,
                request_is_streaming,
                !provider.is_xai_oauth(),
                auto_deadline,
            )
            .await?;

        // Codex OAuth 上游 401：作废这个 access_token，刷新一次，用原请求再发一次。
        if response.status() == http::StatusCode::UNAUTHORIZED {
            if let Some((local_account_id, failed_token, mut retry_headers, retry_body)) =
                codex_oauth_retry
            {
                if let Some((new_token, new_account_id)) = self
                    .refresh_codex_oauth_token_after_401(&local_account_id, &failed_token)
                    .await
                {
                    let bearer = http::HeaderValue::from_str(&format!("Bearer {new_token}"))
                        .map_err(|e| {
                            ProxyError::AuthError(format!(
                                "Invalid refreshed Codex OAuth token header: {e}"
                            ))
                        })?;
                    let account_header = new_account_id
                        .as_deref()
                        .and_then(|id| http::HeaderValue::from_str(id).ok());
                    for retry in std::iter::once(&mut retry_headers)
                        .chain(optional_param_retry_headers.as_mut())
                    {
                        retry.insert(http::header::AUTHORIZATION, bearer.clone());
                        if let Some(account_value) = &account_header {
                            retry.insert("chatgpt-account-id", account_value.clone());
                        }
                    }

                    reject_proxy_placeholder_for_managed_account_upstream(&url, &retry_headers)?;
                    log::info!(
                        "[CodexOAuth] 上游 401 已失效旧 access_token 并刷新重试一次（account={local_account_id}）"
                    );
                    response = self
                        .send_upstream(
                            &url,
                            provider,
                            retry_headers,
                            extensions,
                            retry_body,
                            request_is_streaming,
                            !provider.is_xai_oauth(),
                            auto_deadline,
                        )
                        .await?;
                }
            }
        }

        // 官方响应（含错误响应）带着这个账号的用量头：下一个请求的额度判断直接用，不用另查。
        if let Some((token, request_model)) = &quota_request {
            super::codex_quota_protection::observe_response(
                token,
                headers,
                request_model.as_deref(),
                response.headers(),
            );
        }

        // Some Responses gateways reject optional sampling fields; strip the
        // named field and retry the same route once before normal response handling.
        if let Some(retry_headers) = optional_param_retry_headers {
            if matches!(response.status().as_u16(), 400 | 422) {
                let err = upstream_error(response, auto_deadline).await?;
                let mut retry_body = filtered_body.clone();
                let field = match &err {
                    ProxyError::UpstreamError { status, body } => {
                        rejected_optional_sampling_param(*status, body.as_deref())
                    }
                    _ => None,
                }
                .filter(|field| {
                    retry_body
                        .as_object_mut()
                        .is_some_and(|object| object.remove(*field).is_some())
                });
                let Some(field) = field else {
                    return Err(err);
                };
                log::warn!(
                    "[{tag}] upstream rejected optional parameter {field}; retrying once without it"
                );
                let retry_bytes = serde_json::to_vec(&retry_body).map_err(|error| {
                    ProxyError::Internal(format!(
                        "Failed to serialize optional-parameter retry body: {error}"
                    ))
                })?;
                response = self
                    .send_upstream(
                        &url,
                        provider,
                        retry_headers,
                        extensions,
                        retry_bytes,
                        request_is_streaming,
                        !provider.is_xai_oauth(),
                        auto_deadline,
                    )
                    .await?;
            }
        }

        // 检查响应状态
        let status = response.status();

        // Copilot Auto：上游 401 说明令牌或 session token 失效，失效对应缓存后换一份新路由重来
        // 一次；成功则续上会话的空闲期。
        if let Some(route) = &auto_route {
            if status == http::StatusCode::UNAUTHORIZED {
                self.copilot_auth_state
                    .read()
                    .await
                    .invalidate_token_if_matches(&route.key.account_id, &route.access_token)
                    .await;
                self.copilot_auto_sessions
                    .invalidate_if_token_matches(&route.key, &route.session_token)
                    .await;
                *retry_auto = true;
            } else if status.is_success() {
                self.copilot_auto_sessions.touch(&route.key).await;
            }
        }

        if status.is_success() {
            // 带着上游签发状态的流式请求（原生 Responses）：判流内拒绝时还要用请求体。
            let opaque_state_request = (matches!(app_type, AppType::Codex | AppType::GrokBuild)
                && !codex_responses_to_chat
                && !codex_responses_to_anthropic
                && request_is_streaming
                && self.rectifier_config.enabled
                && super::opaque_state_rectifier::carries_opaque_state(&filtered_body))
            .then_some(&filtered_body);
            let mut response = self
                .validate_success_response(
                    response,
                    request_is_streaming,
                    codex_responses_to_anthropic,
                    resolved_claude_api_format.as_deref(),
                    opaque_state_request,
                    auto_deadline,
                )
                .await?;
            if let Some(wire) = stream_mode_wire {
                response = upstream_stream_mode::restore_client_shape(
                    response,
                    client_streaming,
                    wire,
                    Some(self.non_streaming_timeout),
                )
                .await?;
            }
            // 压缩回合用完 Auto 会话：压缩成功结束（语义上的成功终点）后作废这个 session，
            // 下一轮重新选模。
            if let Some(route) = auto_route {
                if route.compaction {
                    let sessions = self.copilot_auto_sessions.clone();
                    response = response.with_success_terminal_hook(Box::new(move || {
                        Box::pin(async move {
                            sessions
                                .invalidate_if_token_matches(&route.key, &route.session_token)
                                .await;
                        })
                    }));
                }
            }
            Ok((response, resolved_claude_api_format))
        } else {
            Err(upstream_error(response, auto_deadline).await?)
        }
    }

    fn categorize_proxy_error(error: &ProxyError, provider: &Provider) -> ErrorCategory {
        if super::providers::is_codex_official_provider(provider)
            && (matches!(error, ProxyError::AuthError(_))
                || matches!(
                    error,
                    ProxyError::UpstreamError {
                        status: 401 | 403,
                        ..
                    }
                ))
        {
            return ErrorCategory::NonRetryable;
        }

        if provider.is_xai_oauth() && matches!(error, ProxyError::AuthError(_)) {
            return ErrorCategory::NonRetryable;
        }

        match error {
            // 网络和上游错误：都应该尝试下一个供应商
            ProxyError::Timeout(_) => ErrorCategory::Retryable,
            ProxyError::ForwardFailed(_) => ErrorCategory::Retryable,
            // 上游 HTTP 错误：无论状态码如何，都尝试下一个供应商
            // 原因：不同供应商有不同的限制和认证，一个供应商的 4xx 错误
            // 不代表其他供应商也会失败
            ProxyError::UpstreamError { .. } => ErrorCategory::Retryable,
            // Provider 级配置/转换问题：换一个 Provider 可能就能成功
            ProxyError::ConfigError(_) => ErrorCategory::Retryable,
            ProxyError::TransformError(_) => ErrorCategory::Retryable,
            ProxyError::AuthError(_) => ErrorCategory::Retryable,
            // 无可用供应商：所有供应商都试过了，无法重试
            ProxyError::NoAvailableProvider => ErrorCategory::NonRetryable,
            // 其他错误（数据库/内部错误等）：不是换供应商能解决的问题
            _ => ErrorCategory::NonRetryable,
        }
    }
}

/// 选了上游流式模式的对话请求实际发出的协议，决定成功响应怎么还原。
fn stream_mode_wire(
    app_type: &AppType,
    resolved_claude_api_format: Option<&str>,
    codex_upstream_format: Option<CodexUpstreamFormat>,
    effective_endpoint: &str,
) -> Option<UpstreamWire> {
    if let Some(api_format) = resolved_claude_api_format {
        return UpstreamWire::from_claude_api_format(api_format);
    }
    if let Some(format) = codex_upstream_format {
        return Some(match format {
            CodexUpstreamFormat::NativeResponses => UpstreamWire::OpenAiResponses,
            CodexUpstreamFormat::ChatCompletions => UpstreamWire::OpenAiChat,
            CodexUpstreamFormat::Anthropic => UpstreamWire::AnthropicMessages,
            CodexUpstreamFormat::GeminiNative => UpstreamWire::GeminiNative,
        });
    }
    match app_type {
        AppType::Gemini => Some(UpstreamWire::GeminiNative),
        AppType::Agy => UpstreamWire::from_agy_path(split_endpoint_and_query(effective_endpoint).0),
        AppType::Codex | AppType::GrokBuild
            if split_endpoint_and_query(effective_endpoint)
                .0
                .ends_with("/chat/completions") =>
        {
            Some(UpstreamWire::OpenAiChat)
        }
        _ => None,
    }
}

/// 检测 Provider 是否为 Bedrock（通过 CLAUDE_CODE_USE_BEDROCK 环境变量判断）
fn is_bedrock_provider(provider: &Provider) -> bool {
    provider
        .settings_config
        .get("env")
        .and_then(|e| e.get("CLAUDE_CODE_USE_BEDROCK"))
        .and_then(|v| v.as_str())
        .map(|v| v == "1")
        .unwrap_or(false)
}

fn strip_one_m_suffix(model: &str) -> String {
    let trimmed = model.trim();
    let lower = trimmed.to_ascii_lowercase();
    for suffix in ["[1m]", "-1m"] {
        if lower.ends_with(suffix) {
            return trimmed[..trimmed.len() - suffix.len()].to_string();
        }
    }
    trimmed.to_string()
}

/// Providers whose errors can come from an Anthropic Messages endpoint and therefore
/// need the thinking signature / budget rectifiers. GitHub Copilot passes Anthropic
/// models through to its native `/v1/messages`, where history replayed from another
/// provider or from the Responses bridge fails signature validation; errors from its
/// Chat / Responses bridges never match the rectifier keywords.
fn uses_anthropic_rectifiers(provider_type: Option<ProviderType>) -> bool {
    matches!(
        provider_type,
        Some(ProviderType::Claude | ProviderType::ClaudeAuth | ProviderType::GitHubCopilot)
    )
}

/// budget / 关思考整流的供应商门控：除签名整流的原门控外，额外放行 OpenRouter。它以
/// Anthropic Messages 透传 `/v1/messages`，常开思考的模型会拒绝 `thinking: disabled`
/// （"Reasoning is mandatory … cannot be disabled"），和原生 Anthropic 供应商走同一条路径。
fn thinking_rectifiers_allowed(provider_type: Option<ProviderType>) -> bool {
    uses_anthropic_rectifiers(provider_type) || provider_type == Some(ProviderType::OpenRouter)
}

/// 故障转移换家时按目标家改 Codex 模型名，只对对话请求。图片、搜索这些独立接口带的是
/// 图片 / 搜索模型，不在目标家的文本模型目录里，换成它的文本模型就发错了。
fn maps_codex_failover_model(failover_chain: bool, app_type: &AppType, endpoint: &str) -> bool {
    failover_chain
        && matches!(app_type, AppType::Codex)
        && CodexStandaloneEndpoint::from_effective_endpoint(endpoint).is_none()
}

/// 成功率 = 成功的客户端请求 / 客户端请求总数（两者都按客户端请求计，见 `ActiveConnectionGuard`）。
fn refresh_success_rate(status: &mut ProxyStatus) {
    if status.total_requests > 0 {
        status.success_rate =
            (status.success_requests as f32 / status.total_requests as f32) * 100.0;
    }
}

#[cfg(test)]
mod tests;
