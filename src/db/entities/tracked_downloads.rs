use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "tracked_downloads")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub client_id: String,
    pub external_id: Option<String>,
    /// `torrent` | `usenet`
    pub protocol: String,
    pub category: Option<String>,
    pub release_title: String,
    pub indexer_id: Option<String>,
    pub indexer_name: Option<String>,
    pub media_item_id: Option<String>,
    pub version_target_id: Option<String>,
    /// JSON array of target `episodes.id` strings.
    pub episode_ids_json: String,
    pub quality: Option<String>,
    pub custom_format_score: Option<i32>,
    pub size_bytes: Option<i64>,
    /// `queued` | `downloading` | `relocating` | `importing` | `imported_seeding` | `imported` | `needs_manual_import` | `failed` | `removed`
    pub state: String,
    pub status_message: Option<String>,
    pub retry_count: i32,
    pub fallback_triggered: bool,
    pub files_checked: bool,
    pub stalled_since: Option<DateTimeWithTimeZone>,
    pub grabbed_at: DateTimeWithTimeZone,
    pub imported_at: Option<DateTimeWithTimeZone>,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
