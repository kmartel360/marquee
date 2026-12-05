use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    crypto::SecretKey,
    db::entities::{
        episodes, libraries, media_files, media_items, quality_profiles, root_folders, seasons,
        version_targets,
    },
    events::{AppEvent, EventBus, ScanJobStore},
    http_client::HttpClientFactory,
    library::{
        MediaType,
        lifecycle::{derive_quality_tier, derive_version_label, match_profile_for_quality_tier},
        mediainfo::{self, ProbedMediaInfo},
        parser::{is_video_file, make_sort_title, parse_release_name},
        tmdb,
    },
};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanSummary {
    pub libraries_scanned: usize,
    pub items_discovered: usize,
    pub files_indexed: usize,
    pub tmdb_enriched: usize,
}

#[derive(Clone)]
pub struct ScanProgressCtx {
    pub job_id: String,
    pub events: EventBus,
    pub jobs: ScanJobStore,
}

impl ScanProgressCtx {
    async fn report(
        &self,
        library_id: &str,
        library_name: &str,
        processed: usize,
        total: usize,
        current_title: &str,
    ) {
        self.jobs
            .update_progress(&self.job_id, processed, total, current_title.to_string())
            .await;
        self.events.publish(AppEvent::ScanProgress {
            job_id: self.job_id.clone(),
            library_id: library_id.to_string(),
            library_name: library_name.to_string(),
            processed,
            total,
            current_title: current_title.to_string(),
        });
    }
}

/// Non-destructive, read-only scan of a single library's root folders.
pub async fn scan_library(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    library: &libraries::Model,
    progress: Option<&ScanProgressCtx>,
    monitor_new_items: bool,
) -> Result<ScanSummary> {
    let mut summary = ScanSummary {
        libraries_scanned: 1,
        ..Default::default()
    };

    let Some(media_type) = MediaType::parse(&library.media_type) else {
        return Ok(summary);
    };

    if !media_type.is_video() {
        return Ok(summary);
    }

    let roots = root_folders::Entity::find()
        .filter(root_folders::Column::LibraryId.eq(&library.id))
        .all(db)
        .await?;

    let all_profiles = quality_profiles::Entity::find().all(db).await?;
    let probe_enabled = mediainfo::ffprobe_available().await;
    let tmdb_key = tmdb::load_api_key(db, secret_key).await.ok().flatten();
    let tmdb_base = tmdb::load_base_url(db, secret_key).await;

    for rf in roots {
        let root_path = Path::new(&rf.path);
        if !root_path.is_dir() {
            tracing::warn!(path = %rf.path, "root folder missing during read-only scan");
            continue;
        }

        match media_type {
            MediaType::Movies => {
                scan_movies_root(
                    db,
                    http,
                    library,
                    &rf,
                    root_path,
                    &all_profiles,
                    monitor_new_items,
                    probe_enabled,
                    tmdb_key.as_deref(),
                    &tmdb_base,
                    progress,
                    &mut summary,
                )
                .await?;
            }
            MediaType::Tv | MediaType::Anime => {
                scan_series_root(
                    db,
                    http,
                    library,
                    &rf,
                    root_path,
                    media_type,
                    &all_profiles,
                    monitor_new_items,
                    probe_enabled,
                    tmdb_key.as_deref(),
                    &tmdb_base,
                    progress,
                    &mut summary,
                )
                .await?;
            }
            _ => {}
        }
    }

    tracing::info!(
        library = %library.name,
        items = summary.items_discovered,
        files = summary.files_indexed,
        tmdb_enriched = summary.tmdb_enriched,
        "completed read-only library scan"
    );

    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
async fn scan_movies_root(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    library: &libraries::Model,
    rf: &root_folders::Model,
    root_path: &Path,
    all_profiles: &[quality_profiles::Model],
    monitor_new_items: bool,
    probe_enabled: bool,
    tmdb_key: Option<&str>,
    tmdb_base: &str,
    progress: Option<&ScanProgressCtx>,
    summary: &mut ScanSummary,
) -> Result<()> {
    let mut files = Vec::new();
    collect_video_files(root_path, 0, 3, &mut files);

    let mut grouped: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for f in files {
        let folder = f
            .parent()
            .filter(|p| *p != root_path)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| f.clone());
        grouped.entry(folder).or_default().push(f);
    }

    let total = grouped.len();
    for (idx, (folder, movie_files)) in grouped.into_iter().enumerate() {
        let hint_name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Unknown");
        let parsed = parse_release_name(hint_name);
        let fallback_title = if parsed.title.is_empty() {
            hint_name.to_string()
        } else {
            parsed.title.clone()
        };

        if let Some(p) = progress {
            p.report(&library.id, &library.name, idx + 1, total, &fallback_title)
                .await;
        }

        let tmdb_hit = match tmdb_key {
            Some(key) => tmdb::search_movie(http, tmdb_base, key, &fallback_title, parsed.year)
                .await
                .ok()
                .and_then(|mut list| list.drain(..).next()),
            None => None,
        };

        let (item_id, enriched) = upsert_media_item(
            db,
            MediaType::Movies,
            &fallback_title,
            parsed.year,
            tmdb_hit.clone(),
        )
        .await?;

        if let (Some(key), Some(hit)) = (tmdb_key, tmdb_hit) {
            let _ = enrich_movie_details(db, http, tmdb_base, key, &item_id, hit.tmdb_id).await;
        }

        summary.items_discovered += 1;
        if enriched {
            summary.tmdb_enriched += 1;
        }

        // Group files inside the same movie folder by (edition, matched_profile_id / resolution)
        // so same-folder multi-version setups (e.g. 1080p + 4K + 4K Extended) become distinct Version Targets.
        type VersionBucketKey = (String, Option<String>, String);
        type VersionBucketValue = (
            Option<String>,
            Option<String>,
            Option<String>,
            Vec<(PathBuf, Option<ProbedMediaInfo>)>,
        );
        let mut version_buckets: BTreeMap<VersionBucketKey, VersionBucketValue> = BTreeMap::new();

        for file_path in movie_files {
            let fname = file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let fp = parse_release_name(fname);
            let edition = fp.edition.clone().or_else(|| parsed.edition.clone());

            let pre_probed = if probe_enabled && fp.resolution.is_none() {
                mediainfo::probe_file(&file_path).await
            } else {
                None
            };
            let effective_resolution = pre_probed
                .as_ref()
                .and_then(|p| p.resolution.clone())
                .or(fp.resolution.clone());
            let tier = derive_quality_tier(
                effective_resolution.as_deref(),
                fp.quality_source.as_deref(),
            );

            // Use explicit library default profile if set; otherwise match from the existing file's quality tier.
            let matched_profile = match library
                .default_quality_profile_id
                .as_deref()
                .filter(|s| !s.is_empty())
            {
                Some(pid) => all_profiles.iter().find(|p| p.id == pid),
                None => match_profile_for_quality_tier(all_profiles, "movies", tier.as_deref()),
            };

            let profile_id = matched_profile.map(|p| p.id.clone());
            let profile_name = matched_profile.map(|p| p.name.clone());
            let edition_key = edition
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let res_key = effective_resolution
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();

            let bucket_key = (edition_key, profile_id.clone(), res_key);
            let entry = version_buckets.entry(bucket_key).or_insert_with(|| {
                (
                    edition,
                    profile_id,
                    profile_name.or(effective_resolution),
                    Vec::new(),
                )
            });
            entry.3.push((file_path, pre_probed));
        }

        for (_key, (edition, profile_id, label_hint, bucket_files)) in version_buckets {
            let label = derive_version_label(label_hint.as_deref(), None, &library.name);
            let target_id = upsert_version_target(
                db,
                &item_id,
                library,
                rf,
                &folder.to_string_lossy(),
                edition.as_deref(),
                profile_id.as_deref(),
                &label,
                monitor_new_items,
            )
            .await?;

            for (file_path, pre_probed) in bucket_files {
                upsert_media_file(
                    db,
                    &target_id,
                    None,
                    root_path,
                    &file_path,
                    probe_enabled,
                    pre_probed,
                )
                .await?;
                summary.files_indexed += 1;
            }
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn scan_series_root(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    library: &libraries::Model,
    rf: &root_folders::Model,
    root_path: &Path,
    media_type: MediaType,
    all_profiles: &[quality_profiles::Model],
    monitor_new_items: bool,
    probe_enabled: bool,
    tmdb_key: Option<&str>,
    tmdb_base: &str,
    progress: Option<&ScanProgressCtx>,
    summary: &mut ScanSummary,
) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(root_path) else {
        return Ok(());
    };

    let show_dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();

    let total = show_dirs.len();
    for (idx, show_dir) in show_dirs.into_iter().enumerate() {
        let mut episode_files = Vec::new();
        collect_video_files(&show_dir, 0, 3, &mut episode_files);
        if episode_files.is_empty() {
            continue;
        }

        let folder_name = show_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Unknown Series");
        let parsed = parse_release_name(folder_name);
        let fallback_title = if parsed.title.is_empty() {
            folder_name.to_string()
        } else {
            parsed.title.clone()
        };

        if let Some(p) = progress {
            p.report(&library.id, &library.name, idx + 1, total, &fallback_title)
                .await;
        }

        let tmdb_hit = match tmdb_key {
            Some(key) => tmdb::search_tv(http, tmdb_base, key, &fallback_title, parsed.year)
                .await
                .ok()
                .and_then(|mut list| list.drain(..).next()),
            None => None,
        };

        let (item_id, enriched) = upsert_media_item(
            db,
            media_type,
            &fallback_title,
            parsed.year,
            tmdb_hit.clone(),
        )
        .await?;

        if let (Some(key), Some(hit)) = (tmdb_key, tmdb_hit) {
            let _ = enrich_tv_details_and_seasons(db, http, tmdb_base, key, &item_id, hit.tmdb_id)
                .await;
        }

        summary.items_discovered += 1;
        if enriched {
            summary.tmdb_enriched += 1;
        }

        let sample_parsed = episode_files
            .first()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(parse_release_name);
        let sample_tier = sample_parsed.as_ref().and_then(|p| {
            derive_quality_tier(p.resolution.as_deref(), p.quality_source.as_deref())
        });
        let matched_profile = match library
            .default_quality_profile_id
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            Some(pid) => all_profiles.iter().find(|p| p.id == pid),
            None => match_profile_for_quality_tier(
                all_profiles,
                media_type.as_str(),
                sample_tier.as_deref(),
            ),
        };
        let label = derive_version_label(
            matched_profile.map(|p| p.name.as_str()),
            sample_parsed.as_ref().and_then(|p| p.resolution.as_deref()),
            &library.name,
        );

        let target_id = upsert_version_target(
            db,
            &item_id,
            library,
            rf,
            &show_dir.to_string_lossy(),
            None,
            matched_profile.map(|p| p.id.as_str()),
            &label,
            monitor_new_items,
        )
        .await?;

        for ep_file in episode_files {
            let fname = ep_file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let ep_parsed = parse_release_name(fname);
            let episode_id = match (ep_parsed.season, ep_parsed.episode, ep_parsed.absolute_episode) {
                (Some(s_num), Some(e_num), _) => {
                    ensure_season_and_episode(db, &item_id, s_num, e_num, None).await.ok()
                }
                (None, None, Some(abs)) => {
                    ensure_season_and_episode(db, &item_id, 1, abs, Some(abs)).await.ok()
                }
                _ => None,
            };

            upsert_media_file(
                db,
                &target_id,
                episode_id.as_deref(),
                root_path,
                &ep_file,
                probe_enabled,
                None,
            )
            .await?;
            summary.files_indexed += 1;
        }
    }

    Ok(())
}

/// Fetches deep TMDB movie details and updates the `media_items` row.
pub async fn enrich_movie_details(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
) -> Result<()> {
    let details = tmdb::movie_details(http, tmdb_base, tmdb_key, tmdb_id).await?;
    let Some(existing) = media_items::Entity::find_by_id(media_item_id)
        .one(db)
        .await?
    else {
        return Ok(());
    };

    let now = Utc::now().fixed_offset();
    let mut active: media_items::ActiveModel = existing.into();
    active.tmdb_id = Set(Some(details.tmdb_id));
    active.imdb_id = Set(details.imdb_id);
    active.title = Set(details.title.clone());
    active.sort_title = Set(make_sort_title(&details.title));
    active.year = Set(details.year);
    active.overview = Set(details.overview);
    active.status = Set(details.status);
    active.poster_url = Set(details.poster_url);
    active.backdrop_url = Set(details.backdrop_url);
    active.runtime_mins = Set(details.runtime_mins);
    active.genres = Set(serde_json::to_string(&details.genres).ok());
    active.content_rating = Set(details.content_rating);
    active.original_language = Set(details.original_language);
    active.in_cinemas_date = Set(details.in_cinemas_date);
    active.digital_release_date = Set(details.digital_release_date);
    active.physical_release_date = Set(details.physical_release_date);
    active.collection_tmdb_id = Set(details.collection_tmdb_id);
    active.collection_name = Set(details.collection_name);
    active.last_metadata_sync_at = Set(Some(now));
    active.updated_at = Set(now);
    active.update(db).await?;
    Ok(())
}

/// Fast TV metadata enrichment: fetches `/tv/{id}` and upserts top-level season records.
/// Returns the season numbers to fetch episodes for asynchronously.
pub async fn enrich_tv_details_summary(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
) -> Result<Vec<(String, i32)>> {
    let details = tmdb::tv_details(http, tmdb_base, tmdb_key, tmdb_id).await?;
    let Some(existing) = media_items::Entity::find_by_id(media_item_id)
        .one(db)
        .await?
    else {
        return Ok(Vec::new());
    };

    let now = Utc::now().fixed_offset();
    let mut active: media_items::ActiveModel = existing.into();
    active.tmdb_id = Set(Some(details.tmdb_id));
    active.tvdb_id = Set(details.tvdb_id);
    active.imdb_id = Set(details.imdb_id);
    active.title = Set(details.title.clone());
    active.sort_title = Set(make_sort_title(&details.title));
    active.year = Set(details.year);
    active.overview = Set(details.overview);
    active.status = Set(details.status);
    active.poster_url = Set(details.poster_url);
    active.backdrop_url = Set(details.backdrop_url);
    active.runtime_mins = Set(details.runtime_mins);
    active.genres = Set(serde_json::to_string(&details.genres).ok());
    active.content_rating = Set(details.content_rating);
    active.original_language = Set(details.original_language);
    active.last_metadata_sync_at = Set(Some(now));
    active.updated_at = Set(now);
    active.update(db).await?;

    let mut out = Vec::with_capacity(details.seasons.len());
    for s in details.seasons {
        let season_id = upsert_season(db, media_item_id, &s).await?;
        out.push((season_id, s.season_number));
    }
    Ok(out)
}

/// Fetches episodes for each `(season_id, season_number)` and upserts them into DB.
pub async fn enrich_tv_episodes_for_seasons(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
    seasons_list: &[(String, i32)],
) -> Result<()> {
    for (season_id, season_number) in seasons_list {
        if let Ok(eps) = tmdb::tv_season_episodes(
            http,
            tmdb_base,
            tmdb_key,
            tmdb_id,
            *season_number,
        )
        .await
        {
            for ep in eps {
                upsert_episode(db, media_item_id, season_id, &ep).await?;
            }
        }
    }
    Ok(())
}

/// Fetches deep TMDB TV details + all seasons & episodes and upserts them into DB.
pub async fn enrich_tv_details_and_seasons(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
) -> Result<()> {
    let seasons_list = enrich_tv_details_summary(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
    )
    .await?;
    enrich_tv_episodes_for_seasons(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
        &seasons_list,
    )
    .await
}

async fn upsert_season(
    db: &DatabaseConnection,
    media_item_id: &str,
    s: &tmdb::TmdbSeasonSummary,
) -> Result<String> {
    if let Some(existing) = seasons::Entity::find()
        .filter(seasons::Column::MediaItemId.eq(media_item_id))
        .filter(seasons::Column::SeasonNumber.eq(s.season_number))
        .one(db)
        .await?
    {
        let id = existing.id.clone();
        let mut active: seasons::ActiveModel = existing.into();
        active.name = Set(s.name.clone());
        active.overview = Set(s.overview.clone());
        active.poster_url = Set(s.poster_url.clone());
        active.air_date = Set(s.air_date.clone());
        active.update(db).await?;
        return Ok(id);
    }

    let id = Uuid::new_v4().to_string();
    seasons::ActiveModel {
        id: Set(id.clone()),
        media_item_id: Set(media_item_id.to_string()),
        season_number: Set(s.season_number),
        name: Set(s.name.clone()),
        overview: Set(s.overview.clone()),
        poster_url: Set(s.poster_url.clone()),
        air_date: Set(s.air_date.clone()),
    }
    .insert(db)
    .await?;
    Ok(id)
}

async fn upsert_episode(
    db: &DatabaseConnection,
    media_item_id: &str,
    season_id: &str,
    ep: &tmdb::TmdbEpisodeSummary,
) -> Result<String> {
    if let Some(existing) = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(media_item_id))
        .filter(episodes::Column::SeasonNumber.eq(ep.season_number))
        .filter(episodes::Column::EpisodeNumber.eq(ep.episode_number))
        .one(db)
        .await?
    {
        let id = existing.id.clone();
        let mut active: episodes::ActiveModel = existing.into();
        active.title = Set(ep.title.clone());
        active.overview = Set(ep.overview.clone());
        active.air_date = Set(ep.air_date.clone());
        active.runtime_mins = Set(ep.runtime_mins);
        active.update(db).await?;
        return Ok(id);
    }

    let id = Uuid::new_v4().to_string();
    episodes::ActiveModel {
        id: Set(id.clone()),
        media_item_id: Set(media_item_id.to_string()),
        season_id: Set(season_id.to_string()),
        season_number: Set(ep.season_number),
        episode_number: Set(ep.episode_number),
        absolute_number: Set(None),
        title: Set(ep.title.clone()),
        overview: Set(ep.overview.clone()),
        air_date: Set(ep.air_date.clone()),
        runtime_mins: Set(ep.runtime_mins),
    }
    .insert(db)
    .await?;
    Ok(id)
}

async fn ensure_season_and_episode(
    db: &DatabaseConnection,
    media_item_id: &str,
    season_number: i32,
    episode_number: i32,
    absolute_number: Option<i32>,
) -> Result<String> {
    if let Some(existing) = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(media_item_id))
        .filter(episodes::Column::SeasonNumber.eq(season_number))
        .filter(episodes::Column::EpisodeNumber.eq(episode_number))
        .one(db)
        .await?
    {
        return Ok(existing.id);
    }

    let season_id = match seasons::Entity::find()
        .filter(seasons::Column::MediaItemId.eq(media_item_id))
        .filter(seasons::Column::SeasonNumber.eq(season_number))
        .one(db)
        .await?
    {
        Some(s) => s.id,
        None => {
            let sid = Uuid::new_v4().to_string();
            seasons::ActiveModel {
                id: Set(sid.clone()),
                media_item_id: Set(media_item_id.to_string()),
                season_number: Set(season_number),
                name: Set(Some(if season_number == 0 {
                    "Specials".to_string()
                } else {
                    format!("Season {season_number}")
                })),
                overview: Set(None),
                poster_url: Set(None),
                air_date: Set(None),
            }
            .insert(db)
            .await?;
            sid
        }
    };

    let ep_id = Uuid::new_v4().to_string();
    episodes::ActiveModel {
        id: Set(ep_id.clone()),
        media_item_id: Set(media_item_id.to_string()),
        season_id: Set(season_id),
        season_number: Set(season_number),
        episode_number: Set(episode_number),
        absolute_number: Set(absolute_number),
        title: Set(Some(format!("Episode {episode_number}"))),
        overview: Set(None),
        air_date: Set(None),
        runtime_mins: Set(None),
    }
    .insert(db)
    .await?;

    Ok(ep_id)
}

async fn upsert_media_item(
    db: &DatabaseConnection,
    media_type: MediaType,
    fallback_title: &str,
    fallback_year: Option<i32>,
    tmdb_hit: Option<tmdb::TmdbSearchResult>,
) -> Result<(String, bool)> {
    let now = Utc::now().fixed_offset();
    let type_str = media_type.as_str();

    if let Some(hit) = &tmdb_hit
        && let Some(existing) = media_items::Entity::find()
            .filter(media_items::Column::MediaType.eq(type_str))
            .filter(media_items::Column::TmdbId.eq(hit.tmdb_id))
            .one(db)
            .await?
    {
        return Ok((existing.id, true));
    }

    let title = tmdb_hit
        .as_ref()
        .map(|h| h.title.clone())
        .unwrap_or_else(|| fallback_title.to_string());
    let year = tmdb_hit.as_ref().and_then(|h| h.year).or(fallback_year);
    let sort_title = make_sort_title(&title);

    let existing_by_name = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq(type_str))
        .filter(media_items::Column::SortTitle.eq(&sort_title))
        .one(db)
        .await?;

    if let Some(existing) = existing_by_name
        && (existing.year == year || existing.year.is_none() || year.is_none())
    {
        if existing.tmdb_id.is_none()
            && let Some(hit) = tmdb_hit
        {
            let id = existing.id.clone();
            let mut active: media_items::ActiveModel = existing.into();
            active.tmdb_id = Set(Some(hit.tmdb_id));
            active.title = Set(hit.title);
            active.year = Set(hit.year.or(year));
            active.overview = Set(hit.overview);
            active.poster_url = Set(hit.poster_url);
            active.backdrop_url = Set(hit.backdrop_url);
            active.updated_at = Set(now);
            active.update(db).await?;
            return Ok((id, true));
        }
        return Ok((existing.id, false));
    }

    let enriched = tmdb_hit.is_some();
    let id = Uuid::new_v4().to_string();
    let series_type = if media_type == MediaType::Anime {
        "anime".to_string()
    } else {
        "standard".to_string()
    };
    media_items::ActiveModel {
        id: Set(id.clone()),
        media_type: Set(type_str.to_string()),
        tmdb_id: Set(tmdb_hit.as_ref().map(|h| h.tmdb_id)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        title: Set(title),
        sort_title: Set(sort_title),
        year: Set(year),
        overview: Set(tmdb_hit.as_ref().and_then(|h| h.overview.clone())),
        status: Set("released".to_string()),
        poster_url: Set(tmdb_hit.as_ref().and_then(|h| h.poster_url.clone())),
        backdrop_url: Set(tmdb_hit.as_ref().and_then(|h| h.backdrop_url.clone())),
        runtime_mins: Set(None),
        genres: Set(None),
        content_rating: Set(None),
        original_language: Set(None),
        in_cinemas_date: Set(None),
        digital_release_date: Set(None),
        physical_release_date: Set(None),
        minimum_availability: Set("released".to_string()),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        series_type: Set(series_type),
        use_season_folders: Set(true),
        tags_json: Set("[]".to_string()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    Ok((id, enriched))
}

#[allow(clippy::too_many_arguments)]
async fn upsert_version_target(
    db: &DatabaseConnection,
    media_item_id: &str,
    library: &libraries::Model,
    rf: &root_folders::Model,
    folder_path: &str,
    edition: Option<&str>,
    quality_profile_id: Option<&str>,
    label: &str,
    monitored: bool,
) -> Result<String> {
    let existing_list = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(media_item_id))
        .filter(version_targets::Column::LibraryId.eq(&library.id))
        .filter(version_targets::Column::FolderPath.eq(folder_path))
        .all(db)
        .await?;

    let ed_key = edition.unwrap_or("").trim().to_ascii_lowercase();
    if let Some(existing) = existing_list.into_iter().find(|t| {
        t.edition.as_deref().unwrap_or("").trim().to_ascii_lowercase() == ed_key
            && t.quality_profile_id.as_deref() == quality_profile_id
    }) {
        return Ok(existing.id);
    }

    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(id.clone()),
        media_item_id: Set(media_item_id.to_string()),
        library_id: Set(library.id.clone()),
        root_folder_id: Set(rf.id.clone()),
        label: Set(label.to_string()),
        folder_path: Set(folder_path.to_string()),
        quality_profile_id: Set(quality_profile_id.map(str::to_string)),
        monitored: Set(monitored),
        monitor_preset: Set(library.default_monitor_preset.clone()),
        edition: Set(edition.map(str::to_string)),
        minimum_availability: Set(None),
        tags_json: Set("[]".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    Ok(id)
}

async fn upsert_media_file(
    db: &DatabaseConnection,
    version_target_id: &str,
    episode_id: Option<&str>,
    root_path: &Path,
    file_path: &Path,
    probe_enabled: bool,
    pre_probed: Option<ProbedMediaInfo>,
) -> Result<()> {
    let rel = file_path
        .strip_prefix(root_path)
        .unwrap_or(file_path)
        .to_string_lossy()
        .replace('\\', "/");

    let size_bytes = std::fs::metadata(file_path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);

    if let Some(existing) = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(version_target_id))
        .filter(media_files::Column::RelativePath.eq(&rel))
        .one(db)
        .await?
    {
        let needs_episode_link = existing.episode_id.is_none() && episode_id.is_some();
        let needs_probe = probe_enabled
            && (existing.media_info_json.is_none() || existing.size_bytes != size_bytes);

        if needs_episode_link || needs_probe {
            let mut active: media_files::ActiveModel = existing.clone().into();
            if needs_episode_link {
                active.episode_id = Set(episode_id.map(str::to_string));
            }
            if needs_probe {
                let probed = match pre_probed {
                    Some(p) => Some(p),
                    None => mediainfo::probe_file(file_path).await,
                };
                if let Some(p) = probed {
                    let res = p.resolution.clone().or(existing.resolution.clone());
                    let tier = derive_quality_tier(
                        res.as_deref(),
                        existing.quality_source.as_deref(),
                    );
                    active.size_bytes = Set(size_bytes);
                    active.resolution = Set(res);
                    active.video_codec = Set(p.video_codec.clone().or(existing.video_codec));
                    active.hdr_format = Set(p.hdr_format.clone().or(existing.hdr_format));
                    active.audio_codec = Set(p.audio_codec.clone().or(existing.audio_codec));
                    active.audio_channels =
                        Set(p.audio_channels.clone().or(existing.audio_channels));
                    active.quality_tier = Set(tier.or(existing.quality_tier));
                    active.media_info_json = Set(serde_json::to_string(&p).ok());
                }
            }
            active.update(db).await?;
        }
        return Ok(());
    }

    let filename = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&rel)
        .to_string();
    let parsed = parse_release_name(&filename);

    let probed = match pre_probed {
        Some(p) => Some(p),
        None if probe_enabled => mediainfo::probe_file(file_path).await,
        None => None,
    };

    let resolution = probed
        .as_ref()
        .and_then(|p| p.resolution.clone())
        .or(parsed.resolution);
    let video_codec = probed
        .as_ref()
        .and_then(|p| p.video_codec.clone())
        .or(parsed.video_codec);
    let hdr_format = probed
        .as_ref()
        .and_then(|p| p.hdr_format.clone())
        .or(parsed.hdr_format);
    let audio_codec = probed
        .as_ref()
        .and_then(|p| p.audio_codec.clone())
        .or(parsed.audio_codec);
    let audio_channels = probed
        .as_ref()
        .and_then(|p| p.audio_channels.clone())
        .or(parsed.audio_channels);
    let media_info_json = probed
        .as_ref()
        .and_then(|p| serde_json::to_string(p).ok());

    let quality_tier = derive_quality_tier(
        resolution.as_deref(),
        parsed.quality_source.as_deref(),
    );

    media_files::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        version_target_id: Set(version_target_id.to_string()),
        episode_id: Set(episode_id.map(str::to_string)),
        relative_path: Set(rel),
        size_bytes: Set(size_bytes),
        resolution: Set(resolution),
        video_codec: Set(video_codec),
        hdr_format: Set(hdr_format),
        audio_codec: Set(audio_codec),
        audio_channels: Set(audio_channels),
        release_group: Set(parsed.release_group),
        quality_source: Set(parsed.quality_source),
        quality_tier: Set(quality_tier),
        custom_format_score: Set(None),
        edition: Set(parsed.edition),
        original_filename: Set(Some(filename)),
        media_info_json: Set(media_info_json),
        discovered_at: Set(Utc::now().fixed_offset()),
    }
    .insert(db)
    .await?;

    Ok(())
}

fn collect_video_files(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_video_files(&p, depth + 1, max_depth, out);
        } else if is_video_file(&p) {
            out.push(p);
        }
    }
}
