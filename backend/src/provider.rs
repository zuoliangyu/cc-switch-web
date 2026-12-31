use http::header::{HeaderValue, InvalidHeaderValue};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

use crate::provider_kind::ProviderKind;

/// 解析「参考成本倍率」：只接受 0–1000 的普通小数（不认科学计数法、NaN、inf、负号）
pub(crate) fn parse_billing_multiplier(raw: &str) -> Result<rust_decimal::Decimal, String> {
    let raw = raw.trim();
    let syntax_ok = !raw.is_empty() && raw.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    raw.parse::<rust_decimal::Decimal>()
        .ok()
        .filter(|v| {
            syntax_ok
                && *v >= rust_decimal::Decimal::ZERO
                && *v <= rust_decimal::Decimal::from(1000)
        })
        .ok_or_else(|| "Billing multiplier must be a decimal from 0 to 1000.".to_string())
}

/// 供应商的参考成本倍率；未设置或非法时为 1
pub(crate) fn billing_multiplier(provider: &Provider) -> rust_decimal::Decimal {
    provider
        .meta
        .as_ref()
        .and_then(|meta| meta.billing_multiplier.as_deref())
        .and_then(|raw| parse_billing_multiplier(raw).ok())
        .unwrap_or(rust_decimal::Decimal::ONE)
}

/// 这个供应商的请求怎么计价。请求发出时取一份：之后改了、删了供应商，不影响已经发出的。
#[derive(Debug, Clone, Copy)]
pub struct BillingRates {
    pub(crate) multiplier: rust_decimal::Decimal,
    pub(crate) peak: Option<crate::proxy::usage::peak_pricing::Schedule>,
}

impl From<rust_decimal::Decimal> for BillingRates {
    fn from(multiplier: rust_decimal::Decimal) -> Self {
        Self {
            multiplier,
            peak: None,
        }
    }
}

pub(crate) fn billing_rates(provider: &Provider) -> BillingRates {
    BillingRates {
        multiplier: billing_multiplier(provider),
        peak: crate::proxy::usage::peak_pricing::schedule_of(
            &provider.settings_config,
            provider.meta.as_ref().and_then(|meta| meta.peak_pricing),
        ),
    }
}

// SSOT 模式：不再写供应商副本文件

/// 供应商结构体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    #[serde(rename = "settingsConfig")]
    pub settings_config: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "websiteUrl")]
    pub website_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "createdAt")]
    pub created_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "sortIndex")]
    pub sort_index: Option<usize>,
    /// 备注信息
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// 供应商元数据（不写入 live 配置，仅存于本地数据库）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<ProviderMeta>,
    /// 图标名称（如 "openai", "anthropic"）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// 图标颜色（Hex 格式，如 "#00A67E"）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "iconColor")]
    pub icon_color: Option<String>,
    /// 是否加入故障转移队列
    #[serde(default)]
    #[serde(rename = "inFailoverQueue")]
    pub in_failover_queue: bool,
}

/// `category` 是否标着官方卡。这是唯一比较 `"official"` 的地方；各应用的
/// `is_official*` 在此之外还各有自己的认法。
pub fn is_official_category(category: Option<&str>) -> bool {
    category == Some("official")
}

impl Provider {
    pub fn has_official_category(&self) -> bool {
        is_official_category(self.category.as_deref())
    }

    /// 从现有ID创建供应商
    pub fn with_id(
        id: String,
        name: String,
        settings_config: Value,
        website_url: Option<String>,
    ) -> Self {
        Self {
            id,
            name,
            settings_config,
            website_url,
            category: None,
            created_at: None,
            sort_index: None,
            notes: None,
            meta: None,
            icon: None,
            icon_color: None,
            in_failover_queue: false,
        }
    }

    // ------------------------------------------------------------------
    // 托管账号识别 helpers（跟随上游 cc-switch 61e68d75）
    //
    // 用于：proxy takeover 写 Live config 时，针对 GitHub Copilot /
    // Codex OAuth 这类"托管账号"供应商（auth 不走 ANTHROPIC_AUTH_TOKEN，
    // 而走 OAuth 注入的 ANTHROPIC_API_KEY）采用不同的占位符注入策略，
    // 同时让出站 forwarder 能识别这类上游做 PROXY_MANAGED 兜底防护。
    // ------------------------------------------------------------------

    /// The stored OpenCode source format; only native declarations record one.
    pub fn opencode_config_format(&self) -> Option<OpenCodeConfigFormat> {
        self.meta.as_ref().and_then(|m| m.opencode_config_format)
    }

    fn claude_base_url_contains(&self, needle: &str) -> bool {
        self.settings_config
            .pointer("/env/ANTHROPIC_BASE_URL")
            .and_then(|value| value.as_str())
            .map(|base_url| base_url.contains(needle))
            .unwrap_or(false)
    }

    pub fn is_codex_oauth(&self) -> bool {
        ProviderKind::declared(self) == Some(ProviderKind::CodexOAuth)
    }

    /// 供应商级代理地址。官方供应商（如 Claude Code 官方登录）只走全局代理，
    /// 即使 meta 里残留了代理（同步、导入的旧数据）也不用；其余同 [`ProviderMeta::proxy_url`]。
    pub fn proxy_url(&self) -> Option<&str> {
        if self.category.as_deref() == Some("official") {
            return None;
        }
        self.meta.as_ref().and_then(ProviderMeta::proxy_url)
    }

    /// 旧版 Web 的结构化代理字段在重新编辑前依然有效。
    pub(crate) fn effective_proxy_url(&self) -> Option<String> {
        let meta = self.meta.as_ref()?;
        if self.category.as_deref() == Some("official") || meta.proxy_url.is_some() {
            return self.proxy_url().map(str::to_owned);
        }
        meta.proxy_config
            .as_ref()
            .filter(|c| c.enabled)
            .and_then(crate::proxy::http_client::build_proxy_url_from_config)
    }

    pub fn is_xai_oauth(&self) -> bool {
        ProviderKind::declared(self) == Some(ProviderKind::XaiOAuth)
    }

    pub fn is_github_copilot(&self) -> bool {
        ProviderKind::of(self) == Some(ProviderKind::GitHubCopilot)
    }

    /// 是否使用"托管账号"鉴权（GitHub Copilot / Codex OAuth），
    /// 这类供应商的真实 token 由代理在出站时通过 OAuth 注入到
    /// `Authorization` 头，不依赖 settings 里的 `ANTHROPIC_AUTH_TOKEN`。
    /// 第三方托管 OAuth（xai_oauth、github_copilot 等）：真实凭据由本地代理逐请求
    /// 注入，卡片本身无 key，存储的配置只是上游快照。`codex_oauth` 刻意排除——
    /// auth.json 中的官方 ChatGPT 登录就是它的凭据，`requires_openai_auth = true`
    /// 回退是其正确形态（上游 c88b00fa）。
    pub fn uses_proxy_injected_oauth(&self) -> bool {
        self.is_xai_oauth() || self.is_github_copilot()
    }

    pub fn uses_managed_account_auth(&self) -> bool {
        self.is_github_copilot()
            || self.is_codex_oauth()
            || self.is_xai_oauth()
            || self.claude_base_url_contains("chatgpt.com/backend-api/codex")
    }

    /// Resolve `(base_url, api_key)` for usage queries (native balance /
    /// coding-plan and the JS-script `{{apiKey}}`/`{{baseUrl}}` fallback)
    /// from the stored provider config.
    ///
    /// Each app persists credentials in a different shape, so callers must pass
    /// the owning app type. This mirrors the frontend `getProviderCredentials`
    /// in `UsageScriptModal.tsx`.
    pub fn resolve_usage_credentials(
        &self,
        app_type: &crate::app_config::AppType,
    ) -> (String, String) {
        use crate::app_config::AppType;

        let settings = &self.settings_config;
        let str_at =
            |value: Option<&Value>| value.and_then(|v| v.as_str()).unwrap_or("").to_string();

        // First present, non-empty string among `keys`, mirroring the frontend's
        // `a || b || c` — JS `||` skips empty strings, and presets seed fields like
        // `ANTHROPIC_AUTH_TOKEN` as present-but-empty placeholders, so a plain
        // `.get().or_else()` chain (which only skips *absent* keys) would stop short.
        fn first_non_empty(env: Option<&Value>, keys: &[&str]) -> String {
            let Some(env) = env else {
                return String::new();
            };
            for key in keys {
                if let Some(s) = env.get(key).and_then(|v| v.as_str()) {
                    if !s.is_empty() {
                        return s.to_string();
                    }
                }
            }
            String::new()
        }

        let (base_url, api_key) = match app_type {
            AppType::Qoder => {
                let key = str_at(settings.get("apiKey"));
                let key = crate::qoder_config::resolve_credential(&key);
                (str_at(settings.get("baseUrl")), key)
            }
            // Codex keeps its key in `auth.OPENAI_API_KEY` and its base URL
            // inside a TOML `config` string, not in an `env` map.
            AppType::Codex => {
                let auth = settings.get("auth");
                let config_text = settings.get("config").and_then(|v| v.as_str());
                let api_key = crate::codex_config::extract_codex_api_key(auth, config_text)
                    .unwrap_or_default();
                let base_url = config_text
                    .and_then(crate::codex_config::extract_codex_base_url)
                    .unwrap_or_default();
                (base_url, api_key)
            }
            // Gemini uses Google-specific env keys (with a legacy GOOGLE_API_KEY fallback).
            AppType::Gemini => {
                let env = settings.get("env");
                let base_url = str_at(env.and_then(|e| e.get("GOOGLE_GEMINI_BASE_URL")));
                let api_key = first_non_empty(env, &["GEMINI_API_KEY", "GOOGLE_API_KEY"]);
                (base_url, api_key)
            }
            // GrokBuild 的 base_url 与 api_key 必须各自解析：extract_credentials 在
            // 凭据缺失时整个 Option 变 None，一并 unwrap_or_default 会把明明写在
            // 配置里的 base_url 也清成空串。凭据缺失是常态（env_key 指向的变量在
            // GUI 进程里读不到），端点不该被连坐——否则用量脚本的 {{baseUrl}} 变成
            // 相对路径、余额查询只报「API key is empty」掩盖真因。
            // 与上面 Codex 分支的写法保持一致。
            AppType::GrokBuild => {
                let config_text = settings.get("config").and_then(Value::as_str);
                let base_url = config_text
                    .and_then(crate::grok_config::extract_base_url)
                    .unwrap_or_default();
                let api_key = config_text
                    .and_then(crate::grok_config::extract_credentials)
                    .map(|(_, api_key)| api_key)
                    .unwrap_or_default();
                (base_url, api_key)
            }
            // Copilot CLI 自带模型卡：provider 节点（旧版环境变量形状兜底）。
            AppType::Copilot => {
                let converted = crate::copilot_config::convert_legacy_settings(settings);
                let provider = converted.as_ref().unwrap_or(settings).get("provider");
                (
                    str_at(provider.and_then(|p| p.get("baseUrl"))),
                    first_non_empty(provider, &["apiKey", "bearerToken"]),
                )
            }
            // Hermes (config.yaml) flattens credentials at the top level, snake_case.
            AppType::Hermes => (
                str_at(settings.get("base_url")),
                str_at(settings.get("api_key")),
            ),
            // OpenClaw (openclaw.json) flattens credentials at the top level, camelCase.
            AppType::OpenClaw => (
                str_at(settings.get("baseUrl")),
                str_at(settings.get("apiKey")),
            ),
            // Pi custom providers use the native models.json field names. Pi expands
            // `$NAME` references in `apiKey`, so resolve them before sending (#8822).
            AppType::Pi => (
                crate::pi_config::provider_base_url(settings).unwrap_or_default(),
                crate::pi_config::resolve_usage_api_key(&str_at(settings.get("apiKey"))),
            ),
            // DeepSeek Harness providers keep credentials under `options` (OpenAI SDK shape).
            AppType::Dsh => (
                str_at(settings.pointer("/options/baseURL")),
                str_at(settings.pointer("/options/apiKey")),
            ),
            // Oh My Pi custom providers use the models.yml field names. omp reads `apiKey` as
            // an environment variable name first, so resolve it before sending.
            AppType::Omp => (
                crate::omp_config::provider_base_url(settings).unwrap_or_default(),
                crate::omp_config::resolve_usage_api_key(&str_at(settings.get("apiKey"))),
            ),
            // Step Code reads models.json like Pi, including `$NAME` references.
            AppType::StepCode => (
                crate::stepcode_config::provider_base_url(settings).unwrap_or_default(),
                crate::pi_config::resolve_usage_api_key(&str_at(settings.get("apiKey"))),
            ),
            // Antigravity cards use Gemini's env keys.
            AppType::Agy => {
                let env = settings.get("env");
                let base_url = str_at(env.and_then(|e| e.get("GOOGLE_GEMINI_BASE_URL")));
                let api_key = first_non_empty(env, &["GEMINI_API_KEY", "GOOGLE_API_KEY"]);
                (base_url, api_key)
            }
            // Kimi Code (config.toml) keeps the provider table under `provider`.
            AppType::Kimi => (
                str_at(settings.pointer("/provider/base_url")),
                str_at(settings.pointer("/provider/api_key")),
            ),
            // WorkBuddy models.json: shared `url` / `apiKey`, or per-model overrides.
            AppType::WorkBuddy => {
                let first_model = settings
                    .get("models")
                    .and_then(Value::as_array)
                    .and_then(|models| models.first());
                let pick = |field: &str| {
                    let shared = str_at(settings.get(field));
                    if shared.is_empty() {
                        str_at(first_model.and_then(|model| model.get(field)))
                    } else {
                        shared
                    }
                };
                let url = pick("url");
                let base_url = url
                    .trim_end_matches('/')
                    .strip_suffix("/chat/completions")
                    .map(str::to_string)
                    .unwrap_or(url);
                (base_url, pick("apiKey"))
            }
            // CodeBuddy models.json entries keep the full chat/completions endpoint in
            // `url`; usage scripts expect the API base, same trim as WorkBuddy.
            AppType::Codebuddy => {
                let url = str_at(settings.get("url"));
                let base_url = url
                    .trim_end_matches('/')
                    .strip_suffix("/chat/completions")
                    .map(str::to_string)
                    .unwrap_or(url);
                (base_url, str_at(settings.get("apiKey")))
            }
            // OpenCode (OMO) nests credentials under `options` (the SDK options object).
            // ZCode nests credentials under `options` (baseURL/apiKey), same as OpenCode.
            AppType::OpenCode | AppType::Mcode | AppType::ZCode => {
                let options = settings.get("options");
                (
                    str_at(options.and_then(|o| o.get("baseURL"))),
                    str_at(options.and_then(|o| o.get("apiKey"))),
                )
            }
            // Claude and Claude Desktop both use the Anthropic-style env map, keeping
            // the OpenRouter/Google key fallbacks the JS-script path relies on.
            // Listed explicitly (not `_`) so a new AppType fails to compile here.
            AppType::Claude | AppType::ClaudeDesktop => {
                let env = settings.get("env");
                let base_url = str_at(env.and_then(|e| e.get("ANTHROPIC_BASE_URL")));
                let api_key = first_non_empty(
                    env,
                    &[
                        "ANTHROPIC_AUTH_TOKEN",
                        "ANTHROPIC_API_KEY",
                        "OPENROUTER_API_KEY",
                        "GOOGLE_API_KEY",
                    ],
                );
                (base_url, api_key)
            }
        };

        // Normalize like the JS-script path (extract_base_url_from_provider) so a
        // future delegation from services/provider/usage.rs is behavior-preserving
        // and `{{baseUrl}}/path` concatenation never produces a double slash.
        (base_url.trim_end_matches('/').to_string(), api_key)
    }
}

/// 供应商管理器
// 仅作为旧版 config.json（MultiAppConfig）的反序列化结构；Web 的 JSON→SQLite 迁移只在测试中读取字段
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderManager {
    pub providers: IndexMap<String, Provider>,
    pub current: String,
}

/// 用量查询脚本配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageScript {
    pub enabled: bool,
    pub language: String,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
    /// 用量查询专用的 API Key（通用模板使用）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
    /// 用量查询专用的 Base URL（通用和 NewAPI 模板使用）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "baseUrl")]
    pub base_url: Option<String>,
    /// 访问令牌（用于需要登录的接口，NewAPI 模板使用；MiniMax 按量余额存 Admin Key）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "accessToken")]
    pub access_token: Option<String>,
    /// 用户ID（用于需要用户标识的接口，NewAPI 模板使用）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "userId")]
    pub user_id: Option<String>,
    /// 模板类型（用于后端判断验证规则）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "templateType")]
    pub template_type: Option<String>,
    /// Coding Plan 供应商标识（前端 UI 使用）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "codingPlanProvider")]
    pub coding_plan_provider: Option<String>,
    /// 自动查询间隔（单位：分钟，0 表示禁用自动查询）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "autoQueryInterval")]
    pub auto_query_interval: Option<u64>,
}

/// 档名能确定周期时沿用默认规则；来源可以提供真实周期，或标明档名是推断的。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PaceWindow {
    #[default]
    ByTier,
    Unknown,
    Seconds(u64),
}

impl PaceWindow {
    pub fn is_by_tier(&self) -> bool {
        *self == Self::ByTier
    }
}

/// `remaining` 不是余额时，说明它是什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemainingKind {
    /// 这个 API Key 自己的剩余上限，和账户余额无关
    KeyLimit,
}

/// 用量数据
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageData {
    #[serde(
        rename = "paceWindow",
        default,
        skip_serializing_if = "PaceWindow::is_by_tier"
    )]
    pub pace_window: PaceWindow,
    #[serde(
        rename = "remainingKind",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remaining_kind: Option<RemainingKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "planName")]
    pub plan_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "isValid")]
    pub is_valid: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "invalidMessage")]
    pub invalid_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// 用量查询结果（支持多套餐）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Vec<UsageData>>, // 支持返回多个套餐
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 供应商单独的模型测试配置
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderTestConfig {
    /// 是否启用单独配置（false 时使用全局配置）
    #[serde(default)]
    pub enabled: bool,
    /// 测试用的模型名称（覆盖全局配置）
    #[serde(rename = "testModel", skip_serializing_if = "Option::is_none")]
    pub test_model: Option<String>,
    /// 超时时间（秒）
    #[serde(rename = "timeoutSecs", skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// 测试提示词
    #[serde(rename = "testPrompt", skip_serializing_if = "Option::is_none")]
    pub test_prompt: Option<String>,
    /// 降级阈值（毫秒）
    #[serde(
        rename = "degradedThresholdMs",
        skip_serializing_if = "Option::is_none"
    )]
    pub degraded_threshold_ms: Option<u64>,
    /// 最大重试次数
    #[serde(rename = "maxRetries", skip_serializing_if = "Option::is_none")]
    pub max_retries: Option<u32>,
}

/// 供应商单独的代理配置
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderProxyConfig {
    /// 是否启用单独配置（false 时使用全局/系统代理）
    #[serde(default)]
    pub enabled: bool,
    /// 代理类型：http, https, socks5
    #[serde(rename = "proxyType", skip_serializing_if = "Option::is_none")]
    pub proxy_type: Option<String>,
    /// 代理主机
    #[serde(rename = "proxyHost", skip_serializing_if = "Option::is_none")]
    pub proxy_host: Option<String>,
    /// 代理端口
    #[serde(rename = "proxyPort", skip_serializing_if = "Option::is_none")]
    pub proxy_port: Option<u16>,
    /// 代理用户名（可选）
    #[serde(rename = "proxyUsername", skip_serializing_if = "Option::is_none")]
    pub proxy_username: Option<String>,
    /// 代理密码（可选）
    #[serde(rename = "proxyPassword", skip_serializing_if = "Option::is_none")]
    pub proxy_password: Option<String>,
}

/// 认证绑定来源
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AuthBindingSource {
    /// 从 provider 自身配置读取认证信息（默认）
    #[default]
    ProviderConfig,
    /// 使用托管账号认证（如 GitHub Copilot OAuth）
    ManagedAccount,
}

/// 通用认证绑定
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuthBinding {
    /// 认证来源
    #[serde(default)]
    pub source: AuthBindingSource,
    /// 托管认证供应商标识（如 github_copilot）
    #[serde(rename = "authProvider", skip_serializing_if = "Option::is_none")]
    pub auth_provider: Option<String>,
    /// 托管账号 ID；为空表示跟随该认证供应商的默认账号
    #[serde(rename = "accountId", skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// Claude Desktop 3P 写入模式。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ClaudeDesktopMode {
    Direct,
    Proxy,
}

/// Claude Desktop 本地路由模式下暴露给 Desktop 的安全模型路由。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeDesktopModelRoute {
    /// 真实上游模型名，只保存在 CC Switch 内部，不写入 Claude Desktop profile。
    pub model: String,
    /// Claude Desktop 模型菜单显示名；写入 profile 的 `labelOverride`。
    #[serde(rename = "labelOverride", skip_serializing_if = "Option::is_none")]
    pub label_override: Option<String>,
    /// Claude Desktop 3P 识别的 1M 上下文能力标记。
    #[serde(rename = "supports1m", skip_serializing_if = "Option::is_none")]
    pub supports_1m: Option<bool>,
}

/// Codex Copilot protocol selection; independent of legacy `apiFormat` metadata.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CodexCopilotApiFormat {
    #[default]
    Auto,
    OpenaiResponses,
    OpenaiChat,
}

impl CodexCopilotApiFormat {
    /// Read the stored selection. The meta field stays a plain string so a value
    /// written by a newer version survives sync round-trips here instead of
    /// failing the whole `ProviderMeta` parse; unknown values fall back to auto.
    pub fn from_meta(meta: Option<&ProviderMeta>) -> Self {
        match meta.and_then(|meta| meta.codex_copilot_api_format.as_deref()) {
            Some("openai_responses") => Self::OpenaiResponses,
            Some("openai_chat") => Self::OpenaiChat,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct CodexChatReasoningConfig {
    #[serde(rename = "supportsThinking", skip_serializing_if = "Option::is_none")]
    pub supports_thinking: Option<bool>,
    #[serde(rename = "supportsEffort", skip_serializing_if = "Option::is_none")]
    pub supports_effort: Option<bool>,
    #[serde(rename = "thinkingParam", skip_serializing_if = "Option::is_none")]
    pub thinking_param: Option<String>,
    #[serde(rename = "effortParam", skip_serializing_if = "Option::is_none")]
    pub effort_param: Option<String>,
    #[serde(rename = "effortValueMode", skip_serializing_if = "Option::is_none")]
    pub effort_value_mode: Option<String>,
    #[serde(rename = "outputFormat", skip_serializing_if = "Option::is_none")]
    pub output_format: Option<String>,
    /// 运行时逐模型合法 effort 档位，仅由代理解析填充，不持久化到 Provider meta。
    #[serde(skip)]
    pub effort_levels: Option<Vec<String>>,
}

/// 协议转换后应用到本地代理上游请求的覆盖项。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LocalProxyRequestOverrides {
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub headers: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<serde_json::Value>,
}

/// 供应商元数据
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderMeta {
    /// 自定义端点列表（按 URL 去重存储）
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub custom_endpoints: HashMap<String, crate::settings::CustomEndpoint>,
    /// 是否在写入 live 时应用通用配置片段
    #[serde(
        rename = "commonConfigEnabled",
        skip_serializing_if = "Option::is_none"
    )]
    pub common_config_enabled: Option<bool>,
    /// Claude Desktop 3P 写入模式：direct（直连）或 proxy（本地路由网关）
    #[serde(rename = "claudeDesktopMode", skip_serializing_if = "Option::is_none")]
    pub claude_desktop_mode: Option<ClaudeDesktopMode>,
    /// Claude Desktop proxy 模式的模型路由映射：Claude-safe route -> upstream model。
    #[serde(
        default,
        rename = "claudeDesktopModelRoutes",
        skip_serializing_if = "HashMap::is_empty"
    )]
    pub claude_desktop_model_routes: HashMap<String, ClaudeDesktopModelRoute>,
    /// 用量查询脚本配置
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_script: Option<UsageScript>,
    /// 请求地址管理：测速后自动选择最佳端点
    #[serde(rename = "endpointAutoSelect", skip_serializing_if = "Option::is_none")]
    pub endpoint_auto_select: Option<bool>,
    /// 预设识别 key，用于识别 Google 官方、PackyCode 等特殊供应商（Web 不展示推广文案）
    #[serde(
        rename = "partnerPromotionKey",
        skip_serializing_if = "Option::is_none"
    )]
    pub partner_promotion_key: Option<String>,
    /// 参考成本倍率（显式开启）：经代理路由的用量按此倍率记成本。旧的 costMultiplier 不参与计价
    #[serde(rename = "billingMultiplier", skip_serializing_if = "Option::is_none")]
    pub billing_multiplier: Option<String>,
    /// DeepSeek 峰谷计价的开关；`None` = 没动过，按地址决定（`KNOWN_PROVIDERS`）
    #[serde(rename = "peakPricing", skip_serializing_if = "Option::is_none")]
    pub peak_pricing: Option<bool>,
    /// 成本倍数（用于计算实际成本）
    #[serde(rename = "costMultiplier", skip_serializing_if = "Option::is_none")]
    pub cost_multiplier: Option<String>,
    /// 计费模式来源（response/request）
    #[serde(rename = "pricingModelSource", skip_serializing_if = "Option::is_none")]
    pub pricing_model_source: Option<String>,
    /// 每日消费限额（USD）
    #[serde(rename = "limitDailyUsd", skip_serializing_if = "Option::is_none")]
    pub limit_daily_usd: Option<String>,
    /// 每月消费限额（USD）
    #[serde(rename = "limitMonthlyUsd", skip_serializing_if = "Option::is_none")]
    pub limit_monthly_usd: Option<String>,
    /// 供应商单独的模型测试配置
    #[serde(rename = "testConfig", skip_serializing_if = "Option::is_none")]
    pub test_config: Option<ProviderTestConfig>,
    /// 供应商单独的代理配置
    #[serde(rename = "proxyConfig", skip_serializing_if = "Option::is_none")]
    pub proxy_config: Option<ProviderProxyConfig>,
    /// API 格式（Claude / Codex 供应商使用，跟随上游 cc-switch 1c82b8a3）
    /// - "anthropic": 原生 Anthropic Messages API，直接透传
    /// - "openai_chat": OpenAI Chat Completions 格式，需要转换
    /// - "openai_responses": OpenAI Responses API 格式，需要转换
    /// - "gemini_native": Gemini Native generateContent 格式，需要转换
    #[serde(rename = "apiFormat", skip_serializing_if = "Option::is_none")]
    pub api_format: Option<String>,
    /// Codex Copilot only: absent or auto prefers advertised Responses, then Chat.
    /// Legacy `apiFormat` does not imply an explicit Copilot protocol override.
    #[serde(
        rename = "codexCopilotApiFormat",
        skip_serializing_if = "Option::is_none"
    )]
    pub codex_copilot_api_format: Option<String>,
    /// 通用认证绑定（provider_config / managed_account）
    ///
    /// 新代码应只写入该字段；githubAccountId 仅保留兼容读取。
    #[serde(rename = "authBinding", skip_serializing_if = "Option::is_none")]
    pub auth_binding: Option<AuthBinding>,
    /// Claude 认证字段名（"ANTHROPIC_AUTH_TOKEN" 或 "ANTHROPIC_API_KEY"）
    #[serde(rename = "apiKeyField", skip_serializing_if = "Option::is_none")]
    pub api_key_field: Option<String>,
    /// 是否将 base_url 视为完整 API 端点（不拼接 endpoint 路径）
    #[serde(rename = "isFullUrl", skip_serializing_if = "Option::is_none")]
    pub is_full_url: Option<bool>,
    /// Prompt cache key for OpenAI-compatible endpoints.
    /// When set, injected into converted requests to improve cache hit rate.
    /// If not set, provider ID is used automatically during format conversion.
    #[serde(rename = "promptCacheKey", skip_serializing_if = "Option::is_none")]
    pub prompt_cache_key: Option<String>,
    #[serde(rename = "promptCacheRouting", skip_serializing_if = "Option::is_none")]
    pub prompt_cache_routing: Option<String>,
    #[serde(rename = "codexChatReasoning", skip_serializing_if = "Option::is_none")]
    pub codex_chat_reasoning: Option<CodexChatReasoningConfig>,
    /// Claude 路由经 OpenAI Chat / Responses 转发时怎么发思考档位。
    /// 缺省 = 自动（见 `proxy::providers::claude_reasoning`）；"off"（不发）/
    /// "passthrough"（原样发）为用户覆盖，其余值按缺省处理。
    #[serde(
        rename = "claudeReasoningEffort",
        skip_serializing_if = "Option::is_none"
    )]
    pub claude_reasoning_effort: Option<String>,
    /// 本地代理转发使用的自定义 User-Agent。
    #[serde(rename = "customUserAgent", skip_serializing_if = "Option::is_none")]
    pub custom_user_agent: Option<String>,
    /// 供应商级出站代理（http/https/socks5/socks5h URL）。
    /// 只在未启用全局代理时生效；全局代理优先。
    #[serde(rename = "proxyUrl", skip_serializing_if = "Option::is_none")]
    pub proxy_url: Option<String>,
    /// 协议转换后应用到上游请求的本地代理覆盖项。
    #[serde(
        rename = "localProxyRequestOverrides",
        skip_serializing_if = "Option::is_none"
    )]
    pub local_proxy_request_overrides: Option<LocalProxyRequestOverrides>,
    /// 本地路由发给上游时用不用流式（#10139、#8884）。缺省 = 跟随客户端；
    /// "stream" 一律流式、"nonStream" 一律非流式，返回时由代理还原成客户端要的形态
    /// （见 `proxy::upstream_stream_mode`）。其余值按缺省处理，留给同步往返。
    #[serde(rename = "upstreamStreamMode", skip_serializing_if = "Option::is_none")]
    pub upstream_stream_mode: Option<String>,
    /// Codex → Anthropic bridge 的供应商级输出上限。
    #[serde(rename = "maxOutputTokens", skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    /// 是否为 Codex → Anthropic 请求模拟 Claude Code 指纹。
    #[serde(
        rename = "impersonateClaudeCode",
        skip_serializing_if = "Option::is_none"
    )]
    pub impersonate_claude_code: Option<bool>,
    /// 累加模式应用中，该 provider 是否已写入 live config。
    /// `None` 表示旧数据/未知状态，`Some(false)` 表示明确仅存在于数据库中。
    #[serde(rename = "liveConfigManaged", skip_serializing_if = "Option::is_none")]
    pub live_config_managed: Option<bool>,
    /// Source format for OpenCode entries whose fields alone are ambiguous
    /// (for example, a native V2 built-in provider containing only models).
    #[serde(
        rename = "opencodeConfigFormat",
        skip_serializing_if = "Option::is_none"
    )]
    pub opencode_config_format: Option<OpenCodeConfigFormat>,
    /// 供应商类型标识（用于特殊供应商检测）
    /// - "github_copilot": GitHub Copilot 供应商
    #[serde(rename = "providerType", skip_serializing_if = "Option::is_none")]
    pub provider_type: Option<String>,
    /// GitHub Copilot 关联账号 ID（仅 github_copilot 供应商使用）
    /// 用于多账号支持，关联到特定的 GitHub 账号
    #[serde(rename = "githubAccountId", skip_serializing_if = "Option::is_none")]
    pub github_account_id: Option<String>,
    /// Grok Build 官方卡可选联动的 Grok Build Desktop 账号 ID
    #[serde(
        rename = "grokDesktopAccountId",
        skip_serializing_if = "Option::is_none"
    )]
    pub grok_desktop_account_id: Option<String>,
    /// Grok Build 第三方卡：切换时把地址和 Key 也写进 Grok Build Desktop（默认不写）
    #[serde(rename = "grokDesktopSync", skip_serializing_if = "Option::is_none")]
    pub grok_desktop_sync: Option<bool>,
    /// 聚合模式发布的 Claude 模型；None 跟随模型映射，空列表表示不发布。
    #[serde(rename = "stackModels", skip_serializing_if = "Option::is_none")]
    pub stack_models: Option<Vec<ClaudeStackModel>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeStackModel {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub one_m: bool,
}

/// 解析 Provider 级自定义 User-Agent；空白视为未设置，非法 header 交由调用方静默忽略。
pub fn parse_custom_user_agent(
    raw: Option<&str>,
) -> Result<Option<HeaderValue>, InvalidHeaderValue> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => HeaderValue::from_str(value).map(Some),
        None => Ok(None),
    }
}

impl ProviderMeta {
    pub fn custom_user_agent_header(&self) -> Result<Option<HeaderValue>, InvalidHeaderValue> {
        parse_custom_user_agent(self.custom_user_agent.as_deref())
    }

    /// 供应商级代理地址，未设置或纯空白时为 None。
    pub fn proxy_url(&self) -> Option<&str> {
        self.proxy_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// 解析指定托管认证供应商绑定的账号 ID。
    ///
    /// 新版优先读取 authBinding，旧版继续兼容 githubAccountId。
    pub fn managed_account_id_for(&self, auth_provider: &str) -> Option<String> {
        if let Some(binding) = self.auth_binding.as_ref() {
            if binding.source == AuthBindingSource::ManagedAccount
                && binding.auth_provider.as_deref() == Some(auth_provider)
            {
                return binding.account_id.clone();
            }
        }

        if auth_provider == "github_copilot" {
            return self.github_account_id.clone();
        }
        if auth_provider == "grokbuild_desktop_account" {
            return self.grok_desktop_account_id.clone();
        }

        None
    }
}

impl ProviderManager {
    /// 获取所有供应商
    #[cfg(test)]
    pub fn get_all_providers(&self) -> &IndexMap<String, Provider> {
        &self.providers
    }
}

// ============================================================================
// 统一供应商（Universal Provider）- 跨应用共享配置
// ============================================================================

/// 统一供应商的应用启用状态
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UniversalProviderApps {
    #[serde(default)]
    pub claude: bool,
    #[serde(default)]
    pub codex: bool,
    #[serde(default)]
    pub gemini: bool,
}

/// Claude 模型配置
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClaudeModelConfig {
    /// 主模型
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Haiku 默认模型
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "haikuModel")]
    pub haiku_model: Option<String>,
    /// Sonnet 默认模型
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "sonnetModel")]
    pub sonnet_model: Option<String>,
    /// Opus 默认模型
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "opusModel")]
    pub opus_model: Option<String>,
}

/// Codex 模型配置
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CodexModelConfig {
    /// 模型名称
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 推理强度
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "reasoningEffort")]
    pub reasoning_effort: Option<String>,
}

/// Gemini 模型配置
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GeminiModelConfig {
    /// 模型名称
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// 各应用的模型配置
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UniversalProviderModels {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude: Option<ClaudeModelConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex: Option<CodexModelConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gemini: Option<GeminiModelConfig>,
}

/// 统一供应商（跨应用共享配置）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniversalProvider {
    /// 唯一标识
    pub id: String,
    /// 供应商名称
    pub name: String,
    /// 供应商类型（如 "newapi", "custom"）
    #[serde(rename = "providerType")]
    pub provider_type: String,
    /// 应用启用状态
    pub apps: UniversalProviderApps,
    /// API 基础地址
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    /// API 密钥
    #[serde(rename = "apiKey")]
    pub api_key: String,
    /// 各应用的模型配置
    #[serde(default)]
    pub models: UniversalProviderModels,
    /// 网站链接
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "websiteUrl")]
    pub website_url: Option<String>,
    /// 备注信息
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// 图标名称
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// 图标颜色
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "iconColor")]
    pub icon_color: Option<String>,
    /// 元数据
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<ProviderMeta>,
    /// 创建时间戳
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "createdAt")]
    pub created_at: Option<i64>,
    /// 排序索引
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "sortIndex")]
    pub sort_index: Option<usize>,
}

// 统一供应商没填模型时的默认型号，与前端 `UniversalProviderFormModal` 的占位和预览保持一致
const UNIVERSAL_DEFAULT_CLAUDE_MODEL: &str = "claude-sonnet-5-5";
const UNIVERSAL_DEFAULT_CLAUDE_HAIKU_MODEL: &str = "claude-haiku-5-5";
const UNIVERSAL_DEFAULT_CLAUDE_OPUS_MODEL: &str = "claude-opus-5-5";
const UNIVERSAL_DEFAULT_CODEX_MODEL: &str = "gpt-6.2-sol";
const UNIVERSAL_DEFAULT_CODEX_EFFORT: &str = "high";
const UNIVERSAL_DEFAULT_GEMINI_MODEL: &str = "gemini-4-hydrogen";

/// 表单清空输入框后存的是空字符串，与没填同等对待
fn filled(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

impl UniversalProvider {
    /// 创建新的统一供应商
    #[cfg(test)]
    pub fn new(
        id: String,
        name: String,
        provider_type: String,
        base_url: String,
        api_key: String,
    ) -> Self {
        Self {
            id,
            name,
            provider_type,
            apps: UniversalProviderApps::default(),
            base_url,
            api_key,
            models: UniversalProviderModels::default(),
            website_url: None,
            notes: None,
            icon: None,
            icon_color: None,
            meta: None,
            created_at: Some(chrono::Utc::now().timestamp_millis()),
            sort_index: None,
        }
    }

    /// 生成 Claude 供应商配置
    pub fn to_claude_provider(&self) -> Option<Provider> {
        if !self.apps.claude {
            return None;
        }

        let models = self.models.claude.as_ref();
        let main = models.and_then(|m| filled(&m.model));
        let model = main.unwrap_or(UNIVERSAL_DEFAULT_CLAUDE_MODEL);
        // 各档没填时跟主模型走，主模型也没填才用本档默认
        let haiku = models
            .and_then(|m| filled(&m.haiku_model))
            .or(main)
            .unwrap_or(UNIVERSAL_DEFAULT_CLAUDE_HAIKU_MODEL);
        let sonnet = models
            .and_then(|m| filled(&m.sonnet_model))
            .unwrap_or(model);
        let opus = models
            .and_then(|m| filled(&m.opus_model))
            .or(main)
            .unwrap_or(UNIVERSAL_DEFAULT_CLAUDE_OPUS_MODEL);

        let settings_config = serde_json::json!({
            "env": {
                "ANTHROPIC_BASE_URL": self.base_url,
                "ANTHROPIC_AUTH_TOKEN": self.api_key,
                "ANTHROPIC_MODEL": model,
                "ANTHROPIC_DEFAULT_HAIKU_MODEL": haiku,
                "ANTHROPIC_DEFAULT_SONNET_MODEL": sonnet,
                "ANTHROPIC_DEFAULT_OPUS_MODEL": opus,
            }
        });

        Some(Provider {
            id: format!("universal-claude-{}", self.id),
            name: self.name.clone(),
            settings_config,
            website_url: self.website_url.clone(),
            category: Some("aggregator".to_string()),
            created_at: self.created_at,
            sort_index: self.sort_index,
            notes: self.notes.clone(),
            meta: self.meta.clone(),
            icon: self.icon.clone(),
            icon_color: self.icon_color.clone(),
            in_failover_queue: false,
        })
    }

    /// 生成 Codex 供应商配置
    pub fn to_codex_provider(&self) -> Option<Provider> {
        if !self.apps.codex {
            return None;
        }

        let models = self.models.codex.as_ref();
        let model = models
            .and_then(|m| filled(&m.model))
            .unwrap_or(UNIVERSAL_DEFAULT_CODEX_MODEL);
        let reasoning_effort = models
            .and_then(|m| filled(&m.reasoning_effort))
            .unwrap_or(UNIVERSAL_DEFAULT_CODEX_EFFORT);

        // Codex/OpenAI 的 base_url 既可能是纯 origin（需要补 /v1），也可能包含自定义前缀（不应强行补版本）
        let base_trimmed = self.base_url.trim_end_matches('/');
        let origin_only = match base_trimmed.split_once("://") {
            Some((_scheme, rest)) => !rest.contains('/'),
            None => !base_trimmed.contains('/'),
        };
        let codex_base_url = if base_trimmed.ends_with("/v1") {
            base_trimmed.to_string()
        } else if origin_only {
            format!("{base_trimmed}/v1")
        } else {
            base_trimmed.to_string()
        };

        // 生成 Codex 的 config.toml 内容
        let config_toml = format!(
            r#"model_provider = "newapi"
model = "{model}"
model_reasoning_effort = "{reasoning_effort}"

[model_providers.newapi]
name = "NewAPI"
base_url = "{codex_base_url}"
wire_api = "responses"
requires_openai_auth = true"#
        );

        let settings_config = serde_json::json!({
            "auth": {
                "OPENAI_API_KEY": self.api_key
            },
            "config": config_toml
        });

        Some(Provider {
            id: format!("universal-codex-{}", self.id),
            name: self.name.clone(),
            settings_config,
            website_url: self.website_url.clone(),
            category: Some("aggregator".to_string()),
            created_at: self.created_at,
            sort_index: self.sort_index,
            notes: self.notes.clone(),
            meta: self.meta.clone(),
            icon: self.icon.clone(),
            icon_color: self.icon_color.clone(),
            in_failover_queue: false,
        })
    }

    /// 生成 Gemini 供应商配置
    pub fn to_gemini_provider(&self) -> Option<Provider> {
        if !self.apps.gemini {
            return None;
        }

        let models = self.models.gemini.as_ref();
        let model = models
            .and_then(|m| filled(&m.model))
            .unwrap_or(UNIVERSAL_DEFAULT_GEMINI_MODEL);

        let settings_config = serde_json::json!({
            "env": {
                "GOOGLE_GEMINI_BASE_URL": self.base_url,
                "GEMINI_API_KEY": self.api_key,
                "GEMINI_MODEL": model,
            }
        });

        Some(Provider {
            id: format!("universal-gemini-{}", self.id),
            name: self.name.clone(),
            settings_config,
            website_url: self.website_url.clone(),
            category: Some("aggregator".to_string()),
            created_at: self.created_at,
            sort_index: self.sort_index,
            notes: self.notes.clone(),
            meta: self.meta.clone(),
            icon: self.icon.clone(),
            icon_color: self.icon_color.clone(),
            in_failover_queue: false,
        })
    }
}

// ============================================================================
// OpenCode 供应商配置结构
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenCodeConfigFormat {
    V1,
    V2,
}

/// OpenCode 供应商的 settings_config 结构
///
/// OpenCode 使用 AI SDK 包名来指定供应商类型，与其他应用的配置格式不同。
/// 配置示例：
/// ```json
/// {
///   "npm": "@ai-sdk/openai-compatible",
///   "options": { "baseURL": "https://api.example.com/v1", "apiKey": "sk-xxx" },
///   "models": { "gpt-4o": { "name": "GPT-4o" } }
/// }
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenCodeProviderConfig {
    /// AI SDK 包名，如 "@ai-sdk/openai-compatible", "@ai-sdk/anthropic"
    /// 内置供应商可以省略，沿用 OpenCode 的包和模型定义。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub npm: String,

    /// 供应商名称（可选，用于显示）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// 供应商选项（API 密钥、基础 URL 等）
    #[serde(default)]
    pub options: OpenCodeProviderOptions,

    /// 模型定义映射
    #[serde(default)]
    pub models: HashMap<String, OpenCodeModel>,
}

impl Default for OpenCodeProviderConfig {
    fn default() -> Self {
        Self {
            npm: "@ai-sdk/openai-compatible".to_string(),
            name: None,
            options: OpenCodeProviderOptions::default(),
            models: HashMap::new(),
        }
    }
}

/// OpenCode 供应商选项
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OpenCodeProviderOptions {
    /// API 基础 URL
    #[serde(rename = "baseURL", skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,

    /// API 密钥（支持环境变量引用，如 "{env:API_KEY}"）
    #[serde(rename = "apiKey", skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,

    /// 自定义请求头
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<HashMap<String, String>>,

    /// 额外选项（timeout, setCacheKey 等）
    /// 使用 flatten 捕获所有未明确定义的字段
    #[serde(flatten, default, skip_serializing_if = "HashMap::is_empty")]
    pub extra: HashMap<String, Value>,
}

/// OpenCode 模型定义
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenCodeModel {
    /// 模型显示名称
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,

    /// 模型限制（上下文和输出 token 数）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<OpenCodeModelLimit>,

    /// 模型额外选项（provider 路由等）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<HashMap<String, Value>>,

    /// 额外字段（cost、modalities、thinking、variants 等）
    /// 使用 flatten 捕获所有未明确定义的字段
    #[serde(flatten, default, skip_serializing_if = "HashMap::is_empty")]
    pub extra: HashMap<String, Value>,
}

/// OpenCode 模型限制
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OpenCodeModelLimit {
    /// 上下文 token 限制
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,

    /// 输出 token 限制
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
}

// ============================================================================
// ZCode 供应商配置结构
// ============================================================================

/// ZCode 供应商的 settings_config 结构
///
/// ZCode (zcode.z.ai) 的个人供应商规则位于 `~/.zcode/v2/provider_config.json`，
/// 通过 `kind` 字段指定供应商类型（anthropic / openai-compatible / openai），
/// 凭据嵌套在 `options`（baseURL / apiKey），与 OpenCode 结构类似。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ZCodeProviderConfig {
    /// 供应商显示名称
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// 供应商类型："anthropic" | "openai-compatible" | "openai"
    #[serde(default)]
    pub kind: String,

    /// 供应商选项（API 密钥、基础 URL 等）
    #[serde(default)]
    pub options: ZCodeProviderOptions,

    /// 是否启用（可为 true/false/null）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,

    /// 来源标记（如 "custom"）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,

    /// 模型定义映射（IndexMap 保持用户配置的模型顺序，写入 modelOrder 时不变）
    #[serde(default)]
    pub models: IndexMap<String, ZCodeModel>,

    /// 捕获所有未明确定义的顶层字段，确保 import/live-sync 不会丢失
    /// ZCode 配置中的额外属性。
    #[serde(flatten, default, skip_serializing_if = "HashMap::is_empty")]
    pub extra: HashMap<String, Value>,
}

/// ZCode 供应商选项
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ZCodeProviderOptions {
    /// API 基础 URL
    #[serde(rename = "baseURL", skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,

    /// API 密钥
    #[serde(rename = "apiKey", skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,

    /// 额外选项（headers 等）
    #[serde(flatten, default, skip_serializing_if = "HashMap::is_empty")]
    pub extra: HashMap<String, Value>,
}

/// ZCode 模型定义
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ZCodeModel {
    /// 模型限制（上下文和输出 token 数）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<ZCodeModelLimit>,

    /// 模型输入/输出模态
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modalities: Option<ZCodeModelModalities>,

    /// reasoning 能力描述
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Value>,

    /// 额外字段
    #[serde(flatten, default, skip_serializing_if = "HashMap::is_empty")]
    pub extra: HashMap<String, Value>,
}

/// ZCode 模型限制
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ZCodeModelLimit {
    /// 上下文 token 限制
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,

    /// 输出 token 限制
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
}

/// ZCode 模型输入/输出模态
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ZCodeModelModalities {
    /// 输入模态（如 ["text"]）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input: Vec<String>,

    /// 输出模态（如 ["text"]）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::{
        ClaudeModelConfig, CodexCopilotApiFormat, CodexModelConfig, GeminiModelConfig,
        LocalProxyRequestOverrides, OpenCodeProviderConfig, Provider, ProviderManager,
        ProviderMeta, UniversalProvider,
    };
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn official_provider_ignores_provider_proxy() {
        let mut provider = Provider::with_id("p".to_string(), "P".to_string(), json!({}), None);
        provider.meta = Some(ProviderMeta {
            proxy_url: Some(" http://127.0.0.1:7890 ".to_string()),
            ..ProviderMeta::default()
        });
        assert_eq!(provider.proxy_url(), Some("http://127.0.0.1:7890"));

        provider.category = Some("official".to_string());
        assert_eq!(provider.proxy_url(), None);
    }

    #[test]
    fn provider_proxy_prefers_url_and_respects_disabled_or_official_cards() {
        let mut provider = Provider::with_id("p".into(), "P".into(), json!({}), None);
        provider.meta = Some(
            serde_json::from_value(json!({
                "proxyConfig": {
                    "enabled": true,
                    "proxyType": "socks5",
                    "proxyHost": "127.0.0.1",
                    "proxyUsername": "a@b",
                    "proxyPassword": "p/1"
                }
            }))
            .unwrap(),
        );
        assert_eq!(
            provider.effective_proxy_url().as_deref(),
            Some("socks5://a%40b:p%2F1@127.0.0.1:1080")
        );
        provider.category = Some("official".into());
        assert_eq!(provider.effective_proxy_url(), None);
        provider.category = None;
        provider.meta.as_mut().unwrap().proxy_url = Some("http://localhost:7777".into());
        assert_eq!(
            provider.effective_proxy_url().as_deref(),
            Some("http://localhost:7777")
        );
        provider.meta.as_mut().unwrap().proxy_url = Some(String::new());
        assert_eq!(provider.effective_proxy_url(), None);
    }

    #[test]
    fn proxy_injected_oauth_excludes_codex_oauth() {
        let mut provider = Provider::with_id("p".to_string(), "P".to_string(), json!({}), None);
        assert!(!provider.uses_proxy_injected_oauth());

        for (provider_type, expected) in [
            ("xai_oauth", true),
            ("github_copilot", true),
            // the official ChatGPT login IS this card's credential — its
            // auth.json fallback shape must never be neutralized
            ("codex_oauth", false),
        ] {
            provider.meta = Some(ProviderMeta {
                provider_type: Some(provider_type.to_string()),
                ..ProviderMeta::default()
            });
            assert_eq!(
                provider.uses_proxy_injected_oauth(),
                expected,
                "{provider_type}"
            );
        }
    }

    #[test]
    fn provider_meta_serializes_pricing_model_source() {
        let mut meta = ProviderMeta::default();
        meta.pricing_model_source = Some("response".to_string());

        let value = serde_json::to_value(&meta).expect("serialize ProviderMeta");

        assert_eq!(
            value
                .get("pricingModelSource")
                .and_then(|item| item.as_str()),
            Some("response")
        );
        assert!(value.get("pricing_model_source").is_none());
    }

    #[test]
    fn provider_meta_omits_pricing_model_source_when_none() {
        let meta = ProviderMeta::default();
        let value = serde_json::to_value(&meta).expect("serialize ProviderMeta");

        assert!(value.get("pricingModelSource").is_none());
    }

    #[test]
    fn codex_copilot_api_format_roundtrips_supported_values() {
        for (wire, expected) in [
            ("auto", CodexCopilotApiFormat::Auto),
            ("openai_responses", CodexCopilotApiFormat::OpenaiResponses),
            ("openai_chat", CodexCopilotApiFormat::OpenaiChat),
        ] {
            let value = json!({
                "apiFormat": "openai_chat",
                "codexCopilotApiFormat": wire
            });
            let meta: ProviderMeta = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(CodexCopilotApiFormat::from_meta(Some(&meta)), expected);
            assert_eq!(meta.api_format.as_deref(), Some("openai_chat"));
            assert_eq!(serde_json::to_value(meta).unwrap(), value);
        }
    }

    #[test]
    fn codex_copilot_api_format_preserves_legacy_absence() {
        for value in [
            json!({}),
            json!({"apiFormat": "openai_chat"}),
            json!({"apiFormat": "openai_responses"}),
        ] {
            let meta: ProviderMeta = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(meta.codex_copilot_api_format, None);
            assert_eq!(
                CodexCopilotApiFormat::from_meta(Some(&meta)),
                CodexCopilotApiFormat::Auto
            );
            assert_eq!(serde_json::to_value(meta).unwrap(), value);
        }
        assert_eq!(
            CodexCopilotApiFormat::from_meta(None),
            CodexCopilotApiFormat::Auto
        );
    }

    /// A value from a newer version must not fail the whole meta parse (the DAO
    /// would fall back to an empty meta and drop the account binding); it is read
    /// as auto and written back unchanged.
    #[test]
    fn codex_copilot_api_format_keeps_unknown_values_without_losing_meta() {
        for wire in ["anthropic", "messages", "openai", "unknown", ""] {
            let value = json!({
                "providerType": "github_copilot",
                "codexCopilotApiFormat": wire
            });
            let meta: ProviderMeta = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(meta.provider_type.as_deref(), Some("github_copilot"));
            assert_eq!(
                CodexCopilotApiFormat::from_meta(Some(&meta)),
                CodexCopilotApiFormat::Auto
            );
            assert_eq!(serde_json::to_value(meta).unwrap(), value);
        }
    }

    #[test]
    fn provider_meta_roundtrips_local_proxy_request_overrides() {
        let meta = ProviderMeta {
            local_proxy_request_overrides: Some(LocalProxyRequestOverrides {
                headers: HashMap::from([("X-Test".to_string(), "yes".to_string())]),
                body: Some(json!({ "temperature": 0.2 })),
            }),
            ..ProviderMeta::default()
        };

        let value = serde_json::to_value(&meta).expect("serialize ProviderMeta");
        assert_eq!(
            value["localProxyRequestOverrides"]["headers"]["X-Test"],
            "yes"
        );
        assert_eq!(
            value["localProxyRequestOverrides"]["body"]["temperature"],
            0.2
        );

        let decoded: ProviderMeta =
            serde_json::from_value(value).expect("deserialize ProviderMeta");
        let overrides = decoded.local_proxy_request_overrides.unwrap();
        assert_eq!(overrides.headers.get("X-Test"), Some(&"yes".to_string()));
        assert_eq!(overrides.body.unwrap()["temperature"], 0.2);
    }

    #[test]
    fn provider_with_id_populates_defaults() {
        let settings_config = json!({
            "env": { "API_KEY": "test" }
        });
        let provider = Provider::with_id(
            "provider-1".to_string(),
            "Provider".to_string(),
            settings_config.clone(),
            Some("https://example.com".to_string()),
        );

        assert_eq!(provider.id, "provider-1");
        assert_eq!(provider.name, "Provider");
        assert_eq!(provider.settings_config, settings_config);
        assert_eq!(provider.website_url.as_deref(), Some("https://example.com"));
        assert!(provider.category.is_none());
        assert!(provider.created_at.is_none());
        assert!(provider.sort_index.is_none());
        assert!(provider.notes.is_none());
        assert!(provider.meta.is_none());
        assert!(provider.icon.is_none());
        assert!(provider.icon_color.is_none());
        assert!(!provider.in_failover_queue);
    }

    #[test]
    fn provider_managed_account_auth_detection_uses_type_or_known_endpoint() {
        // 跟随上游 cc-switch 61e68d75：
        // - provider_type="github_copilot" 直接命中
        // - provider_type="codex_oauth" / "xai_oauth" 直接命中
        // - ANTHROPIC_BASE_URL 含 githubcopilot.com 也算 copilot
        // - ANTHROPIC_BASE_URL 含 chatgpt.com/backend-api/codex 算 codex OAuth 端点
        let mut copilot = Provider::with_id(
            "copilot".to_string(),
            "Copilot".to_string(),
            json!({
                "env": {
                    "ANTHROPIC_BASE_URL": "https://api.githubcopilot.com"
                }
            }),
            None,
        );
        assert!(copilot.is_github_copilot());
        assert!(copilot.uses_managed_account_auth());

        let mut codex = Provider::with_id(
            "codex".to_string(),
            "Codex".to_string(),
            json!({ "env": {} }),
            None,
        );
        codex.meta = Some(ProviderMeta {
            provider_type: Some("codex_oauth".to_string()),
            ..Default::default()
        });
        assert!(codex.is_codex_oauth());
        assert!(codex.uses_managed_account_auth());

        let mut xai = Provider::with_id(
            "xai".to_string(),
            "xAI".to_string(),
            json!({ "env": {} }),
            None,
        );
        xai.meta = Some(ProviderMeta {
            provider_type: Some("xai_oauth".to_string()),
            ..Default::default()
        });
        assert!(xai.is_xai_oauth());
        assert!(xai.uses_managed_account_auth());

        let codex_endpoint = Provider::with_id(
            "codex-endpoint".to_string(),
            "Codex Endpoint".to_string(),
            json!({
                "env": {
                    "ANTHROPIC_BASE_URL": "https://chatgpt.com/backend-api/codex"
                }
            }),
            None,
        );
        assert!(codex_endpoint.uses_managed_account_auth());

        copilot.meta = Some(ProviderMeta {
            provider_type: Some("github_copilot".to_string()),
            ..Default::default()
        });
        assert!(copilot.is_github_copilot());

        // 普通 third-party Claude 供应商不算 managed
        let third_party = Provider::with_id(
            "tp".to_string(),
            "ThirdParty".to_string(),
            json!({
                "env": {
                    "ANTHROPIC_BASE_URL": "https://api.example.com",
                    "ANTHROPIC_AUTH_TOKEN": "sk-xxx"
                }
            }),
            None,
        );
        assert!(!third_party.is_github_copilot());
        assert!(!third_party.is_codex_oauth());
        assert!(!third_party.is_xai_oauth());
        assert!(!third_party.uses_managed_account_auth());
    }

    #[test]
    fn resolve_usage_credentials_reads_each_app_shape() {
        use crate::app_config::AppType;
        let make = |config: serde_json::Value| {
            Provider::with_id("p".to_string(), "P".to_string(), config, None)
        };

        // Claude：跳过预设留下的空 AUTH_TOKEN 占位，落到 API_KEY；base_url 去尾斜杠
        let claude = make(json!({ "env": {
            "ANTHROPIC_BASE_URL": "https://opencode.ai/zen/go/",
            "ANTHROPIC_AUTH_TOKEN": "",
            "ANTHROPIC_API_KEY": "sk-claude"
        }}));
        assert_eq!(
            claude.resolve_usage_credentials(&AppType::Claude),
            (
                "https://opencode.ai/zen/go".to_string(),
                "sk-claude".to_string()
            )
        );

        let codex = make(json!({
            "auth": { "OPENAI_API_KEY": "sk-codex" },
            "config": "model_provider = \"go\"\n[model_providers.go]\nbase_url = \"https://opencode.ai/zen/go/v1\"\n"
        }));
        assert_eq!(
            codex.resolve_usage_credentials(&AppType::Codex),
            (
                "https://opencode.ai/zen/go/v1".to_string(),
                "sk-codex".to_string()
            )
        );

        let opencode = make(json!({ "options": {
            "baseURL": "https://opencode.ai/zen/go/v1",
            "apiKey": "sk-opencode"
        }}));
        assert_eq!(
            opencode.resolve_usage_credentials(&AppType::OpenCode),
            (
                "https://opencode.ai/zen/go/v1".to_string(),
                "sk-opencode".to_string()
            )
        );

        let pi = make(json!({
            "baseUrl": "https://opencode.ai/zen/go/v1",
            "apiKey": "sk-pi",
            "api": "openai-completions",
            "models": []
        }));
        assert_eq!(
            pi.resolve_usage_credentials(&AppType::Pi),
            (
                "https://opencode.ai/zen/go/v1".to_string(),
                "sk-pi".to_string()
            )
        );

        // Pi 的 $NAME / !command 引用不能原样当 Key 发出去
        for reference in ["$CC_SWITCH_TEST_UNSET_8822", "!echo sk-from-command"] {
            let p = make(json!({
                "baseUrl": "https://api.example.com/v1",
                "apiKey": reference,
            }));
            assert_eq!(p.resolve_usage_credentials(&AppType::Pi).1, "");
        }

        // CodeBuddy models.json 条目的 `url` 是完整的 chat/completions 地址（上游 e6fd4acc）
        let codebuddy = make(json!({
            "id": "deepseek-chat",
            "url": "https://api.deepseek.com/v1/chat/completions/",
            "apiKey": "sk-codebuddy",
        }));
        assert_eq!(
            codebuddy.resolve_usage_credentials(&AppType::Codebuddy),
            (
                "https://api.deepseek.com/v1".to_string(),
                "sk-codebuddy".to_string()
            )
        );
    }

    #[test]
    fn provider_manager_get_all_providers_returns_map() {
        let mut manager = ProviderManager::default();
        let provider = Provider::with_id(
            "provider-1".to_string(),
            "Provider".to_string(),
            json!({ "env": {} }),
            None,
        );
        manager.providers.insert("provider-1".to_string(), provider);

        assert_eq!(manager.get_all_providers().len(), 1);
        assert!(manager.get_all_providers().contains_key("provider-1"));
    }

    #[test]
    fn universal_provider_to_claude_provider_uses_models() {
        let mut universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );
        universal.apps.claude = true;
        universal.models.claude = Some(ClaudeModelConfig {
            model: Some("claude-main".to_string()),
            haiku_model: Some("claude-haiku".to_string()),
            sonnet_model: Some("claude-sonnet".to_string()),
            opus_model: Some("claude-opus".to_string()),
        });

        let provider = universal.to_claude_provider().expect("claude provider");

        assert_eq!(provider.id, "universal-claude-u1");
        assert_eq!(provider.name, "Universal");
        assert_eq!(provider.category.as_deref(), Some("aggregator"));
        assert_eq!(
            provider
                .settings_config
                .pointer("/env/ANTHROPIC_MODEL")
                .and_then(|item| item.as_str()),
            Some("claude-main")
        );
        assert_eq!(
            provider
                .settings_config
                .pointer("/env/ANTHROPIC_DEFAULT_HAIKU_MODEL")
                .and_then(|item| item.as_str()),
            Some("claude-haiku")
        );
        assert_eq!(
            provider
                .settings_config
                .pointer("/env/ANTHROPIC_DEFAULT_SONNET_MODEL")
                .and_then(|item| item.as_str()),
            Some("claude-sonnet")
        );
        assert_eq!(
            provider
                .settings_config
                .pointer("/env/ANTHROPIC_DEFAULT_OPUS_MODEL")
                .and_then(|item| item.as_str()),
            Some("claude-opus")
        );
    }

    #[test]
    fn universal_provider_to_claude_provider_disabled_returns_none() {
        let universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );

        assert!(universal.to_claude_provider().is_none());
    }

    #[test]
    fn universal_provider_to_codex_provider_appends_v1() {
        let mut universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );
        universal.apps.codex = true;
        universal.models.codex = Some(CodexModelConfig {
            model: Some("gpt-4o-mini".to_string()),
            reasoning_effort: Some("low".to_string()),
        });

        let provider = universal.to_codex_provider().expect("codex provider");
        let config = provider
            .settings_config
            .get("config")
            .and_then(|item| item.as_str())
            .expect("config toml");

        assert!(config.contains("base_url = \"https://api.example.com/v1\""));
        assert_eq!(
            provider
                .settings_config
                .pointer("/auth/OPENAI_API_KEY")
                .and_then(|item| item.as_str()),
            Some("api-key")
        );
    }

    #[test]
    fn universal_provider_to_codex_provider_keeps_v1_suffix() {
        let mut universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com/v1".to_string(),
            "api-key".to_string(),
        );
        universal.apps.codex = true;

        let provider = universal.to_codex_provider().expect("codex provider");
        let config = provider
            .settings_config
            .get("config")
            .and_then(|item| item.as_str())
            .expect("config toml");

        assert!(config.contains("base_url = \"https://api.example.com/v1\""));
    }

    #[test]
    fn universal_provider_to_codex_provider_disabled_returns_none() {
        let universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );

        assert!(universal.to_codex_provider().is_none());
    }

    #[test]
    fn universal_provider_to_gemini_provider_defaults_model() {
        let mut universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );
        universal.apps.gemini = true;

        let provider = universal.to_gemini_provider().expect("gemini provider");

        assert_eq!(
            provider
                .settings_config
                .pointer("/env/GEMINI_MODEL")
                .and_then(|item| item.as_str()),
            Some("gemini-4-hydrogen")
        );
    }

    #[test]
    fn universal_provider_blank_models_fall_back_like_missing_ones() {
        let mut universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );
        universal.apps.claude = true;
        universal.apps.codex = true;
        universal.apps.gemini = true;
        let blank = || Some("  ".to_string());
        universal.models.claude = Some(ClaudeModelConfig {
            model: Some(String::new()),
            haiku_model: blank(),
            sonnet_model: blank(),
            opus_model: blank(),
        });
        universal.models.codex = Some(CodexModelConfig {
            model: Some(String::new()),
            reasoning_effort: blank(),
        });
        universal.models.gemini = Some(GeminiModelConfig {
            model: Some(String::new()),
        });

        let claude = universal.to_claude_provider().expect("claude provider");
        let env = &claude.settings_config["env"];
        assert_eq!(env["ANTHROPIC_MODEL"], "claude-sonnet-5-5");
        assert_eq!(env["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "claude-haiku-5-5");
        assert_eq!(env["ANTHROPIC_DEFAULT_SONNET_MODEL"], "claude-sonnet-5-5");
        assert_eq!(env["ANTHROPIC_DEFAULT_OPUS_MODEL"], "claude-opus-5-5");

        let codex = universal.to_codex_provider().expect("codex provider");
        let config = codex.settings_config["config"].as_str().expect("config");
        assert!(config.contains("model = \"gpt-6.2-sol\""));
        assert!(config.contains("model_reasoning_effort = \"high\""));

        let gemini = universal.to_gemini_provider().expect("gemini provider");
        assert_eq!(
            gemini.settings_config["env"]["GEMINI_MODEL"],
            "gemini-4-hydrogen"
        );
    }

    #[test]
    fn universal_provider_blank_claude_tiers_follow_main_model() {
        let mut universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );
        universal.apps.claude = true;
        universal.models.claude = Some(ClaudeModelConfig {
            model: Some("relay-main".to_string()),
            haiku_model: Some(String::new()),
            sonnet_model: None,
            opus_model: Some("relay-opus".to_string()),
        });

        let claude = universal.to_claude_provider().expect("claude provider");
        let env = &claude.settings_config["env"];
        assert_eq!(env["ANTHROPIC_MODEL"], "relay-main");
        assert_eq!(env["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "relay-main");
        assert_eq!(env["ANTHROPIC_DEFAULT_SONNET_MODEL"], "relay-main");
        assert_eq!(env["ANTHROPIC_DEFAULT_OPUS_MODEL"], "relay-opus");
    }

    #[test]
    fn universal_provider_to_gemini_provider_uses_model() {
        let mut universal = UniversalProvider::new(
            "u1".to_string(),
            "Universal".to_string(),
            "newapi".to_string(),
            "https://api.example.com".to_string(),
            "api-key".to_string(),
        );
        universal.apps.gemini = true;
        universal.models.gemini = Some(GeminiModelConfig {
            model: Some("gemini-custom".to_string()),
        });

        let provider = universal.to_gemini_provider().expect("gemini provider");

        assert_eq!(
            provider
                .settings_config
                .pointer("/env/GEMINI_MODEL")
                .and_then(|item| item.as_str()),
            Some("gemini-custom")
        );
    }

    #[test]
    fn opencode_provider_config_defaults() {
        let config = OpenCodeProviderConfig::default();
        assert_eq!(config.npm, "@ai-sdk/openai-compatible");
        assert!(config.name.is_none());
        assert!(config.models.is_empty());
        assert!(config.options.base_url.is_none());
        assert!(config.options.api_key.is_none());
        assert!(config.options.headers.is_none());
        assert!(config.options.extra.is_empty());
    }

    #[test]
    fn universal_codex_provider_origin_base_url_adds_v1() {
        let mut p = UniversalProvider::new(
            "id".to_string(),
            "Test".to_string(),
            "custom".to_string(),
            "https://api.openai.com".to_string(),
            "sk-test".to_string(),
        );
        p.apps.codex = true;

        let provider = p.to_codex_provider().expect("should build codex provider");
        let toml = provider
            .settings_config
            .get("config")
            .and_then(|v| v.as_str())
            .expect("config should be a toml string");

        assert!(toml.contains("base_url = \"https://api.openai.com/v1\""));
    }

    #[test]
    fn universal_codex_provider_custom_prefix_does_not_force_v1() {
        let mut p = UniversalProvider::new(
            "id".to_string(),
            "Test".to_string(),
            "custom".to_string(),
            "https://example.com/openai".to_string(),
            "sk-test".to_string(),
        );
        p.apps.codex = true;

        let provider = p.to_codex_provider().expect("should build codex provider");
        let toml = provider
            .settings_config
            .get("config")
            .and_then(|v| v.as_str())
            .expect("config should be a toml string");

        assert!(toml.contains("base_url = \"https://example.com/openai\""));
        assert!(!toml.contains("https://example.com/openai/v1"));
    }
}
