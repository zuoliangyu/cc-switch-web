//! 通用设置数据访问对象
//!
//! 提供键值对形式的通用设置存储。

use crate::app_config::AppType;
use crate::database::{lock_conn, Database};
use crate::error::AppError;
use rusqlite::params;

impl Database {
    fn config_snippet_cleared_key(snippet_id: &str) -> String {
        format!("common_config_{snippet_id}_cleared")
    }

    /// 获取设置值
    ///
    /// 代理每个请求都读的几项（整流器 / 优化器 / 隐私过滤）走读缓存，`settings` 表变更即失效。
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, AppError> {
        if matches!(
            key,
            "rectifier_config" | "optimizer_config" | "privacy_filter_config"
        ) {
            return self
                .read_cache
                .settings
                .get_or_load(key, || self.get_setting_uncached(key));
        }
        self.get_setting_uncached(key)
    }

    fn get_setting_uncached(&self, key: &str) -> Result<Option<String>, AppError> {
        let conn = lock_conn!(self.conn);
        let mut stmt = conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")
            .map_err(|e| AppError::Database(e.to_string()))?;

        let mut rows = stmt
            .query(params![key])
            .map_err(|e| AppError::Database(e.to_string()))?;

        if let Some(row) = rows.next().map_err(|e| AppError::Database(e.to_string()))? {
            Ok(Some(
                row.get(0).map_err(|e| AppError::Database(e.to_string()))?,
            ))
        } else {
            Ok(None)
        }
    }

    /// 设置值
    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), AppError> {
        let conn = lock_conn!(self.conn);
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    // --- 通用配置片段 (Common Config Snippet) ---
    //
    // 按应用的入口收 `&AppType`（键名 `common_config_{AppType::as_str}`，与旧存储一致）。
    // `*_by_id` 三个函数收任意片段 id：Web 的 `/api/settings/common-config/:app` 路由
    // 除应用外还存 OMO 片段（`omo` / `omo-slim`），这些 id 不是 `AppType`，只能按字符串存取。

    /// 获取通用配置片段
    pub fn get_config_snippet(&self, app_type: &AppType) -> Result<Option<String>, AppError> {
        self.get_config_snippet_by_id(app_type.as_str())
    }

    /// 按任意片段 id 获取通用配置片段（含 OMO 片段）
    pub fn get_config_snippet_by_id(&self, snippet_id: &str) -> Result<Option<String>, AppError> {
        self.get_setting(&format!("common_config_{snippet_id}"))
    }

    /// 检查通用配置片段是否被用户显式清空
    pub fn is_config_snippet_cleared(&self, app_type: &AppType) -> Result<bool, AppError> {
        Ok(self
            .get_setting(&Self::config_snippet_cleared_key(app_type.as_str()))?
            .as_deref()
            == Some("true"))
    }

    /// 设置通用配置片段是否被显式清空
    pub fn set_config_snippet_cleared(
        &self,
        app_type: &AppType,
        cleared: bool,
    ) -> Result<(), AppError> {
        self.set_config_snippet_cleared_by_id(app_type.as_str(), cleared)
    }

    /// 按任意片段 id 设置通用配置片段是否被显式清空（含 OMO 片段）
    pub fn set_config_snippet_cleared_by_id(
        &self,
        snippet_id: &str,
        cleared: bool,
    ) -> Result<(), AppError> {
        let key = Self::config_snippet_cleared_key(snippet_id);
        if cleared {
            self.set_setting(&key, "true")
        } else {
            let conn = lock_conn!(self.conn);
            conn.execute("DELETE FROM settings WHERE key = ?1", params![key])
                .map_err(|e| AppError::Database(e.to_string()))?;
            Ok(())
        }
    }

    /// 当前是否允许从 live 配置自动抽取通用配置片段
    pub fn should_auto_extract_config_snippet(&self, app_type: &AppType) -> Result<bool, AppError> {
        Ok(self.get_config_snippet(app_type)?.is_none()
            && !self.is_config_snippet_cleared(app_type)?)
    }

    /// 设置通用配置片段
    pub fn set_config_snippet(
        &self,
        app_type: &AppType,
        snippet: Option<String>,
    ) -> Result<(), AppError> {
        self.set_config_snippet_by_id(app_type.as_str(), snippet)
    }

    /// 按任意片段 id 设置通用配置片段（含 OMO 片段）
    pub fn set_config_snippet_by_id(
        &self,
        snippet_id: &str,
        snippet: Option<String>,
    ) -> Result<(), AppError> {
        let key = format!("common_config_{snippet_id}");
        if let Some(value) = snippet {
            self.set_setting(&key, &value)
        } else {
            // 如果为 None 则删除
            let conn = lock_conn!(self.conn);
            conn.execute("DELETE FROM settings WHERE key = ?1", params![key])
                .map_err(|e| AppError::Database(e.to_string()))?;
            Ok(())
        }
    }

    // --- 全局出站代理 ---

    /// 全局代理 URL 的存储键名
    const GLOBAL_PROXY_URL_KEY: &'static str = "global_proxy_url";

    /// 获取全局出站代理 URL
    ///
    /// 返回 None 表示未配置或已清除代理（直连）
    /// 返回 Some(url) 表示已配置代理
    pub fn get_global_proxy_url(&self) -> Result<Option<String>, AppError> {
        self.get_setting(Self::GLOBAL_PROXY_URL_KEY)
    }

    /// 设置全局出站代理 URL
    ///
    /// - 传入非空字符串：启用代理
    /// - 传入空字符串或 None：清除代理设置（直连）
    pub fn set_global_proxy_url(&self, url: Option<&str>) -> Result<(), AppError> {
        match url {
            Some(u) if !u.trim().is_empty() => {
                self.set_setting(Self::GLOBAL_PROXY_URL_KEY, u.trim())
            }
            _ => {
                // 清除代理设置
                let conn = lock_conn!(self.conn);
                conn.execute(
                    "DELETE FROM settings WHERE key = ?1",
                    params![Self::GLOBAL_PROXY_URL_KEY],
                )
                .map_err(|e| AppError::Database(e.to_string()))?;
                Ok(())
            }
        }
    }

    // --- 整流器配置 ---

    /// 获取整流器配置
    ///
    /// 返回整流器配置，如果不存在则返回默认值（全部开启）
    pub fn get_rectifier_config(&self) -> Result<crate::proxy::types::RectifierConfig, AppError> {
        match self.get_setting("rectifier_config")? {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| AppError::Database(format!("解析整流器配置失败: {e}"))),
            None => Ok(crate::proxy::types::RectifierConfig::default()),
        }
    }

    /// 更新整流器配置
    pub fn set_rectifier_config(
        &self,
        config: &crate::proxy::types::RectifierConfig,
    ) -> Result<(), AppError> {
        let json = serde_json::to_string(config)
            .map_err(|e| AppError::Database(format!("序列化整流器配置失败: {e}")))?;
        self.set_setting("rectifier_config", &json)
    }

    // --- 优化器配置 ---

    /// 获取优化器配置
    ///
    /// 返回优化器配置，如果不存在则返回默认值（默认关闭）
    pub fn get_optimizer_config(&self) -> Result<crate::proxy::types::OptimizerConfig, AppError> {
        match self.get_setting("optimizer_config")? {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| AppError::Database(format!("解析优化器配置失败: {e}"))),
            None => Ok(crate::proxy::types::OptimizerConfig::default()),
        }
    }

    /// 更新优化器配置
    pub fn set_optimizer_config(
        &self,
        config: &crate::proxy::types::OptimizerConfig,
    ) -> Result<(), AppError> {
        let json = serde_json::to_string(config)
            .map_err(|e| AppError::Database(format!("序列化优化器配置失败: {e}")))?;
        self.set_setting("optimizer_config", &json)
    }

    // --- 隐私过滤器配置 ---

    /// 获取隐私过滤器配置
    ///
    /// 返回配置，如果不存在则返回默认值（默认关闭）
    pub fn get_privacy_filter_config(
        &self,
    ) -> Result<crate::proxy::types::PrivacyFilterConfig, AppError> {
        match self.get_setting("privacy_filter_config")? {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| AppError::Database(format!("解析隐私过滤器配置失败: {e}"))),
            None => Ok(crate::proxy::types::PrivacyFilterConfig::default()),
        }
    }

    /// 更新隐私过滤器配置
    pub fn set_privacy_filter_config(
        &self,
        config: &crate::proxy::types::PrivacyFilterConfig,
    ) -> Result<(), AppError> {
        let json = serde_json::to_string(config)
            .map_err(|e| AppError::Database(format!("序列化隐私过滤器配置失败: {e}")))?;
        self.set_setting("privacy_filter_config", &json)
    }

    // --- 日志配置 ---

    /// 获取日志配置
    pub fn get_log_config(&self) -> Result<crate::proxy::types::LogConfig, AppError> {
        match self.get_setting("log_config")? {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| AppError::Database(format!("解析日志配置失败: {e}"))),
            None => Ok(crate::proxy::types::LogConfig::default()),
        }
    }

    /// 更新日志配置
    pub fn set_log_config(&self, config: &crate::proxy::types::LogConfig) -> Result<(), AppError> {
        let json = serde_json::to_string(config)
            .map_err(|e| AppError::Database(format!("序列化日志配置失败: {e}")))?;
        self.set_setting("log_config", &json)
    }
}
