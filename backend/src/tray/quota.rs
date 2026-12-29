//! 额度文字（纯逻辑，不依赖 muda / tao）：把查到的额度（订阅额度 / 用量脚本结果）写成应用行
//! 标题里的那段和子菜单里的说明行。照上游 `b0950d3d` 的 `src-tauri/src/tray.rs`
//! （`format_subscription_quota`、`format_script_result`、`quota_title`、`quota_note`）移植。
//!
//! 与上游的差异：没有托盘面板，所以不要短档名、要上色的那段金额；Web 的订阅查询没有 Codex 免费版
//! 的 30 天窗口，不单列「30 天」。

use crate::provider::{RemainingKind, UsageData, UsageResult};
use crate::services::subscription::{CredentialStatus, SubscriptionQuota};

use super::model::{fill, TrayTexts};

/// 额度剩余不到这个百分比算「快用完」（和前端 `quotaRules.WARN_BELOW_PERCENT` 一致）。
pub(crate) const WARN_BELOW_PERCENT: f64 = 20.0;

/// Copilot Credits 的单位（`commands::provider` 的 Copilot 分支写的）。
const COPILOT_UNIT_PREMIUM: &str = "requests";

/// Gemini 的档名（`subscription::classify_gemini_model`），Web 没有导出常量。
const TIER_GEMINI_PRO: &str = "gemini_pro";
const TIER_GEMINI_FLASH: &str = "gemini_flash";
const TIER_GEMINI_FLASH_LITE: &str = "gemini_flash_lite";

/// 托盘里合并的档：周限额的几个别名取最高利用率，Fable 单列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TierGroup {
    FiveHour,
    Weekly,
    Fable,
    Monthly,
    KimiMonthlyTotal,
    KimiMonthlyCode,
    Credits,
    GeminiPro,
    GeminiFlash,
    GeminiFlashLite,
    Premium,
    /// Antigravity：Gemini、Claude/GPT（共用额度）各有 5 小时和每周两档，Pro 档另有 Argon 每周。
    /// 每档各一行，同界面卡片。
    AgyGeminiFiveHour,
    AgyGeminiWeekly,
    AgyThirdPartyFiveHour,
    AgyThirdPartyWeekly,
    AgyArgon,
}

const TIER_GROUPS: &[(TierGroup, &[&str])] = {
    use crate::services::subscription as s;
    use crate::services::subscription_agy as agy;
    &[
        (TierGroup::FiveHour, &[s::TIER_FIVE_HOUR]),
        (
            TierGroup::Weekly,
            &[
                s::TIER_WEEKLY_LIMIT,
                s::TIER_SEVEN_DAY,
                s::TIER_SEVEN_DAY_OPUS,
                s::TIER_SEVEN_DAY_SONNET,
            ],
        ),
        (TierGroup::Fable, &[s::TIER_SEVEN_DAY_FABLE]),
        (TierGroup::Monthly, &[s::TIER_MONTHLY]),
        (TierGroup::KimiMonthlyTotal, &[s::TIER_KIMI_MONTHLY_TOTAL]),
        (TierGroup::KimiMonthlyCode, &[s::TIER_KIMI_MONTHLY_CODE]),
        (TierGroup::Credits, &[s::TIER_CREDITS]),
        (TierGroup::GeminiPro, &[TIER_GEMINI_PRO]),
        (TierGroup::GeminiFlash, &[TIER_GEMINI_FLASH]),
        (TierGroup::GeminiFlashLite, &[TIER_GEMINI_FLASH_LITE]),
        (TierGroup::Premium, &["premium"]),
        (
            TierGroup::AgyGeminiFiveHour,
            &[agy::TIER_AGY_GEMINI_FIVE_HOUR],
        ),
        (TierGroup::AgyGeminiWeekly, &[agy::TIER_AGY_GEMINI_WEEKLY]),
        (
            TierGroup::AgyThirdPartyFiveHour,
            &[agy::TIER_AGY_THIRD_PARTY_FIVE_HOUR],
        ),
        (
            TierGroup::AgyThirdPartyWeekly,
            &[agy::TIER_AGY_THIRD_PARTY_WEEKLY],
        ),
        (TierGroup::AgyArgon, &[agy::TIER_AGY_GEMINI_ARGON_WEEKLY]),
    ]
};

fn tier_label(texts: &TrayTexts, group: TierGroup) -> &'static str {
    match group {
        TierGroup::FiveHour => texts.tier_five_hour,
        TierGroup::Weekly => texts.tier_weekly,
        TierGroup::Fable => texts.tier_fable,
        TierGroup::Monthly => texts.tier_monthly,
        TierGroup::KimiMonthlyTotal => texts.tier_kimi_monthly_total,
        TierGroup::KimiMonthlyCode => texts.tier_kimi_monthly_code,
        TierGroup::Credits => texts.tier_credits,
        TierGroup::GeminiPro => texts.tier_gemini_pro,
        TierGroup::GeminiFlash => texts.tier_gemini_flash,
        TierGroup::GeminiFlashLite => texts.tier_gemini_flash_lite,
        TierGroup::Premium => texts.tier_premium,
        TierGroup::AgyGeminiFiveHour => texts.tier_agy_gemini_five_hour,
        TierGroup::AgyGeminiWeekly => texts.tier_agy_gemini_weekly,
        TierGroup::AgyThirdPartyFiveHour => texts.tier_agy_third_party_five_hour,
        TierGroup::AgyThirdPartyWeekly => texts.tier_agy_third_party_weekly,
        TierGroup::AgyArgon => texts.tier_agy_argon_weekly,
    }
}

/// 中文里档名以字母数字结尾（「Pro」「Flash」）时，和后面的「剩余」隔一个空格。
fn fill_label(template: &str, label: &str, extra: &[(&str, &str)]) -> String {
    let label_sp = if label.ends_with(|c: char| c.is_ascii_alphanumeric()) {
        format!("{label} ")
    } else {
        label.to_string()
    };
    let mut values = vec![("labelSp", label_sp.as_str()), ("label", label)];
    values.extend_from_slice(extra);
    fill(template, &values)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct QuotaLine {
    pub text: String,
    /// 剩余百分比；余额没有总额时是 `INFINITY`，套餐过期是负数。
    pub left: f64,
    /// 档名（重置说明用；余额等没有档名）。
    pub label: Option<&'static str>,
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuotaFailure {
    /// 没有更具体的原因（脚本结果只有成功 / 失败）。
    Other,
    LoginExpired,
    /// 访问令牌过期、刷新令牌还在：客户端下次运行时自己会换新的。
    TokenRefreshPending,
    /// Gemini CLI 对个人账号停服，重新登录也没用。
    GeminiCliDiscontinued,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum QuotaView {
    Lines(Vec<QuotaLine>),
    Failed(QuotaFailure),
}

struct TierEntry<'a> {
    name: &'a str,
    utilization: f64,
    resets_at: Option<String>,
}

pub(crate) fn tier_line(
    texts: &TrayTexts,
    label: &'static str,
    utilization: f64,
    resets_at: Option<String>,
) -> QuotaLine {
    let left = (100.0 - utilization).round().max(0.0);
    let text = if left <= 0.0 {
        fill_label(texts.tier_used_up, label, &[])
    } else if texts.quota_used {
        let value = format!("{}", (100.0 - left) as i64);
        fill_label(texts.tier_used, label, &[("value", value.as_str())])
    } else {
        let value = format!("{}", left as i64);
        fill_label(texts.tier_left, label, &[("value", value.as_str())])
    };
    QuotaLine {
        text,
        left,
        label: Some(label),
        resets_at,
    }
}

/// 已知档位按组合并成额度行（每组取利用率最高的那档）。
fn grouped_tier_lines(texts: &TrayTexts, entries: &[TierEntry<'_>]) -> Vec<QuotaLine> {
    let mut lines = Vec::new();
    for &(group, names) in TIER_GROUPS {
        let worst = entries
            .iter()
            .filter(|entry| names.contains(&entry.name) && entry.utilization.is_finite())
            .max_by(|a, b| {
                a.utilization
                    .partial_cmp(&b.utilization)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(entry) = worst {
            lines.push(tier_line(
                texts,
                tier_label(texts, group),
                entry.utilization,
                entry.resets_at.clone(),
            ));
        }
    }
    lines
}

fn is_known_tier(name: &str) -> bool {
    TIER_GROUPS.iter().any(|(_, names)| names.contains(&name))
}

pub(crate) fn format_subscription_quota(
    texts: &TrayTexts,
    quota: &SubscriptionQuota,
) -> Option<QuotaView> {
    if !quota.success {
        if quota.is_gemini_cli_discontinued() {
            return Some(QuotaView::Failed(QuotaFailure::GeminiCliDiscontinued));
        }
        // 没有凭据 / 凭据读不懂时不说话（和卡片一致）。
        return match quota.credential_status {
            CredentialStatus::NotFound | CredentialStatus::ParseError => None,
            CredentialStatus::Expired => Some(QuotaView::Failed(QuotaFailure::LoginExpired)),
            CredentialStatus::RefreshPending => {
                Some(QuotaView::Failed(QuotaFailure::TokenRefreshPending))
            }
            CredentialStatus::Valid => Some(QuotaView::Failed(QuotaFailure::Other)),
        };
    }
    let entries: Vec<TierEntry<'_>> = quota
        .tiers
        .iter()
        .map(|tier| TierEntry {
            name: tier.name.as_str(),
            utilization: tier.utilization,
            resets_at: tier.resets_at.clone(),
        })
        .collect();
    let lines = grouped_tier_lines(texts, &entries);
    (!lines.is_empty()).then_some(QuotaView::Lines(lines))
}

fn tier_pct(data: &UsageData) -> Option<f64> {
    match (data.used, data.total) {
        (Some(used), Some(total)) if total > 0.0 => Some(used / total * 100.0),
        _ => None,
    }
}

/// 脚本结果里 `extra` 带的重置时间：Token Plan 是 JSON 的 `resetsAt`，按档扁平化的是原样的时间串。
fn resets_at_from_extra(extra: Option<&str>) -> Option<String> {
    let extra = extra?.trim();
    if extra.starts_with('{') {
        return serde_json::from_str::<serde_json::Value>(extra)
            .ok()?
            .get("resetsAt")?
            .as_str()
            .map(str::to_string);
    }
    chrono::DateTime::parse_from_rfc3339(extra)
        .ok()
        .map(|_| extra.to_string())
}

fn amount(value: f64, unit: Option<&str>) -> String {
    // `{:.2}` 会把 -0.0 和舍入到 0 的小负数写成 -0.00（DeepSeek 欠费归零时就回 "-0.00"）
    let rounded = (value * 100.0).round() / 100.0;
    let value = if rounded == 0.0 { 0.0 } else { value };
    match unit.map(str::trim).filter(|unit| !unit.is_empty()) {
        Some(unit) => format!("{value:.2} {unit}"),
        None => format!("{value:.2}"),
    }
}

/// 不认识档名的一条脚本结果（余额、Copilot、自定义脚本），照卡片 `UsageFooter.planLine`。
fn plan_line(texts: &TrayTexts, data: &UsageData) -> Option<QuotaLine> {
    if data.is_valid == Some(false) {
        return Some(QuotaLine {
            text: texts.plan_expired.to_string(),
            left: -1.0,
            label: None,
            resets_at: None,
        });
    }
    let unit = data.unit.as_deref();
    let total = data.total.filter(|total| *total != -1.0);
    if unit == Some(COPILOT_UNIT_PREMIUM) {
        // Free 计划不含 Credits（总额 0）：不显示，别落到下面的余额分支写成「余额 0」
        let (Some(remaining), Some(total)) = (data.remaining, total) else {
            return None;
        };
        if total <= 0.0 {
            return None;
        }
        let utilization = (total - remaining) / total * 100.0;
        return Some(tier_line(texts, texts.tier_premium, utilization, None));
    }
    if let Some(remaining) = data.remaining {
        if data.remaining_kind == Some(RemainingKind::KeyLimit) {
            // Key 自己的上限和账户余额不同：有总额，剩余不多时要提醒，也跟着「剩余 / 已用」设置
            let left = if remaining <= 0.0 {
                0.0
            } else if let Some(total) = total.filter(|total| *total > 0.0) {
                (remaining / total * 100.0).clamp(0.0, 100.0)
            } else {
                f64::INFINITY
            };
            let used = data.used.or_else(|| total.map(|total| total - remaining));
            let text = match used.filter(|_| texts.quota_used) {
                Some(used) => fill(texts.key_used, &[("value", &amount(used, unit))]),
                None => fill(
                    texts.remaining_limit,
                    &[("value", &amount(remaining, unit))],
                ),
            };
            return Some(QuotaLine {
                text,
                left,
                label: None,
                resets_at: None,
            });
        }
        // 余额不提示「快用完」，只有用完才算（和卡片 `quotaRules.balanceLine` 一致）；
        // 用完也照写金额（欠费就是负数）
        let left = if remaining <= 0.0 { 0.0 } else { f64::INFINITY };
        return Some(QuotaLine {
            text: fill(texts.balance, &[("value", &amount(remaining, unit))]),
            left,
            label: None,
            resets_at: None,
        });
    }
    data.used.map(|used| QuotaLine {
        text: fill(texts.used_amount, &[("value", &amount(used, unit))]),
        left: f64::INFINITY,
        label: None,
        resets_at: None,
    })
}

pub(crate) fn format_script_result(texts: &TrayTexts, result: &UsageResult) -> Option<QuotaView> {
    if !result.success {
        return Some(QuotaView::Failed(QuotaFailure::Other));
    }
    let data = result.data.as_ref()?;
    // commands::provider 的 token_plan 分支把每档扁平化成一条 UsageData（plan_name 是档名），
    // 按档名恢复成档位；其余（余额、Copilot、自定义脚本）一条一行。
    let entries: Vec<TierEntry<'_>> = data
        .iter()
        .filter_map(|d| {
            let name = d.plan_name.as_deref()?;
            if !is_known_tier(name) {
                return None;
            }
            Some(TierEntry {
                name,
                utilization: tier_pct(d)?,
                resets_at: resets_at_from_extra(d.extra.as_deref()),
            })
        })
        .collect();
    let mut lines = grouped_tier_lines(texts, &entries);
    lines.extend(
        data.iter()
            .filter(|d| !d.plan_name.as_deref().is_some_and(is_known_tier))
            .filter_map(|d| plan_line(texts, d)),
    );
    (!lines.is_empty()).then_some(QuotaView::Lines(lines))
}

fn worst_left(lines: &[QuotaLine]) -> f64 {
    lines
        .iter()
        .map(|line| line.left)
        .fold(f64::INFINITY, f64::min)
}

/// 应用行标题里的额度：`(文字, 快用完)`。每档都写（上游 #8011：只留剩余最少的两档时，
/// 5 小时 / 周 / 月三档的 5 小时几乎总被挤掉）。查询失败时标题不写额度，原因写在子菜单里。
pub(crate) fn quota_title(view: &QuotaView) -> Option<(String, bool)> {
    let QuotaView::Lines(lines) = view else {
        return None;
    };
    let text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    let worst = worst_left(lines);
    // 用完时额度本身写「已用完」，不再加「快用完」。
    Some((text, worst > 0.0 && worst < WARN_BELOW_PERCENT))
}

/// 子菜单里的额度说明行：没查到写原因；快用完 / 已用完且知道重置时间时写什么时候重置。
pub(crate) fn quota_note(
    texts: &TrayTexts,
    view: &QuotaView,
    now: chrono::DateTime<chrono::Local>,
) -> Option<String> {
    let lines = match view {
        QuotaView::Failed(reason) => {
            return Some(
                match reason {
                    QuotaFailure::LoginExpired => texts.quota_failed_login_expired,
                    QuotaFailure::TokenRefreshPending => texts.quota_failed_token_refresh_pending,
                    QuotaFailure::GeminiCliDiscontinued => {
                        texts.quota_failed_gemini_cli_discontinued
                    }
                    QuotaFailure::Other => texts.quota_failed,
                }
                .to_string(),
            )
        }
        QuotaView::Lines(lines) => lines,
    };
    let worst = lines
        .iter()
        .filter(|line| line.left < WARN_BELOW_PERCENT)
        .min_by(|a, b| {
            a.left
                .partial_cmp(&b.left)
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
    let label = worst.label?;
    let resets = chrono::DateTime::parse_from_rfc3339(worst.resets_at.as_deref()?)
        .ok()?
        .with_timezone(&chrono::Local);
    if resets <= now {
        return None;
    }
    if resets.date_naive() == now.date_naive() {
        let when = resets.format("%H:%M").to_string();
        Some(fill_label(texts.reset_at_time, label, &[("when", &when)]))
    } else {
        let when = resets.format(texts.date_format).to_string();
        Some(fill_label(texts.reset_on_date, label, &[("when", &when)]))
    }
}

#[cfg(test)]
#[path = "quota_tests.rs"]
mod tests;
