use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    crypto::SecretKey,
    db::entities::{
        collections, import_exclusions, libraries, media_files, media_items, root_folders,
        version_targets,
    },
    http_client::HttpClientFactory,
    library::tmdb::{self, TmdbCollectionPart},
};

fn make_sort_title(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    for prefix in ["the ", "an ", "a "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    lower
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CollectionPartView {
    pub tmdb_id: i32,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub release_date: Option<String>,
    pub in_library: bool,
    pub media_item_id: Option<String>,
    pub has_file: bool,
    pub monitored: bool,
    pub excluded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CollectionView {
    pub id: String,
    pub tmdb_id: i32,
    pub title: String,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub monitored: bool,
    pub library_id: Option<String>,
    pub root_folder_id: Option<String>,
    pub quality_profile_id: Option<String>,
    pub minimum_availability: String,
    pub search_on_add: bool,
    pub last_synced_at: Option<String>,
    pub total_parts: usize,
    pub in_library_count: usize,
    pub owned_count: usize,
    pub missing_count: usize,
    pub parts: Vec<CollectionPartView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AddedCollectionMovie {
    pub tmdb_id: i32,
    pub title: String,
    pub media_item_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CollectionSyncResult {
    pub collection_id: String,
    pub title: String,
    pub parts_count: usize,
    pub added_movies: Vec<AddedCollectionMovie>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CollectionBatchSyncResult {
    pub discovered: usize,
    pub synced: usize,
    pub added_movies: usize,
    pub errors: Vec<String>,
}

/// Scan `media_items` for movies with a `collection_tmdb_id` and ensure a row exists in `collections`.
pub async fn discover_collections_from_library(db: &DatabaseConnection) -> Result<usize> {
    let movies = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq("movies"))
        .filter(media_items::Column::CollectionTmdbId.is_not_null())
        .all(db)
        .await?;

    if movies.is_empty() {
        return Ok(0);
    }

    let existing_tmdb_ids: HashSet<i32> = collections::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .map(|c| c.tmdb_id)
        .collect();

    // Map media_item_id -> library_id from version_targets so newly discovered collections inherit
    // the library where their first movie already lives.
    let vts = version_targets::Entity::find().all(db).await?;
    let mut item_to_vt: HashMap<String, version_targets::Model> = HashMap::new();
    for vt in vts {
        item_to_vt.entry(vt.media_item_id.clone()).or_insert(vt);
    }

    let mut discovered_by_tmdb: HashMap<i32, &media_items::Model> = HashMap::new();
    for m in &movies {
        if let Some(cid) = m.collection_tmdb_id
            && !existing_tmdb_ids.contains(&cid)
        {
            discovered_by_tmdb.entry(cid).or_insert(m);
        }
    }

    let now = Utc::now().fixed_offset();
    let mut created = 0usize;
    for (cid, sample_movie) in discovered_by_tmdb {
        let title = sample_movie
            .collection_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Collection #{cid}"));
        let vt = item_to_vt.get(&sample_movie.id);
        let insert_res = collections::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            tmdb_id: Set(cid),
            title: Set(title),
            overview: Set(None),
            poster_url: Set(sample_movie.poster_url.clone()),
            backdrop_url: Set(sample_movie.backdrop_url.clone()),
            monitored: Set(false),
            library_id: Set(vt.map(|v| v.library_id.clone())),
            root_folder_id: Set(vt.map(|v| v.root_folder_id.clone())),
            quality_profile_id: Set(vt.and_then(|v| v.quality_profile_id.clone())),
            minimum_availability: Set(sample_movie.minimum_availability.clone()),
            search_on_add: Set(true),
            parts_json: Set("[]".to_string()),
            last_synced_at: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await;
        if insert_res.is_ok() {
            created += 1;
        }
    }

    Ok(created)
}

/// List all collections enriched with live library membership, file presence, and exclusion state.
pub async fn list_collections_enriched(db: &DatabaseConnection) -> Result<Vec<CollectionView>> {
    let _ = discover_collections_from_library(db).await;

    let rows = collections::Entity::find()
        .order_by_asc(collections::Column::Title)
        .all(db)
        .await?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let movies = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq("movies"))
        .all(db)
        .await?;
    let mut movie_by_tmdb: HashMap<i32, &media_items::Model> = HashMap::new();
    let mut local_by_collection: HashMap<i32, Vec<&media_items::Model>> = HashMap::new();
    for m in &movies {
        if let Some(tid) = m.tmdb_id {
            movie_by_tmdb.insert(tid, m);
        }
        if let Some(cid) = m.collection_tmdb_id {
            local_by_collection.entry(cid).or_default().push(m);
        }
    }

    let vts: Vec<(String, String, bool)> = version_targets::Entity::find()
        .select_only()
        .column(version_targets::Column::Id)
        .column(version_targets::Column::MediaItemId)
        .column(version_targets::Column::Monitored)
        .into_tuple()
        .all(db)
        .await?;
    let file_vt_ids: Vec<String> = media_files::Entity::find()
        .select_only()
        .column(media_files::Column::VersionTargetId)
        .into_tuple()
        .all(db)
        .await?;
    let vt_has_file: HashSet<String> = file_vt_ids.into_iter().collect();
    let mut item_has_file: HashSet<String> = HashSet::new();
    let mut item_monitored: HashSet<String> = HashSet::new();
    for (vt_id, item_id, monitored) in vts {
        if vt_has_file.contains(&vt_id) {
            item_has_file.insert(item_id.clone());
        }
        if monitored {
            item_monitored.insert(item_id);
        }
    }

    let excluded_tmdb_ids: HashSet<i32> = import_exclusions::Entity::find()
        .filter(import_exclusions::Column::MediaType.eq("movies"))
        .all(db)
        .await?
        .into_iter()
        .map(|e| e.tmdb_id)
        .collect();

    let mut out = Vec::with_capacity(rows.len());
    for col in rows {
        let mut raw_parts: Vec<TmdbCollectionPart> =
            serde_json::from_str(&col.parts_json).unwrap_or_default();

        // Merge any local library movies assigned to this collection even if TMDB hasn't synced yet.
        let mut seen_tmdb: HashSet<i32> = raw_parts.iter().map(|p| p.tmdb_id).collect();
        if let Some(locals) = local_by_collection.get(&col.tmdb_id) {
            for m in locals {
                if let Some(tid) = m.tmdb_id
                    && seen_tmdb.insert(tid)
                {
                    raw_parts.push(TmdbCollectionPart {
                        tmdb_id: tid,
                        title: m.title.clone(),
                        year: m.year,
                        overview: m.overview.clone(),
                        poster_url: m.poster_url.clone(),
                        release_date: m
                            .in_cinemas_date
                            .clone()
                            .or_else(|| m.digital_release_date.clone()),
                    });
                }
            }
        }
        raw_parts.sort_by(|a, b| {
            a.year
                .unwrap_or(9999)
                .cmp(&b.year.unwrap_or(9999))
                .then_with(|| a.title.cmp(&b.title))
        });

        let mut parts = Vec::with_capacity(raw_parts.len());
        let mut in_library_count = 0usize;
        let mut owned_count = 0usize;
        let mut missing_count = 0usize;

        for p in raw_parts {
            let local = movie_by_tmdb.get(&p.tmdb_id).copied();
            let in_library = local.is_some();
            let media_item_id = local.map(|m| m.id.clone());
            let has_file = local.is_some_and(|m| item_has_file.contains(&m.id));
            let monitored = local.is_some_and(|m| item_monitored.contains(&m.id));
            let excluded = excluded_tmdb_ids.contains(&p.tmdb_id);
            if in_library {
                in_library_count += 1;
            } else if !excluded {
                missing_count += 1;
            }
            if has_file {
                owned_count += 1;
            }
            parts.push(CollectionPartView {
                tmdb_id: p.tmdb_id,
                title: p.title,
                year: p.year,
                overview: p.overview,
                poster_url: p.poster_url,
                release_date: p.release_date,
                in_library,
                media_item_id,
                has_file,
                monitored,
                excluded,
            });
        }

        out.push(CollectionView {
            id: col.id,
            tmdb_id: col.tmdb_id,
            title: col.title,
            overview: col.overview,
            poster_url: col.poster_url,
            backdrop_url: col.backdrop_url,
            monitored: col.monitored,
            library_id: col.library_id,
            root_folder_id: col.root_folder_id,
            quality_profile_id: col.quality_profile_id,
            minimum_availability: col.minimum_availability,
            search_on_add: col.search_on_add,
            last_synced_at: col.last_synced_at.map(|d| d.to_rfc3339()),
            total_parts: parts.len(),
            in_library_count,
            owned_count,
            missing_count,
            parts,
        });
    }

    Ok(out)
}

/// Sync a single collection from TMDB. If `monitored` is true, automatically adds missing non-excluded movies.
pub async fn sync_collection(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    collection_id: &str,
) -> Result<CollectionSyncResult> {
    let col = collections::Entity::find_by_id(collection_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Collection not found"))?;

    let api_key = tmdb::load_api_key(db, secret_key)
        .await?
        .ok_or_else(|| anyhow::anyhow!("TMDB API key is not configured"))?;
    let base_url = tmdb::load_base_url(db, secret_key).await;
    let prefs = tmdb::load_preferences(db, secret_key)
        .await
        .unwrap_or_default();

    let details =
        tmdb::get_collection_details(http, &base_url, &api_key, col.tmdb_id, &prefs).await?;
    let parts_count = details.parts.len();
    let now = Utc::now().fixed_offset();
    let is_monitored = col.monitored;

    let mut active: collections::ActiveModel = col.into();
    active.title = Set(details.title.clone());
    active.overview = Set(details.overview);
    if details.poster_url.is_some() {
        active.poster_url = Set(details.poster_url);
    }
    if details.backdrop_url.is_some() {
        active.backdrop_url = Set(details.backdrop_url);
    }
    active.parts_json =
        Set(serde_json::to_string(&details.parts).unwrap_or_else(|_| "[]".to_string()));
    active.last_synced_at = Set(Some(now));
    active.updated_at = Set(now);
    active.update(db).await?;

    let added_movies = if is_monitored {
        add_missing_movies(db, secret_key, http, collection_id, None)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    Ok(CollectionSyncResult {
        collection_id: collection_id.to_string(),
        title: details.title,
        parts_count,
        added_movies,
    })
}

/// Discover new collections from library movies and sync collections from TMDB.
pub async fn sync_all_collections(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    include_unmonitored: bool,
) -> Result<CollectionBatchSyncResult> {
    let discovered = discover_collections_from_library(db).await?;
    if tmdb::load_api_key(db, secret_key).await?.is_none() {
        return Ok(CollectionBatchSyncResult {
            discovered,
            synced: 0,
            added_movies: 0,
            errors: vec!["TMDB API key is not configured".to_string()],
        });
    }

    let cols = collections::Entity::find()
        .order_by_asc(collections::Column::Title)
        .all(db)
        .await?;

    let mut synced = 0usize;
    let mut added_movies = 0usize;
    let mut errors = Vec::new();

    for col in cols {
        if !include_unmonitored && !col.monitored {
            continue;
        }
        match sync_collection(db, secret_key, http, &col.id).await {
            Ok(res) => {
                synced += 1;
                added_movies += res.added_movies.len();
            }
            Err(err) => {
                errors.push(format!("{}: {err}", col.title));
            }
        }
    }

    Ok(CollectionBatchSyncResult {
        discovered,
        synced,
        added_movies,
        errors,
    })
}

/// Add missing (non-excluded) movies from a collection into the configured movie library.
pub async fn add_missing_movies(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    collection_id: &str,
    only_tmdb_ids: Option<Vec<i32>>,
) -> Result<Vec<AddedCollectionMovie>> {
    let col = collections::Entity::find_by_id(collection_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Collection not found"))?;

    let parts: Vec<TmdbCollectionPart> = serde_json::from_str(&col.parts_json).unwrap_or_default();
    if parts.is_empty() {
        return Ok(Vec::new());
    }

    // Resolve target movie library (collection setting -> first enabled movie library)
    let target_lib = if let Some(ref lid) = col.library_id {
        libraries::Entity::find_by_id(lid).one(db).await?
    } else {
        None
    };
    let target_lib = match target_lib {
        Some(l) => l,
        None => libraries::Entity::find()
            .filter(libraries::Column::MediaType.eq("movies"))
            .filter(libraries::Column::Enabled.eq(true))
            .order_by_asc(libraries::Column::Name)
            .one(db)
            .await?
            .ok_or_else(|| anyhow::anyhow!("No enabled movie library found for collection"))?,
    };

    let target_rf_id = if let Some(ref rf_id) = col.root_folder_id {
        rf_id.clone()
    } else {
        let rfs = root_folders::Entity::find()
            .filter(root_folders::Column::LibraryId.eq(&target_lib.id))
            .all(db)
            .await?;
        rfs.iter()
            .find(|r| r.is_default)
            .or_else(|| rfs.first())
            .map(|r| r.id.clone())
            .ok_or_else(|| anyhow::anyhow!("Movie library has no root folder configured"))?
    };
    let target_qp_id = col
        .quality_profile_id
        .clone()
        .or_else(|| target_lib.default_quality_profile_id.clone());
    let min_avail = if col.minimum_availability.trim().is_empty() {
        target_lib.default_minimum_availability.clone()
    } else {
        col.minimum_availability.clone()
    };

    let existing_tmdb_ids: HashSet<i32> = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq("movies"))
        .all(db)
        .await?
        .into_iter()
        .filter_map(|m| m.tmdb_id)
        .collect();
    let excluded_tmdb_ids: HashSet<i32> = import_exclusions::Entity::find()
        .filter(import_exclusions::Column::MediaType.eq("movies"))
        .all(db)
        .await?
        .into_iter()
        .map(|e| e.tmdb_id)
        .collect();

    let api_key = tmdb::load_api_key(db, secret_key).await.ok().flatten();
    let base_url = tmdb::load_base_url(db, secret_key).await;
    let prefs = tmdb::load_preferences(db, secret_key)
        .await
        .unwrap_or_default();

    let only_set: Option<HashSet<i32>> = only_tmdb_ids.map(|v| v.into_iter().collect());
    let mut added = Vec::new();
    let now = Utc::now().fixed_offset();

    for part in parts {
        if let Some(ref filter) = only_set
            && !filter.contains(&part.tmdb_id)
        {
            continue;
        }
        if existing_tmdb_ids.contains(&part.tmdb_id) || excluded_tmdb_ids.contains(&part.tmdb_id) {
            continue;
        }

        // Enrich with full TMDB movie details if API key is configured
        let details = if let Some(ref key) = api_key {
            tmdb::movie_details_with_prefs(http, &base_url, key, part.tmdb_id, &prefs)
                .await
                .ok()
        } else {
            None
        };

        let title = details
            .as_ref()
            .map(|d| d.title.clone())
            .unwrap_or_else(|| part.title.clone());
        let year = details.as_ref().and_then(|d| d.year).or(part.year);
        let overview = details
            .as_ref()
            .and_then(|d| d.overview.clone())
            .or(part.overview.clone());
        let poster_url = details
            .as_ref()
            .and_then(|d| d.poster_url.clone())
            .or(part.poster_url.clone());
        let backdrop_url = details.as_ref().and_then(|d| d.backdrop_url.clone());
        let status = details
            .as_ref()
            .map(|d| d.status.clone())
            .unwrap_or_else(|| "released".to_string());
        let genres = details
            .as_ref()
            .filter(|d| !d.genres.is_empty())
            .and_then(|d| serde_json::to_string(&d.genres).ok());

        let item_id = Uuid::new_v4().to_string();
        let inserted = media_items::ActiveModel {
            id: Set(item_id.clone()),
            media_type: Set("movies".to_string()),
            tmdb_id: Set(Some(part.tmdb_id)),
            tvdb_id: Set(None),
            imdb_id: Set(details.as_ref().and_then(|d| d.imdb_id.clone())),
            title: Set(title.clone()),
            sort_title: Set(make_sort_title(&title)),
            year: Set(year),
            overview: Set(overview),
            status: Set(status),
            poster_url: Set(poster_url),
            backdrop_url: Set(backdrop_url),
            runtime_mins: Set(details.as_ref().and_then(|d| d.runtime_mins)),
            genres: Set(genres),
            content_rating: Set(details.as_ref().and_then(|d| d.content_rating.clone())),
            original_language: Set(details.as_ref().and_then(|d| d.original_language.clone())),
            in_cinemas_date: Set(details.as_ref().and_then(|d| d.in_cinemas_date.clone())),
            digital_release_date: Set(details
                .as_ref()
                .and_then(|d| d.digital_release_date.clone())),
            physical_release_date: Set(details
                .as_ref()
                .and_then(|d| d.physical_release_date.clone())),
            minimum_availability: Set(min_avail.clone()),
            collection_tmdb_id: Set(Some(col.tmdb_id)),
            collection_name: Set(Some(col.title.clone())),
            series_type: Set("standard".to_string()),
            use_season_folders: Set(false),
            broadcast_type: Set(None),
            network_name: Set(None),
            tvmaze_id: Set(None),
            anilist_id: Set(None),
            anidb_id: Set(None),
            mal_id: Set(None),
            episode_ordering: Set("aired".to_string()),
            tmdb_episode_group_id: Set(None),
            aliases_json: Set("[]".to_string()),
            tags_json: Set(target_lib.default_tags_json.clone()),
            last_metadata_sync_at: Set(Some(now)),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await;

        if let Err(err) = inserted {
            tracing::warn!(error = %err, tmdb_id = part.tmdb_id, "Failed to insert collection movie");
            continue;
        }

        let folder_path = match year {
            Some(y) => format!("{title} ({y})"),
            None => title.clone(),
        };
        let _ = version_targets::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            media_item_id: Set(item_id.clone()),
            library_id: Set(target_lib.id.clone()),
            root_folder_id: Set(target_rf_id.clone()),
            label: Set(target_lib.name.clone()),
            folder_path: Set(folder_path),
            quality_profile_id: Set(target_qp_id.clone()),
            monitored: Set(true),
            monitor_preset: Set(target_lib.default_monitor_preset.clone()),
            edition: Set(None),
            minimum_availability: Set(Some(min_avail.clone())),
            tags_json: Set("[]".to_string()),
            cutoff_met: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await;

        added.push(AddedCollectionMovie {
            tmdb_id: part.tmdb_id,
            title,
            media_item_id: item_id,
        });
    }

    if only_set.is_some() && added.is_empty() {
        bail!("Requested movie is already in your library or excluded");
    }

    Ok(added)
}
