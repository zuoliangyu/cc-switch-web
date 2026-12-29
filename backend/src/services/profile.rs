//! 项目 Profile 编排模块。
//!
//! Profile 是全应用共享实体，但配置快照与当前指针按 scope 独立维护。
//! 应用快照时复用现有 Provider、MCP、Skill、Prompt 模块，并以 warning
//! 汇总单项失败，避免一个已删除的条目阻断整个项目切换。

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::app_config::AppType;
use crate::database::Profile;
use crate::error::AppError;
use crate::prompt::Prompt;
use crate::scope::Feature;
use crate::services::skill::SkillService;
use crate::services::{mcp::McpService, prompt::PromptService, provider::ProviderService};
use crate::store::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ProfileScope {
    Claude,
    #[serde(rename = "claude-desktop")]
    ClaudeDesktop,
    Codex,
}

impl ProfileScope {
    pub(crate) const ALL: [Self; 3] = [Self::Claude, Self::ClaudeDesktop, Self::Codex];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::ClaudeDesktop => "claude-desktop",
            Self::Codex => "codex",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, AppError> {
        match value {
            "claude" => Ok(Self::Claude),
            "claude-desktop" => Ok(Self::ClaudeDesktop),
            "codex" => Ok(Self::Codex),
            other => Err(AppError::InvalidInput(format!(
                "Unknown profile scope: {other}"
            ))),
        }
    }

    pub(crate) fn apps(self) -> &'static [AppType] {
        match self {
            Self::Claude => &[AppType::Claude],
            Self::ClaudeDesktop => &[AppType::ClaudeDesktop],
            Self::Codex => &[AppType::Codex],
        }
    }
}

/// 提示词槽位的「拍到时没有启用中的提示词」标记（应用时停用当前启用项）。
///
/// 不能用 None 表示：None 已约定为「该侧从未拍过、不动」。提示词 id 不会是空串；
/// 旧版读到它会当作已删除的提示词跳过并给提示，不会误改配置。
pub const NO_ACTIVE_PROMPT: &str = "";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PerApp<T> {
    pub(crate) claude: T,
    #[serde(rename = "claude-desktop")]
    pub(crate) claude_desktop: T,
    pub(crate) codex: T,
}

impl<T> PerApp<T> {
    fn get(&self, app: &AppType) -> Option<&T> {
        match app {
            AppType::Claude => Some(&self.claude),
            AppType::ClaudeDesktop => Some(&self.claude_desktop),
            AppType::Codex => Some(&self.codex),
            _ => None,
        }
    }

    fn get_mut(&mut self, app: &AppType) -> Option<&mut T> {
        match app {
            AppType::Claude => Some(&mut self.claude),
            AppType::ClaudeDesktop => Some(&mut self.claude_desktop),
            AppType::Codex => Some(&mut self.codex),
            _ => None,
        }
    }
}

/// `None` 表示该应用从未拍过快照；`Some(empty)` 表示明确拍到空集合。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ProfilePayload {
    pub(crate) providers: PerApp<Option<String>>,
    pub(crate) mcp: PerApp<Option<Vec<String>>>,
    pub(crate) skills: PerApp<Option<Vec<String>>>,
    pub(crate) prompts: PerApp<Option<String>>,
}

impl ProfilePayload {
    /// MCP、Skills、提示词三项这次没拍（`None`：功能关着）时保留原来存的，切走时的自动保存
    /// 不会把它们清空。
    fn merge_scope_from(&mut self, other: &Self, scope: ProfileScope) {
        for app in scope.apps() {
            if let (Some(target), Some(source)) =
                (self.providers.get_mut(app), other.providers.get(app))
            {
                *target = source.clone();
            }
            if let (Some(target), Some(Some(source))) = (self.mcp.get_mut(app), other.mcp.get(app))
            {
                *target = Some(source.clone());
            }
            if let (Some(target), Some(Some(source))) =
                (self.skills.get_mut(app), other.skills.get(app))
            {
                *target = Some(source.clone());
            }
            if let (Some(target), Some(Some(source))) =
                (self.prompts.get_mut(app), other.prompts.get(app))
            {
                *target = Some(source.clone());
            }
        }
    }

    fn scope_captured(&self, scope: ProfileScope) -> bool {
        scope.apps().iter().any(|app| {
            self.providers.get(app).is_some_and(Option::is_some)
                || self.mcp.get(app).is_some_and(Option::is_some)
                || self.skills.get(app).is_some_and(Option::is_some)
                || self.prompts.get(app).is_some_and(Option::is_some)
        })
    }
}

fn plan_toggles(
    current: &[(String, bool)],
    target_ids: &[String],
) -> (Vec<(String, bool)>, Vec<String>) {
    let existing: HashSet<&str> = current.iter().map(|(id, _)| id.as_str()).collect();
    let target: HashSet<&str> = target_ids.iter().map(String::as_str).collect();
    let toggles = current
        .iter()
        .filter(|(id, enabled)| target.contains(id.as_str()) != *enabled)
        .map(|(id, enabled)| (id.clone(), !enabled))
        .collect();
    let dangling = target_ids
        .iter()
        .filter(|id| !existing.contains(id.as_str()))
        .cloned()
        .collect();
    (toggles, dangling)
}

pub(crate) struct ProfileService;

impl ProfileService {
    fn snapshot_current(state: &AppState, scope: ProfileScope) -> Result<ProfilePayload, AppError> {
        let mut payload = ProfilePayload::default();
        let mcp_servers = state
            .db
            .get_mcp_server_rows()?
            .into_readable("抓取配置快照");
        let skills = state.db.get_all_installed_skills()?;

        for app in scope.apps() {
            if let Some(slot) = payload.providers.get_mut(app) {
                *slot = crate::mode::current::provider_for(
                    &state.db,
                    app,
                    crate::mode::current::Purpose::InUse,
                )?;
            }
            // 关掉的功能不拍：那几个标志这会儿不作数，留 `None`
            if let Some(slot) = payload
                .mcp
                .get_mut(app)
                .filter(|_| Feature::Mcp.enabled_for(app))
            {
                *slot = Some(
                    mcp_servers
                        .values()
                        .filter(|server| server.apps.is_enabled_for(app))
                        .map(|server| server.id.clone())
                        .collect(),
                );
            }
            if let Some(slot) = payload
                .skills
                .get_mut(app)
                .filter(|_| Feature::Skills.enabled_for(app))
            {
                *slot = Some(
                    skills
                        .values()
                        .filter(|skill| skill.apps.is_enabled_for(app))
                        .map(|skill| skill.id.clone())
                        .collect(),
                );
            }
            if let Some(slot) = payload
                .prompts
                .get_mut(app)
                .filter(|_| Feature::Prompts.enabled_for(app))
            {
                *slot = Some(
                    state
                        .db
                        .get_prompts(app)?
                        .values()
                        .find(|prompt| prompt.enabled)
                        .map_or_else(|| NO_ACTIVE_PROMPT.to_string(), |prompt| prompt.id.clone()),
                );
            }
        }
        Ok(payload)
    }

    pub(crate) fn list(state: &AppState) -> Result<Vec<Profile>, AppError> {
        state.db.get_all_profiles()
    }

    pub(crate) fn create(
        state: &AppState,
        name: &str,
        scope: ProfileScope,
    ) -> Result<Profile, AppError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::InvalidInput("Profile name is empty".to_string()));
        }
        let now = chrono::Utc::now().timestamp();
        let profile = Profile {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            payload: serde_json::to_string(&Self::snapshot_current(state, scope)?)
                .map_err(|e| AppError::Config(format!("序列化 profile payload 失败: {e}")))?,
            sort_order: None,
            created_at: Some(now),
            updated_at: Some(now),
        };
        state.db.save_profile(&profile)?;
        Ok(profile)
    }

    pub(crate) fn update(
        state: &AppState,
        id: &str,
        name: Option<String>,
        resnapshot: bool,
        scope: Option<ProfileScope>,
    ) -> Result<Profile, AppError> {
        let mut profile = state
            .db
            .get_profile(id)?
            .ok_or_else(|| AppError::InvalidInput(format!("Profile not found: {id}")))?;
        if let Some(name) = name {
            let name = name.trim().to_string();
            if name.is_empty() {
                return Err(AppError::InvalidInput("Profile name is empty".to_string()));
            }
            profile.name = name;
        }
        if resnapshot {
            let scope = scope.ok_or_else(|| {
                AppError::InvalidInput("Resnapshot requires a profile scope".to_string())
            })?;
            let mut payload: ProfilePayload = serde_json::from_str(&profile.payload)
                .map_err(|e| AppError::Config(format!("解析 profile payload 失败: {e}")))?;
            payload.merge_scope_from(&Self::snapshot_current(state, scope)?, scope);
            profile.payload = serde_json::to_string(&payload)
                .map_err(|e| AppError::Config(format!("序列化 profile payload 失败: {e}")))?;
        }
        profile.updated_at = Some(chrono::Utc::now().timestamp());
        state.db.save_profile(&profile)?;
        Ok(profile)
    }

    pub(crate) fn delete(state: &AppState, id: &str) -> Result<(), AppError> {
        state.db.delete_profile(id)?;
        for scope in ProfileScope::ALL {
            if state.db.get_current_profile_id(scope.as_str())?.as_deref() == Some(id) {
                state.db.set_current_profile_id(scope.as_str(), None)?;
            }
        }
        Ok(())
    }

    pub(crate) async fn apply(
        state: &AppState,
        profile_id: &str,
        scope: ProfileScope,
    ) -> Result<Vec<String>, AppError> {
        let mut warnings = Vec::new();

        // 停用的应用（旧页面、托盘里还开着的菜单）整个拒绝，不留下切到一半的项目
        for app in scope.apps() {
            crate::scope::require_enabled(app)?;
        }

        if let Some(current_id) = state.db.get_current_profile_id(scope.as_str())? {
            if current_id != profile_id {
                if let Err(error) = Self::update(state, &current_id, None, true, Some(scope)) {
                    warnings.push(format!(
                        "autosave profile '{current_id}' before switch failed: {error}"
                    ));
                }
            }
        }

        let profile = state
            .db
            .get_profile(profile_id)?
            .ok_or_else(|| AppError::InvalidInput(format!("Profile not found: {profile_id}")))?;
        let payload: ProfilePayload = serde_json::from_str(&profile.payload)
            .map_err(|e| AppError::Config(format!("解析 profile payload 失败: {e}")))?;
        if !payload.scope_captured(scope) {
            warnings.push(format!(
                "no {} configuration captured in this project yet; marked as current without changes (it will be saved automatically when you switch away)",
                scope.as_str()
            ));
        }

        for app in scope.apps() {
            let app_str = app.as_str();

            if matches!(app, AppType::Claude | AppType::Codex) {
                if let Err(error) = state.proxy_service.disable_takeover_for_app(app).await {
                    warnings.push(format!(
                        "[{app_str}] auto-disable proxy takeover before profile switch failed: {error}"
                    ));
                }
            }

            if let Some(Some(target_id)) = payload.providers.get(app) {
                if !state.db.provider_exists(target_id, app)? {
                    warnings.push(format!(
                        "[{app_str}] provider '{target_id}' no longer exists, skipped"
                    ));
                } else {
                    let current = crate::mode::current::provider_for(
                        &state.db,
                        app,
                        crate::mode::current::Purpose::InUse,
                    )?;
                    if current.as_deref() != Some(target_id) {
                        let switch_state = state.clone();
                        let switch_app = app.clone();
                        let switch_id = target_id.clone();
                        let switched = tokio::task::spawn_blocking(move || {
                            ProviderService::switch(&switch_state, switch_app, &switch_id)
                        })
                        .await
                        .map_err(|e| AppError::Message(format!("切换供应商任务失败: {e}")))?;
                        match switched {
                            Ok(result) => warnings.extend(result.warnings),
                            Err(error) => warnings.push(format!(
                                "[{app_str}] switch provider '{target_id}' failed: {error}"
                            )),
                        }
                    }
                }
            }

            // 关掉的功能不跟着项目切，存着的内容原样留到重新打开
            if let Some(Some(target_ids)) = payload
                .mcp
                .get(app)
                .filter(|_| Feature::Mcp.enabled_for(app))
            {
                let current = state
                    .db
                    .get_mcp_server_rows()?
                    .into_readable("切换配置")
                    .values()
                    .map(|server| (server.id.clone(), server.apps.is_enabled_for(app)))
                    .collect::<Vec<_>>();
                let (toggles, dangling) = plan_toggles(&current, target_ids);
                warnings.extend(
                    dangling
                        .into_iter()
                        .map(|id| format!("[{app_str}] MCP '{id}' no longer exists, skipped")),
                );
                for (id, enabled) in toggles {
                    if let Err(error) = McpService::toggle_app(state, &id, app.clone(), enabled) {
                        warnings.push(format!(
                            "[{app_str}] toggle MCP '{id}' -> {enabled} failed: {error}"
                        ));
                    }
                }
            }

            if let Some(Some(target_ids)) = payload
                .skills
                .get(app)
                .filter(|_| Feature::Skills.enabled_for(app))
            {
                let current = state
                    .db
                    .get_all_installed_skills()?
                    .values()
                    .map(|skill| (skill.id.clone(), skill.apps.is_enabled_for(app)))
                    .collect::<Vec<_>>();
                let (toggles, dangling) = plan_toggles(&current, target_ids);
                warnings.extend(
                    dangling
                        .into_iter()
                        .map(|id| format!("[{app_str}] skill '{id}' no longer exists, skipped")),
                );
                for (id, enabled) in toggles {
                    if let Err(error) = SkillService::toggle_app(&state.db, &id, app, enabled) {
                        warnings.push(format!(
                            "[{app_str}] toggle skill '{id}' -> {enabled} failed: {error}"
                        ));
                    }
                }
            }

            // Prompt：None = 不动；NO_ACTIVE_PROMPT = 停用当前启用项；已激活则幂等跳过
            if let Some(Some(target_prompt)) = payload
                .prompts
                .get(app)
                .filter(|_| Feature::Prompts.enabled_for(app))
            {
                let prompts = state.db.get_prompts(app)?;
                match prompts.get(target_prompt) {
                    None if target_prompt == NO_ACTIVE_PROMPT => {
                        if prompts.values().any(|p| p.enabled) {
                            Self::disable_active_prompts(state, app, &mut warnings);
                        }
                    }
                    None => warnings.push(format!(
                        "[{app_str}] prompt '{target_prompt}' no longer exists, skipped"
                    )),
                    Some(prompt) if prompt.enabled => {}
                    Some(_) => {
                        if let Err(error) =
                            PromptService::enable_prompt(state, app.clone(), target_prompt)
                        {
                            warnings.push(format!(
                                "[{app_str}] enable prompt '{target_prompt}' failed: {error}"
                            ));
                        }
                    }
                }
            }
        }

        state
            .db
            .set_current_profile_id(scope.as_str(), Some(profile_id))?;
        Ok(warnings)
    }

    /// 停用应用当前启用的提示词（项目快照里该应用没有启用项时）。
    ///
    /// 先经 `PromptService::get_prompts` 把 live 文件里的外部编辑回填进启用项，
    /// 再走与界面「停用」相同的 `upsert_prompt(enabled=false)`：停掉最后一条启用项时清空文件。
    fn disable_active_prompts(state: &AppState, app: &AppType, warnings: &mut Vec<String>) {
        let app_str = app.as_str();
        let prompts = match PromptService::get_prompts(state, app.clone()) {
            Ok(prompts) => prompts,
            Err(e) => {
                warnings.push(format!("[{app_str}] read prompts failed: {e}"));
                return;
            }
        };
        for (id, prompt) in prompts.into_iter().filter(|(_, p)| p.enabled) {
            let disabled = Prompt {
                enabled: false,
                ..prompt
            };
            if let Err(e) = PromptService::upsert_prompt(state, app.clone(), &id, disabled) {
                warnings.push(format!("[{app_str}] disable prompt '{id}' failed: {e}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn scope_roundtrips_and_rejects_unsupported_apps() {
        for scope in ProfileScope::ALL {
            assert_eq!(ProfileScope::parse(scope.as_str()).unwrap(), scope);
            assert_eq!(
                serde_json::to_string(&scope).unwrap(),
                format!("\"{}\"", scope.as_str())
            );
        }
        assert!(ProfileScope::parse("gemini").is_err());
    }

    #[test]
    fn payload_distinguishes_uncaptured_from_captured_empty() {
        let mut payload: ProfilePayload =
            serde_json::from_str(r#"{"providers":{"claude":"p1"},"mcp":{"claude":[]}}"#).unwrap();
        assert!(payload.scope_captured(ProfileScope::Claude));
        assert!(!payload.scope_captured(ProfileScope::Codex));
        assert_eq!(payload.mcp.claude, Some(vec![]));
        assert_eq!(payload.mcp.codex, None);

        let fresh = ProfilePayload {
            providers: PerApp {
                claude: Some("p2".into()),
                codex: Some("must-not-leak".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        payload.providers.codex = Some("c1".into());
        payload.merge_scope_from(&fresh, ProfileScope::Claude);
        assert_eq!(payload.providers.claude.as_deref(), Some("p2"));
        assert_eq!(payload.providers.codex.as_deref(), Some("c1"));
    }

    #[test]
    fn toggle_plan_only_changes_differences_and_reports_dangling_ids() {
        let current = vec![
            ("a".to_string(), true),
            ("b".to_string(), false),
            ("c".to_string(), true),
            ("d".to_string(), false),
        ];
        let (toggles, dangling) = plan_toggles(&current, &ids(&["a", "b", "ghost"]));
        assert_eq!(
            toggles,
            vec![("b".to_string(), true), ("c".to_string(), false)]
        );
        assert_eq!(dangling, ids(&["ghost"]));
    }

    /// 功能关着时切项目：旧项目存的勾选原样留着，新项目的也不套用。
    #[tokio::test]
    #[serial_test::serial]
    async fn switching_while_a_feature_is_off_keeps_what_the_old_project_saved() {
        let _home = crate::test_support::TestHome::new();
        let state = AppState::new(std::sync::Arc::new(
            crate::database::Database::memory().unwrap(),
        ));
        let scope = ProfileScope::Claude;
        let saved = |id: &str| -> ProfilePayload {
            serde_json::from_str(&state.db.get_profile(id).unwrap().unwrap().payload).unwrap()
        };
        let mut old = ProfileService::create(&state, "old", scope).unwrap();
        let new = ProfileService::create(&state, "new", scope).unwrap();
        // 旧项目存着勾选，现在库里的状态已经不是它了
        let mut payload = saved(&old.id);
        payload.mcp.claude = Some(ids(&["m1"]));
        payload.skills.claude = Some(ids(&["s1"]));
        payload.prompts.claude = Some("p1".into());
        old.payload = serde_json::to_string(&payload).unwrap();
        state.db.save_profile(&old).unwrap();
        state
            .db
            .set_current_profile_id(scope.as_str(), Some(&old.id))
            .unwrap();

        {
            let _off = crate::scope::disable_features_for_test(&[
                Feature::Mcp,
                Feature::Skills,
                Feature::Prompts,
            ]);
            ProfileService::apply(&state, &new.id, scope).await.unwrap();
            let kept = saved(&old.id);
            assert_eq!(kept.mcp.claude, Some(ids(&["m1"])));
            assert_eq!(kept.skills.claude, Some(ids(&["s1"])));
            assert_eq!(kept.prompts.claude, Some("p1".to_string()));
            // 这时新建的项目：关着的功能记成「没拍过」，以后切过来不会清空勾选
            let created = ProfileService::create(&state, "created", scope).unwrap();
            assert_eq!(saved(&created.id).mcp.claude, None);
        }

        // 功能开着时照常按当前状态更新
        state
            .db
            .set_current_profile_id(scope.as_str(), Some(&old.id))
            .unwrap();
        ProfileService::apply(&state, &new.id, scope).await.unwrap();
        assert_eq!(saved(&old.id).mcp.claude, Some(vec![]));
    }
}
