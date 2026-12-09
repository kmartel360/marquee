use std::collections::{HashMap, HashSet};

use anyhow::Result;
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QuerySelect, Set,
    TransactionTrait, sea_query::Expr,
};

use crate::{
    crypto::SecretKey,
    db::entities::{
        custom_formats, episodes, libraries, media_files, media_items, quality_profiles,
        version_target_episodes, version_targets,
    },
    library::{
        MediaType,
        media_management::load_config as load_media_management_config,
        mediainfo::ProbedMediaInfo,
        naming::{NamingContext, render_movie_folder, render_series_folder},
    },
    quality::CANONICAL_QUALITIES,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VirtualLibraryRules {
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub hdr_format: Option<String>,
    #[serde(default)]
    pub quality_profile_id: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub content_rating: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub library_ids: Vec<String>,
}

pub fn language_aliases(code: &str) -> Vec<&'static str> {
    match code.trim().to_ascii_lowercase().as_str() {
        "en" | "eng" | "english" => vec!["en", "eng", "english"],
        "es" | "spa" | "spanish" => vec!["es", "spa", "spanish"],
        "ja" | "jpn" | "japanese" => vec!["ja", "jpn", "japanese"],
        "ko" | "kor" | "korean" => vec!["ko", "kor", "korean"],
        "fr" | "fra" | "fre" | "french" => vec!["fr", "fra", "fre", "french"],
        "de" | "deu" | "ger" | "german" => vec!["de", "deu", "ger", "german"],
        "it" | "ita" | "italian" => vec!["it", "ita", "italian"],
        "pt" | "por" | "portuguese" => vec!["pt", "por", "portuguese"],
        "zh" | "zho" | "chi" | "chinese" => vec!["zh", "zho", "chi", "chinese"],
        "hi" | "hin" | "hindi" => vec!["hi", "hin", "hindi"],
        "ru" | "rus" | "russian" => vec!["ru", "rus", "russian"],
        _ => Vec::new(),
    }
}

pub fn extract_audio_languages(media_info_json: Option<&str>) -> Vec<String> {
    media_info_json
        .and_then(|raw| serde_json::from_str::<ProbedMediaInfo>(raw).ok())
        .map(|p| p.audio_languages)
        .unwrap_or_default()
}

pub const VALID_MIN_AVAILABILITY: &[&str] = &["announced", "in_cinemas", "released"];
pub const VALID_MONITOR_PRESETS: &[&str] = &[
    "all",
    "future",
    "missing",
    "existing",
    "first_season",
    "latest_season",
    "pilot",
    "none",
];
pub const VALID_SERIES_TYPES: &[&str] = &["standard", "daily", "anime"];

pub fn normalize_min_availability(raw: Option<&str>, fallback: &str) -> String {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some(v) if VALID_MIN_AVAILABILITY.contains(&v) => v.to_string(),
        _ => fallback.to_string(),
    }
}

pub fn normalize_monitor_preset(raw: Option<&str>, fallback: &str) -> String {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some(v) if VALID_MONITOR_PRESETS.contains(&v) => v.to_string(),
        _ => fallback.to_string(),
    }
}

pub fn normalize_series_type(raw: Option<&str>, media_type: MediaType) -> String {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some(v) if VALID_SERIES_TYPES.contains(&v) => v.to_string(),
        _ => {
            if media_type == MediaType::Anime {
                "anime".to_string()
            } else {
                "standard".to_string()
            }
        }
    }
}

pub fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in tags {
        let t = raw.trim().to_ascii_lowercase();
        if !t.is_empty() && t.len() <= 48 && seen.insert(t.clone()) {
            out.push(t);
        }
    }
    out
}

pub fn parse_tags_json(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

/// Resolve the Quality Profile ID for a version target using strict fallback order:
/// 1. Explicit profile ID (if present and valid in DB)
/// 2. Library's `default_quality_profile_id` (if present and valid in DB)
/// 3. `None` (no silent fallback to legacy `default_tier`)
pub async fn resolve_quality_profile_id(
    db: &DatabaseConnection,
    explicit_profile_id: Option<&str>,
    library: &libraries::Model,
) -> Result<Option<String>> {
    let all_profiles = quality_profiles::Entity::find().all(db).await?;
    if all_profiles.is_empty() {
        return Ok(None);
    }

    if let Some(pid) = explicit_profile_id.map(str::trim).filter(|s| !s.is_empty())
        && all_profiles.iter().any(|p| p.id == pid)
    {
        return Ok(Some(pid.to_string()));
    }

    if let Some(lib_pid) = library
        .default_quality_profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && all_profiles.iter().any(|p| p.id == lib_pid)
    {
        return Ok(Some(lib_pid.to_string()));
    }

    Ok(None)
}

/// Choose the best matching Quality Profile ID for a given media type + tier label.
pub fn pick_profile_for_tier(
    profiles: &[quality_profiles::Model],
    media_type: &str,
    tier: &str,
) -> Option<String> {
    if profiles.is_empty() {
        return None;
    }

    let tier_l = tier.trim().to_ascii_lowercase();
    let is_compatible = |p: &&quality_profiles::Model| {
        p.media_type == "any" || p.media_type.eq_ignore_ascii_case(media_type)
    };

    let compatible: Vec<&quality_profiles::Model> = profiles.iter().filter(is_compatible).collect();
    let pool: Vec<&quality_profiles::Model> = if compatible.is_empty() {
        profiles.iter().collect()
    } else {
        compatible
    };

    // Exact or strong tier match
    if tier_l.contains("remux")
        && (tier_l.contains("4k") || tier_l.contains("2160"))
        && let Some(p) = pool
            .iter()
            .find(|p| p.name.to_ascii_lowercase().contains("remux") && p.name.contains("2160"))
    {
        return Some(p.id.clone());
    }
    if (tier_l.contains("4k") || tier_l.contains("2160") || tier_l.contains("uhd"))
        && let Some(p) = pool.iter().find(|p| {
            let n = p.name.to_ascii_lowercase();
            n.contains("4k") || n.contains("2160") || n.contains("ultra-hd") || n.contains("uhd")
        })
    {
        return Some(p.id.clone());
    }
    if tier_l.contains("1080") {
        if let Some(p) = pool
            .iter()
            .find(|p| p.name.to_ascii_lowercase().contains("hd-1080p"))
        {
            return Some(p.id.clone());
        }
        if let Some(p) = pool.iter().find(|p| p.name.contains("1080")) {
            return Some(p.id.clone());
        }
    }

    // Default to HD-1080p if present, else first compatible profile
    pool.iter()
        .find(|p| p.name.eq_ignore_ascii_case("HD-1080p"))
        .or_else(|| pool.first())
        .map(|p| p.id.clone())
}

/// Render a sanitized target folder path inside `root_path` using the configured naming template.
pub async fn render_target_folder_path(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    root_path: &str,
    item: &media_items::Model,
    edition: Option<&str>,
) -> String {
    let config = load_media_management_config(db, secret_key)
        .await
        .unwrap_or_default();
    let ctx = NamingContext {
        title: item.title.clone(),
        year: item.year,
        tmdb_id: item.tmdb_id,
        tvdb_id: item.tvdb_id,
        imdb_id: item.imdb_id.clone(),
        edition: edition.map(str::to_string),
        ..Default::default()
    };

    let folder_name = if item.media_type == "movies" {
        render_movie_folder(&config, &ctx)
    } else {
        render_series_folder(&config, &ctx)
    };

    let root = root_path.trim_end_matches(['/', '\\']);
    let sep = if root.contains('\\') && !root.contains('/') {
        '\\'
    } else {
        '/'
    };
    format!("{root}{sep}{folder_name}")
}

/// Initialize or re-apply a TV/Anime `monitor_preset` to `version_target_episodes`,
/// overwriting existing per-episode monitoring values.
/// Specials (`season_number == 0`) default to unmonitored unless already explicitly monitored.
pub async fn apply_monitor_preset_to_target(
    db: &DatabaseConnection,
    media_item_id: &str,
    version_target_id: &str,
    preset: &str,
) -> Result<()> {
    apply_monitor_preset_inner(db, media_item_id, version_target_id, preset, false).await
}

/// Initialize monitoring rows ONLY for newly discovered episodes on a target,
/// preserving any existing user per-season/per-episode monitoring overrides.
pub async fn init_new_episodes_for_target(
    db: &DatabaseConnection,
    media_item_id: &str,
    version_target_id: &str,
    preset: &str,
) -> Result<()> {
    apply_monitor_preset_inner(db, media_item_id, version_target_id, preset, true).await
}

async fn apply_monitor_preset_inner(
    db: &DatabaseConnection,
    media_item_id: &str,
    version_target_id: &str,
    preset: &str,
    preserve_existing: bool,
) -> Result<()> {
    let ep_rows = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(media_item_id))
        .all(db)
        .await?;

    if ep_rows.is_empty() {
        return Ok(());
    }

    let owned_ep_ids: HashSet<String> = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(version_target_id))
        .all(db)
        .await?
        .into_iter()
        .filter_map(|f| f.episode_id)
        .collect();

    let existing_map: HashMap<String, version_target_episodes::Model> =
        version_target_episodes::Entity::find()
            .filter(version_target_episodes::Column::VersionTargetId.eq(version_target_id))
            .all(db)
            .await?
            .into_iter()
            .map(|r| (r.episode_id.clone(), r))
            .collect();

    let today = Utc::now().format("%Y-%m-%d").to_string();
    let max_season = ep_rows
        .iter()
        .filter(|e| e.season_number > 0)
        .map(|e| e.season_number)
        .max()
        .unwrap_or(1);

    for ep in ep_rows {
        if preserve_existing && existing_map.contains_key(&ep.id) {
            continue;
        }
        let monitored = if ep.season_number == 0 {
            // Specials default to unmonitored unless preset is explicitly "none" (false)
            // or already explicitly set by user.
            if preset == "none" {
                false
            } else {
                existing_map
                    .get(&ep.id)
                    .map(|r| r.monitored)
                    .unwrap_or(false)
            }
        } else {
            let has_file = owned_ep_ids.contains(&ep.id);
            let is_future = match ep.air_date.as_deref() {
                Some(d) if !d.is_empty() => d > today.as_str(),
                _ => true,
            };

            match preset {
                "all" => true,
                "future" => is_future,
                "missing" => !has_file,
                "existing" => has_file,
                "first_season" => ep.season_number == 1,
                "latest_season" => ep.season_number == max_season,
                "pilot" => ep.season_number == 1 && ep.episode_number == 1,
                "none" => false,
                _ => true,
            }
        };

        if let Some(existing) = existing_map.get(&ep.id) {
            if existing.monitored != monitored {
                let mut active: version_target_episodes::ActiveModel = existing.clone().into();
                active.monitored = Set(monitored);
                active.update(db).await?;
            }
        } else {
            // Use atomic upsert so concurrent background TV episode sync cannot trigger a unique conflict.
            version_target_episodes::Entity::insert(version_target_episodes::ActiveModel {
                version_target_id: Set(version_target_id.to_string()),
                episode_id: Set(ep.id.clone()),
                monitored: Set(monitored),
            })
            .on_conflict(
                sea_orm::sea_query::OnConflict::columns([
                    version_target_episodes::Column::VersionTargetId,
                    version_target_episodes::Column::EpisodeId,
                ])
                .update_column(version_target_episodes::Column::Monitored)
                .to_owned(),
            )
            .exec(db)
            .await?;
        }
    }

    Ok(())
}

/// Derive a canonical quality tier name (matching `CANONICAL_QUALITIES`) from resolution + source.
pub fn derive_quality_tier(resolution: Option<&str>, source: Option<&str>) -> Option<String> {
    let res = resolution.map(str::to_ascii_lowercase);
    let src = source.map(str::to_ascii_lowercase);

    let tier = match (src.as_deref(), res.as_deref()) {
        (Some("remux"), Some("2160p")) => "Remux-2160p",
        (Some("bluray"), Some("2160p")) => "Bluray-2160p",
        (Some("web-dl") | Some("webdl"), Some("2160p")) => "WEBDL-2160p",
        (Some("webrip"), Some("2160p")) => "WEBRip-2160p",
        (Some("remux"), Some("1080p")) => "Remux-1080p",
        (Some("bluray"), Some("1080p")) => "Bluray-1080p",
        (Some("web-dl") | Some("webdl"), Some("1080p")) => "WEBDL-1080p",
        (Some("webrip"), Some("1080p")) => "WEBRip-1080p",
        (Some("hdtv"), Some("1080p")) => "HDTV-1080p",
        (Some("bluray"), Some("720p")) => "Bluray-720p",
        (Some("web-dl") | Some("webdl"), Some("720p")) => "WEBDL-720p",
        (Some("webrip"), Some("720p")) => "WEBRip-720p",
        (Some("hdtv"), Some("720p")) => "HDTV-720p",
        (_, Some("2160p")) => "WEBDL-2160p",
        (_, Some("1080p")) => "WEBDL-1080p",
        (_, Some("720p")) => "WEBDL-720p",
        (_, Some("480p") | Some("576p") | Some("sd")) => "SD",
        _ => return None,
    };

    Some(tier.to_string())
}

/// Evaluate whether a version target's files meet its quality profile cutoff
/// (group-aware quality tier check). Prefer `compute_target_cutoff_met_with_formats`
/// when Custom Formats / Simple Profile rules are available so `cutoff_format_score`
/// is enforced consistently with RSS Sync and Missing/Upgrade Sweep.
pub fn compute_target_cutoff_met(
    profile: Option<&quality_profiles::Model>,
    files: &[media_files::Model],
) -> bool {
    if files.is_empty() {
        return false;
    }
    let Some(profile) = profile else {
        return true;
    };
    if !profile.upgrade_allowed {
        return true;
    }

    let custom_tiers: Vec<crate::quality::QualityTierConfig> =
        serde_json::from_str(&profile.qualities_json).unwrap_or_default();
    let tier_rank = |name: &str| -> usize {
        crate::quality::effective_quality_rank(&custom_tiers, name)
            .unwrap_or_else(|| quality_rank(name))
    };

    let cutoff_rank = tier_rank(&profile.cutoff_quality);
    files.iter().all(|f| {
        let tier = f
            .quality_tier
            .clone()
            .or_else(|| derive_quality_tier(f.resolution.as_deref(), f.quality_source.as_deref()));
        let Some(t) = tier else {
            return false;
        };
        tier_rank(&t) <= cutoff_rank
    })
}

/// Evaluate whether a version target's files meet BOTH the quality cutoff (group-aware)
/// AND `cutoff_format_score` under the given `QualityProfile` (Simple or Custom Format mode).
pub fn compute_target_cutoff_met_with_formats(
    profile: Option<&crate::quality::QualityProfile>,
    files: &[media_files::Model],
    formats: &[crate::quality::CustomFormat],
    community_bad_groups: &[String],
    original_language: Option<&str>,
    runtime_mins: Option<i32>,
) -> bool {
    if files.is_empty() {
        return false;
    }
    let Some(profile) = profile else {
        return true;
    };
    if !profile.upgrade_allowed {
        return true;
    }

    let cutoff_rank = crate::quality::effective_quality_rank(&profile.qualities, &profile.cutoff_quality)
        .unwrap_or_else(|| quality_rank(&profile.cutoff_quality));

    files.iter().all(|f| {
        let fname = f.original_filename.as_deref().unwrap_or(&f.relative_path);
        let ctx = crate::quality::scorer::ScoreContext {
            size_bytes: Some(f.size_bytes.max(0) as u64),
            runtime_mins,
            indexer_flags: &[],
            original_language,
            community_bad_groups,
            seadex_match: None,
        };
        let eval = crate::quality::scorer::score_release_with_context(fname, profile, formats, &ctx);

        let cur_rank = eval.quality_rank.unwrap_or_else(|| {
            f.quality_tier
                .clone()
                .or_else(|| derive_quality_tier(f.resolution.as_deref(), f.quality_source.as_deref()))
                .map(|t| {
                    crate::quality::effective_quality_rank(&profile.qualities, &t)
                        .unwrap_or_else(|| quality_rank(&t))
                })
                .unwrap_or(usize::MAX)
        });

        let meets_quality = cur_rank <= cutoff_rank;
        let meets_cf = eval.custom_format_score >= profile.effective_cutoff_format_score();
        meets_quality && meets_cf
    })
}

/// Clear persisted `cutoff_met` across all version targets (e.g. after custom format or
/// bad-groups changes) and invalidate the in-memory browse and dashboard caches.
pub async fn invalidate_all_cutoff_met(db: &DatabaseConnection) {
    if let Err(err) = version_targets::Entity::update_many()
        .col_expr(
            version_targets::Column::CutoffMet,
            Expr::value(Option::<bool>::None),
        )
        .exec(db)
        .await
    {
        tracing::warn!(error = %err, "failed to invalidate version_targets.cutoff_met");
    }
    crate::routes::library_browse::invalidate_browse_cache();
    crate::routes::system::invalidate_dashboard_cache();
}

/// Clear persisted `cutoff_met` for targets assigned to a specific quality profile.
pub async fn invalidate_cutoff_met_for_profile(db: &DatabaseConnection, profile_id: &str) {
    if let Err(err) = version_targets::Entity::update_many()
        .col_expr(
            version_targets::Column::CutoffMet,
            Expr::value(Option::<bool>::None),
        )
        .filter(version_targets::Column::QualityProfileId.eq(profile_id))
        .exec(db)
        .await
    {
        tracing::warn!(
            profile_id = %profile_id,
            error = %err,
            "failed to invalidate version_targets.cutoff_met for profile"
        );
    }
    crate::routes::library_browse::invalidate_browse_cache();
    crate::routes::system::invalidate_dashboard_cache();
}

/// Clear persisted `cutoff_met` for all targets in a library (e.g. after a library scan).
pub async fn invalidate_cutoff_met_for_library(db: &DatabaseConnection, library_id: &str) {
    if let Err(err) = version_targets::Entity::update_many()
        .col_expr(
            version_targets::Column::CutoffMet,
            Expr::value(Option::<bool>::None),
        )
        .filter(version_targets::Column::LibraryId.eq(library_id))
        .exec(db)
        .await
    {
        tracing::warn!(
            library_id = %library_id,
            error = %err,
            "failed to invalidate version_targets.cutoff_met for library"
        );
    }
    crate::routes::library_browse::invalidate_browse_cache();
    crate::routes::system::invalidate_dashboard_cache();
}

/// Clear persisted `cutoff_met` for a specific set of version target IDs.
pub async fn invalidate_cutoff_met_for_targets(db: &DatabaseConnection, target_ids: &[String]) {
    if target_ids.is_empty() {
        return;
    }
    for chunk in target_ids.chunks(500) {
        if let Err(err) = version_targets::Entity::update_many()
            .col_expr(
                version_targets::Column::CutoffMet,
                Expr::value(Option::<bool>::None),
            )
            .filter(version_targets::Column::Id.is_in(chunk.iter().cloned()))
            .exec(db)
            .await
        {
            tracing::warn!(
                error = %err,
                "failed to invalidate version_targets.cutoff_met for targets"
            );
        }
    }
    crate::routes::library_browse::invalidate_browse_cache();
    crate::routes::system::invalidate_dashboard_cache();
}

/// Lazily backfill any `version_targets` rows whose `cutoff_met` column is `NULL`.
///
/// When all rows are already populated, this executes a single `LIMIT 1` query and
/// returns `Ok(0)` immediately without loading profiles, custom formats, or media files.
pub async fn ensure_cutoff_met_populated(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<usize> {
    let has_pending = version_targets::Entity::find()
        .filter(version_targets::Column::CutoffMet.is_null())
        .limit(1)
        .one(db)
        .await?
        .is_some();
    if !has_pending {
        return Ok(0);
    }

    let pending_targets = version_targets::Entity::find()
        .filter(version_targets::Column::CutoffMet.is_null())
        .all(db)
        .await?;
    if pending_targets.is_empty() {
        return Ok(0);
    }

    let item_ids: Vec<String> = pending_targets
        .iter()
        .map(|t| t.media_item_id.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let target_ids: Vec<String> = pending_targets.iter().map(|t| t.id.clone()).collect();

    let mut items_by_id: HashMap<String, media_items::Model> =
        HashMap::with_capacity(item_ids.len());
    for chunk in item_ids.chunks(500) {
        for item in media_items::Entity::find()
            .filter(media_items::Column::Id.is_in(chunk.iter().cloned()))
            .all(db)
            .await?
        {
            items_by_id.insert(item.id.clone(), item);
        }
    }

    let mut files_by_target: HashMap<String, Vec<media_files::Model>> = HashMap::new();
    for chunk in target_ids.chunks(500) {
        for f in media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(chunk.iter().cloned()))
            .all(db)
            .await?
        {
            files_by_target
                .entry(f.version_target_id.clone())
                .or_default()
                .push(f);
        }
    }

    let simple_configs = crate::quality::simple::load_simple_profile_configs(db, secret_key)
        .await
        .unwrap_or_default();
    let bad_groups = crate::quality::simple::load_bad_groups_feed(db, secret_key)
        .await
        .unwrap_or_default();
    let formats: Vec<crate::quality::CustomFormat> = custom_formats::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .map(crate::quality::CustomFormat::from_model)
        .collect();
    let profile_map: HashMap<String, crate::quality::QualityProfile> =
        quality_profiles::Entity::find()
            .all(db)
            .await?
            .into_iter()
            .map(|m| {
                let mut p = crate::quality::QualityProfile::from_model(m);
                let sc = simple_configs.get(&p.id).cloned().unwrap_or_else(|| {
                    crate::quality::simple::SimpleProfileConfig::for_profile(
                        &p.source,
                        !p.format_scores.is_empty(),
                    )
                });
                p.simple_config = Some(sc);
                (p.id.clone(), p)
            })
            .collect();

    let mut met_ids: Vec<String> = Vec::new();
    let mut unmet_ids: Vec<String> = Vec::new();
    for vt in &pending_targets {
        let files = files_by_target
            .get(&vt.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let met = if files.is_empty() {
            false
        } else {
            let profile = vt
                .quality_profile_id
                .as_deref()
                .and_then(|pid| profile_map.get(pid));
            let item = items_by_id.get(&vt.media_item_id);
            compute_target_cutoff_met_with_formats(
                profile,
                files,
                &formats,
                &bad_groups.groups,
                item.and_then(|i| i.original_language.as_deref()),
                item.and_then(|i| i.runtime_mins),
            )
        };
        if met {
            met_ids.push(vt.id.clone());
        } else {
            unmet_ids.push(vt.id.clone());
        }
    }

    let updated = pending_targets.len();
    let txn = db.begin().await?;
    for chunk in met_ids.chunks(500) {
        version_targets::Entity::update_many()
            .col_expr(version_targets::Column::CutoffMet, Expr::value(Some(true)))
            .filter(version_targets::Column::Id.is_in(chunk.iter().cloned()))
            .exec(&txn)
            .await?;
    }
    for chunk in unmet_ids.chunks(500) {
        version_targets::Entity::update_many()
            .col_expr(version_targets::Column::CutoffMet, Expr::value(Some(false)))
            .filter(version_targets::Column::Id.is_in(chunk.iter().cloned()))
            .exec(&txn)
            .await?;
    }
    txn.commit().await?;

    Ok(updated)
}

/// Match a detected on-disk file's canonical quality tier (e.g. `Bluray-2160p`, `WEBDL-1080p`)
/// to the tightest compatible Quality Profile (fewest allowed tiers) in the database.
/// Returns `None` if no configured profile covers the tier cleanly.
pub fn match_profile_for_quality_tier<'a>(
    profiles: &'a [quality_profiles::Model],
    media_type: &str,
    quality_tier: Option<&str>,
) -> Option<&'a quality_profiles::Model> {
    let tier = quality_tier?.trim();
    if tier.is_empty() {
        return None;
    }

    let mut best: Option<(&quality_profiles::Model, bool, usize, bool)> = None;
    for p in profiles {
        if p.media_type != "any" && !p.media_type.eq_ignore_ascii_case(media_type) {
            continue;
        }
        let Ok(tiers) =
            serde_json::from_str::<Vec<crate::quality::QualityTierConfig>>(&p.qualities_json)
        else {
            continue;
        };
        let allowed_count = tiers.iter().filter(|t| t.allowed).count();
        let covers_tier = tiers
            .iter()
            .any(|t| t.allowed && t.name.eq_ignore_ascii_case(tier));
        if !covers_tier {
            continue;
        }
        let exact_cutoff = p.cutoff_quality.eq_ignore_ascii_case(tier);
        let is_exact_media = p.media_type.eq_ignore_ascii_case(media_type);
        let replace = match best {
            None => true,
            Some((_, best_cutoff, best_count, best_exact)) => {
                (allowed_count < best_count)
                    || (allowed_count == best_count && exact_cutoff && !best_cutoff)
                    || (allowed_count == best_count
                        && exact_cutoff == best_cutoff
                        && is_exact_media
                        && !best_exact)
            }
        };
        if replace {
            best = Some((p, exact_cutoff, allowed_count, is_exact_media));
        }
    }

    best.map(|(p, _, _, _)| p)
}

/// Auto-derive a concise human-readable Version Target label when the user does not supply one.
pub fn derive_version_label(
    profile_name: Option<&str>,
    fallback_resolution: Option<&str>,
    fallback_library_name: &str,
) -> String {
    if let Some(name) = profile_name.map(str::trim).filter(|s| !s.is_empty()) {
        return name.to_string();
    }
    if let Some(res) = fallback_resolution.map(str::trim).filter(|s| !s.is_empty()) {
        return res.to_string();
    }
    fallback_library_name.trim().to_string()
}

/// Check whether a release title matches a target's expected edition string.
/// Compares normalized alphanumeric tokens case-insensitively (ignoring apostrophes so
/// "Director's Cut" matches "Directors.Cut").
pub fn release_matches_edition(release_title: &str, expected_edition: &str) -> bool {
    let norm_expected = expected_edition.replace(['\'', '’'], "");
    let expected_tokens: Vec<String> = norm_expected
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if expected_tokens.is_empty() {
        return true;
    }

    let norm_title = release_title.replace(['\'', '’'], "");
    let title_tokens: HashSet<String> = norm_title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    // Every token in expected_edition must appear in the release title
    expected_tokens.iter().all(|t| title_tokens.contains(t))
}

/// Delete any `media_items` rows that no longer have any associated `version_targets`
/// (e.g., after deleting a library, root folder, or last version target).
/// Never touches files on disk — database cleanup only.
pub async fn prune_orphaned_media_items(db: &DatabaseConnection) -> Result<u64> {
    let referenced_ids: HashSet<String> = version_targets::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .map(|vt| vt.media_item_id)
        .collect();

    let all_items = media_items::Entity::find().all(db).await?;
    let orphan_ids: Vec<String> = all_items
        .into_iter()
        .filter(|item| !referenced_ids.contains(&item.id))
        .map(|item| item.id)
        .collect();

    if orphan_ids.is_empty() {
        return Ok(0);
    }

    let res = media_items::Entity::delete_many()
        .filter(media_items::Column::Id.is_in(orphan_ids))
        .exec(db)
        .await?;

    Ok(res.rows_affected)
}

pub fn quality_rank(name: &str) -> usize {
    CANONICAL_QUALITIES
        .iter()
        .position(|q| q.eq_ignore_ascii_case(name))
        .unwrap_or(CANONICAL_QUALITIES.len())
}

/// Compute the Custom Format score for a media file against its version target's assigned
/// quality profile. Returns `None` if the target has no quality profile assigned.
pub async fn compute_file_cf_score_for_target(
    db: &DatabaseConnection,
    version_target_id: &str,
    release_name: &str,
    size_bytes: Option<u64>,
) -> Option<i32> {
    let target = version_targets::Entity::find_by_id(version_target_id)
        .one(db)
        .await
        .ok()??;
    let profile_id = target
        .quality_profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let profile_model = quality_profiles::Entity::find_by_id(profile_id)
        .one(db)
        .await
        .ok()??;
    let runtime_mins = media_items::Entity::find_by_id(&target.media_item_id)
        .one(db)
        .await
        .ok()
        .flatten()
        .and_then(|m| m.runtime_mins);
    let formats: Vec<crate::quality::CustomFormat> =
        crate::db::entities::custom_formats::Entity::find()
            .all(db)
            .await
            .ok()?
            .into_iter()
            .map(crate::quality::CustomFormat::from_model)
            .collect();
    let profile = crate::quality::QualityProfile::from_model(profile_model);
    let eval = crate::quality::scorer::score_release(
        release_name,
        size_bytes,
        runtime_mins,
        &profile,
        &formats,
    );
    Some(eval.custom_format_score)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quality::{QualityProfile, QualityTierConfig, simple::SimpleProfileConfig};
    use chrono::Utc;
    use std::collections::BTreeMap;

    fn make_file(filename: &str, tier: &str) -> media_files::Model {
        media_files::Model {
            id: "f1".to_string(),
            version_target_id: "vt1".to_string(),
            episode_id: None,
            relative_path: filename.to_string(),
            size_bytes: 18_400_000_000,
            resolution: Some("1080p".to_string()),
            video_codec: Some("H.264".to_string()),
            hdr_format: None,
            audio_codec: Some("DDP".to_string()),
            audio_channels: Some("5.1".to_string()),
            release_group: Some("playHD".to_string()),
            quality_source: Some("BluRay".to_string()),
            quality_tier: Some(tier.to_string()),
            custom_format_score: Some(0),
            edition: None,
            original_filename: Some(filename.to_string()),
            media_info_json: None,
            discovered_at: Utc::now().fixed_offset(),
        }
    }

    #[test]
    fn simple_profile_with_legacy_10000_cf_cutoff_marks_matching_quality_as_cutoff_met() {
        let qualities: Vec<QualityTierConfig> = CANONICAL_QUALITIES
            .iter()
            .map(|q| QualityTierConfig {
                name: (*q).to_string(),
                allowed: matches!(
                    *q,
                    "Bluray-1080p"
                        | "WEBDL-1080p"
                        | "WEBRip-1080p"
                        | "Bluray-720p"
                        | "WEBDL-720p"
                        | "WEBRip-720p"
                        | "HDTV-720p"
                        | "SD"
                        | "Telesync"
                        | "CAM"
                ),
                min_mb_per_min: None,
                max_mb_per_min: None,
                group: None,
            })
            .collect();

        let profile = QualityProfile {
            id: "p-watch-asap".to_string(),
            name: "Watch ASAP (Movies)".to_string(),
            media_type: "movies".to_string(),
            upgrade_allowed: true,
            cutoff_quality: "Bluray-1080p".to_string(),
            min_format_score: 0,
            // Legacy seeded Simple profiles had 10000 stored in DB
            cutoff_format_score: 10000,
            min_upgrade_increment: 1,
            qualities,
            format_scores: BTreeMap::new(),
            source: "simple".to_string(),
            external_id: None,
            simple_config: Some(SimpleProfileConfig::default()),
        };

        let bluray = make_file(
            "Batman.Begins.2005.1080p.BluRay.DD+5.1.x264-playHD.mkv",
            "Bluray-1080p",
        );
        assert!(
            compute_target_cutoff_met_with_formats(
                Some(&profile),
                &[bluray],
                &[],
                &[],
                Some("en"),
                Some(140),
            ),
            "1080p BluRay must satisfy 1080p Blu-ray Simple profile cutoff even with legacy 10000 CF score"
        );

        let webdl_720 = make_file(
            "Batman.Begins.2005.720p.WEB-DL.DDP5.1.H264-GRP.mkv",
            "WEBDL-720p",
        );
        assert!(
            !compute_target_cutoff_met_with_formats(
                Some(&profile),
                &[webdl_720],
                &[],
                &[],
                Some("en"),
                Some(140),
            ),
            "720p WEB-DL must still want upgrade under 1080p Blu-ray cutoff"
        );
    }

    #[test]
    fn anime_dual_audio_simple_preset_still_requires_dual_audio_for_cutoff_met() {
        let qualities: Vec<QualityTierConfig> = CANONICAL_QUALITIES
            .iter()
            .map(|q| QualityTierConfig {
                name: (*q).to_string(),
                allowed: matches!(*q, "Bluray-1080p" | "WEBDL-1080p"),
                min_mb_per_min: None,
                max_mb_per_min: None,
                group: None,
            })
            .collect();

        let profile = QualityProfile {
            id: "p-anime-dual".to_string(),
            name: "Anime Dual Audio".to_string(),
            media_type: "anime".to_string(),
            upgrade_allowed: true,
            cutoff_quality: "Bluray-1080p".to_string(),
            min_format_score: 0,
            cutoff_format_score: 10000,
            min_upgrade_increment: 1,
            qualities,
            format_scores: BTreeMap::new(),
            source: "simple".to_string(),
            external_id: None,
            simple_config: SimpleProfileConfig::for_anime_preset("dual_audio"),
        };

        let subbed_bd = make_file(
            "[SubsPlease] Frieren - 01 (1080p BluRay) [A1B2C3D4].mkv",
            "Bluray-1080p",
        );
        assert!(!compute_target_cutoff_met_with_formats(
            Some(&profile),
            &[subbed_bd],
            &[],
            &[],
            Some("ja"),
            Some(24),
        ));

        let dual_bd = make_file(
            "[Judas] Frieren - 01 (BD 1080p HEVC 10bit Dual Audio) [DEADBEEF].mkv",
            "Bluray-1080p",
        );
        assert!(compute_target_cutoff_met_with_formats(
            Some(&profile),
            &[dual_bd],
            &[],
            &[],
            Some("ja"),
            Some(24),
        ));
    }
}
