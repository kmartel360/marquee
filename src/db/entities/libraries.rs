use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "libraries")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub default_tier: String,
    pub default_quality_profile_id: Option<String>,
    pub scan_quality_profile_mode: String,
    pub scan_quality_profile_id: Option<String>,
    pub default_monitor_preset: String,
    pub default_minimum_availability: String,
    pub default_use_season_folders: bool,
    pub monitor_on_scan: bool,
    pub default_tags_json: String,
    pub enabled: bool,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::root_folders::Entity")]
    RootFolders,
    #[sea_orm(has_many = "super::version_targets::Entity")]
    VersionTargets,
}

impl Related<super::root_folders::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::RootFolders.def()
    }
}

impl Related<super::version_targets::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::VersionTargets.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
