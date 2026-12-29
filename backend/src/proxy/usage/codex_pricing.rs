//! Codex 的 API 估价：代理请求、会话导入和缺价回填共用。
//! https://developers.openai.com/api/docs/models/gpt-6.3-astra
//! https://openai.com/api-fast-mode/

use super::calculator::ModelPricing;
use rust_decimal::Decimal;
use serde_json::Value;

/// Codex 请求跑在哪个速度档，取自它的 `service_tier`。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SpeedTier {
    #[default]
    Standard,
    Fast,
    Ultrafast,
}

impl SpeedTier {
    fn parse(tier: Option<&str>) -> Self {
        match tier {
            Some("priority" | "fast") => Self::Fast,
            Some("ultrafast") => Self::Ultrafast,
            _ => Self::Standard,
        }
    }
}

pub(crate) fn speed_tier(settings: &Value) -> Option<SpeedTier> {
    settings
        .get("service_tier")
        .map(|tier| SpeedTier::parse(tier.as_str()))
}

/// `thread_settings_applied` 带的是完整的 `ThreadSettingsSnapshot`，清掉档位后就不再写
/// `service_tier`：这里没有档位就是标准档。`turn_context` 只写一部分，没有档位表示没变。
pub(crate) fn snapshot_speed(thread_settings: &Value) -> SpeedTier {
    speed_tier(thread_settings).unwrap_or_default()
}

pub(crate) fn response_speed(value: &Value) -> Option<SpeedTier> {
    // 响应里没有档位或为 null，不能说明服务端改过档位。
    let reported = |v: &Value| {
        v.get("service_tier")?
            .as_str()
            .filter(|tier| !tier.is_empty())
            .map(|tier| SpeedTier::parse(Some(tier)))
    };
    value
        .get("response")
        .and_then(reported)
        .or_else(|| reported(value))
}

pub(crate) fn stream_speed(events: &[Value], requested: SpeedTier) -> SpeedTier {
    events
        .iter()
        .rev()
        .find_map(response_speed)
        .unwrap_or(requested)
}

pub(crate) fn proxy_multiplier(
    app: &str,
    model: &str,
    speed: SpeedTier,
    started_at: i64,
    provider: Decimal,
) -> Decimal {
    if app == "codex" {
        provider * multiplier(model, speed, started_at)
    } else {
        provider
    }
}

pub(crate) fn supports_tiers(model: &str) -> bool {
    let normalized = crate::services::usage_stats::codex_pricing_model(model);
    matches!(
        normalized.as_str(),
        "gpt-6.3-astra"
            | "gpt-6.2-astra"
            | "gpt-6.2-sol"
            | "gpt-6.1-sol"
            | "gpt-6.1-terra"
            | "gpt-6-astra"
            | "gpt-6-sol"
            | "gpt-6-luna"
    )
}

/// GPT-6.2 的 Ultrafast 在 2027-03-01（太平洋时间）之前是标准价的 3 倍，之后和其他提供
/// 这一档的模型一样是 6 倍。
/// https://developers.openai.com/api/docs/pricing（2026-12-25 核对）
const ULTRAFAST_PROMO_ENDS_AT: i64 = 1_803_888_000;

fn ultrafast_rate(model: &str, started_at: i64) -> Option<u32> {
    match crate::services::usage_stats::codex_pricing_model(model).as_str() {
        "gpt-6.2-astra" | "gpt-6.2-sol" if started_at < ULTRAFAST_PROMO_ENDS_AT => Some(3),
        "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-sol" | "gpt-6-astra" => Some(6),
        _ => None,
    }
}

/// 整个请求的速度加价倍数；模型没有这一档时是 1。
fn speed_rate(model: &str, speed: SpeedTier, started_at: i64) -> u32 {
    match speed {
        SpeedTier::Fast if supports_tiers(model) => 2,
        SpeedTier::Ultrafast => ultrafast_rate(model, started_at).unwrap_or(1),
        _ => 1,
    }
}

pub(crate) fn multiplier(model: &str, speed: SpeedTier, started_at: i64) -> Decimal {
    Decimal::from(speed_rate(model, speed, started_at))
}

pub(crate) const LONG_CONTEXT_THRESHOLD: u32 = 272_000;

/// 门槛按含缓存读写的总输入算，超过后整个请求都加价，可以和 Fast 叠加。
/// 只改这次请求的副本，不动缓存里的基础单价。
pub(crate) fn adjust_context(price: &mut ModelPricing, app: &str, model: &str, input: u32) {
    if app == "codex" && input > LONG_CONTEXT_THRESHOLD && supports_tiers(model) {
        price.input_cost_per_million *= Decimal::TWO;
        price.output_cost_per_million *= Decimal::new(15, 1);
        price.cache_read_cost_per_million *= Decimal::TWO;
        price.cache_creation_cost_per_million *= Decimal::TWO;
    }
}

/// 请求用到的 Codex 加价，存进 `pricing_tier`。条件和 [`multiplier`]、[`adjust_context`]
/// 相同：`fast` / `ultrafast_x3` / `ultrafast_x6` 和 `long_context`，逗号分隔；按标准价计费
/// 时是 `None`。Ultrafast 的倍数随模型和日期变，所以写进标记里。
pub(crate) fn pricing_tier(
    app: &str,
    model: &str,
    speed: SpeedTier,
    started_at: i64,
    input: u32,
) -> Option<&'static str> {
    if app != "codex" || !supports_tiers(model) {
        return None;
    }
    let long_context = input > LONG_CONTEXT_THRESHOLD;
    match (speed_rate(model, speed, started_at), long_context) {
        (2, false) => Some("fast"),
        (2, true) => Some("fast,long_context"),
        (3, false) => Some("ultrafast_x3"),
        (3, true) => Some("ultrafast_x3,long_context"),
        (6, false) => Some("ultrafast_x6"),
        (6, true) => Some("ultrafast_x6,long_context"),
        (_, true) => Some("long_context"),
        (_, false) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use SpeedTier::{Fast, Standard, Ultrafast};

    #[test]
    fn last_reported_tier_wins_and_null_is_unknown() {
        let mut events = vec![json!({"response":{"service_tier":"priority"}})];
        assert_eq!(stream_speed(&events, Standard), Fast);
        events.push(json!({"response":{"service_tier":"default"}}));
        assert_eq!(stream_speed(&events, Fast), Standard);
        assert_eq!(
            stream_speed(&[json!({"service_tier":null})], Ultrafast),
            Ultrafast
        );
        assert_eq!(response_speed(&json!({"service_tier":"fast"})), Some(Fast));
        assert_eq!(
            response_speed(&json!({"service_tier":"ultrafast"})),
            Some(Ultrafast)
        );
    }

    #[test]
    fn pricing_tier_names_the_surcharges_that_apply() {
        let over = LONG_CONTEXT_THRESHOLD + 1;
        let tier = |app, model, speed, input| pricing_tier(app, model, speed, 0, input);
        assert_eq!(tier("codex", "gpt-6.3-astra", Fast, 10), Some("fast"));
        assert_eq!(
            tier("codex", "gpt-6.3-astra", Standard, over),
            Some("long_context")
        );
        assert_eq!(
            tier("codex", "gpt-6.3-astra", Fast, over),
            Some("fast,long_context")
        );
        assert_eq!(
            tier("codex", "gpt-6.3-astra", Standard, LONG_CONTEXT_THRESHOLD),
            None
        );
        assert_eq!(tier("codex", "gpt-5.5", Fast, over), None);
        assert_eq!(tier("claude", "gpt-6.3-astra", Fast, over), None);
        assert_eq!(
            tier("codex", "gpt-6.2-sol", Ultrafast, over),
            Some("ultrafast_x3,long_context")
        );
        assert_eq!(
            tier("codex", "gpt-6.1-sol", Ultrafast, 10),
            Some("ultrafast_x6")
        );
        // GPT-6.3 Astra 没有 Ultrafast。
        assert_eq!(tier("codex", "gpt-6.3-astra", Ultrafast, 10), None);
    }

    #[test]
    fn ultrafast_promotion_ends_on_march_1_pacific_time() {
        let promo_end = chrono::DateTime::parse_from_rfc3339("2027-03-01T00:00:00-08:00")
            .unwrap()
            .timestamp();
        for model in ["gpt-6.2-sol", "openai/gpt-6.2-astra@high"] {
            assert_eq!(
                multiplier(model, Ultrafast, promo_end - 1),
                Decimal::from(3)
            );
            assert_eq!(multiplier(model, Ultrafast, promo_end), Decimal::from(6));
        }
        assert_eq!(multiplier("gpt-6-astra", Ultrafast, 0), Decimal::from(6));
        assert_eq!(multiplier("gpt-6.1-terra", Ultrafast, 0), Decimal::ONE);
    }

    #[test]
    fn fast_stacks_with_provider_only_for_supported_codex_models() {
        let provider = Decimal::new(75, 2);
        for model in [
            "gpt-6.3-astra",
            "OpenAI/GPT-6.1-SOL@HIGH",
            "gpt-6.2-astra-2026-07-01",
        ] {
            assert_eq!(
                proxy_multiplier("codex", model, Fast, 0, provider),
                Decimal::new(15, 1)
            );
            assert_eq!(
                proxy_multiplier("codex", model, Standard, 0, provider),
                provider
            );
            assert_eq!(
                proxy_multiplier("claude", model, Fast, 0, provider),
                provider
            );
        }
        assert_eq!(
            proxy_multiplier("codex", "gpt-6.3-astra-custom", Fast, 0, provider),
            provider
        );
    }
}
