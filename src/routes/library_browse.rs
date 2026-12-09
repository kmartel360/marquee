use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{Datelike, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{
        custom_formats, episodes, media_files, media_items, quality_profiles, version_targets,
        virtual_libraries,
    },
    error::{AppError, ErrorEnvelope},
    library::lifecycle::{VirtualLibraryRules, compute_target_cutoff_met_with_formats, parse_tags_json},
    routes::AppState,
};

static LIBRARY_BROWSE_CACHE: OnceLock<moka::future::Cache<String, Arc<CachedLibraryIndex>>> =
    OnceLock::new();

fn browse_cache() -> &'static moka::future::Cache<String, Arc<CachedLibraryIndex>> {
    LIBRARY_BROWSE_CACHE.get_or_init(|| {
        moka::future::Cache::builder()
            .max_capacity(64)
            .time_to_live(Duration::from_secs(60))
            .build()
    })
}

/// Invalidate all cached library browse indices (called on scans, imports, edits, and deletes).
pub fn invalidate_browse_cache() {
    if let Some(cache) = LIBRARY_BROWSE_CACHE.get() {
        cache.invalidate_all();
    }
}

#[derive(Debug, Deserialize)]
pub struct LibraryBrowseQuery {
    pub library_id: Option<String>,
    pub virtual_library_id: Option<String>,
    pub q: Option<String>,
    pub genre: Option<String>,
    /// `available` | `missing` | `unmonitored` | `cutoff_unmet`
    pub status: Option<String>,
    /// `4K` | `1080p` | `HDR`
    pub quality: Option<String>,
    pub content_rating: Option<String>,
    pub multi_version: Option<bool>,
    pub series_status: Option<String>,
    /// `title` | `year` | `rating` | `added` | `size` | `runtime` | `progress`
    pub sort: Option<String>,
    /// `asc` | `desc`
    pub order: Option<String>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    /// When `true`, return only `matching_ids` (used by Select All in bulk edit).
    pub ids_only: Option<bool>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BrowseVersionSummary {
    pub id: String,
    pub library_id: String,
    pub label: String,
    pub monitored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    pub cutoff_met: bool,
    pub total_size_bytes: i64,
    pub file_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_resolution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_hdr: Option<String>,
    pub files: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BrowseMediaItem {
    pub id: String,
    pub media_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<i32>,
    pub title: String,
    pub sort_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_mins: Option<i32>,
    pub genres: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_rating: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_name: Option<String>,
    pub created_at: String,
    pub season_count: usize,
    pub episode_count: usize,
    pub available_episode_count: usize,
    pub versions: Vec<BrowseVersionSummary>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BrowseScrubberBucket {
    pub key: String,
    pub offset: usize,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LibraryBrowseResponse {
    pub items: Vec<BrowseMediaItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub matching_ids: Vec<String>,
    pub total_items: usize,
    pub library_total_items: usize,
    pub library_missing_count: usize,
    pub library_total_size_bytes: i64,
    pub has_tv_items: bool,
    pub page: usize,
    pub page_size: usize,
    pub has_more: bool,
    pub available_genres: Vec<String>,
    pub available_content_ratings: Vec<String>,
    pub scrubber_buckets: Vec<BrowseScrubberBucket>,
}

struct IndexedBrowseItem {
    view: BrowseMediaItem,
    norm_sort_title: String,
    title_lower: String,
    collection_lower: String,
    genres_lower: Vec<String>,
    content_rating_upper: String,
    status_lower: String,
    size_bytes: i64,
    is_monitored: bool,
    is_missing: bool,
    has_missing_monitored: bool,
    cutoff_unmet: bool,
    best_resolution: Option<String>,
    best_hdr: Option<String>,
    created_ts: i64,
    rating_rank: u8,
    progress_pct: u8,
}

struct CachedLibraryIndex {
    items: Vec<IndexedBrowseItem>,
    library_total_items: usize,
    library_missing_count: usize,
    library_total_size_bytes: i64,
    has_tv_items: bool,
    available_genres: Vec<String>,
    available_content_ratings: Vec<String>,
}

fn normalize_sort_title(title: &str, sort_title: &str) -> String {
    let raw = if !sort_title.trim().is_empty() {
        sort_title.trim()
    } else {
        title.trim()
    };
    let lower = raw.to_ascii_lowercase();
    for prefix in ["the ", "an ", "a "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    lower
}

fn content_rating_rank(cr: &str) -> u8 {
    match cr {
        "G" => 1,
        "TV-Y" => 2,
        "TV-Y7" => 3,
        "TV-G" => 4,
        "PG" => 5,
        "TV-PG" => 6,
        "PG-13" => 7,
        "TV-14" => 8,
        "R" => 9,
        "TV-MA" => 10,
        "NC-17" => 11,
        _ => 99,
    }
}

fn format_resolution(raw: Option<&str>) -> Option<String> {
    let r = raw?.trim();
    if r.is_empty() {
        return None;
    }
    let l = r.to_ascii_lowercase();
    if l.contains("2160") || l.contains("4k") || l.contains("uhd") {
        Some("4K".to_string())
    } else if l.contains("1080") {
        Some("1080p".to_string())
    } else if l.contains("720") {
        Some("720p".to_string())
    } else {
        Some(r.to_string())
    }
}

fn resolution_rank(res: &str) -> u8 {
    match res.to_ascii_lowercase().as_str() {
        "4k" | "2160p" | "uhd" => 4,
        "1080p" => 3,
        "720p" => 2,
        _ => 1,
    }
}

fn format_hdr(raw: Option<&str>) -> Option<String> {
    let r = raw?.trim();
    if r.is_empty() {
        return None;
    }
    let u = r.to_ascii_uppercase();
    if u.contains("DOVI") || u.contains("DOLBY") || u == "DV" {
        Some("DV".to_string())
    } else if u.contains("HDR10+") {
        Some("HDR10+".to_string())
    } else if u.contains("HDR10") {
        Some("HDR10".to_string())
    } else if u.contains("HDR") {
        Some("HDR".to_string())
    } else {
        Some(r.to_string())
    }
}

fn group_key_for_item(item: &IndexedBrowseItem, sort_key: &str, now_ts: i64, cur_year: i32) -> String {
    match sort_key {
        "year" => match item.view.year {
            None => "Unknown".to_string(),
            Some(y) if y >= cur_year - 3 => y.to_string(),
            Some(y) => format!("{}s", (y / 10) * 10),
        },
        "rating" => {
            if item.content_rating_upper.is_empty() {
                "NR".to_string()
            } else {
                item.content_rating_upper.clone()
            }
        }
        "added" => {
            let diff_days = ((now_ts - item.created_ts).max(0)) / 86_400;
            if diff_days <= 2 {
                "Today".to_string()
            } else if diff_days <= 14 {
                "2 Wks".to_string()
            } else if diff_days <= 45 {
                "Month".to_string()
            } else if diff_days <= 180 {
                "6 Mos".to_string()
            } else {
                "Older".to_string()
            }
        }
        "size" => {
            let gb = (item.size_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
            if gb <= 0.0 {
                "0 GB".to_string()
            } else if gb >= 100.0 {
                "100GB+".to_string()
            } else if gb >= 40.0 {
                "40–100 GB".to_string()
            } else if gb >= 15.0 {
                "15–40 GB".to_string()
            } else if gb >= 5.0 {
                "5–15 GB".to_string()
            } else {
                "<5 GB".to_string()
            }
        }
        "runtime" => {
            let mins = item.view.runtime_mins.unwrap_or(0);
            if mins <= 0 {
                "Unknown".to_string()
            } else if mins < 60 {
                "<1h".to_string()
            } else if mins < 120 {
                "1–2h".to_string()
            } else if mins < 180 {
                "2–3h".to_string()
            } else {
                "3h+".to_string()
            }
        }
        "progress" => {
            let p = item.progress_pct;
            if p >= 100 {
                "100%".to_string()
            } else if p >= 75 {
                "75%+".to_string()
            } else if p >= 50 {
                "50%+".to_string()
            } else if p > 0 {
                "Started".to_string()
            } else {
                "0%".to_string()
            }
        }
        _ => {
            let ch = item
                .norm_sort_title
                .chars()
                .next()
                .unwrap_or('#')
                .to_ascii_uppercase();
            if ch.is_ascii_alphabetic() {
                ch.to_string()
            } else {
                "#".to_string()
            }
        }
    }
}

async fn build_library_index(
    state: &AppState,
    library_id: Option<&str>,
    virtual_library_id: Option<&str>,
) -> Result<CachedLibraryIndex, AppError> {
    let virtual_lib = if let Some(vl_id) = virtual_library_id {
        let Some(vl) = virtual_libraries::Entity::find_by_id(vl_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::NotFound);
        };
        if !vl.enabled {
            return Err(AppError::NotFound);
        }
        let rules: VirtualLibraryRules = serde_json::from_str(&vl.rules_json).unwrap_or_default();
        Some((vl.media_type, rules))
    } else {
        None
    };

    // Fetch media_items scoped to library_id or virtual_library media_type
    let raw_items = if let Some(lib_id) = library_id {
        let lib_targets = version_targets::Entity::find()
            .filter(version_targets::Column::LibraryId.eq(lib_id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let unique_ids: Vec<String> = lib_targets
            .into_iter()
            .map(|t| t.media_item_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let mut loaded = Vec::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(500) {
            let batch = media_items::Entity::find()
                .filter(media_items::Column::Id.is_in(chunk.to_vec()))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            loaded.extend(batch);
        }
        loaded
    } else {
        let mut q = media_items::Entity::find().order_by_asc(media_items::Column::SortTitle);
        if let Some((ref vl_mt, _)) = virtual_lib
            && vl_mt != "any"
        {
            q = q.filter(media_items::Column::MediaType.eq(vl_mt.as_str()));
        }
        q.all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    };

    if raw_items.is_empty() {
        return Ok(CachedLibraryIndex {
            items: Vec::new(),
            library_total_items: 0,
            library_missing_count: 0,
            library_total_size_bytes: 0,
            has_tv_items: false,
            available_genres: Vec::new(),
            available_content_ratings: Vec::new(),
        });
    }

    let simple_cfgs =
        crate::quality::simple::load_simple_profile_configs(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
    let bad_groups = crate::quality::simple::load_bad_groups_feed(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let formats: Vec<crate::quality::CustomFormat> = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(crate::quality::CustomFormat::from_model)
        .collect();
    let profile_map: HashMap<String, crate::quality::QualityProfile> =
        quality_profiles::Entity::find()
            .all(&state.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|p| {
                let mut qp = crate::quality::QualityProfile::from_model(p);
                let sc = simple_cfgs.get(&qp.id).cloned().unwrap_or_else(|| {
                    crate::quality::simple::SimpleProfileConfig::for_profile(
                        &qp.source,
                        !qp.format_scores.is_empty(),
                    )
                });
                qp.simple_config = Some(sc);
                (qp.id.clone(), qp)
            })
            .collect();

    let item_ids: Vec<String> = raw_items.iter().map(|i| i.id.clone()).collect();
    let mut targets_by_item: HashMap<String, Vec<version_targets::Model>> = HashMap::new();
    let mut all_target_ids: Vec<String> = Vec::new();
    for chunk in item_ids.chunks(500) {
        let rows = version_targets::Entity::find()
            .filter(version_targets::Column::MediaItemId.is_in(chunk.to_vec()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        for t in rows {
            all_target_ids.push(t.id.clone());
            targets_by_item
                .entry(t.media_item_id.clone())
                .or_default()
                .push(t);
        }
    }

    let mut files_by_target: HashMap<String, Vec<media_files::Model>> = HashMap::new();
    for chunk in all_target_ids.chunks(500) {
        let rows = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(chunk.to_vec()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        for f in rows {
            files_by_target
                .entry(f.version_target_id.clone())
                .or_default()
                .push(f);
        }
    }

    let non_movie_ids: Vec<String> = raw_items
        .iter()
        .filter(|i| i.media_type != "movies")
        .map(|i| i.id.clone())
        .collect();
    let mut episodes_by_item: HashMap<String, Vec<(String, i32)>> = HashMap::new();
    for chunk in non_movie_ids.chunks(500) {
        let rows = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.is_in(chunk.to_vec()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        for ep in rows {
            if ep.season_number == 0 {
                continue;
            }
            episodes_by_item
                .entry(ep.media_item_id)
                .or_default()
                .push((ep.id, ep.season_number));
        }
    }

    let mut indexed = Vec::with_capacity(raw_items.len());
    let mut genres_set: HashSet<String> = HashSet::new();
    let mut ratings_set: HashSet<String> = HashSet::new();
    let mut library_missing_count = 0usize;
    let mut library_total_size_bytes = 0i64;
    let mut has_tv_items = false;

    for item in raw_items {
        let mut targets = targets_by_item.remove(&item.id).unwrap_or_default();
        if let Some(lib_id) = library_id {
            targets.retain(|t| t.library_id == lib_id);
            if targets.is_empty() {
                continue;
            }
        }

        let mut owned_episode_ids: HashSet<String> = HashSet::new();
        let mut versions = Vec::with_capacity(targets.len());
        let mut item_size: i64 = 0;
        let mut item_best_res: Option<String> = None;
        let mut item_best_hdr: Option<String> = None;
        let mut item_tags_all: Vec<String> = parse_tags_json(&item.tags_json);
        let mut item_profile_ids: Vec<String> = Vec::new();
        let mut all_file_res: Vec<String> = Vec::new();
        let mut all_file_hdr: Vec<String> = Vec::new();

        for t in targets {
            let files = files_by_target.remove(&t.id).unwrap_or_default();
            let profile_ref = t
                .quality_profile_id
                .as_ref()
                .and_then(|pid| profile_map.get(pid));
            let cutoff_met = if files.is_empty() {
                false
            } else {
                compute_target_cutoff_met_with_formats(
                    profile_ref,
                    &files,
                    &formats,
                    &bad_groups.groups,
                    item.original_language.as_deref(),
                    item.runtime_mins,
                )
            };
            let total_size_bytes: i64 = files.iter().map(|f| f.size_bytes).sum();
            item_size += total_size_bytes;
            let file_count = files.len();

            let mut v_best_res: Option<String> = None;
            let mut v_best_hdr: Option<String> = None;
            for f in &files {
                if let Some(ep_id) = &f.episode_id {
                    owned_episode_ids.insert(ep_id.clone());
                }
                if let Some(res) = format_resolution(f.resolution.as_deref()) {
                    all_file_res.push(res.clone());
                    if v_best_res
                        .as_deref()
                        .is_none_or(|cur| resolution_rank(&res) > resolution_rank(cur))
                    {
                        v_best_res = Some(res.clone());
                    }
                    if item_best_res
                        .as_deref()
                        .is_none_or(|cur| resolution_rank(&res) > resolution_rank(cur))
                    {
                        item_best_res = Some(res);
                    }
                }
                if let Some(hdr) = format_hdr(f.hdr_format.as_deref()) {
                    all_file_hdr.push(hdr.clone());
                    if v_best_hdr.is_none() {
                        v_best_hdr = Some(hdr.clone());
                    }
                    if item_best_hdr.is_none() {
                        item_best_hdr = Some(hdr);
                    }
                }
            }
            item_tags_all.extend(parse_tags_json(&t.tags_json));
            if let Some(ref pid) = t.quality_profile_id {
                item_profile_ids.push(pid.clone());
            }

            versions.push(BrowseVersionSummary {
                id: t.id,
                library_id: t.library_id,
                label: t.label,
                monitored: t.monitored,
                edition: t.edition,
                cutoff_met,
                total_size_bytes,
                file_count,
                best_resolution: v_best_res,
                best_hdr: v_best_hdr,
                files: Vec::new(),
            });
        }

        let genres: Vec<String> = item
            .genres
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();

        // Evaluate virtual library rules if requested
        if let Some((ref vl_mt, ref vl_rules)) = virtual_lib {
            if vl_mt != "any" && item.media_type != *vl_mt {
                continue;
            }
            if !vl_rules.library_ids.is_empty()
                && !versions
                    .iter()
                    .any(|v| vl_rules.library_ids.iter().any(|id| id == &v.library_id))
            {
                continue;
            }
            if let Some(res) = vl_rules
                .resolution
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let res_l = res.to_ascii_lowercase();
                let ok = all_file_res
                    .iter()
                    .any(|r| r.to_ascii_lowercase() == res_l || (res_l == "2160p" && r == "4K"));
                if !ok {
                    continue;
                }
            }
            if let Some(hdr) = vl_rules
                .hdr_format
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let hdr_l = hdr.to_ascii_lowercase();
                let ok = if hdr_l == "any" {
                    !all_file_hdr.is_empty()
                } else {
                    all_file_hdr
                        .iter()
                        .any(|h| h.to_ascii_lowercase().contains(&hdr_l))
                };
                if !ok {
                    continue;
                }
            }
            if let Some(qp_id) = vl_rules
                .quality_profile_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && !item_profile_ids.iter().any(|id| id == qp_id)
            {
                continue;
            }
            if let Some(lang) = vl_rules
                .language
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let orig = item.original_language.as_deref().unwrap_or("");
                let aliases = crate::library::lifecycle::language_aliases(lang);
                let ok = orig.eq_ignore_ascii_case(lang)
                    || aliases.iter().any(|a| orig.eq_ignore_ascii_case(a));
                if !ok {
                    continue;
                }
            }
            if let Some(g) = vl_rules
                .genre
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && !genres.iter().any(|ig| ig.eq_ignore_ascii_case(g))
            {
                continue;
            }
            if let Some(cr_rule) = vl_rules
                .content_rating
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let cr = item.content_rating.as_deref().unwrap_or("");
                let allowed: Vec<&str> = cr_rule.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
                if !allowed.iter().any(|r| r.eq_ignore_ascii_case(cr)) {
                    continue;
                }
            }
            if !vl_rules.tags.is_empty()
                && !vl_rules
                    .tags
                    .iter()
                    .any(|t| item_tags_all.iter().any(|it| it.eq_ignore_ascii_case(t)))
            {
                continue;
            }
            if let Some(st) = vl_rules
                .status
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && !item.status.eq_ignore_ascii_case(st)
            {
                continue;
            }
        }

        let mut season_count: usize = 0;
        let mut episode_count: usize = 0;
        let mut available_episode_count: usize = 0;
        if let Some(ep_rows) = episodes_by_item.remove(&item.id) {
            let mut distinct_seasons: HashSet<i32> = HashSet::new();
            for (ep_id, s_num) in &ep_rows {
                distinct_seasons.insert(*s_num);
                if owned_episode_ids.contains(ep_id) {
                    available_episode_count += 1;
                }
            }
            season_count = distinct_seasons.len();
            episode_count = ep_rows.len();
        }

        let is_movie = item.media_type.eq_ignore_ascii_case("movies");
        if !is_movie {
            has_tv_items = true;
        }
        let is_monitored = versions.iter().any(|v| v.monitored);
        let is_missing = if !is_movie && episode_count > 0 {
            available_episode_count < episode_count
        } else {
            versions.iter().all(|v| v.file_count == 0)
        };
        let has_missing_monitored = if !is_movie && episode_count > 0 {
            available_episode_count < episode_count
        } else {
            versions.iter().any(|v| v.monitored && v.file_count == 0)
        };
        let cutoff_unmet = versions
            .iter()
            .any(|v| v.monitored && v.file_count > 0 && !v.cutoff_met);

        if is_missing {
            library_missing_count += 1;
        }
        library_total_size_bytes += item_size;

        for g in &genres {
            genres_set.insert(g.clone());
        }
        let content_rating_upper = item
            .content_rating
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .unwrap_or_default();
        if !content_rating_upper.is_empty() {
            ratings_set.insert(content_rating_upper.clone());
        }

        let compact_overview = item.overview.map(|s| {
            let mut chars = s.chars();
            let prefix: String = chars.by_ref().take(200).collect();
            if chars.next().is_some() {
                format!("{prefix}…")
            } else {
                prefix
            }
        });

        let progress_pct = (available_episode_count * 100)
            .checked_div(episode_count)
            .map(|p| p.min(100) as u8)
            .unwrap_or(if is_missing { 0 } else { 100 });

        let norm_sort_title = normalize_sort_title(&item.title, &item.sort_title);
        let title_lower = item.title.to_ascii_lowercase();
        let collection_lower = item
            .collection_name
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let genres_lower = genres.iter().map(|g| g.to_ascii_lowercase()).collect();
        let status_lower = item.status.to_ascii_lowercase();
        let created_ts = item.created_at.timestamp();
        let rating_rank = content_rating_rank(&content_rating_upper);

        let view = BrowseMediaItem {
            id: item.id,
            media_type: item.media_type,
            tmdb_id: item.tmdb_id,
            title: item.title,
            sort_title: item.sort_title,
            year: item.year,
            overview: compact_overview,
            poster_url: item.poster_url,
            runtime_mins: item.runtime_mins,
            genres,
            content_rating: item.content_rating,
            status: item.status,
            collection_name: item.collection_name,
            created_at: item.created_at.to_rfc3339(),
            season_count,
            episode_count,
            available_episode_count,
            versions,
        };

        indexed.push(IndexedBrowseItem {
            view,
            norm_sort_title,
            title_lower,
            collection_lower,
            genres_lower,
            content_rating_upper,
            status_lower,
            size_bytes: item_size,
            is_monitored,
            is_missing,
            has_missing_monitored,
            cutoff_unmet,
            best_resolution: item_best_res,
            best_hdr: item_best_hdr,
            created_ts,
            rating_rank,
            progress_pct,
        });
    }

    let mut available_genres: Vec<String> = genres_set.into_iter().collect();
    available_genres.sort_by_key(|a| a.to_ascii_lowercase());
    let mut available_content_ratings: Vec<String> = ratings_set.into_iter().collect();
    available_content_ratings.sort();

    let library_total_items = indexed.len();
    Ok(CachedLibraryIndex {
        items: indexed,
        library_total_items,
        library_missing_count,
        library_total_size_bytes,
        has_tv_items,
        available_genres,
        available_content_ratings,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/library/browse",
    tag = "Library",
    params(
        ("library_id" = Option<String>, Query, description = "Filter by library ID"),
        ("virtual_library_id" = Option<String>, Query, description = "Filter by virtual library ID"),
        ("q" = Option<String>, Query, description = "Search title, year, genre, or collection"),
        ("sort" = Option<String>, Query, description = "Sort field (title, year, rating, added, size, runtime, progress)"),
        ("order" = Option<String>, Query, description = "Sort direction (asc, desc)"),
        ("page" = Option<usize>, Query, description = "1-based page number (default 1)"),
        ("page_size" = Option<usize>, Query, description = "Items per page (default 60, max 200)")
    ),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Server-paginated, sorted, and filtered library page", body = LibraryBrowseResponse),
        (status = 403, description = "Forbidden", body = ErrorEnvelope)
    )
)]
pub async fn browse_library_items(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<LibraryBrowseQuery>,
) -> Result<Json<LibraryBrowseResponse>, AppError> {
    auth.require_permission("library.view")?;

    let lib_id = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let vl_id = query
        .virtual_library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let cache_key = match (lib_id, vl_id) {
        (Some(l), _) => format!("lib:{l}"),
        (_, Some(v)) => format!("vl:{v}"),
        _ => "all".to_string(),
    };

    let index = if let Some(hit) = browse_cache().get(&cache_key).await {
        hit
    } else {
        let built = Arc::new(build_library_index(&state, lib_id, vl_id).await?);
        browse_cache().insert(cache_key, built.clone()).await;
        built
    };

    let q_lower = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let genre_lower = query
        .genre
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let status_filter = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let quality_filter = query
        .quality
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let cr_upper = query
        .content_rating
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_uppercase);
    let multi_version = query.multi_version.unwrap_or(false);
    let series_status_lower = query
        .series_status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    let mut matched: Vec<&IndexedBrowseItem> = index
        .items
        .iter()
        .filter(|item| {
            if let Some(ref q) = q_lower {
                let year_hit = item
                    .view
                    .year
                    .is_some_and(|y| y.to_string().contains(q.as_str()));
                let ok = item.title_lower.contains(q.as_str())
                    || year_hit
                    || item.collection_lower.contains(q.as_str())
                    || item.genres_lower.iter().any(|g| g.contains(q.as_str()));
                if !ok {
                    return false;
                }
            }
            if let Some(ref g) = genre_lower
                && !item.genres_lower.iter().any(|ig| ig == g)
            {
                return false;
            }
            if let Some(st) = status_filter {
                match st {
                    "missing" if !item.is_missing && !item.has_missing_monitored => return false,
                    "available" if item.is_missing => return false,
                    "unmonitored" if item.is_monitored => return false,
                    "cutoff_unmet" if !item.cutoff_unmet => return false,
                    _ => {}
                }
            }
            if let Some(qual) = quality_filter {
                match qual {
                    "4K" if item.best_resolution.as_deref() != Some("4K") => return false,
                    "1080p" if item.best_resolution.as_deref() != Some("1080p") => return false,
                    "HDR" if item.best_hdr.is_none() => return false,
                    _ => {}
                }
            }
            if let Some(ref cr) = cr_upper {
                let cur = if item.content_rating_upper.is_empty() {
                    "NR"
                } else {
                    item.content_rating_upper.as_str()
                };
                if cur != cr.as_str() {
                    return false;
                }
            }
            if multi_version && item.view.versions.len() < 2 {
                return false;
            }
            if let Some(ref ss) = series_status_lower
                && item.status_lower != *ss
            {
                return false;
            }
            true
        })
        .collect();

    let sort_key = query
        .sort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("title");
    let desc = query
        .order
        .as_deref()
        .is_some_and(|o| o.eq_ignore_ascii_case("desc"));

    matched.sort_by(|a, b| {
        let ord = match sort_key {
            "year" => a
                .view
                .year
                .unwrap_or(-1)
                .cmp(&b.view.year.unwrap_or(-1))
                .then_with(|| a.norm_sort_title.cmp(&b.norm_sort_title)),
            "rating" => a
                .rating_rank
                .cmp(&b.rating_rank)
                .then_with(|| a.norm_sort_title.cmp(&b.norm_sort_title)),
            "added" => a
                .created_ts
                .cmp(&b.created_ts)
                .then_with(|| a.norm_sort_title.cmp(&b.norm_sort_title)),
            "size" => a
                .size_bytes
                .cmp(&b.size_bytes)
                .then_with(|| a.norm_sort_title.cmp(&b.norm_sort_title)),
            "runtime" => a
                .view
                .runtime_mins
                .unwrap_or(0)
                .cmp(&b.view.runtime_mins.unwrap_or(0))
                .then_with(|| a.norm_sort_title.cmp(&b.norm_sort_title)),
            "progress" => a
                .progress_pct
                .cmp(&b.progress_pct)
                .then_with(|| a.norm_sort_title.cmp(&b.norm_sort_title)),
            _ => a.norm_sort_title.cmp(&b.norm_sort_title),
        };
        if desc { ord.reverse() } else { ord }
    });

    let total_items = matched.len();
    if query.ids_only.unwrap_or(false) {
        let matching_ids: Vec<String> = matched.iter().map(|m| m.view.id.clone()).collect();
        return Ok(Json(LibraryBrowseResponse {
            items: Vec::new(),
            matching_ids,
            total_items,
            library_total_items: index.library_total_items,
            library_missing_count: index.library_missing_count,
            library_total_size_bytes: index.library_total_size_bytes,
            has_tv_items: index.has_tv_items,
            page: 1,
            page_size: 0,
            has_more: false,
            available_genres: index.available_genres.clone(),
            available_content_ratings: index.available_content_ratings.clone(),
            scrubber_buckets: Vec::new(),
        }));
    }

    // Build scrubber buckets across the entire sorted result so the UI can jump to any letter/decade
    let now = Utc::now();
    let now_ts = now.timestamp();
    let cur_year = now.year();
    let mut scrubber_buckets: Vec<BrowseScrubberBucket> = Vec::new();
    for (idx, item) in matched.iter().enumerate() {
        let key = group_key_for_item(item, sort_key, now_ts, cur_year);
        if let Some(last) = scrubber_buckets.last_mut()
            && last.key == key
        {
            last.count += 1;
            continue;
        }
        scrubber_buckets.push(BrowseScrubberBucket {
            key,
            offset: idx,
            count: 1,
        });
    }

    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(60).clamp(1, 200);
    let start = (page - 1).saturating_mul(page_size).min(total_items);
    let end = (start + page_size).min(total_items);
    let has_more = end < total_items;

    let page_items: Vec<BrowseMediaItem> = matched[start..end]
        .iter()
        .map(|m| m.view.clone())
        .collect();

    Ok(Json(LibraryBrowseResponse {
        items: page_items,
        matching_ids: Vec::new(),
        total_items,
        library_total_items: index.library_total_items,
        library_missing_count: index.library_missing_count,
        library_total_size_bytes: index.library_total_size_bytes,
        has_tv_items: index.has_tv_items,
        page,
        page_size,
        has_more,
        available_genres: index.available_genres.clone(),
        available_content_ratings: index.available_content_ratings.clone(),
        scrubber_buckets,
    }))
}
