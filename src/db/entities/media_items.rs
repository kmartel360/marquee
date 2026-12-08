use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "media_items")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub media_type: String,
    pub tmdb_id: Option<i32>,
    pub tvdb_id: Option<i32>,
    pub imdb_id: Option<String>,
    pub title: String,
    pub sort_title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub status: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub runtime_mins: Option<i32>,
    pub genres: Option<String>,
    pub content_rating: Option<String>,
    pub original_language: Option<String>,
    pub in_cinemas_date: Option<String>,
    pub digital_release_date: Option<String>,
    pub physical_release_date: Option<String>,
    pub minimum_availability: String,
    pub collection_tmdb_id: Option<i32>,
    pub collection_name: Option<String>,
    pub series_type: String,
    pub use_season_folders: bool,
    pub broadcast_type: Option<String>,
    pub network_name: Option<String>,
    pub tvmaze_id: Option<i64>,
    pub anilist_id: Option<i32>,
    pub anidb_id: Option<i32>,
    pub mal_id: Option<i32>,
    pub episode_ordering: String,
    pub tmdb_episode_group_id: Option<String>,
    pub aliases_json: String,
    pub tags_json: String,
    pub last_metadata_sync_at: Option<DateTimeWithTimeZone>,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::seasons::Entity")]
    Seasons,
    #[sea_orm(has_many = "super::version_targets::Entity")]
    VersionTargets,
}

impl Related<super::seasons::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Seasons.def()
    }
}

impl Related<super::version_targets::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::VersionTargets.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
