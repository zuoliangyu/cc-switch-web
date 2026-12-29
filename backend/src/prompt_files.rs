use std::path::PathBuf;

use crate::app_config::AppType;
use crate::codex_config::get_codex_auth_path;
use crate::config::{get_claude_settings_path, get_home_dir};
use crate::error::AppError;
use crate::gemini_config::get_gemini_dir;
use crate::openclaw_config::get_openclaw_dir;
use crate::opencode_config::get_opencode_dir;

pub(crate) fn validate_prompt_content(app: &AppType, content: &str) -> Result<(), AppError> {
    if matches!(app, AppType::Mcode) && content.len() > 32 * 1024 {
        return Err(AppError::InvalidInput(
            "MCode global instructions must not exceed 32 KiB".into(),
        ));
    }
    Ok(())
}

/// 返回指定应用所使用的提示词文件路径。
pub fn prompt_file_path(app: &AppType) -> Result<PathBuf, AppError> {
    let base_dir: PathBuf = match app {
        AppType::Claude | AppType::ClaudeDesktop => {
            get_base_dir_with_fallback(get_claude_settings_path(), ".claude")
        }
        AppType::Codex => get_base_dir_with_fallback(get_codex_auth_path(), ".codex"),
        AppType::Gemini => get_gemini_dir(),
        AppType::GrokBuild => crate::grok_config::get_grok_config_dir(),
        AppType::OpenCode => get_opencode_dir(),
        AppType::OpenClaw => get_openclaw_dir(),
        AppType::Hermes => crate::hermes_config::get_hermes_dir(),
        AppType::Pi => crate::pi_config::get_pi_agent_dir()?,
        AppType::Mcode => crate::mcode_config::data_dir(),
        AppType::Kimi => crate::kimi_config::data_dir(),
        AppType::Dsh => crate::dsh_config::data_dir(),
        // agy 只从各「定制根目录」读独立的 AGENTS.md（见 agy_config::customizations_dir）
        AppType::Agy => crate::agy_config::customizations_dir(),
        // omp 只读按 profile 切换的 agent 目录里的 AGENTS.md（上游 discovery/builtin.ts）
        AppType::Omp => crate::omp_config::get_omp_agent_dir()?,
        // Copilot CLI 的个人指令是 `~/.copilot/copilot-instructions.md`（`copilot instruction list`）。
        AppType::Copilot => crate::copilot_config::copilot_dir(),
        // WorkBuddy 桌面端关掉了引擎的 CODEBUDDY.md 注入（CODEBUDDY_DISABLE_SYSTEM_REMINDER_MD=1），
        // 用户级说明是当前账号目录下的 MEMORY.md（MemoryCollector 以 <user_instructions> 注入，
        // 每次最多 4000 字）。目录随登录的账号变，没登录时是数据目录本身。
        AppType::WorkBuddy => crate::services::workbuddy_account::user_data_dir(),
        // CodeBuddy Code 的用户级说明是数据目录下的 CODEBUDDY.md（默认 `~/.codebuddy`）
        AppType::Codebuddy => crate::codebuddy_config::data_dir(),
        // ZCode 的全局指令是 `$ZCODE_HOME/AGENTS.md`（cli/ 上一级）。
        AppType::ZCode => crate::zcode_config::get_zcode_dir(),
        // Qoder CLI 读数据目录下的 AGENTS.md，国际版 / 国内版各一个，按设置里选的版本。
        AppType::Qoder => crate::qoder_config::data_dir(crate::qoder_config::current_edition()),
        // Step Code 读代理目录里的 AGENTS.md（默认 `~/.stepcode/agent`）
        AppType::StepCode => crate::stepcode_config::get_stepcode_agent_dir()?,
    };

    let filename = match app {
        AppType::Claude | AppType::ClaudeDesktop => "CLAUDE.md",
        AppType::Codex => "AGENTS.md",
        AppType::Gemini => "GEMINI.md",
        AppType::GrokBuild | AppType::OpenCode | AppType::OpenClaw => "AGENTS.md",
        AppType::Hermes => "SOUL.md",
        AppType::Pi
        | AppType::Mcode
        | AppType::Kimi
        | AppType::Dsh
        | AppType::Agy
        | AppType::Omp => "AGENTS.md",
        AppType::Copilot => "copilot-instructions.md",
        AppType::WorkBuddy => "MEMORY.md",
        AppType::Codebuddy => "CODEBUDDY.md",
        AppType::ZCode | AppType::Qoder | AppType::StepCode => "AGENTS.md",
    };

    Ok(base_dir.join(filename))
}

/// Step Code 会优先读同目录的 `AGENTS.override.md`；它存在时写 `AGENTS.md` 可能不生效，记一条提醒。
pub(crate) fn warn_if_prompt_shadowed(app: &AppType, target_path: &std::path::Path) {
    if *app != AppType::StepCode {
        return;
    }
    let override_path = target_path.with_file_name("AGENTS.override.md");
    if override_path.exists() {
        log::warn!(
            "Step Code 优先读取 {}，写入 {} 的内容可能不生效",
            override_path.display(),
            target_path.display()
        );
    }
}

fn get_base_dir_with_fallback(primary_path: PathBuf, fallback_dir: &str) -> PathBuf {
    primary_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| get_home_dir().join(fallback_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn w3_hermes_uses_soul_prompt_file() {
        assert_eq!(
            prompt_file_path(&AppType::Hermes)
                .unwrap()
                .file_name()
                .and_then(|name| name.to_str()),
            Some("SOUL.md")
        );
    }

    #[test]
    fn mcode_instructions_limit_counts_utf8_bytes() {
        assert!(validate_prompt_content(&AppType::Mcode, &"a".repeat(32768)).is_ok());
        assert!(validate_prompt_content(&AppType::Mcode, &"a".repeat(32769)).is_err());
        assert!(validate_prompt_content(&AppType::Mcode, &"中".repeat(10923)).is_err());
        assert!(validate_prompt_content(&AppType::OpenCode, &"中".repeat(10923)).is_ok());
    }

    // 前后两次读主目录：与改 `CC_SWITCH_TEST_HOME` 的串行用例并发时会读到两个值，所以也串行
    #[test]
    #[serial_test::serial]
    fn get_base_dir_with_fallback_uses_parent_or_home_fallback() {
        let primary = std::path::Path::new("custom").join("settings.json");
        assert_eq!(
            get_base_dir_with_fallback(primary, ".claude"),
            PathBuf::from("custom")
        );
        assert_eq!(
            get_base_dir_with_fallback(PathBuf::new(), ".claude"),
            get_home_dir().join(".claude")
        );
    }
}
