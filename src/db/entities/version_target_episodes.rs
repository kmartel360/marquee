use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "version_target_episodes")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub version_target_id: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub episode_id: String,
    pub monitored: bool,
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
    #[sea_orm(
        belongs_to = "super::episodes::Entity",
        from = "Column::EpisodeId",
        to = "super::episodes::Column::Id",
        on_delete = "Cascade"
    )]
    Episode,
}

impl Related<super::version_targets::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::VersionTarget.def()
    }
}

impl Related<super::episodes::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Episode.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
