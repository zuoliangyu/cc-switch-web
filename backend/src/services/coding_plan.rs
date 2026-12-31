//! Token Plan / 编程套餐额度查询服务
//!
//! 支持 Kimi For Coding、智谱 GLM、MiniMax、OpenCode Go、Command Code、Ollama Cloud、
//! 小米 MiMo Token Plan、OpenKodo、StepFun Step Plan 的套餐额度查询。

use super::subscription::{
    CredentialStatus, QuotaTier, SubscriptionQuota, TIER_CREDITS, TIER_FIVE_HOUR,
    TIER_KIMI_MONTHLY_CODE, TIER_KIMI_MONTHLY_TOTAL, TIER_MONTHLY, TIER_WEEKLY_LIMIT,
};
use super::usage_http::{parse_f64, send_for_json, JsonReply};
use crate::codex_config::codex_url_host_matches_any;
use crate::provider::PaceWindow;
use std::time::{SystemTime, UNIX_EPOCH};

enum CodingPlanProvider {
    Kimi,
    ZhipuCn,
    ZhipuEn,
    MiniMaxCn,
    MiniMaxEn,
    /// OpenCode Go（$10/月订阅，美元额度三时间窗口）。base_url 分两个入口：
    /// `https://opencode.ai/inference/go/anthropic`（Anthropic 端，现行文档地址）
    /// 与 `https://opencode.ai/zen/go`（旧入口），OpenAI Chat 端分别是 `/inference/go/openai/v1` 与 `/zen/go/v1`。
    OpencodeGo,
    CommandCode,
    /// Ollama Cloud（Claude 端 `https://ollama.com`，OpenAI 端 `https://ollama.com/v1`）。
    /// 本地 Ollama（localhost:11434）没有额度，不命中。
    OllamaCloud,
    /// 小米 MiMo Token Plan（`https://token-plan-cn.xiaomimimo.com/anthropic`、`/v1`）。
    /// 按量付费的 `api.xiaomimimo.com` 是另一套 Key，走余额查询，不在此命中。
    MimoTokenPlan,
    /// OpenKodo（Claude 端 `https://api.openkodo.ai`，OpenAI 端加 `/v1`）。
    /// 旧域名 `api.openkodo.dev` 仍在服务，同一套账号。
    OpenKodo,
    /// StepFun Step Plan（`https://api.stepfun.com/step_plan[/v1]` 国内站、
    /// `https://api.stepfun.ai/step_plan[/v1]` 海外站）。按量付费的 `/v1` 走余额查询，不在此命中。
    StepFun,
}

fn detect_provider(base_url: &str) -> Option<CodingPlanProvider> {
    let host_is = |hosts: &[&str]| codex_url_host_matches_any(base_url, hosts);
    let path = url_path(base_url);
    let path_starts = |prefixes: &[&str]| prefixes.iter().any(|p| path.starts_with(p));
    if host_is(&["api.kimi.com", "api.kimi.ai"]) && path_starts(&["/coding"]) {
        // 国内站 api.kimi.com 与海外站 api.kimi.ai（Kimi For Coding Global）
        Some(CodingPlanProvider::Kimi)
    } else if host_is(&["bigmodel.cn"]) {
        Some(CodingPlanProvider::ZhipuCn)
    } else if host_is(&["api.z.ai"]) {
        Some(CodingPlanProvider::ZhipuEn)
    } else if host_is(&["api.minimaxi.com", "api.minimax.cn"]) {
        // 额度接口只在 api.minimaxi.com / api.minimax.io 有公开出处；国内新推理域名
        // api.minimax.cn 未见该接口文档，沿用旧域名（同一账号体系与 Key）
        Some(CodingPlanProvider::MiniMaxCn)
    } else if host_is(&["api.minimax.io"]) {
        Some(CodingPlanProvider::MiniMaxEn)
    } else if host_is(&["opencode.ai"]) && path_starts(&["/zen/go", "/inference/go"]) {
        // 同时覆盖 /zen/go 与 /zen/go/v1 两档 base；Zen 按量版（/zen/v1）
        // 没有任何用量/余额 API（实测 404），刻意不命中。
        Some(CodingPlanProvider::OpencodeGo)
    } else if host_is(&["api.commandcode.ai"])
        && (path == "/provider" || path.starts_with("/provider/"))
    {
        // 只有 /provider（Claude）与 /provider/v1（Codex）两个入口，不认 /providers。
        Some(CodingPlanProvider::CommandCode)
    } else if host_is(&["ollama.com"]) {
        Some(CodingPlanProvider::OllamaCloud)
    } else if host_is(&["token-plan-cn.xiaomimimo.com"]) {
        Some(CodingPlanProvider::MimoTokenPlan)
    } else if host_is(&["api.openkodo.ai", "api.openkodo.dev"]) {
        Some(CodingPlanProvider::OpenKodo)
    } else if host_is(&["api.stepfun.com", "api.stepfun.ai"])
        && (path == "/step_plan" || path.starts_with("/step_plan/"))
    {
        Some(CodingPlanProvider::StepFun)
    } else {
        None
    }
}

/// `base_url` 的路径部分（小写，不含查询串和片段），没有 scheme 也能取。
fn url_path(base_url: &str) -> String {
    let url = base_url.trim().to_ascii_lowercase();
    let rest = crate::codex_config::url_after_scheme(&url);
    let path = rest.find(['/', '?', '#']).map_or("", |i| &rest[i..]);
    path.split(['?', '#']).next().unwrap_or("").to_string()
}

/// 按地址认出的套餐 id，取值与前端 `CodingPlanProviderEntry.id` 一致。智谱团队版与
/// 个人版地址相同、无法自动区分，这里永远返回个人版。上游的深链导入也用它；Web 的
/// 深链在前端用 `detectCodingPlanProvider` 识别，后端只有 `frontend_parity_tests` 用。
#[cfg(test)]
pub(crate) fn detect_provider_id(base_url: &str) -> Option<&'static str> {
    Some(match detect_provider(base_url)? {
        CodingPlanProvider::Kimi => "kimi",
        CodingPlanProvider::ZhipuCn | CodingPlanProvider::ZhipuEn => "zhipu",
        CodingPlanProvider::MiniMaxCn | CodingPlanProvider::MiniMaxEn => "minimax",
        CodingPlanProvider::OpencodeGo => "opencode_go",
        CodingPlanProvider::CommandCode => "command_code",
        CodingPlanProvider::OllamaCloud => "ollama_cloud",
        CodingPlanProvider::MimoTokenPlan => "mimo",
        CodingPlanProvider::OpenKodo => "openkodo",
        CodingPlanProvider::StepFun => "stepfun",
    })
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn millis_to_iso8601(ms: i64) -> Option<String> {
    let secs = ms / 1000;
    let nsecs = ((ms % 1000) * 1_000_000) as u32;
    chrono::DateTime::from_timestamp(secs, nsecs).map(|dt| dt.to_rfc3339())
}

fn extract_reset_time(value: &serde_json::Value) -> Option<String> {
    if let Some(raw) = value.as_str() {
        return Some(raw.to_string());
    }
    if let Some(raw) = value.as_i64() {
        // 未激活的窗口可能返回 0 或负数；它们不表示真实重置时间。
        if raw <= 0 {
            return None;
        }
        let ms = if raw < 1_000_000_000_000 {
            raw * 1000
        } else {
            raw
        };
        return millis_to_iso8601(ms);
    }
    None
}

/// 账单周期跨短月或时区偏移变更时，以响应里的两个端点为准。
fn billing_window(start: Option<&str>, end: Option<&str>) -> PaceWindow {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    match (start.and_then(parse), end.and_then(parse)) {
        (Some(start), Some(end)) if end > start => {
            PaceWindow::Seconds((end - start).num_seconds() as u64)
        }
        (Some(_), Some(_)) => PaceWindow::Unknown,
        _ => PaceWindow::ByTier,
    }
}

fn make_error(message: String) -> SubscriptionQuota {
    SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: false,
        tiers: vec![],
        extra_usage: None,
        error: Some(message),
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        queried_at: Some(now_millis()),
    }
}

/// 凭据被拒（401/403）：标记为过期，错误文案带上状态码。
fn auth_error(status: reqwest::StatusCode) -> SubscriptionQuota {
    expired_key_error(format!("Authentication failed (HTTP {status})"))
}

fn expired_key_error(error: String) -> SubscriptionQuota {
    SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Expired,
        credential_message: Some("Invalid API key".to_string()),
        success: false,
        tiers: vec![],
        extra_usage: None,
        error: Some(error),
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        queried_at: Some(now_millis()),
    }
}

/// 套餐查询的结果。智谱个人版账户没有 Coding Plan（按量付费）时单独返回
/// `ZhipuNoPlan`（内含原来的失败结果），用量查询入口据此改查账户余额
/// （`commands::provider` 的 token_plan 分支）；不回落的调用方用 [`Self::into_quota`]。
pub(crate) enum CodingPlanOutcome {
    Quota(SubscriptionQuota),
    ZhipuNoPlan(SubscriptionQuota),
    /// MiniMax 按量付费 Key：没有套餐额度可查，调用方改查余额。
    MiniMaxPayg(SubscriptionQuota),
}

impl CodingPlanOutcome {
    pub(crate) fn into_quota(self) -> SubscriptionQuota {
        match self {
            Self::Quota(quota) | Self::ZhipuNoPlan(quota) | Self::MiniMaxPayg(quota) => quota,
        }
    }
}

/// Resolve the Kimi quota API root from the user's configured `base_url`.
///
/// Kimi For Coding 分国内站与海外站（「Kimi For Coding Global」，www.kimi.ai +
/// api.kimi.ai），两套账号体系互不鉴权：拿海外 Key 查国内端点（或反过来）只会
/// 得到 401，所以额度查询必须跟着 provider 所在区域走。Coding 数据面的 API 根
/// 在两个区域都固定是 `{host}/coding/v1`——像 Claude Code 的
/// `ANTHROPIC_BASE_URL=https://api.kimi.ai/coding/` 这类不带 `/v1` 的写法，
/// 直接拼 `/usages` 会 404（实测两端点均如此），这里统一归一到带 `/v1` 的根。
fn kimi_quota_base(base_url: &str) -> &'static str {
    if codex_url_host_matches_any(base_url, &["api.kimi.ai"]) {
        "https://api.kimi.ai/coding/v1"
    } else {
        "https://api.kimi.com/coding/v1"
    }
}

async fn query_kimi(base_url: &str, api_key: &str) -> SubscriptionQuota {
    query_kimi_with_base(kimi_quota_base(base_url), api_key).await
}

/// `base_url` is the Kimi Code API root (`https://api.kimi.ai/coding/v1` for
/// global accounts); `token` is an API key or an official OAuth access token.
pub(crate) async fn query_kimi_at(
    base_url: &str,
    token: &str,
) -> Result<SubscriptionQuota, String> {
    Ok(query_kimi_with_base(base_url, token).await)
}

async fn query_kimi_with_base(base_url: &str, api_key: &str) -> SubscriptionQuota {
    let client = crate::proxy::http_client::provider_scoped_for_url(base_url);

    let request = client
        .get(format!("{}/usages", base_url.trim_end_matches('/')))
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(10));
    let body = match send_for_json(request).await {
        Ok(JsonReply::Body(body)) => body,
        Ok(JsonReply::Denied(status)) => return auth_error(status),
        Ok(JsonReply::Failed(message)) | Err(message) => return make_error(message),
    };

    let mut tiers = Vec::new();

    if let Some(limits) = body.get("limits").and_then(|value| value.as_array()) {
        for limit_item in limits {
            if let Some(detail) = limit_item.get("detail") {
                let limit = detail.get("limit").and_then(parse_f64).unwrap_or(1.0);
                let remaining = detail.get("remaining").and_then(parse_f64).unwrap_or(0.0);
                let resets_at = detail.get("resetTime").and_then(extract_reset_time);
                let used = (limit - remaining).max(0.0);
                let utilization = if limit > 0.0 {
                    (used / limit) * 100.0
                } else {
                    0.0
                };

                tiers.push(QuotaTier {
                    name: "five_hour".to_string(),
                    utilization,
                    resets_at,
                    pace_window: Default::default(),
                });
            }
        }
    }

    // 总体用量（周限额）。Kimi 2026-12-23 起新老套餐都取消了周额度，但为兼容旧客户端仍返回
    // 顶层 `usage`（实测是剩余 100/100 加每周重置时间，#11112）。实际生效的窗口以 `usages`
    // 为准：里面列了别的窗口却没有 `limit_7d`，就没有周额度；没有 `usages` 的旧响应照旧读。
    let has_window = |field: &str| {
        body.get("usages")
            .and_then(|usages| usages.get(field))
            .is_some_and(|entry| entry.is_object())
    };
    let weekly_removed = !has_window("limit_7d")
        && ["limit_5h", "limit_month_total", "limit_month_code"]
            .into_iter()
            .any(has_window);
    if let Some(usage) = body.get("usage").filter(|_| !weekly_removed) {
        let limit = usage.get("limit").and_then(parse_f64).unwrap_or(1.0);
        let remaining = usage.get("remaining").and_then(parse_f64).unwrap_or(0.0);
        let resets_at = usage.get("resetTime").and_then(extract_reset_time);
        let used = (limit - remaining).max(0.0);
        let utilization = if limit > 0.0 {
            (used / limit) * 100.0
        } else {
            0.0
        };

        tiers.push(QuotaTier {
            name: "weekly_limit".to_string(),
            utilization,
            resets_at,
            pace_window: Default::default(),
        });
    }

    // 新套餐只有 usages 比例字段，月总额度与月编程额度是两个独立的桶。
    // 旧计数字段存在时保留其结果（部分旧套餐的 ratio 曾返回 0），只补缺失的档位。
    if let Some(usages) = body.get("usages") {
        for (field, name) in [
            ("limit_5h", TIER_FIVE_HOUR),
            ("limit_7d", TIER_WEEKLY_LIMIT),
            ("limit_month_total", TIER_KIMI_MONTHLY_TOTAL),
            ("limit_month_code", TIER_KIMI_MONTHLY_CODE),
        ] {
            if tiers.iter().any(|tier| tier.name == name) {
                continue;
            }
            let Some(entry) = usages.get(field) else {
                continue;
            };
            let Some(utilization) = entry
                .get("used_ratio")
                .and_then(parse_f64)
                .map(|ratio| ratio * 100.0)
                .filter(|value| value.is_finite() && *value >= 0.0)
            else {
                continue;
            };
            tiers.push(QuotaTier {
                name: name.to_string(),
                utilization,
                resets_at: entry.get("reset_time").and_then(extract_reset_time),
                pace_window: Default::default(),
            });
        }
    }

    SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers,
        extra_usage: None,
        error: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        queried_at: Some(now_millis()),
    }
}

// 智谱 GLM 的 tier 名称——与 subscription 渲染层使用同一份 i18n key。
const ZHIPU_TIER_FIVE_HOUR: &str = "five_hour";
const ZHIPU_TIER_WEEKLY_LIMIT: &str = "weekly_limit";

/// 把智谱 `data` 里的 `limits[]` 解析成 tier 列表。
///
/// 按 `nextResetTime` 升序后：第 0 条 = 五小时桶（`five_hour`）、
/// 第 1 条 = 每周桶（`weekly_limit`）。老套餐（2026-02-12 前订阅）只回 1 条
/// `TOKENS_LIMIT`，自然降级为仅展示 `five_hour`；新套餐回 2 条。
/// 缺失 `nextResetTime` 时按 `i64::MAX` 排到末位。
///
/// 档名是按重置时间推断的，只有条目自带的 `unit`（3 = 5 小时，6 = 每周）与推断一致时
/// 才按档名算消耗节奏；没有 `unit` 或对不上就标 `Unknown`，不拿猜的周期画进度。
fn parse_zhipu_token_tiers(data: &serde_json::Value) -> Vec<QuotaTier> {
    let mut token_limits: Vec<(i64, f64, Option<String>, Option<i64>)> = Vec::new();
    if let Some(limits) = data.get("limits").and_then(|v| v.as_array()) {
        for limit_item in limits {
            let limit_type = limit_item
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            // 大小写不敏感比较：上游若把 "TOKENS_LIMIT" 改成小写或驼峰，依然能识别
            if !(limit_type.eq_ignore_ascii_case("TOKENS_LIMIT")
                || limit_type.eq_ignore_ascii_case("CREDIT_LIMIT"))
            {
                continue;
            }
            let percentage = limit_item
                .get("percentage")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let reset_ms = limit_item
                .get("nextResetTime")
                .and_then(|v| v.as_i64())
                .unwrap_or(i64::MAX);
            let reset_iso = if reset_ms == i64::MAX {
                None
            } else {
                millis_to_iso8601(reset_ms)
            };
            let unit = limit_item.get("unit").and_then(|v| v.as_i64());
            token_limits.push((reset_ms, percentage, reset_iso, unit));
        }
    }
    token_limits.sort_by_key(|(reset, _, _, _)| *reset);

    token_limits
        .into_iter()
        .enumerate()
        .filter_map(|(idx, (_, percentage, resets_at, unit))| {
            let (name, expected_unit) = match idx {
                0 => (ZHIPU_TIER_FIVE_HOUR, 3),
                1 => (ZHIPU_TIER_WEEKLY_LIMIT, 6),
                _ => return None,
            };
            Some(QuotaTier {
                name: name.to_string(),
                utilization: percentage,
                resets_at,
                pace_window: if unit == Some(expected_unit) {
                    PaceWindow::ByTier
                } else {
                    PaceWindow::Unknown
                },
            })
        })
        .collect()
}

/// Resolve the Zhipu quota endpoint from the user's configured `base_url`.
///
/// Zhipu ships as two distinct presets (Zhipu GLM = `open.bigmodel.cn`,
/// Zhipu GLM en = `api.z.ai`) that share the same quota path and JSON shape.
/// The quota endpoint lives on the same host as the user's coding endpoint,
/// so we route by `base_url` — no cross-host fallback, no auth-error heuristics.
fn zhipu_quota_base(base_url: &str) -> &'static str {
    if codex_url_host_matches_any(base_url, &["bigmodel.cn"]) {
        "https://open.bigmodel.cn"
    } else {
        "https://api.z.ai"
    }
}

async fn query_zhipu(base_url: &str, api_key: &str) -> CodingPlanOutcome {
    let url = format!(
        "{}/api/monitor/usage/quota/limit",
        zhipu_quota_base(base_url)
    );
    query_zhipu_at(&url, api_key).await
}

/// 拆出 url 参数便于用本地 server 测试鉴权失败 / 没有套餐两条路径。
async fn query_zhipu_at(url: &str, api_key: &str) -> CodingPlanOutcome {
    use CodingPlanOutcome::Quota;
    let client = crate::proxy::http_client::provider_scoped_for_url(url);

    let request = client
        .get(url)
        .header("Authorization", api_key)
        .header("Content-Type", "application/json")
        .header("Accept-Language", "en-US,en")
        .timeout(std::time::Duration::from_secs(10));
    let body = match send_for_json(request).await {
        Ok(JsonReply::Body(body)) => body,
        Ok(JsonReply::Denied(status)) => return Quota(auth_error(status)),
        Ok(JsonReply::Failed(message)) | Err(message) => return Quota(make_error(message)),
    };

    zhipu_outcome_from_body(&body)
}

/// 智谱个人版：账户没有 Coding Plan（按量付费）单独认出来，交给调用方改查余额。
fn zhipu_outcome_from_body(body: &serde_json::Value) -> CodingPlanOutcome {
    let quota = zhipu_quota_from_body(body);
    if zhipu_body_has_no_plan(body) {
        CodingPlanOutcome::ZhipuNoPlan(quota)
    } else {
        CodingPlanOutcome::Quota(quota)
    }
}

/// 按量账户查套餐时，接口回 HTTP 200 + 业务错误（2026-10-18 国内站实测）：
/// `{"code":500,"msg":"当前用户不存在coding plan","success":false}`。
/// 只认「msg 提到 coding plan 且说没有」，Key 无效（HTTP 401/403）、网络错误、
/// 其他业务错误都不算，免得把真故障显示成余额。英文站文案未实测，关键词放宽了几个说法。
fn zhipu_body_has_no_plan(body: &serde_json::Value) -> bool {
    if body.get("success").and_then(|v| v.as_bool()) != Some(false) {
        return false;
    }
    let msg = body
        .get("msg")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let compact: String = msg
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
        .collect();
    compact.contains("codingplan")
        && [
            "不存在",
            "没有",
            "未开通",
            "not exist",
            "not found",
            "not have",
            "doesn't have",
            "no coding plan",
            "not subscribed",
        ]
        .iter()
        .any(|kw| msg.contains(kw))
}

/// 解析智谱额度响应体。
fn zhipu_quota_from_body(body: &serde_json::Value) -> SubscriptionQuota {
    if body.get("success").and_then(|value| value.as_bool()) == Some(false) {
        let msg = body
            .get("msg")
            .and_then(|value| value.as_str())
            .unwrap_or("Unknown error");
        return make_error(format!("API error: {msg}"));
    }

    let data = match body.get("data") {
        Some(value) => value,
        None => return make_error("Missing 'data' field in response".to_string()),
    };

    let tiers = parse_zhipu_token_tiers(data);

    let level = data
        .get("level")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string());

    SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: level,
        success: true,
        tiers,
        extra_usage: None,
        error: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        queried_at: Some(now_millis()),
    }
}

/// MiniMax 按量付费 Key（`sk-api-`，套餐 Key 是 `sk-cp-`）。按量 Key 查套餐额度接口也返回
/// 成功 + 剩余 100%，窗口起点就是查询那一刻（2026-12-29 国际站实测），响应里没有「无套餐」
/// 标记，只能查之前按前缀分开。与前端 `isMinimaxPaygKey` 一致。
fn is_minimax_payg_key(api_key: &str) -> bool {
    api_key.trim().starts_with("sk-api-")
}

async fn query_minimax(api_key: &str, is_cn: bool) -> SubscriptionQuota {
    let client = crate::proxy::http_client::provider_scoped();
    let api_domain = if is_cn {
        "api.minimaxi.com"
    } else {
        "api.minimax.io"
    };
    let url = format!("https://{api_domain}/v1/api/openplatform/coding_plan/remains");

    let request = client
        .get(&url)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Content-Type", "application/json")
        .timeout(std::time::Duration::from_secs(10));
    let body = match send_for_json(request).await {
        Ok(JsonReply::Body(body)) => body,
        Ok(JsonReply::Denied(status)) => return auth_error(status),
        Ok(JsonReply::Failed(message)) | Err(message) => return make_error(message),
    };

    if let Some(base_resp) = body.get("base_resp") {
        let status_code = base_resp
            .get("status_code")
            .and_then(|value| value.as_i64())
            .unwrap_or(-1);
        if status_code != 0 {
            let msg = base_resp
                .get("status_msg")
                .and_then(|value| value.as_str())
                .unwrap_or("Unknown error");
            return make_error(format!("API error (code {status_code}): {msg}"));
        }
    }

    let mut tiers = Vec::new();
    if let Some(model_remains) = body.get("model_remains").and_then(|value| value.as_array()) {
        if let Some(item) = model_remains.first() {
            let interval_total = item
                .get("current_interval_total_count")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            let interval_remaining = item
                .get("current_interval_usage_count")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            let end_time = item.get("end_time").and_then(|value| value.as_i64());

            if interval_total > 0.0 {
                tiers.push(QuotaTier {
                    name: "five_hour".to_string(),
                    utilization: ((interval_total - interval_remaining) / interval_total) * 100.0,
                    resets_at: end_time.and_then(millis_to_iso8601),
                    pace_window: Default::default(),
                });
            }

            let weekly_total = item
                .get("current_weekly_total_count")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            let weekly_remaining = item
                .get("current_weekly_usage_count")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            let weekly_end = item.get("weekly_end_time").and_then(|value| value.as_i64());

            if weekly_total > 0.0 {
                tiers.push(QuotaTier {
                    name: "weekly_limit".to_string(),
                    utilization: ((weekly_total - weekly_remaining) / weekly_total) * 100.0,
                    resets_at: weekly_end.and_then(millis_to_iso8601),
                    pace_window: Default::default(),
                });
            }
        }
    }

    SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers,
        extra_usage: None,
        error: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        queried_at: Some(now_millis()),
    }
}

// ── OpenCode Go ─────────────────────────────────────────────

const OPENCODE_GO_TIER_FIVE_HOUR: &str = "five_hour";
const OPENCODE_GO_TIER_WEEKLY_LIMIT: &str = "weekly_limit";
const OPENCODE_GO_TIER_MONTHLY: &str = "monthly";

/// 解析 OpenCode Go usage 端点响应为 tier 列表。
///
/// 响应形态：`{"usage":{"rolling"|"weekly"|"monthly":{"status":"ok"|"rate-limited",
/// "percent":0-100 已用整数,"resetsAt":ISO8601}}}`，三窗口对应文档口径
/// $12/5h、$30/周、$60/月（端点不回传金额，仅百分比）。
///
/// 该端点是第一方但未文档化的路由，上线当天就改过一次形态，故逐窗口防御
/// 解析：缺失或 percent 不可解析的窗口跳过，不整体失败。percent 为 0 时上游的
/// `resetsAt` 是「now+窗口时长」的占位值，丢弃不展示倒计时。
fn parse_opencode_go_tiers(body: &serde_json::Value) -> Vec<QuotaTier> {
    const WINDOWS: [(&str, &str); 3] = [
        ("rolling", OPENCODE_GO_TIER_FIVE_HOUR),
        ("weekly", OPENCODE_GO_TIER_WEEKLY_LIMIT),
        ("monthly", OPENCODE_GO_TIER_MONTHLY),
    ];
    let Some(usage) = body.get("usage") else {
        return Vec::new();
    };
    let mut tiers = Vec::new();
    for (key, tier_name) in WINDOWS {
        let Some(window) = usage.get(key) else {
            continue;
        };
        let Some(percent) = window.get("percent").and_then(parse_f64) else {
            continue;
        };
        let resets_at = if percent > 0.0 {
            window.get("resetsAt").and_then(extract_reset_time)
        } else {
            None
        };
        tiers.push(QuotaTier {
            name: tier_name.to_string(),
            utilization: percent,
            resets_at,
            pace_window: Default::default(),
        });
    }
    tiers
}

async fn query_opencode_go(api_key: &str) -> SubscriptionQuota {
    let client = crate::proxy::http_client::provider_scoped();

    // 用量端点只认 `Authorization: Bearer`，与旧推理入口 /zen/go 只认
    // x-api-key 正好相反，不能互换。
    let request = client
        .get("https://opencode.ai/inference/go/v1/usage")
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(15));
    let body = match send_for_json(request).await {
        Ok(JsonReply::Body(body)) => body,
        // 403：key 本身有效（Zen 与 Go 共用同一把 workspace API key），但该 workspace
        // 没有 Go 订阅——与 401 认证失败分开提示。
        Ok(JsonReply::Denied(reqwest::StatusCode::FORBIDDEN)) => {
            return make_error(
                "API key is valid but has no OpenCode Go subscription (HTTP 403)".to_string(),
            )
        }
        Ok(JsonReply::Denied(status)) => return auth_error(status),
        Ok(JsonReply::Failed(message)) | Err(message) => return make_error(message),
    };

    let tiers = parse_opencode_go_tiers(&body);
    // 三个窗口一个都没解析出来 = 响应形态不认识，明确报错而不是渲染一张空卡片。
    if tiers.is_empty() {
        return make_error("Unexpected usage response shape".to_string());
    }

    SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers,
        extra_usage: None,
        error: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        queried_at: Some(now_millis()),
    }
}

// ── Ollama Cloud ─────────────────────────────────────────────

/// 解析 `GET https://ollama.com/api/balance`（docs.ollama.com/api/balance）。
///
/// 现行套餐：`included.balance_usd`（本期剩余）/ `included.allowance_usd`（本期总额），
/// 本期截止 `included.period.until`，折成一档月度百分比。旧套餐 `included` 下是
/// `session` / `weekly` 两档，各带 `remaining_percent`（0–100）与 `resets_at`。
/// `purchased.balance_usd`（另购余额）不进额度档：卡片的余额行只认 Codex Credits。
fn parse_ollama_cloud_tiers(body: &serde_json::Value) -> Vec<QuotaTier> {
    let Some(included) = body.get("included") else {
        return Vec::new();
    };
    let balance = included.get("balance_usd").and_then(parse_f64);
    let allowance = included.get("allowance_usd").and_then(parse_f64);
    if let (Some(balance), Some(allowance)) = (balance, allowance) {
        if allowance > 0.0 {
            let period = &included["period"];
            let start = period.get("from").and_then(extract_reset_time);
            let end = period.get("until").and_then(extract_reset_time);
            let used = (allowance - balance).clamp(0.0, allowance);
            return vec![QuotaTier {
                name: TIER_MONTHLY.to_string(),
                utilization: used / allowance * 100.0,
                pace_window: billing_window(start.as_deref(), end.as_deref()),
                resets_at: end,
            }];
        }
    }

    let mut tiers = Vec::new();
    for (key, tier_name) in [("session", TIER_FIVE_HOUR), ("weekly", TIER_WEEKLY_LIMIT)] {
        let Some(window) = included.get(key) else {
            continue;
        };
        let Some(remaining) = window.get("remaining_percent").and_then(parse_f64) else {
            continue;
        };
        tiers.push(QuotaTier {
            name: tier_name.to_string(),
            utilization: (100.0 - remaining).clamp(0.0, 100.0),
            resets_at: window.get("resets_at").and_then(extract_reset_time),
            pace_window: Default::default(),
        });
    }
    tiers
}

// ── OpenKodo ─────────────────────────────────────────────────

const OPENKODO_USAGE_URL: &str = "https://api.openkodo.ai/api/plugin/usage";

/// 解析 `GET /api/plugin/usage`（openkodo.ai/docs/api「Subscription usage」）。
///
/// 只取三个百分比：每个模型的月上限都等于整份套餐，混用时按占比折算，官方写明
/// `*_micros` 不是美元余额，所以不显示金额。缺失或不可解析的窗口跳过。
fn parse_openkodo_tiers(body: &serde_json::Value) -> Vec<QuotaTier> {
    [
        ("window_5h_used_pct", "resets_5h_at", TIER_FIVE_HOUR),
        ("window_7d_used_pct", "resets_7d_at", TIER_WEEKLY_LIMIT),
        ("plan_used_pct", "period_end", TIER_MONTHLY),
    ]
    .into_iter()
    .filter_map(|(used_key, reset_key, tier_name)| {
        let percent = body
            .get(used_key)
            .and_then(parse_f64)
            .filter(|value| value.is_finite())?;
        Some(QuotaTier {
            name: tier_name.to_string(),
            utilization: percent.clamp(0.0, 100.0),
            // 没有时间时服务端会回 Go 的零值 `0001-01-01T00:00:00Z`
            resets_at: body
                .get(reset_key)
                .and_then(extract_reset_time)
                .filter(|time| !time.is_empty() && !time.starts_with("0001-")),
            pace_window: Default::default(),
        })
    })
    .collect()
}

async fn query_openkodo(api_key: &str) -> Result<SubscriptionQuota, String> {
    query_openkodo_at(OPENKODO_USAGE_URL, api_key).await
}

async fn query_openkodo_at(url: &str, api_key: &str) -> Result<SubscriptionQuota, String> {
    let client = crate::proxy::http_client::provider_scoped_for_url(url);
    let request = client
        .get(url)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(15));
    let body = match send_for_json(request).await? {
        JsonReply::Body(body) => body,
        JsonReply::Denied(status) => return Ok(auth_error(status)),
        JsonReply::Failed(message) => return Ok(make_error(message)),
    };

    // 只充了钱包、没订套餐的账户：额度为 0，接口也不返回钱包余额
    let no_plan = body
        .get("credits_included_micros")
        .and_then(parse_f64)
        .is_some_and(|included| included <= 0.0);
    if no_plan {
        return Ok(make_error(
            "No active OpenKodo plan on this account (wallet balance is not reported)".to_string(),
        ));
    }
    let tiers = parse_openkodo_tiers(&body);
    if tiers.is_empty() {
        return Ok(make_error("Unexpected usage response shape".to_string()));
    }

    Ok(SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers,
        extra_usage: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: body
            .get("plan")
            .and_then(|plan| plan.as_str())
            .map(str::trim)
            .filter(|plan| !plan.is_empty())
            .map(str::to_string),
        error: None,
        queried_at: Some(now_millis()),
    })
}

// ── 小米 MiMo Token Plan ─────────────────────────────────────

/// MiMo 的周期时间是「UTC，`YYYY-MM-DD HH:mm:ss`」（无 `T`、无时区），WebKit 的
/// `Date` 不认这种写法，这里转成 RFC 3339；已经是别的格式时照原样交给通用解析。
fn mimo_period_time(value: &serde_json::Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M:%S") {
            return Some(naive.and_utc().to_rfc3339());
        }
    }
    extract_reset_time(value)
}

/// 解析 `GET /v1/platform/token_plan`（mimo.mi.com/docs/zh-CN/api/asset/credits-get）。
///
/// `quota.total_credits`（本期总额，含补偿积分）/ `used_credits` / `remaining_credits`
/// 折成一档用量百分比，本期截止 `period.end_at` 作重置时间。套餐有月付也有年付，
/// 周期长短不固定，所以用通用的「额度」档，不冒充「每月」；档名推不出周期，
/// 消耗节奏按 `period` 的起止算。
fn parse_mimo_token_plan_tiers(body: &serde_json::Value) -> Vec<QuotaTier> {
    let Some(quota) = body.get("quota") else {
        return Vec::new();
    };
    let Some(total) = quota.get("total_credits").and_then(parse_f64) else {
        return Vec::new();
    };
    if !total.is_finite() || total <= 0.0 {
        return Vec::new();
    }
    let used = match quota.get("used_credits").and_then(parse_f64) {
        Some(used) => used,
        None => match quota.get("remaining_credits").and_then(parse_f64) {
            Some(remaining) => total - remaining,
            None => return Vec::new(),
        },
    };
    let period_time = |key: &str| {
        body.get("period")
            .and_then(|period| period.get(key))
            .and_then(mimo_period_time)
    };
    let start = period_time("start_at");
    let end = period_time("end_at");
    vec![QuotaTier {
        name: TIER_CREDITS.to_string(),
        utilization: (used / total * 100.0).clamp(0.0, 100.0),
        pace_window: billing_window(start.as_deref(), end.as_deref()),
        resets_at: end,
    }]
}

async fn query_mimo_token_plan(api_key: &str) -> Result<SubscriptionQuota, String> {
    let client = crate::proxy::http_client::provider_scoped();
    let request = client
        .get("https://token-plan-cn.xiaomimimo.com/v1/platform/token_plan")
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(15));
    let body = match send_for_json(request).await? {
        JsonReply::Body(body) => body,
        // 401：Key 无效，或把按量付费的 sk- Key 用在了 Token Plan 上
        JsonReply::Denied(reqwest::StatusCode::UNAUTHORIZED) => {
            return Ok(expired_key_error(
                "Authentication failed (HTTP 401): use the Token Plan API key (tp-...)"
                    .to_string(),
            ))
        }
        // 403：地区不支持或 Key 被风控，官方建议换一个新 Key
        JsonReply::Denied(status) => {
            return Ok(expired_key_error(format!(
                "MiMo rejected this API key: region not supported or blocked by risk control (HTTP {status})"
            )))
        }
        JsonReply::Failed(message) => return Ok(make_error(message)),
    };

    let tiers = parse_mimo_token_plan_tiers(&body);
    if tiers.is_empty() {
        return Ok(make_error(
            "No Token Plan credits on this account".to_string(),
        ));
    }

    Ok(SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers,
        extra_usage: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        error: None,
        queried_at: Some(now_millis()),
    })
}

async fn query_ollama_cloud(api_key: &str) -> Result<SubscriptionQuota, String> {
    let client = crate::proxy::http_client::provider_scoped();
    let request = client
        .get("https://ollama.com/api/balance")
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(15));
    let body = match send_for_json(request).await? {
        JsonReply::Body(body) => body,
        JsonReply::Denied(reqwest::StatusCode::FORBIDDEN) => {
            return Ok(make_error(
                "Ollama account is suspended (HTTP 403)".to_string(),
            ))
        }
        JsonReply::Denied(status) => return Ok(auth_error(status)),
        JsonReply::Failed(message) => return Ok(make_error(message)),
    };

    let tiers = parse_ollama_cloud_tiers(&body);
    if tiers.is_empty() {
        // 按量付费账户 allowance_usd 为 0，没有套餐额度可显示
        let no_plan = body
            .get("included")
            .and_then(|included| included.get("allowance_usd"))
            .and_then(parse_f64)
            .is_some_and(|allowance| allowance <= 0.0);
        return Ok(make_error(if no_plan {
            "No included Ollama Cloud credits on this account (pay-as-you-go)".to_string()
        } else {
            "Unexpected balance response shape".to_string()
        }));
    }

    Ok(SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers,
        extra_usage: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        error: None,
        queried_at: Some(now_millis()),
    })
}

// ── Command Code ─────────────────────────────────────────────

/// Command Code 的 `/alpha` 控制面接口固定在根域名；推理数据面才使用
/// `/provider` / `/provider/v1`。不要复用 provider 的 base_url。
const COMMAND_CODE_API_BASE: &str = "https://api.commandcode.ai";

enum CommandCodeFetch {
    Body(serde_json::Value),
    AuthExpired,
    Error(String),
}

fn command_code_url(base_url: &str, path: &str, params: &[(&str, &str)]) -> Result<String, String> {
    let mut url = url::Url::parse(&format!("{}{}", base_url.trim_end_matches('/'), path))
        .map_err(|e| format!("Invalid Command Code endpoint: {e}"))?;
    if !params.is_empty() {
        let mut query = url.query_pairs_mut();
        for (key, value) in params {
            query.append_pair(key, value);
        }
    }
    Ok(url.into())
}

/// `/alpha` 是官方 CLI 使用的私有路由，未公开文档化；保持宽松解析。
async fn fetch_command_code_json(
    client: &reqwest::Client,
    base_url: &str,
    path: &str,
    params: &[(&str, &str)],
    api_key: &str,
) -> Result<CommandCodeFetch, String> {
    let url = command_code_url(base_url, path, params)?;
    let response = client
        .get(url)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Ok(CommandCodeFetch::AuthExpired);
    }

    let raw = response
        .bytes()
        .await
        .map_err(|e| format!("Failed to read response: {e}"))?;
    if !status.is_success() {
        let body = String::from_utf8_lossy(&raw);
        return Ok(CommandCodeFetch::Error(format!(
            "API error (HTTP {status}): {body}"
        )));
    }

    match serde_json::from_slice(&raw) {
        Ok(body) => Ok(CommandCodeFetch::Body(body)),
        Err(e) => Ok(CommandCodeFetch::Error(format!(
            "Failed to parse response: {e}"
        ))),
    }
}

fn command_code_window_tier(window: Option<&serde_json::Value>, name: &str) -> Option<QuotaTier> {
    let window = window?;
    let used = window.get("used").and_then(parse_f64)?;
    let cap = window.get("cap").and_then(parse_f64)?;
    if cap <= 0.0 {
        return None;
    }
    Some(QuotaTier {
        name: name.to_string(),
        utilization: used / cap * 100.0,
        resets_at: window.get("resetAt").and_then(extract_reset_time),
        pace_window: Default::default(),
    })
}

fn parse_command_code_quota(
    credits_response: &serde_json::Value,
    subscription_response: Option<&serde_json::Value>,
    summary_response: &serde_json::Value,
) -> SubscriptionQuota {
    let Some(credit_root) = credits_response.get("credits") else {
        return make_error("Missing 'credits' field in response".to_string());
    };
    let credit_values = credit_root;

    // Command Code 的 monthly tier 是套餐级月度额度；purchased/free credits
    // 只参与月度百分比计算，不参与 5h/weekly rolling window。与 OpenCode Go
    // 一致，frontend 只展示三类窗口的百分比和重置倒计时。
    let monthly_remaining = credit_values
        .get("monthlyCredits")
        .and_then(parse_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let purchased_remaining = credit_values
        .get("purchasedCredits")
        .and_then(parse_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let free_remaining = credit_values
        .get("freeCredits")
        .and_then(parse_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let total_remaining = monthly_remaining + purchased_remaining + free_remaining;
    let Some(total_spent) = summary_response.get("totalCost").and_then(parse_f64) else {
        return make_error("Missing 'totalCost' field in response".to_string());
    };
    let total_spent = total_spent.max(0.0);
    let total_pool = total_spent + total_remaining;

    let subscription = subscription_response.and_then(|body| body.get("data"));
    let period_end = subscription
        .and_then(|data| data.get("currentPeriodEnd"))
        .and_then(extract_reset_time);
    let period_start = subscription
        .and_then(|data| data.get("currentPeriodStart"))
        .and_then(extract_reset_time);
    let plan_id = subscription
        .and_then(|data| data.get("planId"))
        .and_then(|value| value.as_str())
        .or_else(|| credit_root.get("planId").and_then(|value| value.as_str()))
        .map(str::to_string);

    let mut tiers = Vec::new();
    // 实际 credits 响应把 windowLimits 放在 credits 同级；保留嵌套位置兼容
    // 已出现过的响应变体。
    if let Some(window_limits) = credits_response
        .get("windowLimits")
        .or_else(|| credit_root.get("windowLimits"))
    {
        if window_limits
            .get("limited")
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
        {
            if let Some(tier) =
                command_code_window_tier(window_limits.get("fiveHour"), TIER_FIVE_HOUR)
            {
                tiers.push(tier);
            }
            if let Some(tier) =
                command_code_window_tier(window_limits.get("weekly"), TIER_WEEKLY_LIMIT)
            {
                tiers.push(tier);
            }
        }
    }

    tiers.push(QuotaTier {
        name: TIER_MONTHLY.to_string(),
        // 三类 credits 和本期花费都是 0（订阅到期、没有余额）时没有任何额度可用，
        // 记作用完；记成 0 会被显示成「剩余 100%」（#10414）。
        utilization: if total_pool > 0.0 {
            total_spent / total_pool * 100.0
        } else {
            100.0
        },
        pace_window: billing_window(period_start.as_deref(), period_end.as_deref()),
        resets_at: period_end,
    });

    SubscriptionQuota {
        tool: "coding_plan".to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: plan_id,
        success: true,
        tiers,
        extra_usage: None,
        error: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        queried_at: Some(now_millis()),
    }
}

async fn query_command_code_at(base_url: &str, api_key: &str) -> Result<SubscriptionQuota, String> {
    let client = crate::proxy::http_client::provider_scoped_for_url(base_url);

    let whoami = match fetch_command_code_json(
        &client,
        base_url,
        "/alpha/whoami",
        &[("limits", "1")],
        api_key,
    )
    .await?
    {
        CommandCodeFetch::Body(body) => body,
        CommandCodeFetch::AuthExpired => return Ok(auth_error(reqwest::StatusCode::UNAUTHORIZED)),
        CommandCodeFetch::Error(error) => return Ok(make_error(error)),
    };

    let org_id = whoami
        .get("org")
        .and_then(|org| org.get("id"))
        .and_then(|id| id.as_str())
        .map(str::to_string);
    let org_params: Vec<(&str, &str)> = org_id
        .as_deref()
        .map(|id| vec![("orgId", id)])
        .unwrap_or_default();

    let credits = match fetch_command_code_json(
        &client,
        base_url,
        "/alpha/billing/credits",
        &org_params,
        api_key,
    )
    .await?
    {
        CommandCodeFetch::Body(body) => body,
        CommandCodeFetch::AuthExpired => return Ok(auth_error(reqwest::StatusCode::UNAUTHORIZED)),
        CommandCodeFetch::Error(error) => return Ok(make_error(error)),
    };

    let subscription = match fetch_command_code_json(
        &client,
        base_url,
        "/alpha/billing/subscriptions",
        &org_params,
        api_key,
    )
    .await?
    {
        CommandCodeFetch::Body(body) => Some(body),
        CommandCodeFetch::AuthExpired => return Ok(auth_error(reqwest::StatusCode::UNAUTHORIZED)),
        CommandCodeFetch::Error(error) => return Ok(make_error(error)),
    };

    let period_start = subscription
        .as_ref()
        .and_then(|body| body.get("data"))
        .and_then(|data| data.get("currentPeriodStart"))
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let mut summary_params: Vec<(&str, &str)> = Vec::new();
    if let Some(period_start) = period_start.as_deref() {
        summary_params.push(("since", period_start));
    }
    if let Some(org_id) = org_id.as_deref() {
        summary_params.push(("orgId", org_id));
    }
    let summary = match fetch_command_code_json(
        &client,
        base_url,
        "/alpha/usage/summary",
        &summary_params,
        api_key,
    )
    .await?
    {
        CommandCodeFetch::Body(body) => body,
        CommandCodeFetch::AuthExpired => return Ok(auth_error(reqwest::StatusCode::UNAUTHORIZED)),
        CommandCodeFetch::Error(error) => return Ok(make_error(error)),
    };

    Ok(parse_command_code_quota(
        &credits,
        subscription.as_ref(),
        &summary,
    ))
}

async fn query_command_code(api_key: &str) -> Result<SubscriptionQuota, String> {
    query_command_code_at(COMMAND_CODE_API_BASE, api_key).await
}

/// Key 只发往 StepFun 自己的两个地址，`base_url` 只用来选站点。
async fn query_stepfun(base_url: &str, api_key: &str) -> Result<SubscriptionQuota, String> {
    let mut quota = super::stepcode_account::quota::fetch_step_plan_quota(base_url, api_key)
        .await
        .map_err(|e| e.to_string())?;
    quota.tool = "coding_plan".to_string();
    Ok(quota)
}

pub async fn get_coding_plan_quota(
    base_url: &str,
    api_key: &str,
) -> Result<SubscriptionQuota, String> {
    query_coding_plan(base_url, api_key)
        .await
        .map(CodingPlanOutcome::into_quota)
}

/// 同 [`get_coding_plan_quota`]，但把「智谱账户没有 Coding Plan」单独返回，
/// 供用量查询入口改查余额。
pub(crate) async fn query_coding_plan(
    base_url: &str,
    api_key: &str,
) -> Result<CodingPlanOutcome, String> {
    use CodingPlanOutcome::Quota;

    if api_key.trim().is_empty() {
        return Ok(Quota(SubscriptionQuota::not_found("coding_plan")));
    }

    let provider = match detect_provider(base_url) {
        Some(provider) => provider,
        None => return Ok(Quota(SubscriptionQuota::not_found("coding_plan"))),
    };

    if matches!(
        provider,
        CodingPlanProvider::MiniMaxCn | CodingPlanProvider::MiniMaxEn
    ) && is_minimax_payg_key(api_key)
    {
        return Ok(CodingPlanOutcome::MiniMaxPayg(
            SubscriptionQuota::not_found("coding_plan"),
        ));
    }
    let quota = match provider {
        CodingPlanProvider::ZhipuCn | CodingPlanProvider::ZhipuEn => {
            return Ok(query_zhipu(base_url, api_key).await)
        }
        CodingPlanProvider::Kimi => query_kimi(base_url, api_key).await,
        CodingPlanProvider::MiniMaxCn => query_minimax(api_key, true).await,
        CodingPlanProvider::MiniMaxEn => query_minimax(api_key, false).await,
        CodingPlanProvider::OpencodeGo => query_opencode_go(api_key).await,
        CodingPlanProvider::CommandCode => query_command_code(api_key).await?,
        CodingPlanProvider::OllamaCloud => query_ollama_cloud(api_key).await?,
        CodingPlanProvider::MimoTokenPlan => query_mimo_token_plan(api_key).await?,
        CodingPlanProvider::OpenKodo => query_openkodo(api_key).await?,
        CodingPlanProvider::StepFun => query_stepfun(base_url, api_key).await?,
    };

    Ok(Quota(quota))
}

#[cfg(test)]
mod tests {
    use super::{
        detect_provider, parse_opencode_go_tiers, parse_zhipu_token_tiers, CodingPlanProvider,
        OPENCODE_GO_TIER_FIVE_HOUR, OPENCODE_GO_TIER_MONTHLY, OPENCODE_GO_TIER_WEEKLY_LIMIT,
        ZHIPU_TIER_FIVE_HOUR, ZHIPU_TIER_WEEKLY_LIMIT,
    };
    use super::{
        kimi_quota_base, parse_command_code_quota, parse_ollama_cloud_tiers, query_command_code_at,
        query_kimi_at, query_zhipu_at, zhipu_outcome_from_body, zhipu_quota_base,
        CodingPlanOutcome, CredentialStatus, TIER_FIVE_HOUR, TIER_MONTHLY, TIER_WEEKLY_LIMIT,
    };
    use serde_json::json;
    use std::io::{Read, Write};

    #[test]
    fn minimax_cn_detects_current_and_legacy_hosts() {
        for base_url in [
            "https://api.minimax.cn/v1",
            "https://API.MINIMAX.CN/anthropic",
            "https://api.minimaxi.com/v1",
        ] {
            assert!(matches!(
                detect_provider(base_url),
                Some(CodingPlanProvider::MiniMaxCn)
            ));
        }
        assert!(matches!(
            detect_provider("https://api.minimax.io/v1"),
            Some(CodingPlanProvider::MiniMaxEn)
        ));
        assert!(detect_provider("https://api.minimax.cn.example.com/v1").is_none());
        assert!(detect_provider("https://api.minimax.io.example.com/v1").is_none());
    }

    #[test]
    fn opencode_go_detects_current_and_legacy_bases_but_not_zen() {
        // Claude Desktop 预设 base 是 /inference/go/anthropic，Codex/OpenCode/Pi
        // 是 /inference/go/v1；旧入口 /zen/go[/v1] 仍可用，也要命中（上游 6837f361）。
        assert!(matches!(
            detect_provider("https://opencode.ai/inference/go/anthropic"),
            Some(CodingPlanProvider::OpencodeGo)
        ));
        assert!(matches!(
            detect_provider("https://opencode.ai/inference/go/v1"),
            Some(CodingPlanProvider::OpencodeGo)
        ));
        assert!(detect_provider("https://opencode.ai/inference/v1").is_none());
        // claude/claude-desktop 预设 base 是 /zen/go，codex/opencode/pi 是
        // /zen/go/v1，两档都要命中；Zen 按量版（/zen/v1）无用量 API，不得命中。
        assert!(matches!(
            detect_provider("https://opencode.ai/zen/go"),
            Some(CodingPlanProvider::OpencodeGo)
        ));
        assert!(matches!(
            detect_provider("https://opencode.ai/zen/go/v1"),
            Some(CodingPlanProvider::OpencodeGo)
        ));
        assert!(detect_provider("https://opencode.ai/zen/v1").is_none());
    }

    #[test]
    fn mimo_token_plan_detects_plan_host_only() {
        for base_url in [
            "https://token-plan-cn.xiaomimimo.com/anthropic",
            "https://token-plan-cn.xiaomimimo.com/v1",
            "HTTPS://TOKEN-PLAN-CN.XIAOMIMIMO.COM/",
        ] {
            assert!(matches!(
                detect_provider(base_url),
                Some(CodingPlanProvider::MimoTokenPlan)
            ));
            assert_eq!(super::detect_provider_id(base_url), Some("mimo"));
        }
        // 按量付费地址走余额查询；中转站路径里带着套餐域名也不算
        assert!(detect_provider("https://api.xiaomimimo.com/anthropic").is_none());
        assert!(
            detect_provider("https://relay.example.com/token-plan-cn.xiaomimimo.com/v1").is_none()
        );
        assert!(detect_provider("https://token-plan-cn.xiaomimimo.com.example.com/v1").is_none());
    }

    /// 官方文档示例原文（mimo.mi.com/docs/zh-CN/api/asset/credits-get，2026-11-03）。
    #[test]
    fn mimo_token_plan_maps_credits_to_one_tier_with_utc_period_end() {
        use super::{parse_mimo_token_plan_tiers, TIER_CREDITS};
        let body = json!({
            "object": "token_plan",
            "plan_code": "pro",
            "period": { "start_at": "2026-09-21 23:59:59", "end_at": "2027-09-21 23:59:59" },
            "quota": {
                "total_credits": 10000000,
                "used_credits": 1500000,
                "remaining_credits": 8500000
            },
            "auto_renew": false,
            "claw_enabled": false
        });
        let tiers = parse_mimo_token_plan_tiers(&body);
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].name, TIER_CREDITS);
        assert!((tiers[0].utilization - 15.0).abs() < 1e-9);
        assert_eq!(
            tiers[0].resets_at.as_deref(),
            Some("2027-09-21T23:59:59+00:00")
        );
        // 年付：消耗节奏按整年算
        assert_eq!(
            tiers[0].pace_window,
            super::PaceWindow::Seconds(365 * 86400)
        );

        // 月付按当月实际天数；没给开始时间就不算节奏，重置时间照旧
        let tiers = parse_mimo_token_plan_tiers(&json!({
            "period": { "start_at": "2027-02-10 23:59:59", "end_at": "2027-03-10 23:59:59" },
            "quota": { "total_credits": 100, "used_credits": 40 }
        }));
        assert_eq!(tiers[0].pace_window, super::PaceWindow::Seconds(28 * 86400));
        let tiers = parse_mimo_token_plan_tiers(&json!({
            "period": { "end_at": "2027-03-10 23:59:59" },
            "quota": { "total_credits": 100, "used_credits": 40 }
        }));
        assert_eq!(tiers[0].pace_window, super::PaceWindow::ByTier);
        assert!(tiers[0].resets_at.is_some());

        // 只给剩余也能算；超用封顶 100%
        let tiers = parse_mimo_token_plan_tiers(&json!({
            "quota": { "total_credits": 200, "remaining_credits": 50 }
        }));
        assert!((tiers[0].utilization - 75.0).abs() < 1e-9);
        assert!(tiers[0].resets_at.is_none());
        let tiers = parse_mimo_token_plan_tiers(&json!({
            "quota": { "total_credits": 100, "used_credits": 120 }
        }));
        assert!((tiers[0].utilization - 100.0).abs() < 1e-9);
    }

    #[test]
    fn mimo_token_plan_without_credits_has_no_tier() {
        for body in [
            json!({}),
            json!({ "quota": { "total_credits": 0, "used_credits": 0 } }),
            json!({ "quota": { "total_credits": 100 } }),
            json!({ "error": { "message": "Invalid API key" } }),
        ] {
            assert!(
                super::parse_mimo_token_plan_tiers(&body).is_empty(),
                "{body}"
            );
        }
    }

    #[test]
    fn openkodo_detects_only_its_own_api_hosts() {
        for base_url in [
            "https://api.openkodo.ai",
            "https://API.OPENKODO.AI/v1",
            "https://api.openkodo.dev/v1",
        ] {
            assert!(
                matches!(
                    detect_provider(base_url),
                    Some(CodingPlanProvider::OpenKodo)
                ),
                "{base_url}"
            );
        }
        // Key 只发往 api.openkodo.ai，相似域名、官网和中转路径都不能认成它
        for base_url in [
            "https://openkodo.ai",
            "https://api.openkodo.ai.example.com/v1",
            "https://notapi.openkodo.ai.example.com",
            "https://api-openkodo.ai/v1",
            "https://relay.example.com/api.openkodo.ai/v1",
        ] {
            assert!(detect_provider(base_url).is_none(), "{base_url}");
        }
        assert!(super::OPENKODO_USAGE_URL.starts_with("https://api.openkodo.ai/"));
    }

    /// 响应取自官方文档示例（openkodo.ai/docs/api）。
    #[tokio::test]
    async fn openkodo_shows_plan_shares_not_money() {
        let body = json!({
            "api_version": 1,
            "plan": "Pro",
            "credits_remaining_micros": 201731189,
            "credits_included_micros": 250000000,
            "cost_5h_micros": 35400000,
            "plan_used_pct": 19.3,
            "window_5h_used_pct": 94.4,
            "window_7d_used_pct": 38.6,
            "resets_5h_at": "2026-11-30T16:11:44Z",
            "resets_7d_at": "0001-01-01T00:00:00Z",
            "period_end": "2026-12-30T10:02:22Z"
        });
        let (base, paths, handle) =
            spawn_sequence_server(vec![Some(http_response("200 OK", &body.to_string()))]);
        let quota = super::query_openkodo_at(&format!("{base}/api/plugin/usage"), "ok_live_test")
            .await
            .unwrap();
        handle.join().unwrap();

        assert_eq!(*paths.lock().unwrap(), ["/api/plugin/usage"]);
        assert!(quota.success);
        assert_eq!(quota.plan_name.as_deref(), Some("Pro"));
        assert!(quota.credits_balance.is_none());
        let tiers: Vec<_> = quota
            .tiers
            .iter()
            .map(|tier| {
                (
                    tier.name.as_str(),
                    tier.utilization,
                    tier.resets_at.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            tiers,
            [
                (TIER_FIVE_HOUR, 94.4, Some("2026-11-30T16:11:44Z")),
                // Go 的零值时间不当成重置时间
                (TIER_WEEKLY_LIMIT, 38.6, None),
                (TIER_MONTHLY, 19.3, Some("2026-12-30T10:02:22Z")),
            ]
        );
    }

    #[tokio::test]
    async fn openkodo_reports_missing_plan_bad_key_and_unknown_shape() {
        let no_plan = json!({"plan": "No plan", "credits_included_micros": 0, "plan_used_pct": 0});
        for (status, body, expired, message) in [
            ("200 OK", no_plan, false, "No active OpenKodo plan"),
            ("200 OK", json!({"plan": "Go"}), false, "Unexpected usage"),
            ("401 Unauthorized", json!({"error": {}}), true, "HTTP 401"),
            (
                "429 Too Many Requests",
                json!({"error": {}}),
                false,
                "HTTP 429",
            ),
        ] {
            let (base, handle) = spawn_once_server(Some(http_response(status, &body.to_string())));
            let quota = super::query_openkodo_at(&base, "ok_live_test")
                .await
                .unwrap();
            handle.join().unwrap();
            assert!(!quota.success && quota.tiers.is_empty(), "{status}");
            assert_eq!(
                matches!(quota.credential_status, CredentialStatus::Expired),
                expired,
                "{status}"
            );
            let error = quota.error.unwrap();
            assert!(error.contains(message), "{error}");
        }
    }

    #[test]
    fn ollama_cloud_detects_cloud_host_only() {
        for base_url in [
            "https://ollama.com",
            "https://ollama.com/v1",
            "https://OLLAMA.com/",
        ] {
            assert!(matches!(
                detect_provider(base_url),
                Some(CodingPlanProvider::OllamaCloud)
            ));
        }
        assert!(detect_provider("http://localhost:11434").is_none());
        assert!(detect_provider("http://127.0.0.1:11434/v1").is_none());
        assert!(detect_provider("https://ollama.com.example.com/v1").is_none());
    }

    #[test]
    fn ollama_cloud_current_plan_maps_included_credit_to_monthly() {
        let body = json!({
            "included": {
                "balance_usd": 72.5,
                "allowance_usd": 100,
                "period": {
                    "from": "2026-11-01T00:00:00Z",
                    "until": "2026-12-01T00:00:00Z"
                }
            },
            "purchased": { "balance_usd": 25 }
        });
        let tiers = parse_ollama_cloud_tiers(&body);
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].name, TIER_MONTHLY);
        assert!((tiers[0].utilization - 27.5).abs() < 1e-9);
        assert_eq!(tiers[0].pace_window, super::PaceWindow::Seconds(30 * 86400));
        assert_eq!(tiers[0].resets_at.as_deref(), Some("2026-12-01T00:00:00Z"));
    }

    #[test]
    fn ollama_cloud_legacy_plan_maps_session_and_weekly() {
        let body = json!({
            "included": {
                "session": { "remaining_percent": 80, "resets_at": "2026-11-10T13:00:00Z" },
                "weekly": { "remaining_percent": 35.5, "resets_at": "2026-11-14T00:00:00Z" }
            }
        });
        let tiers = parse_ollama_cloud_tiers(&body);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].name, TIER_FIVE_HOUR);
        assert!((tiers[0].utilization - 20.0).abs() < 1e-9);
        assert_eq!(tiers[1].name, TIER_WEEKLY_LIMIT);
        assert!((tiers[1].utilization - 64.5).abs() < 1e-9);
        assert_eq!(tiers[1].resets_at.as_deref(), Some("2026-11-14T00:00:00Z"));
        assert!(parse_ollama_cloud_tiers(&json!({})).is_empty());
    }

    #[test]
    fn opencode_go_three_windows_map_to_known_tiers() {
        let body = json!({
            "usage": {
                "rolling": { "status": "ok", "percent": 37, "resetsAt": "2026-08-26T14:12:03.000Z" },
                "weekly":  { "status": "ok", "percent": 62, "resetsAt": "2026-08-31T00:00:00.000Z" },
                "monthly": { "status": "rate-limited", "percent": 100, "resetsAt": "2026-09-11T00:00:00.000Z" }
            }
        });
        let tiers = parse_opencode_go_tiers(&body);
        assert_eq!(tiers.len(), 3);
        assert_eq!(tiers[0].name, OPENCODE_GO_TIER_FIVE_HOUR);
        assert_eq!(tiers[0].utilization, 37.0);
        assert_eq!(
            tiers[0].resets_at.as_deref(),
            Some("2026-08-26T14:12:03.000Z")
        );
        assert_eq!(tiers[1].name, OPENCODE_GO_TIER_WEEKLY_LIMIT);
        assert_eq!(tiers[1].utilization, 62.0);
        assert_eq!(tiers[2].name, OPENCODE_GO_TIER_MONTHLY);
        assert_eq!(tiers[2].utilization, 100.0);
    }

    #[test]
    fn opencode_go_zero_percent_drops_placeholder_reset_time() {
        let body = json!({
            "usage": {
                "rolling": { "status": "ok", "percent": 0, "resetsAt": "2026-08-26T15:00:00.000Z" }
            }
        });
        let tiers = parse_opencode_go_tiers(&body);
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].utilization, 0.0);
        assert!(tiers[0].resets_at.is_none());
    }

    #[test]
    fn opencode_go_partial_windows_skip_malformed() {
        let body = json!({
            "usage": {
                "rolling": { "status": "ok" },
                "weekly":  { "status": "ok", "percent": "12" },
                "monthly": null
            }
        });
        let tiers = parse_opencode_go_tiers(&body);
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].name, OPENCODE_GO_TIER_WEEKLY_LIMIT);
        assert_eq!(tiers[0].utilization, 12.0);
    }

    #[test]
    fn opencode_go_legacy_flat_shape_returns_empty() {
        let body = json!({
            "useBalance": false,
            "rollingUsage": { "status": "ok", "usagePercent": 37, "resetInSec": 3600 }
        });
        assert!(parse_opencode_go_tiers(&body).is_empty());
    }

    #[test]
    fn zhipu_new_plan_two_tiers_sorted_by_reset_time() {
        let data = json!({
            "limits": [
                { "type": "TOKENS_LIMIT", "percentage": 53.0, "nextResetTime": 2_000_000_000_000_i64 },
                { "type": "TOKENS_LIMIT", "percentage": 44.0, "nextResetTime": 1_000_000_000_000_i64 },
                { "type": "TIME_LIMIT",   "percentage":  7.0 },
            ]
        });
        let tiers = parse_zhipu_token_tiers(&data);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].name, ZHIPU_TIER_FIVE_HOUR);
        assert_eq!(tiers[0].utilization, 44.0);
        assert_eq!(tiers[1].name, ZHIPU_TIER_WEEKLY_LIMIT);
        assert_eq!(tiers[1].utilization, 53.0);
        // 只靠重置时间推断的档名不能拿来算消耗节奏
        assert!(tiers
            .iter()
            .all(|tier| tier.pace_window == super::PaceWindow::Unknown));
    }

    #[test]
    fn zhipu_pace_follows_tier_name_only_when_unit_agrees() {
        let data = json!({
            "limits": [
                { "type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 44.0, "nextResetTime": 1_000_000_000_000_i64 },
                { "type": "TOKENS_LIMIT", "unit": 6, "number": 1, "percentage": 53.0, "nextResetTime": 2_000_000_000_000_i64 }
            ]
        });
        assert!(parse_zhipu_token_tiers(&data)
            .iter()
            .all(|tier| tier.pace_window == super::PaceWindow::ByTier));

        // 周期末尾每周窗口更早重置：档名会推反，这时不算节奏
        let data = json!({
            "limits": [
                { "type": "TOKENS_LIMIT", "unit": 6, "percentage": 53.0, "nextResetTime": 1_000_000_000_000_i64 },
                { "type": "TOKENS_LIMIT", "unit": 3, "percentage": 44.0, "nextResetTime": 2_000_000_000_000_i64 }
            ]
        });
        assert!(parse_zhipu_token_tiers(&data)
            .iter()
            .all(|tier| tier.pace_window == super::PaceWindow::Unknown));
    }

    #[test]
    fn zhipu_old_plan_single_tier_falls_back_to_five_hour() {
        let data = json!({
            "limits": [
                {
                    "type": "TOKENS_LIMIT",
                    "percentage": 2.0,
                    "nextResetTime": 1_774_967_594_803_i64
                },
                { "type": "TIME_LIMIT", "percentage": 0.0 }
            ]
        });
        let tiers = parse_zhipu_token_tiers(&data);
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].name, ZHIPU_TIER_FIVE_HOUR);
        assert_eq!(tiers[0].utilization, 2.0);
    }

    #[test]
    fn zhipu_no_token_limits_returns_empty() {
        let data = json!({ "limits": [{ "type": "TIME_LIMIT", "percentage": 5.0 }] });
        assert!(parse_zhipu_token_tiers(&data).is_empty());
    }

    #[test]
    fn zhipu_missing_reset_time_sorts_last() {
        let data = json!({
            "limits": [
                { "type": "TOKENS_LIMIT", "percentage": 99.0 },
                { "type": "TOKENS_LIMIT", "percentage": 10.0, "nextResetTime": 1_000_000_000_000_i64 }
            ]
        });
        let tiers = parse_zhipu_token_tiers(&data);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].name, ZHIPU_TIER_FIVE_HOUR);
        assert_eq!(tiers[0].utilization, 10.0);
        assert_eq!(tiers[1].name, ZHIPU_TIER_WEEKLY_LIMIT);
        assert_eq!(tiers[1].utilization, 99.0);
        assert!(tiers[1].resets_at.is_none());
    }

    #[test]
    fn zhipu_type_is_case_insensitive() {
        let data = json!({
            "limits": [
                { "type": "tokens_limit", "percentage": 12.0, "nextResetTime": 1_000_000_000_000_i64 },
                { "type": "Tokens_Limit", "percentage": 34.0, "nextResetTime": 2_000_000_000_000_i64 }
            ]
        });
        let tiers = parse_zhipu_token_tiers(&data);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].utilization, 12.0);
        assert_eq!(tiers[1].utilization, 34.0);
    }

    #[test]
    fn zhipu_accepts_credit_limit_entries() {
        let data = json!({
            "limits": [
                { "type": "CREDIT_LIMIT", "percentage": 21.0, "nextResetTime": 1_000_000_000_000_i64 }
            ]
        });
        let tiers = parse_zhipu_token_tiers(&data);
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].utilization, 21.0);
    }

    #[test]
    fn zhipu_invalid_percentage_falls_back_to_zero() {
        let data = json!({
            "limits": [
                { "type": "TOKENS_LIMIT", "percentage": "invalid", "nextResetTime": 1_000_000_000_000_i64 },
                { "type": "TOKENS_LIMIT", "percentage": null,      "nextResetTime": 2_000_000_000_000_i64 }
            ]
        });
        let tiers = parse_zhipu_token_tiers(&data);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].utilization, 0.0);
        assert_eq!(tiers[1].utilization, 0.0);
    }

    #[test]
    fn zhipu_more_than_two_token_tiers_keeps_first_two() {
        let data = json!({
            "limits": [
                { "type": "TOKENS_LIMIT", "percentage": 1.0, "nextResetTime": 1_000_000_000_000_i64 },
                { "type": "TOKENS_LIMIT", "percentage": 2.0, "nextResetTime": 2_000_000_000_000_i64 },
                { "type": "TOKENS_LIMIT", "percentage": 3.0, "nextResetTime": 3_000_000_000_000_i64 }
            ]
        });
        let tiers = parse_zhipu_token_tiers(&data);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].utilization, 1.0);
        assert_eq!(tiers[1].utilization, 2.0);
    }

    #[test]
    fn command_code_detects_both_provider_base_variants() {
        assert!(matches!(
            detect_provider("https://api.commandcode.ai/provider"),
            Some(CodingPlanProvider::CommandCode)
        ));
        assert!(matches!(
            detect_provider("https://api.commandcode.ai/provider/v1"),
            Some(CodingPlanProvider::CommandCode)
        ));
        assert!(matches!(
            detect_provider("https://API.CommandCode.ai/provider?x=1"),
            Some(CodingPlanProvider::CommandCode)
        ));
        assert!(detect_provider("https://commandcode.ai/provider").is_none());
        assert!(detect_provider("https://api.commandcode.ai/providers").is_none());
        assert!(detect_provider("https://api.commandcode.ai/provider-v2").is_none());
    }

    /// 取消周额度后的真实响应：顶层 `usage` 还在，`usages` 里已没有 `limit_7d`（#11112）。
    #[tokio::test]
    async fn kimi_leftover_weekly_counter_is_ignored_once_usages_drops_it() {
        let body = json!({
            "usage": {"limit": "100", "remaining": "100",
                "resetTime": "2030-01-05T03:34:42.542350Z"},
            "limits": [{
                "window": {"duration": 300, "timeUnit": "TIME_UNIT_MINUTE"},
                "detail": {"limit": "100", "remaining": "100",
                    "resetTime": "2030-01-01T05:00:00Z"}
            }],
            "usages": {
                "limit_5h": {"used_ratio": 0.001, "reset_time": "2030-01-01T05:00:00Z"},
                "limit_month_total": {"used_ratio": 0.81, "reset_time": "2030-02-01T00:00:00Z"},
                "limit_month_code": {"used_ratio": 0.72, "reset_time": "2030-02-01T00:00:00Z"}
            }
        });
        let (base, handle) = spawn_once_server(Some(http_response("200 OK", &body.to_string())));
        let quota = query_kimi_at(&base, "test-key").await.unwrap();
        handle.join().unwrap();

        let names: Vec<_> = quota.tiers.iter().map(|tier| tier.name.as_str()).collect();
        assert_eq!(
            names,
            [TIER_FIVE_HOUR, "kimi_monthly_total", "kimi_monthly_code"]
        );
    }

    #[tokio::test]
    async fn kimi_weekly_counter_is_kept_without_usable_usages() {
        for usages in [json!(null), json!({}), json!({"limit_5h": null})] {
            let body = json!({
                "usage": {"limit": "100", "remaining": "100"},
                "usages": usages
            });
            let (base, handle) =
                spawn_once_server(Some(http_response("200 OK", &body.to_string())));
            let quota = query_kimi_at(&base, "test-key").await.unwrap();
            handle.join().unwrap();

            assert_eq!(quota.tiers.len(), 1, "{body}");
            assert_eq!(quota.tiers[0].name, TIER_WEEKLY_LIMIT);
        }
    }

    #[tokio::test]
    async fn minimax_payg_key_skips_the_plan_query() {
        for url in [
            "https://api.minimax.io/anthropic",
            "https://api.minimax.cn/v1",
            "https://api.minimaxi.com/v1",
        ] {
            let outcome = super::query_coding_plan(url, " sk-api-test").await.unwrap();
            assert!(matches!(outcome, CodingPlanOutcome::MiniMaxPayg(_)));
        }
        assert!(!super::is_minimax_payg_key("sk-cp-test"));
        assert!(!super::is_minimax_payg_key("eyJhbGciOi"));
    }

    #[test]
    fn command_code_maps_balance_and_window_limits() {
        let credits = json!({
            "credits": {
                "planId": "provider",
                "monthlyCredits": 12.5,
                "purchasedCredits": 3.0,
                "freeCredits": 0.5,
                "windowLimits": {
                    "limited": true,
                    "fiveHour": {
                        "used": 4.0,
                        "cap": 14.0,
                        "resetAt": "2026-09-12T18:00:00.000Z"
                    },
                    "weekly": {
                        "used": 12.0,
                        "cap": 40.0,
                        "resetAt": "2026-09-16T00:00:00.000Z"
                    }
                }
            }
        });
        let subscription = json!({
            "data": {
                "planId": "goat",
                "status": "active",
                "currentPeriodStart": "2027-01-31T00:00:00.000Z",
                "currentPeriodEnd": "2027-02-28T00:00:00.000Z"
            }
        });
        let summary = json!({ "totalCost": 7.0 });

        let quota = parse_command_code_quota(&credits, Some(&subscription), &summary);

        assert!(quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Valid));
        assert_eq!(quota.credential_message.as_deref(), Some("goat"));
        assert_eq!(quota.tiers.len(), 3);
        assert_eq!(quota.tiers[0].name, TIER_FIVE_HOUR);
        assert!((quota.tiers[0].utilization - (4.0 / 14.0 * 100.0)).abs() < 1e-9);
        assert_eq!(
            quota.tiers[0].resets_at.as_deref(),
            Some("2026-09-12T18:00:00.000Z")
        );
        assert_eq!(quota.tiers[1].name, TIER_WEEKLY_LIMIT);
        assert!((quota.tiers[1].utilization - 30.0).abs() < 1e-9);
        assert_eq!(quota.tiers[2].name, TIER_MONTHLY);
        assert!((quota.tiers[2].utilization - (7.0 / 23.0 * 100.0)).abs() < 1e-9);
        assert_eq!(
            quota.tiers[2].resets_at.as_deref(),
            Some("2027-02-28T00:00:00.000Z")
        );
        // 跨短月时按响应里的起止算，不按 30 天
        assert_eq!(
            quota.tiers[2].pace_window,
            super::PaceWindow::Seconds(28 * 86400)
        );
    }

    #[test]
    fn command_code_parses_real_goat_subscription_shape() {
        let credits = json!({
            "credits": {
                "belowThreshold": false,
                "creditThreshold": 0,
                "monthlyCredits": 70,
                "purchasedCredits": 0,
                "freeCredits": 0
            },
            "windowLimits": {
                "limited": true,
                "exceeded": null,
                "fiveHour": {
                    "used": 0,
                    "cap": 14,
                    "exceeded": false,
                    "resetAt": 0
                },
                "weekly": {
                    "used": 0,
                    "cap": 35,
                    "exceeded": false,
                    "resetAt": 0
                }
            }
        });
        let subscription = json!({
            "success": true,
            "data": {
                "status": "active",
                "currentPeriodStart": "2026-09-13T01:01:27.000Z",
                "currentPeriodEnd": "2026-10-13T01:01:27.000Z",
                "planId": "individual-goat"
            }
        });
        let summary = json!({
            "totalCost": 0,
            "periodBasis": "billing-period"
        });

        let quota = parse_command_code_quota(&credits, Some(&subscription), &summary);

        assert!(quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Valid));
        assert_eq!(quota.credential_message.as_deref(), Some("individual-goat"));
        assert_eq!(quota.tiers.len(), 3);
        assert_eq!(quota.tiers[0].name, TIER_FIVE_HOUR);
        assert!((quota.tiers[0].utilization - 0.0).abs() < 1e-9);
        assert!(quota.tiers[0].resets_at.is_none());
        assert_eq!(quota.tiers[1].name, TIER_WEEKLY_LIMIT);
        assert!((quota.tiers[1].utilization - 0.0).abs() < 1e-9);
        assert!(quota.tiers[1].resets_at.is_none());
        assert_eq!(quota.tiers[2].name, TIER_MONTHLY);
        assert!((quota.tiers[2].utilization - 0.0).abs() < 1e-9);
        assert_eq!(
            quota.tiers[2].resets_at.as_deref(),
            Some("2026-10-13T01:01:27.000Z")
        );
    }

    #[test]
    fn command_code_pay_as_you_go_has_balance_without_subscription() {
        let credits = json!({
            "credits": {
                "planId": "provider",
                "monthlyCredits": 0,
                "purchasedCredits": 18.25,
                "freeCredits": 0,
                "windowLimits": { "limited": false }
            }
        });

        let quota = parse_command_code_quota(
            &credits,
            None,
            &json!({
                "totalCost": 0
            }),
        );

        assert!(quota.success);
        assert_eq!(quota.credential_message.as_deref(), Some("provider"));
        assert_eq!(quota.tiers.len(), 1);
        assert_eq!(quota.tiers[0].name, TIER_MONTHLY);
        assert!((quota.tiers[0].utilization - 0.0).abs() < 1e-9);
        assert!(quota.tiers[0].resets_at.is_none());
    }

    #[test]
    fn command_code_expired_subscription_without_credits_is_used_up() {
        // #10414：订阅到期、三类 credits 全为 0、本期没有花费时，月度档不能显示成剩余 100%。
        let credits = json!({
            "credits": {
                "creditThreshold": 0,
                "belowThreshold": false,
                "monthlyCredits": 0,
                "purchasedCredits": 0,
                "freeCredits": 0
            },
            "windowLimits": {
                "limited": false,
                "exceeded": null,
                "fiveHour": null,
                "weekly": null
            }
        });
        let subscription = json!({ "success": true, "data": null });
        let summary = json!({
            "totalCount": 0,
            "totalCost": 0,
            "periodBasis": "last-30-days"
        });

        let quota = parse_command_code_quota(&credits, Some(&subscription), &summary);

        assert!(quota.success);
        assert_eq!(quota.tiers.len(), 1);
        assert_eq!(quota.tiers[0].name, TIER_MONTHLY);
        assert!((quota.tiers[0].utilization - 100.0).abs() < 1e-9);
        assert!(quota.tiers[0].resets_at.is_none());
    }

    #[test]
    fn command_code_skips_malformed_windows() {
        let credits = json!({
            "credits": {
                "monthlyCredits": 1,
                "purchasedCredits": 0,
                "freeCredits": 0,
                "windowLimits": {
                    "limited": true,
                    "fiveHour": { "used": 1, "cap": 0 },
                    "weekly": { "used": 1, "cap": 10, "resetAt": "2026-09-16T00:00:00Z" }
                }
            }
        });

        let quota = parse_command_code_quota(
            &credits,
            None,
            &json!({
                "totalCost": 1
            }),
        );

        assert!(quota.success);
        assert_eq!(quota.tiers.len(), 2);
        assert_eq!(quota.tiers[0].name, TIER_WEEKLY_LIMIT);
        assert_eq!(quota.tiers[1].name, TIER_MONTHLY);
    }

    #[test]
    fn command_code_missing_credits_is_deterministic_error() {
        let quota = parse_command_code_quota(&json!({}), None, &json!({}));
        assert!(!quota.success);
        assert!(quota
            .error
            .expect("error")
            .contains("Missing 'credits' field"));
    }

    #[test]
    fn command_code_missing_total_cost_is_deterministic_error() {
        let quota = parse_command_code_quota(&json!({ "credits": {} }), None, &json!({}));

        assert!(!quota.success);
        assert!(quota
            .error
            .expect("error")
            .contains("Missing 'totalCost' field"));
    }

    #[tokio::test]
    async fn command_code_401_maps_to_expired_credentials() {
        let (base_url, handle) = spawn_once_server(Some(http_response("401 Unauthorized", "{}")));

        let quota = query_command_code_at(&base_url, "k")
            .await
            .expect("auth failure must be deterministic");

        assert!(!quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Expired));
        assert!(quota
            .error
            .expect("error")
            .contains("Authentication failed (HTTP 401"));
        handle.join().expect("server thread");
    }

    #[tokio::test]
    async fn command_code_403_is_reported_with_body() {
        let (base_url, handle) = spawn_once_server(Some(http_response(
            "403 Forbidden",
            r#"{"error":{"code":"upgrade_required"}}"#,
        )));

        let quota = query_command_code_at(&base_url, "k")
            .await
            .expect("403 must be deterministic");

        assert!(!quota.success);
        assert!(quota.error.expect("error").contains("HTTP 403"));
        handle.join().expect("server thread");
    }

    #[tokio::test]
    async fn command_code_429_is_reported_as_deterministic_error() {
        let (base_url, handle) =
            spawn_once_server(Some(http_response("429 Too Many Requests", "slow down")));

        let quota = query_command_code_at(&base_url, "k")
            .await
            .expect("non-2xx must remain a deterministic result");

        assert!(!quota.success);
        assert!(quota.error.expect("error").contains("HTTP 429"));
        handle.join().expect("server thread");
    }

    #[tokio::test]
    async fn command_code_invalid_json_is_deterministic_parse_error() {
        let (base_url, handle) = spawn_once_server(Some(http_response("200 OK", "not-json")));

        let quota = query_command_code_at(&base_url, "k")
            .await
            .expect("invalid JSON must be deterministic");

        assert!(!quota.success);
        assert!(quota
            .error
            .expect("error")
            .contains("Failed to parse response"));
        handle.join().expect("server thread");
    }

    #[tokio::test]
    async fn command_code_subscription_transient_is_err() {
        let responses = vec![
            Some(http_response(
                "200 OK",
                r#"{"success":true,"user":{"id":"u-1"},"org":{"id":"org-1"}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"credits":{"monthlyCredits":70,"purchasedCredits":0,"freeCredits":0},"windowLimits":{"limited":true,"fiveHour":{"used":0,"cap":14},"weekly":{"used":0,"cap":35}}}"#,
            )),
            None,
        ];
        let (base_url, _, handle) = spawn_sequence_server(responses);

        query_command_code_at(&base_url, "k")
            .await
            .expect_err("subscription 传输失败必须返回 Err，不能降级成无订阅");
        handle.join().expect("server thread");
    }

    #[tokio::test]
    async fn command_code_summary_transient_is_err() {
        let responses = vec![
            Some(http_response(
                "200 OK",
                r#"{"success":true,"user":{"id":"u-1"},"org":{"id":"org-1"}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"credits":{"monthlyCredits":70,"purchasedCredits":0,"freeCredits":0},"windowLimits":{"limited":true,"fiveHour":{"used":0,"cap":14},"weekly":{"used":0,"cap":35}}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"success":true,"data":{"status":"active","currentPeriodStart":"2026-09-13T01:01:27.000Z","currentPeriodEnd":"2026-10-13T01:01:27.000Z","planId":"individual-goat"}}"#,
            )),
            None,
        ];
        let (base_url, _, handle) = spawn_sequence_server(responses);

        query_command_code_at(&base_url, "k")
            .await
            .expect_err("summary 传输失败必须返回 Err，不能把已用量降级成 0");
        handle.join().expect("server thread");
    }

    #[tokio::test]
    async fn command_code_summary_http_error_is_deterministic() {
        let responses = vec![
            Some(http_response(
                "200 OK",
                r#"{"success":true,"user":{"id":"u-1"},"org":{"id":"org-1"}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"credits":{"monthlyCredits":70,"purchasedCredits":0,"freeCredits":0},"windowLimits":{"limited":true,"fiveHour":{"used":0,"cap":14},"weekly":{"used":0,"cap":35}}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"success":true,"data":{"status":"active","currentPeriodStart":"2026-09-13T01:01:27.000Z","currentPeriodEnd":"2026-10-13T01:01:27.000Z","planId":"individual-goat"}}"#,
            )),
            Some(http_response("500 Internal Server Error", "{}")),
        ];
        let (base_url, _, handle) = spawn_sequence_server(responses);

        let quota = query_command_code_at(&base_url, "k")
            .await
            .expect("summary 非 2xx 必须是确定性结果");
        assert!(!quota.success);
        assert!(quota.error.expect("error").contains("HTTP 500"));
        handle.join().expect("server thread");
    }

    #[tokio::test]
    async fn command_code_queries_all_four_alpha_endpoints_in_order() {
        let responses = vec![
            Some(http_response(
                "200 OK",
                r#"{"success":true,"user":{"id":"u-1"},"org":{"id":"org-1"}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"credits":{"belowThreshold":false,"creditThreshold":0,"monthlyCredits":70,"purchasedCredits":0,"freeCredits":0},"windowLimits":{"limited":true,"exceeded":null,"fiveHour":{"used":0,"cap":14,"exceeded":false,"resetAt":0},"weekly":{"used":0,"cap":35,"exceeded":false,"resetAt":0}}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"success":true,"data":{"status":"active","currentPeriodStart":"2026-09-13T01:01:27.000Z","currentPeriodEnd":"2026-10-13T01:01:27.000Z","planId":"individual-goat"}}"#,
            )),
            Some(http_response(
                "200 OK",
                r#"{"totalCost":0,"periodBasis":"billing-period"}"#,
            )),
        ];
        let (base_url, captured_paths, handle) = spawn_sequence_server(responses);

        let quota = query_command_code_at(&base_url, "k")
            .await
            .expect("完整链路必须返回成功");

        let paths = captured_paths.lock().unwrap().clone();
        assert_eq!(
            paths,
            vec![
                "/alpha/whoami?limits=1",
                "/alpha/billing/credits?orgId=org-1",
                "/alpha/billing/subscriptions?orgId=org-1",
                "/alpha/usage/summary?since=2026-09-13T01%3A01%3A27.000Z&orgId=org-1"
            ]
        );
        assert!(quota.success);
        assert_eq!(quota.tiers.len(), 3);
        assert_eq!(quota.tiers[0].name, TIER_FIVE_HOUR);
        assert_eq!(quota.tiers[1].name, TIER_WEEKLY_LIMIT);
        assert_eq!(quota.tiers[2].name, TIER_MONTHLY);
        handle.join().expect("server thread");
    }

    fn http_response(status_line: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status_line}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn spawn_once_server(response: Option<String>) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind local listener");
        let port = listener.local_addr().expect("local addr").port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                if let Some(resp) = response {
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
            }
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    fn spawn_sequence_server(
        responses: Vec<Option<String>>,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind local listener");
        let port = listener.local_addr().expect("local addr").port();
        let captured_paths = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured_paths_clone = captured_paths.clone();
        let handle = std::thread::spawn(move || {
            for response in responses {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    let path = text
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .map(|path| path.to_string())
                        .unwrap_or_default();
                    captured_paths_clone.lock().unwrap().push(path);
                    if let Some(response) = response {
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.flush();
                    }
                }
            }
        });
        (format!("http://127.0.0.1:{port}"), captured_paths, handle)
    }

    #[tokio::test]
    async fn kimi_global_monthly_tiers_do_not_invent_weekly_quota() {
        let body = json!({
            "limits": [{"detail": {"limit": "100", "remaining": "77",
                "resetTime": "2030-01-01T05:00:00Z"}}],
            "usages": {
                "limit_5h": {"used_ratio": 0.23, "reset_time": "2030-01-01T05:00:00Z"},
                "limit_month_total": {"used_ratio": 0.4, "reset_time": "2030-02-01T00:00:00Z"},
                "limit_month_code": {"used_ratio": 0.35, "reset_time": "2030-02-01T00:00:00Z"}
            }
        });
        let (base, paths, handle) =
            spawn_sequence_server(vec![Some(http_response("200 OK", &body.to_string()))]);
        let quota = query_kimi_at(&format!("{base}/coding/v1/"), "test-key")
            .await
            .unwrap();
        handle.join().unwrap();

        assert_eq!(*paths.lock().unwrap(), ["/coding/v1/usages"]);
        assert!(quota.success);
        assert_eq!(quota.tiers.len(), 3);
        for (tier, (name, used, reset)) in quota.tiers.iter().zip([
            (TIER_FIVE_HOUR, 23.0, "2030-01-01T05:00:00Z"),
            ("kimi_monthly_total", 40.0, "2030-02-01T00:00:00Z"),
            ("kimi_monthly_code", 35.0, "2030-02-01T00:00:00Z"),
        ]) {
            assert_eq!(tier.name, name);
            assert!((tier.utilization - used).abs() < 1e-9);
            assert_eq!(tier.resets_at.as_deref(), Some(reset));
        }
    }

    #[tokio::test]
    async fn kimi_ratio_only_tiers_support_weekly_and_zero_usage() {
        let body = json!({"usages": {
            "limit_5h": {"used_ratio": 0, "reset_time": "2030-01-01T05:00:00Z"},
            "limit_7d": {"used_ratio": "0.6", "reset_time": "2030-01-08T00:00:00Z"}
        }});
        let (base, handle) = spawn_once_server(Some(http_response("200 OK", &body.to_string())));
        let quota = query_kimi_at(&base, "test-key").await.unwrap();
        handle.join().unwrap();

        assert_eq!(quota.tiers.len(), 2);
        assert_eq!(quota.tiers[0].name, TIER_FIVE_HOUR);
        assert_eq!(quota.tiers[0].utilization, 0.0);
        assert_eq!(quota.tiers[1].name, TIER_WEEKLY_LIMIT);
        assert_eq!(quota.tiers[1].utilization, 60.0);
        assert_eq!(
            quota.tiers[1].resets_at.as_deref(),
            Some("2030-01-08T00:00:00Z")
        );
    }

    #[tokio::test]
    async fn kimi_legacy_counters_take_precedence_without_duplicate_tiers() {
        let body = json!({
            "limits": [{"detail": {"limit": "100", "remaining": "75"}}],
            "usage": {"limit": "100", "remaining": "40"},
            "usages": {"limit_5h": {"used_ratio": 0}, "limit_7d": {"used_ratio": 0}}
        });
        let (base, handle) = spawn_once_server(Some(http_response("200 OK", &body.to_string())));
        let quota = query_kimi_at(&base, "test-key").await.unwrap();
        handle.join().unwrap();

        assert_eq!(quota.tiers.len(), 2);
        assert_eq!(quota.tiers[0].name, TIER_FIVE_HOUR);
        assert_eq!(quota.tiers[0].utilization, 25.0);
        assert_eq!(quota.tiers[1].name, TIER_WEEKLY_LIMIT);
        assert_eq!(quota.tiers[1].utilization, 60.0);
    }

    #[tokio::test]
    async fn kimi_invalid_ratio_fields_do_not_create_quota_tiers() {
        let body = json!({"usages": {
            "limit_5h": null,
            "limit_7d": {"reset_time": "2030-01-08T00:00:00Z"},
            "limit_month_total": {"used_ratio": "NaN"},
            "limit_month_code": {"used_ratio": -0.1}
        }});
        let (base, handle) = spawn_once_server(Some(http_response("200 OK", &body.to_string())));
        let quota = query_kimi_at(&base, "test-key").await.unwrap();
        handle.join().unwrap();

        assert!(quota.success);
        assert!(quota.tiers.is_empty());
    }

    #[test]
    fn kimi_detects_cn_and_global_hosts() {
        // 国内站（kimi.com）与海外站（kimi.ai，「Kimi For Coding Global」）都命中；
        // 大小写不敏感；各 app 的 base_url 形态（带不带 /v1、尾斜杠）都要认
        for base_url in [
            "https://api.kimi.com/coding/",
            "https://api.kimi.com/coding/v1",
            "https://api.kimi.ai/coding",
            "https://api.kimi.ai/coding/",
            "https://api.kimi.ai/coding/v1",
            "HTTPS://API.KIMI.AI/CODING/v1",
        ] {
            assert!(
                matches!(detect_provider(base_url), Some(CodingPlanProvider::Kimi)),
                "{base_url} must detect as Kimi"
            );
        }
        // 近似 host 不命中（与前端 regex 一致）
        assert!(detect_provider("https://api.kimi.ai.evil.example/coding").is_none());
        assert!(detect_provider("https://api.kimi.com.evil.example/coding").is_none());
    }

    #[test]
    fn kimi_quota_base_follows_region_and_normalizes_path() {
        // 海外 base_url（含 Claude Code 式 `…/coding/` 尾斜杠写法）归一到全球根
        for base_url in [
            "https://api.kimi.ai/coding",
            "https://api.kimi.ai/coding/",
            "HTTPS://API.KIMI.AI.:443/CODING/v1",
        ] {
            assert_eq!(kimi_quota_base(base_url), "https://api.kimi.ai/coding/v1");
        }
        // 国内 base_url 归一到国内根
        for base_url in [
            "https://api.kimi.com/coding",
            "https://api.kimi.com/coding/",
            "https://api.kimi.com/coding/v1",
            "https://api.kimi.com/coding/v1?region=api.kimi.ai",
        ] {
            assert_eq!(kimi_quota_base(base_url), "https://api.kimi.com/coding/v1");
        }
    }

    /// 套餐地址按 host 认（含子域、端口、末尾的点），有路径要求的再看紧跟的路径；
    /// 中转站路径或查询串里出现的套餐域名不算。Web 没有 ZenMux / 火山方舟套餐，上游这两组样本不收。
    #[test]
    fn coding_plan_is_detected_by_host_and_path() {
        for (url, expected) in [
            ("https://api.kimi.com/coding/v1", Some("kimi")),
            ("https://api.kimi.com:443/coding/v1", Some("kimi")),
            ("https://api.kimi.com./coding/v1", Some("kimi")),
            ("https://api.kimi.com/v1", None),
            ("https://relay.example.com/api.kimi.com/coding/v1", None),
            ("https://www.bigmodel.cn/api/anthropic", Some("zhipu")),
            (
                "https://relay.example.com/v1?upstream=https://open.bigmodel.cn",
                None,
            ),
            ("https://api.z.ai.relay.example.com/api/anthropic", None),
            ("https://opencode.ai:8443/zen/go/v1", Some("opencode_go")),
            ("https://relay.example.com/opencode.ai/zen/go/v1", None),
            (
                "https://api.commandcode.ai/provider?x=1",
                Some("command_code"),
            ),
            (
                "https://relay.example.com/api.commandcode.ai/provider",
                None,
            ),
            ("https://api.stepfun.com/step_plan", Some("stepfun")),
            ("https://api.stepfun.com/step_plan/v1", Some("stepfun")),
            ("https://api.stepfun.ai/step_plan/v1", Some("stepfun")),
            ("https://api.stepfun.com/v1", None),
            ("https://api.stepfun.ai/v1", None),
            ("https://api.stepfun.com/step_planner/v1", None),
            ("https://api.stepfun.com.evil.example/step_plan/v1", None),
            ("https://notapi.stepfun.com/step_plan/v1", None),
        ] {
            assert_eq!(super::detect_provider_id(url), expected, "{url}");
        }
        assert_eq!(
            zhipu_quota_base("https://relay.example.com/open.bigmodel.cn/api"),
            "https://api.z.ai"
        );
    }

    #[test]
    fn zhipu_quota_base_routes_by_configured_host() {
        assert_eq!(
            zhipu_quota_base("https://open.bigmodel.cn/api/paas/v4"),
            "https://open.bigmodel.cn"
        );
        // 大小写不敏感，与 detect_provider 一致
        assert_eq!(
            zhipu_quota_base("HTTPS://OPEN.BIGMODEL.CN/api/anthropic"),
            "https://open.bigmodel.cn"
        );
        assert_eq!(
            zhipu_quota_base("https://api.z.ai/api/paas/v4"),
            "https://api.z.ai"
        );
        // 没有明显智谱域名特征时默认走国际站
        assert_eq!(
            zhipu_quota_base("https://example.com/zhipu"),
            "https://api.z.ai"
        );
    }

    // ── 智谱个人版：没有套餐单独返回，交给用量入口改查余额（#8465）──

    /// 2026-10-18 国内站无套餐按量 Key 实测原文。
    const ZHIPU_NO_PLAN_BODY: &str =
        r#"{"code":500,"msg":"当前用户不存在coding plan","success":false}"#;

    #[test]
    fn zhipu_no_plan_body_is_told_apart_from_other_errors() {
        let no_plan: serde_json::Value = serde_json::from_str(ZHIPU_NO_PLAN_BODY).unwrap();
        match zhipu_outcome_from_body(&no_plan) {
            CodingPlanOutcome::ZhipuNoPlan(quota) => {
                // 不回落的调用方（弹窗测试）拿到的仍是原来的失败文案
                assert!(!quota.success);
                assert!(quota.error.unwrap().contains("coding plan"));
            }
            _ => panic!("无套餐应单独返回"),
        }

        for body in [
            json!({ "code": 500, "msg": "The current user does not have a coding plan", "success": false }),
            json!({ "code": 500, "msg": "Coding Plan not exist", "success": false }),
        ] {
            assert!(
                matches!(
                    zhipu_outcome_from_body(&body),
                    CodingPlanOutcome::ZhipuNoPlan(_)
                ),
                "{body}"
            );
        }

        // 其他业务错误、提到套餐但不是「没有」、success 不是 false 都不算没套餐
        for body in [
            json!({ "code": 1001, "msg": "令牌已过期或验证不正确", "success": false }),
            json!({ "code": 500, "msg": "coding plan 查询超时", "success": false }),
            json!({ "code": 500, "msg": "当前用户不存在coding plan" }),
            json!({ "success": true, "data": { "limits": [] } }),
        ] {
            assert!(
                matches!(zhipu_outcome_from_body(&body), CodingPlanOutcome::Quota(_)),
                "{body}"
            );
        }
    }

    #[tokio::test]
    async fn zhipu_personal_query_routes_plan_no_plan_and_auth_failure() {
        // 有套餐 → 套餐档位
        let plan_body = json!({
            "success": true,
            "data": {
                "level": "pro",
                "limits": [{ "type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 12.0 }]
            }
        })
        .to_string();
        let (base, handle) = spawn_once_server(Some(http_response("200 OK", &plan_body)));
        let outcome = query_zhipu_at(&base, "key").await;
        handle.join().unwrap();
        let CodingPlanOutcome::Quota(quota) = outcome else {
            panic!("有套餐不应回落余额");
        };
        assert!(quota.success);
        assert_eq!(quota.tiers[0].name, TIER_FIVE_HOUR);
        assert_eq!(quota.tiers[0].utilization, 12.0);

        // 没有套餐（HTTP 200 + 业务错误）→ ZhipuNoPlan
        let (base, handle) = spawn_once_server(Some(http_response("200 OK", ZHIPU_NO_PLAN_BODY)));
        let outcome = query_zhipu_at(&base, "key").await;
        handle.join().unwrap();
        assert!(matches!(outcome, CodingPlanOutcome::ZhipuNoPlan(_)));

        // Key 无效 → 仍报鉴权失败，不回落余额
        let (base, handle) = spawn_once_server(Some(http_response(
            "401 Unauthorized",
            r#"{"error":{"code":"1000","message":"身份验证失败。"}}"#,
        )));
        let outcome = query_zhipu_at(&base, "bad").await;
        handle.join().unwrap();
        let CodingPlanOutcome::Quota(quota) = outcome else {
            panic!("鉴权失败不应回落余额");
        };
        assert!(!quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Expired));
        assert!(quota.error.unwrap().contains("Authentication failed"));
    }
}
