use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[cfg(test)]
use crate::config::write_text_file;
use crate::config::{
    atomic_write_private, delete_file, get_home_dir, path_is_within, read_json_file,
    write_json_file, write_json_file_private, write_text_file_private,
};
use crate::error::AppError;
use crate::model_capabilities::{image_input_capability_from_modalities, ImageInputCapability};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use toml_edit::DocumentMut;

/// Web 端沿用稳定 provider id，避免切换供应商后 Codex resume 历史漂移。
pub const CC_SWITCH_CODEX_MODEL_PROVIDER_ID: &str = "custom";
/// Temporary model-provider id used while the built-in `codex-official`
/// provider is routed through CC Switch.  A dedicated id is an ownership
/// marker: unlike a generic localhost `base_url`, it can be detected and
/// cleaned up without mistaking a user's own local provider for takeover.
pub const CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID: &str = "cc-switch-official";
pub const CC_SWITCH_CODEX_MODEL_CATALOG_FILENAME: &str = "cc-switch-model-catalog.json";
const CODEX_PROXY_AUTH_PLACEHOLDER: &str = "PROXY_MANAGED";
const CODEX_MANAGED_OAUTH_LIVE_AUTH_MARKER_FILENAME: &str = "codex_managed_oauth_live_auth.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CodexManagedOAuthLiveAuthMarker {
    version: u32,
    /// cc-switch 本地托管账号 ID，用于区分同一 ChatGPT workspace 下的登录。
    account_id: String,
    /// 原生 auth.json 的 `tokens.account_id`，即 ChatGPT workspace ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chatgpt_account_id: Option<String>,
    /// id_token 中跨刷新稳定的用户身份，防止同 workspace 的原生登录串号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    user_identity: Option<String>,
}

pub(crate) struct CodexManagedLiveRefresh {
    pub(crate) refresh_token: String,
    pub(crate) id_token: Option<String>,
    pub(crate) access_token: Option<String>,
    pub(crate) last_refresh_ms: Option<i64>,
    pub(crate) chatgpt_account_id: String,
}

/// Top-level `config.toml` key that controls Codex's built-in web-search tool.
pub(crate) const CODEX_WEB_SEARCH_FIELD: &str = "web_search";
/// Value that disables the web-search tool. Some native `/responses` gateways
/// reject a `web_search` tool with `responses_feature_not_supported` ("tool type
/// 'web_search' is not supported by this gateway phase"), so for those we write
/// this per the vendors' official Codex docs. Also doubles as cc-switch's
/// ownership sentinel: we only ever remove a `web_search` key whose value equals
/// this string, never a user's own setting.
pub(crate) const CODEX_WEB_SEARCH_DISABLED: &str = "disabled";

/// Native `/responses` gateways whose first-party models do NOT support the Codex
/// `web_search` hosted tool. A BLACKLIST (default-on): everything not listed keeps
/// Codex's default, so relays/aggregators fronting real GPT — and any unknown
/// provider — are never touched. This avoids a whitelist's dangerous failure mode
/// (a fragile "is this GPT?" heuristic wrongly keeping web_search ON → hard 400);
/// the blacklist's failure mode is the safe, recoverable one (a not-yet-listed
/// broken gateway errors once → add it here).
///
/// Matched two ways so an aggregator (e.g. SiliconFlow) fronting these vendors'
/// models is also caught:
/// - `base_url` host substring, and
/// - the model id's brand prefix (after stripping any `vendor/` path segment).
///
/// Verified 2026-06-28 doc audit — reject: MiMo (hard 400), LongCat (official
/// config ships `web_search = "disabled"`), and Qwen3-Coder models (百炼 marks
/// built-in tools unsupported for the coder series).
///
/// 2026-12-14 re-audit removed MiniMax (`minimax.io` / `minimax.cn` /
/// `minimaxi.com` + `minimax` prefix: its Server Tools guide documents
/// `{"type":"web_search"}` on `/v1/responses`, #10519) and Zhipu (`bigmodel.cn`
/// / `z.ai` + `glm` prefix: the `/api/v1` Responses spec lists server-executed
/// `web_search`; the #6944 400 came from the Chat endpoint `/api/coding/paas/v4`,
/// and DigitalOcean / DeepInfra / 百炼 / TokenHub serve GLM with working search).
/// Deliberately NOT listed: Kimi, DeepSeek, 火山方舟 / BytePlus, 阿里百炼 /
/// QwenCloud, 腾讯 TokenHub (search works once its add-on is activated), and
/// GPT-native relays — all document hosted web_search support.
const CODEX_WEB_SEARCH_REJECT_HOSTS: &[&str] = &[
    "xiaomimimo.com", // Xiaomi MiMo (api.xiaomimimo.com, token-plan-cn.xiaomimimo.com)
    "longcat.chat",   // Meituan LongCat (api.longcat.chat)
    // StepFun Responses API currently supports only `function` tools:
    // platform.stepfun.com/docs/zh/api-reference/responses/responses-create
    "stepfun.com",
    "stepfun.ai",
    // Conservative (unverified, not a confirmed reject): Baidu Qianfan's
    // pay-as-you-go Responses guide documents only `function` / `mcp` tools
    // (cloud.baidu.com/doc/qianfan-docs/s/4mi400l1m). Host-exact; Qianfan's
    // Chat plans on the same domain are ProxyChat and never consult this list.
    "qianfan.baidubce.com",
    // iFlytek Astron MaaS (Coding / Token Plan gateways on *.xf-yun.com): the
    // MaaS Responses doc (www.xfyun.cn/doc/spark/MaaS-OpenAI-Responses.html)
    // lists hosted tools incl. web_search as unsupported; `tools` accepts only
    // `function`, any other type returns 400 / 20003. The doc's example host is
    // tokens.xf-yun.com; same platform as the Coding Plan gateway.
    "xf-yun.com",
    // China Telecom TeleAI MaaS (api-maas.teleai.com.cn): the Responses doc
    // (updated 2026-12-04) accepts only `function` tools and lists web_search
    // as unsupported for every MaaS model (Xing*, TeleChat3); the official Codex
    // guide ships `web_search = "disabled"`. Vendor report (2026-12-14):
    // Xing4.1-Preview returns 400 `InternalError.Algo.InvalidParameter`. Host,
    // not a `xing` prefix, so TeleChat3 is covered too.
    "teleai.com.cn",
    // Conservative (no 400 observed): Ollama Cloud (ollama.com/v1) does not
    // support built-in web search per its OpenAI-compatibility doc; its preset
    // default glm-5.3 used to be caught by the since-removed `glm` prefix.
    // Host-exact label match, so local Ollama on localhost is untouched.
    "ollama.com",
];

/// Brand prefixes of models whose native gateways reject `web_search`, matched
/// against the model id's last `/`-segment so aggregator ids like
/// `XiaomiMiMo/MiMo-V2.5` are caught. Exact brand names (not a fuzzy heuristic),
/// so a supporting gateway is never wrongly matched.
///
/// `gemini`: Google ships no native `/responses` endpoint, so a Gemini model on a
/// native Responses provider is always a relay translating to Gemini, and those
/// relays reject Codex's hosted `web_search` ("only client-executed
/// functionDeclarations are supported" #10230, "Gemini native tool google_search
/// requires a native upstream" #10173). Gemini over Chat Completions (the
/// official preset) is ProxyChat and never consults this list.
const CODEX_WEB_SEARCH_REJECT_MODEL_PREFIXES: &[&str] =
    &["mimo", "longcat", "qwen3-coder", "gemini"];

/// The URL without its `scheme://`, or the whole input when it has none. Only a
/// real scheme (a letter, then letters, digits, `+`, `-`, `.`) counts, so a
/// `https://` inside a schemeless URL's path or query is not taken for one.
pub(crate) fn url_after_scheme(url: &str) -> &str {
    match url.split_once("://") {
        Some((scheme, rest))
            if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) =>
        {
            rest
        }
        _ => url,
    }
}

/// Host component of a base URL (or a bare host), lowercased, without scheme,
/// userinfo, port, path or query. Tolerates the loose forms users paste into
/// the provider form (`example.com`, `https://user@Example.com:8443/v1`).
pub(crate) fn codex_url_host(url_or_host: &str) -> String {
    let rest = url_after_scheme(url_or_host.trim());
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(ipv6) = host_port.strip_prefix('[') {
        ipv6.split(']').next().unwrap_or(ipv6)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether the URL's host IS one of `hosts` or a subdomain of it, matched on
/// DNS label boundaries. Vendor host lists must go through this rather than a
/// substring `contains`: a 4-char entry like `z.ai` would otherwise also match
/// `api.xyz.ai` / `viz.ai` and silently push an unrelated provider onto a
/// vendor-specific code path.
pub(crate) fn codex_url_host_matches_any(url_or_host: &str, hosts: &[&str]) -> bool {
    let host = codex_url_host(url_or_host);
    if host.is_empty() {
        return false;
    }
    hosts.iter().any(|candidate| {
        let candidate = candidate.trim_start_matches('.').to_ascii_lowercase();
        host == candidate || host.ends_with(&format!(".{candidate}"))
    })
}

/// Top-level `model` id from a Codex `config.toml`.
pub(crate) fn codex_top_level_model(config_text: &str) -> Option<String> {
    let doc = config_text.parse::<toml::Value>().ok()?;
    doc.get("model")
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Whether the selected provider's Codex configuration sets
/// top-level `web_search` to `"disabled"`.
pub(crate) fn codex_provider_config_disables_web_search(provider_config_text: &str) -> bool {
    provider_config_text
        .parse::<toml::Value>()
        .ok()
        .is_some_and(|config| {
            config
                .get(CODEX_WEB_SEARCH_FIELD)
                .and_then(toml::Value::as_str)
                == Some(CODEX_WEB_SEARCH_DISABLED)
        })
}

/// Whether a native `/responses` provider's gateway is known to reject the Codex
/// `web_search` hosted tool — by `base_url` host OR by the active model's brand
/// (so an aggregator fronting a reject vendor's model is caught too). Driven by
/// the live `config.toml`, so it applies to existing providers without a re-save.
pub(crate) fn codex_native_gateway_rejects_web_search(config_text: &str) -> bool {
    if let Some(base_url) = extract_codex_base_url(config_text) {
        if codex_url_host_matches_any(&base_url, CODEX_WEB_SEARCH_REJECT_HOSTS) {
            return true;
        }
    }
    if let Some(model) = codex_top_level_model(config_text) {
        let model = model.to_ascii_lowercase();
        // Strip any aggregator "vendor/" prefix, e.g. "MiniMaxAI/MiniMax-M3"
        // or "qwen/qwen3-coder-plus".
        let model = model.rsplit('/').next().unwrap_or(model.as_str());
        if CODEX_WEB_SEARCH_REJECT_MODEL_PREFIXES
            .iter()
            .any(|prefix| model.starts_with(prefix))
        {
            return true;
        }
    }
    false
}

/// Which Codex tool surface the generated model catalog should target.
///
/// - `ProxyChat`: cc-switch's proxy takes over and converts Responses<->Chat,
///   so the catalog keeps Codex's default tool set (incl. the freeform
///   `apply_patch` custom tool, which the proxy rewrites to a function tool).
/// - `NativeResponses`: Codex talks directly to a provider's native
///   `/responses` endpoint (no proxy). Such gateways (e.g. Xiaomi MiMo,
///   MiniMax) reject `type=="custom"` tools, so the catalog must suppress the
///   freeform `apply_patch` and rely on `shell_type="shell_command"` for edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexCatalogToolProfile {
    ProxyChat,
    /// Copilot selects Responses or Chat per model, but both paths run through
    /// the local proxy. Keep proxy-compatible tools while disabling Codex's
    /// hosted web-search endpoint, which Copilot does not expose.
    Copilot,
    NativeResponses,
    /// Codex talks (through cc-switch's proxy) to a native Anthropic Messages
    /// gateway. Like `NativeResponses` it must suppress Codex's freeform custom
    /// tools — the Responses→Anthropic transform keeps only `function` tools.
    /// Additionally the Codex `web_search` hosted tool is unusable on this path
    /// (the transform drops it), so it is always disabled — see
    /// `codex_disables_web_search`.
    Anthropic,
    /// Codex 经 cc-switch 的代理发往 Gemini Native（`generateContent`）上游。工具限制同
    /// `Anthropic`：不给 freeform custom 工具，关掉 Codex 托管的 `web_search`；但支持
    /// 按需搜索工具（见 `codex_catalog_model_entry`）。
    GeminiNative,
}

impl CodexCatalogToolProfile {
    /// Pick the catalog tool profile from a provider's `apiFormat` meta value.
    ///
    /// Prefer [`crate::proxy::providers::codex::resolve_codex_catalog_tool_profile`],
    /// which also honors settings-level `apiFormat` and the TOML `wire_api` (matching
    /// the proxy router). This string-only mapping is the fallback for non-Anthropic
    /// cases.
    pub fn from_api_format(api_format: Option<&str>) -> Self {
        match api_format {
            Some("anthropic") => CodexCatalogToolProfile::Anthropic,
            Some("gemini_native") => CodexCatalogToolProfile::GeminiNative,
            // Native (direct) Responses gateways reject Codex's freeform custom
            // tools (apply_patch, etc.); strip them via the NativeResponses profile.
            Some("openai_responses") => CodexCatalogToolProfile::NativeResponses,
            _ => CodexCatalogToolProfile::ProxyChat,
        }
    }
}

/// Reserved built-in provider IDs from OpenAI Codex's config/model-provider
/// catalog. Keep in sync with Codex `RESERVED_MODEL_PROVIDER_IDS` in
/// codex-rs/config/src/config_toml.rs (0.177.3: exactly these six; `gcp` is
/// newer than 0.149, and 0.148 also lacks `amazon-bedrock-runtime`).
/// `oss` / `ollama-chat` are NOT reserved on 0.148/0.149 — both load as
/// ordinary custom tables — so listing them here would strand their bearer
/// token in the ignored top level. The frontend copy in codexConfigUtils.ts
/// is checked against this by `frontend_parity_tests`.
pub(crate) const CODEX_RESERVED_MODEL_PROVIDER_IDS: &[&str] = &[
    "amazon-bedrock",
    "amazon-bedrock-runtime",
    "gcp",
    "openai",
    "ollama",
    "lmstudio",
];

/// 获取 Codex 配置目录路径
pub fn get_codex_config_dir() -> PathBuf {
    if let Some(custom) = crate::settings::get_override_dir(&crate::app_config::AppType::Codex) {
        return custom;
    }

    get_default_codex_config_dir()
}

pub fn get_default_codex_config_dir() -> PathBuf {
    get_home_dir().join(".codex")
}

/// 获取 Codex auth.json 路径
pub fn get_codex_auth_path() -> PathBuf {
    get_codex_config_dir().join("auth.json")
}

pub(crate) fn get_codex_managed_oauth_live_auth_marker_path() -> PathBuf {
    crate::config::get_app_config_dir().join(CODEX_MANAGED_OAUTH_LIVE_AUTH_MARKER_FILENAME)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CodexLiveFileState {
    path: PathBuf,
    contents: Option<Vec<u8>>,
    #[cfg(unix)]
    mode: Option<u32>,
}

impl CodexLiveFileState {
    fn capture(path: PathBuf) -> Result<Self, AppError> {
        if !path.exists() {
            return Ok(Self {
                path,
                contents: None,
                #[cfg(unix)]
                mode: None,
            });
        }
        let contents = fs::read(&path).map_err(|error| AppError::io(&path, error))?;
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            Some(
                fs::metadata(&path)
                    .map_err(|error| AppError::io(&path, error))?
                    .permissions()
                    .mode(),
            )
        };
        Ok(Self {
            path,
            contents: Some(contents),
            #[cfg(unix)]
            mode,
        })
    }

    fn restore(&self) -> Result<(), AppError> {
        match self.contents.as_deref() {
            Some(contents) => {
                atomic_write_private(&self.path, contents)?;
                #[cfg(unix)]
                if let Some(mode) = self.mode {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&self.path, fs::Permissions::from_mode(mode))
                        .map_err(|error| AppError::io(&self.path, error))?;
                }
                Ok(())
            }
            None => delete_file(&self.path),
        }
    }
}

/// Exact rollback state for a managed Codex live write. The generated catalog
/// and ownership marker are part of the same logical commit as auth/config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodexLiveStateSnapshot {
    auth: CodexLiveFileState,
    config: CodexLiveFileState,
    catalog: CodexLiveFileState,
    managed_marker: CodexLiveFileState,
}

impl CodexLiveStateSnapshot {
    pub(crate) fn capture() -> Result<Self, AppError> {
        Ok(Self {
            auth: CodexLiveFileState::capture(get_codex_auth_path())?,
            config: CodexLiveFileState::capture(get_codex_config_path())?,
            catalog: CodexLiveFileState::capture(get_codex_model_catalog_path())?,
            managed_marker: CodexLiveFileState::capture(
                get_codex_managed_oauth_live_auth_marker_path(),
            )?,
        })
    }

    /// Roll back config/catalog exactly while retaining a demonstrably newer
    /// ChatGPT auth generation for the same account. OAuth refresh can advance
    /// auth.json after a provider transaction captures its snapshot; restoring
    /// that snapshot blindly would invalidate the CLI's newly rotated token.
    ///
    /// Cross-account writes are still rolled back exactly: an A -> B transaction
    /// that fails must restore A even if B refreshed while it was briefly live.
    /// The marker follows auth as one generation bundle.
    pub(crate) fn restore_preserving_newer_same_account_auth(&self) -> Result<(), AppError> {
        let mut failures = Vec::new();
        let current_auth = match CodexLiveFileState::capture(get_codex_auth_path()) {
            Ok(state) => Some(state),
            Err(error) => {
                // Inspection failure must not prevent config/catalog and the
                // remaining rollback files from being attempted.
                failures.push(format!("inspect current auth: {error}"));
                None
            }
        };
        let current_marker =
            match CodexLiveFileState::capture(get_codex_managed_oauth_live_auth_marker_path()) {
                Ok(state) => Some(state),
                Err(error) => {
                    failures.push(format!("inspect current managed marker: {error}"));
                    None
                }
            };
        let snapshot_generation = Self::chatgpt_auth_generation(&self.auth, &self.managed_marker);
        let current_generation = current_auth
            .as_ref()
            .zip(current_marker.as_ref())
            .and_then(|(auth, marker)| Self::chatgpt_auth_generation(auth, marker));
        let preserve_current_auth = match (snapshot_generation, current_generation) {
            (Some((snapshot_account, snapshot_time)), Some((current_account, current_time)))
                if snapshot_account == current_account =>
            {
                match (snapshot_time, current_time) {
                    (Some(snapshot_time), Some(current_time)) => current_time > snapshot_time,
                    (None, Some(_)) => true,
                    _ => false,
                }
            }
            _ => false,
        };

        for (label, state) in [("catalog", &self.catalog), ("config", &self.config)] {
            if let Err(error) = state.restore() {
                failures.push(format!("{label}: {error}"));
            }
        }
        if !preserve_current_auth {
            for (label, state) in [
                ("auth", &self.auth),
                ("managed marker", &self.managed_marker),
            ] {
                if let Err(error) = state.restore() {
                    failures.push(format!("{label}: {error}"));
                }
            }
        }

        if failures.is_empty() {
            Ok(())
        } else {
            Err(AppError::Message(format!(
                "恢复 Codex Live 状态失败: {}",
                failures.join("; ")
            )))
        }
    }

    fn chatgpt_auth_generation(
        auth_state: &CodexLiveFileState,
        marker_state: &CodexLiveFileState,
    ) -> Option<(String, Option<i64>)> {
        let auth: Value = serde_json::from_slice(auth_state.contents.as_deref()?).ok()?;
        let chatgpt_account_id = extract_codex_managed_oauth_account_id(&auth)?;
        let user_identity = extract_codex_auth_user_identity(&auth);
        let marker = marker_state.contents.as_deref().and_then(|contents| {
            serde_json::from_slice::<CodexManagedOAuthLiveAuthMarker>(contents).ok()
        });
        let generation_id = match marker {
            Some(marker)
                if matches!(marker.version, 1 | 2)
                    && marker.account_id == chatgpt_account_id
                    && user_identity.is_some() =>
            {
                format!(
                    "managed:{}:{}",
                    marker.account_id,
                    user_identity.as_deref().expect("checked above")
                )
            }
            Some(marker)
                if marker.version == 3
                    && marker.chatgpt_account_id.as_deref()
                        == Some(chatgpt_account_id.as_str())
                    && marker
                        .user_identity
                        .as_deref()
                        .is_some_and(|identity| user_identity.as_deref() == Some(identity)) =>
            {
                format!(
                    "managed:{}:{}",
                    marker.account_id,
                    marker.user_identity.as_deref().expect("checked above")
                )
            }
            _ => format!(
                "native:{}",
                user_identity.as_deref().unwrap_or(&chatgpt_account_id)
            ),
        };
        let last_refresh_ms = auth
            .get("last_refresh")
            .and_then(Value::as_str)
            .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.timestamp_millis());
        Some((generation_id, last_refresh_ms))
    }
}

#[cfg(test)]
pub(crate) fn codex_managed_oauth_live_auth_marker_exists() -> bool {
    get_codex_managed_oauth_live_auth_marker_path().exists()
}

/// 从 live/备份的 Codex `auth` 中提取上游 ChatGPT workspace ID。
///
/// 仅接受 ChatGPT 登录形状（`auth_mode == "chatgpt"`、`OPENAI_API_KEY` 可清空）。
/// 托管账号写入的完整 bundle 会额外带 `tokens.refresh_token` 与顶层 `last_refresh`，
/// 这里一并容忍；`tokens` 下其余由 Codex CLI 写入的键也不影响判定。Codex CLI 自刷新会轮换 access_token，因此短期 token 指纹不能
/// 作为稳定的所有权谓词；cc-switch 的本地账号 ID 单独记录在 marker 中。
fn extract_codex_managed_oauth_account_id(auth: &Value) -> Option<String> {
    let auth_obj = auth.as_object()?;

    if auth_obj.keys().any(|key| {
        !matches!(
            key.as_str(),
            "auth_mode" | "OPENAI_API_KEY" | "tokens" | "last_refresh"
        )
    }) {
        return None;
    }

    if auth.get("auth_mode").and_then(|value| value.as_str()) != Some("chatgpt") {
        return None;
    }

    let api_key_is_clearable = auth
        .get("OPENAI_API_KEY")
        .is_none_or(|value| value.is_null() || value.as_str() == Some("PROXY_MANAGED"));
    if !api_key_is_clearable {
        return None;
    }

    // `tokens` 里多出的键不作数：Codex CLI 0.172 自刷新时会写入 `login_owner_id`、
    // `oauth_provenance` 这类簿记字段。所有权由 marker 里的 workspace ID + id_token
    // 用户身份判定，不靠这里的键集合。
    let tokens = auth.get("tokens").and_then(|value| value.as_object())?;

    let account_id = tokens
        .get("account_id")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())?;
    tokens
        .get("access_token")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|token| !token.is_empty())?;

    Some(account_id.to_string())
}

/// 从原生 auth.json 的 id_token 提取跨刷新稳定的用户身份。
pub(crate) fn extract_codex_auth_user_identity(auth: &Value) -> Option<String> {
    let id_token = auth.pointer("/tokens/id_token")?.as_str()?;
    extract_codex_id_token_user_identity(id_token)
}

pub(crate) fn extract_codex_id_token_user_identity(id_token: &str) -> Option<String> {
    extract_codex_id_token_subject(id_token).map(|subject| format!("sub:{subject}"))
}

pub(crate) fn extract_codex_id_token_subject(id_token: &str) -> Option<String> {
    let mut segments = id_token.split('.');
    let header = segments.next()?;
    let payload = segments.next()?;
    segments.next()?;
    if segments.next().is_some() {
        return None;
    }

    let header: Value = URL_SAFE_NO_PAD
        .decode(header)
        .ok()
        .and_then(|decoded| serde_json::from_slice(&decoded).ok())?;
    header
        .get("alg")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;

    let claims: Value = URL_SAFE_NO_PAD
        .decode(payload)
        .ok()
        .and_then(|decoded| serde_json::from_slice(&decoded).ok())?;
    claims
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
pub(crate) fn test_codex_id_token(subject: &str) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#);
    let payload = URL_SAFE_NO_PAD.encode(json!({ "sub": subject }).to_string());
    format!("{header}.{payload}.")
}

/// 同一用户身份但内容不同的测试 id_token（模拟刷新后的新世代）。
#[cfg(test)]
pub(crate) fn test_codex_id_token_with_nonce(subject: &str, nonce: &str) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#);
    let payload = URL_SAFE_NO_PAD.encode(json!({ "sub": subject, "nonce": nonce }).to_string());
    format!("{header}.{payload}.")
}

/// Build the native-shaped ChatGPT auth bundle shared by cc-switch and Codex CLI.
pub fn codex_managed_oauth_auth_value(
    account_id: &str,
    access_token: &str,
    id_token: Option<&str>,
    refresh_token: &str,
    last_refresh: &str,
) -> Value {
    let mut tokens = serde_json::Map::new();
    if let Some(id_token) = id_token {
        tokens.insert("id_token".to_string(), Value::String(id_token.to_string()));
    }
    tokens.insert(
        "access_token".to_string(),
        Value::String(access_token.to_string()),
    );
    tokens.insert(
        "refresh_token".to_string(),
        Value::String(refresh_token.to_string()),
    );
    tokens.insert(
        "account_id".to_string(),
        Value::String(account_id.to_string()),
    );
    json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "tokens": Value::Object(tokens),
        "last_refresh": last_refresh,
    })
}

pub fn record_codex_managed_oauth_live_auth(
    auth: &Value,
    managed_account_id: &str,
) -> Result<(), AppError> {
    if let Some(bytes) = codex_managed_oauth_marker_bytes(auth, managed_account_id)? {
        crate::config::atomic_write_private(
            &get_codex_managed_oauth_live_auth_marker_path(),
            &bytes,
        )?;
    }
    Ok(())
}

pub(crate) fn codex_managed_oauth_marker_bytes(
    auth: &Value,
    managed_account_id: &str,
) -> Result<Option<Vec<u8>>, AppError> {
    let managed_account_id = managed_account_id.trim();
    let Some(chatgpt_account_id) = extract_codex_managed_oauth_account_id(auth) else {
        return Ok(None);
    };
    if managed_account_id.is_empty() {
        return Ok(None);
    }
    let user_identity = extract_codex_auth_user_identity(auth).ok_or_else(|| {
        AppError::Message(
            "Codex 托管 OAuth auth.json 的 id_token 缺少稳定用户身份，无法安全记录账号所有权"
                .to_string(),
        )
    })?;

    let marker = CodexManagedOAuthLiveAuthMarker {
        version: 3,
        account_id: managed_account_id.to_string(),
        chatgpt_account_id: Some(chatgpt_account_id),
        user_identity: Some(user_identity),
    };
    crate::config::sorted_json_bytes(&marker).map(Some)
}

fn migrate_legacy_codex_managed_oauth_live_auth_marker(
    auth: &Value,
    managed_account_id: &str,
    managed_id_token: Option<&str>,
) -> Result<(), AppError> {
    let marker_path = get_codex_managed_oauth_live_auth_marker_path();
    if !marker_path.exists() {
        return Ok(());
    }
    let marker: CodexManagedOAuthLiveAuthMarker = read_json_file(&marker_path)?;
    if !matches!(marker.version, 1 | 2) || marker.account_id != managed_account_id {
        return Ok(());
    }

    let auth_account_id = extract_codex_managed_oauth_account_id(auth);
    let auth_user_identity = extract_codex_auth_user_identity(auth);
    let managed_user_identity = managed_id_token.and_then(extract_codex_id_token_user_identity);
    if auth_account_id.as_deref() != Some(managed_account_id)
        || auth_user_identity.as_deref() != managed_user_identity.as_deref()
        || managed_user_identity.is_none()
    {
        return Err(AppError::Message(format!(
            "旧版 Codex OAuth 账号 {managed_account_id} 无法通过稳定用户身份确认磁盘凭据所有权；为避免覆盖或串用 auth.json，本次操作已取消，请在认证中心重新登录该账号"
        )));
    }

    record_codex_managed_oauth_live_auth(auth, managed_account_id)
}

/// Before removing a manager record, make any legacy live-auth ownership
/// provable with the manager's persisted user identity. Failure is surfaced so
/// callers keep the manager record and marker instead of orphaning auth.json.
pub(crate) fn prepare_codex_live_auth_for_managed_account_removal(
    managed_account_id: &str,
    managed_id_token: Option<&str>,
) -> Result<(), AppError> {
    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return Ok(());
    }
    let auth: Value = read_json_file(&auth_path)?;
    migrate_legacy_codex_managed_oauth_live_auth_marker(&auth, managed_account_id, managed_id_token)
}

pub fn codex_auth_matches_recorded_managed_oauth(
    auth: &Value,
    account_id: &str,
) -> Result<bool, AppError> {
    let account_id = account_id.trim();
    if account_id.is_empty() {
        return Ok(false);
    }

    let Some(auth_account_id) = extract_codex_managed_oauth_account_id(auth) else {
        return Ok(false);
    };
    let auth_user_identity = extract_codex_auth_user_identity(auth);
    let marker_path = get_codex_managed_oauth_live_auth_marker_path();
    // 原生登录通常没有托管标记；只有标记存在但不可读时才告警。
    if !marker_path.exists() {
        return Ok(false);
    }
    let marker: CodexManagedOAuthLiveAuthMarker = match read_json_file(&marker_path) {
        Ok(marker) => marker,
        Err(err) => {
            log::warn!(
                "Failed to read Codex managed OAuth auth marker at {}: {err}",
                marker_path.display()
            );
            return Ok(false);
        }
    };

    // v1/v2 markers do not carry a stable user identity. Since multiple users
    // can share one workspace, those markers cannot safely authorize adopting
    // or deleting credentials. The next explicit activation replaces them
    // with a v3 marker.
    Ok(marker.account_id == account_id
        && match marker.version {
            3 => {
                marker.chatgpt_account_id.as_deref() == Some(auth_account_id.as_str())
                    && marker
                        .user_identity
                        .as_deref()
                        .is_some_and(|identity| auth_user_identity.as_deref() == Some(identity))
            }
            _ => false,
        })
}

/// Verify that a proxied Codex request still uses the exact live access token
/// owned by the selected local account. Workspace IDs alone are not sufficient:
/// different Team users can share one value.
pub(crate) fn codex_live_auth_matches_managed_request(
    account_id: &str,
    request_access_token: &str,
) -> Result<bool, AppError> {
    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return Ok(false);
    }
    let auth: Value = read_json_file(&auth_path)?;
    if !codex_auth_matches_recorded_managed_oauth(&auth, account_id)? {
        return Ok(false);
    }
    let live_access_token = auth
        .pointer("/tokens/access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty());
    Ok(live_access_token == Some(request_access_token.trim()))
}

pub(crate) fn clear_codex_managed_oauth_live_auth_marker_for_account(
    account_id: &str,
) -> Result<(), AppError> {
    let marker_path = get_codex_managed_oauth_live_auth_marker_path();
    if !marker_path.exists() {
        return Ok(());
    }
    let marker: CodexManagedOAuthLiveAuthMarker = match read_json_file(&marker_path) {
        Ok(marker) => marker,
        Err(error) => {
            log::warn!(
                "Failed to read Codex managed OAuth auth marker at {} while cleaning account {}: {error}",
                marker_path.display(),
                account_id
            );
            // A malformed marker cannot establish ownership for any account
            // and is unusable for rollback/synchronization; remove the stale
            // bookkeeping file while leaving non-matching live auth untouched.
            return delete_file(&marker_path);
        }
    };
    if marker.account_id == account_id.trim() {
        delete_file(&marker_path)?;
    }
    Ok(())
}

/// 切走托管 provider 或从认证中心删除账号时，清理其残留在
/// `~/.codex/auth.json` 的 ChatGPT 登录。
///
/// 删除谓词同时校验 cc-switch marker 中的本地账号 ID 与原生 auth.json 中的
/// workspace ID，不依赖会被 Codex CLI 自刷新破坏的 access-token 指纹。切换路径必须
/// 先把盘上轮换后的 refresh token 采纳回 manager，再调用本函数。
pub fn clear_codex_live_auth_for_managed_account(account_id: &str) -> Result<(), AppError> {
    clear_codex_live_auth_for_managed_account_if_unchanged(account_id, None)
}

/// Verify that the outgoing account's live refresh generation has not changed
/// since it was adopted into the OAuth manager.
pub fn ensure_codex_live_auth_unchanged_for_managed_account(
    account_id: &str,
    expected_refresh_token: &str,
) -> Result<(), AppError> {
    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return Err(AppError::Message(format!(
            "Codex CLI 账号 {account_id} 的 live auth 已在切换期间被移除，请重试"
        )));
    }
    let auth: Value = read_json_file(&auth_path)?;
    let current_refresh_token = auth
        .pointer("/tokens/refresh_token")
        .and_then(Value::as_str)
        .map(str::trim);
    if !codex_live_auth_is_managed_chatgpt_login(&auth, account_id)
        || current_refresh_token != Some(expected_refresh_token.trim())
    {
        return Err(AppError::Message(format!(
            "Codex CLI 账号 {account_id} 的 live 凭据在切换期间已刷新；为避免覆盖新 refresh token，本次操作已取消，请重试"
        )));
    }
    Ok(())
}

/// Content-based cleanup with an optional compare-before-delete guard.
pub fn clear_codex_live_auth_for_managed_account_if_unchanged(
    account_id: &str,
    expected_refresh_token: Option<&str>,
) -> Result<(), AppError> {
    let auth_path = get_codex_auth_path();
    let mut removed_matching_auth = false;
    if auth_path.exists() {
        let auth: Value = read_json_file(&auth_path)?;
        if codex_live_auth_is_managed_chatgpt_login(&auth, account_id) {
            if let Some(expected_refresh_token) = expected_refresh_token {
                let current_refresh_token = auth
                    .pointer("/tokens/refresh_token")
                    .and_then(Value::as_str)
                    .map(str::trim);
                if current_refresh_token != Some(expected_refresh_token.trim()) {
                    return Err(AppError::Message(format!(
                        "Codex CLI 账号 {account_id} 的 live 凭据在切换期间已刷新；为避免删除新 refresh token，本次操作已取消，请重试"
                    )));
                }
            }
            delete_file(&auth_path)?;
            removed_matching_auth = true;
        }
    }

    if removed_matching_auth {
        // Once the matching live file is gone, any marker is stale regardless
        // of version or parseability.
        delete_file(&get_codex_managed_oauth_live_auth_marker_path())?;
    } else {
        clear_codex_managed_oauth_live_auth_marker_for_account(account_id)?;
    }
    Ok(())
}

/// 判断给定的 Codex `auth` 是否属于指定的 cc-switch 本地托管账号。
///
/// 原生 `tokens.account_id` 是 workspace ID，可能被多个本地账号共享；因此必须同时
/// 命中 cc-switch marker 中的本地账号 ID，不能只按 auth.json 内容判断。
///
/// 用于 Live 备份剥离：避免把托管账号的可刷新 token 持久化进备份配置。
pub fn codex_live_auth_is_managed_chatgpt_login(auth: &Value, account_id: &str) -> bool {
    codex_auth_matches_recorded_managed_oauth(auth, account_id).unwrap_or(false)
}

/// 读回 Codex CLI 当前 `~/.codex/auth.json` 中属于 `account_id` 的 refresh_token /
/// id_token（仅当磁盘上的登录账号与之一致时）。
///
/// 用于切换回托管 provider 前，采纳 CLI 自行刷新时轮换出的最新 refresh_token，避免
/// 用陈腐 token 覆盖 CLI 的有效登录（“裸跑 codex” 反复切换场景）。
pub fn read_codex_live_auth_refresh_for_account(
    account_id: &str,
) -> Option<(String, Option<String>, Option<i64>)> {
    let account_id = account_id.trim();
    if account_id.is_empty() {
        return None;
    }
    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return None;
    }
    let auth: Value = read_json_file(&auth_path).ok()?;
    // 仅在磁盘上确是「该 account_id 的 ChatGPT 登录」时才采纳其 refresh_token，
    // 避免从非 chatgpt/异常 auth 里误取 token。
    if !codex_live_auth_is_managed_chatgpt_login(&auth, account_id) {
        return None;
    }
    let tokens = auth.get("tokens")?.as_object()?;
    let refresh_token = tokens.get("refresh_token")?.as_str()?.trim().to_string();
    if refresh_token.is_empty() {
        return None;
    }
    let id_token = tokens
        .get("id_token")
        .and_then(|value| value.as_str())
        .map(|token| token.to_string());
    let last_refresh_ms = auth
        .get("last_refresh")
        .and_then(Value::as_str)
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        .map(|value| value.timestamp_millis());
    Some((refresh_token, id_token, last_refresh_ms))
}

/// Read a managed live credential after safely upgrading a legacy marker.
/// v1/v2 markers only identify a workspace, so the manager's persisted
/// id_token must prove the live user's identity before the marker can become
/// authoritative again.
pub(crate) fn read_codex_live_auth_refresh_for_managed_account(
    account_id: &str,
    managed_id_token: Option<&str>,
) -> Result<Option<CodexManagedLiveRefresh>, AppError> {
    let account_id = account_id.trim();
    if account_id.is_empty() {
        return Ok(None);
    }
    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return Ok(None);
    }
    let auth: Value = read_json_file(&auth_path)?;
    migrate_legacy_codex_managed_oauth_live_auth_marker(&auth, account_id, managed_id_token)?;
    if !codex_auth_matches_recorded_managed_oauth(&auth, account_id)? {
        return Ok(None);
    }
    let Some((refresh_token, id_token, last_refresh_ms)) =
        read_codex_live_auth_refresh_for_account(account_id)
    else {
        return Ok(None);
    };
    let access_token = auth
        .pointer("/tokens/access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    let chatgpt_account_id = extract_codex_managed_oauth_account_id(&auth)
        .ok_or_else(|| AppError::Message("Codex live auth 缺少 workspace ID".to_string()))?;
    Ok(Some(CodexManagedLiveRefresh {
        refresh_token,
        id_token,
        access_token,
        last_refresh_ms,
        chatgpt_account_id,
    }))
}

/// Whether Codex is signed in with this same refresh token but has since moved to
/// another workspace: its workspace switch replaces the access token and
/// `account_id` only.
pub(crate) fn codex_live_login_uses_other_workspace(refresh_token: &str, workspace: &str) -> bool {
    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return false;
    }
    let Ok(auth) = read_json_file::<Value>(&auth_path) else {
        return false;
    };
    let token = |key: &str| {
        auth.pointer(&format!("/tokens/{key}"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    token("refresh_token") == Some(refresh_token.trim())
        && token("account_id").is_some_and(|live| live != workspace)
}

/// Keep Codex CLI's live auth in the same refresh-token generation after the
/// manager refreshes a managed account.
///
/// The write is compare-and-swap-like: immediately before replacing auth.json,
/// it verifies that the file still contains the refresh token used for the
/// network request. Codex CLI does not share cc-switch's process lock, so this
/// is a best-effort guard that narrows (but cannot make atomic) the cross-process
/// check-to-replace window.
/// Ownership is local-account scoped through the marker, while auth.json keeps
/// the upstream workspace ID required by Codex.
pub fn sync_codex_managed_oauth_live_auth_after_refresh(
    account_id: &str,
    expected_refresh_token: &str,
    refreshed_auth: &Value,
) -> Result<bool, AppError> {
    let account_id = account_id.trim();
    let expected_refresh_token = expected_refresh_token.trim();
    if account_id.is_empty() || expected_refresh_token.is_empty() {
        return Ok(false);
    }

    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return Ok(false);
    }
    let current_auth: Value = read_json_file(&auth_path)?;
    if !codex_live_auth_is_managed_chatgpt_login(&current_auth, account_id) {
        return Ok(false);
    }
    let current_refresh_token = current_auth
        .pointer("/tokens/refresh_token")
        .and_then(Value::as_str)
        .map(str::trim);
    if current_refresh_token != Some(expected_refresh_token) {
        return Ok(false);
    }

    let marker_path = get_codex_managed_oauth_live_auth_marker_path();
    let was_recorded_managed = marker_path.exists()
        && codex_auth_matches_recorded_managed_oauth(&current_auth, account_id)?;

    write_json_file_private(&auth_path, refreshed_auth)?;
    if was_recorded_managed {
        record_codex_managed_oauth_live_auth(refreshed_auth, account_id)?;
    }
    Ok(true)
}

const CODEX_UNMANAGED_MCP_SERVERS: &[&str] = &["node_repl", "computer-use"];

/// Codex 自己生成和更新的 MCP 条目（如 `node_repl`、`computer-use`）。
/// 它们指向 Codex 自带或版本化的运行时路径，Codex 升级或启停功能后会自行更新，
/// 因此不能由 CC Switch 的数据库快照接管。
pub(crate) fn is_codex_unmanaged_mcp_server(id: &str) -> bool {
    CODEX_UNMANAGED_MCP_SERVERS.contains(&id)
}

/// 整文件重写 `config.toml` 时保留 Codex 自管 MCP 的 live 状态。
///
/// 只从 live 复制当前仍存在的条目；live 已删除时不会用旧快照把它复活。
/// 普通用户 MCP 不受影响。
pub(crate) fn preserve_codex_unmanaged_mcp_servers(
    live_text: &str,
    proposed_text: &str,
) -> Result<String, AppError> {
    let mut proposed = proposed_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::McpValidation(format!("解析 proposed config.toml 失败: {e}")))?;
    let live = if live_text.trim().is_empty() {
        DocumentMut::new()
    } else {
        live_text
            .parse::<DocumentMut>()
            .map_err(|e| AppError::McpValidation(format!("解析 live config.toml 失败: {e}")))?
    };

    for id in CODEX_UNMANAGED_MCP_SERVERS {
        remove_mcp_entry_from_doc(&mut proposed, id);
        if let Some(entry) = live
            .get("mcp_servers")
            .and_then(|servers| servers.get(id))
            .cloned()
        {
            let servers = ensure_mcp_table(proposed.as_table_mut(), "mcp_servers");
            servers.insert(id, entry);
        }
        if let Some(entry) = live
            .get("mcp")
            .and_then(|mcp| mcp.get("servers"))
            .and_then(|servers| servers.get(id))
            .cloned()
        {
            let mcp = ensure_mcp_table(proposed.as_table_mut(), "mcp");
            let servers = ensure_mcp_table(mcp, "servers");
            servers.insert(id, entry);
        }
    }

    Ok(proposed.to_string())
}

fn remove_mcp_entry_from_doc(doc: &mut DocumentMut, id: &str) {
    if let Some(servers) = doc
        .get_mut("mcp_servers")
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        servers.remove(id);
    }
    if let Some(servers) = doc
        .get_mut("mcp")
        .and_then(|mcp| mcp.get_mut("servers"))
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        servers.remove(id);
    }
}

fn ensure_mcp_table<'a>(
    parent: &'a mut dyn toml_edit::TableLike,
    key: &str,
) -> &'a mut dyn toml_edit::TableLike {
    if parent
        .get(key)
        .and_then(toml_edit::Item::as_table_like)
        .is_none()
    {
        parent.insert(key, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    parent
        .get_mut(key)
        .and_then(toml_edit::Item::as_table_like_mut)
        .expect("MCP table was normalized above")
}

/// 获取 Codex config.toml 路径
pub fn get_codex_config_path() -> PathBuf {
    get_codex_config_dir().join("config.toml")
}

pub fn get_codex_model_catalog_path() -> PathBuf {
    get_codex_config_dir().join(CC_SWITCH_CODEX_MODEL_CATALOG_FILENAME)
}

/// 原子写 Codex 的 `auth.json` 与 `config.toml`，在第二步失败时回滚第一步
#[cfg(test)]
pub fn write_codex_live_atomic(
    auth: &Value,
    config_text_opt: Option<&str>,
) -> Result<(), AppError> {
    let auth_path = get_codex_auth_path();
    let config_path = get_codex_config_path();

    if let Some(parent) = auth_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| AppError::io(parent, e))?;
    }

    // 读取旧内容用于回滚
    let old_auth = if auth_path.exists() {
        Some(fs::read(&auth_path).map_err(|e| AppError::io(&auth_path, e))?)
    } else {
        None
    };
    let _old_config = if config_path.exists() {
        Some(fs::read(&config_path).map_err(|e| AppError::io(&config_path, e))?)
    } else {
        None
    };

    // 准备写入内容。整文件写入口也必须保留 Codex 自管 MCP，避免旧快照或
    // 空配置把 node_repl、computer-use 等自管运行时配置覆盖掉。
    let cfg_text = match config_text_opt {
        Some(s) => s.to_string(),
        None => String::new(),
    };
    let cfg_text = if let Some(old_bytes) = &_old_config {
        let old_text = std::str::from_utf8(old_bytes).map_err(|e| {
            AppError::io(
                &config_path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, e),
            )
        })?;
        preserve_codex_unmanaged_mcp_servers(old_text, &cfg_text)?
    } else {
        cfg_text
    };
    if !cfg_text.trim().is_empty() {
        toml::from_str::<toml::Table>(&cfg_text).map_err(|e| AppError::toml(&config_path, e))?;
    }

    // 第一步：写 auth.json
    write_json_file_private(&auth_path, auth)?;

    // 第二步：写 config.toml（失败则回滚 auth.json）
    if let Err(e) = write_text_file_private(&config_path, &cfg_text) {
        // 回滚 auth.json
        if let Some(bytes) = old_auth {
            let _ = atomic_write_private(&auth_path, &bytes);
        } else {
            let _ = delete_file(&auth_path);
        }
        return Err(e);
    }

    Ok(())
}

/// 读取 `~/.codex/config.toml`，若不存在返回空字符串
pub fn read_codex_config_text() -> Result<String, AppError> {
    let path = get_codex_config_path();
    if path.exists() {
        std::fs::read_to_string(&path).map_err(|e| AppError::io(&path, e))
    } else {
        Ok(String::new())
    }
}

/// `config.toml` 是不是用 `[features] multi_agent_v2` 强制了新版子 agent 工具：写成 `true`，
/// 或写成带 `enabled = true` 的表（codex-rs `features` 的 `FeatureToml`）。Codex 先看它再看
/// 模型目录，打开了它，目录里写的 [`CODEX_CLASSIC_SUBAGENTS`] 就不生效。解析不了时按没有。
pub(crate) fn codex_config_forces_multi_agent_v2(text: &str) -> bool {
    codex_config_feature_enabled(text, "multi_agent_v2")
}

/// `config.toml` 的 `[features] <key>` 是否开启：写成 `true`，或写成带 `enabled = true`
/// 的表（codex-rs `features` 的 `FeatureToml`）。解析不了时按没开。
pub(crate) fn codex_config_feature_enabled(text: &str, key: &str) -> bool {
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return false;
    };
    let Some(item) = doc.get("features").and_then(|features| features.get(key)) else {
        return false;
    };
    item.as_bool()
        .or_else(|| item.get("enabled").and_then(toml_edit::Item::as_bool))
        .unwrap_or(false)
}

/// 对非空的 TOML 文本进行语法校验
pub fn validate_config_toml(text: &str) -> Result<(), AppError> {
    if text.trim().is_empty() {
        return Ok(());
    }
    toml::from_str::<toml::Table>(text)
        .map(|_| ())
        .map_err(|e| AppError::toml(Path::new("config.toml"), e))
}

/// 读取并校验 `~/.codex/config.toml`，返回文本（可能为空）
pub fn read_and_validate_codex_config_text() -> Result<String, AppError> {
    let s = read_codex_config_text()?;
    validate_config_toml(&s)?;
    Ok(s)
}

fn active_codex_model_provider_id(doc: &DocumentMut) -> Option<String> {
    doc.get("model_provider")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

pub(crate) fn is_custom_codex_model_provider_id(id: &str) -> bool {
    // Exact match, mirroring upstream: both the built-in provider lookup and
    // validate_reserved_model_provider_ids are case-sensitive, so `OpenAI`
    // etc. are legitimate custom ids whose tables must receive the token.
    let id = id.trim();
    !id.is_empty() && !CODEX_RESERVED_MODEL_PROVIDER_IDS.contains(&id)
}

fn codex_model_provider_id_with_table_from_config(
    config_text: &str,
) -> Result<Option<String>, AppError> {
    if config_text.trim().is_empty() {
        return Ok(None);
    }

    let doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;
    let Some(provider_id) = active_codex_model_provider_id(&doc) else {
        return Ok(None);
    };
    let has_provider_table = doc
        .get("model_providers")
        .and_then(|item| item.as_table())
        .and_then(|table| table.get(provider_id.as_str()))
        .is_some();
    Ok(has_provider_table.then_some(provider_id))
}

fn rewrite_codex_profile_model_provider_refs(
    doc: &mut DocumentMut,
    source_provider_id: &str,
    stable_provider_id: &str,
) {
    let Some(profiles) = doc
        .get_mut("profiles")
        .and_then(|item| item.as_table_like_mut())
    else {
        return;
    };

    let profile_keys: Vec<String> = profiles.iter().map(|(key, _)| key.to_string()).collect();
    for profile_key in profile_keys {
        let Some(profile_table) = profiles
            .get_mut(&profile_key)
            .and_then(|item| item.as_table_like_mut())
        else {
            continue;
        };
        if profile_table
            .get("model_provider")
            .and_then(|item| item.as_str())
            == Some(source_provider_id)
        {
            profile_table.insert("model_provider", toml_edit::value(stable_provider_id));
        }
    }
}

fn normalize_codex_live_config_model_provider(config_text: &str) -> Result<String, AppError> {
    if config_text.trim().is_empty() {
        return Ok(config_text.to_string());
    }

    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;
    let Some(source_provider_id) = active_codex_model_provider_id(&doc) else {
        return Ok(config_text.to_string());
    };
    let has_source_provider_table = doc
        .get("model_providers")
        .and_then(|item| item.as_table())
        .and_then(|table| table.get(source_provider_id.as_str()))
        .is_some();
    if !has_source_provider_table {
        return Ok(config_text.to_string());
    }

    let stable_provider_id = CC_SWITCH_CODEX_MODEL_PROVIDER_ID.to_string();
    // 用户自己起的 id 原样保留：改名会让记在它下面的会话续不上。
    if stable_provider_id == source_provider_id
        || !crate::live::project::codex::is_cc_switch_route_id(&source_provider_id)
    {
        return Ok(config_text.to_string());
    }

    if let Some(model_providers) = doc
        .get_mut("model_providers")
        .and_then(|item| item.as_table_mut())
    {
        let Some(provider_table) = model_providers.remove(source_provider_id.as_str()) else {
            return Ok(config_text.to_string());
        };
        model_providers[stable_provider_id.as_str()] = provider_table;
    }
    rewrite_codex_profile_model_provider_refs(&mut doc, &source_provider_id, &stable_provider_id);
    doc["model_provider"] = toml_edit::value(stable_provider_id);
    Ok(doc.to_string())
}

pub fn normalize_codex_live_model_provider_bucket() -> Result<bool, AppError> {
    if !get_codex_config_path().exists() {
        return Ok(false);
    }
    let config_text = read_codex_config_text()?;
    let normalized = normalize_codex_live_config_model_provider(&config_text)?;
    if normalized == config_text {
        return Ok(false);
    }
    write_codex_live_config_atomic(Some(&normalized))?;
    Ok(true)
}

pub fn normalize_codex_settings_config_model_provider(
    settings: &mut Value,
    _anchor_config_text: Option<&str>,
) -> Result<(), AppError> {
    let Some(config_text) = settings
        .get("config")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return Ok(());
    };
    let normalized = normalize_codex_live_config_model_provider(&config_text)?;
    if let Some(obj) = settings.as_object_mut() {
        obj.insert("config".to_string(), Value::String(normalized));
    }
    Ok(())
}

fn restore_codex_backfill_model_provider_id(
    config_text: &str,
    template_config_text: &str,
) -> Result<String, AppError> {
    let Some(template_provider_id) =
        codex_model_provider_id_with_table_from_config(template_config_text)?
    else {
        return Ok(config_text.to_string());
    };
    if config_text.trim().is_empty() {
        return Ok(config_text.to_string());
    }

    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;
    let Some(live_provider_id) = active_codex_model_provider_id(&doc) else {
        return Ok(config_text.to_string());
    };
    if live_provider_id == template_provider_id {
        return Ok(config_text.to_string());
    }

    let Some(model_providers) = doc
        .get_mut("model_providers")
        .and_then(|item| item.as_table_mut())
    else {
        return Ok(config_text.to_string());
    };
    let Some(provider_table) = model_providers.remove(live_provider_id.as_str()) else {
        return Ok(config_text.to_string());
    };
    model_providers[template_provider_id.as_str()] = provider_table;
    rewrite_codex_profile_model_provider_refs(&mut doc, &live_provider_id, &template_provider_id);
    doc["model_provider"] = toml_edit::value(template_provider_id);
    Ok(doc.to_string())
}

pub fn restore_codex_settings_config_model_provider_for_backfill(
    settings: &mut Value,
    template_settings: &Value,
) -> Result<(), AppError> {
    let Some(config_text) = settings
        .get("config")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return Ok(());
    };
    let Some(template_config_text) = template_settings.get("config").and_then(Value::as_str) else {
        return Ok(());
    };
    let restored = restore_codex_backfill_model_provider_id(&config_text, template_config_text)?;
    if let Some(obj) = settings.as_object_mut() {
        obj.insert("config".to_string(), Value::String(restored));
    }
    Ok(())
}

/// Write only Codex `config.toml` for provider switching.
///
/// Codex login state lives in `auth.json`; provider routing, endpoint, model,
/// and provider-scoped bearer tokens live in `config.toml`. Provider switches
/// should not overwrite the user's ChatGPT login cache.
pub fn write_codex_live_config_atomic(config_text_opt: Option<&str>) -> Result<(), AppError> {
    let config_path = get_codex_config_path();
    let cfg_text = match config_text_opt {
        Some(config_text) => config_text.to_string(),
        None => String::new(),
    };

    if !cfg_text.trim().is_empty() {
        toml::from_str::<toml::Table>(&cfg_text).map_err(|e| AppError::toml(&config_path, e))?;
    }

    write_text_file_private(&config_path, &cfg_text)
}

pub fn extract_codex_auth_api_key(auth: &Value) -> Option<String> {
    auth.get("OPENAI_API_KEY")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
}

pub fn extract_codex_api_key(auth: Option<&Value>, config_text: Option<&str>) -> Option<String> {
    auth.and_then(extract_codex_auth_api_key)
        .or_else(|| config_text.and_then(extract_codex_experimental_bearer_token))
}

/// Extract the upstream base URL from a Codex `config.toml` string.
///
/// Prefers the active `[model_providers.<model_provider>].base_url`, falling
/// back to a top-level `base_url`. Deliberately never reads a non-active
/// `[model_providers.*]` section — the frontend `extractCodexBaseUrl`
/// (`getRecoverableBaseUrlAssignments`) excludes those too, and a leftover
/// section unrelated to the active provider must not leak into `{{baseUrl}}`.
pub fn extract_codex_base_url(config_text: &str) -> Option<String> {
    let doc = config_text.parse::<toml::Value>().ok()?;
    active_provider_str(&doc, "base_url").map(str::to_string)
}

/// A string field of the active Codex provider: the active
/// `[model_providers.<model_provider>].<key>`, falling back to a top-level
/// `<key>`. A non-active `[model_providers.*]` section is never read.
pub fn active_provider_str<'a>(doc: &'a toml::Value, key: &str) -> Option<&'a str> {
    doc.get("model_provider")
        .and_then(|v| v.as_str())
        .and_then(|active| doc.get("model_providers")?.get(active)?.get(key)?.as_str())
        .or_else(|| doc.get(key)?.as_str())
}

/// `wire_api` values that mean OpenAI Chat Completions, matched trimmed and
/// case-insensitively. The frontend copy is checked against
/// `tests/config/backendConstants.json`.
pub const CHAT_WIRE_APIS: &[&str] = &[
    "chat",
    "chat_completions",
    "chat-completions",
    "openai_chat",
    "openai-chat",
    "openai_chat_completions",
];

/// `wire_api` values that mean Anthropic Messages, matched like [`CHAT_WIRE_APIS`].
pub const ANTHROPIC_WIRE_APIS: &[&str] = &[
    "anthropic",
    "anthropic_messages",
    "anthropic-messages",
    "messages",
    "claude",
];

/// `wire_api` values that mean Gemini Native (`generateContent`), matched like [`CHAT_WIRE_APIS`].
pub const GEMINI_NATIVE_WIRE_APIS: &[&str] = &[
    "gemini_native",
    "gemini-native",
    "gemini",
    "google_generative_ai",
    "google-generative-ai",
];

pub fn is_chat_wire_api(value: &str) -> bool {
    CHAT_WIRE_APIS.contains(&value.trim().to_ascii_lowercase().as_str())
}

pub fn is_anthropic_wire_api(value: &str) -> bool {
    ANTHROPIC_WIRE_APIS.contains(&value.trim().to_ascii_lowercase().as_str())
}

pub fn is_gemini_native_wire_api(value: &str) -> bool {
    GEMINI_NATIVE_WIRE_APIS.contains(&value.trim().to_ascii_lowercase().as_str())
}

pub fn codex_auth_has_login_material(auth: &Value) -> bool {
    let Some(obj) = auth.as_object() else {
        return false;
    };

    obj.iter().any(|(key, value)| {
        if key == "auth_mode" {
            return false;
        }

        if key == "OPENAI_API_KEY" {
            return value
                .as_str()
                .map(str::trim)
                .is_some_and(|token| !token.is_empty());
        }

        match value {
            Value::Null => false,
            Value::String(text) => !text.trim().is_empty(),
            Value::Array(items) => !items.is_empty(),
            Value::Object(map) => !map.is_empty(),
            _ => true,
        }
    })
}

pub fn codex_auth_has_oauth_login_material(auth: &Value) -> bool {
    let Some(obj) = auth.as_object() else {
        return false;
    };

    obj.iter().any(|(key, value)| {
        if key == "auth_mode" || key == "OPENAI_API_KEY" {
            return false;
        }

        match value {
            Value::Null => false,
            Value::String(text) => !text.trim().is_empty(),
            Value::Array(items) => !items.is_empty(),
            Value::Object(map) => !map.is_empty(),
            _ => true,
        }
    })
}

/// The auth mode Codex resolves for an `auth.json` payload
/// (`AuthDotJson::resolved_mode`, `codex-rs/login/src/auth/manager.rs`,
/// 0.153.2): an explicit `auth_mode` wins outright; otherwise presence
/// decides in this order — `personal_access_token`, `bedrock_api_key`,
/// `bedrock_access_keys`, `OPENAI_API_KEY` — and everything else is
/// ChatGPT. Presence is `Option::is_some`, i.e. any non-null value, even an
/// empty one; the material itself is checked afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodexResolvedAuthMode {
    ApiKey,
    Chatgpt,
    ChatgptAuthTokens,
    Headers,
    AgentIdentity,
    PersonalAccessToken,
    BedrockApiKey,
    BedrockAccessKeys,
    /// An `auth_mode` string Codex's serde rejects (`rename_all =
    /// "lowercase"` plus explicit camelCase renames, exact match): the whole
    /// file fails to load, which Codex reports as signed out.
    Unrecognized,
}

fn codex_auth_resolved_mode(auth: &serde_json::Map<String, Value>) -> CodexResolvedAuthMode {
    let present = |key: &str| auth.get(key).is_some_and(|value| !value.is_null());

    // `auth_mode: null` deserializes to `None` (serde default) and falls
    // through to the implicit precedence below.
    if let Some(mode) = auth.get("auth_mode").filter(|value| !value.is_null()) {
        return match mode.as_str() {
            Some("apikey") => CodexResolvedAuthMode::ApiKey,
            Some("chatgpt") => CodexResolvedAuthMode::Chatgpt,
            Some("chatgptAuthTokens") => CodexResolvedAuthMode::ChatgptAuthTokens,
            Some("headers") => CodexResolvedAuthMode::Headers,
            Some("agentIdentity") => CodexResolvedAuthMode::AgentIdentity,
            Some("personalAccessToken") => CodexResolvedAuthMode::PersonalAccessToken,
            Some("bedrockApiKey") => CodexResolvedAuthMode::BedrockApiKey,
            Some("bedrockAccessKeys") => CodexResolvedAuthMode::BedrockAccessKeys,
            _ => CodexResolvedAuthMode::Unrecognized,
        };
    }
    if present("personal_access_token") {
        return CodexResolvedAuthMode::PersonalAccessToken;
    }
    if present("bedrock_api_key") {
        return CodexResolvedAuthMode::BedrockApiKey;
    }
    if present("bedrock_access_keys") {
        return CodexResolvedAuthMode::BedrockAccessKeys;
    }
    if present("OPENAI_API_KEY") {
        return CodexResolvedAuthMode::ApiKey;
    }
    CodexResolvedAuthMode::Chatgpt
}

/// True when Codex would load `auth` as a signed-in OpenAI account for a
/// `requires_openai_auth` provider — the state its login screen and
/// `ConfiguredModelProvider::account_state` (0.149+) go by. The auth mode is
/// resolved exactly as Codex does (`codex_auth_resolved_mode`) and only then
/// is the matching credential checked, so a Bedrock credential outranks a
/// stale `OPENAI_API_KEY` sitting next to it just as it does in Codex, where
/// that probe returns `UnsupportedBedrockApiKeyAuth` and fails TUI startup.
/// Modes Codex cannot load from storage (`headers`, unrecognized) are signed
/// out. The credential must be non-blank (stricter than Codex's `is_some`,
/// erring toward "signed out"); metadata such as `last_refresh` never counts.
pub fn codex_auth_has_openai_account_material(auth: &Value) -> bool {
    let Some(obj) = auth.as_object() else {
        return false;
    };

    let value_present = |value: &Value| match value {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    };
    let has = |key: &str| obj.get(key).is_some_and(value_present);

    match codex_auth_resolved_mode(obj) {
        CodexResolvedAuthMode::ApiKey => extract_codex_auth_api_key(auth).is_some(),
        CodexResolvedAuthMode::PersonalAccessToken => has("personal_access_token"),
        CodexResolvedAuthMode::AgentIdentity => has("agent_identity"),
        CodexResolvedAuthMode::Chatgpt | CodexResolvedAuthMode::ChatgptAuthTokens => obj
            .get("tokens")
            .and_then(Value::as_object)
            .is_some_and(|tokens| {
                ["id_token", "access_token", "refresh_token"]
                    .iter()
                    .any(|key| tokens.get(*key).is_some_and(value_present))
            }),
        CodexResolvedAuthMode::Headers
        | CodexResolvedAuthMode::BedrockApiKey
        | CodexResolvedAuthMode::BedrockAccessKeys
        | CodexResolvedAuthMode::Unrecognized => false,
    }
}

/// Where Codex keeps CLI auth, per the top-level `cli_auth_credentials_store`
/// key (`codex-rs/config/src/types.rs`, serde lowercase; unset = `file`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodexAuthStoreMode {
    /// `auth.json` is the only store — the file decides login state.
    File,
    /// Keyring only; `auth.json` is never read and is deleted after a save.
    Keyring,
    /// Keyring first, `auth.json` as fallback for both load and save.
    Auto,
    /// In-process only; nothing on disk is ever a login.
    Ephemeral,
    /// Unparsable config or a value Codex would reject.
    Unknown,
}

pub(crate) fn codex_config_auth_store_mode(config_text: &str) -> CodexAuthStoreMode {
    if !config_text.contains("cli_auth_credentials_store") {
        return CodexAuthStoreMode::File;
    }
    let Ok(doc) = config_text.parse::<DocumentMut>() else {
        return CodexAuthStoreMode::Unknown;
    };
    match doc
        .get("cli_auth_credentials_store")
        .and_then(|item| item.as_str())
    {
        None => CodexAuthStoreMode::File,
        Some("file") => CodexAuthStoreMode::File,
        Some("keyring") => CodexAuthStoreMode::Keyring,
        Some("auto") => CodexAuthStoreMode::Auto,
        Some("ephemeral") => CodexAuthStoreMode::Ephemeral,
        Some(_) => CodexAuthStoreMode::Unknown,
    }
}

/// True only when the auth carries material Codex itself authenticates with
/// ahead of the API-key fallback: OAuth tokens or another first-class login
/// carrier. Unlike `codex_auth_has_oauth_login_material`, pure metadata such
/// as `last_refresh` or `tokens.account_id` does NOT count — metadata must not
/// shield a stale third-party `OPENAI_API_KEY` from post-switch cleanup.
pub fn codex_auth_has_credential_login_material(auth: &Value) -> bool {
    let Some(obj) = auth.as_object() else {
        return false;
    };

    let value_present = |value: &Value| match value {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    };

    if ["personal_access_token", "agent_identity", "bedrock_api_key"]
        .iter()
        .any(|key| obj.get(*key).is_some_and(value_present))
    {
        return true;
    }

    obj.get("tokens")
        .and_then(Value::as_object)
        .is_some_and(|tokens| {
            ["id_token", "access_token", "refresh_token"]
                .iter()
                .any(|key| tokens.get(*key).is_some_and(value_present))
        })
}

/// True when live `auth.json` is the shape a preserve-off third-party switch
/// leaves behind: an `OPENAI_API_KEY` (possibly alongside metadata like
/// `auth_mode` / `last_refresh`) with no real login credential next to it.
pub fn codex_live_auth_is_stale_third_party_residue(live_auth: &Value) -> bool {
    if codex_auth_has_credential_login_material(live_auth) {
        return false;
    }
    live_auth
        .get("OPENAI_API_KEY")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|key| !key.is_empty())
}

/// After a normal switch to an official provider that carries no login
/// material of its own, delete a live `auth.json` that only holds a stale
/// third-party API key, so Codex shows its login screen instead of sending
/// the wrong key to the official endpoint (401 with no way to re-login).
///
/// Deleting the file — not writing `{}` — is deliberate: Codex resolves an
/// empty object to ChatGPT mode without tokens and errors at bootstrap,
/// while a missing file yields NotAuthenticated and the login screen,
/// matching Codex's own logout.
///
/// Callers must only invoke this after the outgoing provider was
/// successfully backfilled into the DB — that backfill holds the only other
/// copy of the third-party key. The switch backfill intentionally lacks the
/// proxy-side "no credentials in the builtin official row" guard
/// (`services/proxy.rs` `sync_live_config_to_provider`): that asymmetry is
/// what heals official API-key logins into the DB row, and this cleanup's
/// safety depends on it — do not align the two guards.
///
/// Returns Ok(true) when the file was deleted.
pub fn clear_stale_codex_live_auth_after_official_switch(
    db_auth: &Value,
) -> Result<bool, AppError> {
    if codex_auth_has_login_material(db_auth) {
        // A material-carrying official provider gets a full auth write;
        // nothing stale can remain.
        return Ok(false);
    }
    let auth_path = get_codex_auth_path();
    if !auth_path.exists() {
        return Ok(false);
    }
    let live_auth: Value = read_json_file(&auth_path)?;
    if !codex_live_auth_is_stale_third_party_residue(&live_auth) {
        return Ok(false);
    }
    delete_file(&auth_path)?;
    Ok(true)
}

#[cfg_attr(not(test), allow(dead_code))] // 与上游对等保留，Web 运行时暂未接入（仅测试覆盖）
pub fn should_restore_codex_provider_token_for_backfill(
    category: Option<&str>,
    template_settings: &Value,
) -> bool {
    if crate::provider::is_official_category(category) {
        return false;
    }

    let Some(auth) = template_settings.get("auth") else {
        return true;
    };

    let has_provider_api_key = extract_codex_auth_api_key(auth).is_some();
    let has_oauth_login = codex_auth_has_oauth_login_material(auth);
    !has_oauth_login || has_provider_api_key
}

fn parse_codex_positive_u64(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Number(n)) => n.as_u64().filter(|v| *v > 0),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok().filter(|v| *v > 0),
        _ => None,
    }
}

fn extract_codex_top_level_u64(config_text: &str, field: &str) -> Option<u64> {
    let doc = config_text.parse::<toml::Value>().ok()?;
    doc.get(field)
        .and_then(|value| value.as_integer())
        .and_then(|value| u64::try_from(value).ok())
        .filter(|value| *value > 0)
}

fn codex_catalog_input_modalities(
    model: &str,
    declared_modalities: Option<&[String]>,
) -> Vec<String> {
    let modalities = match image_input_capability_from_modalities(model, declared_modalities) {
        ImageInputCapability::Unsupported => &["text"][..],
        ImageInputCapability::Supported | ImageInputCapability::Unknown => &["text", "image"][..],
    };
    let mut modalities: Vec<String> = modalities.iter().map(|item| (*item).to_string()).collect();
    // 音频只认声明，不推断：没声明时 Codex 把音频附件当路径发成文字，请求照常成功；
    // 声明了它才发 `input_audio`，接不了音频的上游会直接拒收。
    let declares_audio = declared_modalities.is_some_and(|items| {
        items
            .iter()
            .any(|item| item.trim().eq_ignore_ascii_case("audio"))
    });
    if declares_audio {
        modalities.push("audio".to_string());
    }
    modalities
}

/// Canonical reasoning effort levels Codex understands, with the same
/// descriptions the official gpt-5.5 template uses. `none` disables thinking.
const CODEX_REASONING_LEVEL_DESCRIPTIONS: &[(&str, &str)] = &[
    ("none", "Disable Thinking"),
    ("minimal", "Minimal reasoning"),
    ("low", "Fast responses with lighter reasoning"),
    (
        "medium",
        "Balances speed and reasoning depth for everyday tasks",
    ),
    ("high", "Greater reasoning depth for complex problems"),
    ("xhigh", "Extra high reasoning depth for complex problems"),
    ("max", "Maximum reasoning depth for the hardest problems"),
    ("ultra", "Ultra reasoning depth"),
];

fn codex_reasoning_level_description(effort: &str) -> Option<&'static str> {
    CODEX_REASONING_LEVEL_DESCRIPTIONS
        .iter()
        .find(|(candidate, _)| *candidate == effort)
        .map(|(_, description)| *description)
}

/// User-declared levels reduced to the canonical efforts Codex understands,
/// in canonical (lowest → highest) order regardless of declaration order.
/// Unknown efforts are dropped so a typo can never produce an entry Codex
/// would reject.
fn codex_canonical_efforts(levels: &[String]) -> Vec<&str> {
    CODEX_REASONING_LEVEL_DESCRIPTIONS
        .iter()
        .filter(|(effort, _)| levels.iter().any(|candidate| candidate == effort))
        .map(|(effort, _)| *effort)
        .collect()
}

/// Build a `supported_reasoning_levels` array from user-declared effort values.
fn codex_supported_reasoning_levels(levels: &[String]) -> Value {
    let entries: Vec<Value> = codex_canonical_efforts(levels)
        .into_iter()
        .map(|effort| {
            let description = codex_reasoning_level_description(effort)
                .expect("canonical effort always has a description");
            json!({ "effort": effort, "description": description })
        })
        .collect();
    json!(entries)
}

/// Apply a per-model reasoning-level override onto a catalog entry. Returns
/// true when the override was applied (so callers can skip further work).
/// `template_default` is the base entry's `default_reasoning_level` (from the
/// profile template or an official vendor entry) used as the fallback when the
/// user did not declare one explicitly.
fn apply_codex_reasoning_level_override(
    entry_obj: &mut serde_json::Map<String, Value>,
    template_default: Option<&str>,
    spec: &CodexCatalogModelSpec,
) -> bool {
    let Some(levels) = spec.reasoning_levels.as_deref() else {
        return false;
    };
    let canonical = codex_canonical_efforts(levels);
    if canonical.is_empty() {
        return false;
    }
    let supported = codex_supported_reasoning_levels(levels);
    entry_obj.insert("supported_reasoning_levels".to_string(), supported);

    // Default: explicit user value wins; otherwise keep the base default when
    // it is still supported; otherwise fall back to the highest supported
    // level in canonical order. All candidates are validated against the
    // canonical set so the default can never reference a dropped effort.
    let default_level = spec
        .default_reasoning_level
        .as_deref()
        .filter(|level| canonical.contains(level))
        .or_else(|| template_default.filter(|level| canonical.contains(level)))
        .or_else(|| canonical.last().copied());
    if let Some(default_level) = default_level {
        entry_obj.insert("default_reasoning_level".to_string(), json!(default_level));
    }
    true
}

/// 持续模式（∞）在官方目录里也是一档，但表单最高只到 ultra，选不了它；用户的档位覆盖
/// 会整表替换，官方条目带的这一档要补回来。
const CODEX_PERSISTENT_EFFORT: &str = "persistent";

fn keep_official_persistent_level(
    entry_obj: &mut serde_json::Map<String, Value>,
    official: &Value,
) {
    let level = official
        .get("supported_reasoning_levels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|level| level.get("effort").and_then(Value::as_str) == Some(CODEX_PERSISTENT_EFFORT));
    if let (Some(level), Some(levels)) = (
        level,
        entry_obj
            .get_mut("supported_reasoning_levels")
            .and_then(Value::as_array_mut),
    ) {
        levels.push(level.clone());
    }
}

/// Explicit, non-empty user instructions override the template / official entry
/// identity. Codex reads `model_messages.instructions_template` first when
/// present, so keep both instruction fields in sync.
fn apply_catalog_base_instructions_override(
    entry: &mut serde_json::Map<String, Value>,
    spec: &CodexCatalogModelSpec,
) {
    let Some(base_instructions) = spec
        .base_instructions
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    entry.insert("base_instructions".to_string(), json!(base_instructions));
    if let Some(messages) = entry
        .get_mut("model_messages")
        .and_then(Value::as_object_mut)
    {
        messages.insert(
            "instructions_template".to_string(),
            json!(base_instructions),
        );
    }
}

fn codex_catalog_model_entry(
    template: &Value,
    spec: &CodexCatalogModelSpec,
    priority: usize,
    profile: CodexCatalogToolProfile,
    default_context_window: u64,
) -> Value {
    let mut entry = template.clone();
    let Some(entry_obj) = entry.as_object_mut() else {
        return json!({});
    };

    let display_name = match spec.display_name.as_deref() {
        Some(name) => name,
        None => {
            if codex_model_is_auto_virtual(&spec.model) {
                crate::proxy::providers::copilot_auto::COPILOT_AUTO_VIRTUAL_DISPLAY_NAME
            } else {
                &spec.model
            }
        }
    };
    let context_window = spec.context_window.unwrap_or(default_context_window);
    entry_obj.insert("slug".to_string(), json!(spec.model));
    // Explicitly configured models must be listed even when the cached template is hidden.
    entry_obj.insert("visibility".to_string(), json!("list"));
    entry_obj.insert("display_name".to_string(), json!(display_name));
    entry_obj.insert("description".to_string(), json!(display_name));
    entry_obj.insert("context_window".to_string(), json!(context_window));
    entry_obj.insert("max_context_window".to_string(), json!(context_window));
    entry_obj.insert("priority".to_string(), json!(1000 + priority));
    entry_obj.insert("additional_speed_tiers".to_string(), json!([]));
    entry_obj.insert("service_tiers".to_string(), json!([]));
    entry_obj.insert("availability_nux".to_string(), Value::Null);
    entry_obj.insert("upgrade".to_string(), Value::Null);

    // Image support is a model capability, not a tool-profile capability.
    // Trust hidden preset metadata first, then the confirmed text-only registry;
    // every unknown model fails open so GPT/relay aliases are never declared
    // text-only merely because a template had a conservative default.
    entry_obj.insert(
        "input_modalities".to_string(),
        json!(codex_catalog_input_modalities(
            &spec.model,
            spec.input_modalities.as_deref(),
        )),
    );

    apply_catalog_base_instructions_override(entry_obj, spec);

    if !matches!(
        profile,
        CodexCatalogToolProfile::ProxyChat | CodexCatalogToolProfile::Copilot
    ) {
        // Native `/responses` and Anthropic gateways reject / drop Codex's freeform
        // `apply_patch` (type=="custom") tool. Strip any key that would make Codex
        // emit a custom/freeform tool, and rely on shell_type="shell_command" for
        // edits. Defensive even though the native template is already clean
        // (guards against template drift / an accidental classic-template clone).
        //
        // NOTE: `base_instructions` is NOT stripped — Codex's catalog parser
        // treats it as a REQUIRED field and refuses to load the file without
        // it ("missing field `base_instructions`"). Explicit per-row overrides
        // were applied above; the template keeps its neutral identity default
        // otherwise.
        for key in [
            "apply_patch_tool_type",
            "web_search_tool_type",
            "tools",
            "model_messages",
        ] {
            entry_obj.remove(key);
        }
        entry_obj.insert("shell_type".to_string(), json!("shell_command"));
        if let Some(parallel) = spec.supports_parallel_tool_calls {
            entry_obj.insert("supports_parallel_tool_calls".to_string(), json!(parallel));
        }
    }
    if profile == CodexCatalogToolProfile::GeminiNative {
        // Gemini Native 走 cc-switch 的代理，Codex 的 `tool_search` / `tool_search_call` /
        // `tool_search_output` 会转成普通函数声明，MCP 和插件工具可以按需加载。Anthropic 保持
        // `false`：对话中途改顶层 `tools` 会过不了 Anthropic 对保留思考的前缀校验（#10951）。
        entry_obj.insert("supports_search_tool".to_string(), json!(true));
    }
    if profile == CodexCatalogToolProfile::Copilot {
        entry_obj.insert(
            "supports_parallel_tool_calls".to_string(),
            json!(spec.supports_parallel_tool_calls.unwrap_or(false)),
        );
    }

    if matches!(
        profile,
        CodexCatalogToolProfile::ProxyChat | CodexCatalogToolProfile::Copilot
    ) {
        // Codex's `original` image detail (full-resolution) is rejected by
        // strict Chat gateways with `400 invalid_request_error`, param
        // `messages.N.content`. Copilot can also select Chat per model, so
        // neither proxy profile may advertise it; Codex keeps to auto/high.
        entry_obj.insert("supports_image_detail_original".to_string(), json!(false));
    }

    // Per-model reasoning levels override the template's conservative
    // none/high default (e.g. a LiteLLM gateway serving a model that accepts
    // low/medium/high/xhigh/max). Applies to every profile.
    let template_default = template
        .get("default_reasoning_level")
        .and_then(|value| value.as_str());
    apply_codex_reasoning_level_override(entry_obj, template_default, spec);

    entry
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct CodexCatalogModelSpec {
    model: String,
    /// Explicit user value only. Entries fall back to the model id — except
    /// official vendor catalog entries, which keep the vendor's display name.
    display_name: Option<String>,
    /// Explicit user value only. Entries fall back to the config's
    /// `model_context_window` (or 128k) — except official vendor catalog
    /// entries, which keep the vendor's declared window.
    context_window: Option<u64>,
    /// Per-row override for `supports_parallel_tool_calls` on native and
    /// Anthropic profiles, and Copilot's conservative false default.
    supports_parallel_tool_calls: Option<bool>,
    /// Hidden per-row capability declaration from built-in provider metadata.
    /// When omitted, all catalog profiles consult the shared text-only model
    /// registry and otherwise default to `["text", "image"]`.
    input_modalities: Option<Vec<String>>,
    /// Per-row override for the native template's `base_instructions` (the
    /// model identity / system preamble). Carries each vendor's OFFICIAL value
    /// (e.g. MiMo "developed by Xiaomi", MiniMax "based on MiniMax-M3"); falls
    /// back to the template default when absent. Only consulted for
    /// `NativeResponses`.
    base_instructions: Option<String>,
    /// Per-row override for the generated catalog's `supported_reasoning_levels`
    /// (e.g. ["none", "low", "medium", "high", "xhigh", "max"]). When omitted
    /// the template's conservative default (none/high) is kept. Consulted for
    /// every profile; the vendor-catalog path applies it on top of the
    /// official entry.
    reasoning_levels: Option<Vec<String>>,
    /// Per-row override for the generated catalog's `default_reasoning_level`.
    /// Only meaningful together with `reasoning_levels`; when absent the
    /// template default is kept if it is still in the list, otherwise the last
    /// (highest) declared level wins.
    default_reasoning_level: Option<String>,
    /// 逐行 Fast（`modelCatalog.models[].fast`），见 [`apply_codex_per_model_tiers`]。
    fast: Option<bool>,
    /// 逐行 Lite（`modelCatalog.models[].lite`），见 [`apply_codex_per_model_tiers`]。
    lite: Option<bool>,
    /// 逐行工具模式（`modelCatalog.models[].toolMode`），取值见 [`CODEX_CATALOG_TOOL_MODES`]，
    /// 只在 `NativeResponses` 下写进目录，见 [`apply_codex_per_model_tiers`]。
    tool_mode: Option<String>,
}

/// 逐行能选的工具模式。Codex 还认 `code_mode`（直接调用和 Code Mode 都给），工具一个不少，
/// 用不上；值不认识时 Codex 当没写。
const CODEX_CATALOG_TOOL_MODES: &[&str] = &["direct", "code_mode_only"];

fn codex_catalog_model_specs(settings: &Value) -> Vec<CodexCatalogModelSpec> {
    let Some(models) = settings
        .get("modelCatalog")
        .and_then(|catalog| catalog.get("models"))
        .and_then(|models| models.as_array())
    else {
        return Vec::new();
    };

    let mut seen = std::collections::HashSet::new();
    let mut specs = Vec::new();

    for model_config in models {
        let Some(model) = model_config
            .get("model")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|model| !model.is_empty())
        else {
            continue;
        };

        if !seen.insert(model.to_string()) {
            continue;
        }

        let display_name = model_config
            .get("displayName")
            .or_else(|| model_config.get("display_name"))
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string);
        let context_window = parse_codex_positive_u64(
            model_config
                .get("contextWindow")
                .or_else(|| model_config.get("context_window")),
        );

        let supports_parallel_tool_calls = model_config
            .get("supportsParallelToolCalls")
            .or_else(|| model_config.get("supports_parallel_tool_calls"))
            .and_then(|value| value.as_bool());
        let input_modalities = model_config
            .get("inputModalities")
            .or_else(|| model_config.get("input_modalities"))
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|items| !items.is_empty());

        let base_instructions = model_config
            .get("baseInstructions")
            .or_else(|| model_config.get("base_instructions"))
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);

        let reasoning_levels = model_config
            .get("reasoningLevels")
            .or_else(|| model_config.get("reasoning_levels"))
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(str::trim)
                    .filter(|level| !level.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|levels| !levels.is_empty());
        let default_reasoning_level = model_config
            .get("defaultReasoningLevel")
            .or_else(|| model_config.get("default_reasoning_level"))
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|level| !level.is_empty())
            .map(str::to_string);

        specs.push(CodexCatalogModelSpec {
            model: model.to_string(),
            display_name,
            context_window,
            supports_parallel_tool_calls,
            input_modalities,
            base_instructions,
            reasoning_levels,
            default_reasoning_level,
            fast: model_config.get("fast").and_then(Value::as_bool),
            lite: model_config.get("lite").and_then(Value::as_bool),
            tool_mode: model_config
                .get("toolMode")
                .or_else(|| model_config.get("tool_mode"))
                .and_then(Value::as_str)
                .filter(|mode| CODEX_CATALOG_TOOL_MODES.contains(mode))
                .map(str::to_string),
        });
    }

    specs
}

/// macOS 桌面版的 bundle 名，新的在前：改名前叫 Codex.app，改名迁移有时会两份都留着
/// （openai/codex#48052），这时 ChatGPT.app 是新的那份。
const CODEX_DESKTOP_APP_BUNDLES: &[&str] = &["ChatGPT.app", "Codex.app"];

/// bundle 里自带的 Codex CLI，新结构在前：`codex-cli/bin/codex` 是指向同目录 `CodexCLI.app`
/// 的垫片脚本，更早的版本直接放在 `Resources/codex`。只装了桌面版的人 PATH 上没有 `codex`，
/// 取 Codex 自带的模型列表只能靠它（#8087）。
const CODEX_DESKTOP_CLI_IN_BUNDLE: &[&str] = &[
    "Contents/Resources/codex-cli/bin/codex",
    "Contents/Resources/codex",
];

/// Linux 桌面版自带的 Codex CLI（相对根目录）：ChatGPT 的 `.deb` 包装在
/// `/usr/lib/chatgpt/resources/codex`（`dpkg -S` 归属 `chatgpt` 包，#10445）。
#[cfg(any(target_os = "linux", test))]
const CODEX_DESKTOP_CLI_LINUX: &[&str] = &["usr/lib/chatgpt/resources/codex"];

/// 新结构的 bundle 里，自带 CLI 的包描述（`version` 字段就是它的版本）。旧结构没有。
const CODEX_DESKTOP_CLI_PACKAGE_IN_BUNDLE: &str = "Contents/Resources/codex-cli/codex-package.json";

/// 应用页显示的 Codex 桌面版。
#[derive(serde::Serialize)]
pub(crate) struct CodexDesktopInstallation {
    pub(crate) path: PathBuf,
    pub(crate) version: Option<String>,
    pub(crate) bundled_cli_version: Option<String>,
}

#[cfg(target_os = "macos")]
fn codex_macos_bundle_installation(bundle: &Path) -> Option<CodexDesktopInstallation> {
    let info = bundle.join("Contents/Info.plist");
    let id = crate::desktop_app::info_plist_string(&info, "CFBundleIdentifier")?;
    if id != "com.openai.codex"
        || !CODEX_DESKTOP_CLI_IN_BUNDLE
            .iter()
            .any(|layout| bundle.join(layout).is_file())
    {
        return None;
    }

    Some(CodexDesktopInstallation {
        path: bundle.to_owned(),
        version: crate::desktop_app::info_plist_string(&info, "CFBundleShortVersionString"),
        bundled_cli_version: codex_bundled_cli_version(bundle),
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn codex_macos_desktop_installation() -> Option<CodexDesktopInstallation> {
    codex_macos_desktop_candidates().next()
}

#[cfg(target_os = "macos")]
fn codex_macos_desktop_candidates() -> impl Iterator<Item = CodexDesktopInstallation> {
    let system_apps = PathBuf::from("/Applications");
    let user_apps = dirs::home_dir().map(|home| home.join("Applications"));
    CODEX_DESKTOP_APP_BUNDLES
        .iter()
        .flat_map(move |name| {
            [
                Some(system_apps.join(name)),
                user_apps.as_ref().map(|root| root.join(name)),
            ]
            .into_iter()
            .flatten()
        })
        .filter_map(|path| codex_macos_bundle_installation(&path))
}

/// 签名确实来自 OpenAI 的那份桌面版。
#[cfg(target_os = "macos")]
pub(crate) fn codex_macos_official_installation() -> Option<CodexDesktopInstallation> {
    codex_macos_desktop_candidates().find(|install| {
        crate::config::macos_has_developer_signature(
            &install.path,
            "com.openai.codex",
            "2DC432GLL2",
        )
    })
}

/// 签名核对过的桌面版自带的 CLI。解析后的真身必须还在这个应用包里。
#[cfg(target_os = "macos")]
pub(crate) fn codex_macos_official_bundled_cli() -> Option<PathBuf> {
    let desktop = codex_macos_official_installation()?;
    let bundle = fs::canonicalize(desktop.path).ok()?;
    CODEX_DESKTOP_CLI_IN_BUNDLE.iter().find_map(|layout| {
        let launcher = bundle.join(layout);
        let real = fs::canonicalize(&launcher).ok()?;
        (real.starts_with(&bundle) && real.is_file()).then_some(launcher)
    })
}

/// 这个 CLI 是不是某个 Codex 桌面版应用包里的。
#[cfg(target_os = "macos")]
pub(crate) fn codex_macos_desktop_for_cli(path: &Path) -> Option<CodexDesktopInstallation> {
    path.ancestors()
        .filter(|ancestor| ancestor.extension().is_some_and(|ext| ext == "app"))
        .find_map(codex_macos_bundle_installation)
}

/// 桌面版自带的 Codex CLI 的版本：
///
/// - macOS：ChatGPT.app / Codex.app 里 `codex-cli/codex-package.json` 的 `version`（读文件）；
/// - Windows：`%LOCALAPPDATA%\OpenAI\Codex\bin` 下装着 `codex.exe` 的版本目录名（微软商店
///   MSIX 包的 `app\resources` 里没有类似 `codex-package.json` 的 CLI 版本文件，这里保持
///   不拉起子进程）；
/// - Linux：ChatGPT `.deb` 包随附的 CLI 装着时跑一次它的 `--version`（#10554）。
///
/// 桌面版自动更新后、用它建新对话之前，Codex 线程里记的还都是旧版本，而只装桌面版的人 PATH
/// 上又没有 `codex`：不看这里就一直按旧版本拉官方模型列表。版本号认不认得由调用方判断。
pub(crate) fn codex_desktop_cli_versions() -> Vec<String> {
    codex_desktop_cli_versions_in(&get_home_dir())
}

fn codex_bundled_cli_version(bundle: &Path) -> Option<String> {
    let bytes = fs::read(bundle.join(CODEX_DESKTOP_CLI_PACKAGE_IN_BUNDLE)).ok()?;
    let package: Value = serde_json::from_slice(&bytes).ok()?;
    package.get("version")?.as_str().map(str::to_owned)
}

fn codex_desktop_cli_versions_in(home: &Path) -> Vec<String> {
    let mut versions = Vec::new();
    for bundle in CODEX_DESKTOP_APP_BUNDLES {
        for applications in [PathBuf::from("/Applications"), home.join("Applications")] {
            versions.extend(codex_bundled_cli_version(&applications.join(bundle)));
        }
    }

    #[cfg(windows)]
    {
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            versions.extend(codex_cli_version_dir_names(
                &PathBuf::from(local_appdata)
                    .join("OpenAI")
                    .join("Codex")
                    .join("bin"),
                "codex.exe",
            ));
        }
    }

    #[cfg(target_os = "linux")]
    versions.extend(linux_desktop_codex_cli_versions(Path::new("/")));

    versions
}

/// `root` 下 Linux 桌面版自带的 Codex CLI 报的版本（装着、`--version` 跑得通的才算）。
/// `root` 只为测试可换（测试用 shell 脚本冒充，只在 Unix 上跑）。
#[cfg(any(target_os = "linux", all(test, unix)))]
fn linux_desktop_codex_cli_versions(root: &Path) -> Vec<String> {
    let mut candidates = Vec::new();
    push_linux_desktop_codex_cli_candidates(&mut candidates, &mut HashSet::new(), root);
    candidates
        .into_iter()
        .filter_map(|candidate| {
            let output = crate::commands::run_program_with_timeout(
                &candidate,
                &["--version"],
                CODEX_CLI_COMMAND_TIMEOUT,
                root,
            )
            .ok()?;
            output
                .status
                .success()
                .then(|| parse_codex_cli_version(&String::from_utf8_lossy(&output.stdout)))
                .flatten()
        })
        .collect()
}

/// `versions_dir` 下装着 `exe` 的子目录名（桌面版按版本号建目录）。
#[cfg(any(windows, test))]
fn codex_cli_version_dir_names(versions_dir: &Path, exe: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(versions_dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join(exe).is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

fn push_codex_cli_candidate(
    candidates: &mut Vec<PathBuf>,
    seen: &mut HashSet<String>,
    candidate: PathBuf,
) {
    #[cfg(windows)]
    let key = candidate.to_string_lossy().to_ascii_lowercase();
    #[cfg(not(windows))]
    let key = candidate.to_string_lossy().into_owned();
    if seen.insert(key) {
        candidates.push(candidate);
    }
}

fn push_existing_codex_cli_candidate(
    candidates: &mut Vec<PathBuf>,
    seen: &mut HashSet<String>,
    candidate: PathBuf,
) {
    if candidate.exists() {
        push_codex_cli_candidate(candidates, seen, candidate);
    }
}

/// 桌面版自带的 Codex CLI 里先用的那个（macOS 新 bundle 优先，Windows 取最新的版本目录），
/// 没装桌面版时为 `None`。给找不到独立 CLI 时的运行时命令兜底（#9850）。
/// macOS 上只用签名核对过的那份，见 [`codex_macos_official_bundled_cli`]。
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) fn codex_desktop_cli() -> Option<PathBuf> {
    codex_desktop_cli_in(&get_home_dir())
}

#[cfg(any(target_os = "windows", target_os = "linux", test))]
fn codex_desktop_cli_in(home: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    push_desktop_codex_cli_candidates(&mut candidates, &mut HashSet::new(), home);
    candidates.into_iter().next()
}

/// 桌面版自带的 CLI：检测不到独立安装的 `codex` 时的兜底（见 [`load_codex_bundled_models`]）。
///
/// - macOS：`/Applications` 和 `~/Applications` 下的 ChatGPT.app、Codex.app，新 bundle
///   排在前面，不管装在哪个目录（别的系统上不存在，自然跳过）；
/// - Windows：先取微软商店 MSIX 安装包（`OpenAI.Codex_*`，按包版本号从高到低）里的
///   `app\resources\codex.exe`，再兜底 `%LOCALAPPDATA%\OpenAI\Codex\bin\<版本>\codex.exe`
///   （按修改时间从新到旧）；
/// - Linux：ChatGPT `.deb` 包里的 `/usr/lib/chatgpt/resources/codex`（见 [`CODEX_DESKTOP_CLI_LINUX`]）。
fn push_desktop_codex_cli_candidates(
    candidates: &mut Vec<PathBuf>,
    seen: &mut HashSet<String>,
    home: &Path,
) {
    for bundle in CODEX_DESKTOP_APP_BUNDLES {
        for applications in [PathBuf::from("/Applications"), home.join("Applications")] {
            for layout in CODEX_DESKTOP_CLI_IN_BUNDLE {
                push_existing_codex_cli_candidate(
                    candidates,
                    seen,
                    applications.join(bundle).join(layout),
                );
            }
        }
    }

    #[cfg(windows)]
    {
        for candidate in collect_windows_msix_codex_cli_candidates_from_roots(
            &windows_msix_codex_package_roots(),
        ) {
            push_codex_cli_candidate(candidates, seen, candidate);
        }
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            push_codex_cli_candidates_newest_first(
                candidates,
                seen,
                &PathBuf::from(local_appdata)
                    .join("OpenAI")
                    .join("Codex")
                    .join("bin"),
                "codex.exe",
            );
        }
    }

    #[cfg(target_os = "linux")]
    push_linux_desktop_codex_cli_candidates(candidates, seen, Path::new("/"));
}

/// `root` 下 Linux 桌面版自带的 Codex CLI（存在的才加）。`root` 只为测试可换。
#[cfg(any(target_os = "linux", test))]
fn push_linux_desktop_codex_cli_candidates(
    candidates: &mut Vec<PathBuf>,
    seen: &mut HashSet<String>,
    root: &Path,
) {
    for relative in CODEX_DESKTOP_CLI_LINUX {
        push_existing_codex_cli_candidate(candidates, seen, root.join(relative));
    }
}

/// `versions_dir` 下各个版本目录里的 `exe`，按它的修改时间从新到旧（相同时按目录名）。
/// 不按目录名排：版本号按字符串比，`0.99.0` 会排在 `0.153.4` 前面。
#[cfg(any(windows, test))]
fn push_codex_cli_candidates_newest_first(
    candidates: &mut Vec<PathBuf>,
    seen: &mut HashSet<String>,
    versions_dir: &Path,
    exe: &str,
) {
    let Ok(entries) = fs::read_dir(versions_dir) else {
        return;
    };

    let mut discovered = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let candidate = entry.path().join(exe);
            let modified = fs::metadata(&candidate).ok()?.modified().ok()?;
            Some((modified, candidate))
        })
        .collect::<Vec<_>>();

    discovered.sort_by(|(a_time, a), (b_time, b)| b_time.cmp(a_time).then_with(|| a.cmp(b)));
    for (_, candidate) in discovered {
        push_codex_cli_candidate(candidates, seen, candidate);
    }
}

#[cfg(any(windows, test))]
const WINDOWS_MSIX_CODEX_PACKAGE_PREFIX: &str = "OpenAI.Codex_";

#[cfg(any(windows, test))]
const WINDOWS_MSIX_CODEX_CLI_IN_PACKAGE: &[&str] = &[
    "app/resources/codex-cli/bin/codex.exe",
    "app/resources/codex.exe",
];

#[cfg(any(windows, test))]
fn is_windows_msix_codex_package_name(name: &str) -> bool {
    name.len() > WINDOWS_MSIX_CODEX_PACKAGE_PREFIX.len()
        && name
            .get(..WINDOWS_MSIX_CODEX_PACKAGE_PREFIX.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(WINDOWS_MSIX_CODEX_PACKAGE_PREFIX))
}

#[cfg(any(windows, test))]
fn parse_windows_msix_codex_package_version(name: &str) -> Option<&str> {
    if !is_windows_msix_codex_package_name(name) {
        return None;
    }
    let rest = &name[WINDOWS_MSIX_CODEX_PACKAGE_PREFIX.len()..];
    let version = rest.split('_').next()?;
    (version.contains('.')
        && crate::services::provider::codex_official_models::usable_version(version))
    .then_some(version)
}

/// 微软商店 MSIX 包里自带的 CLI：按包版本号从高到低（解析不出版本的排后面），同版本按修改时间
/// 从新到旧，再按包内布局（新结构在前）。
#[cfg(any(windows, test))]
fn collect_windows_msix_codex_cli_candidates_from_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut ranked = Vec::new();
    for root in roots {
        let pkg_version = root
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(parse_windows_msix_codex_package_version)
            .map(str::to_string);
        for (layout_idx, relative) in WINDOWS_MSIX_CODEX_CLI_IN_PACKAGE.iter().enumerate() {
            let candidate = root.join(relative);
            if candidate.is_file() {
                let modified = fs::metadata(&candidate)
                    .ok()
                    .and_then(|m| m.modified().ok());
                ranked.push((pkg_version.clone(), modified, layout_idx, candidate));
            }
        }
    }
    ranked.sort_by(
        |(a_ver, a_time, a_layout, a_path), (b_ver, b_time, b_layout, b_path)| {
            let ver_ord = match (a_ver.as_deref(), b_ver.as_deref()) {
                (Some(a), Some(b)) => {
                    crate::services::provider::codex_official_models::compare_versions(b, a)
                }
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            };
            ver_ord
                .then_with(|| b_time.cmp(a_time))
                .then_with(|| a_layout.cmp(b_layout))
                .then_with(|| a_path.cmp(b_path))
        },
    );
    ranked.into_iter().map(|(_, _, _, path)| path).collect()
}

/// 当前用户装的 `OpenAI.Codex_*` MSIX 包的安装目录（注册表 AppModel 仓库里的 `PackageRootFolder`）。
#[cfg(windows)]
fn windows_msix_codex_package_roots() -> Vec<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const PACKAGES_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    let Ok(packages) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(PACKAGES_SUBKEY) else {
        return Vec::new();
    };

    let mut roots = Vec::new();
    for subkey_name in packages.enum_keys().filter_map(Result::ok) {
        if !is_windows_msix_codex_package_name(&subkey_name) {
            continue;
        }
        let Ok(pkg_key) = packages.open_subkey(&subkey_name) else {
            continue;
        };
        let Ok(root) = pkg_key.get_value::<String, _>("PackageRootFolder") else {
            continue;
        };
        let trimmed = root.trim();
        if !trimmed.is_empty() {
            roots.push(PathBuf::from(trimmed));
        }
    }
    roots
}

/// 从 `codex --version` 的输出里取版本号（如 `codex-cli 0.171.0-alpha.13.2`、`codex v0.167.2`）。
/// 只看前几行非空行，跳过 JSON；没有能用的版本号时为 `None`。
fn parse_codex_cli_version(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(5)
        .filter(|line| !line.starts_with('{') && !line.starts_with('['))
        .find_map(|line| {
            line.split_whitespace().find_map(|token| {
                let cleaned = token
                    .trim_matches(|c: char| {
                        !c.is_ascii_alphanumeric() && c != '.' && c != '-' && c != '+'
                    })
                    .trim_start_matches(['v', 'V']);
                (cleaned.contains('.')
                    && crate::services::provider::codex_official_models::usable_version(cleaned))
                .then(|| cleaned.to_string())
            })
        })
}

/// 经典工具契约模板：ProxyChat / Copilot 给第三方模型生成目录条目时复制的骨架。取自 Codex
/// 自带的 gpt-5.5 条目，借的是它那套工具形态（freeform apply_patch、unified_exec、没有
/// `tool_mode` 和 v2 子代理），转换层就是照它写的；名字、窗口、可见性都会被改写，跟调用哪个
/// 模型无关。只用仓库里这份，不读 `models_cache.json` 也不跑 `codex`：官方改了那边的条目
/// （标隐藏、加新工具模式、下线）会悄悄带进第三方模型。Codex 新增解析必需字段时，补进这里和
/// `CODEX_CATALOG_PARSER_REQUIRED_FIELDS`。也是没有 `codex` 时唯一的官方 gpt-5.5 条目。
fn load_codex_classic_tool_template() -> Value {
    let text = include_str!("resources/gpt5_5_template.json");
    serde_json::from_str(text).expect("bundled classic tool template must be valid JSON")
}

/// Bundled clean template for native `/responses` providers. Unlike the
/// classic tool template it carries NO freeform `apply_patch` / `web_search` tool
/// declarations and no GPT-5 base_instructions, so Codex never emits a
/// `type=="custom"` tool that native gateways (MiMo/MiniMax/…) reject. Edits
/// flow through `shell_type="shell_command"` instead. We deliberately do NOT
/// fall back to the classic tool template here (that would reintroduce its
/// freeform apply_patch).
fn load_codex_native_responses_template() -> Value {
    let text = include_str!("resources/codex_native_responses_template.json");
    serde_json::from_str(text).expect("bundled codex native responses template must be valid JSON")
}

/// Hosts whose native `/responses` gateway publishes an OFFICIAL Codex model
/// catalog (models.json) that cc-switch mirrors verbatim. Matched against
/// `base_url` ONLY — deliberately NOT by model brand, unlike
/// `CODEX_WEB_SEARCH_REJECT_MODEL_PREFIXES`: the official entries GRANT
/// capabilities (freeform `apply_patch`, vendor harness), and an aggregator
/// merely hosting the same model may not honor them. The safe failure
/// direction for aggregators is the neutral template (degraded but working);
/// wrongly granting freeform apply_patch would reintroduce the custom-tool
/// rejection bug.
const CODEX_DEEPSEEK_OFFICIAL_CATALOG_HOSTS: &[&str] = &["deepseek.com"];

/// Catalog from DeepSeek's official Codex setup script v1.7.0
/// (api-docs.deepseek.com/quick_start/agent_integrations/codex).
fn load_codex_deepseek_official_catalog_models() -> Vec<Value> {
    let text = include_str!("resources/codex_deepseek_catalog_template.json");
    let catalog: Value =
        serde_json::from_str(text).expect("bundled DeepSeek official catalog must be valid JSON");
    catalog
        .get("models")
        .and_then(|models| models.as_array())
        .cloned()
        .unwrap_or_default()
}

/// Official vendor catalog entries for the provider in `config_text`, if its
/// gateway ships one. Only the `NativeResponses` profile qualifies: ProxyChat
/// runs through cc-switch's converter (classic tool template contract) and the
/// Anthropic transform drops custom tools, so both must keep their existing
/// templates. Host-driven like the web_search blacklist, so existing providers
/// pick it up on their next switch without a re-save.
fn codex_official_vendor_catalog_models(
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> Option<Vec<Value>> {
    if profile != CodexCatalogToolProfile::NativeResponses {
        return None;
    }
    let base_url = extract_codex_base_url(config_text)?.to_ascii_lowercase();
    if CODEX_DEEPSEEK_OFFICIAL_CATALOG_HOSTS
        .iter()
        .any(|host| base_url.contains(host))
    {
        let models = load_codex_deepseek_official_catalog_models();
        if !models.is_empty() {
            return Some(models);
        }
    }
    None
}

/// Build one catalog entry from an official vendor catalog: match the user's
/// model id against the vendor entries by slug; an unknown id clones the
/// vendor's first (flagship) entry so it keeps the gateway's capability
/// profile without impersonating the flagship. The official entry is
/// authoritative — no tool-profile stripping — but explicit per-row user
/// overrides still win.
fn codex_vendor_catalog_model_entry(
    vendor_models: &[Value],
    spec: &CodexCatalogModelSpec,
    priority: usize,
) -> Value {
    let matched = vendor_models.iter().find(|entry| {
        entry
            .get("slug")
            .and_then(|slug| slug.as_str())
            .is_some_and(|slug| slug.eq_ignore_ascii_case(&spec.model))
    });
    let mut entry = match matched {
        Some(found) => found.clone(),
        None => vendor_models.first().cloned().unwrap_or_else(|| json!({})),
    };
    // Capture before the mutable borrow: the vendor entry's own default is the
    // fallback when the user declares reasoning levels without a default.
    let vendor_default = entry
        .get("default_reasoning_level")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let Some(entry_obj) = entry.as_object_mut() else {
        return json!({});
    };

    if matched.is_none() {
        let display_name = spec.display_name.as_deref().unwrap_or(&spec.model);
        entry_obj.insert("slug".to_string(), json!(spec.model));
        entry_obj.insert("display_name".to_string(), json!(display_name));
        entry_obj.insert("description".to_string(), json!(display_name));
        entry_obj.insert("priority".to_string(), json!(1000 + priority));
        // Unknown model: don't inherit the flagship entry's modalities —
        // resolve from the registry/fail-open logic instead, so a vision
        // variant (e.g. deepseek-v4-flash-vision-exp) is not declared
        // text-only merely because the flagship is.
        entry_obj.insert(
            "input_modalities".to_string(),
            json!(codex_catalog_input_modalities(
                &spec.model,
                spec.input_modalities.as_deref(),
            )),
        );
    }

    // Explicit user overrides win over the official entry; absent values keep
    // the vendor's declarations (context window, modalities, harness, ...).
    if let Some(display_name) = spec.display_name.as_deref() {
        entry_obj.insert("display_name".to_string(), json!(display_name));
    }
    if let Some(context_window) = spec.context_window {
        entry_obj.insert("context_window".to_string(), json!(context_window));
        entry_obj.insert("max_context_window".to_string(), json!(context_window));
    }
    if let Some(parallel) = spec.supports_parallel_tool_calls {
        entry_obj.insert("supports_parallel_tool_calls".to_string(), json!(parallel));
    }
    if let Some(modalities) = spec.input_modalities.as_deref() {
        entry_obj.insert("input_modalities".to_string(), json!(modalities));
    }
    if let Some(base_instructions) = spec
        .base_instructions
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        entry_obj.insert("base_instructions".to_string(), json!(base_instructions));
    }

    // Per-model reasoning levels win over the official vendor entry too.
    // The vendor file is the base (its own levels stay when no override is
    // declared); its default_reasoning_level is the fallback.
    apply_codex_reasoning_level_override(entry_obj, vendor_default.as_deref(), spec);

    // Defensive: if a future codex parser requires a field the vendor file
    // predates, backfill only whitelisted parser-required keys.
    fill_template_fields_from_static(&mut entry);
    entry
}

/// Fields Codex's external-catalog parser REQUIRES (no serde default): when
/// one is missing Codex rejects the whole catalog file at startup ("missing
/// field ..."). `base_instructions` is the other known required field; the
/// templates always carry it and `codex_catalog_model_entry` handles it.
/// When Codex requires a new field, add it here AND to the static templates.
const CODEX_CATALOG_PARSER_REQUIRED_FIELDS: &[&str] = &[
    "supports_reasoning_summaries",
    // codex 0.148.0 rejects the catalog without it (#6661); official rows from
    // `codex debug models --bundled` and vendor files can lack it.
    "supports_parallel_tool_calls",
];

/// Rows that come from outside this repo (official rows from whichever `codex`
/// binary is on the machine, bundled vendor files) follow their writer's
/// `ModelInfo` shape and cannot be assumed to satisfy the current
/// external-catalog schema (observed live: 0.144.5 requires
/// `supports_reasoning_summaries` while a coexisting build omitted it).
/// Backfill ONLY parser-required fields from the classic tool template:
/// optional capability fields keep their missing-means-default semantics, and
/// existing values always win.
fn fill_template_fields_from_static(template: &mut Value) {
    let static_template = load_codex_classic_tool_template();
    let (Some(template_obj), Some(static_obj)) =
        (template.as_object_mut(), static_template.as_object())
    else {
        return;
    };
    for key in CODEX_CATALOG_PARSER_REQUIRED_FIELDS {
        if !template_obj.contains_key(*key) {
            if let Some(value) = static_obj.get(*key) {
                template_obj.insert((*key).to_string(), value.clone());
            }
        }
    }
}

#[cfg(test)]
fn codex_model_catalog_from_specs(
    specs: &[CodexCatalogModelSpec],
    template: &Value,
    profile: CodexCatalogToolProfile,
    default_context_window: u64,
) -> Value {
    let entries: Vec<Value> = specs
        .iter()
        .enumerate()
        .map(|(index, spec)| {
            codex_catalog_model_entry(template, spec, index, profile, default_context_window)
        })
        .collect();

    json!({ "models": entries })
}

/// 目录/归属判断里的虚拟模型识别：剥掉 `[1M]` 本地标记再比较，行内模型带标记时
/// 不另立目录条目，也不影响虚拟项的补发。
fn codex_model_is_auto_virtual(model: &str) -> bool {
    crate::proxy::model_mapper::strip_one_m_suffix_for_upstream(model)
        == crate::proxy::providers::copilot_auto::COPILOT_AUTO_VIRTUAL_MODEL_ID
}

fn codex_auto_virtual_spec() -> CodexCatalogModelSpec {
    CodexCatalogModelSpec {
        model: crate::proxy::providers::copilot_auto::COPILOT_AUTO_VIRTUAL_MODEL_ID.to_string(),
        display_name: Some(
            crate::proxy::providers::copilot_auto::COPILOT_AUTO_VIRTUAL_DISPLAY_NAME.to_string(),
        ),
        ..CodexCatalogModelSpec::default()
    }
}

/// User-configured model catalogue plus the top-level Copilot model. Auto is included only
/// when explicitly present in the model catalogue or selected as the top-level model; the
/// account-specific capability gate is applied by the form when it builds that catalogue.
fn codex_model_catalog_from_settings(
    settings: &Value,
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> Result<Option<Value>, AppError> {
    let mut specs = codex_catalog_model_specs(settings);
    let top_model = codex_top_level_model(config_text);
    if let Some(ref model) = top_model {
        if codex_model_is_auto_virtual(model)
            && !specs.iter().any(|s| codex_model_is_auto_virtual(&s.model))
        {
            specs.insert(0, codex_auto_virtual_spec());
        }
    }
    if matches!(profile, CodexCatalogToolProfile::Copilot) {
        if let Some(ref model) = top_model {
            if !codex_model_is_auto_virtual(model) && !specs.iter().any(|s| s.model == *model) {
                specs.push(CodexCatalogModelSpec {
                    model: model.clone(),
                    ..CodexCatalogModelSpec::default()
                });
            }
        }
    }
    if specs.is_empty() {
        return Ok(None);
    }

    let mut catalog = codex_catalog_from_specs_for_row(&specs, config_text, profile)?;
    let keep_official_speed_tiers = codex_card_keeps_official_speed_tiers(settings);
    catalog["cc_switch_official_speed_tiers"] = json!(keep_official_speed_tiers);
    if let Some(model) = codex_card_auto_review_model(settings) {
        apply_codex_auto_review_model(&mut catalog, model);
    }
    if keep_official_speed_tiers {
        apply_codex_official_speed_tiers(&mut catalog, config_text, profile);
    }
    if let Some(entries) = catalog.get_mut("models").and_then(Value::as_array_mut) {
        apply_codex_per_model_tiers(entries, &specs, profile);
    }
    Ok(Some(catalog))
}

/// 模型列表里逐行设的 Fast / Lite / 工具模式（`modelCatalog.models[].fast` / `.lite` /
/// `.toolMode`），覆盖旧版卡上的「保留官方 Fast 档」、Lite 的默认值（显式目录行默认不用 Lite）和
/// 模板或官方条目的 `tool_mode`，聚合下也生效。只在原生 Responses 下写进
/// 目录：Chat / Anthropic 转换不认识这些字段。不论哪种格式都留 `cc_switch_*` 标记，编辑当前卡时
/// 从 live 目录反向解析才还原得出用户的选择。
fn apply_codex_per_model_tiers(
    entries: &mut [Value],
    specs: &[CodexCatalogModelSpec],
    profile: CodexCatalogToolProfile,
) {
    let native = profile == CodexCatalogToolProfile::NativeResponses;
    let official = if native && specs.iter().any(|spec| spec.fast == Some(true)) {
        codex_openai_official_models()
    } else {
        Vec::new()
    };
    for (entry, spec) in entries.iter_mut().zip(specs) {
        let Some(obj) = entry.as_object_mut() else {
            continue;
        };
        if let Some(fast) = spec.fast {
            obj.insert("cc_switch_fast".into(), json!(fast));
        }
        if let Some(lite) = spec.lite {
            obj.insert("cc_switch_lite".into(), json!(lite));
        }
        if let Some(mode) = &spec.tool_mode {
            obj.insert("cc_switch_tool_mode".into(), json!(mode));
        }
        if !native {
            continue;
        }
        if let Some(fast) = spec.fast {
            let (service_tiers, speed_tiers) = if fast {
                codex_fast_tiers_for(&spec.model, &official)
            } else {
                (json!([]), json!([]))
            };
            obj.insert("service_tiers".into(), service_tiers);
            obj.insert("additional_speed_tiers".into(), speed_tiers);
        }
        if let Some(lite) = spec.lite {
            obj.insert("use_responses_lite".into(), json!(lite));
        }
        if let Some(mode) = &spec.tool_mode {
            obj.insert("tool_mode".into(), json!(mode));
        }
    }
}

/// 打开 Fast 的行用哪套速度档：命中官方条目且官方带速度档时照搬官方的（同卡上的「保留官方
/// Fast 档」），否则用 Codex 认的最小声明——`priority` 档，Codex 选 Fast 时据此发
/// `service_tier = "priority"`。
fn codex_fast_tiers_for(model: &str, official: &[Value]) -> (Value, Value) {
    let non_empty = |value: Option<&Value>| {
        value
            .filter(|tiers| tiers.as_array().is_some_and(|tiers| !tiers.is_empty()))
            .cloned()
    };
    if let Some(found) = find_codex_official_model(model, official) {
        if let Some(service_tiers) = non_empty(found.get("service_tiers")) {
            let speed_tiers =
                non_empty(found.get("additional_speed_tiers")).unwrap_or_else(|| json!(["fast"]));
            return (service_tiers, speed_tiers);
        }
    }
    (
        json!([{ "id": "priority", "name": "Fast", "description": "Faster responses" }]),
        json!(["fast"]),
    )
}

/// 旧版卡上的「保留官方 Fast 档」（`modelCatalog.officialSpeedTiers`）。界面已改成逐行的
/// Fast（[`apply_codex_per_model_tiers`]）：表单打开旧卡时把它换成 GPT 行的 `fast: true`，
/// 保存后就不再写这个键。没重新保存过的卡（含旧版设备同步来的）仍按它生成目录，和以前一样
/// 只在直连、路由下生效；反向解析也照旧还原它，交给表单去换。
fn codex_card_keeps_official_speed_tiers(settings: &Value) -> bool {
    settings
        .get("modelCatalog")
        .and_then(|catalog| catalog.get("officialSpeedTiers"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 把官方的速度档还给镜像官方的 GPT 行（[`codex_official_model_entry`] 默认清空）。
///
/// Codex 只在目录行声明了这一档时才发 `service_tier`：没声明时 `config.toml` 里的
/// `service_tier = "fast"` 会被略过并打一条警告，声明了就照发 `"priority"`（0.166 实测）。
/// 所以只有后面接官方账号的中转（如 CPA）才该打开，而且打开后之前在官方卡下选过的 Fast
/// 会立刻在这家生效。只认原生 Responses：Chat 转换会把这个字段原样转给不认识它的上游。
fn apply_codex_official_speed_tiers(
    catalog: &mut Value,
    config_text: &str,
    profile: CodexCatalogToolProfile,
) {
    if profile != CodexCatalogToolProfile::NativeResponses
        || codex_official_vendor_catalog_models(config_text, profile).is_some()
    {
        return;
    }
    let Some(entries) = catalog.get_mut("models").and_then(Value::as_array_mut) else {
        return;
    };
    let official = codex_openai_official_models();
    for entry in entries.iter_mut() {
        let Some(slug) = entry.get("slug").and_then(Value::as_str) else {
            continue;
        };
        // 生成时按同一规则找官方条目：找得到的行就是镜像出来的那些。
        let Some(found) = find_codex_official_model(slug, &official) else {
            continue;
        };
        let tiers =
            ["service_tiers", "additional_speed_tiers"].map(|key| (key, found.get(key).cloned()));
        if let Some(obj) = entry.as_object_mut() {
            for (key, value) in tiers {
                if let Some(value) = value {
                    obj.insert(key.to_string(), value);
                }
            }
        }
    }
}

/// 卡上选的自动审批模型（`modelCatalog.autoReviewModel`），空串当作没选。只在直连、路由
/// 下生效：聚合下用聚合设置里的（`settings::codex_stack_auto_review_model`）。
fn codex_card_auto_review_model(settings: &Value) -> Option<&str> {
    settings
        .get("modelCatalog")
        .and_then(|catalog| catalog.get("autoReviewModel"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|model| !model.is_empty())
}

/// Codex 自动审批（Auto Review）用的模型：写进目录每一行的 `auto_review_model_override`。
/// Codex 按主模型那一行的这个字段选审批模型（codex-rs `ext/guardian-reviewer/src/model.rs`），
/// 主模型可以是目录里任何一行，所以每行都写。审批请求和主对话走同一家：直连、路由下只能
/// 选这一家目录里的模型，聚合下可以选别家发布的 `ccs-*` 模型。
///
/// 不写时 Codex 用供应商默认的 `codex-auto-review`，目录里没有它（第三方的目录）就由主模型
/// 自己审批。`model` 不在目录里时不写：Codex 照样会拿这个名字发请求，上游多半不认。
/// 返回是否写了。
pub(crate) fn apply_codex_auto_review_model(catalog: &mut Value, model: &str) -> bool {
    let Some(entries) = catalog.get_mut("models").and_then(Value::as_array_mut) else {
        return false;
    };
    if !entries
        .iter()
        .any(|entry| entry.get("slug").and_then(Value::as_str) == Some(model))
    {
        return false;
    }
    for entry in entries.iter_mut() {
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("auto_review_model_override".to_string(), json!(model));
        }
    }
    true
}

/// Codex 自带的 OpenAI 官方模型列表（`codex debug models --bundled`），给第三方的 GPT
/// 行按模型名找官方条目用。只缓存成功读到的列表。CC Switch 启动后、在应用页升级 Codex
/// 后重读一次（`codex_official_models::reload_bundled`）；在别处升级的，重启 CC Switch 才换新。
#[cfg(not(test))]
static CODEX_OPENAI_OFFICIAL_MODELS_CACHE: std::sync::Mutex<Option<Vec<Value>>> =
    std::sync::Mutex::new(None);

#[cfg(test)]
thread_local! {
    /// 测试里的官方列表（`None` 时只有编译期内置的 gpt-5.5），不跑本机的 `codex`。
    static CODEX_OPENAI_OFFICIAL_MODELS_OVERRIDE: std::cell::RefCell<Option<Vec<Value>>> =
        const { std::cell::RefCell::new(None) };
}

/// 编译期内置的 gpt-5.5：本机没有可用的 `codex` 时唯一的官方条目。
fn codex_static_official_models() -> Vec<Value> {
    normalize_codex_native_rows(vec![load_codex_classic_tool_template()]).unwrap_or_default()
}

/// 和账号无关的 OpenAI 官方模型列表。不用 `models_cache.json`：它是哪个账号、哪个版本
/// 写的证明不了（见 `codex_official_models`）。
#[cfg(not(test))]
fn codex_openai_official_models() -> Vec<Value> {
    // 持锁加载：并发的首次调用排队等结果，不会同时各跑一遍 `codex`；没读到就不缓存。
    use crate::sync_utils::MutexExt;
    let mut cache = CODEX_OPENAI_OFFICIAL_MODELS_CACHE.lock_recover();
    if cache.is_none() {
        *cache = load_codex_bundled_models()
            .ok()
            .and_then(normalize_codex_native_rows);
    }
    cache.clone().unwrap_or_else(codex_static_official_models)
}

#[cfg(test)]
fn codex_openai_official_models() -> Vec<Value> {
    CODEX_OPENAI_OFFICIAL_MODELS_OVERRIDE
        .with(|rows| rows.borrow().clone())
        .unwrap_or_else(codex_static_official_models)
}

fn with_codex_bundled_models<T>(work: impl FnOnce(&mut Option<Vec<Value>>) -> T) -> T {
    #[cfg(not(test))]
    {
        use crate::sync_utils::MutexExt;
        work(&mut CODEX_OPENAI_OFFICIAL_MODELS_CACHE.lock_recover())
    }
    #[cfg(test)]
    CODEX_OPENAI_OFFICIAL_MODELS_OVERRIDE.with(|rows| work(&mut rows.borrow_mut()))
}

/// 有没有读到过 Codex 自带的列表。没有的话第三方 GPT 行只有内置的 gpt-5.5 可对照。
pub(crate) fn codex_bundled_models_loaded() -> bool {
    with_codex_bundled_models(|cache| cache.is_some())
}

/// 换上刚从 Codex 读到的自带列表（校验过的），返回和之前用的是不是不同。
pub(crate) fn replace_codex_bundled_models(rows: Vec<Value>) -> bool {
    with_codex_bundled_models(|cache| {
        let changed = cache.as_ref() != Some(&rows);
        *cache = Some(rows);
        changed
    })
}

/// 测试收尾：同一线程上的下一条用例从「还没读到过列表」开始。
#[cfg(test)]
pub(crate) fn clear_codex_bundled_models() {
    with_codex_bundled_models(|cache| *cache = None);
}

/// 按 Codex 自己查模型信息的规则找官方条目（codex-rs `models-manager/src/manager.rs` 的
/// `construct_model_info_from_candidates`）：先按最长前缀，没有再去掉一层命名空间
/// （`openai/gpt-5.5`）重试；区分大小写。结果就是没有 CC Switch 的目录时 Codex 会用的那条。
fn find_codex_official_model<'a>(model: &str, candidates: &'a [Value]) -> Option<&'a Value> {
    fn longest_prefix<'a>(model: &str, candidates: &'a [Value]) -> Option<&'a Value> {
        candidates
            .iter()
            .filter_map(|candidate| {
                let slug = candidate.get("slug").and_then(Value::as_str)?;
                (!slug.is_empty() && model.starts_with(slug)).then_some((slug.len(), candidate))
            })
            .max_by_key(|(len, _)| *len)
            .map(|(_, candidate)| candidate)
    }

    longest_prefix(model, candidates).or_else(|| {
        let (namespace, suffix) = model.split_once('/')?;
        let simple_namespace = !namespace.is_empty()
            && namespace
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if suffix.contains('/') || !simple_namespace {
            return None;
        }
        longest_prefix(suffix, candidates)
    })
}

/// 第三方供应商上命中官方的 GPT 行：保留官方的提示词和工具，窗口与档位接受显式覆盖，
/// 未配置时保持官方默认。其余只改掉属于官方账号或官方后端的字段。
fn codex_official_model_entry(
    official: &Value,
    model: &str,
    priority: usize,
    profile: CodexCatalogToolProfile,
    context_window: Option<u64>,
    display_name: Option<&str>,
) -> Value {
    let mut entry = official.clone();
    let Some(obj) = entry.as_object_mut() else {
        return json!({});
    };
    // 前缀、命名空间命中的别名（`gpt-5.5-high`）不冒用官方的显示名；用户填的显示名只影响
    // 选择器里的文字，照用。
    if let Some(name) = display_name {
        obj.insert("display_name".to_string(), json!(name));
    } else if obj.get("slug").and_then(Value::as_str) != Some(model) {
        obj.insert("display_name".to_string(), json!(model));
    }
    obj.insert("slug".to_string(), json!(model));
    obj.insert("priority".to_string(), json!(1000 + priority));
    if let Some(window) = context_window {
        obj.insert("context_window".to_string(), json!(window));
        // Codex clamps model_context_window to max_context_window. A stale
        // official maximum would silently cap the user's explicit window.
        obj.insert("max_context_window".to_string(), json!(window));
    }
    // 官方隐藏的条目用户明确写了，也要出现在选择器里。
    obj.insert("visibility".to_string(), json!("list"));
    // 速度档、升级提示归官方账号。
    obj.insert("service_tiers".to_string(), json!([]));
    obj.insert("additional_speed_tiers".to_string(), json!([]));
    obj.insert("availability_nux".to_string(), Value::Null);
    obj.insert("upgrade".to_string(), Value::Null);
    // 第三方不支持 Responses Lite 协议。
    obj.insert("use_responses_lite".to_string(), Value::Bool(false));
    if profile == CodexCatalogToolProfile::ProxyChat {
        // 同 `codex_catalog_model_entry`：严格的 Chat 网关拒收 `original` 精度的图片。
        obj.insert("supports_image_detail_original".to_string(), json!(false));
    }
    entry
}

/// 官方镜像在没有用户覆盖时的样子（反向解析拿它比对）。
fn codex_official_mirror_baseline(official: &Value, model: &str) -> Value {
    codex_official_model_entry(
        official,
        model,
        0,
        CodexCatalogToolProfile::NativeResponses,
        None,
        None,
    )
}

/// 除窗口外，反向解析会保留的显示名、模态、并行工具调用是否和官方镜像一致。
/// 镜像的官方能力不用存回表单，显式窗口、显示名另行还原。用户改过显示名的镜像
/// 仍带官方的 `description`；旧版 ProxyChat 克隆模板时把 `description` 写成显示名，
/// 靠这一点区分，免得把旧行误当镜像、丢掉用户填的窗口。
fn is_codex_official_mirror(entry: &Value, model: &str, official: &Value) -> bool {
    let expected = codex_official_mirror_baseline(official, model);
    // 旧格式只有 base_instructions。提示词和工具也须匹配，避免把 Anthropic
    // 通用模板或从其他模型克隆的 Chat 条目误认成官方镜像。
    if entry
        .get("model_messages")
        .and_then(|messages| messages.get("instructions_template"))
        .is_none()
        && ["base_instructions", "apply_patch_tool_type"]
            .iter()
            .any(|key| entry.get(*key) != expected.get(*key))
    {
        return false;
    }
    let renamed_mirror = entry.get("description") == expected.get("description")
        && entry.get("description") != entry.get("display_name");
    (renamed_mirror || entry.get("display_name") == expected.get("display_name"))
        && ["input_modalities", "supports_parallel_tool_calls"]
            .iter()
            .all(|key| entry.get(*key) == expected.get(*key))
}

fn codex_catalog_from_specs_for_row(
    specs: &[CodexCatalogModelSpec],
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> Result<Value, AppError> {
    let windows = RowWindows::of(config_text);
    // Vendors that publish an OFFICIAL Codex models.json for their native
    // `/responses` gateway get it mirrored verbatim instead of the neutral
    // template: its freeform apply_patch, vendor harness base_instructions and
    // reasoning levels are load-bearing (the harness tells the model to use
    // apply_patch, so catalog and harness must stay consistent).
    if let Some(vendor_models) = codex_official_vendor_catalog_models(config_text, profile) {
        let entries: Vec<Value> = specs
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let mut entry = codex_vendor_catalog_model_entry(&vendor_models, spec, index);
                if windows.window.is_some()
                    || windows.limit.is_some()
                    || spec.context_window.is_some()
                {
                    sink_row_windows(&mut entry, &windows, true);
                }
                entry
            })
            .collect();
        return Ok(json!({ "models": entries }));
    }

    let configured_context_window = windows.window;
    let default_context_window = configured_context_window.unwrap_or(128_000);

    // Native providers use the bundled clean template (no freeform apply_patch);
    // ProxyChat and Copilot clone the bundled classic tool template so their
    // proxy paths retain custom<->function tool support.
    let template = match profile {
        CodexCatalogToolProfile::NativeResponses
        | CodexCatalogToolProfile::Anthropic
        | CodexCatalogToolProfile::GeminiNative => load_codex_native_responses_template(),
        CodexCatalogToolProfile::ProxyChat | CodexCatalogToolProfile::Copilot => {
            load_codex_classic_tool_template()
        }
    };
    // 命中 OpenAI 官方条目的行照搬官方（写了目录之后 Codex 只认文件里的条目，通用模板
    // 会顶掉 GPT 自己的提示词），其余行照旧按模板生成。Responses→Anthropic / Gemini Native
    // 的转换会丢掉官方条目里的 custom 工具，这两条路不照搬。Copilot 仍按自身的目录配置生成，
    // 保留账号模型的上下文窗口和并行工具能力，而不是套用官方 GPT 的能力。
    let official = match profile {
        CodexCatalogToolProfile::Anthropic
        | CodexCatalogToolProfile::GeminiNative
        | CodexCatalogToolProfile::Copilot => Vec::new(),
        CodexCatalogToolProfile::NativeResponses | CodexCatalogToolProfile::ProxyChat => {
            codex_openai_official_models()
        }
    };
    let entries: Vec<Value> = specs
        .iter()
        .enumerate()
        .map(|(index, spec)| {
            let mut entry = match find_codex_official_model(&spec.model, &official) {
                Some(found) => {
                    let mut entry = codex_official_model_entry(
                        found,
                        &spec.model,
                        index,
                        profile,
                        // Match Codex's global override and Stack's sink_row_windows:
                        // a provider-wide window takes precedence over a model's.
                        configured_context_window.or(spec.context_window),
                        spec.display_name.as_deref(),
                    );
                    if let Some(obj) = entry.as_object_mut() {
                        let overridden = apply_codex_reasoning_level_override(
                            obj,
                            found.get("default_reasoning_level").and_then(Value::as_str),
                            spec,
                        );
                        // 只给原生 Responses 补：持续模式发的是 `effort: "disabled"`，转成
                        // Chat 时会被当成关闭思考。
                        if overridden && profile == CodexCatalogToolProfile::NativeResponses {
                            keep_official_persistent_level(obj, found);
                        }
                    }
                    entry
                }
                None => {
                    if profile == CodexCatalogToolProfile::NativeResponses
                        && spec.model.to_ascii_lowercase().starts_with("gpt-")
                    {
                        log::warn!(
                            "Codex catalog model `{}` did not match any official bundled entry (official_count={}); falling back to native responses template",
                            spec.model,
                            official.len()
                        );
                    }
                    codex_catalog_model_entry(
                        &template,
                        spec,
                        index,
                        profile,
                        default_context_window,
                    )
                }
            };
            // ProxyChat aliases such as `gpt-5.5-relay` match the official gpt-5.5
            // entry by prefix, so the template branch alone is not enough. Apply the
            // explicit override after both branches converge.
            if profile == CodexCatalogToolProfile::ProxyChat {
                if let Some(obj) = entry.as_object_mut() {
                    apply_catalog_base_instructions_override(obj, spec);
                }
            }
            // A changed window needs a matching compaction threshold in single-provider
            // catalogs too. Otherwise an official/template threshold can stay at 244800
            // even after the user requests 1M. Keep untouched official defaults intact.
            if windows.window.is_some() || windows.limit.is_some() || spec.context_window.is_some()
            {
                sink_row_windows(&mut entry, &windows, true);
            }
            entry
        })
        .collect();
    Ok(json!({ "models": entries }))
}

fn set_codex_model_catalog_json_field(
    config_text: &str,
    catalog_path: Option<&Path>,
) -> Result<String, AppError> {
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    match catalog_path {
        Some(_) => {
            // Only claim the pointer when it is absent or already cc-switch-owned.
            // A user-managed external catalog file (custom filename or path) is
            // left untouched, mirroring the None arm's ownership rule that
            // `resolve_cc_switch_catalog_path` relies on.
            let is_cc_switch_owned = doc
                .get("model_catalog_json")
                .and_then(|item| item.as_str())
                .map(|path| {
                    Path::new(path).file_name().and_then(|name| name.to_str())
                        == Some(CC_SWITCH_CODEX_MODEL_CATALOG_FILENAME)
                })
                .unwrap_or(true);
            if is_cc_switch_owned {
                doc["model_catalog_json"] =
                    toml_edit::value(CC_SWITCH_CODEX_MODEL_CATALOG_FILENAME);
            }
        }
        None => {
            let should_remove = doc
                .get("model_catalog_json")
                .and_then(|item| item.as_str())
                .map(|path| {
                    Path::new(path).file_name().and_then(|name| name.to_str())
                        == Some(CC_SWITCH_CODEX_MODEL_CATALOG_FILENAME)
                })
                .unwrap_or(false);
            if should_remove {
                doc.as_table_mut().remove("model_catalog_json");
            }
        }
    }

    Ok(doc.to_string())
}

/// Pure toggle for the top-level `web_search` field that turns Codex's built-in
/// web-search tool off. When `disable` is true we write `web_search = "disabled"`
/// (the catalog's `supports_search_tool` does NOT gate this — the request-time
/// tool comes from the config, defaulting on). When false we *remove* the field,
/// but only when it carries cc-switch's own `"disabled"` sentinel, so switching
/// back to a web-search-capable provider re-enables it without clobbering a
/// user's manual setting.
///
/// The caller decides `disable` (see `codex_native_gateway_rejects_web_search`);
/// lifecycle is bound to the cc-switch catalog pointer so the field is set/cleaned
/// up wherever the native catalog is written/removed.
fn set_codex_native_web_search_field(config_text: &str, disable: bool) -> Result<String, AppError> {
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    if disable {
        doc[CODEX_WEB_SEARCH_FIELD] = toml_edit::value(CODEX_WEB_SEARCH_DISABLED);
    } else {
        let owned = doc
            .get(CODEX_WEB_SEARCH_FIELD)
            .and_then(|item| item.as_str())
            == Some(CODEX_WEB_SEARCH_DISABLED);
        if owned {
            doc.as_table_mut().remove(CODEX_WEB_SEARCH_FIELD);
        }
    }

    Ok(doc.to_string())
}

/// Generate Codex `model_catalog_json` from provider settings and inject/remove
/// the top-level TOML field that points Codex to the generated file.
pub fn prepare_codex_config_text_with_model_catalog(
    settings: &Value,
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> Result<String, AppError> {
    let catalog_path = get_codex_model_catalog_path();

    if let Some(catalog) = codex_model_catalog_from_settings(settings, config_text, profile)? {
        let config_text = set_codex_model_catalog_json_field(config_text, Some(&catalog_path))?;
        // Disable web_search only for native gateways on the reject blacklist
        // (MiMo/LongCat/MiniMax by host or model brand; Qwen3-Coder by model).
        // Everything else — relays, DouBao, web-search-capable Qwen models,
        // unknown providers — keeps Codex's default.
        let disable_web_search = match profile {
            // The Responses→Anthropic / Gemini Native transforms silently drop the Codex
            // web_search hosted tool, so always disable it here rather than present a dead tool.
            // Copilot 也不提供 Codex 托管的 web_search 工具
            CodexCatalogToolProfile::Anthropic
            | CodexCatalogToolProfile::GeminiNative
            | CodexCatalogToolProfile::Copilot => true,
            CodexCatalogToolProfile::NativeResponses => {
                codex_native_gateway_rejects_web_search(&config_text)
            }
            CodexCatalogToolProfile::ProxyChat => false,
        };
        let config_text = set_codex_native_web_search_field(&config_text, disable_web_search)?;
        write_json_file(&catalog_path, &catalog)?;
        Ok(config_text)
    } else {
        let config_text = set_codex_model_catalog_json_field(config_text, None)?;
        // Even without a generated catalog, the Responses→Anthropic / Gemini Native transforms
        // drop the Codex web_search hosted tool, so keep the invariant that such a provider
        // never presents it as a dead tool.
        let disable_web_search = matches!(
            profile,
            CodexCatalogToolProfile::Anthropic
                | CodexCatalogToolProfile::GeminiNative
                | CodexCatalogToolProfile::Copilot
        );
        set_codex_native_web_search_field(&config_text, disable_web_search)
    }
}

/// Reverse of `plan_codex_model_catalog`: read the
/// cc-switch–maintained catalog file referenced by `~/.codex/config.toml` and
/// convert it back into the simplified shape the frontend table uses:
/// `{ "models": [{ "model", "displayName"?, "contextWindow"?, hidden overrides... }, ...] }`.
///
/// We only reverse-parse catalogs whose `model_catalog_json` path is the
/// cc-switch–generated file (identified by filename
/// `cc-switch-model-catalog.json`). A user-managed external catalog file is
/// left alone — surfacing its richer structure as the simplified table would
/// be a downgrade we can't safely round-trip.
///
/// `displayName`, `contextWindow`, and `inputModalities` are omitted from the
/// returned entry when the on-disk value matches the fallback that
/// `codex_model_catalog_from_settings` injects for unset inputs (slug for
/// display_name, `model_context_window` or 128_000 for context_window, and the
/// shared confirmed-text-only inference for input modalities). This preserves
/// the "user left it blank" intent across round-trip; an unavoidable edge case
/// is that a user-typed value that happens to equal the fallback also collapses
/// to blank, but the next save writes the same fallback so behavior is stable.
///
/// All failure modes (missing file, parse error, no `model_catalog_json`,
/// entries without `slug`) collapse to `Ok(None)` so callers can treat this
/// as best-effort enrichment without making `read_live_settings` brittle.
/// 模型目录文件读取上限（32 MiB）。目录 JSON 正常只有几百 KiB；超过则视为异常，
/// 避免指向外部大文件时耗尽内存。
const MAX_CODEX_CATALOG_BYTES: u64 = 32 * 1024 * 1024;

pub fn read_codex_model_catalog_simplified_from_live() -> Result<Option<Value>, AppError> {
    let config_text = read_codex_config_text()?;
    let config_dir = get_codex_config_dir();
    let Some(catalog_path) = resolve_cc_switch_catalog_path(&config_text, &config_dir) else {
        return Ok(None);
    };
    if !catalog_path.exists() {
        return Ok(None);
    }
    let catalog_text = match read_limited_string(&catalog_path, MAX_CODEX_CATALOG_BYTES) {
        Ok(text) => text,
        Err(error) => {
            log::warn!(
                "拒绝读取越界或过大的 Codex 模型目录 {}: {error}",
                catalog_path.display()
            );
            return Ok(None);
        }
    };
    Ok(build_simplified_catalog_from_texts(
        &config_text,
        &catalog_text,
    ))
}

/// 安全地读取文件为字符串，并在超过字节上限时返回错误。
pub(crate) fn read_limited_string(path: &Path, max_bytes: u64) -> Result<String, AppError> {
    let metadata = fs::metadata(path).map_err(|error| AppError::io(path, error))?;
    if metadata.len() > max_bytes {
        return Err(AppError::Config(format!(
            "文件 {} 超过大小上限 {} 字节",
            path.display(),
            max_bytes
        )));
    }
    fs::read_to_string(path).map_err(|error| AppError::io(path, error))
}

/// Read the cc-switch Codex model catalog file with a size cap.
#[allow(dead_code)] // 与上游对等保留，Web 暂未接入
pub(crate) fn read_codex_model_catalog_text(path: &Path) -> Result<String, AppError> {
    read_limited_string(path, MAX_CODEX_CATALOG_BYTES)
}

/// Given `config.toml` text, resolve the on-disk path of the cc-switch–owned
/// catalog file (returns `None` if `model_catalog_json` is absent or points at
/// a file we don't own). Relative paths are resolved under `base_dir`;
/// absolute paths must still be inside `base_dir`.
pub(crate) fn resolve_cc_switch_catalog_path(
    config_text: &str,
    base_dir: &Path,
) -> Option<PathBuf> {
    if config_text.trim().is_empty() {
        return None;
    }
    let doc = config_text.parse::<DocumentMut>().ok()?;
    let catalog_path_str = doc
        .get("model_catalog_json")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    let referenced_path = Path::new(catalog_path_str);
    let is_cc_switch_owned = referenced_path.file_name().and_then(|name| name.to_str())
        == Some(CC_SWITCH_CODEX_MODEL_CATALOG_FILENAME);
    if !is_cc_switch_owned {
        return None;
    }

    // 注意（有意的行为变更）：Windows 上 `/…` 形式的旧 WSL 风格 Linux 路径也会
    // 被视为绝对路径，从而在下方的包含性校验中失败——此前这类路径会因无法匹配
    // 生成文件名而回退为按文件名解析、碰巧能工作。可接受：下一次切换供应商时
    // 写入侧会重写指针（原生目录写绝对路径、WSL 形态目录写裸文件名），配置自愈。
    let is_unix_absolute = catalog_path_str.starts_with('/');
    let resolved = if referenced_path.is_absolute() || is_unix_absolute {
        referenced_path.to_path_buf()
    } else {
        base_dir.join(referenced_path)
    };

    if !path_is_within(base_dir, &resolved) {
        log::warn!(
            "Codex model_catalog_json 指向配置目录外: {}（允许目录: {}）",
            resolved.display(),
            base_dir.display()
        );
        return None;
    }

    // 词法包含不等于运行时包含：配置目录内的符号链接（如 ~/.codex/link ->
    // /etc）能让 `link/cc-switch-model-catalog.json` 通过上面的检查，读取却
    // 落到目录外。文件存在时把真实路径 canonicalize 出来再校验一次，并把
    // canonical 路径返回给调用方——后续读取不再经过 symlink 组件。
    if resolved.exists() {
        let canonical = match fs::canonicalize(&resolved) {
            Ok(path) => path,
            Err(error) => {
                log::warn!(
                    "Codex model_catalog_json canonicalize 失败: {}: {error}",
                    resolved.display()
                );
                return None;
            }
        };
        // base 同样 canonicalize，保证两侧前缀一致（Windows \\?\、
        // macOS /tmp -> /private/tmp）；base 失败时退回词法 base——
        // 词法 base 与 canonical 路径比较只会误拒（退化为不读），不会误放。
        let canonical_base = fs::canonicalize(base_dir).unwrap_or_else(|_| base_dir.to_path_buf());
        if !path_is_within(&canonical_base, &canonical) {
            log::warn!(
                "Codex model_catalog_json 经符号链接解析到配置目录外: {} -> {}（允许目录: {}）",
                resolved.display(),
                canonical.display(),
                canonical_base.display()
            );
            return None;
        }
        return Some(canonical);
    }

    Some(resolved)
}

/// Pure reverse-parsing core: convert Codex catalog JSON text back into the
/// frontend's simplified model-mapping shape. Returns `None` when the catalog
/// is unparseable, has no `models` array, or yields zero valid entries.
fn build_simplified_catalog_from_texts(config_text: &str, catalog_text: &str) -> Option<Value> {
    let catalog: Value = serde_json::from_str(catalog_text).ok()?;
    let models = catalog.get("models").and_then(|m| m.as_array())?;

    let default_context_window =
        extract_codex_top_level_u64(config_text, "model_context_window").unwrap_or(128_000);

    let mut official: Option<Vec<Value>> = None;
    // 镜像行默认清空速度档，带着就是卡上开了「保留官方 Fast 档」。
    let mut official_speed_tiers = false;
    let mut entries = Vec::with_capacity(models.len());
    for entry in models {
        let Some(model) = entry
            .get("slug")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        // Stack 模型的行（保留前缀）不属于路由那家，不能进它的编辑表单、再被保存回库里。
        if !matches!(
            crate::mode::stack::decode(&crate::app_config::AppType::Codex, model),
            crate::mode::stack::Decoded::Plain
        ) {
            continue;
        }
        // 官方镜像只还原模型名及窗口、档位的显式差异，不能把官方能力当成用户填的存回库里。
        // 新旧指令字段都可用于识别；通用模板和旧版 Chat 克隆仍需经过下面的镜像比对。
        if entry
            .get("model_messages")
            .and_then(|messages| messages.get("instructions_template"))
            .is_some()
            || entry.get("base_instructions").is_some_and(Value::is_string)
        {
            let official = official.get_or_insert_with(codex_openai_official_models);
            if let Some(found) = find_codex_official_model(model, official)
                .filter(|found| is_codex_official_mirror(entry, model, found))
            {
                let mut restored = json!({ "model": model });
                let fallback_window =
                    extract_codex_top_level_u64(config_text, "model_context_window")
                        .or_else(|| found.get("context_window").and_then(Value::as_u64));
                if let Some(window) = entry
                    .get("context_window")
                    .and_then(Value::as_u64)
                    .filter(|window| *window > 0 && Some(*window) != fallback_window)
                {
                    restored["contextWindow"] = json!(window);
                }
                let mirrored_name = codex_official_mirror_baseline(found, model);
                if let Some(name) = entry
                    .get("display_name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| {
                        !name.is_empty()
                            && *name != model
                            && mirrored_name.get("display_name").and_then(Value::as_str)
                                != Some(*name)
                    })
                {
                    restored["displayName"] = json!(name);
                }
                official_speed_tiers |= entry.get("cc_switch_fast").is_none()
                    && entry
                        .get("additional_speed_tiers")
                        .and_then(Value::as_array)
                        .is_some_and(|tiers| !tiers.is_empty());
                // Compare effort IDs, not descriptions: wording changes in the official
                // catalog must not become sticky user overrides on recovery.
                let efforts = |row: &Value| {
                    row.get("supported_reasoning_levels")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|level| level.get("effort").and_then(Value::as_str))
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                };
                let levels = efforts(entry);
                if !levels.is_empty()
                    && (levels != efforts(found)
                        || entry.get("default_reasoning_level")
                            != found.get("default_reasoning_level"))
                {
                    // 持续模式不是用户填的档位，生成时会按官方条目补回。
                    restored["reasoningLevels"] = levels
                        .into_iter()
                        .filter(|effort| effort != CODEX_PERSISTENT_EFFORT)
                        .collect();
                    if let Some(default) =
                        entry.get("default_reasoning_level").and_then(Value::as_str)
                    {
                        restored["defaultReasoningLevel"] = json!(default);
                    }
                }
                if let Some(lite) = entry.get("cc_switch_lite").and_then(Value::as_bool) {
                    restored["lite"] = json!(lite);
                }
                if let Some(fast) = entry.get("cc_switch_fast").and_then(Value::as_bool) {
                    restored["fast"] = json!(fast);
                }
                if let Some(mode) = entry.get("cc_switch_tool_mode").and_then(Value::as_str) {
                    restored["toolMode"] = json!(mode);
                }
                entries.push(restored);
                continue;
            }
        }

        let mut obj = serde_json::Map::new();
        obj.insert("model".to_string(), json!(model));
        if let Some(lite) = entry.get("cc_switch_lite").and_then(Value::as_bool) {
            obj.insert("lite".into(), json!(lite));
        }
        if let Some(fast) = entry.get("cc_switch_fast").and_then(Value::as_bool) {
            obj.insert("fast".into(), json!(fast));
        }
        if let Some(mode) = entry.get("cc_switch_tool_mode").and_then(Value::as_str) {
            obj.insert("toolMode".into(), json!(mode));
        }

        if let Some(display_name) = entry
            .get("display_name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != model)
        {
            obj.insert("displayName".to_string(), json!(display_name));
        }

        if let Some(context_window) = entry
            .get("context_window")
            .and_then(|v| v.as_u64())
            .filter(|v| *v > 0 && *v != default_context_window)
        {
            obj.insert("contextWindow".to_string(), json!(context_window));
        }

        // Preserve native-profile per-row overrides so a DB-SSOT-missing
        // fallback round-trip doesn't silently drop them.
        if let Some(parallel) = entry
            .get("supports_parallel_tool_calls")
            .and_then(|v| v.as_bool())
        {
            obj.insert("supportsParallelToolCalls".to_string(), json!(parallel));
        }
        if let Some(modalities) = entry.get("input_modalities").and_then(|v| v.as_array()) {
            let mods: Vec<String> = modalities
                .iter()
                .filter_map(|m| m.as_str())
                .map(str::to_string)
                .collect();
            let inferred = codex_catalog_input_modalities(model, None);
            if !mods.is_empty() && mods != inferred {
                obj.insert("inputModalities".to_string(), json!(mods));
            }
        }

        entries.push(Value::Object(obj));
    }

    if entries.is_empty() {
        return None;
    }

    // 卡上选的自动审批模型写在每一行上（见 `apply_codex_auto_review_model`）：这张卡的行都写着
    // 同一个、而且是这张卡自己的模型时才还原。聚合设置写的 `ccs-*` 不属于这张卡。
    let mut overrides = models.iter().filter_map(|entry| {
        let slug = entry.get("slug").and_then(Value::as_str)?.trim();
        matches!(
            crate::mode::stack::decode(&crate::app_config::AppType::Codex, slug),
            crate::mode::stack::Decoded::Plain
        )
        .then(|| {
            entry
                .get("auto_review_model_override")
                .and_then(Value::as_str)
        })
    });
    let auto_review = overrides.next().flatten().filter(|model| {
        overrides.all(|other| other == Some(*model))
            && entries
                .iter()
                .any(|entry| entry.get("model").and_then(Value::as_str) == Some(*model))
    });

    let mut simplified = json!({ "models": entries });
    if let Some(model) = auto_review {
        simplified["autoReviewModel"] = json!(model);
    }
    if catalog
        .get("cc_switch_official_speed_tiers")
        .and_then(Value::as_bool)
        .unwrap_or(official_speed_tiers)
    {
        simplified["officialSpeedTiers"] = json!(true);
    }
    Some(simplified)
}

/// Decide the `config.toml` text to write during a takeover-off restore,
/// projecting the model catalog **only when `settings` carries an inline
/// `modelCatalog`**.
///
/// Restore feeds back a stored backup, and Codex backups come in two shapes that
/// need opposite handling:
///
/// - **Snapshot backup** (`read_codex_live_settings`): `{ auth, config }` with no
///   inline `modelCatalog`. Its `config.toml` text already carries whatever
///   `model_catalog_json` pointer existed at backup time, and the generated
///   catalog file on disk is untouched. Here we must keep the config **raw** —
///   running catalog projection would see "no specs" and strip the live pointer.
/// - **Provider-rebuilt backup** (`update_live_backup_from_provider`): the DB
///   provider's settings, i.e. `{ auth, config (no pointer), modelCatalog
///   (inline DB SSOT) }`. Here the pointer/catalog file must be (re)generated
///   from the inline `modelCatalog`, or the mapping is lost on restore.
///
/// Gating on the presence of the inline `modelCatalog` key routes each shape
/// correctly; an empty inline catalog still projects (and so correctly drops a
/// now-stale pointer), while an absent key leaves the text untouched. This is
/// **orthogonal to auth** — a provider-rebuilt backup can pair an inline
/// `modelCatalog` with empty `auth.json` (the API key living in the config's
/// `experimental_bearer_token`), so the caller must decide config projection
/// independently of whether it writes or deletes `auth.json`.
#[allow(dead_code)] // 与上游对等保留，Web 暂未接入
pub fn prepare_codex_live_config_text_with_optional_catalog(
    settings: &Value,
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> Result<String, AppError> {
    if settings.get("modelCatalog").is_some() {
        prepare_codex_config_text_with_model_catalog(settings, config_text, profile)
    } else {
        Ok(config_text.to_string())
    }
}

/// Extract a provider-scoped `experimental_bearer_token` from Codex `config.toml`.
///
/// Mobile compat: third-party providers may store the API key inside
/// `[model_providers.<id>].experimental_bearer_token` while keeping the
/// user's ChatGPT login cache intact in `auth.json`. Falls back to the
/// top-level `experimental_bearer_token` when no active model provider is set.
pub fn extract_codex_experimental_bearer_token(config_text: &str) -> Option<String> {
    if !config_text.contains("experimental_bearer_token") {
        return None;
    }
    let doc = config_text.parse::<DocumentMut>().ok()?;
    let provider_id = active_codex_model_provider_id(&doc);

    let top_level_token = || {
        doc.get("experimental_bearer_token")
            .and_then(|item| item.as_str())
    };
    let token = match provider_id.as_deref() {
        // `as_table_like` (not `as_table`): user configs may use inline tables
        // (`model_providers = { foo = {...} }`), which `as_table` rejects.
        Some(id) if is_custom_codex_model_provider_id(id) => doc
            .get("model_providers")
            .and_then(|item| item.as_table_like())
            .and_then(|table| table.get(id))
            .and_then(|item| item.as_table_like())
            .and_then(|table| table.get("experimental_bearer_token"))
            .and_then(|item| item.as_str())
            .or_else(top_level_token),
        Some(_) => top_level_token(),
        None => top_level_token(),
    };

    token
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
}

/// Whether a provider's `http_headers` / `env_http_headers` table carries an
/// `Authorization` entry. Header names are case-insensitive on the wire, so
/// match TOML keys case-insensitively too.
fn table_declares_authorization_header(item: Option<&toml_edit::Item>) -> bool {
    item.and_then(|item| item.as_table_like())
        .is_some_and(|table| {
            table
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case("authorization"))
        })
}

/// Whether this provider table resolves its auth from `auth.json` on Codex
/// 0.149. `resolve_provider_auth` short-circuits on `env_key` /
/// `experimental_bearer_token`; with neither,
/// `requires_openai_auth = false` resolves to the unauthenticated provider —
/// it never reads `auth.json`, no matter what the table carries (x-api-key
/// headers, query params, or nothing at all for local servers). Only
/// `requires_openai_auth = true` without a short-circuit falls through to
/// the official login.
///
/// `auth` / `aws` are deliberately NOT short-circuits here: 0.149 validates
/// both as mutually exclusive with `requires_openai_auth` (and `aws` is
/// Bedrock-only anyway), so a `requires_openai_auth = true` table carrying
/// them is a dead config the whole file fails to load with. Treating them
/// as "own credentials" would wave that dead config through the safety
/// gate; flagging it keeps it from being written.
fn codex_provider_table_falls_back_to_official_auth(table: &dyn toml_edit::TableLike) -> bool {
    table
        .get("requires_openai_auth")
        .and_then(|item| item.as_bool())
        .unwrap_or(false)
        && table.get("env_key").is_none()
        && table.get("experimental_bearer_token").is_none()
}

/// Codex 0.149 guard: a provider table that already declares its own
/// credential source must not receive an injected bearer token. `auth` /
/// `aws` sub-tables hard-conflict with `experimental_bearer_token` at
/// deserialization — the whole config.toml fails to parse and Codex refuses
/// to start. `env_key` outranks the token at runtime, so injection buys
/// nothing and only leaks the key into config.toml. An explicit
/// `Authorization` in `http_headers` / `env_http_headers` is how header-auth
/// providers survive on 0.149 — auth is applied after provider headers and
/// would overwrite it.
///
/// `requires_openai_auth` is deliberately NOT part of this guard, and it
/// even disables the header check: without an injected token,
/// `requires_openai_auth = true` routes auth to the preserved `auth.json`
/// OAuth login, which is applied after provider headers and would send the
/// official credentials to the third-party endpoint. The injected token
/// short-circuits that (the preservation-mode bridge contract); a
/// contradictory Authorization header loses either way on 0.149.
fn codex_provider_table_declares_auth(table: &dyn toml_edit::TableLike) -> bool {
    let requires_openai_auth = table
        .get("requires_openai_auth")
        .and_then(|item| item.as_bool())
        .unwrap_or(false);
    table.get("auth").is_some()
        || table.get("aws").is_some()
        || table.get("env_key").is_some()
        || (!requires_openai_auth
            && (table_declares_authorization_header(table.get("http_headers"))
                || table_declares_authorization_header(table.get("env_http_headers"))))
}

/// Whether a config routes requests away from the official provider while
/// offering no custom provider table to carry a bearer token: a custom
/// `model_provider` whose table is missing, or a built-in/unset provider
/// rerouted by a top-level `openai_base_url`. In both shapes the token can
/// only land at the top level, which Codex 0.149 ignores — on a config-only
/// switch the preserved `auth.json` credentials would be sent to the
/// third-party endpoint. Configs without any routing directive are fine:
/// they leave Codex on the official provider, and the top-level token is
/// cc-switch's own record (extract/backfill), never read by Codex.
#[cfg(test)]
fn codex_config_routes_third_party_without_token_slot(config_text: &str) -> bool {
    let Ok(doc) = config_text.parse::<DocumentMut>() else {
        // Syntactically invalid TOML is rejected later by the write validators.
        return false;
    };
    match active_codex_model_provider_id(&doc) {
        Some(id) if is_custom_codex_model_provider_id(&id) => doc
            .get("model_providers")
            .and_then(|item| item.as_table_like())
            .and_then(|table| table.get(&id))
            .and_then(|item| item.as_table_like())
            .is_none(),
        _ => doc
            .get("openai_base_url")
            .and_then(|item| item.as_str())
            .map(str::trim)
            .is_some_and(|url| !url.is_empty()),
    }
}

/// Whether a config with NO injectable API key still routes third-party
/// traffic through the `auth.json` fallback. On 0.149 a custom provider
/// with `requires_openai_auth = true` and no `env_key` /
/// `experimental_bearer_token` short-circuit resolves to whatever `auth.json`
/// holds — under login preservation that is the official OAuth login,
/// applied after provider headers, so even an explicit
/// `http_headers.Authorization` is overwritten and the ChatGPT access
/// token + account id go to the third-party endpoint. A top-level
/// `openai_base_url` reroutes the built-in `openai` provider the same way
/// (other built-ins never read the OAuth login). With a token present the
/// injected bearer short-circuits the fallback instead (bridge contract),
/// so this predicate only matters on the no-token path.
#[cfg(test)]
fn codex_config_falls_back_to_official_auth_for_third_party(config_text: &str) -> bool {
    let Ok(doc) = config_text.parse::<DocumentMut>() else {
        // Syntactically invalid TOML is rejected later by the write validators.
        return false;
    };
    let openai_base_url_reroutes = || {
        doc.get("openai_base_url")
            .and_then(|item| item.as_str())
            .map(str::trim)
            .is_some_and(|url| !url.is_empty())
    };
    match active_codex_model_provider_id(&doc) {
        Some(id) if is_custom_codex_model_provider_id(&id) => doc
            .get("model_providers")
            .and_then(|item| item.as_table_like())
            .and_then(|table| table.get(&id))
            .and_then(|item| item.as_table_like())
            .is_some_and(codex_provider_table_falls_back_to_official_auth),
        Some(id) if id == "openai" => openai_base_url_reroutes(),
        None => openai_base_url_reroutes(),
        // Other reserved built-ins (ollama, lmstudio, bedrock…) have their
        // own auth paths and never fall back to the OAuth login.
        Some(_) => false,
    }
}

/// cc-switch-owned provider id used by the legacy-shape normalization below.
/// Not a Codex reserved id, so an injected token lands inside the table.
const CODEX_MIGRATED_PROVIDER_ID: &str = "cc-switch";

/// Pick the first free cc-switch-owned provider id (`cc-switch`,
/// `cc-switch-2`, …) so migrations never overwrite a user-authored table.
fn first_free_cc_switch_provider_id(model_providers: Option<&dyn toml_edit::TableLike>) -> String {
    let mut candidate = CODEX_MIGRATED_PROVIDER_ID.to_string();
    let mut suffix = 2usize;
    while model_providers.is_some_and(|table| table.get(&candidate).is_some()) {
        candidate = format!("{CODEX_MIGRATED_PROVIDER_ID}-{suffix}");
        suffix += 1;
    }
    candidate
}

/// The reserved built-in ids whose `[model_providers.<id>]` tables make
/// Codex reject the WHOLE config at load (`validate_reserved_model_provider_ids`,
/// present since 0.148, case-sensitive; the bedrock ids are exempt).
const CODEX_STALE_RESERVED_TABLE_IDS: &[&str] = &["openai", "ollama", "lmstudio"];

/// Migrate stale reserved provider tables (`[model_providers.openai]`,
/// `.ollama`, `.lmstudio`). Codex rejects the WHOLE config at load when one
/// of these reserved built-in ids is overridden, so any surviving table
/// means "switch reports success, Codex refuses to start" — older cc-switch
/// takeover projections created exactly these shapes.
///
/// The reserved-id match is EXACT, mirroring upstream: `OpenAI` and other
/// case variants are legitimate custom ids and must not be touched. Each
/// table is renamed losslessly to the first free cc-switch id (nothing
/// proves which of its keys the user cares about), with
/// `wire_api = "responses"` defaulted in — all three built-ins speak
/// Responses on 0.149.
///
/// Route policy: when the renamed table was the active route, a third-party
/// write follows to the migrated id unless the table would resolve its auth
/// from auth.json (`codex_provider_table_falls_back_to_official_auth`) with
/// no injectable token to short-circuit it. Tables that never fall back —
/// own credentials (env_key / experimental_bearer_token),
/// header or query-param auth, or unauthenticated local servers — keep
/// their legitimate route; only a credential-less
/// `requires_openai_auth = true` table without a token snaps back to the
/// built-in provider, because following it would send the preserved OAuth
/// login to a stale address. The renamed table is also normalized into a
/// shape 0.149 will load: `wire_api` forced to "responses" (the chat wire
/// API was removed; any other value fails deserialization of the whole
/// config) and an empty/missing `name` backfilled (rejected at load
/// otherwise, active or not). The shape never loaded since 0.148, so there
/// is no prior behavior to preserve. Official writes never follow — an
/// official card's route belongs to the built-in provider. Returns None
/// when there is nothing to migrate.
fn migrate_stale_reserved_provider_tables(
    config_text: &str,
    official: bool,
    has_token: bool,
) -> Result<Option<String>, AppError> {
    if !config_text.contains("model_providers") {
        return Ok(None);
    }
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    let stale_ids: Vec<&str> = CODEX_STALE_RESERVED_TABLE_IDS
        .iter()
        .copied()
        .filter(|id| {
            doc.get("model_providers")
                .and_then(|item| item.as_table_like())
                .and_then(|table| table.get(id))
                .and_then(|item| item.as_table_like())
                .is_some()
        })
        .collect();
    if stale_ids.is_empty() {
        return Ok(None);
    }

    for stale_id in stale_ids {
        let migrated_id = first_free_cc_switch_provider_id(
            doc.get("model_providers")
                .and_then(|item| item.as_table_like()),
        );
        // `model_provider` unset defaults to the built-in openai provider.
        let table_is_active_route = match active_codex_model_provider_id(&doc) {
            None => stale_id == "openai",
            Some(active) => active == stale_id,
        };

        let Some(model_providers) = doc
            .get_mut("model_providers")
            .and_then(|item| item.as_table_like_mut())
        else {
            return Ok(None);
        };
        let Some(mut stale_item) = model_providers.remove(stale_id) else {
            continue;
        };
        let mut falls_back_to_official = false;
        if let Some(table) = stale_item.as_table_like_mut() {
            // 0.149 removed the chat wire API entirely: `wire_api = "chat"`
            // (or any other non-"responses" value) fails deserialization for
            // the WHOLE config, so normalize unconditionally. These tables
            // never loaded since 0.148 — there is no prior behavior to keep.
            if table.get("wire_api").and_then(|item| item.as_str()) != Some("responses") {
                table.insert("wire_api", toml_edit::value("responses"));
            }
            // Non-bedrock tables with an empty/missing `name` are rejected at
            // load ("provider name must not be empty"), active or not — the
            // legacy update path created name-less tables.
            if table
                .get("name")
                .and_then(|item| item.as_str())
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .is_none()
            {
                table.insert("name", toml_edit::value("Custom"));
            }
            falls_back_to_official = codex_provider_table_falls_back_to_official_auth(&*table);
        }
        model_providers.insert(&migrated_id, stale_item);

        // Follow the rename whenever the table cannot leak the official
        // login: an injected token short-circuits the auth.json fallback,
        // and a table that never falls back (own credentials, header/query
        // auth, or unauthenticated local servers) keeps its legitimate
        // third-party route. Only a credential-less
        // `requires_openai_auth = true` table without a token snaps back to
        // the built-in provider — following it would send the preserved
        // OAuth login to the stale base_url.
        if table_is_active_route && !official && (has_token || !falls_back_to_official) {
            doc["model_provider"] = toml_edit::value(migrated_id.as_str());
        }
    }

    Ok(Some(doc.to_string()))
}

/// Codex 0.149 rejects the WHOLE config at deserialization when any
/// non-Bedrock provider table has an empty/missing `name` — active or not
/// ("provider name must not be empty"). Historic cc-switch updates and
/// hand-written configs created tables carrying only `base_url`, so every
/// live write normalizes custom tables into a loadable shape; the name is
/// cosmetic, so the table id is as good a value as any. Bedrock tables are
/// the opposite: 0.149 only lets them override
/// base_url/auth/http_headers/aws.*, and any other non-default field —
/// `name` included — fails the built-in merge for the whole config, so the
/// reserved ids are skipped entirely.
fn backfill_codex_custom_provider_names(config_text: &str) -> Result<Option<String>, AppError> {
    if !config_text.contains("model_providers") {
        return Ok(None);
    }
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;
    let Some(model_providers) = doc
        .get_mut("model_providers")
        .and_then(|item| item.as_table_like_mut())
    else {
        return Ok(None);
    };

    let ids: Vec<String> = model_providers
        .iter()
        .filter(|(id, item)| {
            is_custom_codex_model_provider_id(id) && item.as_table_like().is_some()
        })
        .map(|(id, _)| id.to_string())
        .collect();
    let mut changed = false;
    for id in ids {
        let Some(table) = model_providers
            .get_mut(&id)
            .and_then(toml_edit::Item::as_table_like_mut)
        else {
            continue;
        };
        if table
            .get("name")
            .and_then(|item| item.as_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .is_none()
        {
            table.insert("name", toml_edit::value(id.as_str()));
            changed = true;
        }
    }
    Ok(changed.then(|| doc.to_string()))
}

/// Codex 0.149 validates EVERY provider table at deserialization — active
/// or not — and rejects the whole config over field combinations it
/// forbids: `aws` outside the two Bedrock built-ins, and a command-backed
/// `auth` combined with `requires_openai_auth` / `env_key` /
/// `experimental_bearer_token` (ModelProviderInfo::validate). None of these
/// can be normalized away (dropping user-authored fields is not ours to
/// do), so the switch path refuses up front with an actionable error
/// instead of writing a config Codex refuses to start on. Deliberately
/// called only from plan_codex_live_write: the gate-less paths (proxy
/// backup/restore) must not fail closed on the user's own backup.
#[cfg(test)]
fn preflight_codex_provider_table_conflicts(config_text: &str) -> Result<(), AppError> {
    if !config_text.contains("model_providers") {
        return Ok(());
    }
    let Ok(doc) = config_text.parse::<DocumentMut>() else {
        // Syntactically invalid TOML is rejected later by the write validators.
        return Ok(());
    };
    let Some(model_providers) = doc
        .get("model_providers")
        .and_then(|item| item.as_table_like())
    else {
        return Ok(());
    };
    for (id, item) in model_providers.iter() {
        let Some(table) = item.as_table_like() else {
            continue;
        };
        let is_bedrock = matches!(id, "amazon-bedrock" | "amazon-bedrock-runtime");
        if !is_bedrock && table.get("aws").is_some() {
            return Err(AppError::localized(
                "provider.codex.config.invalid_provider_table",
                format!(
                    "Codex 0.149 拒绝加载该配置：`aws` 字段仅允许用于内置的 amazon-bedrock / amazon-bedrock-runtime，[model_providers.{id}] 不能携带它。请移除该字段或改用 Bedrock 内置 id"
                ),
                format!(
                    "Codex 0.149 refuses to load this config: `aws` is only supported on the built-in amazon-bedrock / amazon-bedrock-runtime providers, so [model_providers.{id}] must not carry it. Remove the field or use a Bedrock built-in id"
                ),
            ));
        }
        if table.get("auth").is_some() {
            let requires_openai_auth = table
                .get("requires_openai_auth")
                .and_then(|item| item.as_bool())
                .unwrap_or(false);
            let conflict = if requires_openai_auth {
                Some("requires_openai_auth")
            } else if table.get("env_key").is_some() {
                Some("env_key")
            } else if table.get("experimental_bearer_token").is_some() {
                Some("experimental_bearer_token")
            } else {
                None
            };
            if let Some(conflict) = conflict {
                return Err(AppError::localized(
                    "provider.codex.config.invalid_provider_table",
                    format!(
                        "Codex 0.149 拒绝加载该配置：[model_providers.{id}] 的 `auth` 不能与 `{conflict}` 同时存在。请移除其中之一"
                    ),
                    format!(
                        "Codex 0.149 refuses to load this config: `auth` on [model_providers.{id}] cannot be combined with `{conflict}`. Remove one of them"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Rewrite the legacy "reroute the built-in openai provider" shape —
/// `model_provider` unset/"openai" plus a top-level `openai_base_url` — into
/// a custom provider table named `cc-switch`. Before Codex 0.149 this shape
/// worked because the built-in provider read the third-party key from
/// auth.json (ambient auth); auth.json no longer carries third-party keys,
/// so the key needs a provider-scoped slot. The built-in `openai` provider
/// speaks the Responses wire protocol, so the table pins
/// `wire_api = "responses"` and traffic semantics stay unchanged.
fn normalize_codex_legacy_openai_reroute(config_text: &str) -> Result<Option<String>, AppError> {
    if !config_text.contains("openai_base_url") {
        return Ok(None);
    }
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    // Exact match, mirroring upstream: `openai_base_url` reroutes only the
    // built-in provider, and the built-in lookup is case-sensitive — a
    // config routing to `OpenAI` targets a custom table, not the knob.
    let targets_built_in_openai = match active_codex_model_provider_id(&doc) {
        None => true,
        Some(id) => id == "openai",
    };
    if !targets_built_in_openai {
        return Ok(None);
    }
    let Some(base_url) = doc
        .get("openai_base_url")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string)
    else {
        return Ok(None);
    };
    // `model_providers` present but not any table shape (scalar garbage):
    // leave it to the safety gates instead of guessing. Inline tables ARE
    // handled — proxy backup/restore call prepare without the gates, so
    // skipping them would leave the key in a dead top-level field next to
    // live auth.json credentials.
    if let Some(item) = doc.get("model_providers") {
        if item.as_table_like().is_none() {
            return Ok(None);
        }
    }

    // A user-authored table may already claim our id: nothing proves it is
    // ours to overwrite (their headers/query params would be lost and later
    // backfilled into the DB for good), so pick the first free suffixed id
    // instead. Idempotency is unaffected: a normalized config routes to the
    // migrated id, so this function early-returns before reaching here.
    let migrated_id = first_free_cc_switch_provider_id(
        doc.get("model_providers")
            .and_then(|item| item.as_table_like()),
    );

    doc.as_table_mut().remove("openai_base_url");
    doc["model_provider"] = toml_edit::value(migrated_id.as_str());

    // Match the container's own style: a standard table gets a sub-table, an
    // inline `model_providers = { … }` gets an inline member.
    let container_is_inline = doc
        .get("model_providers")
        .is_some_and(|item| item.as_table().is_none());
    if doc.get("model_providers").is_none() {
        let mut table = toml_edit::Table::new();
        table.set_implicit(true);
        doc.insert("model_providers", toml_edit::Item::Table(table));
    }
    let Some(model_providers) = doc
        .get_mut("model_providers")
        .and_then(|item| item.as_table_like_mut())
    else {
        return Ok(None);
    };
    if container_is_inline {
        let mut provider_table = toml_edit::InlineTable::new();
        provider_table.insert("name", "Custom".into());
        provider_table.insert("base_url", base_url.into());
        provider_table.insert("wire_api", "responses".into());
        model_providers.insert(
            &migrated_id,
            toml_edit::Item::Value(toml_edit::Value::InlineTable(provider_table)),
        );
    } else {
        let mut provider_table = toml_edit::Table::new();
        provider_table.insert("name", toml_edit::value("Custom"));
        provider_table.insert("base_url", toml_edit::value(base_url));
        provider_table.insert("wire_api", toml_edit::value("responses"));
        model_providers.insert(&migrated_id, toml_edit::Item::Table(provider_table));
    }

    Ok(Some(doc.to_string()))
}

/// Flip a proxy-managed OAuth card's `requires_openai_auth = true` to
/// `false` on the active custom provider table.
///
/// Such cards (xai_oauth, github_copilot, …) are keyless by design — the
/// local proxy injects the real token per request, and the stored config is
/// only a snapshot of the upstream shape — yet their presets inherited the
/// pre-0.149 template's `requires_openai_auth = true`. Left in place, the
/// keyless safety gate rightly refuses the switch
/// (`provider.codex.config.official_auth_fallback`), and on disk the flag
/// would either send a preserved official login to the third-party endpoint
/// or trap Codex on the login screen. Forcing `false` makes the snapshot
/// honest about its keyless state: 0.149 resolves the provider as
/// unauthenticated and never reads auth.json, so the gate passes on its own
/// merits instead of being exempted. Callers gate on
/// `Provider::uses_proxy_injected_oauth` — `codex_oauth` cards must never
/// come through here, the official login IS their credential.
///
/// Returns `Some(updated)` only when the flag was an explicit `true`;
/// absent/false flags, non-custom routing, and unparsable TOML pass through
/// unchanged (`None`) so downstream validators keep ownership of errors.
pub fn neutralize_codex_official_auth_fallback_for_proxy_oauth(
    config_text: &str,
) -> Option<String> {
    let mut doc = config_text.parse::<DocumentMut>().ok()?;
    let provider_id = active_codex_model_provider_id(&doc)?;
    if !is_custom_codex_model_provider_id(&provider_id) {
        return None;
    }
    let provider_table = doc
        .get_mut("model_providers")
        .and_then(|item| item.as_table_like_mut())
        .and_then(|table| table.get_mut(provider_id.as_str()))
        .and_then(|item| item.as_table_like_mut())?;
    if provider_table
        .get("requires_openai_auth")
        .and_then(|item| item.as_bool())
        != Some(true)
    {
        return None;
    }
    provider_table.insert("requires_openai_auth", toml_edit::value(false));
    Some(doc.to_string())
}

/// Align the active custom provider table's `requires_openai_auth` with the
/// login-preservation setting on a third-party switch.
///
/// On Codex 0.149 the flag never decides request auth for these tables —
/// `resolve_provider_auth` short-circuits on `env_key` /
/// `experimental_bearer_token` before consulting it — but it does drive the
/// login UX: `true` with no login in `auth.json` traps the TUI in the
/// login/onboarding screen (preservation off deletes the file on every
/// third-party switch), while `false` next to a preserved ChatGPT login
/// makes Codex treat the session as logged out (account state hidden, the
/// preserved tokens never refreshed). Stored third-party configs cannot be
/// trusted here: presets and the custom template carried
/// `requires_openai_auth = true` from the pre-0.149 era when auth.json held
/// the third-party key, so the stamp overrides whatever the card says.
///
/// Only tables that short-circuit request auth (`env_key` or an
/// injected/stored `experimental_bearer_token`) are touched. Stamping
/// `true` on a table without a short-circuit would route request auth to
/// the preserved official OAuth login — the exact leak the safety gates
/// refuse — and keyless header-auth or local-server tables must keep their
/// user-authored shape (0.149 keeps them unauthenticated either way).
///
/// `preserve_official_login` is the post-write login state of `auth.json`.
/// The direct-switch plan derives it from the preservation setting (which
/// decides whether the file survives the switch); the takeover writer
/// derives it from the live file itself — takeover never touches
/// `auth.json`, but it no longer owns the file's presence (a
/// preservation-off direct switch deletes it before takeover is enabled),
/// so the stored card's flag cannot be trusted there either.
pub(crate) fn align_codex_requires_openai_auth_with_login_preservation(
    config_text: &str,
    preserve_official_login: bool,
) -> Result<String, AppError> {
    if !config_text.contains("model_providers") {
        return Ok(config_text.to_string());
    }
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;
    let Some(provider_id) = active_codex_model_provider_id(&doc) else {
        return Ok(config_text.to_string());
    };
    if !is_custom_codex_model_provider_id(&provider_id) {
        return Ok(config_text.to_string());
    }
    let Some(provider_table) = doc
        .get_mut("model_providers")
        .and_then(|item| item.as_table_like_mut())
        .and_then(|table| table.get_mut(provider_id.as_str()))
        .and_then(|item| item.as_table_like_mut())
    else {
        return Ok(config_text.to_string());
    };
    let short_circuits_request_auth = provider_table.get("experimental_bearer_token").is_some()
        || provider_table.get("env_key").is_some();
    if !short_circuits_request_auth {
        return Ok(config_text.to_string());
    }
    if provider_table
        .get("requires_openai_auth")
        .and_then(|item| item.as_bool())
        == Some(preserve_official_login)
    {
        return Ok(config_text.to_string());
    }
    provider_table.insert(
        "requires_openai_auth",
        toml_edit::value(preserve_official_login),
    );
    Ok(doc.to_string())
}

fn set_codex_experimental_bearer_token(config_text: &str, token: &str) -> Result<String, AppError> {
    if config_text.trim().is_empty() {
        return Err(AppError::localized(
            "provider.codex.config.missing",
            "Codex 第三方供应商缺少 config.toml 配置，无法写入 bearer token",
            "Codex third-party provider is missing config.toml, cannot write bearer token",
        ));
    }

    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    let Some(provider_id) = active_codex_model_provider_id(&doc) else {
        doc["experimental_bearer_token"] = toml_edit::value(token);
        return Ok(doc.to_string());
    };

    if !is_custom_codex_model_provider_id(&provider_id) {
        // Reserved Codex provider IDs are owned by the CLI. Keep third-party
        // bearer tokens at the top level so we do not shadow built-in tables.
        doc["experimental_bearer_token"] = toml_edit::value(token);
        return Ok(doc.to_string());
    }

    // `as_table_like_mut` (not `as_table_mut`): inline tables would return
    // None and silently divert the token to the top level, where Codex 0.149
    // has no such field and ignores it (401 persists). Same pitfall as
    // `update_codex_toml_field`.
    if let Some(provider_table) = doc
        .get_mut("model_providers")
        .and_then(|item| item.as_table_like_mut())
        .and_then(|table| table.get_mut(provider_id.as_str()))
        .and_then(|item| item.as_table_like_mut())
    {
        if codex_provider_table_declares_auth(&*provider_table) {
            return Ok(config_text.to_string());
        }
        provider_table.insert("experimental_bearer_token", toml_edit::value(token));
        return Ok(doc.to_string());
    }

    doc["experimental_bearer_token"] = toml_edit::value(token);
    Ok(doc.to_string())
}

pub fn remove_codex_experimental_bearer_token_if(
    config_text: &str,
    predicate: impl Fn(&str) -> bool,
) -> Result<String, AppError> {
    if config_text.trim().is_empty() || !config_text.contains("experimental_bearer_token") {
        return Ok(config_text.to_string());
    }

    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    if let Some(provider_id) = active_codex_model_provider_id(&doc) {
        if let Some(provider_table) = doc
            .get_mut("model_providers")
            .and_then(|item| item.as_table_like_mut())
            .and_then(|table| table.get_mut(provider_id.as_str()))
            .and_then(|item| item.as_table_like_mut())
        {
            let should_remove = provider_table
                .get("experimental_bearer_token")
                .and_then(|item| item.as_str())
                .map(str::trim)
                .is_some_and(&predicate);
            if should_remove {
                provider_table.remove("experimental_bearer_token");
            }
        }
    }

    let should_remove_top_level = doc
        .get("experimental_bearer_token")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .is_some_and(&predicate);
    if should_remove_top_level {
        doc.as_table_mut().remove("experimental_bearer_token");
    }
    Ok(doc.to_string())
}

fn remove_codex_experimental_bearer_token(config_text: &str) -> Result<String, AppError> {
    remove_codex_experimental_bearer_token_if(config_text, |_| true)
}

/// 兼容现有代理接管流程：把占位凭据写入 config.toml，而不是覆盖 auth.json。
/// 接管写入占位 bearer：未选择 model_provider 时 Codex 走内置 `openai` 与顶层
/// `openai_base_url`，没有承载 token 的 provider 表；先归一化为 cc-switch 自有的
/// 自定义表，再写入 provider 级 `experimental_bearer_token`（上游 99f9dd2c）。
pub fn apply_codex_proxy_auth_placeholder(config_text: &str) -> Result<String, String> {
    let normalized = normalize_codex_legacy_openai_reroute(config_text).map_err(String::from)?;
    set_codex_experimental_bearer_token(
        normalized.as_deref().unwrap_or(config_text),
        CODEX_PROXY_AUTH_PLACEHOLDER,
    )
    .map_err(String::from)
}

pub fn remove_codex_proxy_auth_placeholder(config_text: &str) -> Result<String, String> {
    remove_codex_experimental_bearer_token_if(config_text, |token| {
        token == CODEX_PROXY_AUTH_PLACEHOLDER
    })
    .map_err(String::from)
}

/// Read the current Codex live settings as a `{ auth, config }` object.
///
/// Missing `auth.json` collapses to `{}` so a config-only third-party install
/// is still importable; both files missing is treated as "no live install".
/// A `config.toml` that exists but is empty is a valid state — e.g. the
/// official seed after stale-auth cleanup — and must stay readable.
pub fn read_codex_live_settings() -> Result<Value, AppError> {
    let auth_path = get_codex_auth_path();
    let auth_present = auth_path.exists();
    let auth: Value = if auth_present {
        read_json_file(&auth_path)?
    } else {
        json!({})
    };
    let cfg_text = read_and_validate_codex_config_text()?;
    if !auth_present && !get_codex_config_path().exists() {
        return Err(AppError::localized(
            "codex.live.missing",
            "Codex 配置文件不存在",
            "Codex configuration is missing",
        ));
    }
    Ok(json!({ "auth": auth, "config": cfg_text }))
}

/// `[model_providers.custom]` entry that makes an official (ChatGPT OAuth)
/// provider behave like Codex's built-in `openai` entry while running under
/// the shared custom id: `requires_openai_auth` routes auth to the ChatGPT
/// login in `auth.json` (base_url then defaults to the official Codex
/// backend), `name = "OpenAI"` keeps Codex's `is_openai()` feature gates
/// (web search, remote compaction), and `supports_websockets` restores the
/// built-in default that custom entries otherwise lose.
fn codex_official_provider_table(
    base_url: Option<&str>,
    supports_websockets: bool,
) -> toml_edit::Table {
    let mut table = toml_edit::Table::new();
    table["name"] = toml_edit::value("OpenAI");
    table["requires_openai_auth"] = toml_edit::value(true);
    table["supports_websockets"] = toml_edit::value(supports_websockets);
    table["wire_api"] = toml_edit::value("responses");
    if let Some(base_url) = base_url {
        table["base_url"] = toml_edit::value(base_url.trim_end_matches('/'));
    }
    table
}

fn codex_unified_official_provider_table() -> toml_edit::Table {
    codex_official_provider_table(None, true)
}

fn remove_codex_proxy_placeholders_from_providers(providers: &mut toml_edit::Table) {
    for (_, item) in providers.iter_mut() {
        if let Some(table) = item.as_table_mut() {
            let should_remove = table
                .get("experimental_bearer_token")
                .and_then(|item| item.as_str())
                == Some(CODEX_PROXY_AUTH_PLACEHOLDER);
            if should_remove {
                table.remove("experimental_bearer_token");
            }
        } else if let Some(table) = item.as_inline_table_mut() {
            let should_remove = table
                .get("experimental_bearer_token")
                .and_then(|value| value.as_str())
                == Some(CODEX_PROXY_AUTH_PLACEHOLDER);
            if should_remove {
                table.remove("experimental_bearer_token");
            }
        }
    }
}

/// Project the built-in Codex official provider through the local proxy while
/// keeping authentication owned by Codex itself.
///
/// The resulting custom provider explicitly opts into OpenAI authentication,
/// so Codex forwards its existing ChatGPT login to the local `/responses`
/// endpoint.  No API key or bearer placeholder is written to `auth.json`.
pub fn apply_codex_official_proxy_route(
    config_text: &str,
    proxy_base_url: &str,
) -> Result<String, AppError> {
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    // A third-party takeover may have left the proxy placeholder in config.toml.
    // The official route must use Codex's native OpenAI login instead.
    doc.as_table_mut().remove("experimental_bearer_token");
    doc["model_provider"] = toml_edit::value(CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID);

    let mut providers = match doc.as_table_mut().remove("model_providers") {
        Some(item) => item.into_table().map_err(|_| {
            AppError::Message(
                "Invalid Codex config.toml: model_providers must be a table".to_string(),
            )
        })?,
        None => {
            let mut table = toml_edit::Table::new();
            table.set_implicit(true);
            table
        }
    };

    // Clean only CC Switch's placeholder from every stale provider table. Real
    // user bearer tokens are preserved, as are all unrelated provider fields.
    remove_codex_proxy_placeholders_from_providers(&mut providers);

    // The local proxy currently exposes HTTP/SSE, not Codex websocket routes.
    let table = codex_official_provider_table(Some(proxy_base_url), false);

    providers.insert(
        CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID,
        toml_edit::Item::Table(table),
    );
    doc["model_providers"] = toml_edit::Item::Table(providers);
    Ok(doc.to_string())
}

/// Whether a live Codex config is the official route projected by CC Switch.
pub fn codex_config_has_official_proxy_route(config_text: &str) -> bool {
    if !config_text.contains(CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID) {
        return false;
    }
    config_text
        .parse::<DocumentMut>()
        .ok()
        .and_then(|doc| {
            doc.get("model_provider")
                .and_then(|item| item.as_str())
                .map(str::to_string)
        })
        .as_deref()
        == Some(CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID)
}

/// Remove only the official takeover route owned by CC Switch. This is a
/// last-resort crash cleanup when no live backup or provider SSOT is usable.
pub fn remove_codex_official_proxy_route(config_text: &str) -> Result<String, AppError> {
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;
    if doc.get("model_provider").and_then(|item| item.as_str())
        != Some(CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID)
    {
        return Ok(config_text.to_string());
    }

    doc.as_table_mut().remove("model_provider");
    if let Some(item) = doc.as_table_mut().remove("model_providers") {
        let mut providers = item.into_table().map_err(|_| {
            AppError::Message(
                "Invalid Codex config.toml: model_providers must be a table".to_string(),
            )
        })?;
        providers.remove(CC_SWITCH_CODEX_OFFICIAL_PROXY_PROVIDER_ID);
        remove_codex_proxy_placeholders_from_providers(&mut providers);
        if !providers.is_empty() {
            doc["model_providers"] = toml_edit::Item::Table(providers);
        }
    }
    Ok(doc.to_string())
}

/// live 的 `config.toml` 是不是现在的代理官方路由（`is_proxy_url` 认本地代理给 Codex 的
/// 地址）：没开统一会话历史时不选别的 provider、顶层 `openai_base_url` 改道到代理；开了
/// 时选 custom，表是指向代理的官方镜像。两种都没有占位 Key，只能按地址认。
pub fn codex_config_routes_official_to_proxy(
    config_text: &str,
    is_proxy_url: impl Fn(&str) -> bool,
) -> bool {
    let Ok(doc) = config_text.parse::<DocumentMut>() else {
        return false;
    };
    let same_url = |item: Option<&toml_edit::Item>| {
        item.and_then(|item| item.as_str())
            .is_some_and(|url| is_proxy_url(url.trim().trim_end_matches('/')))
    };
    match doc.get("model_provider").and_then(|item| item.as_str()) {
        None | Some("openai") => same_url(doc.get("openai_base_url")),
        Some(CC_SWITCH_CODEX_MODEL_PROVIDER_ID) => doc
            .get("model_providers")
            .and_then(|item| item.as_table_like())
            .and_then(|providers| providers.get(CC_SWITCH_CODEX_MODEL_PROVIDER_ID))
            .and_then(|item| item.as_table_like())
            .is_some_and(|table| {
                table
                    .get("requires_openai_auth")
                    .and_then(|item| item.as_bool())
                    == Some(true)
                    && same_url(table.get("base_url"))
            }),
        Some(_) => false,
    }
}

fn table_matches_codex_unified_official_provider(table: &toml_edit::Table) -> bool {
    table.len() == 4
        && table.get("name").and_then(|item| item.as_str()) == Some("OpenAI")
        && table
            .get("requires_openai_auth")
            .and_then(|item| item.as_bool())
            == Some(true)
        && table
            .get("supports_websockets")
            .and_then(|item| item.as_bool())
            == Some(true)
        && table.get("wire_api").and_then(|item| item.as_str()) == Some("responses")
}

/// 统一 Codex 会话历史：把官方供应商的 live 配置改写为以共享的
/// `custom` model_provider 标识运行（认证仍走 `auth.json` 的 ChatGPT 登录），
/// 使开关开启后创建的官方会话与第三方会话共用同一个 resume 历史桶。
///
/// 两种情况拒绝注入、原样返回：
/// - 配置已有显式 `model_provider`：用户手工指定的路由不被覆盖；
/// - 配置已有形态不同的 `[model_providers.custom]` 表：设置 `model_provider`
///   会激活这张我们不认识的表（可能带第三方 base_url/token，会把 ChatGPT
///   OAuth 流量路由到错误后端），宁可让开关对该配置不生效。
pub fn inject_codex_unified_session_bucket(config_text: &str) -> Result<String, AppError> {
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    if doc.get("model_provider").is_some() {
        return Ok(config_text.to_string());
    }

    let existing_custom_conflicts = doc
        .get("model_providers")
        .and_then(|item| item.as_table())
        .and_then(|providers| providers.get(CC_SWITCH_CODEX_MODEL_PROVIDER_ID))
        .and_then(|item| item.as_table())
        .is_some_and(|table| !table_matches_codex_unified_official_provider(table));
    if existing_custom_conflicts {
        log::warn!(
            "官方 Codex 配置已存在自定义 [model_providers.custom]，跳过统一会话路由注入以避免激活未知路由"
        );
        return Ok(config_text.to_string());
    }

    doc["model_provider"] = toml_edit::value(CC_SWITCH_CODEX_MODEL_PROVIDER_ID);

    if doc.get("model_providers").is_none() {
        let mut parent = toml_edit::Table::new();
        parent.set_implicit(true);
        doc["model_providers"] = toml_edit::Item::Table(parent);
    }
    if let Some(providers) = doc["model_providers"].as_table_mut() {
        if !providers.contains_key(CC_SWITCH_CODEX_MODEL_PROVIDER_ID) {
            providers.insert(
                CC_SWITCH_CODEX_MODEL_PROVIDER_ID,
                toml_edit::Item::Table(codex_unified_official_provider_table()),
            );
        }
    }
    Ok(doc.to_string())
}

/// `inject_codex_unified_session_bucket` 的反向操作：从配置文本里剥掉注入的
/// 统一会话路由，保证切换回填不会把它带进数据库的存储配置（关闭开关后
/// 切换即可完全还原）。仅当形态与注入产物完全一致时才剥离；第三方模板和
/// 用户自定义的 `custom` 条目（带 base_url 等差异字段）原样保留。
pub fn strip_codex_unified_session_bucket(config_text: &str) -> Result<String, AppError> {
    if !config_text.contains("model_provider") {
        return Ok(config_text.to_string());
    }
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;

    if doc.get("model_provider").and_then(|item| item.as_str())
        != Some(CC_SWITCH_CODEX_MODEL_PROVIDER_ID)
    {
        return Ok(config_text.to_string());
    }
    let matches_injected = doc
        .get("model_providers")
        .and_then(|item| item.as_table())
        .and_then(|providers| providers.get(CC_SWITCH_CODEX_MODEL_PROVIDER_ID))
        .and_then(|item| item.as_table())
        .is_some_and(table_matches_codex_unified_official_provider);
    if !matches_injected {
        return Ok(config_text.to_string());
    }

    doc.as_table_mut().remove("model_provider");
    let providers_empty = doc["model_providers"]
        .as_table_mut()
        .map(|providers| {
            providers.remove(CC_SWITCH_CODEX_MODEL_PROVIDER_ID);
            providers.is_empty()
        })
        .unwrap_or(false);
    if providers_empty {
        doc.as_table_mut().remove("model_providers");
    }
    Ok(doc.to_string())
}

/// 统一会话开关开启时，把官方供应商 `{ auth, config }` 设置对象中的
/// config 文本注入共享 custom 路由；开关关闭或非官方供应商时不做改动。
///
/// 普通 live 写入（`write_codex_live_for_provider`）与代理接管备份
/// （`update_live_backup_from_provider`）两条落盘路径共用：接管期间
/// live 归代理所有，注入必须进备份，接管释放恢复的 live 才带统一路由。
pub fn apply_codex_unified_session_bucket_to_settings(
    category: Option<&str>,
    settings: &mut Value,
) -> Result<(), AppError> {
    if !crate::provider::is_official_category(category)
        || !crate::settings::unify_codex_session_history()
    {
        return Ok(());
    }
    let config_text = settings
        .get("config")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let injected = inject_codex_unified_session_bucket(&config_text)?;
    if injected != config_text {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("config".to_string(), Value::String(injected));
        }
    }
    Ok(())
}

/// Backfill helper: strip the unified-session injection from a live
/// `{ auth, config }` settings object before it is stored back to the DB.
pub fn strip_codex_unified_session_bucket_from_settings(
    settings: &mut Value,
) -> Result<(), AppError> {
    let Some(config_text) = settings
        .get("config")
        .and_then(|value| value.as_str())
        .map(str::to_string)
    else {
        return Ok(());
    };
    let stripped = strip_codex_unified_session_bucket(&config_text)?;
    if stripped != config_text {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("config".to_string(), Value::String(stripped));
        }
    }
    Ok(())
}

/// Backfill helper: strip `[mcp_servers]` from a live `{ auth, config }`
/// settings object before it is stored back to the DB.
///
/// MCP 服务器的 SSOT 是 DB 的 mcp_servers 表，live `config.toml` 里的
/// `[mcp_servers]` 只是每次写 live 之后由 MCP 同步重新投影的产物。若回填时
/// 烙进供应商存储配置，已在应用里删除的服务器会随下次激活该供应商被写回
/// live，而逐条 reconcile 只认识 DB 现存条目、永远清不掉这种孤儿。
#[cfg_attr(not(test), allow(dead_code))] // 与上游对等保留，Web 运行时暂未接入（仅测试覆盖）
pub fn strip_codex_mcp_servers_from_settings(settings: &mut Value) -> Result<(), AppError> {
    let Some(config_text) = settings
        .get("config")
        .and_then(|value| value.as_str())
        .map(str::to_string)
    else {
        return Ok(());
    };
    if !config_text.contains("mcp") {
        return Ok(());
    }
    let mut doc = config_text
        .parse::<DocumentMut>()
        .map_err(|e| AppError::Message(format!("Invalid Codex config.toml: {e}")))?;
    let mut changed = doc.as_table_mut().remove("mcp_servers").is_some();
    // 历史错误格式 [mcp.servers] 一并清理（live 侧 MCP 同步也做同样迁移）
    if let Some(mcp_tbl) = doc.get_mut("mcp").and_then(|item| item.as_table_like_mut()) {
        if mcp_tbl.remove("servers").is_some() {
            changed = true;
        }
        if mcp_tbl.is_empty() {
            doc.as_table_mut().remove("mcp");
        }
    }
    if changed {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("config".to_string(), Value::String(doc.to_string()));
        }
    }
    Ok(())
}

/// Route a Codex live write between full auth+config or config-only.
///
/// Official providers with usable login material own `auth.json`. Third-party
/// providers only touch `config.toml` when the compatibility setting is enabled
/// so the user's ChatGPT login cache survives provider switches.
///
/// 统一会话开关开启时，官方配置在落盘前注入共享的 `custom` 路由
/// （见 `inject_codex_unified_session_bucket`）。
/// A computed Codex live write. All validation (legacy-shape normalization,
/// safety gates, token injection, TOML parsing) happens while building the
/// plan, so callers can preflight a switch — build and discard — before
/// committing any state, then execute the same computation for the real
/// write. Keeping validation and execution in one builder makes it
/// impossible for the two to drift apart.
// 旧整份写入计划仅用于迁移兼容回归；生产写入使用 provider::codex_direct。
#[cfg(test)]
struct CodexLiveWritePlan {
    config_text: Option<String>,
    remove_auth_file: bool,
}

#[cfg(test)]
fn plan_codex_live_write(
    category: Option<&str>,
    auth: &Value,
    config_text: Option<&str>,
    preserve_official_login: bool,
) -> Result<CodexLiveWritePlan, AppError> {
    // Semantic preflight over EVERY provider table (official and
    // third-party alike, idle tables included): field combinations 0.149
    // rejects at load can't be normalized away, so refuse the switch with
    // an actionable error instead of writing a config Codex won't start on.
    // Independent of the two auth-safety gates below — those only judge the
    // active route and are skipped when a key is carried.
    if let Some(text) = config_text {
        preflight_codex_provider_table_conflicts(text)?;
    }
    if crate::provider::is_official_category(category) {
        // Official configs seeded by older cc-switch versions can carry
        // stale reserved tables too — Codex refuses those at load, so
        // migrate on every write path, not only third-party. Official
        // context: the route never follows the renamed table.
        let migrated = match config_text {
            Some(text) => migrate_stale_reserved_provider_tables(text, true, false)?,
            None => None,
        };
        let config_text = migrated.as_deref().or(config_text);
        // Official writes never go through prepare_codex_provider_live_config,
        // so normalize name-less custom tables here too — 0.149 validates
        // EVERY provider table at load, and an official config can carry
        // idle leftovers from older cc-switch versions.
        let named = match config_text {
            Some(text) => backfill_codex_custom_provider_names(text)?,
            None => None,
        };
        let config_text = named.as_deref().or(config_text);
        let unified_official_config = if crate::settings::unify_codex_session_history() {
            Some(inject_codex_unified_session_bucket(
                config_text.unwrap_or(""),
            )?)
        } else {
            None
        };
        let config_text = unified_official_config.as_deref().or(config_text);
        // Official cards own auth.json: a material-carrying login is written
        // in full, a material-less card follows the live login and only
        // writes config. Official auth never travels through config.toml.
        return Ok(CodexLiveWritePlan {
            config_text: config_text.map(str::to_string),
            remove_auth_file: false,
        });
    }

    // Third-party switches are config-only. Since Codex 0.149
    // (openai/codex#39214) custom providers no longer inherit ambient auth
    // from auth.json, so the API key travels as a provider-scoped
    // `experimental_bearer_token` in config.toml (honored since Codex 0.48).
    // auth.json is reserved for the official ChatGPT login: kept when the
    // preservation setting is on, deleted otherwise. It never carries
    // third-party keys, so a `requires_openai_auth = true` fallback has no
    // third-party credential to mis-send and pre-0.48 auth.json-only Codex
    // releases are the only casualty.
    // The key may live in auth.OPENAI_API_KEY or already sit in the config
    // text (e.g. `auth = {}` raw-edited providers) — mirror
    // prepare_codex_provider_live_config's token sources.
    let carried_key = extract_codex_api_key(Some(auth), config_text);

    // Stale reserved tables are migrated BEFORE the safety gates so the
    // gates judge the same text prepare will write (a mixed stale-table +
    // openai_base_url shape would otherwise be mis-refused). prepare
    // migrates again internally (idempotent) for the gate-less proxy paths.
    let migrated = match config_text {
        Some(text) => migrate_stale_reserved_provider_tables(text, false, carried_key.is_some())?,
        None => None,
    };
    let config_text = migrated.as_deref().or(config_text);

    // The legacy reroute shape (built-in `openai` provider + top-level
    // `openai_base_url`) has no provider table to carry the key — rewrite it
    // into a cc-switch-owned custom table before the safety gates run.
    // prepare_codex_provider_live_config normalizes again internally
    // (idempotent); the gates need the normalized text here.
    let normalized = match config_text {
        Some(text) if carried_key.is_some() => normalize_codex_legacy_openai_reroute(text)?,
        _ => None,
    };
    let config_text = normalized.as_deref().or(config_text);

    // The preservation setting decides whether the official login in
    // auth.json survives a third-party switch. Off means the file is
    // deleted — a lingering login next to a third-party route is the leak
    // shape the gates exist to prevent, and `{}` is not logout, the file
    // must go (see clear_stale_codex_live_auth_after_official_switch). The
    // active table's `requires_openai_auth` is stamped to match below, so
    // Codex's login UX agrees with the file state either way.
    let remove_auth_file = !preserve_official_login;

    let live_config = match config_text {
        Some(text) if !text.trim().is_empty() => {
            // Both safety gates protect the same invariant: the auth Codex
            // resolves for a third-party route must never come from
            // auth.json (official OAuth under preservation, nothing at all
            // otherwise — either way the switch would be broken or unsafe).
            if carried_key.is_some() && codex_config_routes_third_party_without_token_slot(text) {
                return Err(AppError::localized(
                    "provider.codex.config.no_custom_provider",
                    "Codex 第三方配置必须包含自定义 model_providers 条目以承载 API 密钥（Codex 不识别顶层 experimental_bearer_token）",
                    "A Codex third-party config must define a custom model_providers entry to carry the API key (Codex ignores a top-level experimental_bearer_token)",
                ));
            }
            if carried_key.is_none()
                && codex_config_falls_back_to_official_auth_for_third_party(text)
            {
                return Err(AppError::localized(
                    "provider.codex.config.official_auth_fallback",
                    "该 Codex 配置没有可用的 API 密钥，而 requires_openai_auth = true（或顶层 openai_base_url）会让 Codex 回退使用 auth.json 里的登录凭据访问第三方地址。请为供应商填写 API 密钥，或移除该回退指令",
                    "This Codex config has no usable API key, and requires_openai_auth = true (or a top-level openai_base_url) would make Codex fall back to whatever login auth.json holds for a third-party route. Add an API key to the provider or remove the fallback directive",
                ));
            }
            prepare_codex_provider_live_config(auth, text)?
        }
        // Empty config: with a key to carry this errs inside
        // set_codex_experimental_bearer_token (no table to attach it to);
        // without a key the empty config is passed through as-is.
        other => prepare_codex_provider_live_config(auth, other.unwrap_or(""))?,
    };
    // After injection, so the stamp sees the final credential shape. Only
    // this direct-switch plan stamps: the takeover subsystem preserves the
    // login unconditionally and keeps its existing config shapes.
    let live_config = align_codex_requires_openai_auth_with_login_preservation(
        &live_config,
        preserve_official_login,
    )?;

    Ok(CodexLiveWritePlan {
        config_text: Some(live_config),
        remove_auth_file,
    })
}

/// Validate a Codex live write without touching the filesystem. Callers use
/// this to fail a provider switch BEFORE committing `current`: a write-layer
/// refusal after `current` moved would let the next switch backfill the old
/// live config into the new provider's DB row.
#[cfg(test)]
pub fn preflight_codex_live_write(
    category: Option<&str>,
    auth: &Value,
    config_text: Option<&str>,
) -> Result<(), AppError> {
    plan_codex_live_write(
        category,
        auth,
        config_text,
        crate::settings::preserve_codex_official_auth_on_switch(),
    )
    .map(|_| ())
}

/// Build the live Codex config for provider switching.
///
/// The stored provider keeps its API key in `auth.OPENAI_API_KEY`. Live Codex
/// requests can use a provider-scoped `experimental_bearer_token`, so switching
/// providers only needs to update `config.toml`; `auth.json` stays as the user's
/// long-lived ChatGPT login cache.
///
/// This is the single normalize→inject entry point: every caller — provider
/// switches, takeover backup rebuilds (`preserve_codex_auth_in_backup`), and
/// restore (`preserve_codex_oauth_login_on_restore`) — gets the legacy
/// reroute migration, so a pre-0.149 `openai_base_url` shape can never leave
/// its key in a top-level field Codex ignores while auth.json credentials
/// stay live. Idempotent on already-normalized text.
pub fn prepare_codex_provider_live_config(
    auth: &Value,
    config_text: &str,
) -> Result<String, AppError> {
    let token = extract_codex_auth_api_key(auth)
        .or_else(|| extract_codex_experimental_bearer_token(config_text));

    // Unconditional: a stale reserved table makes Codex refuse the whole
    // config (0.148+), token or not. Third-party context — the route may
    // follow the renamed table when it can authenticate (see the migrator).
    let migrated = migrate_stale_reserved_provider_tables(config_text, false, token.is_some())?;
    let config_text = migrated.as_deref().unwrap_or(config_text);

    // Also unconditional (covers the keyless third-party path; the official
    // branch of plan_codex_live_write calls it separately): 0.149 rejects
    // the whole config over any name-less custom table, active or not.
    let named = backfill_codex_custom_provider_names(config_text)?;
    let config_text = named.as_deref().unwrap_or(config_text);

    let Some(token) = token else {
        return Ok(config_text.to_string());
    };
    let normalized = normalize_codex_legacy_openai_reroute(config_text)?;
    let config_text = normalized.as_deref().unwrap_or(config_text);
    set_codex_experimental_bearer_token(config_text, &token)
}

/// During DB backfill, lift a live `experimental_bearer_token` back into
/// `auth.OPENAI_API_KEY` so the stored provider keeps its canonical shape
/// and generated live tokens don't leak into stored provider TOML.
///
/// Only intervenes when the live config actually carries a bearer token —
/// otherwise the function is a no-op so the caller's normal backfill path
/// (which keeps live `auth` as the authoritative source) is unaffected.
pub fn restore_codex_provider_token_for_backfill(
    settings: &mut Value,
    template_settings: &Value,
) -> Result<(), AppError> {
    let Some(config_text) = settings
        .get("config")
        .and_then(|value| value.as_str())
        .map(str::to_string)
    else {
        return Ok(());
    };

    let Some(token) = extract_codex_experimental_bearer_token(&config_text) else {
        return Ok(());
    };

    let cleaned_config = remove_codex_experimental_bearer_token(&config_text)?;

    if let Some(obj) = settings.as_object_mut() {
        obj.insert("config".to_string(), Value::String(cleaned_config));

        let mut auth = template_settings
            .get("auth")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
        if let Some(auth_obj) = auth.as_object_mut() {
            auth_obj.insert("OPENAI_API_KEY".to_string(), Value::String(token));
        }
        obj.insert("auth".to_string(), auth);
    }

    Ok(())
}

#[cfg_attr(not(test), allow(dead_code))] // 与上游对等保留，Web 运行时暂未接入（仅测试覆盖）
pub fn restore_codex_settings_for_backfill(
    settings: &mut Value,
    template_settings: &Value,
    restore_provider_token: bool,
) -> Result<(), AppError> {
    if restore_provider_token {
        restore_codex_provider_token_for_backfill(settings, template_settings)?;
    }
    restore_codex_settings_config_model_provider_for_backfill(settings, template_settings)?;
    Ok(())
}

/// Update a field in Codex config.toml using toml_edit (syntax-preserving).
///
/// Supported fields:
/// - `"base_url"`: writes to `[model_providers.<current>].base_url` if `model_provider` exists,
///   otherwise uses `openai_base_url` for Codex's default built-in provider.
/// - `"wire_api"`: writes to `[model_providers.<current>].wire_api` if `model_provider` exists,
///   otherwise leaves the built-in provider's Responses protocol unchanged.
/// - `"model"` / `"model_catalog_json"`: writes to top-level field.
///
/// Empty value removes the field.
pub fn update_codex_toml_field(toml_str: &str, field: &str, value: &str) -> Result<String, String> {
    let mut doc = toml_str
        .parse::<DocumentMut>()
        .map_err(|e| format!("TOML parse error: {e}"))?;

    let trimmed = value.trim();

    match field {
        "base_url" | "wire_api" => {
            let model_provider = doc
                .get("model_provider")
                .and_then(|item| item.as_str())
                .map(str::to_string)
                // Codex defaults to openai when the selector is absent.
                .or_else(|| (!doc.contains_key("model_provider")).then(|| "openai".to_string()));

            if let Some(provider_key) = model_provider {
                // validate_reserved_model_provider_ids（0.148 起）对配置里出现
                // `[model_providers.openai]` 等保留 id 表整份报错（"Built-in
                // providers cannot be overridden"），Codex 直接起不来。上游的
                // 保留判定是**大小写精确**的——`OpenAI` 等变体是合法自定义
                // id，照常走建表分支；bedrock 两个 id 被上游豁免，覆盖表合法。
                if provider_key == "openai" {
                    // 内置 openai 的改址走它的正统机制——顶层
                    // `openai_base_url`；wire_api 由 CLI 内置固定，无需写。
                    if field == "base_url" {
                        if trimmed.is_empty() {
                            doc.as_table_mut().remove("openai_base_url");
                        } else {
                            doc["openai_base_url"] = toml_edit::value(trimmed);
                        }
                    }
                    return Ok(doc.to_string());
                }
                if provider_key == "ollama" || provider_key == "lmstudio" {
                    // 这两个保留 id 没有等价的顶层旋钮：建表=生成 Codex 拒绝
                    // 加载的配置（接管期间整个 CLI 起不来），明确报错优于
                    // 静默写出致命配置。
                    return Err(format!(
                        "Codex 禁止覆盖内置 provider `{provider_key}`（0.148 起会拒绝加载整份配置），无法改写其 {field}；请改用自定义 provider id"
                    ));
                }

                // Ensure [model_providers] table exists
                //
                // 用 as_table_like_mut 而非 as_table_mut：用户把配置写成 inline table
                // （`model_providers = { foo = {...} }`，TOML 合法）时 as_table_mut
                // 返回 None，会一路掉进下面的顶层 fallback——用户改的 base_url 被写到
                // 了错误层级且毫无提示。
                if doc
                    .get("model_providers")
                    .is_none_or(|item| item.as_table_like().is_none())
                {
                    // 键存在但不是表（`model_providers = 42`）时，下面这行会把用户
                    // 手写的值替换掉。旧代码在这种形状下会掉进顶层 fallback 而不动
                    // 它，所以归一化必须留痕——与 mcp/codex.rs、mcp/grokbuild.rs、
                    // opencode_config.rs 的同款处理保持一致。
                    if doc
                        .get("model_providers")
                        .is_some_and(|item| !item.is_none())
                    {
                        log::warn!("config.toml 的 model_providers 不是表，已重置为空表");
                    }
                    doc["model_providers"] = toml_edit::table();
                }

                if let Some(model_providers) = doc
                    .get_mut("model_providers")
                    .and_then(toml_edit::Item::as_table_like_mut)
                {
                    // Ensure [model_providers.<provider_key>] table exists
                    if !model_providers.contains_key(&provider_key) {
                        model_providers.insert(&provider_key, toml_edit::table());
                    }

                    if let Some(provider_table) = model_providers
                        .get_mut(&provider_key)
                        .and_then(toml_edit::Item::as_table_like_mut)
                    {
                        // 0.149 在反序列化时就拒绝 name 为空/缺失的非 bedrock
                        // 表（"provider name must not be empty"，整份配置拒
                        // 载）——本函数正是历史上无 name 表的制造源头，建表
                        // /改表时必须保证 name 非空。反向豁免 bedrock 两个保留
                        // id（此分支唯一能到达的保留 id）：0.149 只允许它们覆盖
                        // base_url/auth/http_headers/aws.*，写入 name 会让内置
                        // 合并校验拒绝整份配置——代理接管改 base_url 正走此路。
                        if is_custom_codex_model_provider_id(&provider_key)
                            && provider_table
                                .get("name")
                                .and_then(|item| item.as_str())
                                .map(str::trim)
                                .filter(|name| !name.is_empty())
                                .is_none()
                        {
                            provider_table.insert("name", toml_edit::value(provider_key.as_str()));
                        }
                        if trimmed.is_empty() {
                            provider_table.remove(field);
                        } else {
                            provider_table.insert(field, toml_edit::value(trimmed));
                        }
                        return Ok(doc.to_string());
                    }
                }

                log::warn!(
                    "config.toml 的 [model_providers.{provider_key}] 结构异常，{field} 改写为顶层字段"
                );
            }

            // Fallback: no model_provider or structure mismatch → top-level field
            if trimmed.is_empty() {
                doc.as_table_mut().remove(field);
            } else {
                doc[field] = toml_edit::value(trimmed);
            }
        }
        "model" | "model_catalog_json" => {
            if trimmed.is_empty() {
                doc.as_table_mut().remove(field);
            } else {
                doc[field] = toml_edit::value(trimmed);
            }
        }
        _ => return Err(format!("unsupported field: {field}")),
    }

    Ok(doc.to_string())
}

/// Remove `base_url` from the active model_provider section only if it matches `predicate`.
/// Also removes top-level `base_url` if it matches.
/// Used by proxy cleanup to strip local proxy URLs without touching user-configured URLs.
pub fn remove_codex_toml_base_url_if(toml_str: &str, predicate: impl Fn(&str) -> bool) -> String {
    let mut doc = match toml_str.parse::<DocumentMut>() {
        Ok(doc) => doc,
        Err(_) => return toml_str.to_string(),
    };

    let model_provider = doc
        .get("model_provider")
        .and_then(|item| item.as_str())
        .map(str::to_string);

    if let Some(provider_key) = model_provider {
        if let Some(model_providers) = doc
            .get_mut("model_providers")
            .and_then(|v| v.as_table_mut())
        {
            if let Some(provider_table) = model_providers
                .get_mut(provider_key.as_str())
                .and_then(|v| v.as_table_mut())
            {
                let should_remove = provider_table
                    .get("base_url")
                    .and_then(|item| item.as_str())
                    .map(&predicate)
                    .unwrap_or(false);
                if should_remove {
                    provider_table.remove("base_url");
                }
            }
        }
    }

    // Fallback: also clean up top-level base_url if it matches
    let should_remove_root = doc
        .get("base_url")
        .and_then(|item| item.as_str())
        .map(&predicate)
        .unwrap_or(false);
    if should_remove_root {
        doc.as_table_mut().remove("base_url");
    }

    doc.to_string()
}

#[cfg(test)]
mod tests;

/// 只规划目录，不写磁盘；由客户端写入事务统一发布。
pub(crate) struct CodexCatalogPlan {
    pub catalog: Option<Value>,
}
pub(crate) fn plan_codex_model_catalog(
    settings: &Value,
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> Result<CodexCatalogPlan, AppError> {
    Ok(CodexCatalogPlan {
        catalog: codex_model_catalog_from_settings(settings, config_text, profile)?,
    })
}

/// 只含一个模型的目录（GPT 模型照样镜像官方条目）：行里没配目录、又得盖掉别家留下的目录
/// 指针时用（`-c` 删不掉键）。
pub(crate) fn codex_single_model_catalog(
    model: &str,
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> Result<Value, AppError> {
    let specs = [CodexCatalogModelSpec {
        model: model.to_string(),
        ..CodexCatalogModelSpec::default()
    }];
    let mut catalog = codex_catalog_from_specs_for_row(&specs, config_text, profile)?;
    // 行里本来就没配目录：Lite 跟 Codex 自己的默认（同 `codex_stack_third_party_rows`）。
    if let Some(Value::Array(entries)) = catalog.get_mut("models") {
        apply_codex_responses_lite(entries, &specs, profile, true);
    }
    Ok(catalog)
}
pub(crate) fn codex_disables_web_search(
    settings: &Value,
    config_text: &str,
    profile: CodexCatalogToolProfile,
) -> bool {
    match profile {
        CodexCatalogToolProfile::Anthropic
        | CodexCatalogToolProfile::GeminiNative
        | CodexCatalogToolProfile::Copilot => true,
        CodexCatalogToolProfile::NativeResponses => {
            !codex_catalog_model_specs(settings).is_empty()
                && codex_native_gateway_rejects_web_search(config_text)
        }
        CodexCatalogToolProfile::ProxyChat => false,
    }
}

/// 一家第三方供应商发布的模型：行里的模型目录；没有配置目录时只有行的 `model`。
/// 行的 `model` 选了 Copilot Auto 虚拟模型时，目录里没有也补在最前面。
fn codex_published_specs(settings: &Value, config_text: &str) -> Vec<CodexCatalogModelSpec> {
    let mut specs = codex_catalog_model_specs(settings);
    if let Some(model) = codex_top_level_model(config_text) {
        if codex_model_is_auto_virtual(&model) {
            if !specs
                .iter()
                .any(|spec| codex_model_is_auto_virtual(&spec.model))
            {
                specs.insert(0, codex_auto_virtual_spec());
            }
        } else if specs.is_empty() {
            specs.push(CodexCatalogModelSpec {
                model,
                ..CodexCatalogModelSpec::default()
            });
        }
    }
    specs
}

/// Stack 模型用：一家第三方供应商发布的模型名（按目录顺序）。`config_text` 是行里的
/// `config`（只读顶层 `model`）。
pub(crate) fn codex_published_models(settings: &Value, config_text: &str) -> Vec<String> {
    codex_published_specs(settings, config_text)
        .into_iter()
        .map(|spec| spec.model)
        .collect()
}

/// 合并目录里的一家第三方供应商。
pub(crate) struct CodexCatalogRow<'a> {
    pub settings: &'a Value,
    /// 这一家归一化后的配置（`CodexProjection::catalog_input_text`）：地址、模型名、窗口。
    pub config_text: &'a str,
    /// 这一家自己的工具 profile：各家的请求走各自的转换，目录要和转换对得上。
    /// Auto appears here only when selected and published in the provider's configured catalogue.
    pub profile: CodexCatalogToolProfile,
}

/// 合并目录里的一家 Stack 供应商。
pub(crate) struct CodexStackCatalogMember<'a> {
    pub key: &'a str,
    pub provider_name: &'a str,
    pub row: CodexCatalogRow<'a>,
}

/// 合并目录里路由那家的行。
pub(crate) enum CodexStackRoute<'a> {
    /// 第三方路由：按它的行生成。
    ThirdParty(CodexCatalogRow<'a>),
    /// 官方路由：官方模型列表的原生行（已补齐、已校验），原样保留；`config_text` 是
    /// 官方卡归一化后的配置，只取窗口键。
    Official {
        native: Vec<Value>,
        config_text: &'a str,
    },
}

/// 合并目录里 Stack 行统一的 `comp_hash`。Codex 在一个会话记下的值变了时，会先用**上一个
/// 模型**压缩一次（codex-rs `maybe_run_previous_model_inline_compact`）；模板带来的值会随
/// 来源漂移（DeepSeek 官方目录是 "3000"，镜像官方的 GPT 行也是），固定值才稳定。
///
/// 第三方路由那家的行也写这个值：否则在它和 Stack 行之间切换都要先用上一家压缩，上一家
/// 不可用（额度用完）时压缩失败，而自定义供应商不会改用当前模型重试，会话从此每轮都卡在
/// 上一家（#8485）。代价是加进第一家、移除最后一家时，路由上原本带值的会话会用路由那家
/// 自己的模型压缩一次。官方路由的原生行不改：失败时 Codex 会改用当前模型重试，官方的
/// 压缩语义也要保留。
const CODEX_STACK_COMP_HASH: &str = "cc-switch";

/// 让一行加入合并目录里共用历史的那组：`comp_hash` 按工具协议分组，同协议的行共用一个值。
///
/// 镜像官方条目的第三方 GPT 行带着 `tool_mode: "code_mode_only"`，shell 调用在历史里是
/// custom 工具 `exec`；其余第三方行是 direct，只有 `exec_command`。两者若共用一个值，切换时
/// 不压缩，direct 模型会照着历史调用不存在的 `exec`，每轮都报 `unsupported call: exec`
/// （#8676）。所以协议不同就分开：跨组切换先用上一家压缩，把对方协议的调用收进摘要；
/// 组内切换照旧不压缩（#8485）。代价是跨组切换时上一家若不可用，压缩会失败，#8485 在这条
/// 路径上回来；组内换一家或新开会话都能绕开。direct 行沿用 [`CODEX_STACK_COMP_HASH`]，
/// 老会话记下的值不变；逐行选了直接调用的行写着 `tool_mode: "direct"`，和没写的是同一组。
///
/// `official_code_mode`（第三方路由）：`code_mode_only` 这组改用第一条这类行自己的值，也就是
/// 官方值。直连目录里的 GPT 行就是这个值，聚合切回直连时 Codex 不会再拿直连不认识的 `ccs-`
/// 模型压缩（上游 #10926）。整组只取一个值，不逐行保留：官方给新型号换值时，组内切换仍不
/// 压缩。官方路由不这样做：同值会让官方原生行和第三方行互切时不压缩，官方加密的压缩内容
/// 第三方解不开。
fn join_stack_history(rows: &mut [Value], official_code_mode: bool) {
    const CODE_MODE: &str = "code_mode_only";
    let code_mode_hash = rows
        .iter()
        .filter(|row| official_code_mode && row["tool_mode"] == CODE_MODE)
        .find_map(|row| row["comp_hash"].as_str().filter(|hash| !hash.is_empty()))
        .map(str::to_string);
    for obj in rows.iter_mut().filter_map(Value::as_object_mut) {
        let comp_hash = match obj.get("tool_mode").and_then(Value::as_str) {
            Some(mode) if mode != "direct" => code_mode_hash
                .clone()
                .filter(|_| mode == CODE_MODE)
                .unwrap_or_else(|| format!("{CODEX_STACK_COMP_HASH}-{mode}")),
            _ => CODEX_STACK_COMP_HASH.to_string(),
        };
        obj.insert("comp_hash".to_string(), json!(comp_hash));
    }
}

/// Stack 名单非空时的模型目录：路由那家的行在前，各 Stack 供应商的行按名单顺序在后，
/// `priority` 统一重新编号。
///
/// 窗口类全局键（`model_context_window`、`model_auto_compact_token_limit`）这时不写进
/// `config.toml`（Codex 会拿它覆盖所有行），改由各家写进自己的行，见 [`sink_row_windows`]。
///
/// `classic_subagents`：每一行都改用经典子 agent 工具，见 [`CODEX_CLASSIC_SUBAGENTS`]。
pub(crate) fn plan_codex_stack_catalog(
    route: CodexStackRoute<'_>,
    stack: &[CodexStackCatalogMember<'_>],
    classic_subagents: bool,
) -> Result<Value, AppError> {
    let route_speed_tiers = match &route {
        CodexStackRoute::ThirdParty(row) => {
            Some(codex_card_keeps_official_speed_tiers(row.settings))
        }
        CodexStackRoute::Official { .. } => None,
    };
    let third_party_route = matches!(route, CodexStackRoute::ThirdParty(_));
    let mut entries = match route {
        CodexStackRoute::ThirdParty(row) => codex_stack_third_party_rows(&row)?,
        CodexStackRoute::Official {
            mut native,
            config_text,
        } => {
            // 按官方的 priority 排好再重新编号，模型选择器里的顺序和默认模型都不变。
            native.sort_by_key(|entry| {
                entry
                    .get("priority")
                    .and_then(Value::as_i64)
                    .unwrap_or(i64::MAX)
            });
            let windows = RowWindows::of(config_text);
            for entry in &mut native {
                sink_row_windows(entry, &windows, false);
            }
            native
        }
    };
    let native_rows = if third_party_route { 0 } else { entries.len() };
    for member in stack {
        for mut entry in codex_stack_third_party_rows(&member.row)? {
            let Some(obj) = entry.as_object_mut() else {
                continue;
            };
            let Some(model) = obj.get("slug").and_then(Value::as_str).map(str::to_string) else {
                continue;
            };
            let display = obj
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| model.clone());
            obj.insert(
                "slug".to_string(),
                json!(crate::mode::stack::encode(
                    &crate::app_config::AppType::Codex,
                    member.key,
                    &model,
                    false,
                )),
            );
            obj.insert(
                "display_name".to_string(),
                json!(crate::mode::stack::display_name(
                    &display,
                    member.provider_name
                )),
            );
            let window = obj
                .get("context_window")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            obj.insert(
                "description".to_string(),
                json!(crate::mode::stack::model_description(&model, window)),
            );
            entries.push(entry);
        }
    }
    join_stack_history(&mut entries[native_rows..], third_party_route);
    for (index, entry) in entries.iter_mut().enumerate() {
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("priority".to_string(), json!(index + 1));
            if classic_subagents {
                obj.insert(
                    "multi_agent_version".to_string(),
                    json!(CODEX_CLASSIC_SUBAGENTS),
                );
            }
        }
    }
    let mut catalog = json!({ "models": entries });
    if let Some(keep) = route_speed_tiers {
        catalog["cc_switch_official_speed_tiers"] = json!(keep);
    }
    Ok(catalog)
}

/// Codex 按目录行的 `multi_agent_version` 决定子 agent 用哪套工具（codex-rs
/// `session/turn_context.rs`）。新版（`"v2"`）把派给子 agent 的任务交给主 agent 那家后端加密，
/// 子 agent 换到别家就解不开；经典（`"v1"`）的任务是明文。聚合模式下主、子 agent 可以是不同
/// 的供应商，用户打开设置后每一行都写经典（包括官方行：官方签发的密文第三方同样解不开）。
/// `config.toml` 里 `[features] multi_agent_v2 = true` 比目录优先，这时写了也不生效。
const CODEX_CLASSIC_SUBAGENTS: &str = "v1";

/// 一家第三方供应商在合并目录里的行（`comp_hash` 保持模板的值，由调用方经
/// [`join_stack_history`] 统一改写）。
pub(crate) fn codex_stack_third_party_rows(
    row: &CodexCatalogRow<'_>,
) -> Result<Vec<Value>, AppError> {
    let specs = codex_published_specs(row.settings, row.config_text);
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let catalog = codex_catalog_from_specs_for_row(&specs, row.config_text, row.profile)?;
    let mut entries = match catalog {
        Value::Object(mut obj) => match obj.remove("models") {
            Some(Value::Array(entries)) => entries,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let follows_codex_default = codex_catalog_model_specs(row.settings).is_empty();
    let windows = RowWindows::of(row.config_text);
    for entry in &mut entries {
        sink_row_windows(entry, &windows, true);
    }
    apply_codex_responses_lite(&mut entries, &specs, row.profile, follows_codex_default);
    apply_codex_per_model_tiers(&mut entries, &specs, row.profile);
    Ok(entries)
}

/// 决定 CC Switch 替一家第三方生成的目录行用不用 Responses Lite。
///
/// 行里没配模型目录时，这家在直连、路由下不写目录，Codex 用自己的官方条目，GPT-6 系列
/// 走 Responses Lite（请求带 `reasoning.context = "all_turns"`）。CC Switch 不得不替它写
/// 目录时（聚合的合并目录、「打开终端」盖掉上一家留下的指针）照着来，同一家在各条路径上
/// 发的请求一致：按官方客户端转给官方后端的中转会自己加 Lite 头，请求里缺 all_turns 就被拒
/// （#9665）。显式配了目录的行、走转换的行仍不用 Lite（转换层不认识它）。
fn apply_codex_responses_lite(
    entries: &mut [Value],
    specs: &[CodexCatalogModelSpec],
    profile: CodexCatalogToolProfile,
    row_has_no_catalog: bool,
) {
    let official = if row_has_no_catalog && profile == CodexCatalogToolProfile::NativeResponses {
        codex_openai_official_models()
    } else {
        Vec::new()
    };
    for (entry, spec) in entries.iter_mut().zip(specs) {
        let lite = find_codex_official_model(&spec.model, &official)
            .and_then(|found| found.get("use_responses_lite"))
            == Some(&Value::Bool(true));
        if let Some(obj) = entry.as_object_mut() {
            if lite {
                obj.insert("use_responses_lite".to_string(), Value::Bool(true));
            } else if obj.get("use_responses_lite") == Some(&Value::Bool(true)) {
                obj.insert("use_responses_lite".to_string(), Value::Bool(false));
            }
        }
    }
}

/// 一家行里配置的窗口类全局键（见 [`sink_row_windows`]）。
struct RowWindows {
    window: Option<u64>,
    limit: Option<u64>,
}

impl RowWindows {
    fn of(config_text: &str) -> Self {
        Self {
            window: extract_codex_top_level_u64(config_text, "model_context_window"),
            limit: extract_codex_top_level_u64(config_text, "model_auto_compact_token_limit"),
        }
    }
}

/// 把一家行里的窗口类全局键写进它自己的行：`model_context_window` 写成行的窗口，
/// `model_auto_compact_token_limit` 写成行的压缩点。第三方行没有压缩点时写窗口的 90%
/// （Codex 自己的默认也是 90%，写出来是为了不受别的来源影响）；官方原生行只写行里
/// 明确配置的值，其余保持原样。
fn sink_row_windows(entry: &mut Value, windows: &RowWindows, third_party: bool) {
    let Some(obj) = entry.as_object_mut() else {
        return;
    };
    if let Some(window) = windows.window {
        obj.insert("context_window".to_string(), json!(window));
        obj.insert("max_context_window".to_string(), json!(window));
    }
    let limit = windows.limit.or_else(|| {
        third_party
            .then(|| obj.get("context_window").and_then(Value::as_u64))
            .flatten()
            .filter(|window| *window > 0)
            .map(|window| (u128::from(window) * 9 / 10) as u64)
    });
    if let Some(limit) = limit {
        obj.insert("auto_compact_token_limit".to_string(), json!(limit));
    }
}

/// 官方原生行：逐行补 Codex 解析器必需的字段（不覆盖已有值）、补旧的指令字段，再校验。
/// 原生字段一律保留（不套 profile、`comp_hash` 和工具定义不动）。有一行不合格就整份作废
/// （`None`），不只丢那一行：那样会悄悄少一个官方模型。
pub(crate) fn normalize_codex_native_rows(rows: Vec<Value>) -> Option<Vec<Value>> {
    if rows.is_empty() {
        return None;
    }
    rows.into_iter()
        .map(|mut row| {
            fill_template_fields_from_static(&mut row);
            backfill_codex_base_instructions(&mut row);
            codex_native_row_is_valid(&row).then_some(row)
        })
        .collect()
}

/// Codex 的指令有新旧两种写法：新的 `model_messages.instructions_template`，旧的顶层
/// `base_instructions`，有一个就能解析。新版 Codex 写缓存、服务端返回的都只有新的，
/// 更早的 Codex 只认旧的。缺旧字段、有 template 时原样复制（空串也照抄），和 codex-rs
/// 的序列化器一样；已有旧字段的不动，新版以 template 为准。
fn backfill_codex_base_instructions(row: &mut Value) {
    let Some(obj) = row.as_object_mut() else {
        return;
    };
    if obj.get("base_instructions").is_some_and(Value::is_string) {
        return;
    }
    if let Some(template) = obj
        .get("model_messages")
        .and_then(|messages| messages.get("instructions_template"))
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        obj.insert("base_instructions".to_string(), json!(template));
    }
}

fn codex_native_row_is_valid(row: &Value) -> bool {
    let Some(obj) = row.as_object() else {
        return false;
    };
    let has_slug = obj
        .get("slug")
        .and_then(Value::as_str)
        .is_some_and(|slug| !slug.trim().is_empty());
    let has_required = CODEX_CATALOG_PARSER_REQUIRED_FIELDS
        .iter()
        .all(|key| obj.contains_key(*key));
    let has_instructions = obj.get("base_instructions").is_some_and(Value::is_string)
        || obj
            .get("model_messages")
            .and_then(|messages| messages.get("instructions_template"))
            .is_some_and(Value::is_string);
    has_slug && has_required && has_instructions
}

/// 没跑出 Codex 自带的模型列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CodexBundledModelsError {
    /// 本机找不到 Codex 命令行（没检测到 `codex`，也没有桌面版自带的）。
    NoCli,
    /// 找到了命令行，但没跑出能用的列表（退出码非零、输出不是 JSON、列表为空）。带最后
    /// 一个候选的情况，写日志用。
    Failed(String),
}

impl std::fmt::Display for CodexBundledModelsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoCli => f.write_str("本机找不到 Codex 命令行"),
            Self::Failed(detail) => f.write_str(detail),
        }
    }
}

/// 本机 Codex 自带的完整模型列表（`codex debug models --bundled`，未校验的原始行）。
/// 只读取本机 CLI 自带目录；固定参数、超时和空 stdin 防止阻塞 Web 服务。
/// 候选是检测到的 `codex`，以及桌面版自带的 CLI（只装了桌面版的人 PATH 上没有 `codex`，#8087）；
/// 多份并存时按 `--version` 从高到低依次试（#9890），见 [`first_bundled_models`]。
pub(crate) fn load_codex_bundled_models() -> Result<Vec<Value>, CodexBundledModelsError> {
    let mut candidates = vec![CodexCliCandidate::Detected];
    let mut desktop = Vec::new();
    push_desktop_codex_cli_candidates(&mut desktop, &mut HashSet::new(), &get_home_dir());
    candidates.extend(desktop.into_iter().map(CodexCliCandidate::Program));
    first_bundled_models(candidates, &get_codex_config_dir())
}

const CODEX_BUNDLED_MODELS_ARGS: &[&str] = &["debug", "models", "--bundled"];
const CODEX_CLI_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// 跑 `codex debug models --bundled` 的候选。
#[derive(Debug, Clone, PartialEq, Eq)]
enum CodexCliCandidate {
    /// 检测到的 `codex`（工具定位规则：PATH 默认入口、`.cmd` 垫片、WSL 目录覆盖）。
    Detected,
    /// 已知路径的程序（桌面版自带的 CLI）。
    Program(PathBuf),
}

impl CodexCliCandidate {
    fn label(&self) -> String {
        match self {
            Self::Detected => "codex".to_string(),
            Self::Program(path) => path.to_string_lossy().into_owned(),
        }
    }

    /// `Ok(None)`：没检测到 `codex`（不算失败，接着试别的候选）。
    fn run(
        &self,
        args: &[&str],
        working_dir: &Path,
    ) -> Result<Option<std::process::Output>, String> {
        match self {
            Self::Detected => match crate::commands::run_detected_tool_command_with_timeout(
                "codex",
                args,
                Some(CODEX_CLI_COMMAND_TIMEOUT),
                &[],
                working_dir,
            ) {
                Ok(output) => Ok(Some(output)),
                Err(err) if err.ends_with("is not installed") => Ok(None),
                Err(err) => Err(err),
            },
            Self::Program(path) => crate::commands::run_program_with_timeout(
                path,
                args,
                CODEX_CLI_COMMAND_TIMEOUT,
                working_dir,
            )
            .map(Some),
        }
    }
}

/// 多份 Codex 并存时，先探各自 `--version` 按版本号从高到低排序（版本相同或解析不到版本时
/// 保持原候选顺序），避免 PATH 上遗留的旧版 CLI 抢在更新的桌面版前面（#9890）。
/// 没检测到的 `codex` 直接去掉；只有一个候选时不探版本。
fn order_codex_cli_candidates_by_version(
    candidates: Vec<CodexCliCandidate>,
    working_dir: &Path,
) -> Vec<(CodexCliCandidate, Option<String>)> {
    if candidates.len() <= 1 {
        return candidates.into_iter().map(|c| (c, None)).collect();
    }

    let mut probed = Vec::new();
    for (index, candidate) in candidates.into_iter().enumerate() {
        let version = match candidate.run(&["--version"], working_dir) {
            Ok(None) => continue,
            Ok(Some(output)) if output.status.success() => {
                parse_codex_cli_version(&String::from_utf8_lossy(&output.stdout))
            }
            Ok(Some(_)) | Err(_) => None,
        };
        probed.push((index, version, candidate));
    }

    probed.sort_by(|(a_idx, a_ver, _), (b_idx, b_ver, _)| {
        match (a_ver.as_deref(), b_ver.as_deref()) {
            (Some(a), Some(b)) => {
                crate::services::provider::codex_official_models::compare_versions(b, a)
                    .then_with(|| a_idx.cmp(b_idx))
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a_idx.cmp(b_idx),
        }
    });

    probed
        .into_iter()
        .map(|(_, version, candidate)| (candidate, version))
        .collect()
}

/// 优先按版本从高到低依次跑各个候选的 `codex debug models --bundled`，返回第一份取得出模型的
/// 结果。没检测到的 `codex` 不算失败；一个都启动不了才是找不到命令行。
fn first_bundled_models(
    candidates: Vec<CodexCliCandidate>,
    working_dir: &Path,
) -> Result<Vec<Value>, CodexBundledModelsError> {
    let mut failure = None;
    for (candidate, version) in order_codex_cli_candidates_by_version(candidates, working_dir) {
        let label = candidate.label();
        match candidate.run(CODEX_BUNDLED_MODELS_ARGS, working_dir) {
            Ok(None) => {}
            Ok(Some(output)) => match bundled_models_from_output(&label, &output) {
                Ok(models) => {
                    log::debug!(
                        "Loaded Codex bundled catalog from `{label}` (version={})",
                        version.as_deref().unwrap_or("unknown")
                    );
                    return Ok(models);
                }
                Err(detail) => failure = Some(detail),
            },
            Err(err) => failure = Some(format!("`{label} debug models --bundled` 启动失败: {err}")),
        }
    }
    Err(failure.map_or(
        CodexBundledModelsError::NoCli,
        CodexBundledModelsError::Failed,
    ))
}

fn bundled_models_from_output(
    label: &str,
    output: &std::process::Output,
) -> Result<Vec<Value>, String> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`{label} debug models --bundled` 失败（{}）: {}",
            output.status,
            stderr.trim()
        ));
    }
    let catalog: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("`{label} debug models --bundled` 的输出不是 JSON: {e}"))?;
    catalog
        .get("models")
        .and_then(Value::as_array)
        .filter(|models| !models.is_empty())
        .cloned()
        .ok_or_else(|| format!("`{label} debug models --bundled` 的输出里没有模型"))
}

pub(crate) fn codex_model_rejects_web_search(model: &str) -> bool {
    let model = model.trim().to_ascii_lowercase();
    let model = model.rsplit('/').next().unwrap_or(model.as_str());
    CODEX_WEB_SEARCH_REJECT_MODEL_PREFIXES
        .iter()
        .any(|prefix| model.starts_with(prefix))
}

#[cfg(test)]
mod aggregation_catalog_tests {
    use super::*;
    #[test]
    fn build_simplified_catalog_leaves_stack_models_out_of_the_route_row() {
        let catalog = r#"{
            "models": [
                { "slug": "deepseek/deepseek-v4" },
                { "slug": "ccs-kimi/kimi-k3" }
            ]
        }"#;
        let result = build_simplified_catalog_from_texts("", catalog).expect("entries");
        let models: Vec<&str> = result["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["model"].as_str().unwrap())
            .collect();
        // 路由那家自己的 `vendor/model` 名字不受影响。
        assert_eq!(models, vec!["deepseek/deepseek-v4"]);
    }

    fn native_row(slug: &str, extra: Value) -> Value {
        let mut row = json!({
            "slug": slug,
            "priority": 1,
            "comp_hash": "3000",
            "supports_reasoning_summaries": true,
            "supports_parallel_tool_calls": false,
        });
        for (key, value) in extra.as_object().unwrap() {
            row[key] = value.clone();
        }
        row
    }

    #[test]
    fn multi_agent_v2_override_is_read_in_both_shapes() {
        assert!(codex_config_forces_multi_agent_v2(
            "[features]\nmulti_agent_v2 = true\n"
        ));
        assert!(codex_config_forces_multi_agent_v2(
            "[features.multi_agent_v2]\nenabled = true\nmax_threads = 4\n"
        ));
        assert!(codex_config_forces_multi_agent_v2(
            "features = { multi_agent_v2 = { enabled = true } }\n"
        ));
        for text in [
            "",
            "[features]\nmulti_agent_v2 = false\n",
            "[features.multi_agent_v2]\nmax_threads = 4\n",
            "[features]\nmulti_agent = true\n",
            "not toml = [",
        ] {
            assert!(!codex_config_forces_multi_agent_v2(text), "{text}");
        }
    }

    /// 打开「经典子 agent」后每一行都写 v1（官方行、Stack 行都写）；关着时官方行保持原值，
    /// Stack 行沿用模板的值。
    #[test]
    fn classic_subagents_stamp_every_stacked_catalog_row() {
        let plan = |classic: bool| {
            let native = normalize_codex_native_rows(vec![
                native_row(
                    "gpt-6-sol",
                    json!({ "base_instructions": "x", "multi_agent_version": "v2" }),
                ),
                native_row("gpt-5.5", json!({ "base_instructions": "x" })),
            ])
            .unwrap();
            let stacked_settings = json!({});
            plan_codex_stack_catalog(
                CodexStackRoute::Official {
                    native,
                    config_text: "",
                },
                &[CodexStackCatalogMember {
                    key: "ds",
                    provider_name: "DS",
                    row: CodexCatalogRow {
                        settings: &stacked_settings,
                        config_text: "model = \"deepseek-v4-pro\"\n",
                        profile: CodexCatalogToolProfile::NativeResponses,
                    },
                }],
                classic,
            )
            .unwrap()
        };

        let classic = plan(true);
        let models = classic["models"].as_array().unwrap();
        assert_eq!(models.len(), 3);
        for model in models {
            assert_eq!(model["multi_agent_version"], "v1", "{}", model["slug"]);
        }

        let native = plan(false);
        let models = native["models"].as_array().unwrap();
        assert_eq!(models[0]["slug"], "gpt-6-sol");
        assert_eq!(models[0]["multi_agent_version"], "v2");
        assert!(models[1].get("multi_agent_version").is_none());
    }

    /// #8485：第三方路由那家的行和 Stack 行同一个 `comp_hash`，两者之间切换时 Codex 不会先
    /// 用上一家压缩（上一家额度用完时压缩失败，会话每轮都卡在上一家）。名单为空时的目录
    /// 仍是模板的值。
    #[test]
    fn third_party_route_rows_share_the_stack_comp_hash() {
        let route_settings =
            json!({ "modelCatalog": { "models": [{ "model": "deepseek-v4-pro" }] } });
        let route_text = "model_provider = \"deepseek\"\nmodel = \"deepseek-v4-pro\"\n\
                          [model_providers.deepseek]\nbase_url = \"https://api.deepseek.com/v1\"\n";
        let profile = CodexCatalogToolProfile::NativeResponses;
        let plain = codex_model_catalog_from_settings(&route_settings, route_text, profile)
            .unwrap()
            .unwrap();
        assert_eq!(plain["models"][0]["comp_hash"], "3000");

        let stacked_settings = json!({});
        let stacked = plan_codex_stack_catalog(
            CodexStackRoute::ThirdParty(CodexCatalogRow {
                settings: &route_settings,
                config_text: route_text,
                profile,
            }),
            &[CodexStackCatalogMember {
                key: "ds",
                provider_name: "DS",
                row: CodexCatalogRow {
                    settings: &stacked_settings,
                    config_text: route_text,
                    profile,
                },
            }],
            false,
        )
        .unwrap();
        let models = stacked["models"].as_array().unwrap();
        assert_eq!(models[0]["slug"], "deepseek-v4-pro");
        assert_eq!(models[1]["slug"], "ccs-ds/deepseek-v4-pro");
        for model in models {
            assert_eq!(model["comp_hash"], "cc-switch", "{}", model["slug"]);
        }
    }

    fn auto_review_overrides(catalog: &Value) -> Vec<Option<&str>> {
        catalog["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                row.get("auto_review_model_override")
                    .and_then(Value::as_str)
            })
            .collect()
    }

    /// 卡上选的自动审批模型写进这张卡目录的每一行（主模型可以是任何一行）；不在模型列表里
    /// 就不写，用 Codex 的默认。
    #[test]
    fn card_auto_review_model_is_written_to_every_catalog_row() {
        let config = "model = \"deepseek-v4-pro\"\n";
        let settings = |auto_review: &str| {
            json!({
                "modelCatalog": {
                    "models": [
                        { "model": "deepseek-v4-pro" },
                        { "model": "deepseek-v4-flash" }
                    ],
                    "autoReviewModel": auto_review
                }
            })
        };
        let profile = CodexCatalogToolProfile::NativeResponses;

        let catalog =
            codex_model_catalog_from_settings(&settings(" deepseek-v4-flash "), config, profile)
                .unwrap()
                .expect("catalog");
        assert_eq!(
            auto_review_overrides(&catalog),
            vec![Some("deepseek-v4-flash"); 2]
        );

        for not_written in ["", "codex-auto-review"] {
            let catalog =
                codex_model_catalog_from_settings(&settings(not_written), config, profile)
                    .unwrap()
                    .expect("catalog");
            assert_eq!(
                auto_review_overrides(&catalog),
                vec![None; 2],
                "{not_written:?}"
            );
        }
    }

    /// 读回 live 目录时还原卡上选的审批模型；聚合设置写的 `ccs-*`、各行不一致的都不还原。
    #[test]
    fn simplified_catalog_restores_the_card_auto_review_model() {
        let catalog = |overrides: [&str; 2]| {
            json!({ "models": [
                { "slug": "deepseek-v4-pro", "auto_review_model_override": overrides[0] },
                { "slug": "deepseek-v4-flash", "auto_review_model_override": overrides[1] }
            ]})
            .to_string()
        };
        let restored = |overrides| {
            build_simplified_catalog_from_texts("", &catalog(overrides))
                .expect("entries")
                .get("autoReviewModel")
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        assert_eq!(
            restored(["deepseek-v4-flash", "deepseek-v4-flash"]).as_deref(),
            Some("deepseek-v4-flash")
        );
        assert_eq!(restored(["ccs-kimi/k3", "ccs-kimi/k3"]), None);
        assert_eq!(restored(["deepseek-v4-flash", "deepseek-v4-pro"]), None);

        let plain = r#"{ "models": [{ "slug": "deepseek-v4-pro" }] }"#;
        assert!(build_simplified_catalog_from_texts("", plain)
            .expect("entries")
            .get("autoReviewModel")
            .is_none());
    }
}

#[cfg(test)]
mod official_mirror_tests {
    use super::tests::DEEPSEEK_NATIVE_CONFIG;
    use super::*;

    mod per_model_tiers;
    mod reasoning_overrides;

    /// 在官方列表换成 `rows` 的情况下跑 `f`（本线程）。
    fn with_official_models<T>(rows: Vec<Value>, f: impl FnOnce() -> T) -> T {
        CODEX_OPENAI_OFFICIAL_MODELS_OVERRIDE.with(|slot| *slot.borrow_mut() = Some(rows));
        let out = f();
        CODEX_OPENAI_OFFICIAL_MODELS_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
        out
    }

    /// 官方 GPT 条目的形状：提示词在 `model_messages`，带 freeform 工具、Lite 协议、速度档。
    fn official_gpt_row(slug: &str, prompt: &str) -> Value {
        native_row(
            slug,
            json!({
                "display_name": slug.to_uppercase(),
                "model_messages": { "instructions_template": prompt },
                "apply_patch_tool_type": "freeform",
                "web_search_tool_type": "text_and_image",
                "tool_mode": "code_mode_only",
                "use_responses_lite": true,
                "visibility": "hide",
                "service_tiers": [{ "id": "priority", "name": "Fast" }],
                "additional_speed_tiers": ["fast"],
                "upgrade": { "model": "gpt-next" },
                "context_window": 272_000,
                "max_context_window": 872_000,
                "auto_compact_token_limit": 244_800,
                "effective_context_window_percent": 95,
                "supports_image_detail_original": true,
                "supported_reasoning_levels": [
                    { "effort": "low", "description": "l" },
                    { "effort": "xhigh", "description": "x" }
                ],
                "default_reasoning_level": "low",
            }),
        )
    }

    fn official_gpt_rows() -> Vec<Value> {
        normalize_codex_native_rows(vec![
            official_gpt_row("gpt-6", "GPT-6 base prompt"),
            official_gpt_row("gpt-6-sol", "GPT-6 Sol prompt"),
            official_gpt_row("gpt-5.5", "GPT-5.5 prompt"),
        ])
        .unwrap()
    }

    fn catalog_for(models: Value, config: &str, profile: CodexCatalogToolProfile) -> Vec<Value> {
        let settings = json!({ "modelCatalog": { "models": models } });
        codex_model_catalog_from_settings(&settings, config, profile)
            .unwrap()
            .unwrap()["models"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn card_can_keep_official_speed_tiers_on_native_gpt_rows() {
        let catalog = |keep: bool, profile| {
            let settings = json!({ "modelCatalog": {
                "models": [{ "model": "gpt-6-sol" }, { "model": "glm-5" }],
                "officialSpeedTiers": keep
            }});
            with_official_models(official_gpt_rows(), || {
                codex_model_catalog_from_settings(&settings, "", profile)
                    .unwrap()
                    .unwrap()
            })
        };
        let tiers = |catalog: &Value, row: usize| {
            (
                catalog["models"][row]["additional_speed_tiers"].clone(),
                catalog["models"][row]["service_tiers"].clone(),
            )
        };
        let official = (
            json!(["fast"]),
            json!([{ "id": "priority", "name": "Fast" }]),
        );
        let cleared = (json!([]), json!([]));

        let kept = catalog(true, CodexCatalogToolProfile::NativeResponses);
        assert_eq!(tiers(&kept, 0), official);
        // 模板生成的非 GPT 行没有官方档可还。
        assert_eq!(tiers(&kept, 1), cleared);
        // 默认关；Chat 转换会把 service_tier 转给不认它的上游，开了也不还。
        assert_eq!(
            tiers(&catalog(false, CodexCatalogToolProfile::NativeResponses), 0),
            cleared
        );
        assert_eq!(
            tiers(&catalog(true, CodexCatalogToolProfile::ProxyChat), 0),
            cleared
        );

        // 反向解析把开关还原到卡上，镜像行照旧只还原模型名。
        let restored = |catalog: &Value| {
            with_official_models(official_gpt_rows(), || {
                build_simplified_catalog_from_texts("", &catalog.to_string()).expect("entries")
            })
        };
        let simplified = restored(&kept);
        assert_eq!(simplified["officialSpeedTiers"], true);
        assert_eq!(simplified["models"][0], json!({ "model": "gpt-6-sol" }));
        assert!(
            restored(&catalog(false, CodexCatalogToolProfile::NativeResponses))
                .get("officialSpeedTiers")
                .is_none()
        );
    }

    #[test]
    fn official_models_match_like_codex() {
        let rows = official_gpt_rows();
        let found = |model: &str| {
            find_codex_official_model(model, &rows)
                .and_then(|row| row["slug"].as_str())
                .map(str::to_string)
        };
        // 最长前缀。
        assert_eq!(found("gpt-6-sol").as_deref(), Some("gpt-6-sol"));
        assert_eq!(found("gpt-6-sol-high").as_deref(), Some("gpt-6-sol"));
        assert_eq!(found("gpt-6-luna").as_deref(), Some("gpt-6"));
        // 去掉一层简单的命名空间。
        assert_eq!(found("openai/gpt-5.5").as_deref(), Some("gpt-5.5"));
        assert_eq!(found("my_relay-1/gpt-6-sol").as_deref(), Some("gpt-6-sol"));
        assert_eq!(found("a/b/gpt-5.5"), None);
        assert_eq!(found("bad ns/gpt-5.5"), None);
        assert_eq!(found("/gpt-5.5"), None);
        // 区分大小写，和 Codex 一样。
        assert_eq!(found("GPT-5.5"), None);
        assert_eq!(found("gpt-5"), None);
        assert_eq!(found("glm-5"), None);
    }

    #[test]
    fn native_gpt_rows_mirror_the_official_entry() {
        let models = with_official_models(official_gpt_rows(), || {
            catalog_for(
                json!([
                    // 未声明覆盖时，提示词、工具、思考档位和窗口保持官方值。
                    { "model": "gpt-6-sol" },
                    { "model": "glm-5" }
                ]),
                "",
                CodexCatalogToolProfile::NativeResponses,
            )
        });

        let gpt = &models[0];
        assert_eq!(gpt["slug"], "gpt-6-sol");
        assert_eq!(gpt["display_name"], "GPT-6-SOL");
        assert_eq!(
            gpt["model_messages"]["instructions_template"],
            "GPT-6 Sol prompt"
        );
        assert_eq!(gpt["apply_patch_tool_type"], "freeform");
        assert_eq!(gpt["web_search_tool_type"], "text_and_image");
        assert_eq!(gpt["tool_mode"], "code_mode_only");
        assert_eq!(gpt["context_window"], 272_000);
        assert_eq!(gpt["max_context_window"], 872_000);
        assert_eq!(gpt["auto_compact_token_limit"], 244_800);
        assert_eq!(gpt["default_reasoning_level"], "low");
        assert_eq!(gpt["supported_reasoning_levels"][1]["effort"], "xhigh");
        assert_eq!(gpt["supports_image_detail_original"], true);
        // 官方账号、官方后端的字段改掉。
        assert_eq!(gpt["use_responses_lite"], false);
        assert_eq!(gpt["visibility"], "list");
        assert_eq!(gpt["service_tiers"], json!([]));
        assert_eq!(gpt["additional_speed_tiers"], json!([]));
        assert_eq!(gpt["upgrade"], Value::Null);
        assert_eq!(gpt["priority"], 1000);

        // 没命中的行照旧：通用模板、去掉 custom 工具。
        let glm = &models[1];
        assert_eq!(glm["slug"], "glm-5");
        assert_eq!(glm["priority"], 1001);
        assert!(glm.get("model_messages").is_none());
        assert!(glm.get("apply_patch_tool_type").is_none());
        assert_eq!(glm["shell_type"], "shell_command");
    }

    #[test]
    fn official_gpt_rows_honor_explicit_context_windows() {
        with_official_models(official_gpt_rows(), || {
            for profile in [
                CodexCatalogToolProfile::NativeResponses,
                CodexCatalogToolProfile::ProxyChat,
            ] {
                let models = catalog_for(
                    json!([
                        { "model": "gpt-6-sol", "contextWindow": 1_050_000 },
                        { "model": "openai/gpt-5.5", "contextWindow": "512000" },
                        { "model": "gpt-6-sol-high", "contextWindow": 128_000 },
                        { "model": "gpt-6", "contextWindow": "" }
                    ]),
                    "",
                    profile,
                );
                for (model, window) in models.iter().zip([1_050_000, 512_000, 128_000]) {
                    assert_eq!(model["context_window"], window);
                    assert_eq!(model["max_context_window"], window);
                    assert_eq!(model["auto_compact_token_limit"], window * 9 / 10);
                    assert_eq!(model["effective_context_window_percent"], 95);
                    assert_eq!(model["apply_patch_tool_type"], "freeform");
                }
                assert_eq!(
                    models[0]["model_messages"]["instructions_template"],
                    "GPT-6 Sol prompt"
                );
                assert_eq!(models[3]["context_window"], 272_000);
                assert_eq!(models[3]["max_context_window"], 872_000);
                assert_eq!(models[3]["auto_compact_token_limit"], 244_800);
            }
        });
    }

    #[test]
    fn official_gpt_rows_honor_global_context_window_overrides() {
        with_official_models(official_gpt_rows(), || {
            let models = catalog_for(
                json!([
                    { "model": "gpt-6-sol" },
                    { "model": "gpt-5.5", "contextWindow": 512_000 }
                ]),
                "model_context_window = 1000000\nmodel_auto_compact_token_limit = 900000\n",
                CodexCatalogToolProfile::NativeResponses,
            );
            for model in models {
                // Codex clamps config overrides to max_context_window, so both must match.
                assert_eq!(model["context_window"], 1_000_000);
                assert_eq!(model["max_context_window"], 1_000_000);
                assert_eq!(model["auto_compact_token_limit"], 900_000);
            }
        });
    }

    #[test]
    fn gemini_context_windows_and_compaction_limits_agree_in_every_catalog_mode() {
        for profile in [
            CodexCatalogToolProfile::NativeResponses,
            CodexCatalogToolProfile::ProxyChat,
        ] {
            for window in [272_000_u64, 1_000_000] {
                let settings = json!({ "modelCatalog": { "models": [
                    { "model": "gemini-3.8-flash-high", "contextWindow": window },
                    { "model": "gemini-3.8-pro" }
                ] } });
                let single = codex_model_catalog_from_settings(&settings, "", profile)
                    .unwrap()
                    .unwrap();
                assert_eq!(single["models"][0]["context_window"], window);
                assert_eq!(single["models"][0]["max_context_window"], window);
                assert_eq!(
                    single["models"][0]["auto_compact_token_limit"],
                    window * 9 / 10
                );
                assert_eq!(single["models"][1]["context_window"], 128_000);

                let stacked = plan_codex_stack_catalog(
                    CodexStackRoute::ThirdParty(CodexCatalogRow {
                        settings: &json!({}),
                        config_text: "",
                        profile,
                    }),
                    &[CodexStackCatalogMember {
                        key: "gemini",
                        provider_name: "Gemini",
                        row: CodexCatalogRow {
                            settings: &settings,
                            config_text: "",
                            profile,
                        },
                    }],
                    false,
                )
                .unwrap();
                let model = &stacked["models"][0];
                assert_eq!(model["slug"], "ccs-gemini/gemini-3.8-flash-high");
                assert_eq!(model["context_window"], window);
                assert_eq!(model["auto_compact_token_limit"], window * 9 / 10);

                let global = codex_model_catalog_from_settings(
                    &settings,
                    "model_context_window = 512000\nmodel_auto_compact_token_limit = 400000\n",
                    profile,
                )
                .unwrap()
                .unwrap();
                for model in global["models"].as_array().unwrap() {
                    assert_eq!(model["context_window"], 512_000);
                    assert_eq!(model["max_context_window"], 512_000);
                    assert_eq!(model["auto_compact_token_limit"], 400_000);
                }
            }
        }
    }

    #[test]
    fn official_gpt_context_windows_survive_catalog_round_trip() {
        with_official_models(official_gpt_rows(), || {
            for window in [128_000, 512_000, 1_050_000] {
                let input = json!([{ "model": "gpt-6-sol", "contextWindow": window }]);
                let catalog = json!({ "models": catalog_for(
                    input.clone(), "", CodexCatalogToolProfile::NativeResponses,
                ) });
                let simplified =
                    build_simplified_catalog_from_texts("", &catalog.to_string()).unwrap();
                // Only the user's window is restored, without sticky official capabilities.
                assert_eq!(simplified["models"], input);
                let regenerated = codex_model_catalog_from_settings(
                    &json!({ "modelCatalog": simplified }),
                    "",
                    CodexCatalogToolProfile::NativeResponses,
                )
                .unwrap()
                .unwrap();
                assert_eq!(regenerated["models"], catalog["models"]);
                assert_eq!(regenerated["cc_switch_official_speed_tiers"], false);
            }
        });
    }

    #[test]
    fn official_gpt_global_context_windows_do_not_become_per_model_overrides() {
        with_official_models(official_gpt_rows(), || {
            let config = "model_context_window = 1000000\n";
            let catalog = json!({ "models": catalog_for(
                json!([{ "model": "gpt-6-sol" }]),
                config,
                CodexCatalogToolProfile::NativeResponses,
            ) });
            let simplified =
                build_simplified_catalog_from_texts(config, &catalog.to_string()).unwrap();
            assert_eq!(simplified["models"], json!([{ "model": "gpt-6-sol" }]));
            let regenerated = codex_model_catalog_from_settings(
                &json!({ "modelCatalog": simplified }),
                config,
                CodexCatalogToolProfile::NativeResponses,
            )
            .unwrap()
            .unwrap();
            assert_eq!(regenerated["models"], catalog["models"]);
            assert_eq!(regenerated["cc_switch_official_speed_tiers"], false);
        });
    }

    #[test]
    fn stacked_official_gpt_rows_keep_each_providers_context_window() {
        with_official_models(official_gpt_rows(), || {
            let route = json!({ "modelCatalog": { "models": [
                { "model": "gpt-6-sol", "contextWindow": 1_050_000 }
            ] } });
            let member = json!({ "modelCatalog": { "models": [
                { "model": "gpt-6-sol", "contextWindow": 512_000 }
            ] } });
            let catalog = plan_codex_stack_catalog(
                CodexStackRoute::ThirdParty(CodexCatalogRow {
                    settings: &route,
                    config_text: "",
                    profile: CodexCatalogToolProfile::NativeResponses,
                }),
                &[CodexStackCatalogMember {
                    key: "relay",
                    provider_name: "Relay",
                    row: CodexCatalogRow {
                        settings: &member,
                        config_text: "",
                        profile: CodexCatalogToolProfile::ProxyChat,
                    },
                }],
                false,
            )
            .unwrap();
            let models = catalog["models"].as_array().unwrap();
            for (model, window) in models.iter().zip([1_050_000, 512_000]) {
                assert_eq!(model["context_window"], window);
                assert_eq!(model["max_context_window"], window);
                assert_eq!(model["auto_compact_token_limit"], window * 9 / 10);
                assert_eq!(
                    model["model_messages"]["instructions_template"],
                    "GPT-6 Sol prompt"
                );
            }
        });
    }

    /// #8676：共用 `comp_hash` 的行切换时不压缩，所以按工具协议分组。镜像官方条目的第三方
    /// GPT 行（路由那家和 Stack 成员）保留 code mode，自成一组；direct 行仍是原来的值。
    /// GPT 行和直连目录里的同一行一致，`comp_hash` 也一样：聚合切回直连时不会先用直连不认识的
    /// `ccs-` 模型压缩（上游 #10926）。
    #[test]
    fn stack_rows_share_history_only_within_one_tool_protocol() {
        let gpt_settings = json!({ "modelCatalog": { "models": [{ "model": "gpt-6-sol" }] } });
        let gpt_text = "model = \"gpt-6-sol\"\n";
        let ds_settings = json!({ "modelCatalog": { "models": [{ "model": "deepseek-v4-pro" }] } });
        let ds_text = "model = \"deepseek-v4-pro\"\n";
        let profile = CodexCatalogToolProfile::NativeResponses;
        let row = |settings, config_text| CodexCatalogRow {
            settings,
            config_text,
            profile,
        };
        let (direct, stacked) = with_official_models(official_gpt_rows(), || {
            let direct = codex_model_catalog_from_settings(&gpt_settings, gpt_text, profile)
                .unwrap()
                .unwrap();
            let stacked = plan_codex_stack_catalog(
                CodexStackRoute::ThirdParty(row(&gpt_settings, gpt_text)),
                &[
                    CodexStackCatalogMember {
                        key: "relay",
                        provider_name: "Relay",
                        row: row(&gpt_settings, gpt_text),
                    },
                    CodexStackCatalogMember {
                        key: "ds",
                        provider_name: "DS",
                        row: row(&ds_settings, ds_text),
                    },
                ],
                false,
            )
            .unwrap();
            (direct, stacked)
        });

        let models = stacked["models"].as_array().unwrap();
        let slugs: Vec<&str> = models.iter().map(|m| m["slug"].as_str().unwrap()).collect();
        assert_eq!(
            slugs,
            vec!["gpt-6-sol", "ccs-relay/gpt-6-sol", "ccs-ds/deepseek-v4-pro"]
        );
        let mirrored = &direct["models"][0];
        assert_eq!(mirrored["tool_mode"], "code_mode_only");
        for gpt in &models[..2] {
            assert_eq!(gpt["comp_hash"], "3000", "{}", gpt["slug"]);
            for key in [
                "comp_hash",
                "tool_mode",
                "supports_search_tool",
                "model_messages",
            ] {
                assert_eq!(gpt[key], mirrored[key], "{} {key}", gpt["slug"]);
            }
        }
        assert!(models[2].get("tool_mode").is_none());
        assert_eq!(models[2]["comp_hash"], "cc-switch");
    }

    /// 官方各型号的 `comp_hash` 不同时，第三方路由的 GPT 组仍共用一个值（默认那家的），组内
    /// 切换不压缩（#8485）。官方路由的原生行不动，成员仍用自己的组名，不和官方行同值。
    #[test]
    fn stack_code_mode_group_takes_one_official_comp_hash_only_on_third_party_routes() {
        let mut official = official_gpt_rows();
        for row in &mut official {
            if row["slug"] == "gpt-6" {
                row["comp_hash"] = json!("3100");
            }
        }
        let settings = |model: &str| json!({ "modelCatalog": { "models": [{ "model": model }] } });
        let (sol, six) = (settings("gpt-6-sol"), settings("gpt-6"));
        let ds = settings("deepseek-v4-pro");
        let row = |settings| CodexCatalogRow {
            settings,
            config_text: "",
            profile: CodexCatalogToolProfile::NativeResponses,
        };
        let hashes = |route, member| {
            let catalog = with_official_models(official.clone(), || {
                plan_codex_stack_catalog(
                    route,
                    &[CodexStackCatalogMember {
                        key: "relay",
                        provider_name: "Relay",
                        row: row(member),
                    }],
                    false,
                )
                .unwrap()
            });
            catalog["models"]
                .as_array()
                .unwrap()
                .iter()
                .map(|model| model["comp_hash"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };

        let third_party = |settings| CodexStackRoute::ThirdParty(row(settings));
        assert_eq!(hashes(third_party(&sol), &six), ["3000", "3000"]);
        assert_eq!(hashes(third_party(&six), &sol), ["3100", "3100"]);
        assert_eq!(hashes(third_party(&ds), &six), ["cc-switch", "3100"]);
        let native = official
            .iter()
            .filter(|row| row["slug"] == "gpt-6-sol")
            .cloned()
            .collect();
        assert_eq!(
            hashes(
                CodexStackRoute::Official {
                    native,
                    config_text: "",
                },
                &six
            ),
            ["3000", "cc-switch-code_mode_only"]
        );
    }

    #[test]
    fn aliases_keep_their_own_name() {
        let models = with_official_models(official_gpt_rows(), || {
            catalog_for(
                json!([{ "model": "openai/gpt-5.5" }, { "model": "gpt-6-sol-high" }]),
                "",
                CodexCatalogToolProfile::NativeResponses,
            )
        });
        assert_eq!(models[0]["slug"], "openai/gpt-5.5");
        assert_eq!(models[0]["display_name"], "openai/gpt-5.5");
        assert_eq!(
            models[0]["model_messages"]["instructions_template"],
            "GPT-5.5 prompt"
        );
        assert_eq!(models[1]["slug"], "gpt-6-sol-high");
        assert_eq!(models[1]["display_name"], "gpt-6-sol-high");
        assert_eq!(
            models[1]["model_messages"]["instructions_template"],
            "GPT-6 Sol prompt"
        );
    }

    #[test]
    fn proxy_chat_gpt_rows_mirror_but_never_send_original_image_detail() {
        let models = with_official_models(official_gpt_rows(), || {
            catalog_for(
                json!([{ "model": "gpt-6-sol" }]),
                "",
                CodexCatalogToolProfile::ProxyChat,
            )
        });
        assert_eq!(
            models[0]["model_messages"]["instructions_template"],
            "GPT-6 Sol prompt"
        );
        assert_eq!(models[0]["apply_patch_tool_type"], "freeform");
        assert_eq!(models[0]["use_responses_lite"], false);
        assert_eq!(models[0]["supports_image_detail_original"], false);
    }

    #[test]
    fn anthropic_and_deepseek_rows_do_not_mirror_openai() {
        let (anthropic, deepseek) = with_official_models(official_gpt_rows(), || {
            (
                catalog_for(
                    json!([{ "model": "gpt-6-sol" }]),
                    "",
                    CodexCatalogToolProfile::Anthropic,
                ),
                catalog_for(
                    json!([{ "model": "gpt-6-sol" }]),
                    DEEPSEEK_NATIVE_CONFIG,
                    CodexCatalogToolProfile::NativeResponses,
                ),
            )
        });
        // Responses→Anthropic 的转换会丢掉 custom 工具：照旧用通用模板。
        assert!(anthropic[0].get("model_messages").is_none());
        assert!(anthropic[0].get("apply_patch_tool_type").is_none());
        // DeepSeek 官方网关按它自己的目录。
        assert_ne!(
            deepseek[0]["model_messages"]["instructions_template"],
            "GPT-6 Sol prompt"
        );
    }

    #[test]
    fn stacked_gpt_rows_mirror_under_their_prefixed_id() {
        let models = with_official_models(official_gpt_rows(), || {
            let route = json!({ "modelCatalog": { "models": [{ "model": "gpt-6-sol" }] } });
            let member = json!({ "modelCatalog": { "models": [{ "model": "gpt-6-sol" }] } });
            plan_codex_stack_catalog(
                CodexStackRoute::ThirdParty(CodexCatalogRow {
                    settings: &route,
                    config_text: "",
                    profile: CodexCatalogToolProfile::NativeResponses,
                }),
                &[CodexStackCatalogMember {
                    key: "relay",
                    provider_name: "Relay",
                    row: CodexCatalogRow {
                        settings: &member,
                        config_text: "",
                        profile: CodexCatalogToolProfile::ProxyChat,
                    },
                }],
                false,
            )
            .unwrap()["models"]
                .as_array()
                .unwrap()
                .clone()
        });
        // 两家都有 GPT-6 Sol：各一条，内容都是官方的。
        assert_eq!(models[0]["slug"], "gpt-6-sol");
        assert_eq!(models[1]["slug"], "ccs-relay/gpt-6-sol");
        for model in &models {
            assert_eq!(
                model["model_messages"]["instructions_template"],
                "GPT-6 Sol prompt"
            );
            assert_eq!(model["use_responses_lite"], false);
        }
        // 各家按自己的链路：走 Chat 的那家不发 original 精度的图片。
        assert_eq!(models[0]["supports_image_detail_original"], true);
        assert_eq!(models[1]["supports_image_detail_original"], false);
    }

    /// #9665：没配目录的行在直连下由 Codex 用官方条目（GPT-6 走 Lite），聚合下要一致；
    /// 显式配了目录的行、走 Chat 转换的行仍不用 Lite。
    #[test]
    fn stacked_rows_without_catalog_follow_codex_responses_lite_default() {
        let models = with_official_models(official_gpt_rows(), || {
            let bare = json!({});
            let explicit = json!({ "modelCatalog": { "models": [{ "model": "gpt-6-sol" }] } });
            let member = |key, settings, profile| CodexStackCatalogMember {
                key,
                provider_name: key,
                row: CodexCatalogRow {
                    settings,
                    config_text: "model = \"gpt-6-sol\"\n",
                    profile,
                },
            };
            plan_codex_stack_catalog(
                CodexStackRoute::ThirdParty(CodexCatalogRow {
                    settings: &bare,
                    config_text: "model = \"gpt-6-sol\"\n",
                    profile: CodexCatalogToolProfile::NativeResponses,
                }),
                &[
                    member("bare", &bare, CodexCatalogToolProfile::NativeResponses),
                    member(
                        "listed",
                        &explicit,
                        CodexCatalogToolProfile::NativeResponses,
                    ),
                    member("chat", &bare, CodexCatalogToolProfile::ProxyChat),
                ],
                false,
            )
            .unwrap()["models"]
                .as_array()
                .unwrap()
                .clone()
        });
        let lite: Vec<_> = models
            .iter()
            .map(|model| {
                (
                    model["slug"].as_str().unwrap().to_string(),
                    model["use_responses_lite"].clone(),
                )
            })
            .collect();
        assert_eq!(
            lite,
            vec![
                ("gpt-6-sol".to_string(), json!(true)),
                ("ccs-bare/gpt-6-sol".to_string(), json!(true)),
                ("ccs-listed/gpt-6-sol".to_string(), json!(false)),
                ("ccs-chat/gpt-6-sol".to_string(), json!(false)),
            ]
        );
    }

    /// 「打开终端」给没配目录的卡盖掉上一家留下的指针时生成的单模型目录，Lite 同样跟 Codex
    /// 的默认走（#9665）；走转换的卡、对不上官方条目的模型仍不用 Lite。
    #[test]
    fn single_model_catalog_follows_codex_responses_lite_default() {
        let lite = |model: &str, profile| {
            with_official_models(official_gpt_rows(), || {
                codex_single_model_catalog(model, "", profile).unwrap()["models"][0]
                    ["use_responses_lite"]
                    .clone()
            })
        };
        assert_eq!(
            lite("gpt-6-sol", CodexCatalogToolProfile::NativeResponses),
            json!(true)
        );
        assert_eq!(
            lite("gpt-6-sol", CodexCatalogToolProfile::ProxyChat),
            json!(false)
        );
        assert_ne!(
            lite("kimi-k2", CodexCatalogToolProfile::NativeResponses),
            json!(true)
        );
    }

    #[test]
    fn mirrored_rows_round_trip_as_bare_models() {
        let (catalog, simplified) = with_official_models(official_gpt_rows(), || {
            let catalog = json!({
                "models": catalog_for(
                    json!([
                        { "model": "gpt-6-sol" },
                        { "model": "glm-5", "displayName": "GLM 5", "contextWindow": 200_000 }
                    ]),
                    "",
                    CodexCatalogToolProfile::NativeResponses,
                )
            });
            let simplified = build_simplified_catalog_from_texts("", &catalog.to_string());
            (catalog, simplified)
        });
        // 官方的显示名、窗口、档位不能被当成用户填的存回去。
        assert_eq!(catalog["models"][0]["display_name"], "GPT-6-SOL");
        let rows = simplified.unwrap()["models"].as_array().unwrap().clone();
        assert_eq!(rows[0], json!({ "model": "gpt-6-sol" }));
        assert_eq!(rows[1]["model"], "glm-5");
        assert_eq!(rows[1]["displayName"], "GLM 5");
        assert_eq!(rows[1]["contextWindow"], 200_000);
    }

    #[test]
    fn mirrored_rows_use_and_round_trip_the_configured_display_name() {
        let (catalog, simplified) = with_official_models(official_gpt_rows(), || {
            let catalog = json!({
                "models": catalog_for(
                    json!([
                        // 精确命中和前缀命中的别名都用用户填的显示名（#9380）。
                        { "model": "gpt-6-sol", "displayName": "My Sol" },
                        { "model": "gpt-6-sol-special", "displayName": "gpt-6-sol" }
                    ]),
                    "",
                    CodexCatalogToolProfile::NativeResponses,
                )
            });
            let simplified = build_simplified_catalog_from_texts("", &catalog.to_string());
            (catalog, simplified)
        });
        let models = catalog["models"].as_array().unwrap();
        assert_eq!(models[0]["display_name"], "My Sol");
        assert_eq!(models[1]["display_name"], "gpt-6-sol");
        // 显示名不影响照搬官方的提示词。
        assert_eq!(
            models[1]["model_messages"]["instructions_template"],
            "GPT-6 Sol prompt"
        );
        let rows = simplified.unwrap()["models"].as_array().unwrap().clone();
        assert_eq!(
            rows[0],
            json!({ "model": "gpt-6-sol", "displayName": "My Sol" })
        );
        assert_eq!(
            rows[1],
            json!({ "model": "gpt-6-sol-special", "displayName": "gpt-6-sol" })
        );
    }

    #[test]
    fn renamed_mirror_is_told_apart_from_an_old_clone_by_description() {
        let rows = official_gpt_rows();
        let official = &rows[2];
        let mut mirror = codex_official_mirror_baseline(official, "gpt-5.5");
        mirror["description"] = json!("Official description");
        let mut official = official.clone();
        official["description"] = json!("Official description");
        mirror["display_name"] = json!("My GPT");
        assert!(is_codex_official_mirror(&mirror, "gpt-5.5", &official));
        // 旧版克隆模板时 description 跟着显示名走。
        let mut clone = mirror.clone();
        clone["description"] = json!("My GPT");
        assert!(!is_codex_official_mirror(&clone, "gpt-5.5", &official));
    }

    #[test]
    fn old_proxy_chat_clones_keep_their_user_values_on_round_trip() {
        // 旧版 ProxyChat 克隆 gpt-5.5 模板（带 model_messages），再叠用户填的值。
        let rows = official_gpt_rows();
        let settings = json!({ "modelCatalog": { "models": [
            { "model": "gpt-5.5", "displayName": "My GPT", "contextWindow": 200_000 },
            { "model": "gpt-6-sol" },
            // 窗口恰好等于官方默认、模态和并行也和官方一致：只有显示名能认出是旧克隆。
            { "model": "gpt-6", "displayName": "Old Six", "contextWindow": 272_000 }
        ] } });
        let old = codex_model_catalog_from_specs(
            &codex_catalog_model_specs(&settings),
            &rows[2],
            CodexCatalogToolProfile::ProxyChat,
            128_000,
        );
        let simplified = with_official_models(rows, || {
            build_simplified_catalog_from_texts("", &old.to_string())
        })
        .unwrap();
        let models = simplified["models"].as_array().unwrap();
        assert_eq!(models[0]["displayName"], "My GPT");
        assert_eq!(models[0]["contextWindow"], 200_000);
        // 克隆 gpt-5.5 的 gpt-6-sol 行：显示名、窗口都不是官方的，照旧还原，不当成镜像。
        assert_eq!(models[1]["model"], "gpt-6-sol");
        assert_ne!(models[1], json!({ "model": "gpt-6-sol" }));
        assert_eq!(models[2]["displayName"], "Old Six");
        assert_eq!(models[2]["contextWindow"], 272_000);
    }

    fn native_row(slug: &str, extra: Value) -> Value {
        let mut row = json!({
            "slug": slug,
            "priority": 1,
            "comp_hash": "3000",
            "supports_reasoning_summaries": true,
            "supports_parallel_tool_calls": false,
        });
        for (key, value) in extra.as_object().unwrap() {
            if value.is_null() {
                row.as_object_mut().unwrap().remove(key);
            } else {
                row[key] = value.clone();
            }
        }
        row
    }
}
