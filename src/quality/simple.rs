use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use chrono::Utc;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::settings_store,
    http_client::{HttpClientFactory, reject_cloud_metadata_url},
    library::parser::ParsedRelease,
};

use super::scorer::MatchedFormat;
use super::seadex::SeaDexMatch;

pub const SETTING_SIMPLE_PROFILES: &str = "quality.simple_profiles";
pub const SETTING_BAD_GROUPS_FEED: &str = "quality.bad_groups_feed";

const TRASH_LQ_URL: &str =
    "https://raw.githubusercontent.com/TRaSH-Guides/Guides/master/docs/json/radarr/cf/lq.json";
const TRASH_BAD_DUAL_URL: &str =
    "https://raw.githubusercontent.com/TRaSH-Guides/Guides/master/docs/json/radarr/cf/bad-dual-groups.json";
const DICTIONARRY_BANNED_GROUPS_URL: &str =
    "https://raw.githubusercontent.com/Dictionarry-Hub/database/main/custom_formats/Banned%20Groups.yml";

/// Curated offline fallback seed used only before the first live community feed sync.
const FALLBACK_BAD_GROUPS: &[&str] = &[
    "YTS", "YIFY", "MeGusta", "PSA", "GalaxyRG", "Pahe", "BONE", "SYNCOPY", "aXXo", "BrRip",
    "EVO", "FGT", "ION10", "LAMA", "NAHOM", "RARBG", "STUTTERSHIT", "Tigole", "VXT", "x0r",
];

/// Plain-English profile preferences used when a QualityProfile runs in Simple Lifecycle Mode
/// (bypassing external TRaSH/Profilarr Custom Format score math).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SimpleProfileConfig {
    /// When `true`, Simple Lifecycle Mode drives scoring and ignores external CF scores.
    /// When `false`, the full TRaSH Guides / Profilarr Custom Format scoring engine runs.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// `any` | `h264` | `h265` | `h264_only`
    #[serde(default = "default_codec")]
    pub codec: String,
    /// `english_prefer` | `english_only` | `original` | `any`
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_true")]
    pub prefer_hdr: bool,
    /// Block AV1 and Dolby Vision without HDR10 fallback (prevents playback/tint issues).
    #[serde(default = "default_true")]
    pub avoid_incompatible: bool,
    #[serde(default)]
    pub prefer_surround: bool,
    #[serde(default = "default_true")]
    pub block_junk: bool,
    #[serde(default = "default_true")]
    pub block_known_bad_groups: bool,
    #[serde(default)]
    pub avoid_groups: Vec<String>,
    #[serde(default)]
    pub prefer_groups: Vec<String>,
    /// Optional curated anime preset: `"subbed_fast"` | `"dual_audio"` | `"archival_bd"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anime_preset: Option<String>,
    /// Boost SeaDex-verified Best (+3000) / Alt (+1500) releases when AniList ID is linked.
    #[serde(default)]
    pub prefer_seadex: bool,
}

fn default_true() -> bool {
    true
}

fn default_codec() -> String {
    "any".to_string()
}

fn default_language() -> String {
    "english_prefer".to_string()
}

impl Default for SimpleProfileConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            codec: default_codec(),
            language: default_language(),
            prefer_hdr: true,
            avoid_incompatible: true,
            prefer_surround: false,
            block_junk: true,
            block_known_bad_groups: true,
            avoid_groups: Vec::new(),
            prefer_groups: Vec::new(),
            anime_preset: None,
            prefer_seadex: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AnimeSimplePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub recommended_cutoff: &'static str,
    pub config: SimpleProfileConfig,
}

const TRUSTED_ANIME_WEB_GROUPS: &[&str] = &[
    "SubsPlease", "Erai-raws", "ASW", "EMBER", "VARYG", "Judas", "DKB", "Tsundere-Raws",
];

impl SimpleProfileConfig {
    /// Curated zero-config Simple Lifecycle Mode preset for anime libraries.
    pub fn for_anime_preset(preset: &str) -> Option<Self> {
        match preset.trim().to_ascii_lowercase().as_str() {
            "subbed_fast" => Some(Self {
                enabled: true,
                codec: "any".to_string(),
                language: "any".to_string(),
                prefer_hdr: false,
                avoid_incompatible: true,
                prefer_surround: false,
                block_junk: true,
                block_known_bad_groups: true,
                avoid_groups: Vec::new(),
                prefer_groups: TRUSTED_ANIME_WEB_GROUPS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                anime_preset: Some("subbed_fast".to_string()),
                prefer_seadex: false,
            }),
            "dual_audio" => Some(Self {
                enabled: true,
                codec: "any".to_string(),
                language: "any".to_string(),
                prefer_hdr: false,
                avoid_incompatible: true,
                prefer_surround: false,
                block_junk: true,
                block_known_bad_groups: true,
                avoid_groups: Vec::new(),
                prefer_groups: TRUSTED_ANIME_WEB_GROUPS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                anime_preset: Some("dual_audio".to_string()),
                prefer_seadex: true,
            }),
            "archival_bd" => Some(Self {
                enabled: true,
                codec: "any".to_string(),
                language: "any".to_string(),
                prefer_hdr: false,
                avoid_incompatible: true,
                prefer_surround: false,
                block_junk: true,
                block_known_bad_groups: true,
                avoid_groups: Vec::new(),
                prefer_groups: Vec::new(),
                anime_preset: Some("archival_bd".to_string()),
                prefer_seadex: true,
            }),
            _ => None,
        }
    }
}

pub fn anime_simple_presets() -> Vec<AnimeSimplePreset> {
    vec![
        AnimeSimplePreset {
            id: "subbed_fast",
            name: "Anime — Subbed Fast (Weekly)",
            description: "Grabs trusted weekly simulcast groups (SubsPlease, Erai-raws, EMBER, Judas) immediately on air and blocks raw/low-quality uploads.",
            recommended_cutoff: "WEBDL-1080p",
            config: SimpleProfileConfig::for_anime_preset("subbed_fast").unwrap(),
        },
        AnimeSimplePreset {
            id: "dual_audio",
            name: "Anime — Subbed → Dual Audio Upgrade",
            description: "Grabs weekly subbed releases on air day, then automatically upgrades when a Dual Audio or Blu-ray release drops (+2000 Dual Audio boost).",
            recommended_cutoff: "Bluray-1080p",
            config: SimpleProfileConfig::for_anime_preset("dual_audio").unwrap(),
        },
        AnimeSimplePreset {
            id: "archival_bd",
            name: "Anime — Archival / SeaDex Best",
            description: "Prioritizes SeaDex-verified Best Blu-ray releases (+3000), 10-bit encodes, FLAC audio, and Uncensored cuts.",
            recommended_cutoff: "Bluray-1080p",
            config: SimpleProfileConfig::for_anime_preset("archival_bd").unwrap(),
        },
    ]
}

impl SimpleProfileConfig {
    /// Default mode for a profile when no explicit `SimpleProfileConfig` has been saved yet:
    /// enables Simple Lifecycle Mode for `simple` and fresh `custom` profiles, while preserving
    /// Custom Format scoring for synced (`profilarr`/`trash`), seeded (`builtin`), or CF-scored profiles.
    pub fn for_profile(source: &str, has_format_scores: bool) -> Self {
        let use_simple = source.eq_ignore_ascii_case("simple")
            || (source.eq_ignore_ascii_case("custom") && !has_format_scores);
        Self {
            enabled: use_simple,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BadGroupsFeed {
    /// `trash` | `dictionarry` | `both` | `custom`
    #[serde(default = "default_feed_source")]
    pub source: String,
    #[serde(default)]
    pub custom_url: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub last_synced_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn default_feed_source() -> String {
    "trash".to_string()
}

impl Default for BadGroupsFeed {
    fn default() -> Self {
        Self {
            source: default_feed_source(),
            custom_url: None,
            groups: FALLBACK_BAD_GROUPS.iter().map(|s| (*s).to_string()).collect(),
            last_synced_at: None,
            last_error: None,
        }
    }
}

pub async fn load_simple_profile_configs(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<BTreeMap<String, SimpleProfileConfig>> {
    if let Some(raw) = settings_store::get_setting(db, secret_key, SETTING_SIMPLE_PROFILES).await?
        && let Ok(map) = serde_json::from_str::<BTreeMap<String, SimpleProfileConfig>>(&raw)
    {
        return Ok(map);
    }
    Ok(BTreeMap::new())
}

pub async fn save_simple_profile_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    profile_id: &str,
    cfg: &SimpleProfileConfig,
) -> Result<()> {
    let mut map = load_simple_profile_configs(db, secret_key).await?;
    map.insert(profile_id.to_string(), cfg.clone());
    let raw = serde_json::to_string(&map)?;
    settings_store::set_setting(db, secret_key, SETTING_SIMPLE_PROFILES, &raw, false).await?;
    crate::library::lifecycle::invalidate_cutoff_met_for_profile(db, profile_id).await;
    Ok(())
}

pub async fn delete_simple_profile_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    profile_id: &str,
) -> Result<()> {
    let mut map = load_simple_profile_configs(db, secret_key).await?;
    if map.remove(profile_id).is_some() {
        let raw = serde_json::to_string(&map)?;
        settings_store::set_setting(db, secret_key, SETTING_SIMPLE_PROFILES, &raw, false).await?;
    }
    Ok(())
}

pub async fn load_bad_groups_feed(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<BadGroupsFeed> {
    if let Some(raw) = settings_store::get_setting(db, secret_key, SETTING_BAD_GROUPS_FEED).await?
        && let Ok(mut feed) = serde_json::from_str::<BadGroupsFeed>(&raw)
    {
        if feed.groups.is_empty() {
            feed.groups = FALLBACK_BAD_GROUPS.iter().map(|s| (*s).to_string()).collect();
        }
        return Ok(feed);
    }
    Ok(BadGroupsFeed::default())
}

pub async fn save_bad_groups_feed(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    feed: &BadGroupsFeed,
) -> Result<()> {
    let raw = serde_json::to_string(feed)?;
    settings_store::set_setting(db, secret_key, SETTING_BAD_GROUPS_FEED, &raw, false).await?;
    crate::library::lifecycle::invalidate_all_cutoff_met(db).await;
    Ok(())
}

/// Extract clean release group names from TRaSH Guides JSON (`specifications[].name` / `fields.value`).
fn extract_groups_from_trash_json(body: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut out = BTreeSet::new();
    if let Some(specs) = val.get("specifications").and_then(|v| v.as_array()) {
        for spec in specs {
            let impl_name = spec
                .get("implementation")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !impl_name.eq_ignore_ascii_case("ReleaseGroupSpecification") {
                continue;
            }
            if let Some(name) = spec.get("name").and_then(|v| v.as_str()) {
                let clean = name.trim();
                if !clean.is_empty() && clean.len() <= 40 && !clean.contains(' ') {
                    out.insert(clean.to_string());
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Extract clean release group names from Dictionarry / Profilarr YAML (`conditions[].name`).
fn extract_groups_from_dictionarry_yaml(body: &str) -> Vec<String> {
    let Ok(val) = serde_yaml::from_str::<serde_yaml::Value>(body) else {
        return Vec::new();
    };
    let mut out = BTreeSet::new();
    if let Some(conds) = val.get("conditions").and_then(|v| v.as_sequence()) {
        for cond in conds {
            let ctype = cond
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !ctype.eq_ignore_ascii_case("release_group") {
                continue;
            }
            if let Some(name) = cond.get("name").and_then(|v| v.as_str()) {
                let clean = name.trim();
                if !clean.is_empty() && clean.len() <= 40 && !clean.contains(' ') {
                    out.insert(clean.to_string());
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Parse custom URL body as either JSON string array or newline/comma-separated plain text.
fn extract_groups_from_custom_body(body: &str) -> Vec<String> {
    if let Ok(arr) = serde_json::from_str::<Vec<String>>(body) {
        return arr
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.len() <= 40)
            .collect();
    }
    let mut out = BTreeSet::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        for part in trimmed.split(',') {
            let clean = part.trim();
            if !clean.is_empty() && clean.len() <= 40 && !clean.contains(' ') {
                out.insert(clean.to_string());
            }
        }
    }
    out.into_iter().collect()
}

/// Fetch fresh community bad release groups from the configured upstream source.
pub async fn refresh_bad_groups_feed(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
) -> Result<BadGroupsFeed> {
    let mut feed = load_bad_groups_feed(db, secret_key).await?;
    let client = http
        .default_client()
        .context("Failed to build HTTP client for bad-groups sync")?;

    let mut collected = BTreeSet::new();
    let mut fetch_errors = Vec::new();

    let source = feed.source.to_ascii_lowercase();
    if source == "trash" || source == "both" {
        for url in [TRASH_LQ_URL, TRASH_BAD_DUAL_URL] {
            match client.get(url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(text) = resp.text().await {
                        for g in extract_groups_from_trash_json(&text) {
                            collected.insert(g);
                        }
                    }
                }
                Ok(resp) => fetch_errors.push(format!("TRaSH returned HTTP {}", resp.status())),
                Err(e) => fetch_errors.push(format!("TRaSH fetch failed: {}", e.without_url())),
            }
        }
    }

    if source == "dictionarry" || source == "both" {
        match client.get(DICTIONARRY_BANNED_GROUPS_URL).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(text) = resp.text().await {
                    for g in extract_groups_from_dictionarry_yaml(&text) {
                        collected.insert(g);
                    }
                }
            }
            Ok(resp) => fetch_errors.push(format!("Dictionarry returned HTTP {}", resp.status())),
            Err(e) => fetch_errors.push(format!("Dictionarry fetch failed: {}", e.without_url())),
        }
    }

    if source == "custom" {
        if let Some(url) = feed.custom_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            reject_cloud_metadata_url(url)?;
            match client.get(url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(text) = resp.text().await {
                        for g in extract_groups_from_custom_body(&text) {
                            collected.insert(g);
                        }
                    }
                }
                Ok(resp) => fetch_errors.push(format!("Custom URL returned HTTP {}", resp.status())),
                Err(e) => fetch_errors.push(format!("Custom URL fetch failed: {}", e.without_url())),
            }
        } else {
            fetch_errors.push("No custom URL configured".to_string());
        }
    }

    if !collected.is_empty() {
        feed.groups = collected.into_iter().collect();
        feed.last_synced_at = Some(Utc::now().to_rfc3339());
        feed.last_error = if fetch_errors.is_empty() {
            None
        } else {
            Some(fetch_errors.join("; "))
        };
    } else if !fetch_errors.is_empty() {
        feed.last_error = Some(fetch_errors.join("; "));
    }

    save_bad_groups_feed(db, secret_key, &feed).await?;
    Ok(feed)
}

/// Evaluate plain-English Simple Lifecycle Mode rules against a parsed release.
pub fn evaluate_simple_rules(
    raw_title: &str,
    parsed: &ParsedRelease,
    cfg: &SimpleProfileConfig,
    community_bad_groups: &[String],
    original_language: Option<&str>,
    seadex_match: Option<&SeaDexMatch>,
) -> (i32, Vec<MatchedFormat>, Vec<String>) {
    let mut score = 0i32;
    let mut matched = Vec::new();
    let mut rejections = Vec::new();
    let upper = raw_title.to_ascii_uppercase();

    // 1. Video codec preference
    let codec = parsed
        .video_codec
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_h264 = codec.contains("264") || codec.contains("avc");
    let is_h265 = codec.contains("265") || codec.contains("hevc");
    let is_av1 = codec.contains("av1") || upper.contains(".AV1.") || upper.contains(" AV1 ");

    match cfg.codec.to_ascii_lowercase().as_str() {
        "h264_only" => {
            if is_h265 {
                rejections.push("Blocked: H.264 only (release is H.265/HEVC)".to_string());
            } else if is_h264 {
                score += 150;
                matched.push(MatchedFormat {
                    id: "simple:h264".to_string(),
                    name: "H.264".to_string(),
                    score: 150,
                });
            }
        }
        "h264" => {
            if is_h264 {
                score += 150;
                matched.push(MatchedFormat {
                    id: "simple:h264".to_string(),
                    name: "Prefer H.264".to_string(),
                    score: 150,
                });
            }
        }
        "h265" if is_h265 => {
            score += 150;
            matched.push(MatchedFormat {
                id: "simple:h265".to_string(),
                name: "Prefer H.265 / HEVC".to_string(),
                score: 150,
            });
        }
        _ => {}
    }

    // 2. Playback compatibility (AV1 & DV-only without HDR10 fallback)
    if cfg.avoid_incompatible {
        if is_av1 {
            rejections.push("Blocked: AV1 codec (compatibility protection)".to_string());
        }
        let hdr = parsed.hdr_format.as_deref().unwrap_or("").to_ascii_lowercase();
        let is_dv_only = (hdr.contains("dolby") || hdr == "dv") && !hdr.contains("hdr10");
        if is_dv_only {
            rejections.push(
                "Blocked: Dolby Vision without HDR10 fallback (compatibility protection)"
                    .to_string(),
            );
        }
    }

    // 3. HDR preference
    if cfg.prefer_hdr
        && let Some(hdr) = parsed.hdr_format.as_deref()
        && !hdr.trim().is_empty()
    {
        score += 200;
        matched.push(MatchedFormat {
            id: "simple:hdr".to_string(),
            name: hdr.to_string(),
            score: 200,
        });
    }

    // 4. Surround / Atmos preference
    if cfg.prefer_surround
        && let Some(audio) = parsed.audio_codec.as_deref()
    {
        let a_low = audio.to_ascii_lowercase();
        if a_low.contains("atmos")
            || a_low.contains("truehd")
            || a_low.contains("dts-hd")
            || a_low.contains("ddp")
            || a_low.contains("eac3")
        {
            score += 150;
            matched.push(MatchedFormat {
                id: "simple:surround".to_string(),
                name: audio.to_string(),
                score: 150,
            });
        }
    }

    // 5. Junk / hardcoded subs / 3D / raw disc images
    if cfg.block_junk {
        let junk_tokens = [
            ".HC.", " KORSUB", ".KORSUB.", ".3D.", " 3D ", "HSBS", "H-SBS", "BR-DISK", "BRDISK",
            ".BDMV", " BDMV", ".BD25", ".BD50", ".ISO", " DVD-R", ".DVDR.",
        ];
        if junk_tokens.iter().any(|tok| upper.contains(tok)) {
            rejections.push(
                "Blocked: Hardcoded subtitles, 3D, or raw disc image (BR-DISK/ISO)".to_string(),
            );
        }
    }

    // 6. Language preference
    let has_english = parsed
        .languages
        .iter()
        .any(|l| matches!(l.to_ascii_lowercase().as_str(), "english" | "multi" | "dual" | "dual-audio"));
    let has_foreign = parsed
        .languages
        .iter()
        .any(|l| !matches!(l.to_ascii_lowercase().as_str(), "english" | "multi" | "dual" | "dual-audio"));
    let has_dual_or_multi = upper.contains("DUAL") || upper.contains("MULTI");

    match cfg.language.to_ascii_lowercase().as_str() {
        "english_only" => {
            if has_foreign && !has_english {
                rejections.push(format!(
                    "Blocked: Non-English release ({})",
                    parsed.languages.join(", ")
                ));
            }
        }
        "english_prefer" => {
            if has_english || !has_foreign {
                score += 100;
            }
        }
        "original" => {
            if has_dual_or_multi {
                score += 150;
                matched.push(MatchedFormat {
                    id: "simple:dual".to_string(),
                    name: "Dual / Multi Audio".to_string(),
                    score: 150,
                });
            } else if let Some(orig) = original_language
                .and_then(super::scorer::normalize_language_code_or_name)
                && parsed
                    .languages
                    .iter()
                    .any(|l| l.eq_ignore_ascii_case(orig))
            {
                score += 150;
                matched.push(MatchedFormat {
                    id: "simple:original_lang".to_string(),
                    name: format!("Original Language ({orig})"),
                    score: 150,
                });
            }
        }
        _ => {}
    }

    // 7. Release Groups (Preferred overrides community bad-group block;
    // community bad-group blocklist applies to retail tiers SD-4K only so opt-in
    // CAM / Workprint / Telesync / Screener releases are not silently blocked).
    let is_pre_retail = parsed.quality_source.as_deref().is_some_and(|s| {
        s.eq_ignore_ascii_case("CAM") || s.eq_ignore_ascii_case("Telesync")
    });
    if let Some(group) = parsed.release_group.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let is_preferred = cfg
            .prefer_groups
            .iter()
            .any(|g| g.trim().eq_ignore_ascii_case(group));
        let is_explicit_avoid = cfg
            .avoid_groups
            .iter()
            .any(|g| g.trim().eq_ignore_ascii_case(group));
        let is_community_bad = !is_pre_retail
            && cfg.block_known_bad_groups
            && community_bad_groups
                .iter()
                .any(|g| g.trim().eq_ignore_ascii_case(group));

        if is_explicit_avoid {
            rejections.push(format!("Blocked release group: {group}"));
        } else if is_preferred {
            score += 300;
            matched.push(MatchedFormat {
                id: format!("simple:group:{group}"),
                name: format!("Favorite Group ({group})"),
                score: 300,
            });
        } else if is_community_bad {
            rejections.push(format!(
                "Blocked low-quality release group ({group})"
            ));
        }
    }

    // 8. Anime Simple Lifecycle Presets & Native SeaDex Scoring
    if let Some(preset) = cfg.anime_preset.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let has_raw_token = upper
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| tok == "RAW" || tok == "NOSUB");
        let is_raw_only = (has_raw_token || upper.contains("NO SUB"))
            && !upper.contains("ERAI-RAWS")
            && !upper.contains("TSUNDERE-RAWS")
            && !upper.contains("OHYS-RAWS");
        if is_raw_only {
            rejections.push("Blocked: Raw anime release without subtitles".to_string());
        }

        match preset.to_ascii_lowercase().as_str() {
            "subbed_fast" => {
                if parsed.bit_depth == Some(10) {
                    score += 100;
                    matched.push(MatchedFormat {
                        id: "simple:anime_10bit".to_string(),
                        name: "10-bit".to_string(),
                        score: 100,
                    });
                }
            }
            "dual_audio" => {
                if parsed.dual_audio {
                    score += 2000;
                    matched.push(MatchedFormat {
                        id: "simple:anime_dual_audio".to_string(),
                        name: "Anime Dual Audio".to_string(),
                        score: 2000,
                    });
                }
                if parsed.uncensored {
                    score += 150;
                    matched.push(MatchedFormat {
                        id: "simple:anime_uncensored".to_string(),
                        name: "Uncensored".to_string(),
                        score: 150,
                    });
                }
                if parsed.bit_depth == Some(10) {
                    score += 100;
                    matched.push(MatchedFormat {
                        id: "simple:anime_10bit".to_string(),
                        name: "10-bit".to_string(),
                        score: 100,
                    });
                }
            }
            "archival_bd" => {
                if parsed.bit_depth == Some(10) {
                    score += 250;
                    matched.push(MatchedFormat {
                        id: "simple:anime_10bit".to_string(),
                        name: "10-bit".to_string(),
                        score: 250,
                    });
                }
                if parsed.uncensored {
                    score += 200;
                    matched.push(MatchedFormat {
                        id: "simple:anime_uncensored".to_string(),
                        name: "Uncensored".to_string(),
                        score: 200,
                    });
                }
                if parsed.dual_audio {
                    score += 200;
                    matched.push(MatchedFormat {
                        id: "simple:anime_dual_audio".to_string(),
                        name: "Anime Dual Audio".to_string(),
                        score: 200,
                    });
                }
                if parsed
                    .audio_codec
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case("FLAC"))
                {
                    score += 150;
                    matched.push(MatchedFormat {
                        id: "simple:anime_flac".to_string(),
                        name: "FLAC Audio".to_string(),
                        score: 150,
                    });
                }
            }
            _ => {}
        }
    }

    let boost_seadex = cfg.prefer_seadex
        || cfg
            .anime_preset
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case("archival_bd"));
    if boost_seadex && let Some(sd) = seadex_match {
        if sd.is_best {
            score += 3000;
            matched.push(MatchedFormat {
                id: "simple:seadex_best".to_string(),
                name: "SeaDex Best".to_string(),
                score: 3000,
            });
        } else {
            score += 1500;
            matched.push(MatchedFormat {
                id: "simple:seadex_alt".to_string(),
                name: "SeaDex Alt".to_string(),
                score: 1500,
            });
        }
    }

    (score, matched, rejections)
}
