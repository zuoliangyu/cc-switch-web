//! Data Access Object layer
//!
//! Database access operations for each domain

pub mod custom_icons;
mod failover;
mod mcp;
mod profiles;
mod prompts;
mod providers;
mod proxy;
mod settings;
mod skills;
mod stream_check;
mod universal_providers;
mod usage_rollup;

// 所有 DAO 方法都通过 Database impl 提供，无需单独导出
pub(crate) use failover::FailoverQueueItem;
pub(crate) use profiles::Profile;

use crate::app_config::AppType;
use rusqlite::types::{ToSql, ToSqlOutput};

/// 库里 `app_type` 列存的就是 [`AppType::as_str`]，DAO 直接绑定 `&AppType`（上游 f9e40d4f）。
impl ToSql for AppType {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        self.as_str().to_sql()
    }
}
