pub mod scorer;
pub mod sync;

use std::collections::BTreeMap;

use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, PaginatorTrait, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::entities::{custom_formats, quality_profiles};
use crate::library::parser::ParsedRelease;

/// Canonical quality tiers ordered from highest to lowest priority.
pub const CANONICAL_QUALITIES: &[&str] = &[
    "Remux-2160p",
    "Bluray-2160p",
    "WEBDL-2160p",
    "WEBRip-2160p",
    "Remux-1080p",
    "Bluray-1080p",
    "WEBDL-1080p",
    "WEBRip-1080p",
    "Bluray-720p",
    "WEBDL-720p",
    "WEBRip-720p",
    "HDTV-1080p",
    "HDTV-720p",
    "SD",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QualityTierConfig {
    pub name: String,
    pub allowed: bool,
    #[serde(default)]
    pub min_mb_per_min: Option<f64>,
    #[serde(default)]
    pub max_mb_per_min: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FormatCondition {
    pub name: String,
    /// `release_title` | `release_group` | `resolution` | `source` | `hdr` | `audio_codec` | `video_codec` | `edition`
    pub condition_type: String,
    /// Regex or exact/substring token depending on condition_type (all evaluated case-insensitively).
    pub pattern: String,
    #[serde(default)]
    pub negate: bool,
    #[serde(default = "default_true")]
    pub required: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityProfile {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub upgrade_allowed: bool,
    pub cutoff_quality: String,
    pub min_format_score: i32,
    pub cutoff_format_score: i32,
    pub min_upgrade_increment: i32,
    pub qualities: Vec<QualityTierConfig>,
    /// Map of custom_format_id -> score (positive or negative)
    pub format_scores: BTreeMap<String, i32>,
    pub source: String,
    pub external_id: Option<String>,
}

impl QualityProfile {
    pub fn from_model(m: quality_profiles::Model) -> Self {
        let qualities: Vec<QualityTierConfig> =
            serde_json::from_str(&m.qualities_json).unwrap_or_else(|_| default_all_tiers(false));
        let format_scores: BTreeMap<String, i32> =
            serde_json::from_str(&m.format_scores_json).unwrap_or_default();
        Self {
            id: m.id,
            name: m.name,
            media_type: m.media_type,
            upgrade_allowed: m.upgrade_allowed,
            cutoff_quality: m.cutoff_quality,
            min_format_score: m.min_format_score,
            cutoff_format_score: m.cutoff_format_score,
            min_upgrade_increment: m.min_upgrade_increment,
            qualities,
            format_scores,
            source: m.source,
            external_id: m.external_id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomFormat {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub include_when_renaming: bool,
    pub conditions: Vec<FormatCondition>,
    pub source: String,
    pub external_id: Option<String>,
}

impl CustomFormat {
    pub fn from_model(m: custom_formats::Model) -> Self {
        let conditions: Vec<FormatCondition> =
            serde_json::from_str(&m.conditions_json).unwrap_or_default();
        Self {
            id: m.id,
            name: m.name,
            description: m.description,
            include_when_renaming: m.include_when_renaming,
            conditions,
            source: m.source,
            external_id: m.external_id,
        }
    }
}

pub fn default_all_tiers(allowed: bool) -> Vec<QualityTierConfig> {
    CANONICAL_QUALITIES
        .iter()
        .map(|name| QualityTierConfig {
            name: (*name).to_string(),
            allowed,
            min_mb_per_min: None,
            max_mb_per_min: None,
        })
        .collect()
}

/// Map a parsed release into its canonical quality tier name (e.g. `Remux-2160p`, `WEBDL-1080p`, `SD`).
pub fn resolve_quality_name(parsed: &ParsedRelease) -> String {
    let res = parsed.resolution.as_deref().unwrap_or("");
    let src = parsed.quality_source.as_deref().unwrap_or("");

    match (res, src) {
        ("2160p", "REMUX") => "Remux-2160p".to_string(),
        ("2160p", "BluRay") => "Bluray-2160p".to_string(),
        ("2160p", "WEB-DL") => "WEBDL-2160p".to_string(),
        ("2160p", "WEBRip") => "WEBRip-2160p".to_string(),
        ("2160p", _) => "WEBDL-2160p".to_string(),

        ("1080p", "REMUX") => "Remux-1080p".to_string(),
        ("1080p", "BluRay") => "Bluray-1080p".to_string(),
        ("1080p", "WEB-DL") => "WEBDL-1080p".to_string(),
        ("1080p", "WEBRip") => "WEBRip-1080p".to_string(),
        ("1080p", "HDTV") => "HDTV-1080p".to_string(),
        ("1080p", _) => "WEBDL-1080p".to_string(),

        ("720p", "BluRay") => "Bluray-720p".to_string(),
        ("720p", "WEB-DL") => "WEBDL-720p".to_string(),
        ("720p", "WEBRip") => "WEBRip-720p".to_string(),
        ("720p", "HDTV") => "HDTV-720p".to_string(),
        ("720p", _) => "WEBDL-720p".to_string(),

        ("480p", _) => "SD".to_string(),
        (_, "REMUX") => "Remux-1080p".to_string(),
        (_, "BluRay") => "Bluray-1080p".to_string(),
        (_, "WEB-DL") => "WEBDL-1080p".to_string(),
        _ => "SD".to_string(),
    }
}

/// Normalize external quality names (from TRaSH / Profilarr / Radarr / Sonarr) to Marquee canonical names.
pub fn normalize_external_quality(raw: &str) -> Option<String> {
    let clean = raw
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_'], "-");

    let mapped = match clean.as_str() {
        "remux-2160p" | "bluray-2160p-remux" => "Remux-2160p",
        "bluray-2160p" | "uhd-bluray-2160p" => "Bluray-2160p",
        "webdl-2160p" | "web-dl-2160p" | "web-2160p" => "WEBDL-2160p",
        "webrip-2160p" => "WEBRip-2160p",
        "remux-1080p" | "bluray-1080p-remux" => "Remux-1080p",
        "bluray-1080p" => "Bluray-1080p",
        "webdl-1080p" | "web-dl-1080p" | "web-1080p" => "WEBDL-1080p",
        "webrip-1080p" => "WEBRip-1080p",
        "bluray-720p" => "Bluray-720p",
        "webdl-720p" | "web-dl-720p" | "web-720p" => "WEBDL-720p",
        "webrip-720p" => "WEBRip-720p",
        "hdtv-1080p" => "HDTV-1080p",
        "hdtv-720p" => "HDTV-720p",
        "sd" | "dvd" | "sdtv" | "webdl-480p" | "webrip-480p" | "bluray-480p" => "SD",
        _ => return None,
    };
    Some(mapped.to_string())
}

/// Seed sensible built-in Custom Formats and Quality Profiles on first run.
pub async fn seed_defaults(db: &DatabaseConnection) -> Result<()> {
    let existing = quality_profiles::Entity::find().count(db).await?;
    if existing > 0 {
        return Ok(());
    }

    let now = Utc::now().fixed_offset();

    // Built-in Custom Formats
    let cf_specs: &[(&str, &str, Vec<FormatCondition>)] = &[
        (
            "Dolby Vision + HDR10",
            "Prefers Dolby Vision releases with an HDR10 fallback layer for broad playback compatibility.",
            vec![FormatCondition {
                name: "DV HDR10".to_string(),
                condition_type: "hdr".to_string(),
                pattern: "DV HDR10".to_string(),
                negate: false,
                required: true,
            }],
        ),
        (
            "TrueHD Atmos",
            "Lossless Dolby TrueHD with Atmos object audio.",
            vec![FormatCondition {
                name: "TrueHD Atmos".to_string(),
                condition_type: "audio_codec".to_string(),
                pattern: "TrueHD Atmos".to_string(),
                negate: false,
                required: true,
            }],
        ),
        (
            "HDR10+",
            "Dynamic HDR10+ metadata.",
            vec![FormatCondition {
                name: "HDR10+".to_string(),
                condition_type: "hdr".to_string(),
                pattern: r"HDR10\+".to_string(),
                negate: false,
                required: true,
            }],
        ),
        (
            "LQ / Cam / Telesync",
            "Rejects low-quality cam, telesync, and screener releases.",
            vec![FormatCondition {
                name: "Cam or TS".to_string(),
                condition_type: "release_title".to_string(),
                pattern: r"\b(HDCAM|CAM|TS|TELESYNC|TELECINE|HDTS|WORKPRINT|SCREENER|SCR)\b"
                    .to_string(),
                negate: false,
                required: true,
            }],
        ),
        (
            "3D",
            "Rejects 3D SBS/HOU releases.",
            vec![FormatCondition {
                name: "3D Release".to_string(),
                condition_type: "release_title".to_string(),
                pattern: r"\b(3D|HSBS|SBS|HOU)\b".to_string(),
                negate: false,
                required: true,
            }],
        ),
    ];

    let mut cf_ids: BTreeMap<String, String> = BTreeMap::new();
    for (name, desc, conditions) in cf_specs {
        let id = Uuid::new_v4().to_string();
        custom_formats::ActiveModel {
            id: Set(id.clone()),
            name: Set((*name).to_string()),
            description: Set(Some((*desc).to_string())),
            include_when_renaming: Set(false),
            conditions_json: Set(serde_json::to_string(conditions)?),
            source: Set("builtin".to_string()),
            external_id: Set(Some(format!(
                "builtin:{}",
                name.to_ascii_lowercase().replace(' ', "-")
            ))),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await?;
        cf_ids.insert((*name).to_string(), id);
    }

    let make_tiers = |allowed_names: &[&str]| -> Vec<QualityTierConfig> {
        CANONICAL_QUALITIES
            .iter()
            .map(|q| QualityTierConfig {
                name: (*q).to_string(),
                allowed: allowed_names.contains(q),
                min_mb_per_min: None,
                max_mb_per_min: None,
            })
            .collect()
    };

    let mut scores_1080 = BTreeMap::new();
    if let Some(id) = cf_ids.get("TrueHD Atmos") {
        scores_1080.insert(id.clone(), 500);
    }
    if let Some(id) = cf_ids.get("LQ / Cam / Telesync") {
        scores_1080.insert(id.clone(), -10000);
    }
    if let Some(id) = cf_ids.get("3D") {
        scores_1080.insert(id.clone(), -10000);
    }

    let mut scores_4k = scores_1080.clone();
    if let Some(id) = cf_ids.get("Dolby Vision + HDR10") {
        scores_4k.insert(id.clone(), 1500);
    }
    if let Some(id) = cf_ids.get("HDR10+") {
        scores_4k.insert(id.clone(), 600);
    }

    let profiles = vec![
        (
            "HD-1080p",
            "any",
            "Bluray-1080p",
            make_tiers(&["Bluray-1080p", "WEBDL-1080p", "WEBRip-1080p", "HDTV-1080p"]),
            scores_1080.clone(),
        ),
        (
            "Ultra-HD (4K HDR)",
            "any",
            "Bluray-2160p",
            make_tiers(&["Bluray-2160p", "WEBDL-2160p", "WEBRip-2160p"]),
            scores_4k.clone(),
        ),
        (
            "Remux 2160p",
            "movies",
            "Remux-2160p",
            make_tiers(&["Remux-2160p", "Bluray-2160p", "WEBDL-2160p"]),
            scores_4k,
        ),
        (
            "Any (720p/1080p)",
            "any",
            "Bluray-1080p",
            make_tiers(&[
                "Bluray-1080p",
                "WEBDL-1080p",
                "WEBRip-1080p",
                "Bluray-720p",
                "WEBDL-720p",
                "WEBRip-720p",
                "HDTV-1080p",
                "HDTV-720p",
            ]),
            scores_1080,
        ),
    ];

    for (name, media_type, cutoff, tiers, scores) in profiles {
        quality_profiles::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            name: Set(name.to_string()),
            media_type: Set(media_type.to_string()),
            upgrade_allowed: Set(true),
            cutoff_quality: Set(cutoff.to_string()),
            min_format_score: Set(0),
            cutoff_format_score: Set(10000),
            min_upgrade_increment: Set(1),
            qualities_json: Set(serde_json::to_string(&tiers)?),
            format_scores_json: Set(serde_json::to_string(&scores)?),
            source: Set("builtin".to_string()),
            external_id: Set(Some(format!(
                "builtin:{}",
                name.to_ascii_lowercase().replace(' ', "-")
            ))),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await?;
    }

    Ok(())
}
