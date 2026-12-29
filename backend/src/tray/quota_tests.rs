//! 额度文字的用例（照上游 `src-tauri/src/tray/tests.rs` 的「额度文字」一节迁来；Web 的订阅查询
//! 没有 30 天窗口，那条不迁）。

use super::*;
use crate::services::subscription::{
    QuotaTier, TIER_FIVE_HOUR, TIER_MONTHLY, TIER_SEVEN_DAY, TIER_SEVEN_DAY_FABLE,
    TIER_SEVEN_DAY_OPUS, TIER_SEVEN_DAY_SONNET, TIER_WEEKLY_LIMIT,
};

fn en() -> TrayTexts {
    TrayTexts::from_language(Some("en"))
}

fn zh() -> TrayTexts {
    TrayTexts::from_language(Some("zh"))
}

fn ja() -> TrayTexts {
    TrayTexts::from_language(Some("ja"))
}

fn now() -> chrono::DateTime<chrono::Local> {
    chrono::Local::now()
}

fn make_quota(tool: &str, success: bool, tiers: Vec<QuotaTier>) -> SubscriptionQuota {
    SubscriptionQuota {
        tool: tool.to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success,
        tiers,
        extra_usage: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        error: None,
        queried_at: Some(0),
    }
}

fn tier(name: &str, utilization: f64) -> QuotaTier {
    QuotaTier {
        name: name.to_string(),
        utilization,
        resets_at: None,
        pace_window: Default::default(),
    }
}

fn usage_data(plan_name: Option<&str>, utilization: f64) -> UsageData {
    UsageData {
        plan_name: plan_name.map(String::from),
        extra: None,
        is_valid: Some(true),
        invalid_message: None,
        pace_window: Default::default(),
        remaining_kind: None,
        total: Some(100.0),
        used: Some(utilization),
        remaining: Some(100.0 - utilization),
        unit: Some("%".to_string()),
    }
}

fn usage_result(success: bool, data: Vec<UsageData>) -> UsageResult {
    UsageResult {
        success,
        data: if data.is_empty() { None } else { Some(data) },
        error: None,
    }
}

fn title(view: Option<QuotaView>) -> Option<(String, bool)> {
    view.as_ref().and_then(quota_title)
}

fn sub_title(texts: &TrayTexts, quota: &SubscriptionQuota) -> Option<String> {
    title(format_subscription_quota(texts, quota)).map(|(text, _)| text)
}

#[test]
fn subscription_quota_is_written_as_what_is_left() {
    let quota = make_quota(
        "claude",
        true,
        vec![tier(TIER_FIVE_HOUR, 31.0), tier(TIER_SEVEN_DAY, 95.0)],
    );
    assert_eq!(
        title(format_subscription_quota(&zh(), &quota)),
        Some(("5 小时剩余 69% · 每周剩余 5%".to_string(), true))
    );
    assert_eq!(
        title(format_subscription_quota(&en(), &quota)),
        Some(("5-hour 69% left · Weekly 5% left".to_string(), true))
    );
    assert_eq!(
        sub_title(&ja(), &quota).as_deref(),
        Some("5時間 残り 69% · 週間 残り 5%")
    );
}

#[test]
fn subscription_quota_is_written_as_what_is_used_when_chosen() {
    let used = |texts: TrayTexts| TrayTexts {
        quota_used: true,
        ..texts
    };
    let quota = make_quota(
        "claude",
        true,
        vec![tier(TIER_FIVE_HOUR, 31.0), tier(TIER_SEVEN_DAY, 95.0)],
    );
    // 「快用完」仍按剩余判断
    assert_eq!(
        title(format_subscription_quota(&used(zh()), &quota)),
        Some(("5 小时已用 31% · 每周已用 95%".to_string(), true))
    );
    // 用完照旧写「已用完」
    assert_eq!(
        sub_title(
            &used(zh()),
            &make_quota("claude", true, vec![tier(TIER_FIVE_HOUR, 100.0)])
        )
        .as_deref(),
        Some("5 小时已用完")
    );
    assert_eq!(
        sub_title(
            &used(en()),
            &make_quota("gemini", true, vec![tier(TIER_GEMINI_PRO, 15.4)])
        )
        .as_deref(),
        Some("Pro 15% used")
    );
}

#[test]
fn quota_display_setting_switches_to_used() {
    let settings = crate::settings::AppSettings {
        quota_display: Some("used".to_string()),
        language: Some("en".to_string()),
        ..Default::default()
    };
    assert!(TrayTexts::for_settings(&settings).quota_used);
    assert!(!TrayTexts::for_settings(&crate::settings::AppSettings::default()).quota_used);
}

#[test]
fn almost_out_only_below_twenty_percent_left_and_not_when_used_up() {
    let at = |used: f64| {
        title(format_subscription_quota(
            &zh(),
            &make_quota("claude", true, vec![tier(TIER_FIVE_HOUR, used)]),
        ))
        .unwrap()
    };
    assert_eq!(at(80.0), ("5 小时剩余 20%".to_string(), false));
    assert_eq!(at(85.0), ("5 小时剩余 15%".to_string(), true));
    // 用完时额度本身写「已用完」，不再加「快用完」。
    assert_eq!(at(100.0), ("5 小时已用完".to_string(), false));
}

#[test]
fn latin_labels_get_a_space_before_the_chinese_word() {
    let quota = make_quota(
        "gemini",
        true,
        vec![tier(TIER_GEMINI_PRO, 15.0), tier(TIER_GEMINI_FLASH, 42.0)],
    );
    assert_eq!(
        sub_title(&zh(), &quota).as_deref(),
        Some("Pro 剩余 85% · Flash 剩余 58%")
    );
}

#[test]
fn title_writes_every_tier_in_original_order() {
    let quota = make_quota(
        "gemini",
        true,
        vec![
            tier(TIER_GEMINI_PRO, 5.0),
            tier(TIER_GEMINI_FLASH, 42.0),
            tier(TIER_GEMINI_FLASH_LITE, 80.0),
        ],
    );
    assert_eq!(
        sub_title(&en(), &quota).as_deref(),
        Some("Pro 95% left · Flash 58% left · Flash Lite 20% left")
    );
}

#[test]
fn fable_stays_separate_and_weekly_aliases_use_the_highest() {
    let quota = make_quota(
        "claude",
        true,
        vec![
            tier(TIER_FIVE_HOUR, 12.0),
            tier(TIER_SEVEN_DAY_OPUS, 20.0),
            tier(TIER_SEVEN_DAY_SONNET, 95.0),
            tier(TIER_SEVEN_DAY_FABLE, 30.0),
        ],
    );
    let Some(QuotaView::Lines(lines)) = format_subscription_quota(&en(), &quota) else {
        panic!("expected lines");
    };
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        ["5-hour 88% left", "Weekly 5% left", "Fable 70% left"]
    );
}

#[test]
fn kimi_monthly_pools_stay_separate_in_the_tray() {
    let quota = make_quota(
        "kimi_oauth",
        true,
        vec![
            tier(TIER_FIVE_HOUR, 23.0),
            tier("kimi_monthly_total", 40.0),
            tier("kimi_monthly_code", 35.0),
        ],
    );
    assert_eq!(
        sub_title(&en(), &quota).as_deref(),
        Some("5-hour 77% left · Monthly total 60% left · Monthly coding 65% left")
    );
    let result = usage_result(
        true,
        vec![
            usage_data(Some(TIER_FIVE_HOUR), 23.0),
            usage_data(Some("kimi_monthly_total"), 40.0),
            usage_data(Some("kimi_monthly_code"), 35.0),
        ],
    );
    let Some(QuotaView::Lines(lines)) = format_script_result(&zh(), &result) else {
        panic!("expected lines");
    };
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        ["5 小时剩余 77%", "月总额度剩余 60%", "月编程额度剩余 65%"]
    );
}

#[test]
fn monthly_window_keeps_its_own_word() {
    let volcengine = usage_result(
        true,
        vec![
            usage_data(Some(TIER_FIVE_HOUR), 25.0),
            usage_data(Some(TIER_WEEKLY_LIMIT), 30.0),
            usage_data(Some(TIER_MONTHLY), 42.0),
        ],
    );
    let Some(QuotaView::Lines(lines)) = format_script_result(&zh(), &volcengine) else {
        panic!("expected lines");
    };
    assert_eq!(lines[2].text, "每月剩余 58%");
    assert!(!lines.iter().any(|line| line.text.contains("monthly")));
}

#[test]
fn flattened_subscription_tiers_match_the_subscription_text() {
    let quota = make_quota(
        "claude",
        true,
        vec![tier(TIER_FIVE_HOUR, 12.0), tier(TIER_SEVEN_DAY, 25.0)],
    );
    let result = usage_result(
        true,
        vec![
            usage_data(Some(TIER_FIVE_HOUR), 12.0),
            usage_data(Some(TIER_SEVEN_DAY), 25.0),
        ],
    );
    assert_eq!(
        format_script_result(&en(), &result),
        format_subscription_quota(&en(), &quota)
    );
}

#[test]
fn balance_is_shown_and_never_warns_before_running_out() {
    let balance = |remaining: f64, total: Option<f64>| UsageData {
        plan_name: Some("CNY".to_string()),
        extra: None,
        is_valid: Some(true),
        invalid_message: None,
        pace_window: Default::default(),
        remaining_kind: None,
        total,
        used: None,
        remaining: Some(remaining),
        unit: Some("CNY".to_string()),
    };
    let one = |data| title(format_script_result(&zh(), &usage_result(true, vec![data])));
    assert_eq!(
        one(balance(82.1, None)),
        Some(("余额 82.10 CNY".to_string(), false))
    );
    assert_eq!(
        one(balance(5.0, Some(100.0))),
        Some(("余额 5.00 CNY".to_string(), false))
    );
    assert_eq!(
        one(balance(0.0, Some(100.0))),
        Some(("余额 0.00 CNY".to_string(), false))
    );
    // 欠费照写负数；-0.0 和舍入到 0 的小负数不写成 -0.00
    assert_eq!(
        one(balance(-24.96, None)),
        Some(("余额 -24.96 CNY".to_string(), false))
    );
    assert_eq!(
        one(balance(-0.0, None)),
        Some(("余额 0.00 CNY".to_string(), false))
    );
    assert_eq!(
        one(balance(-0.004, None)),
        Some(("余额 0.00 CNY".to_string(), false))
    );
}

#[test]
fn openrouter_key_limit_follows_quota_display_setting() {
    let key_limit = |remaining: f64, total: f64| UsageData {
        plan_name: Some("OpenRouter".to_string()),
        extra: None,
        is_valid: Some(true),
        invalid_message: None,
        pace_window: Default::default(),
        remaining_kind: Some(RemainingKind::KeyLimit),
        total: Some(total),
        used: Some(total - remaining),
        remaining: Some(remaining),
        unit: Some("USD".to_string()),
    };
    let one = |texts: &TrayTexts, data: UsageData| {
        title(format_script_result(texts, &usage_result(true, vec![data])))
    };
    for (texts, left, used) in [
        (en(), "Key left 42.50 USD", "Used 7.50 USD"),
        (zh(), "Key 剩余 42.50 USD", "已用 7.50 USD"),
        (ja(), "残り上限 42.50 USD", "使用済み 7.50 USD"),
    ] {
        assert_eq!(
            one(&texts, key_limit(42.5, 50.0)),
            Some((left.to_string(), false))
        );
        let texts = TrayTexts {
            quota_used: true,
            ..texts
        };
        assert_eq!(
            one(&texts, key_limit(42.5, 50.0)),
            Some((used.to_string(), false))
        );
        // 账户余额不受「剩余 / 已用」设置影响
        let mut credits = key_limit(42.5, 50.0);
        credits.remaining_kind = None;
        let (text, _) = one(&texts, credits).unwrap();
        assert_ne!(text, used);
        assert!(text.contains("42.50 USD"), "{text}");
    }
    // 上限剩余不多要提醒，这点和余额不同
    assert_eq!(
        one(&en(), key_limit(5.0, 100.0)),
        Some(("Key left 5.00 USD".to_string(), true))
    );
}

#[test]
fn copilot_premium_requests_use_the_card_word() {
    let copilot = |total: f64, remaining: f64| UsageData {
        plan_name: Some("copilot_pro".to_string()),
        extra: Some("Reset: 2026-11-01".to_string()),
        is_valid: Some(true),
        invalid_message: None,
        pace_window: Default::default(),
        remaining_kind: None,
        total: Some(total),
        used: Some(total - remaining),
        remaining: Some(remaining),
        unit: Some(COPILOT_UNIT_PREMIUM.to_string()),
    };
    assert_eq!(
        title(format_script_result(
            &zh(),
            &usage_result(true, vec![copilot(300.0, 180.0)])
        )),
        Some(("Credits 剩余 60%".to_string(), false))
    );
    // Free 计划不含 Credits（总额 0）：不显示，不能写成「余额 0」
    assert_eq!(
        format_script_result(&zh(), &usage_result(true, vec![copilot(0.0, 0.0)])),
        None
    );
}

#[test]
fn expired_plan_and_failed_queries() {
    let mut expired = usage_data(None, 10.0);
    expired.is_valid = Some(false);
    assert_eq!(
        title(format_script_result(
            &zh(),
            &usage_result(true, vec![expired])
        )),
        Some(("套餐已过期".to_string(), false))
    );

    let failed = format_script_result(&zh(), &usage_result(false, vec![]));
    assert_eq!(failed, Some(QuotaView::Failed(QuotaFailure::Other)));
    // 查询失败时标题不写额度，原因写在子菜单里。
    assert_eq!(title(failed.clone()), None);
    assert_eq!(
        quota_note(&zh(), &failed.unwrap(), now()).as_deref(),
        Some("额度查询失败")
    );

    let login =
        SubscriptionQuota::error("claude", CredentialStatus::Expired, "expired".to_string());
    let view = format_subscription_quota(&zh(), &login).unwrap();
    assert_eq!(
        quota_note(&zh(), &view, now()).as_deref(),
        Some("额度查询失败：登录已过期")
    );
    assert_eq!(
        quota_note(&ja(), &view, now()).as_deref(),
        Some("残量を取得できません：ログインの期限切れ")
    );
    let pending = SubscriptionQuota::error(
        "claude",
        CredentialStatus::RefreshPending,
        "pending".to_string(),
    );
    let view = format_subscription_quota(&zh(), &pending).unwrap();
    assert_eq!(
        quota_note(&zh(), &view, now()).as_deref(),
        Some("额度查询失败：令牌待刷新")
    );
    // Gemini CLI 对个人账号停服：写停服原因，不当成登录过期。
    let view =
        format_subscription_quota(&zh(), &SubscriptionQuota::gemini_cli_discontinued()).unwrap();
    assert_eq!(
        quota_note(&zh(), &view, now()).as_deref(),
        Some("额度查询失败：Gemini CLI 已停止支持个人账号")
    );
    // 没有凭据时不说话。
    let missing =
        SubscriptionQuota::error("claude", CredentialStatus::NotFound, "missing".to_string());
    assert_eq!(format_subscription_quota(&zh(), &missing), None);
}

#[test]
fn unknown_tiers_alone_show_nothing() {
    let quota = make_quota("claude", true, vec![tier("one_hour", 80.0)]);
    assert_eq!(format_subscription_quota(&en(), &quota), None);
}

#[test]
fn reset_note_appears_only_when_running_out() {
    let later = (now() + chrono::Duration::days(3)).to_rfc3339();
    let mut weekly = tier(TIER_SEVEN_DAY, 95.0);
    weekly.resets_at = Some(later.clone());
    let quota = make_quota("claude", true, vec![tier(TIER_FIVE_HOUR, 10.0), weekly]);
    let view = format_subscription_quota(&zh(), &quota).unwrap();
    let note = quota_note(&zh(), &view, now()).expect("note");
    assert!(note.starts_with("每周额度 "), "{note}");
    assert!(note.ends_with("日重置"), "{note}");
    let en_view = format_subscription_quota(&en(), &quota).unwrap();
    let en_note = quota_note(&en(), &en_view, now()).unwrap();
    assert!(en_note.starts_with("Weekly quota resets "), "{en_note}");

    let mut calm = tier(TIER_SEVEN_DAY, 50.0);
    calm.resets_at = Some(later);
    let calm = format_subscription_quota(&zh(), &make_quota("claude", true, vec![calm]));
    assert_eq!(quota_note(&zh(), &calm.unwrap(), now()), None);

    // 已经过了重置时间：不写
    let mut past = tier(TIER_SEVEN_DAY, 95.0);
    past.resets_at = Some((now() - chrono::Duration::hours(1)).to_rfc3339());
    let past = format_subscription_quota(&zh(), &make_quota("claude", true, vec![past]));
    assert_eq!(quota_note(&zh(), &past.unwrap(), now()), None);
}

#[test]
fn agy_quota_shows_every_window_including_the_weekly_limits() {
    use crate::services::subscription_agy as agy;
    let quota = make_quota(
        "agy",
        true,
        vec![
            tier(agy::TIER_AGY_GEMINI_FIVE_HOUR, 10.0),
            tier(agy::TIER_AGY_GEMINI_WEEKLY, 60.0),
            tier(agy::TIER_AGY_GEMINI_ARGON_WEEKLY, 0.0),
            tier(agy::TIER_AGY_THIRD_PARTY_FIVE_HOUR, 95.0),
            tier(agy::TIER_AGY_THIRD_PARTY_WEEKLY, 30.0),
        ],
    );
    let (text, almost_out) = title(format_subscription_quota(&en(), &quota)).expect("lines");
    // 每档各一行：周限不再被同模型的 5 小时档挤掉
    assert_eq!(
        text,
        "Gemini 5-hour 90% left · Gemini weekly 40% left · Claude 5-hour 5% left · \
         Claude weekly 70% left · Argon weekly 100% left"
    );
    assert!(almost_out);
    let (text, _) = title(format_subscription_quota(&zh(), &quota)).expect("lines");
    assert!(text.contains("Gemini 每周"), "{text}");
    assert!(text.contains("Claude 每周"), "{text}");
}
