//! 请求上下文模块
//!
//! 提供请求生命周期的上下文管理，封装通用初始化逻辑

use crate::app_config::AppType;
use crate::provider::Provider;
use crate::proxy::{
    extract_session_id,
    forwarder::RequestForwarder,
    server::ProxyState,
    types::{AppProxyConfig, OptimizerConfig, PrivacyFilterConfig, RectifierConfig},
    ProxyError,
};
use axum::http::HeaderMap;
use std::time::Instant;

/// 流式超时配置
#[derive(Debug, Clone, Copy)]
pub struct StreamingTimeoutConfig {
    /// 首字节超时（秒），0 表示禁用
    pub first_byte_timeout: u64,
    /// 静默期超时（秒），0 表示禁用
    pub idle_timeout: u64,
}

/// 请求上下文
///
/// 贯穿整个请求生命周期，包含：
/// - 计时信息
/// - 应用级代理配置（per-app）
/// - 选中的 Provider 列表（用于故障转移）
/// - 请求模型名称
/// - 日志标签
/// - Session ID（用于日志关联）
pub struct RequestContext {
    /// 请求开始时间
    pub start_time: Instant,
    /// 应用级代理配置（per-app，包含重试次数和超时配置）
    pub app_config: AppProxyConfig,
    /// 选中的 Provider（故障转移链的第一个）
    pub provider: Provider,
    /// 完整的 Provider 列表（用于故障转移）
    providers: Vec<Provider>,
    /// 请求开始时的"当前供应商"（用于判断是否需要同步前端状态）
    ///
    /// 这里使用本地 settings 的设备级 current provider。
    /// 代理模式下如果实际使用的 provider 与此不一致，会触发切换以确保前端状态准确。
    pub current_provider_id: String,
    /// 请求中的模型名称
    pub request_model: String,
    /// 客户端明确请求的思考强度；没写就是 None，不推断
    pub reasoning_effort: Option<String>,
    /// 本次实际发往上游的模型（转发成功后由转发结果填入；未知时为 None）
    pub outbound_model: Option<String>,
    /// 请求里要的 Codex 速度档；响应没说明实际档位时按它计价
    pub(crate) requested_speed: super::usage::codex_pricing::SpeedTier,
    /// 日志标签（如 "Claude"、"Codex"、"Gemini"）
    pub tag: &'static str,
    /// 应用类型字符串（如 "claude"、"codex"、"gemini"）
    pub app_type_str: &'static str,
    /// 应用类型（响应 model 回写等按应用判断时使用）
    pub app_type: AppType,
    /// Session ID（从客户端请求提取或新生成）
    pub session_id: String,
    /// Session ID 是否来自客户端；生成值不能用作上游缓存身份。
    pub session_client_provided: bool,
    /// 整流器配置
    pub rectifier_config: RectifierConfig,
    /// 优化器配置
    pub optimizer_config: OptimizerConfig,
    /// 隐私过滤器配置
    pub privacy_filter_config: PrivacyFilterConfig,
    pub is_stack: bool,
    /// 请求开始时（读路由策略之前）的应用路由版本号
    pub route_revision: u64,
    /// 用量记录用这个 ID，不按响应现算。Antigravity 的 genai 请求由 `labels` 拼出
    /// `agy:<会话>:<步骤>`，和会话日志导入的 ID 一样，两边才不会各记一份。
    pub usage_request_id: Option<String>,
}

impl RequestContext {
    /// 创建请求上下文
    ///
    /// # Arguments
    /// * `state` - 代理服务器状态
    /// * `body` - 请求体 JSON
    /// * `headers` - 请求头（用于提取 Session ID）
    /// * `app_type` - 应用类型
    /// * `tag` - 日志标签
    /// * `app_type_str` - 应用类型字符串
    ///
    /// # Errors
    /// 返回 `ProxyError` 如果 Provider 选择失败
    pub async fn new_with_stack(
        state: &ProxyState,
        body: &serde_json::Value,
        headers: &HeaderMap,
        app_type: AppType,
        tag: &'static str,
        app_type_str: &'static str,
        stack: Option<crate::mode::stack::StackTarget>,
    ) -> Result<Self, ProxyError> {
        let start_time = Instant::now();
        // 先取路由版本号，再读路由策略：与之重叠的策略变更不会让旧的选择带上新版本号
        let route_revision = state.db.route_revision(&app_type);

        // 从数据库读取应用级代理配置（per-app）
        let mut app_config = state
            .db
            .get_proxy_config_for_app(&app_type)
            .await
            .map_err(|e| ProxyError::DatabaseError(e.to_string()))?;

        // 整流器 / 优化器 / 隐私过滤配置、当前供应商与 Stack 模式下发往的那家在一次阻塞读里取齐，
        // 不在异步工作线程上等 SQLite 锁（配置读经代理热路径读缓存，命中时不碰锁）。
        let app = app_type.clone();
        let check_stack = stack.is_none();
        let (
            rectifier_config,
            optimizer_config,
            privacy_filter_config,
            current_provider_id,
            stack_provider,
        ) = state
            .db
            .run_blocking(move |db| {
                let current_provider_id = crate::mode::current::provider_for(
                    db,
                    &app,
                    crate::mode::current::Purpose::InUse,
                )?
                .unwrap_or_default();
                // Stack 模式不做故障转移：只发往默认那家
                let stack_provider = if check_stack && crate::mode::stack::stack_mode_now(&app) {
                    Some(crate::mode::current::provider_in_use(db, &app)?)
                } else {
                    None
                };
                Ok((
                    db.get_rectifier_config().unwrap_or_default(),
                    db.get_optimizer_config().unwrap_or_default(),
                    db.get_privacy_filter_config().unwrap_or_default(),
                    current_provider_id,
                    stack_provider,
                ))
            })
            .await
            .map_err(|e| ProxyError::DatabaseError(e.to_string()))?;

        // 从请求体提取模型名称
        let request_model = body
            .get("model")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown")
            .to_string();

        // 提取 Session ID
        let session_result = extract_session_id(headers, body, app_type_str);
        let session_id = session_result.session_id.clone();

        log::debug!(
            "[{}] Session ID: {} (from {:?}, client_provided: {})",
            tag,
            session_id,
            session_result.source,
            session_result.client_provided
        );

        let is_stack = stack.is_some();
        let (provider, providers, current_provider_id, request_model) = if let Some(target) = stack
        {
            app_config.auto_failover_enabled = false;
            (
                target.provider.clone(),
                vec![target.provider.clone()],
                target.provider.id,
                target.original_model,
            )
        } else {
            let providers = if let Some(stack_provider) = stack_provider {
                app_config.auto_failover_enabled = false;
                vec![stack_provider.ok_or(ProxyError::NoProvidersConfigured)?]
            } else {
                state
                    .provider_router
                    .select_providers(&app_type)
                    .await
                    .map_err(|e| match e {
                        crate::error::AppError::AllProvidersCircuitOpen => {
                            ProxyError::AllProvidersCircuitOpen
                        }
                        crate::error::AppError::NoProvidersConfigured => {
                            ProxyError::NoProvidersConfigured
                        }
                        _ => ProxyError::DatabaseError(e.to_string()),
                    })?
            };
            let provider = providers
                .first()
                .cloned()
                .ok_or(ProxyError::NoAvailableProvider)?;
            (provider, providers, current_provider_id, request_model)
        };

        log::debug!(
            "[{}] Provider: {}, model: {}, failover chain: {} providers, session: {}",
            tag,
            provider.name,
            request_model,
            providers.len(),
            session_id
        );

        Ok(Self {
            start_time,
            app_config,
            provider,
            providers,
            current_provider_id,
            request_model,
            reasoning_effort: super::usage::reasoning::reasoning_effort(body),
            outbound_model: None,
            requested_speed: (app_type_str == "codex")
                .then(|| super::usage::codex_pricing::speed_tier(body))
                .flatten()
                .unwrap_or_default(),
            tag,
            app_type_str,
            app_type,
            session_id,
            session_client_provided: session_result.client_provided,
            rectifier_config,
            optimizer_config,
            privacy_filter_config,
            is_stack,
            route_revision,
            usage_request_id: None,
        })
    }

    pub async fn new(
        state: &ProxyState,
        body: &serde_json::Value,
        headers: &HeaderMap,
        app_type: AppType,
        tag: &'static str,
        app_type_str: &'static str,
    ) -> Result<Self, ProxyError> {
        Self::new_with_stack(state, body, headers, app_type, tag, app_type_str, None).await
    }

    /// 从 URI 提取模型名称（Gemini 专用）
    ///
    /// Gemini API 的模型名称在 URI 中，格式如：
    /// `/v1beta/models/gemini-pro:generateContent`
    pub fn with_model_from_uri(mut self, uri: &axum::http::Uri) -> Self {
        let endpoint = uri
            .path_and_query()
            .map(|pq| pq.as_str())
            .unwrap_or(uri.path());

        self.request_model = endpoint
            .split('/')
            .find(|s| s.starts_with("models/"))
            .and_then(|s| s.strip_prefix("models/"))
            .map(|s| s.split(':').next().unwrap_or(s))
            .unwrap_or("unknown")
            .to_string();

        self
    }

    /// 创建 RequestForwarder
    ///
    /// 使用共享的 ProviderRouter，确保熔断器状态跨请求保持
    ///
    /// 配置生效规则：
    /// - 故障转移开启：超时配置正常生效（0 表示禁用超时）
    /// - 故障转移关闭：超时配置不生效（全部传入 0）
    pub fn create_forwarder(&self, state: &ProxyState) -> RequestForwarder {
        let (non_streaming_timeout, first_byte_timeout, idle_timeout) =
            if self.app_config.auto_failover_enabled {
                // 故障转移开启：使用配置的值（0 = 禁用超时）
                (
                    self.app_config.non_streaming_timeout as u64,
                    self.app_config.streaming_first_byte_timeout as u64,
                    self.app_config.streaming_idle_timeout as u64,
                )
            } else {
                // 故障转移关闭：不启用超时配置
                log::debug!(
                    "[{}] Failover disabled, timeout configs are bypassed",
                    self.tag
                );
                (0, 0, 0)
            };

        RequestForwarder::new(
            state.provider_router.clone(),
            non_streaming_timeout,
            state.status.clone(),
            state.current_providers.clone(),
            state.gemini_shadow.clone(),
            state.failover_manager.clone(),
            state.copilot_auth_state.clone(),
            state.codex_oauth_state.clone(),
            state.xai_oauth_state.clone(),
            self.current_provider_id.clone(),
            self.session_id.clone(),
            self.session_client_provided,
            first_byte_timeout,
            idle_timeout,
            self.rectifier_config.clone(),
            self.optimizer_config.clone(),
        )
        .stack_request(self.is_stack)
        .failover_chain(self.app_config.auto_failover_enabled)
        .route_revision(self.route_revision)
        .privacy_filter(self.privacy_filter_config.clone())
        .copilot_auto_sessions(state.copilot_auto_sessions.clone())
    }

    /// 获取 Provider 列表（用于故障转移）
    ///
    /// 返回在创建上下文时已选择的 providers，避免重复调用 select_providers()
    pub fn get_providers(&self) -> Vec<Provider> {
        self.providers.clone()
    }

    /// 计算请求延迟（毫秒）
    #[inline]
    pub fn latency_ms(&self) -> u64 {
        self.start_time.elapsed().as_millis() as u64
    }

    /// 获取流式超时配置
    ///
    /// 配置生效规则：
    /// - 故障转移开启：返回配置的值（0 表示禁用超时检查）
    /// - 故障转移关闭：返回 0（禁用超时检查）
    #[inline]
    pub fn streaming_timeout_config(&self) -> StreamingTimeoutConfig {
        if self.app_config.auto_failover_enabled {
            // 故障转移开启：使用配置的值（0 = 禁用超时）
            StreamingTimeoutConfig {
                first_byte_timeout: self.app_config.streaming_first_byte_timeout as u64,
                idle_timeout: self.app_config.streaming_idle_timeout as u64,
            }
        } else {
            // 故障转移关闭：禁用流式超时检查
            StreamingTimeoutConfig {
                first_byte_timeout: 0,
                idle_timeout: 0,
            }
        }
    }
}
