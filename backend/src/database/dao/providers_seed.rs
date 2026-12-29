//! 官方供应商种子数据（上游 e34b91cf）。
//!
//! Web 不在启动时把这些条目写进库：官方卡仍由用户从预设添加。这里只给「官方账号独立成卡」
//! 用：自动建账号卡、补「本机登录」官方卡时取名称、图标和空配置。
//!
//! 字段与前端预设保持一致，参见：
//! - `src/config/claudeProviderPresets.ts`（"Claude Official"）
//! - `src/config/codexProviderPresets.ts`（"OpenAI Official"）
//! - `src/config/geminiProviderPresets.ts`（"Google Official"）
//! - `src/components/providers/forms/GrokBuildProviderForm.tsx`（"Grok Official"）

use crate::app_config::AppType;
use crate::database::{CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID, CODEX_OFFICIAL_PROVIDER_ID};

/// 自动建的官方账号卡 ID 中间固定的一段：`<app>-official-acct-<16 位十六进制>`。
pub(crate) const OFFICIAL_ACCOUNT_CARD_INFIX: &str = "-official-acct-";

/// 单条官方供应商种子定义。
pub(crate) struct OfficialProviderSeed {
    pub id: &'static str,
    pub app_type: AppType,
    pub name: &'static str,
    pub website_url: &'static str,
    pub icon: &'static str,
    pub icon_color: &'static str,
    /// settings_config 的 JSON 字符串，每个应用结构不同。
    pub settings_config_json: &'static str,
}

/// Claude / Claude Desktop / Codex / Gemini / Grok Build 的官方预设。
///
/// id 固定，便于幂等检查；name 直接用英文原名（与前端预设一致），不做 i18n。
pub(crate) const OFFICIAL_SEEDS: &[OfficialProviderSeed] = &[
    OfficialProviderSeed {
        id: "claude-official",
        app_type: AppType::Claude,
        name: "Claude Official",
        website_url: "https://www.anthropic.com/claude-code",
        icon: "anthropic",
        icon_color: "#D4915D",
        // 空 env 让用户走 Claude CLI 默认认证流程
        settings_config_json: r#"{"env":{}}"#,
    },
    OfficialProviderSeed {
        id: CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID,
        app_type: AppType::ClaudeDesktop,
        name: "Claude Desktop Official",
        website_url: "https://claude.com/download",
        icon: "anthropic",
        icon_color: "#D4915D",
        // 空 env 只是占位；切换该供应商时会恢复 Claude Desktop 1P 模式
        settings_config_json: r#"{"env":{}}"#,
    },
    OfficialProviderSeed {
        id: CODEX_OFFICIAL_PROVIDER_ID,
        app_type: AppType::Codex,
        name: "OpenAI Official",
        website_url: "https://chatgpt.com/codex",
        icon: "openai",
        icon_color: "#00A67E",
        // 空 auth + 空 config 让用户走 ChatGPT Plus/Pro OAuth
        settings_config_json: r#"{"auth":{},"config":""}"#,
    },
    OfficialProviderSeed {
        id: "gemini-official",
        app_type: AppType::Gemini,
        name: "Google Official",
        website_url: "https://ai.google.dev/",
        icon: "gemini",
        icon_color: "#4285F4",
        // 空 env + 空 config 让用户走 Google OAuth
        settings_config_json: r#"{"env":{},"config":{}}"#,
    },
    OfficialProviderSeed {
        id: crate::grok_config::OFFICIAL_PROVIDER_ID,
        app_type: AppType::GrokBuild,
        name: "Grok Official",
        website_url: "https://x.ai/grok",
        icon: "grok",
        icon_color: "currentColor",
        // 空 config = 不写自定义模型表，Grok CLI 回落到自带的 xAI OAuth 登录
        settings_config_json: r#"{"config":""}"#,
    },
];

/// 按应用查询对应的内置官方预设。
pub(crate) fn official_seed_for_app(app_type: &AppType) -> Option<&'static OfficialProviderSeed> {
    OFFICIAL_SEEDS
        .iter()
        .find(|seed| seed.app_type == *app_type)
}

/// 判断 `id` 是否符合自动生成的官方账号卡片 ID 格式（`<app>-official-acct-<16 位十六进制>`）。
pub(crate) fn is_official_account_card_id(app_type: &AppType, id: &str) -> bool {
    let prefix = format!("{}{OFFICIAL_ACCOUNT_CARD_INFIX}", app_type.as_str());
    id.strip_prefix(&prefix)
        .is_some_and(|rest| rest.len() == 16 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_cover_the_apps_that_build_cards_from_them() {
        for (app, id) in [
            (AppType::Claude, "claude-official"),
            (AppType::Codex, CODEX_OFFICIAL_PROVIDER_ID),
            (AppType::Gemini, "gemini-official"),
            (AppType::GrokBuild, crate::grok_config::OFFICIAL_PROVIDER_ID),
        ] {
            let seed = official_seed_for_app(&app).expect("official seed");
            assert_eq!(seed.id, id);
            serde_json::from_str::<serde_json::Value>(seed.settings_config_json)
                .expect("valid seed JSON");
        }
        // 空 config = 官方登录态：切换时不注入自定义模型表
        assert_eq!(
            official_seed_for_app(&AppType::GrokBuild)
                .unwrap()
                .settings_config_json,
            r#"{"config":""}"#
        );
    }

    #[test]
    fn account_card_ids_are_recognized_per_app() {
        let id = "codex-official-acct-0123456789abcdef";
        assert!(is_official_account_card_id(&AppType::Codex, id));
        assert!(!is_official_account_card_id(&AppType::Claude, id));
        assert!(!is_official_account_card_id(
            &AppType::Codex,
            "codex-official"
        ));
        assert!(!is_official_account_card_id(
            &AppType::Codex,
            "codex-official-acct-short"
        ));
    }
}
