use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "delay_profiles")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    pub priority: i32,
    pub enabled: bool,
    pub is_default: bool,
    /// `usenet` | `torrent` | `none`
    pub preferred_protocol: String,
    pub usenet_delay_mins: i32,
    pub torrent_delay_mins: i32,
    pub fallback_protocol_delay_mins: i32,
    pub min_usenet_age_mins: i32,
    pub bypass_if_highest_quality: bool,
    pub bypass_if_above_cf_score: Option<i32>,
    pub tags_json: String,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
