use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "pending_delayed_grabs")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub delay_profile_id: Option<String>,
    pub media_item_id: String,
    pub version_target_id: String,
    pub episode_ids_json: String,
    pub indexer_id: Option<String>,
    pub indexer_name: Option<String>,
    /// `usenet` | `torrent`
    pub protocol: String,
    pub release_title: String,
    /// AEAD-encrypted raw download URL (never expose to API clients).
    pub download_url_enc: String,
    pub quality: Option<String>,
    pub custom_format_score: Option<i32>,
    pub size_bytes: Option<i64>,
    pub reason: String,
    pub published_at: DateTimeWithTimeZone,
    pub grab_after_at: DateTimeWithTimeZone,
    /// `pending` | `grabbed` | `superseded` | `cancelled`
    pub state: String,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
