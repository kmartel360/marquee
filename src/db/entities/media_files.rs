use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "media_files")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub version_target_id: String,
    pub episode_id: Option<String>,
    pub relative_path: String,
    pub size_bytes: i64,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub hdr_format: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<String>,
    pub release_group: Option<String>,
    pub quality_source: Option<String>,
    pub quality_tier: Option<String>,
    pub custom_format_score: Option<i32>,
    pub edition: Option<String>,
    pub original_filename: Option<String>,
    pub media_info_json: Option<String>,
    pub discovered_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::version_targets::Entity",
        from = "Column::VersionTargetId",
        to = "super::version_targets::Column::Id",
        on_delete = "Cascade"
    )]
    VersionTarget,
}

impl Related<super::version_targets::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::VersionTarget.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
