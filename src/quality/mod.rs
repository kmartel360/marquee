pub mod release_profiles;
pub mod scorer;
pub mod seadex;
pub mod simple;
pub mod sync;

use std::collections::BTreeMap;

use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::crypto::SecretKey;
use crate::db::entities::{custom_formats, quality_profiles};
use crate::db::settings_store;
use crate::library::parser::ParsedRelease;

pub const SETTING_QUALITY_SIZE_LIMITS: &str = "quality.size_limits";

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
    "Telesync",
    "CAM",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TierSizeLimit {
    pub name: String,
    pub min_mb_per_min: f64,
    pub max_mb_per_min: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GlobalSizeLimits {
    pub preset: String,
    pub tiers: Vec<TierSizeLimit>,
}

pub fn preset_size_limits(preset: &str) -> GlobalSizeLimits {
    let normalized = match preset.to_ascii_lowercase().as_str() {
        "balanced" => "balanced",
        "compact" | "space_saver" => "compact",
        "relaxed" | "dictionarry" | "permissive" => "relaxed",
        _ => "trash",
    };

    let spec: &[(&str, f64, Option<f64>)] = match normalized {
        "relaxed" => &[
            ("Remux-2160p", 60.0, None),
            ("Bluray-2160p", 10.0, None),
            ("WEBDL-2160p", 8.0, None),
            ("WEBRip-2160p", 8.0, None),
            ("Remux-1080p", 40.0, None),
            ("Bluray-1080p", 5.0, None),
            ("WEBDL-1080p", 4.0, None),
            ("WEBRip-1080p", 4.0, None),
            ("Bluray-720p", 3.0, None),
            ("WEBDL-720p", 2.0, None),
            ("WEBRip-720p", 2.0, None),
            ("HDTV-1080p", 3.0, None),
            ("HDTV-720p", 2.0, None),
            ("SD", 1.0, None),
            ("Telesync", 0.5, None),
            ("CAM", 0.5, None),
        ],
        "balanced" => &[
            ("Remux-2160p", 180.0, Some(520.0)),
            ("Bluray-2160p", 80.0, Some(260.0)),
            ("WEBDL-2160p", 30.0, Some(180.0)),
            ("WEBRip-2160p", 25.0, Some(160.0)),
            ("Remux-1080p", 90.0, Some(260.0)),
            ("Bluray-1080p", 35.0, Some(150.0)),
            ("WEBDL-1080p", 12.0, Some(95.0)),
            ("WEBRip-1080p", 12.0, Some(85.0)),
            ("Bluray-720p", 18.0, Some(80.0)),
            ("WEBDL-720p", 10.0, Some(60.0)),
            ("WEBRip-720p", 10.0, Some(55.0)),
            ("HDTV-1080p", 10.0, Some(80.0)),
            ("HDTV-720p", 8.0, Some(50.0)),
            ("SD", 2.0, Some(30.0)),
            ("Telesync", 0.5, Some(30.0)),
            ("CAM", 0.5, Some(25.0)),
        ],
        "compact" => &[
            ("Remux-2160p", 150.0, Some(400.0)),
            ("Bluray-2160p", 40.0, Some(160.0)),
            ("WEBDL-2160p", 20.0, Some(110.0)),
            ("WEBRip-2160p", 18.0, Some(100.0)),
            ("Remux-1080p", 70.0, Some(180.0)),
            ("Bluray-1080p", 15.0, Some(85.0)),
            ("WEBDL-1080p", 8.0, Some(55.0)),
            ("WEBRip-1080p", 8.0, Some(45.0)),
            ("Bluray-720p", 10.0, Some(45.0)),
            ("WEBDL-720p", 6.0, Some(35.0)),
            ("WEBRip-720p", 6.0, Some(30.0)),
            ("HDTV-1080p", 8.0, Some(50.0)),
            ("HDTV-720p", 5.0, Some(30.0)),
            ("SD", 1.5, Some(20.0)),
            ("Telesync", 0.5, Some(25.0)),
            ("CAM", 0.5, Some(20.0)),
        ],
        // Exact TRaSH Guides recommended quality definitions (MB/min)
        _ => &[
            ("Remux-2160p", 187.4, None),
            ("Bluray-2160p", 102.0, None),
            ("WEBDL-2160p", 34.5, None),
            ("WEBRip-2160p", 34.5, None),
            ("Remux-1080p", 102.0, None),
            ("Bluray-1080p", 50.8, Some(255.0)),
            ("WEBDL-1080p", 12.5, Some(137.3)),
            ("WEBRip-1080p", 12.5, Some(137.3)),
            ("Bluray-720p", 25.7, Some(137.3)),
            ("WEBDL-720p", 12.5, Some(137.3)),
            ("WEBRip-720p", 12.5, Some(137.3)),
            ("HDTV-1080p", 15.0, Some(137.3)),
            ("HDTV-720p", 10.0, Some(68.0)),
            ("SD", 2.0, Some(40.0)),
            ("Telesync", 0.5, Some(30.0)),
            ("CAM", 0.5, Some(25.0)),
        ],
    };

    GlobalSizeLimits {
        preset: normalized.to_string(),
        tiers: spec
            .iter()
            .map(|(name, min, max)| TierSizeLimit {
                name: (*name).to_string(),
                min_mb_per_min: *min,
                max_mb_per_min: *max,
            })
            .collect(),
    }
}

pub async fn load_global_size_limits(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<GlobalSizeLimits> {
    if let Some(raw) = settings_store::get_setting(db, secret_key, SETTING_QUALITY_SIZE_LIMITS).await?
        && let Ok(parsed) = serde_json::from_str::<GlobalSizeLimits>(&raw)
        && !parsed.tiers.is_empty()
    {
        return Ok(parsed);
    }
    Ok(preset_size_limits("trash"))
}

pub async fn save_global_size_limits(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    limits: &GlobalSizeLimits,
) -> Result<()> {
    let raw = serde_json::to_string(limits)?;
    settings_store::set_setting(db, secret_key, SETTING_QUALITY_SIZE_LIMITS, &raw, false).await
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QualityTierConfig {
    pub name: String,
    pub allowed: bool,
    #[serde(default)]
    pub min_mb_per_min: Option<f64>,
    #[serde(default)]
    pub max_mb_per_min: Option<f64>,
    /// Optional Quality Group name (e.g. `"WEB 1080p"`). All tiers sharing the same non-empty
    /// group name share an equal quality rank so Custom Format / Simple scores break ties.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Compute the effective quality rank (lower = higher priority) for the tier at `idx`.
/// Tiers belonging to the same non-empty `group` share the rank of the highest-ranked
/// (lowest-index) member of that group.
pub fn effective_tier_rank(qualities: &[QualityTierConfig], idx: usize) -> usize {
    if let Some(group_name) = qualities
        .get(idx)
        .and_then(|q| q.group.as_deref())
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        qualities
            .iter()
            .position(|q| {
                q.group
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|g| g.eq_ignore_ascii_case(group_name))
            })
            .unwrap_or(idx)
    } else {
        idx
    }
}

/// Resolve the effective quality rank for either a canonical tier name (e.g. `"WEBDL-1080p"`)
/// or a quality group name (e.g. `"WEB 1080p"`).
pub fn effective_quality_rank(
    qualities: &[QualityTierConfig],
    quality_or_group: &str,
) -> Option<usize> {
    let target = quality_or_group.trim();
    if target.is_empty() {
        return None;
    }
    if let Some(idx) = qualities
        .iter()
        .position(|q| q.name.eq_ignore_ascii_case(target))
    {
        return Some(effective_tier_rank(qualities, idx));
    }
    qualities
        .iter()
        .position(|q| {
            q.group
                .as_deref()
                .map(str::trim)
                .is_some_and(|g| g.eq_ignore_ascii_case(target))
        })
        .map(|idx| effective_tier_rank(qualities, idx))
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
    #[serde(default)]
    pub simple_config: Option<simple::SimpleProfileConfig>,
}

impl QualityProfile {
    pub fn from_model(m: quality_profiles::Model) -> Self {
        let mut qualities: Vec<QualityTierConfig> =
            serde_json::from_str(&m.qualities_json).unwrap_or_else(|_| default_all_tiers(false));
        for extra in ["Telesync", "CAM"] {
            if !qualities.iter().any(|q| q.name.eq_ignore_ascii_case(extra)) {
                qualities.push(QualityTierConfig {
                    name: extra.to_string(),
                    allowed: false,
                    min_mb_per_min: None,
                    max_mb_per_min: None,
                    group: None,
                });
            }
        }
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
            simple_config: None,
        }
    }

    pub fn with_simple_config(mut self, cfg: simple::SimpleProfileConfig) -> Self {
        self.simple_config = Some(cfg);
        self
    }

    /// Effective Custom Format score cutoff used for `cutoff_met` and upgrade-sweep checks.
    ///
    /// Simple Lifecycle Mode profiles do not expose a user-configurable CF score cutoff and only
    /// award small preference bonuses (historically seeded with `10000` from TRaSH defaults), so
    /// once the target quality tier is met they should be considered cutoff-met (`0`), except for
    /// the anime `dual_audio` preset which explicitly targets a `+2000` Dual Audio upgrade.
    ///
    /// In Custom Format Mode, if no positive Custom Format scores are configured on the profile,
    /// an unreachable positive `cutoff_format_score` is also clamped to `0`.
    pub fn effective_cutoff_format_score(&self) -> i32 {
        if let Some(simple_cfg) = self.simple_config.as_ref().filter(|c| c.enabled) {
            if simple_cfg
                .anime_preset
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case("dual_audio"))
            {
                return 2000;
            }
            return 0;
        }
        if self.cutoff_format_score > 0
            && !self.format_scores.values().any(|&score| score > 0)
        {
            return 0;
        }
        self.cutoff_format_score
    }

    /// Return a copy of this profile where any tier missing an explicit min/max MB/min
    /// inherits the global file size limit for that tier.
    pub fn with_global_size_limits(&self, global: &GlobalSizeLimits) -> Self {
        let mut cloned = self.clone();
        for tier in &mut cloned.qualities {
            if let Some(g) = global
                .tiers
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(&tier.name))
            {
                if tier.min_mb_per_min.is_none() {
                    tier.min_mb_per_min = Some(g.min_mb_per_min);
                }
                if tier.max_mb_per_min.is_none() {
                    tier.max_mb_per_min = g.max_mb_per_min;
                }
            }
        }
        cloned
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomFormat {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub category: String,
    pub include_when_renaming: bool,
    pub conditions: Vec<FormatCondition>,
    pub source: String,
    pub external_id: Option<String>,
}

impl CustomFormat {
    pub fn from_model(m: custom_formats::Model) -> Self {
        let conditions: Vec<FormatCondition> =
            serde_json::from_str(&m.conditions_json).unwrap_or_default();
        let category =
            categorize_custom_format(&m.name, m.description.as_deref(), &conditions).to_string();
        Self {
            id: m.id,
            name: m.name,
            description: m.description,
            category,
            include_when_renaming: m.include_when_renaming,
            conditions,
            source: m.source,
            external_id: m.external_id,
        }
    }
}

/// Map a custom format into a plain-English UI category.
pub fn categorize_custom_format(
    name: &str,
    description: Option<&str>,
    conditions: &[FormatCondition],
) -> &'static str {
    let text = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        description.unwrap_or("").to_ascii_lowercase()
    );

    if text.contains("lq")
        || text.contains("cam")
        || text.contains("telesync")
        || text.contains("br-disk")
        || text.contains("3d")
        || text.contains("bad dual")
        || text.contains("notorious")
        || text.contains("extras")
        || text.contains("upscaled")
        || text.contains("hardsub")
        || text.contains("obfuscated")
    {
        return "junk";
    }

    if text.contains("tier")
        || text.contains("repack")
        || text.contains("proper")
        || text.contains("scene")
        || text.contains("p2p")
        || conditions
            .iter()
            .any(|c| c.condition_type.eq_ignore_ascii_case("release_group"))
    {
        return "release_groups";
    }

    if text.contains("atmos")
        || text.contains("truehd")
        || text.contains("dts")
        || text.contains("dd+")
        || text.contains("ddp")
        || text.contains("flac")
        || text.contains("aac")
        || text.contains("pcm")
        || text.contains("surround")
        || text.contains("audio")
        || conditions
            .iter()
            .any(|c| c.condition_type.eq_ignore_ascii_case("audio_codec"))
    {
        return "audio";
    }

    if text.contains("dv")
        || text.contains("dolby vision")
        || text.contains("hdr")
        || text.contains("x265")
        || text.contains("hevc")
        || text.contains("x264")
        || text.contains("av1")
        || text.contains("10bit")
        || text.contains("mpeg2")
        || text.contains("vc-1")
        || conditions.iter().any(|c| {
            c.condition_type.eq_ignore_ascii_case("hdr")
                || c.condition_type.eq_ignore_ascii_case("video_codec")
        })
    {
        return "video_hdr";
    }

    if text.contains("imax")
        || text.contains("remaster")
        || text.contains("director")
        || text.contains("extended")
        || text.contains("uncut")
        || text.contains("criterion")
        || text.contains("hybrid")
        || text.contains("open matte")
        || conditions
            .iter()
            .any(|c| c.condition_type.eq_ignore_ascii_case("edition"))
    {
        return "editions";
    }

    if text.contains("amzn")
        || text.contains("amazon")
        || text.contains("atvp")
        || text.contains("apple")
        || text.contains("nf")
        || text.contains("netflix")
        || text.contains("dsnp")
        || text.contains("disney")
        || text.contains("hmax")
        || text.contains("max")
        || text.contains("hulu")
        || text.contains("ma ")
        || text.contains("movies anywhere")
        || text.contains("pcok")
        || text.contains("peacock")
    {
        return "streaming";
    }

    "other"
}

pub fn score_to_stance(score: i32) -> &'static str {
    if score <= -5000 {
        "never"
    } else if score < 0 {
        "avoid"
    } else if score == 0 {
        "ignore"
    } else if score < 1200 {
        "prefer"
    } else {
        "top"
    }
}

pub fn quality_display_label(canonical: &str) -> String {
    match canonical {
        "Remux-2160p" => "4K Remux".to_string(),
        "Bluray-2160p" => "4K Blu-ray".to_string(),
        "WEBDL-2160p" => "4K WEB-DL".to_string(),
        "WEBRip-2160p" => "4K WEBRip".to_string(),
        "Remux-1080p" => "1080p Remux".to_string(),
        "Bluray-1080p" => "1080p Blu-ray".to_string(),
        "WEBDL-1080p" => "1080p WEB-DL".to_string(),
        "WEBRip-1080p" => "1080p WEBRip".to_string(),
        "Bluray-720p" => "720p Blu-ray".to_string(),
        "WEBDL-720p" => "720p WEB-DL".to_string(),
        "WEBRip-720p" => "720p WEBRip".to_string(),
        "HDTV-1080p" => "1080p HDTV".to_string(),
        "HDTV-720p" => "720p HDTV".to_string(),
        "SD" => "SD / DVD".to_string(),
        "Telesync" => "Telesync / Screener".to_string(),
        "CAM" => "CAM / Workprint".to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileOutcomeSummary {
    pub narrative: String,
    pub will_download: Vec<String>,
    pub will_block: Vec<String>,
    pub upgrade_story: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SimulatedReleaseVerdict {
    pub label: String,
    pub raw_title: String,
    pub quality: String,
    pub quality_label: String,
    pub size_gb: f64,
    pub accepted: bool,
    pub custom_format_score: i32,
    pub matched_formats: Vec<scorer::MatchedFormat>,
    pub rejection_reasons: Vec<String>,
    pub rank: Option<usize>,
    pub is_best_pick: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SimulationResponse {
    pub summary: ProfileOutcomeSummary,
    pub best_pick: Option<SimulatedReleaseVerdict>,
    pub releases: Vec<SimulatedReleaseVerdict>,
}

pub fn build_profile_summary(
    profile: &QualityProfile,
    formats: &[CustomFormat],
) -> ProfileOutcomeSummary {
    let allowed: Vec<&QualityTierConfig> = profile.qualities.iter().filter(|q| q.allowed).collect();
    let blocked: Vec<&QualityTierConfig> =
        profile.qualities.iter().filter(|q| !q.allowed).collect();

    let will_download: Vec<String> = allowed
        .iter()
        .map(|q| quality_display_label(&q.name))
        .collect();

    let mut will_block: Vec<String> = Vec::new();
    for key in [
        "SD",
        "HDTV-720p",
        "Remux-2160p",
        "Bluray-2160p",
        "WEBDL-2160p",
        "Bluray-1080p",
    ] {
        if blocked.iter().any(|q| q.name == key) && will_block.len() < 4 {
            will_block.push(quality_display_label(key));
        }
    }

    let mut preferred: Vec<(i32, String)> = Vec::new();
    let mut hard_blocked: Vec<(i32, String)> = Vec::new();
    if let Some(simple_cfg) = profile.simple_config.as_ref().filter(|c| c.enabled) {
        if simple_cfg.prefer_hdr {
            preferred.push((200, "HDR".to_string()));
        }
        if simple_cfg.prefer_surround {
            preferred.push((150, "Surround / Atmos".to_string()));
        }
        match simple_cfg.codec.as_str() {
            "h264" => preferred.push((150, "H.264".to_string())),
            "h265" => preferred.push((150, "H.265 / HEVC".to_string())),
            "h264_only" => {
                preferred.push((150, "H.264".to_string()));
                hard_blocked.push((-10000, "H.265 / HEVC".to_string()));
            }
            _ => {}
        }
        if simple_cfg.avoid_incompatible {
            hard_blocked.push((-10000, "AV1 & DV-only".to_string()));
        }
        if simple_cfg.block_junk {
            hard_blocked.push((-10000, "Hardcoded subs & 3D".to_string()));
        }
        if simple_cfg.block_known_bad_groups {
            hard_blocked.push((-10000, "Community bad groups".to_string()));
        }
        if !simple_cfg.avoid_groups.is_empty() {
            hard_blocked.push((-10000, format!("{} custom avoided group(s)", simple_cfg.avoid_groups.len())));
        }
        if simple_cfg.language == "english_only" {
            hard_blocked.push((-10000, "Foreign-only releases".to_string()));
        }
    } else {
        for cf in formats {
            let score = profile.format_scores.get(&cf.id).copied().unwrap_or(0);
            if score <= -5000 {
                hard_blocked.push((score, cf.name.clone()));
            } else if score > 0 {
                preferred.push((score, cf.name.clone()));
            }
        }
    }
    // Sort preferred by highest score first, and blocked by most-negative score first.
    preferred.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    hard_blocked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let hard_blocked_count = hard_blocked.len();
    for (_, name) in hard_blocked {
        if will_block.len() < 8 {
            will_block.push(name);
        }
    }
    let preferred_names: Vec<String> = preferred
        .into_iter()
        .take(3)
        .map(|(_, name)| name)
        .collect();

    let narrative = if allowed.is_empty() {
        "No qualities are currently enabled — Marquee will not download anything with this profile."
            .to_string()
    } else {
        let highest = quality_display_label(&allowed[0].name);
        let lowest = quality_display_label(&allowed[allowed.len() - 1].name);
        let range = if allowed.len() == 1 {
            highest
        } else {
            format!("{lowest} up to {highest}")
        };
        let pref = if preferred_names.is_empty() {
            String::new()
        } else {
            format!(" Top picks: {}.", preferred_names.join(" · "))
        };
        let blk = if hard_blocked_count > 0 {
            format!(
                " Blocks {hard_blocked_count} unwanted rule{}.",
                if hard_blocked_count == 1 { "" } else { "s" }
            )
        } else {
            String::new()
        };
        format!("Accepts {range}.{pref}{blk}")
    };

    let upgrade_story = if !profile.upgrade_allowed || allowed.is_empty() {
        "Downloads the first acceptable release and never upgrades.".to_string()
    } else {
        let highest = quality_display_label(&allowed[0].name);
        let entry = quality_display_label(&allowed[allowed.len() - 1].name);
        let target = allowed
            .iter()
            .find(|q| q.name.eq_ignore_ascii_case(&profile.cutoff_quality))
            .map(|q| quality_display_label(&q.name))
            .unwrap_or_else(|| highest.clone());
        if entry == target && allowed.len() > 1 && profile.effective_cutoff_format_score() > 0 {
            format!(
                "Score-driven upgrades: accepts releases up to {highest} and automatically upgrades whenever a better-matching release appears."
            )
        } else if entry == target {
            format!(
                "Grabs {target} and upgrades if a better-matching release (e.g. better audio, HDR, or trusted group) appears."
            )
        } else {
            format!(
                "Grabs {entry} as soon as it's available, then automatically upgrades up to {target} and stops once your target quality & preferred formats are met."
            )
        }
    };

    ProfileOutcomeSummary {
        narrative,
        will_download,
        will_block,
        upgrade_story,
    }
}

pub fn simulate_profile(
    profile: &QualityProfile,
    formats: &[CustomFormat],
    global_limits: &GlobalSizeLimits,
    extra_title: Option<&str>,
    extra_size_gb: Option<f64>,
    runtime_mins: i32,
) -> SimulationResponse {
    simulate_profile_with_bad_groups(
        profile,
        formats,
        global_limits,
        extra_title,
        extra_size_gb,
        runtime_mins,
        &[],
    )
}

pub fn simulate_profile_with_bad_groups(
    profile: &QualityProfile,
    formats: &[CustomFormat],
    global_limits: &GlobalSizeLimits,
    extra_title: Option<&str>,
    extra_size_gb: Option<f64>,
    runtime_mins: i32,
    community_bad_groups: &[String],
) -> SimulationResponse {
    let effective = profile.with_global_size_limits(global_limits);
    let summary = build_profile_summary(&effective, formats);

    let is_tv = profile.media_type.eq_ignore_ascii_case("tv")
        || profile.media_type.eq_ignore_ascii_case("anime");
    let effective_runtime = if is_tv && runtime_mins == 120 {
        50
    } else {
        runtime_mins.max(1)
    };

    let mut samples: Vec<(String, String, f64)> = if is_tv {
        vec![
            (
                "4K Blu-ray + DV/HDR10 + Atmos".to_string(),
                "Severance.S02E01.2160p.UHD.BluRay.DV.HDR10.TrueHD.Atmos.x265-DON".to_string(),
                9.8,
            ),
            (
                "4K WEB-DL + DV/HDR10 (Apple TV+)".to_string(),
                "Severance.S02E01.2160p.ATVP.WEB-DL.DDP5.1.Atmos.DV.HDR10.H.265-FLUX".to_string(),
                6.2,
            ),
            (
                "4K WEB-DL (Dolby Vision only, no HDR10)".to_string(),
                "Severance.S02E01.2160p.ATVP.WEB-DL.DDP5.1.DV.H.265-NTb".to_string(),
                5.9,
            ),
            (
                "1080p Blu-ray (Season Boxset)".to_string(),
                "Severance.S02E01.1080p.BluRay.DDP5.1.x264-SPARKS".to_string(),
                4.4,
            ),
            (
                "1080p WEB-DL (Apple TV+, H.264)".to_string(),
                "Severance.S02E01.1080p.ATVP.WEB-DL.DDP5.1.H.264-NTb".to_string(),
                2.8,
            ),
            (
                "1080p WEB-DL (Compact x265)".to_string(),
                "Severance.S02E01.1080p.WEB-DL.x265.10bit.AAC5.1-QxR".to_string(),
                1.4,
            ),
            (
                "1080p HDTV (Air-Night Broadcast)".to_string(),
                "Severance.S02E01.1080p.HDTV.x264-KILLERS".to_string(),
                2.1,
            ),
            (
                "720p WEB-DL (Low-Quality Group)".to_string(),
                "Severance.S02E01.720p.WEB-DL.x264-MeGusta".to_string(),
                0.7,
            ),
            (
                "720p HDTV Broadcast".to_string(),
                "Severance.S02E01.720p.HDTV.x264-SYNCOPY".to_string(),
                0.9,
            ),
        ]
    } else {
        vec![
            (
                "4K Remux + DV/HDR10 + TrueHD Atmos".to_string(),
                "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR"
                    .to_string(),
                68.5,
            ),
            (
                "4K Blu-ray + DV/HDR10 + Atmos".to_string(),
                "Dune.Part.Two.2024.2160p.UHD.BluRay.DV.HDR10.TrueHD.Atmos.x265-DON".to_string(),
                26.2,
            ),
            (
                "4K WEB-DL + DV/HDR10 (Safe Hybrid)".to_string(),
                "Dune.Part.Two.2024.2160p.MA.WEB-DL.DDP5.1.Atmos.DV.HDR10.H.265-FLUX".to_string(),
                17.8,
            ),
            (
                "4K WEB-DL (Dolby Vision only, no HDR10)".to_string(),
                "Dune.Part.Two.2024.2160p.ATVP.WEB-DL.DDP5.1.DV.H.265-NTb".to_string(),
                15.6,
            ),
            (
                "1080p Blu-ray (IMAX, Trusted Group)".to_string(),
                "Dune.Part.Two.2024.IMAX.1080p.BluRay.DDP5.1.x264-SPARKS".to_string(),
                14.5,
            ),
            (
                "1080p Blu-ray (Compact x265)".to_string(),
                "Dune.Part.Two.2024.1080p.BluRay.x265.10bit.AAC5.1-QxR".to_string(),
                4.8,
            ),
            (
                "1080p WEB-DL (Amazon, Repack)".to_string(),
                "Dune.Part.Two.2024.1080p.AMZN.WEB-DL.DDP5.1.H.264-NTb.REPACK".to_string(),
                9.2,
            ),
            (
                "1080p WEBRip (Micro-encode / YTS)".to_string(),
                "Dune.Part.Two.2024.1080p.WEBRip.x264-YTS".to_string(),
                1.6,
            ),
            (
                "720p HDTV Broadcast".to_string(),
                "Dune.Part.Two.2024.720p.HDTV.x264-KILLERS".to_string(),
                2.4,
            ),
            (
                "Telesync / Screener".to_string(),
                "Dune.Part.Two.2024.HDTS.x264-COLLECTiVE".to_string(),
                1.8,
            ),
            (
                "CAM / Workprint".to_string(),
                "Dune.Part.Two.2024.HDCAM.x264-COLLECTiVE".to_string(),
                1.3,
            ),
        ]
    };

    if let Some(custom) = extra_title.map(str::trim).filter(|s| !s.is_empty()) {
        samples.insert(
            0,
            (
                "Your Custom Release".to_string(),
                custom.to_string(),
                extra_size_gb.unwrap_or(12.0),
            ),
        );
    }

    let mut evaluated: Vec<(Option<usize>, SimulatedReleaseVerdict)> = samples
        .into_iter()
        .map(|(label, title, size_gb)| {
            let size_bytes = (size_gb * 1024.0 * 1024.0 * 1024.0) as u64;
            let eval = scorer::score_release_with_bad_groups(
                &title,
                Some(size_bytes),
                Some(effective_runtime),
                &effective,
                formats,
                community_bad_groups,
            );
            let verdict = SimulatedReleaseVerdict {
                label,
                raw_title: title,
                quality_label: quality_display_label(&eval.quality),
                quality: eval.quality,
                size_gb,
                accepted: eval.accepted,
                custom_format_score: eval.custom_format_score,
                matched_formats: eval.matched_formats,
                rejection_reasons: eval.rejection_reasons,
                rank: None,
                is_best_pick: false,
            };
            (eval.quality_rank, verdict)
        })
        .collect();

    // Sort accepted first, then higher quality tier (lower index), then higher CF score
    evaluated.sort_by(|a, b| {
        b.1.accepted
            .cmp(&a.1.accepted)
            .then_with(|| {
                a.0.unwrap_or(usize::MAX)
                    .cmp(&b.0.unwrap_or(usize::MAX))
            })
            .then_with(|| b.1.custom_format_score.cmp(&a.1.custom_format_score))
    });

    let mut releases: Vec<SimulatedReleaseVerdict> = Vec::with_capacity(evaluated.len());
    let mut accepted_rank = 0usize;
    let mut best_pick = None;

    for (_, mut v) in evaluated {
        if v.accepted {
            accepted_rank += 1;
            v.rank = Some(accepted_rank);
            if accepted_rank == 1 {
                v.is_best_pick = true;
                best_pick = Some(v.clone());
            }
        }
        releases.push(v);
    }

    SimulationResponse {
        summary,
        best_pick,
        releases,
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
            group: None,
        })
        .collect()
}

/// Map a parsed release into its canonical quality tier name (e.g. `Remux-2160p`, `WEBDL-1080p`, `SD`).
pub fn resolve_quality_name(parsed: &ParsedRelease) -> String {
    let res = parsed.resolution.as_deref().unwrap_or("");
    let src = parsed.quality_source.as_deref().unwrap_or("");

    if src.eq_ignore_ascii_case("CAM") {
        return "CAM".to_string();
    }
    if src.eq_ignore_ascii_case("Telesync") {
        return "Telesync".to_string();
    }
    if src.eq_ignore_ascii_case("DVD") {
        return "SD".to_string();
    }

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
        "telesync" | "ts" | "hdts" | "tsrip" | "telecine" | "tc" | "hdtc" | "dvdscr" | "bdscr"
        | "webscr" | "screener" | "scr" => "Telesync",
        "cam" | "hdcam" | "camrip" | "workprint" | "wp" => "CAM",
        _ => return None,
    };
    Some(mapped.to_string())
}

/// Seed sensible built-in Custom Formats, classic Quality Profiles, and Simple Lifecycle Profiles on first run.
pub async fn seed_defaults(db: &DatabaseConnection) -> Result<()> {
    let existing = quality_profiles::Entity::find().count(db).await?;
    if existing > 0 {
        return seed_simple_defaults(db).await;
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
                group: None,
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

    seed_simple_defaults(db).await
}

/// One-time idempotent seed of ready-to-use Simple Lifecycle Profiles (runs on fresh installs and upgrades).
async fn seed_simple_defaults(db: &DatabaseConnection) -> Result<()> {
    const SIMPLE_SEEDED_KEY: &str = "quality.simple_defaults_seeded";
    if crate::db::entities::settings::Entity::find_by_id(SIMPLE_SEEDED_KEY)
        .one(db)
        .await?
        .is_some()
    {
        return Ok(());
    }

    let now = Utc::now().fixed_offset();
    let make_tiers = |allowed_names: &[&str]| -> Vec<QualityTierConfig> {
        CANONICAL_QUALITIES
            .iter()
            .map(|q| QualityTierConfig {
                name: (*q).to_string(),
                allowed: allowed_names.contains(q),
                min_mb_per_min: None,
                max_mb_per_min: None,
                group: None,
            })
            .collect()
    };

    let simple_starters = vec![
        (
            "1080p Movies",
            "movies",
            "Bluray-1080p",
            make_tiers(&["Bluray-1080p", "WEBDL-1080p", "WEBRip-1080p"]),
        ),
        (
            "4K Movies",
            "movies",
            "Bluray-2160p",
            make_tiers(&["Bluray-2160p", "WEBDL-2160p", "WEBRip-2160p"]),
        ),
        (
            "Watch ASAP (Movies)",
            "movies",
            "WEBDL-1080p",
            make_tiers(&[
                "WEBDL-1080p",
                "WEBRip-1080p",
                "Bluray-720p",
                "WEBDL-720p",
                "WEBRip-720p",
                "HDTV-720p",
                "SD",
                "Telesync",
                "CAM",
            ]),
        ),
        (
            "TV Air-Night (1080p)",
            "tv",
            "WEBDL-1080p",
            make_tiers(&[
                "WEBDL-1080p",
                "WEBRip-1080p",
                "HDTV-1080p",
                "Bluray-720p",
                "WEBDL-720p",
                "WEBRip-720p",
            ]),
        ),
    ];

    for (name, media_type, cutoff, tiers) in simple_starters {
        let exists = quality_profiles::Entity::find()
            .filter(quality_profiles::Column::Name.eq(name))
            .one(db)
            .await?
            .is_some();
        if exists {
            continue;
        }
        quality_profiles::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            name: Set(name.to_string()),
            media_type: Set(media_type.to_string()),
            upgrade_allowed: Set(true),
            cutoff_quality: Set(cutoff.to_string()),
            min_format_score: Set(0),
            cutoff_format_score: Set(0),
            min_upgrade_increment: Set(1),
            qualities_json: Set(serde_json::to_string(&tiers)?),
            format_scores_json: Set("{}".to_string()),
            source: Set("simple".to_string()),
            external_id: Set(Some(format!(
                "simple:{}",
                name.to_ascii_lowercase().replace([' ', '(', ')'], "-")
            ))),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await?;
    }

    let _ = crate::db::entities::settings::ActiveModel {
        key: Set(SIMPLE_SEEDED_KEY.to_string()),
        value: Set("true".to_string()),
        encrypted: Set(false),
        updated_at: Set(now),
    }
    .insert(db)
    .await;

    Ok(())
}

/// One-time idempotent seed of Anime Simple Lifecycle profiles, triggered automatically
/// the first time a user creates an `anime` library.
pub async fn ensure_anime_simple_defaults(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<usize> {
    const ANIME_SIMPLE_SEEDED_KEY: &str = "quality.anime_simple_defaults_seeded";
    if crate::db::entities::settings::Entity::find_by_id(ANIME_SIMPLE_SEEDED_KEY)
        .one(db)
        .await?
        .is_some()
    {
        return Ok(0);
    }

    let now = Utc::now().fixed_offset();
    let allowed_names = [
        "Bluray-1080p",
        "WEBDL-1080p",
        "WEBRip-1080p",
        "Bluray-720p",
        "WEBDL-720p",
        "WEBRip-720p",
    ];
    let tiers: Vec<QualityTierConfig> = CANONICAL_QUALITIES
        .iter()
        .map(|q| QualityTierConfig {
            name: (*q).to_string(),
            allowed: allowed_names.contains(q),
            min_mb_per_min: None,
            max_mb_per_min: None,
            group: None,
        })
        .collect();
    let tiers_json = serde_json::to_string(&tiers)?;

    let mut created_count = 0usize;
    for preset in simple::anime_simple_presets() {
        let ext_id = format!("simple:anime:{}", preset.id);
        let exists = quality_profiles::Entity::find()
            .filter(
                sea_orm::Condition::any()
                    .add(quality_profiles::Column::ExternalId.eq(ext_id.clone()))
                    .add(quality_profiles::Column::Name.eq(preset.name)),
            )
            .one(db)
            .await?
            .is_some();
        if exists {
            continue;
        }

        let id = Uuid::new_v4().to_string();
        quality_profiles::ActiveModel {
            id: Set(id.clone()),
            name: Set(preset.name.to_string()),
            media_type: Set("anime".to_string()),
            upgrade_allowed: Set(true),
            cutoff_quality: Set(preset.recommended_cutoff.to_string()),
            min_format_score: Set(0),
            cutoff_format_score: Set(0),
            min_upgrade_increment: Set(1),
            qualities_json: Set(tiers_json.clone()),
            format_scores_json: Set("{}".to_string()),
            source: Set("simple".to_string()),
            external_id: Set(Some(ext_id)),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await?;

        simple::save_simple_profile_config(db, secret_key, &id, &preset.config).await?;
        created_count += 1;
    }

    let _ = crate::db::entities::settings::ActiveModel {
        key: Set(ANIME_SIMPLE_SEEDED_KEY.to_string()),
        value: Set("true".to_string()),
        encrypted: Set(false),
        updated_at: Set(now),
    }
    .insert(db)
    .await;

    Ok(created_count)
}
