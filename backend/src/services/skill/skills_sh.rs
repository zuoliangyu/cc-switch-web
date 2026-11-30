//! skills.sh 搜索。

use super::*;

impl SkillService {
    /// 搜索 skills.sh 公共目录
    pub async fn search_skills_sh(
        query: &str,
        limit: usize,
        offset: usize,
    ) -> Result<SkillsShSearchResult> {
        let client = crate::proxy::http_client::get();

        let url = url::Url::parse_with_params(
            "https://skills.sh/api/search",
            &[
                ("q", query),
                ("limit", &limit.to_string()),
                ("offset", &offset.to_string()),
            ],
        )?;

        let resp = client
            .get(url)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?
            .json::<SkillsShApiResponse>()
            .await?;

        let skills = resp
            .skills
            .into_iter()
            .filter_map(|skill| {
                let parts: Vec<&str> = skill.source.splitn(2, '/').collect();
                if parts.len() != 2 {
                    return None;
                }

                let (owner, repo) = (parts[0].to_string(), parts[1].to_string());
                if owner.contains('.') || repo.contains('.') {
                    return None;
                }

                Some(SkillsShDiscoverableSkill {
                    key: skill.id,
                    name: skill.name,
                    directory: skill.skill_id,
                    repo_owner: owner.clone(),
                    repo_name: repo.clone(),
                    repo_branch: "main".to_string(),
                    installs: skill.installs,
                    readme_url: Some(format!("https://github.com/{}/{}", owner, repo)),
                })
            })
            .collect();

        Ok(SkillsShSearchResult {
            skills,
            total_count: resp.count,
            query: resp.query,
        })
    }
}
