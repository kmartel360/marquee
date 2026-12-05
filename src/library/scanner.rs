use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    crypto::SecretKey,
    db::entities::{libraries, media_files, media_items, root_folders, version_targets},
    http_client::HttpClientFactory,
    library::{
        MediaType,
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

/// Non-destructive, read-only scan of a single library's root folders.
pub async fn scan_library(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    library: &libraries::Model,
) -> Result<ScanSummary> {
    let mut summary = ScanSummary {
        libraries_scanned: 1,
        ..Default::default()
    };

    let Some(media_type) = MediaType::parse(&library.media_type) else {
        return Ok(summary);
    };

    // Phase 1A actively scans video libraries (movies, tv, anime); non-video libraries
    // (music, books, audiobooks) are stored and ready for future phase scanners.
    if !media_type.is_video() {
        return Ok(summary);
    }

    let roots = root_folders::Entity::find()
        .filter(root_folders::Column::LibraryId.eq(&library.id))
        .all(db)
        .await?;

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
                    tmdb_key.as_deref(),
                    &tmdb_base,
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
                    tmdb_key.as_deref(),
                    &tmdb_base,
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
    tmdb_key: Option<&str>,
    tmdb_base: &str,
    summary: &mut ScanSummary,
) -> Result<()> {
    let mut files = Vec::new();
    collect_video_files(root_path, 0, 3, &mut files);

    // Group files by their immediate movie folder (or file stem if directly inside root).
    let mut grouped: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for f in files {
        let folder = f
            .parent()
            .filter(|p| *p != root_path)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| f.clone());
        grouped.entry(folder).or_default().push(f);
    }

    for (folder, movie_files) in grouped {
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
            tmdb_hit,
        )
        .await?;
        summary.items_discovered += 1;
        if enriched {
            summary.tmdb_enriched += 1;
        }

        let target_id = upsert_version_target(
            db,
            &item_id,
            library,
            rf,
            &folder.to_string_lossy(),
            parsed.edition.as_deref(),
        )
        .await?;

        for file_path in movie_files {
            upsert_media_file(db, &target_id, root_path, &file_path).await?;
            summary.files_indexed += 1;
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
    tmdb_key: Option<&str>,
    tmdb_base: &str,
    summary: &mut ScanSummary,
) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(root_path) else {
        return Ok(());
    };

    for entry in entries.flatten() {
        let show_dir = entry.path();
        if !show_dir.is_dir() {
            continue;
        }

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

        let tmdb_hit = match tmdb_key {
            Some(key) => tmdb::search_tv(http, tmdb_base, key, &fallback_title, parsed.year)
                .await
                .ok()
                .and_then(|mut list| list.drain(..).next()),
            None => None,
        };

        let (item_id, enriched) =
            upsert_media_item(db, media_type, &fallback_title, parsed.year, tmdb_hit).await?;
        summary.items_discovered += 1;
        if enriched {
            summary.tmdb_enriched += 1;
        }

        let target_id = upsert_version_target(
            db,
            &item_id,
            library,
            rf,
            &show_dir.to_string_lossy(),
            None,
        )
        .await?;

        for ep_file in episode_files {
            upsert_media_file(db, &target_id, root_path, &ep_file).await?;
            summary.files_indexed += 1;
        }
    }

    Ok(())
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

    // 1. Deduplicate by (media_type, tmdb_id) so 1080p + 4K libraries share ONE media_item!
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

    // 2. Fallback deduplication by (media_type, sort_title, year) when TMDB isn't configured.
    let existing_by_name = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq(type_str))
        .filter(media_items::Column::SortTitle.eq(&sort_title))
        .one(db)
        .await?;

    if let Some(existing) = existing_by_name
        && (existing.year == year || existing.year.is_none() || year.is_none())
    {
        // Enrich existing un-matched item if we now have a TMDB hit.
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
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    Ok((id, enriched))
}

async fn upsert_version_target(
    db: &DatabaseConnection,
    media_item_id: &str,
    library: &libraries::Model,
    rf: &root_folders::Model,
    folder_path: &str,
    edition: Option<&str>,
) -> Result<String> {
    if let Some(existing) = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(media_item_id))
        .filter(version_targets::Column::LibraryId.eq(&library.id))
        .filter(version_targets::Column::FolderPath.eq(folder_path))
        .one(db)
        .await?
    {
        return Ok(existing.id);
    }

    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(id.clone()),
        media_item_id: Set(media_item_id.to_string()),
        library_id: Set(library.id.clone()),
        root_folder_id: Set(rf.id.clone()),
        label: Set(library.default_tier.clone()),
        folder_path: Set(folder_path.to_string()),
        quality_profile_id: Set(None),
        monitored: Set(true),
        monitor_preset: Set("all".to_string()),
        edition: Set(edition.map(str::to_string)),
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
    root_path: &Path,
    file_path: &Path,
) -> Result<()> {
    let rel = file_path
        .strip_prefix(root_path)
        .unwrap_or(file_path)
        .to_string_lossy()
        .replace('\\', "/");

    if media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(version_target_id))
        .filter(media_files::Column::RelativePath.eq(&rel))
        .one(db)
        .await?
        .is_some()
    {
        return Ok(());
    }

    let filename = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&rel);
    let parsed = parse_release_name(filename);
    let size_bytes = std::fs::metadata(file_path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);

    media_files::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        version_target_id: Set(version_target_id.to_string()),
        episode_id: Set(None),
        relative_path: Set(rel),
        size_bytes: Set(size_bytes),
        resolution: Set(parsed.resolution),
        video_codec: Set(parsed.video_codec),
        hdr_format: Set(parsed.hdr_format),
        audio_codec: Set(parsed.audio_codec),
        audio_channels: Set(parsed.audio_channels),
        release_group: Set(parsed.release_group),
        quality_source: Set(parsed.quality_source),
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
