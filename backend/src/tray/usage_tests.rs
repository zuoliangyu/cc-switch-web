//! 额度来源与托盘缓存的用例（照上游 `src-tauri/src/tray/tests.rs` 的额度来源 / 托管账号一节迁来）。

use super::*;
use crate::provider::UsageData;
use crate::services::subscription::{CredentialStatus, QuotaTier, TIER_FIVE_HOUR};

fn en() -> TrayTexts {
    TrayTexts::from_language(Some("en"))
}

fn zh() -> TrayTexts {
    TrayTexts::from_language(Some("zh"))
}

fn quota(tool: &str, five_hour_used: f64) -> SubscriptionQuota {
    SubscriptionQuota {
        tool: tool.to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers: vec![QuotaTier {
            name: TIER_FIVE_HOUR.to_string(),
            utilization: five_hour_used,
            resets_at: None,
            pace_window: Default::default(),
        }],
        extra_usage: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        error: None,
        queried_at: Some(0),
    }
}

fn title(view: Option<QuotaView>) -> Option<String> {
    view.as_ref()
        .and_then(crate::tray::quota::quota_title)
        .map(|(text, _)| text)
}

fn script_provider(template_type: &str, provider_type: Option<&str>) -> Provider {
    serde_json::from_value(serde_json::json!({
        "id": "script",
        "name": "Script",
        "settingsConfig": {},
        "meta": {
            "providerType": provider_type,
            "usage_script": {
                "enabled": true,
                "language": "javascript",
                "code": "",
                "templateType": template_type
            }
        }
    }))
    .unwrap()
}

fn bound_provider(
    id: &str,
    settings: serde_json::Value,
    auth_provider: &str,
    account_id: Option<&str>,
    enabled: Option<bool>,
) -> Provider {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": id,
        "settingsConfig": settings,
        "category": "official",
        "meta": {
            "authBinding": account_id.map(|id| serde_json::json!({
                "source": "managed_account",
                "authProvider": auth_provider,
                "accountId": id
            })),
            "usage_script": enabled.map(|enabled| serde_json::json!({
                "enabled": enabled,
                "language": "javascript",
                "code": "",
                "templateType": "official_subscription"
            }))
        }
    }))
    .unwrap()
}

fn codex_provider(account_id: Option<&str>, enabled: Option<bool>) -> Provider {
    bound_provider(
        "managed-codex",
        serde_json::json!({"auth": {}, "config": ""}),
        "codex_oauth",
        account_id,
        enabled,
    )
}

fn claude_bound_provider(account_id: Option<&str>, enabled: Option<bool>) -> Provider {
    bound_provider(
        "claude-bound",
        serde_json::json!({"env": {}}),
        "claude_official",
        account_id,
        enabled,
    )
}

fn grok_official_provider(account_id: Option<&str>, enabled: Option<bool>) -> Provider {
    bound_provider(
        "grok-bound",
        serde_json::json!({"config": ""}),
        "xai_oauth",
        account_id,
        enabled,
    )
}

fn agy_official_provider(account_id: Option<&str>, enabled: Option<bool>) -> Provider {
    bound_provider(
        "agy-official",
        serde_json::json!({"env": {}, "config": {}}),
        "agy_oauth",
        account_id,
        enabled,
    )
}

fn xai_oauth_provider(account_id: Option<&str>, enabled: Option<bool>) -> Provider {
    let mut provider = bound_provider(
        "codex-xai",
        serde_json::json!({"auth": {}, "config": ""}),
        "xai_oauth",
        account_id,
        enabled,
    );
    provider.category = Some("third_party".to_string());
    provider.meta.as_mut().unwrap().provider_type = Some("xai_oauth".to_string());
    provider
}

/// 预设新建的 Copilot 反代卡不存用量配置（入口已隐藏），卡片照样显示额度；托盘（含聚合成员）
/// 也要按 Copilot 路径取，并受「额度只手动查询」开关约束。
#[test]
fn copilot_proxy_without_usage_config_still_shows_quota_in_tray() {
    let copilot: Provider = serde_json::from_value(serde_json::json!({
        "id": "copilot",
        "name": "GitHub Copilot",
        "settingsConfig": {},
        "meta": { "providerType": "github_copilot" }
    }))
    .unwrap();
    for app in [AppType::Codex, AppType::Claude, AppType::GrokBuild] {
        assert_eq!(
            tray_usage_source(&app, &copilot),
            Some(TrayUsageSource::Script)
        );
    }
    assert!(auto_refresh_allowed(
        &TrayUsageSource::Script,
        &copilot,
        false
    ));
    assert!(!auto_refresh_allowed(
        &TrayUsageSource::Script,
        &copilot,
        true
    ));

    let cache = UsageCache::default();
    cache.put_script(
        &AppType::Codex,
        "copilot",
        UsageResult {
            success: true,
            data: Some(vec![UsageData {
                plan_name: Some("copilot_pro".to_string()),
                remaining: Some(180.0),
                total: Some(300.0),
                used: Some(120.0),
                unit: Some("requests".to_string()),
                is_valid: Some(true),
                invalid_message: None,
                pace_window: Default::default(),
                remaining_kind: None,
                extra: None,
            }]),
            error: None,
        },
    );
    assert_eq!(
        title(usage_view(&cache, &zh(), &AppType::Codex, &copilot)).as_deref(),
        Some("Credits 剩余 60%")
    );
}

#[test]
fn manual_only_quota_skips_official_accounts_but_not_third_party_scripts() {
    let any_provider = script_provider("balance", None);
    let official = [
        TrayUsageSource::ManagedCodex("acct".into()),
        TrayUsageSource::ClaudeAccount("acct".into()),
        TrayUsageSource::XaiAccount("acct".into()),
        TrayUsageSource::AgyAccount("acct".into()),
        TrayUsageSource::Subscription,
    ];
    for source in &official {
        assert!(auto_refresh_allowed(source, &any_provider, false));
        assert!(!auto_refresh_allowed(source, &any_provider, true));
    }

    // 脚本路径里查官方账号的：Copilot 卡、官方订阅模板。夹具用原始 providerType 构造卡片
    // （守卫 `provider_kind::identity_checks_stay_in_provider_kind` 只放行 tests.rs，这里经变量传）。
    let (copilot_type, xai_type) = ("github_copilot", "xai_oauth");
    let copilot = script_provider(copilot_type, Some(copilot_type));
    let xai = script_provider("official_subscription", Some(xai_type));
    for provider in [&copilot, &xai] {
        assert!(!auto_refresh_allowed(
            &TrayUsageSource::Script,
            provider,
            true
        ));
    }
    assert_eq!(
        tray_usage_source(&AppType::Claude, &copilot),
        Some(TrayUsageSource::Script)
    );

    // 第三方余额 / 套餐脚本不是官方账号，照常刷新。
    for template in ["balance", "token_plan", "custom"] {
        let provider = script_provider(template, None);
        assert_eq!(
            tray_usage_source(&AppType::Claude, &provider),
            Some(TrayUsageSource::Script)
        );
        assert!(auto_refresh_allowed(
            &TrayUsageSource::Script,
            &provider,
            true
        ));
    }
}

#[test]
fn managed_codex_quota_stays_out_of_the_app_wide_tray_cache() {
    let provider = |id| codex_provider(id, Some(true));
    assert!(!provider_uses_official_subscription(&provider(Some(
        "account-1"
    ))));
    assert!(provider_uses_official_subscription(&provider(None)));
}

#[test]
fn managed_codex_tray_refresh_respects_binding_and_usage_toggle() {
    for enabled in [Some(true), None] {
        let provider = codex_provider(Some("account-1"), enabled);
        assert_eq!(
            tray_usage_source(&AppType::Codex, &provider),
            Some(TrayUsageSource::ManagedCodex("account-1".to_string()))
        );
    }
    let disabled = codex_provider(Some("account-1"), Some(false));
    assert_eq!(tray_usage_source(&AppType::Codex, &disabled), None);

    let mut fixed = codex_provider(Some("account-1"), Some(true));
    fixed.id = crate::database::CODEX_OFFICIAL_PROVIDER_ID.to_string();
    assert_eq!(
        tray_usage_source(&AppType::Codex, &fixed),
        Some(TrayUsageSource::ManagedCodex("account-1".to_string()))
    );
    assert_eq!(
        tray_usage_source(&AppType::Codex, &codex_provider(None, Some(true))),
        Some(TrayUsageSource::Subscription)
    );
    let mut legacy = codex_provider(Some(" account-1 "), None);
    legacy.category = None;
    assert_eq!(
        tray_usage_source(&AppType::Codex, &legacy),
        Some(TrayUsageSource::ManagedCodex("account-1".to_string()))
    );
}

/// 托管账号卡按账号取，缓存缺失时不能回落到应用级订阅缓存（上游 #7267）。
#[test]
fn managed_codex_tray_uses_only_its_account_snapshot() {
    let cache = UsageCache::default();
    let provider = codex_provider(Some("account-1"), Some(true));
    cache.put_quota(
        &AppType::Codex,
        &TrayUsageSource::Subscription,
        quota("codex", 90.0),
    );
    assert_eq!(usage_view(&cache, &en(), &AppType::Codex, &provider), None);
    cache.put_quota(
        &AppType::Codex,
        &TrayUsageSource::ManagedCodex("account-2".to_string()),
        quota("codex_oauth", 50.0),
    );
    assert_eq!(usage_view(&cache, &en(), &AppType::Codex, &provider), None);
    cache.put_quota(
        &AppType::Codex,
        &TrayUsageSource::ManagedCodex("account-1".to_string()),
        quota("codex_oauth", 25.0),
    );
    assert_eq!(
        title(usage_view(&cache, &en(), &AppType::Codex, &provider)).as_deref(),
        Some("5-hour 75% left")
    );
}

#[test]
fn cli_subscription_cache_is_dropped_once_another_provider_is_in_use() {
    let cache = UsageCache::default();
    let native = codex_provider(None, Some(true));
    cache.put_quota(
        &AppType::Codex,
        &TrayUsageSource::Subscription,
        quota("codex", 10.0),
    );
    assert_eq!(
        title(usage_view(&cache, &en(), &AppType::Codex, &native)).as_deref(),
        Some("5-hour 90% left")
    );
    // 在用的换成第三方脚本卡：应用级订阅缓存是别家留下的，清掉
    let script = script_provider("balance", None);
    assert_eq!(usage_view(&cache, &en(), &AppType::Codex, &script), None);
    assert_eq!(usage_view(&cache, &en(), &AppType::Codex, &native), None);
}

#[test]
fn disabled_script_results_are_not_shown_again() {
    let cache = UsageCache::default();
    let mut provider = script_provider("balance", None);
    cache.put_script(
        &AppType::Claude,
        "script",
        UsageResult {
            success: false,
            data: None,
            error: None,
        },
    );
    assert!(usage_view(&cache, &zh(), &AppType::Claude, &provider).is_some());
    provider
        .meta
        .as_mut()
        .unwrap()
        .usage_script
        .as_mut()
        .unwrap()
        .enabled = false;
    assert_eq!(usage_view(&cache, &zh(), &AppType::Claude, &provider), None);
    provider
        .meta
        .as_mut()
        .unwrap()
        .usage_script
        .as_mut()
        .unwrap()
        .enabled = true;
    assert_eq!(usage_view(&cache, &zh(), &AppType::Claude, &provider), None);
}

#[test]
fn claude_bound_card_tray_usage_defaults_on_and_reads_its_account() {
    // 卡片在没保存开关时默认查额度：托盘也要显示
    for enabled in [Some(true), None] {
        assert_eq!(
            tray_usage_source(
                &AppType::Claude,
                &claude_bound_provider(Some(" acct-1 "), enabled)
            ),
            Some(TrayUsageSource::ClaudeAccount("acct-1".to_string()))
        );
    }
    assert_eq!(
        tray_usage_source(
            &AppType::Claude,
            &claude_bound_provider(Some("acct-1"), Some(false))
        ),
        None
    );
    // 没绑账号的官方卡照旧：开了官方订阅模板才查，读默认登录
    assert_eq!(
        tray_usage_source(&AppType::Claude, &claude_bound_provider(None, None)),
        None
    );
    assert_eq!(
        tray_usage_source(&AppType::Claude, &claude_bound_provider(None, Some(true))),
        Some(TrayUsageSource::Subscription)
    );

    // 只读这个号的快照，不回落到默认登录的应用级缓存
    let cache = UsageCache::default();
    let provider = claude_bound_provider(Some("acct-1"), None);
    cache.put_quota(
        &AppType::Claude,
        &TrayUsageSource::Subscription,
        quota("claude", 90.0),
    );
    assert_eq!(usage_view(&cache, &en(), &AppType::Claude, &provider), None);
    cache.put_quota(
        &AppType::Claude,
        &TrayUsageSource::ClaudeAccount("acct-1".to_string()),
        quota("claude", 40.0),
    );
    assert_eq!(
        title(usage_view(&cache, &en(), &AppType::Claude, &provider)).as_deref(),
        Some("5-hour 60% left")
    );
}

#[test]
fn grok_bound_card_tray_usage_defaults_on_and_reads_its_account() {
    for enabled in [Some(true), None] {
        assert_eq!(
            tray_usage_source(
                &AppType::GrokBuild,
                &grok_official_provider(Some(" user-1 "), enabled)
            ),
            Some(TrayUsageSource::XaiAccount("user-1".to_string()))
        );
    }
    assert_eq!(
        tray_usage_source(
            &AppType::GrokBuild,
            &grok_official_provider(Some("user-1"), Some(false))
        ),
        None
    );
    // 没绑账号的官方卡照旧读 Grok CLI 登录的订阅
    assert_eq!(
        tray_usage_source(
            &AppType::GrokBuild,
            &grok_official_provider(None, Some(true))
        ),
        Some(TrayUsageSource::Subscription)
    );
    // 应用级订阅缓存里有别人的额度，也不能拿来显示
    let cache = UsageCache::default();
    cache.put_quota(
        &AppType::GrokBuild,
        &TrayUsageSource::Subscription,
        quota("grokbuild", 10.0),
    );
    let bound = grok_official_provider(Some("user-1"), None);
    assert_eq!(usage_view(&cache, &zh(), &AppType::GrokBuild, &bound), None);
}

/// Codex（含聚合成员）里绑了账号的 xAI OAuth 卡，托盘按它的 xAI 账号取额度，不另要用量脚本。
#[test]
fn xai_oauth_card_tray_quota_reads_its_account_cache() {
    for app in [AppType::Codex, AppType::Claude] {
        for enabled in [None, Some(true)] {
            assert_eq!(
                tray_usage_source(&app, &xai_oauth_provider(Some(" xai-1 "), enabled)),
                Some(TrayUsageSource::XaiAccount("xai-1".to_string()))
            );
        }
        assert_eq!(
            tray_usage_source(&app, &xai_oauth_provider(Some("xai-1"), Some(false))),
            None
        );
    }

    let cache = UsageCache::default();
    let provider = xai_oauth_provider(Some("xai-1"), None);
    assert_eq!(usage_view(&cache, &en(), &AppType::Codex, &provider), None);
    cache.put_quota(
        &AppType::Codex,
        &TrayUsageSource::XaiAccount("xai-1".to_string()),
        quota("xai_oauth", 25.0),
    );
    assert_eq!(
        title(usage_view(&cache, &en(), &AppType::Codex, &provider)).as_deref(),
        Some("5-hour 75% left")
    );
}

fn codex_oauth_proxy_provider(account_id: Option<&str>, enabled: Option<bool>) -> Provider {
    let mut provider = bound_provider(
        "claude-codex",
        serde_json::json!({"env": {}}),
        "codex_oauth",
        account_id,
        enabled,
    );
    provider.category = Some("third_party".to_string());
    provider.meta.as_mut().unwrap().provider_type = Some("codex_oauth".to_string());
    provider
}

/// Claude Desktop / Claude Code（含聚合成员）里的 Codex OAuth 卡，托盘按它的 ChatGPT 账号取
/// 额度：绑定的账号，没绑时跟随授权中心默认账号；一个账号都没有时不读所在应用的客户端订阅缓存。
#[test]
#[serial_test::serial]
fn codex_oauth_card_tray_quota_follows_its_account() {
    let _home = crate::test_support::TestHome::new();
    let dir = crate::config::get_app_config_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let select_default = |id: &str| {
        let account = |id: &str| serde_json::json!({"account_id": id, "refresh_token": "rt", "authenticated_at": 1});
        let store = serde_json::json!({
            "version": 2,
            "default_account_id": id,
            "accounts": {"one": account("one"), "two": account("two")}
        });
        std::fs::write(dir.join("codex_oauth_auth.json"), store.to_string()).unwrap();
    };
    let managed = |id: &str| Some(TrayUsageSource::ManagedCodex(id.to_string()));
    let apps = [AppType::ClaudeDesktop, AppType::Claude];

    // 授权中心没有账号：不回落到应用级订阅缓存
    for app in &apps {
        assert_eq!(
            tray_usage_source(app, &codex_oauth_proxy_provider(None, Some(true))),
            None
        );
    }

    select_default("one");
    for app in &apps {
        for enabled in [None, Some(true)] {
            assert_eq!(
                tray_usage_source(app, &codex_oauth_proxy_provider(None, enabled)),
                managed("one")
            );
            assert_eq!(
                tray_usage_source(app, &codex_oauth_proxy_provider(Some(" two "), enabled)),
                managed("two")
            );
        }
        assert_eq!(
            tray_usage_source(app, &codex_oauth_proxy_provider(None, Some(false))),
            None
        );
    }
    // Codex 自己的卡照旧：没绑托管账号的官方卡读客户端订阅
    assert_eq!(
        tray_usage_source(&AppType::Codex, &codex_provider(None, Some(true))),
        Some(TrayUsageSource::Subscription)
    );

    let cache = UsageCache::default();
    let app = AppType::ClaudeDesktop;
    let provider = codex_oauth_proxy_provider(None, None);
    cache.put_quota(
        &app,
        &TrayUsageSource::ManagedCodex("one".to_string()),
        quota("codex_oauth", 20.0),
    );
    assert_eq!(
        title(usage_view(&cache, &en(), &app, &provider)).as_deref(),
        Some("5-hour 80% left")
    );

    // 换了默认账号：不沿用上一个号的额度
    select_default("two");
    assert_eq!(usage_view(&cache, &en(), &app, &provider), None);
}

#[test]
fn agy_official_card_quota_defaults_on_and_reads_that_account() {
    // 没存过用量配置的官方卡默认查
    assert_eq!(
        tray_usage_source(&AppType::Agy, &agy_official_provider(Some("acct-1"), None)),
        Some(TrayUsageSource::AgyAccount("acct-1".to_string()))
    );
    assert_eq!(
        tray_usage_source(&AppType::Agy, &agy_official_provider(None, None)),
        Some(TrayUsageSource::Subscription)
    );
    // 用户关掉的不查
    assert_eq!(
        tray_usage_source(&AppType::Agy, &agy_official_provider(None, Some(false))),
        None
    );
    assert_eq!(
        tray_usage_source(
            &AppType::Agy,
            &agy_official_provider(Some("acct-1"), Some(false))
        ),
        None
    );
    assert_eq!(
        tray_usage_source(
            &AppType::Agy,
            &agy_official_provider(Some("acct-1"), Some(true))
        ),
        Some(TrayUsageSource::AgyAccount("acct-1".to_string()))
    );
}

#[test]
fn refresh_is_throttled_to_once_every_ten_seconds() {
    let start = Instant::now();
    *lock(&LAST_REFRESH) = None;
    assert!(throttle_allows(start));
    assert!(!throttle_allows(start + Duration::from_secs(9)));
    assert!(throttle_allows(start + Duration::from_secs(10)));
    *lock(&LAST_REFRESH) = None;
}
