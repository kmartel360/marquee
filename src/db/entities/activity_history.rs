use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "activity_history")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// `grabbed` | `imported` | `upgraded` | `failed` | `blocklisted` | `import_failed` | `relocated` | `deleted`
    pub event_type: String,
    pub media_item_id: Option<String>,
    pub version_target_id: Option<String>,
    pub episode_id: Option<String>,
    pub tracked_download_id: Option<String>,
    pub source_title: String,
    pub quality: Option<String>,
    pub custom_format_score: Option<i32>,
    pub protocol: Option<String>,
    pub indexer_name: Option<String>,
    pub download_client_name: Option<String>,
    pub details_json: String,
    pub created_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
