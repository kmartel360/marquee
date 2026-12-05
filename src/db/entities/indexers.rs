use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "indexers")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    /// `newznab` | `torznab`
    pub protocol: String,
    pub base_url: String,
    pub api_key_enc: Option<String>,
    pub categories_json: String,
    pub enabled: bool,
    pub enable_rss: bool,
    pub enable_interactive_search: bool,
    pub enable_automatic_search: bool,
    pub priority: i32,
    pub rate_limit_per_min: i32,
    pub minimum_seeders: i32,
    pub use_proxy: bool,
    pub tags_json: String,
    pub total_queries: i64,
    pub total_failures: i64,
    pub consecutive_failures: i32,
    pub avg_response_ms: i32,
    pub last_error: Option<String>,
    pub backoff_until: Option<DateTimeWithTimeZone>,
    pub last_checked_at: Option<DateTimeWithTimeZone>,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
