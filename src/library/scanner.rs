use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    crypto::SecretKey,
    db::entities::{
        episodes, import_exclusions, libraries, media_files, media_items, quality_profiles,
        root_folders, seasons, version_targets,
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
    pub files_pruned: usize,
    pub tmdb_enriched: usize,
    pub unmatched_count: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RescanItemSummary {
    pub folders_scanned: usize,
    pub files_indexed: usize,
    pub files_pruned: usize,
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

/// Remove a deleted library's lock entry so the map doesn't grow unboundedly.
pub fn remove_library_scan_lock(library_id: &str) {
    // Only remove if no one else holds a strong reference (best-effort cleanup).
    if let Some(map) = LIBRARY_SCAN_LOCKS.get()
        && let Ok(mut guard) = map.lock()
        && let Some(arc) = guard.get(library_id)
        && std::sync::Arc::strong_count(arc) == 1
    {
        guard.remove(library_id);
    }
}

static LIBRARY_SCAN_LOCKS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
> = std::sync::OnceLock::new();

/// Per-library mutex table preventing overlapping scans from racing on SELECT-then-INSERT.
fn library_scan_lock(library_id: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    let map = LIBRARY_SCAN_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().expect("scan lock map poisoned");
    guard
        .entry(library_id.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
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
    let lock = library_scan_lock(&library.id);
    let _scan_guard = lock.lock().await;
    tracing::info!(library = %library.name, media_type = %library.media_type, "starting library scan");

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
    let probe_enabled = is_probe_enabled(db, secret_key).await;
    let tmdb_key = tmdb::load_api_key(db, secret_key).await.ok().flatten();
    let tmdb_base = tmdb::load_base_url(db, secret_key).await;
    let tmdb_prefs = tmdb::load_preferences(db, secret_key)
        .await
        .unwrap_or_default();
    let unmonitor_deleted = crate::library::media_management::load_config(db, secret_key)
        .await
        .map(|c| c.unmonitor_deleted_media)
        .unwrap_or(false);
    let excluded_tmdb_ids: HashSet<i32> = import_exclusions::Entity::find()
        .filter(import_exclusions::Column::MediaType.eq(media_type.as_str()))
        .all(db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.tmdb_id)
        .collect();

    for rf in roots {
        let root_path = Path::new(&rf.path);
        let folder_health = crate::library::fs::inspect_path_async(rf.path.clone()).await;
        let folder_issue_key = format!("root_folder:{}", rf.id);
        if !folder_health.exists || !folder_health.readable {
            tracing::warn!(path = %rf.path, "root folder missing or unreadable during scan");
            crate::notifications::dispatch_health_issue(
                db,
                secret_key,
                http,
                &folder_issue_key,
                format!("Library folder unavailable: {}", library.name),
                format!("Root folder '{}' is missing or unreadable.", rf.path),
                vec![
                    ("Library", library.name.clone()),
                    ("Path", rf.path.clone()),
                ],
            )
            .await;
            continue;
        } else if root_has_indexed_files(db, &rf.id).await?
            && is_root_dir_empty(root_path.to_path_buf()).await == Some(true)
        {
            tracing::warn!(
                path = %rf.path,
                library = %library.name,
                "root folder is completely empty despite having indexed files (possible unmounted share); skipping prune and scan"
            );
            crate::notifications::dispatch_health_issue(
                db,
                secret_key,
                http,
                &folder_issue_key,
                format!("Library folder appears unmounted: {}", library.name),
                format!(
                    "Root folder '{}' is completely empty despite having indexed media. Scan and missing-file pruning were skipped to protect your library.",
                    rf.path
                ),
                vec![
                    ("Library", library.name.clone()),
                    ("Path", rf.path.clone()),
                ],
            )
            .await;
            continue;
        } else if !folder_health.writable {
            tracing::warn!(path = %rf.path, "root folder is not writable during scan");
            crate::notifications::dispatch_health_issue(
                db,
                secret_key,
                http,
                &folder_issue_key,
                format!("Library folder not writable: {}", library.name),
                format!("Root folder '{}' is readable but not writable.", rf.path),
                vec![
                    ("Library", library.name.clone()),
                    ("Path", rf.path.clone()),
                ],
            )
            .await;
        } else {
            crate::notifications::clear_health_issue(&folder_issue_key);
        }

        // Reconcile previously indexed files that no longer exist on disk before scanning,
        // so moved/renamed folders can be reused cleanly without leaving ghost file records.
        // Defer `unmonitor_deleted_media` until *after* scanning so renamed/moved files don't
        // get permanently unmonitored.
        let pruned_info = prune_missing_files_for_root(db, &rf.id, root_path).await?;
        summary.files_pruned += pruned_info.pruned_count;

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
                    &tmdb_prefs,
                    &excluded_tmdb_ids,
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
                    &tmdb_prefs,
                    &excluded_tmdb_ids,
                    progress,
                    &mut summary,
                )
                .await?;
            }
            _ => {}
        }

        if unmonitor_deleted {
            apply_deferred_unmonitor(db, &pruned_info).await?;
        }

        // Clean up any stale duplicate empty version targets whose old folders no longer exist.
        cleanup_stale_duplicate_targets_for_root(db, &rf.id).await?;
    }

    summary.unmatched_count = count_unmatched_for_library(db, &library.id, media_type)
        .await
        .unwrap_or(0);

    tracing::info!(
        library = %library.name,
        items = summary.items_discovered,
        files = summary.files_indexed,
        files_pruned = summary.files_pruned,
        tmdb_enriched = summary.tmdb_enriched,
        unmatched = summary.unmatched_count,
        "completed library scan"
    );

    crate::library::lifecycle::invalidate_cutoff_met_for_library(db, &library.id).await;

    Ok(summary)
}

async fn count_unmatched_for_library(
    db: &DatabaseConnection,
    library_id: &str,
    media_type: MediaType,
) -> Result<usize> {
    use sea_orm::PaginatorTrait;

    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::LibraryId.eq(library_id))
        .all(db)
        .await?;
    if targets.is_empty() {
        return Ok(0);
    }

    let item_ids: Vec<String> = targets
        .iter()
        .map(|t| t.media_item_id.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let target_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();

    let mut unmatched_items = 0usize;
    for chunk in item_ids.chunks(500) {
        let count = media_items::Entity::find()
            .filter(media_items::Column::Id.is_in(chunk.iter().cloned()))
            .filter(media_items::Column::TmdbId.is_null())
            .count(db)
            .await?;
        unmatched_items += count as usize;
    }

    let mut unmatched_files = 0usize;
    if !matches!(media_type, MediaType::Movies) {
        for chunk in target_ids.chunks(500) {
            let count = media_files::Entity::find()
                .filter(media_files::Column::VersionTargetId.is_in(chunk.iter().cloned()))
                .filter(media_files::Column::EpisodeId.is_null())
                .count(db)
                .await?;
            unmatched_files += count as usize;
        }
    }

    Ok(unmatched_items + unmatched_files)
}

async fn is_probe_enabled(db: &DatabaseConnection, secret_key: &SecretKey) -> bool {
    let mm_cfg = crate::library::media_management::load_config(db, secret_key)
        .await
        .unwrap_or_default();
    mm_cfg.use_ffprobe && mediainfo::ffprobe_available().await
}

/// Rescan only the folder(s) belonging to a single `media_item` (all of its version targets),
/// pruning missing files and indexing any new/updated files without scanning the entire library.
pub async fn rescan_media_item(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    media_item_id: &str,
) -> Result<RescanItemSummary> {
    let Some(item) = media_items::Entity::find_by_id(media_item_id)
        .one(db)
        .await?
    else {
        anyhow::bail!("Media item not found");
    };

    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .all(db)
        .await?;

    let mut summary = RescanItemSummary::default();
    if targets.is_empty() {
        return Ok(summary);
    }

    let media_type = MediaType::parse(&item.media_type).unwrap_or(MediaType::Movies);
    let all_profiles = quality_profiles::Entity::find().all(db).await?;
    let probe_enabled = is_probe_enabled(db, secret_key).await;
    let unmonitor_deleted = crate::library::media_management::load_config(db, secret_key)
        .await
        .map(|c| c.unmonitor_deleted_media)
        .unwrap_or(false);

    let mut lib_ids: Vec<String> = targets.iter().map(|t| t.library_id.clone()).collect();
    lib_ids.sort();
    lib_ids.dedup();
    // Acquire per-library scan locks in deterministic sorted order to prevent racing with `scan_library`.
    let lock_arcs: Vec<std::sync::Arc<tokio::sync::Mutex<()>>> =
        lib_ids.iter().map(|id| library_scan_lock(id)).collect();
    let mut _scan_guards = Vec::with_capacity(lock_arcs.len());
    for arc in &lock_arcs {
        _scan_guards.push(arc.lock().await);
    }

    let rf_ids: Vec<String> = targets.iter().map(|t| t.root_folder_id.clone()).collect();

    let libs_map: std::collections::HashMap<String, libraries::Model> =
        libraries::Entity::find()
            .filter(libraries::Column::Id.is_in(lib_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|l| (l.id.clone(), l))
            .collect();

    let rfs_map: std::collections::HashMap<String, root_folders::Model> =
        root_folders::Entity::find()
            .filter(root_folders::Column::Id.is_in(rf_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect();

    // 1. Prune missing files for each version target (only when its root folder is mounted/readable).
    let mut pruned_info = PrunedRootInfo {
        pruned_count: 0,
        pruned_movie_targets: HashSet::new(),
        pruned_episode_targets: HashSet::new(),
    };
    for target in &targets {
        let Some(rf) = rfs_map.get(&target.root_folder_id) else {
            continue;
        };
        let root_path = Path::new(&rf.path);
        let rf_health = crate::library::fs::inspect_path_async(rf.path.clone()).await;
        if !rf_health.is_dir || !rf_health.readable {
            tracing::warn!(path = %rf.path, "root folder missing or unreadable during item rescan");
            continue;
        }
        if is_root_dir_empty(root_path.to_path_buf()).await == Some(true)
            && root_has_indexed_files(db, &rf.id).await.unwrap_or(false)
        {
            tracing::warn!(
                path = %rf.path,
                "root folder is completely empty during item rescan (possible unmounted share); skipping prune"
            );
            continue;
        }
        let existing_files = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(&target.id))
            .all(db)
            .await?;
        for f in existing_files {
            let exists = tokio::fs::metadata(root_path.join(&f.relative_path))
                .await
                .map(|m| m.is_file())
                .unwrap_or(false);
            if !exists {
                media_files::Entity::delete_by_id(&f.id).exec(db).await?;
                summary.files_pruned += 1;
                pruned_info.pruned_count += 1;
                if let Some(ep_id) = f.episode_id {
                    pruned_info
                        .pruned_episode_targets
                        .insert((f.version_target_id, ep_id));
                } else {
                    pruned_info.pruned_movie_targets.insert(f.version_target_id);
                }
            }
        }
    }

    // 2. Rescan each unique (library_id, root_folder_id, folder_path) for this item.
    let mut visited_folders: std::collections::HashSet<(String, String, String)> =
        std::collections::HashSet::new();
    let mut touched_root_ids: std::collections::HashSet<String> =
        std::collections::HashSet::new();

    for target in &targets {
        let Some(library) = libs_map.get(&target.library_id) else {
            continue;
        };
        let Some(rf) = rfs_map.get(&target.root_folder_id) else {
            continue;
        };
        let root_path = Path::new(&rf.path);
        if !root_path.is_dir() || std::fs::read_dir(root_path).is_err() {
            continue;
        }
        touched_root_ids.insert(rf.id.clone());

        let folder_key = (
            library.id.clone(),
            rf.id.clone(),
            target.folder_path.clone(),
        );
        if !visited_folders.insert(folder_key) {
            continue;
        }

        let folder = PathBuf::from(&target.folder_path);
        if !folder.exists() {
            continue;
        }
        summary.folders_scanned += 1;

        match media_type {
            MediaType::Movies => {
                let movie_files = if folder.is_dir() {
                    let f = folder.clone();
                    tokio::task::spawn_blocking(move || collect_video_files_root(&f, 2))
                        .await
                        .unwrap_or_default()
                } else if folder.is_file() && is_video_file(&folder) {
                    vec![folder.clone()]
                } else {
                    Vec::new()
                };
                if movie_files.is_empty() {
                    continue;
                }

                let hint_name = folder
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&item.title);
                let parsed = parse_release_name(hint_name);

                type VersionBucketKey = (String, Option<String>, String);
                type VersionBucketValue = (
                    Option<String>,
                    Option<String>,
                    Option<String>,
                    Vec<(PathBuf, Option<ProbedMediaInfo>)>,
                );
                let mut version_buckets: BTreeMap<VersionBucketKey, VersionBucketValue> =
                    BTreeMap::new();

                let is_multi_file_folder = movie_files.len() > 1;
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

                    let matched_profile = resolve_scan_profile(
                        library,
                        &all_profiles,
                        "movies",
                        tier.as_deref(),
                        is_multi_file_folder,
                    );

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

                let multi_bucket = version_buckets.len() > 1;
                for ((_, _, res_key), (edition, profile_id, label_hint, bucket_files)) in
                    version_buckets
                {
                    let mut label =
                        derive_version_label(label_hint.as_deref(), None, &library.name);
                    if multi_bucket
                        && !res_key.is_empty()
                        && !label.to_ascii_lowercase().contains(&res_key)
                    {
                        label = format!("{label} ({res_key})");
                    }
                    let (target_id, _) = upsert_version_target(
                        db,
                        &item.id,
                        library,
                        rf,
                        &folder.to_string_lossy(),
                        edition.as_deref(),
                        profile_id.as_deref(),
                        &label,
                        target.monitored,
                        !multi_bucket,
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
            MediaType::Tv | MediaType::Anime => {
                if !folder.is_dir() {
                    continue;
                }
                let f = folder.clone();
                let episode_files =
                    tokio::task::spawn_blocking(move || collect_video_files_root(&f, 3))
                        .await
                        .unwrap_or_default();
                for ep_file in episode_files {
                    let episode_id =
                        resolve_episode_id_for_file(db, &item.id, &folder, &ep_file).await;

                    upsert_media_file(
                        db,
                        &target.id,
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
            _ => {}
        }
    }

    if unmonitor_deleted && pruned_info.pruned_count > 0 {
        apply_deferred_unmonitor(db, &pruned_info).await?;
    }

    for rf_id in touched_root_ids {
        cleanup_stale_duplicate_targets_for_root(db, &rf_id).await?;
    }

    tracing::info!(
        media_item_id = %item.id,
        title = %item.title,
        folders_scanned = summary.folders_scanned,
        files_indexed = summary.files_indexed,
        files_pruned = summary.files_pruned,
        "completed single-item folder rescan"
    );

    let target_ids: Vec<String> = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .all(db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.id)
        .collect();
    crate::library::lifecycle::invalidate_cutoff_met_for_targets(db, &target_ids).await;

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
    tmdb_prefs: &tmdb::TmdbPreferences,
    excluded_tmdb_ids: &HashSet<i32>,
    progress: Option<&ScanProgressCtx>,
    summary: &mut ScanSummary,
) -> Result<()> {
    let rp = root_path.to_path_buf();
    let files = tokio::task::spawn_blocking(move || collect_video_files_root(&rp, 3))
        .await
        .unwrap_or_default();

    // Group movie files by their top-level directory directly under `root_path`
    // (or the file itself if sitting directly in `root_path`), so nested subdirectories
    // don't turn into separate bogus movie entries.
    let mut grouped: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for f in files {
        let folder = match f.strip_prefix(root_path) {
            Ok(rel) => {
                let mut comps = rel.components();
                match (comps.next(), comps.next()) {
                    (Some(first), Some(_)) => root_path.join(first.as_os_str()),
                    _ => f.clone(),
                }
            }
            Err(_) => f
                .parent()
                .filter(|p| *p != root_path)
                .map(Path::to_path_buf)
                .unwrap_or_else(|| f.clone()),
        };
        grouped.entry(folder).or_default().push(f);
    }

    let total = grouped.len();
    for (idx, (folder, mut movie_files)) in grouped.into_iter().enumerate() {
        movie_files.sort();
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

        // If this folder is already linked to an existing version_target with a matched TMDB ID
        // (e.g. from a prior scan or manual Fix Match), reuse its media_item_id.
        // If the linked item still has `tmdb_id = None` and we now have a TMDB key, retry matching.
        let folder_str = folder.to_string_lossy().to_string();
        let existing_target_item = version_targets::Entity::find()
            .filter(version_targets::Column::RootFolderId.eq(&rf.id))
            .filter(version_targets::Column::FolderPath.eq(&folder_str))
            .one(db)
            .await?
            .map(|vt| vt.media_item_id);

        let existing_has_tmdb = if let Some(ref existing_id) = existing_target_item {
            media_items::Entity::find_by_id(existing_id)
                .one(db)
                .await?
                .and_then(|m| m.tmdb_id)
                .is_some()
        } else {
            false
        };

        let (item_id, enriched) = if let Some(existing_id) = existing_target_item
            && (existing_has_tmdb || tmdb_key.is_none())
        {
            (existing_id, false)
        } else {
            let tmdb_hit = match tmdb_key {
                Some(key) => {
                    search_tmdb_movie_with_fallback(
                        http,
                        tmdb_base,
                        key,
                        &fallback_title,
                        parsed.year,
                        tmdb_prefs,
                    )
                    .await
                }
                None => None,
            };

            if let Some(hit) = &tmdb_hit
                && excluded_tmdb_ids.contains(&hit.tmdb_id)
            {
                tracing::info!(
                    title = %hit.title,
                    tmdb_id = hit.tmdb_id,
                    folder = %folder_str,
                    "skipping excluded movie during disk scan"
                );
                continue;
            }

            let (id, was_enriched) = upsert_media_item(
                db,
                library,
                MediaType::Movies,
                &fallback_title,
                parsed.year,
                tmdb_hit.clone(),
            )
            .await?;

            if let (Some(key), Some(hit)) = (tmdb_key, tmdb_hit)
                && let Err(err) =
                    enrich_movie_details_with_prefs(db, http, tmdb_base, key, &id, hit.tmdb_id, tmdb_prefs)
                        .await
            {
                tracing::warn!(
                    title = %hit.title,
                    tmdb_id = hit.tmdb_id,
                    error = %err,
                    "failed to enrich movie details from TMDB"
                );
            }
            (id, was_enriched)
        };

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

        let is_multi_file_folder = movie_files.len() > 1;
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

            let matched_profile = resolve_scan_profile(
                library,
                all_profiles,
                "movies",
                tier.as_deref(),
                is_multi_file_folder,
            );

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

        let multi_bucket = version_buckets.len() > 1;
        for ((_, _, res_key), (edition, profile_id, label_hint, bucket_files)) in version_buckets {
            let mut label = derive_version_label(label_hint.as_deref(), None, &library.name);
            if multi_bucket
                && !res_key.is_empty()
                && !label.to_ascii_lowercase().contains(&res_key)
            {
                label = format!("{label} ({res_key})");
            }
            let (target_id, _) = upsert_version_target(
                db,
                &item_id,
                library,
                rf,
                &folder.to_string_lossy(),
                edition.as_deref(),
                profile_id.as_deref(),
                &label,
                monitor_new_items,
                !multi_bucket,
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
    tmdb_prefs: &tmdb::TmdbPreferences,
    excluded_tmdb_ids: &HashSet<i32>,
    progress: Option<&ScanProgressCtx>,
    summary: &mut ScanSummary,
) -> Result<()> {
    let rp = root_path.to_path_buf();
    let show_dirs: Vec<PathBuf> = tokio::task::spawn_blocking(move || {
        let Ok(entries) = std::fs::read_dir(&rp) else {
            return Vec::new();
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && !should_skip_entry(p))
            .collect();
        dirs.sort();
        dirs
    })
    .await
    .unwrap_or_default();

    let total = show_dirs.len();
    for (idx, show_dir) in show_dirs.into_iter().enumerate() {
        let sd = show_dir.clone();
        let mut episode_files =
            tokio::task::spawn_blocking(move || collect_video_files_root(&sd, 3))
                .await
                .unwrap_or_default();
        if episode_files.is_empty() {
            continue;
        }
        episode_files.sort();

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

        // Reuse existing media_item_id if this show folder is already linked with a TMDB ID
        // (preserves Fix Match). If it has no TMDB ID yet and a key is configured, retry matching.
        let show_folder_str = show_dir.to_string_lossy().to_string();
        let existing_target_item = version_targets::Entity::find()
            .filter(version_targets::Column::RootFolderId.eq(&rf.id))
            .filter(version_targets::Column::FolderPath.eq(&show_folder_str))
            .one(db)
            .await?
            .map(|vt| vt.media_item_id);

        let existing_has_tmdb = if let Some(ref existing_id) = existing_target_item {
            media_items::Entity::find_by_id(existing_id)
                .one(db)
                .await?
                .and_then(|m| m.tmdb_id)
                .is_some()
        } else {
            false
        };

        let (item_id, enriched) = if let Some(existing_id) = existing_target_item
            && (existing_has_tmdb || tmdb_key.is_none())
        {
            (existing_id, false)
        } else {
            let tmdb_hit = match tmdb_key {
                Some(key) => {
                    search_tmdb_tv_with_fallback(
                        http,
                        tmdb_base,
                        key,
                        &fallback_title,
                        parsed.year,
                        tmdb_prefs,
                    )
                    .await
                }
                None => None,
            };

            if let Some(hit) = &tmdb_hit
                && excluded_tmdb_ids.contains(&hit.tmdb_id)
            {
                tracing::info!(
                    title = %hit.title,
                    tmdb_id = hit.tmdb_id,
                    folder = %show_folder_str,
                    "skipping excluded series during disk scan"
                );
                continue;
            }

            let (id, was_enriched) = upsert_media_item(
                db,
                library,
                media_type,
                &fallback_title,
                parsed.year,
                tmdb_hit.clone(),
            )
            .await?;

            if let (Some(key), Some(hit)) = (tmdb_key, tmdb_hit)
                && let Err(err) = enrich_tv_details_and_seasons_with_prefs(
                    db,
                    http,
                    tmdb_base,
                    key,
                    &id,
                    hit.tmdb_id,
                    tmdb_prefs,
                )
                .await
            {
                tracing::warn!(
                    title = %hit.title,
                    tmdb_id = hit.tmdb_id,
                    error = %err,
                    "failed to enrich TV details from TMDB"
                );
            }
            (id, was_enriched)
        };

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
        let matched_profile = resolve_scan_profile(
            library,
            all_profiles,
            media_type.as_str(),
            sample_tier.as_deref(),
            false,
        );
        let label = derive_version_label(
            matched_profile.map(|p| p.name.as_str()),
            sample_parsed.as_ref().and_then(|p| p.resolution.as_deref()),
            &library.name,
        );

        let (target_id, target_created) = upsert_version_target(
            db,
            &item_id,
            library,
            rf,
            &show_dir.to_string_lossy(),
            None,
            matched_profile.map(|p| p.id.as_str()),
            &label,
            monitor_new_items,
            true,
        )
        .await?;

        for ep_file in episode_files {
            let episode_id =
                resolve_episode_id_for_file(db, &item_id, &show_dir, &ep_file).await;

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

        if target_created {
            let _ = crate::library::lifecycle::apply_monitor_preset_to_target(
                db,
                &item_id,
                &target_id,
                &library.default_monitor_preset,
            )
            .await;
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
    enrich_movie_details_with_prefs(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
        &tmdb::TmdbPreferences::default(),
    )
    .await
}

pub async fn enrich_movie_details_with_prefs(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
    prefs: &tmdb::TmdbPreferences,
) -> Result<()> {
    let details = tmdb::movie_details_with_prefs(http, tmdb_base, tmdb_key, tmdb_id, prefs).await?;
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
    enrich_tv_details_summary_with_prefs(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
        &tmdb::TmdbPreferences::default(),
    )
    .await
}

pub async fn enrich_tv_details_summary_with_prefs(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
    prefs: &tmdb::TmdbPreferences,
) -> Result<Vec<(String, i32)>> {
    let details = tmdb::tv_details_with_prefs(http, tmdb_base, tmdb_key, tmdb_id, prefs).await?;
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
    enrich_tv_episodes_for_seasons_with_prefs(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
        seasons_list,
        &tmdb::TmdbPreferences::default(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn enrich_tv_episodes_for_seasons_with_prefs(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
    seasons_list: &[(String, i32)],
    prefs: &tmdb::TmdbPreferences,
) -> Result<()> {
    for (season_id, season_number) in seasons_list {
        match tmdb::tv_season_episodes_with_prefs(
            http,
            tmdb_base,
            tmdb_key,
            tmdb_id,
            *season_number,
            prefs,
        )
        .await
        {
            Ok(eps) => {
                for ep in eps {
                    upsert_episode(db, media_item_id, season_id, &ep).await?;
                }
            }
            Err(err) => {
                tracing::warn!(
                    tmdb_id,
                    season_number,
                    error = %err,
                    "failed to fetch TMDB season episodes"
                );
            }
        }
    }
    // Auto-populate sequential `absolute_number` for anime series so anime absolute-number
    // RSS/Search matching works automatically after TMDB metadata sync.
    if let Ok(Some(item)) = media_items::Entity::find_by_id(media_item_id).one(db).await
        && (item.media_type.eq_ignore_ascii_case("anime")
            || item.series_type.eq_ignore_ascii_case("anime"))
        && let Ok(mut all_eps) = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(media_item_id))
            .filter(episodes::Column::SeasonNumber.gt(0))
            .all(db)
            .await
    {
        all_eps.sort_by_key(|e| (e.season_number, e.episode_number));
        for (idx, ep) in all_eps.into_iter().enumerate() {
            let expected_abs = (idx + 1) as i32;
            if ep.absolute_number.is_none() {
                let mut active: episodes::ActiveModel = ep.into();
                active.absolute_number = Set(Some(expected_abs));
                let _ = active.update(db).await;
            }
        }
    }
    crate::library::tvmaze::enrich_tv_item_best_effort(db, http, media_item_id, tmdb_base, None)
        .await;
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
    enrich_tv_details_and_seasons_with_prefs(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
        &tmdb::TmdbPreferences::default(),
    )
    .await
}

pub async fn enrich_tv_details_and_seasons_with_prefs(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    tmdb_base: &str,
    tmdb_key: &str,
    media_item_id: &str,
    tmdb_id: i32,
    prefs: &tmdb::TmdbPreferences,
) -> Result<()> {
    let seasons_list = enrich_tv_details_summary_with_prefs(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
        prefs,
    )
    .await?;
    enrich_tv_episodes_for_seasons_with_prefs(
        db,
        http,
        tmdb_base,
        tmdb_key,
        media_item_id,
        tmdb_id,
        &seasons_list,
        prefs,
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
        scene_season_number: Set(None),
        scene_episode_number: Set(None),
        scene_absolute_number: Set(None),
        title: Set(ep.title.clone()),
        overview: Set(ep.overview.clone()),
        air_date: Set(ep.air_date.clone()),
        air_timestamp: Set(None),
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
        scene_season_number: Set(None),
        scene_episode_number: Set(None),
        scene_absolute_number: Set(None),
        title: Set(Some(format!("Episode {episode_number}"))),
        overview: Set(None),
        air_date: Set(None),
        air_timestamp: Set(None),
        runtime_mins: Set(None),
    }
    .insert(db)
    .await?;

    Ok(ep_id)
}

async fn upsert_media_item(
    db: &DatabaseConnection,
    library: &libraries::Model,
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

    let candidates = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq(type_str))
        .filter(media_items::Column::SortTitle.eq(&sort_title))
        .all(db)
        .await?;

    let new_tmdb_id = tmdb_hit.as_ref().map(|h| h.tmdb_id);
    let tmdb_compatible = |existing: &media_items::Model| -> bool {
        match (existing.tmdb_id, new_tmdb_id) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    };

    // Prefer exact year match first; fall back to missing-year match only when TMDB IDs don't conflict.
    let matched_existing = candidates
        .iter()
        .find(|e| tmdb_compatible(e) && year.is_some() && e.year == year)
        .or_else(|| {
            candidates.iter().find(|e| {
                tmdb_compatible(e) && (e.year == year || e.year.is_none() || year.is_none())
            })
        })
        .cloned();

    if let Some(existing) = matched_existing {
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
        minimum_availability: Set(crate::library::lifecycle::normalize_min_availability(
            Some(&library.default_minimum_availability),
            "released",
        )),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        series_type: Set(series_type),
        use_season_folders: Set(library.default_use_season_folders),
        broadcast_type: Set(None),
        network_name: Set(None),
        tvmaze_id: Set(None),
        anilist_id: Set(None),
        anidb_id: Set(None),
        mal_id: Set(None),
        episode_ordering: Set(crate::library::anime::ORDERING_TMDB_AIRED.to_string()),
        tmdb_episode_group_id: Set(None),
        aliases_json: Set("[]".to_string()),
        tags_json: Set(library.default_tags_json.clone()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    Ok((id, enriched))
}

fn resolve_scan_profile<'a>(
    library: &libraries::Model,
    all_profiles: &'a [quality_profiles::Model],
    media_type: &str,
    tier: Option<&str>,
    is_multi_file_folder: bool,
) -> Option<&'a quality_profiles::Model> {
    match library
        .scan_quality_profile_mode
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "profile" => library
            .scan_quality_profile_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                library
                    .default_quality_profile_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
            })
            .and_then(|pid| all_profiles.iter().find(|p| p.id == pid)),
        "match" => {
            let default_profile = library
                .default_quality_profile_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(|pid| all_profiles.iter().find(|p| p.id == pid));
            if is_multi_file_folder && tier.is_some() {
                match_profile_for_quality_tier(all_profiles, media_type, tier).or(default_profile)
            } else {
                default_profile
                    .or_else(|| match_profile_for_quality_tier(all_profiles, media_type, tier))
            }
        }
        // Default "none": keep existing files unmanaged (`quality_profile_id = None`) while still
        // parsing all filename/ffprobe quality tags.
        _ => None,
    }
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
    single_target_folder: bool,
) -> Result<(String, bool)> {
    let existing_list = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(media_item_id))
        .filter(version_targets::Column::LibraryId.eq(&library.id))
        .filter(version_targets::Column::RootFolderId.eq(&rf.id))
        .all(db)
        .await?;

    let ed_key = edition.unwrap_or("").trim().to_ascii_lowercase();
    let label_key = label.trim().to_ascii_lowercase();

    // 1. Exact match on folder + edition + profile + label.
    if let Some(existing) = existing_list.iter().find(|t| {
        t.folder_path == folder_path
            && t.edition.as_deref().unwrap_or("").trim().to_ascii_lowercase() == ed_key
            && t.quality_profile_id.as_deref() == quality_profile_id
            && t.label.trim().to_ascii_lowercase() == label_key
    }) {
        return Ok((existing.id.clone(), false));
    }

    // 1b. For single-target folders (series, or single-bucket movie folders), match by folder_path
    // so user edits to `label`, `quality_profile_id`, or `edition` don't spawn duplicate targets.
    if single_target_folder
        && let Some(existing) = existing_list.iter().find(|t| t.folder_path == folder_path)
    {
        return Ok((existing.id.clone(), false));
    }

    // 1c. For multi-bucket same-folder movies, match by folder + edition + (non-null profile OR label).
    if !single_target_folder
        && let Some(existing) = existing_list.iter().find(|t| {
            t.folder_path == folder_path
                && t.edition.as_deref().unwrap_or("").trim().to_ascii_lowercase() == ed_key
                && ((quality_profile_id.is_some()
                    && t.quality_profile_id.as_deref() == quality_profile_id)
                    || t.label.trim().to_ascii_lowercase() == label_key)
        })
    {
        return Ok((existing.id.clone(), false));
    }

    // 2. If the folder was moved/renamed externally on disk, reuse an existing matching target
    // whose old folder no longer exists and which has no remaining indexed files.
    for candidate in &existing_list {
        let same_identity = if single_target_folder {
            true
        } else {
            candidate
                .edition
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
                == ed_key
                && ((quality_profile_id.is_some()
                    && candidate.quality_profile_id.as_deref() == quality_profile_id)
                    || candidate.label.trim().to_ascii_lowercase() == label_key)
        };
        if !same_identity || Path::new(&candidate.folder_path).exists() {
            continue;
        }
        let remaining_files = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(&candidate.id))
            .all(db)
            .await?;
        if remaining_files.is_empty() {
            let id = candidate.id.clone();
            let mut active: version_targets::ActiveModel = candidate.clone().into();
            active.folder_path = Set(folder_path.to_string());
            active.updated_at = Set(Utc::now().fixed_offset());
            active.update(db).await?;
            return Ok((id, false));
        }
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
        tags_json: Set(library.default_tags_json.clone()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    Ok((id, true))
}

struct PrunedRootInfo {
    pruned_count: usize,
    pruned_movie_targets: HashSet<String>,
    pruned_episode_targets: HashSet<(String, String)>,
}

/// Returns `Some(true)` if `path` is a readable directory with zero entries, `Some(false)` if it
/// contains at least one entry, or `None` if it could not be read.
async fn is_root_dir_empty(path: PathBuf) -> Option<bool> {
    tokio::task::spawn_blocking(move || {
        std::fs::read_dir(&path)
            .ok()
            .map(|mut iter| iter.next().is_none())
    })
    .await
    .ok()
    .flatten()
}

/// Returns `true` if at least one `media_files` row is currently indexed under `root_folder_id`.
async fn root_has_indexed_files(db: &DatabaseConnection, root_folder_id: &str) -> Result<bool> {
    let target_ids: Vec<String> = version_targets::Entity::find()
        .filter(version_targets::Column::RootFolderId.eq(root_folder_id))
        .all(db)
        .await?
        .into_iter()
        .map(|t| t.id)
        .collect();
    if target_ids.is_empty() {
        return Ok(false);
    }
    let existing = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.is_in(target_ids))
        .one(db)
        .await?;
    Ok(existing.is_some())
}

/// Remove `media_files` rows under a root folder whose paths no longer exist on disk.
/// Returns the set of affected targets/episodes so `unmonitor_deleted_media` can be applied
/// *after* the scan completes (avoiding unmonitoring renamed/moved files).
async fn prune_missing_files_for_root(
    db: &DatabaseConnection,
    root_folder_id: &str,
    root_path: &Path,
) -> Result<PrunedRootInfo> {
    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::RootFolderId.eq(root_folder_id))
        .all(db)
        .await?;
    if targets.is_empty() {
        return Ok(PrunedRootInfo {
            pruned_count: 0,
            pruned_movie_targets: HashSet::new(),
            pruned_episode_targets: HashSet::new(),
        });
    }

    let target_ids: Vec<String> = targets.into_iter().map(|t| t.id).collect();
    let mut files = Vec::new();
    for chunk in target_ids.chunks(500) {
        let batch = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(chunk.to_vec()))
            .all(db)
            .await?;
        files.extend(batch);
    }

    let mut pruned_count = 0;
    let mut pruned_movie_targets: HashSet<String> = HashSet::new();
    let mut pruned_episode_targets: HashSet<(String, String)> = HashSet::new();
    for f in files {
        let full = root_path.join(&f.relative_path);
        let exists = tokio::fs::metadata(&full)
            .await
            .map(|m| m.is_file())
            .unwrap_or(false);
        if !exists {
            media_files::Entity::delete_by_id(&f.id).exec(db).await?;
            pruned_count += 1;
            if let Some(ep_id) = f.episode_id {
                pruned_episode_targets.insert((f.version_target_id, ep_id));
            } else {
                pruned_movie_targets.insert(f.version_target_id);
            }
        }
    }

    Ok(PrunedRootInfo {
        pruned_count,
        pruned_movie_targets,
        pruned_episode_targets,
    })
}

/// Apply `unmonitor_deleted_media` after scanning completes, only for targets/episodes that
/// *still* have zero indexed files.
async fn apply_deferred_unmonitor(
    db: &DatabaseConnection,
    pruned: &PrunedRootInfo,
) -> Result<()> {
    for (vt_id, ep_id) in &pruned.pruned_episode_targets {
        let still_has_file = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(vt_id))
            .filter(media_files::Column::EpisodeId.eq(ep_id))
            .one(db)
            .await?
            .is_some();
        if !still_has_file {
            let _ = crate::db::entities::version_target_episodes::Entity::update_many()
                .col_expr(
                    crate::db::entities::version_target_episodes::Column::Monitored,
                    sea_orm::sea_query::Expr::value(false),
                )
                .filter(
                    crate::db::entities::version_target_episodes::Column::VersionTargetId.eq(vt_id),
                )
                .filter(crate::db::entities::version_target_episodes::Column::EpisodeId.eq(ep_id))
                .exec(db)
                .await;
        }
    }

    for vt_id in &pruned.pruned_movie_targets {
        let remaining = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(vt_id))
            .one(db)
            .await?;
        if remaining.is_none()
            && let Some(vt) = version_targets::Entity::find_by_id(vt_id).one(db).await?
        {
            let mut active: version_targets::ActiveModel = vt.into();
            active.monitored = Set(false);
            active.updated_at = Set(Utc::now().fixed_offset());
            let _ = active.update(db).await;
        }
    }
    Ok(())
}

/// Remove stale empty duplicate `version_targets` whose old folders no longer exist on disk
/// when another target for the same `(media_item_id, library_id, root_folder_id, edition, quality_profile_id)`
/// already holds files.
async fn cleanup_stale_duplicate_targets_for_root(
    db: &DatabaseConnection,
    root_folder_id: &str,
) -> Result<usize> {
    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::RootFolderId.eq(root_folder_id))
        .all(db)
        .await?;
    if targets.len() <= 1 {
        return Ok(0);
    }

    let target_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();
    let mut files = Vec::new();
    for chunk in target_ids.chunks(500) {
        let batch = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(chunk.to_vec()))
            .all(db)
            .await?;
        files.extend(batch);
    }

    let mut file_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for f in files {
        *file_counts.entry(f.version_target_id).or_insert(0) += 1;
    }

    type IdentityKey = (String, String, String, Option<String>);
    let mut populated_keys: std::collections::HashSet<IdentityKey> =
        std::collections::HashSet::new();
    for t in &targets {
        if file_counts.get(&t.id).copied().unwrap_or(0) > 0 {
            populated_keys.insert((
                t.media_item_id.clone(),
                t.library_id.clone(),
                t.edition
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase(),
                t.quality_profile_id.clone(),
            ));
        }
    }

    let mut removed = 0;
    for t in targets {
        if file_counts.get(&t.id).copied().unwrap_or(0) > 0 {
            continue;
        }
        if Path::new(&t.folder_path).exists() {
            continue;
        }
        let key = (
            t.media_item_id.clone(),
            t.library_id.clone(),
            t.edition
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase(),
            t.quality_profile_id.clone(),
        );
        if populated_keys.contains(&key) {
            version_targets::Entity::delete_by_id(&t.id).exec(db).await?;
            removed += 1;
        }
    }

    Ok(removed)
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
    let stripped = file_path.strip_prefix(root_path).unwrap_or(file_path);
    let Some(rel_str) = stripped.to_str() else {
        tracing::warn!(
            path = %file_path.display(),
            "skipping file with non-UTF-8 path during scan"
        );
        return Ok(());
    };
    let rel = rel_str.replace('\\', "/");

    let size_bytes = tokio::fs::metadata(file_path)
        .await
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
        let needs_cf_score = existing.custom_format_score.is_none();

        if needs_episode_link || needs_probe || needs_cf_score {
            let mut active: media_files::ActiveModel = existing.clone().into();
            if needs_episode_link {
                active.episode_id = Set(episode_id.map(str::to_string));
            }
            if needs_cf_score {
                let name_for_score = existing
                    .original_filename
                    .as_deref()
                    .unwrap_or(&existing.relative_path);
                let cf_score = crate::library::lifecycle::compute_file_cf_score_for_target(
                    db,
                    version_target_id,
                    name_for_score,
                    Some(size_bytes.max(0) as u64),
                )
                .await;
                if cf_score.is_some() {
                    active.custom_format_score = Set(cf_score);
                }
            }
            if needs_probe {
                let probed = match pre_probed {
                    Some(p) => Some(p),
                    None => mediainfo::probe_file(file_path).await,
                };
                active.size_bytes = Set(size_bytes);
                if let Some(p) = probed {
                    let res = p.resolution.clone().or(existing.resolution.clone());
                    let tier = derive_quality_tier(
                        res.as_deref(),
                        existing.quality_source.as_deref(),
                    );
                    active.resolution = Set(res);
                    active.video_codec = Set(p.video_codec.clone().or(existing.video_codec));
                    active.hdr_format = Set(p.hdr_format.clone().or(existing.hdr_format));
                    active.audio_codec = Set(p.audio_codec.clone().or(existing.audio_codec));
                    active.audio_channels =
                        Set(p.audio_channels.clone().or(existing.audio_channels));
                    active.quality_tier = Set(tier.or(existing.quality_tier));
                    active.media_info_json = Set(serde_json::to_string(&p).ok());
                } else {
                    // Store a failure sentinel so corrupted/unreadable files aren't re-probed
                    // on every future scan until `size_bytes` changes.
                    active.media_info_json = Set(Some(r#"{"probe_failed":true}"#.to_string()));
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
    let media_info_json = match probed.as_ref() {
        Some(p) => serde_json::to_string(p).ok(),
        None if probe_enabled => Some(r#"{"probe_failed":true}"#.to_string()),
        None => None,
    };

    let quality_tier = derive_quality_tier(
        resolution.as_deref(),
        parsed.quality_source.as_deref(),
    );
    let cf_score = crate::library::lifecycle::compute_file_cf_score_for_target(
        db,
        version_target_id,
        &filename,
        Some(size_bytes.max(0) as u64),
    )
    .await;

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
        custom_format_score: Set(cf_score),
        edition: Set(parsed.edition),
        original_filename: Set(Some(filename)),
        media_info_json: Set(media_info_json),
        discovered_at: Set(Utc::now().fixed_offset()),
    }
    .insert(db)
    .await?;

    Ok(())
}

async fn search_tmdb_movie_with_fallback(
    http: &HttpClientFactory,
    tmdb_base: &str,
    key: &str,
    title: &str,
    year: Option<i32>,
    prefs: &tmdb::TmdbPreferences,
) -> Option<tmdb::TmdbSearchResult> {
    let mut hits = match tmdb::search_movie_with_prefs(http, tmdb_base, key, title, year, prefs)
        .await
    {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(title, year, error = %err, "TMDB movie search failed");
            return None;
        }
    };
    if let Some(first) = hits.drain(..).next() {
        return Some(first);
    }
    // Retry without year filter to handle ±1 year release-date discrepancies.
    if let Some(target_year) = year {
        let fallback =
            match tmdb::search_movie_with_prefs(http, tmdb_base, key, title, None, prefs).await {
                Ok(list) => list,
                Err(err) => {
                    tracing::warn!(title, error = %err, "TMDB movie fallback search failed");
                    return None;
                }
            };
        let norm_title = make_sort_title(title);
        return fallback
            .into_iter()
            .find(|r| {
                r.year.is_some_and(|y| (y - target_year).abs() <= 1)
                    || make_sort_title(&r.title) == norm_title
            });
    }
    None
}

async fn search_tmdb_tv_with_fallback(
    http: &HttpClientFactory,
    tmdb_base: &str,
    key: &str,
    title: &str,
    year: Option<i32>,
    prefs: &tmdb::TmdbPreferences,
) -> Option<tmdb::TmdbSearchResult> {
    let mut hits =
        match tmdb::search_tv_with_prefs(http, tmdb_base, key, title, year, prefs).await {
            Ok(list) => list,
            Err(err) => {
                tracing::warn!(title, year, error = %err, "TMDB TV search failed");
                return None;
            }
        };
    if let Some(first) = hits.drain(..).next() {
        return Some(first);
    }
    if let Some(target_year) = year {
        let fallback =
            match tmdb::search_tv_with_prefs(http, tmdb_base, key, title, None, prefs).await {
                Ok(list) => list,
                Err(err) => {
                    tracing::warn!(title, error = %err, "TMDB TV fallback search failed");
                    return None;
                }
            };
        let norm_title = make_sort_title(title);
        return fallback.into_iter().find(|r| {
            r.year.is_some_and(|y| (y - target_year).abs() <= 1)
                || make_sort_title(&r.title) == norm_title
        });
    }
    None
}

/// Resolve an episode ID for a series file, supporting:
/// 1. Standard `SxxExx` and multi-episode `SxxE01E02` (ensures all episodes exist, returns primary).
/// 2. Parent season folder (`Season 01/`, `Specials/`) + bare episode filename (`01 - Pilot.mkv`).
/// 3. Absolute anime numbering (`- 025`), preferring existing DB `absolute_number` rows before
///    falling back to Season 1.
async fn resolve_episode_id_for_file(
    db: &DatabaseConnection,
    media_item_id: &str,
    show_dir: &Path,
    ep_file: &Path,
) -> Option<String> {
    let fname = ep_file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ep_parsed = parse_release_name(fname);

    if let Some(s_num) = ep_parsed.season
        && !ep_parsed.episodes.is_empty()
    {
        let mut primary_id = None;
        for &e_num in &ep_parsed.episodes {
            if let Ok(id) = ensure_season_and_episode(db, media_item_id, s_num, e_num, None).await
                && primary_id.is_none()
            {
                primary_id = Some(id);
            }
        }
        return primary_id;
    }

    // Fallback: inspect parent directory inside `show_dir` for `Season XX` / `Specials`.
    if let Some(parent) = ep_file.parent()
        && parent != show_dir
        && let Some(parent_name) = parent.file_name().and_then(|n| n.to_str())
        && let Some(folder_season) = crate::library::parser::extract_season_from_folder(parent_name)
        && let Some(bare_ep) = crate::library::parser::extract_bare_episode_number(fname)
    {
        return ensure_season_and_episode(db, media_item_id, folder_season, bare_ep, None)
            .await
            .ok();
    }

    // Fallback: absolute anime episode number.
    if let Some(abs) = ep_parsed.absolute_episode {
        if let Ok(Some(existing)) = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(media_item_id))
            .filter(episodes::Column::AbsoluteNumber.eq(abs))
            .one(db)
            .await
        {
            return Some(existing.id);
        }
        return ensure_season_and_episode(db, media_item_id, 1, abs, Some(abs))
            .await
            .ok();
    }

    None
}

/// Skip hidden files/dirs (`.Trash`, `._*.mkv`), NAS system dirs (`@eaDir`, `#recycle`),
/// and movie/show extras/metadata folders (`Extras/`, `Featurettes/`, `BDMV/`, etc.).
fn should_skip_entry(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name.starts_with('.') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "@eadir"
            | "#recycle"
            | "$recycle.bin"
            | "system volume information"
            | "extras"
            | "extra"
            | "featurettes"
            | "deleted scenes"
            | "behind the scenes"
            | "interviews"
            | "trailers"
            | "samples"
            | "sample"
            | "bdmv"
            | "certificate"
            | "plex versions"
    )
}

fn collect_video_files_root(dir: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut visited_dirs = HashSet::new();
    if let Ok(canon) = std::fs::canonicalize(dir) {
        visited_dirs.insert(canon);
    }
    collect_video_files(dir, 0, max_depth, &mut visited_dirs, &mut out);
    out.sort();
    out
}

fn collect_video_files(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    visited_dirs: &mut HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if should_skip_entry(&p) {
            continue;
        }
        if p.is_dir() {
            if let Ok(canon) = std::fs::canonicalize(&p)
                && !visited_dirs.insert(canon)
            {
                continue;
            }
            collect_video_files(&p, depth + 1, max_depth, visited_dirs, out);
        } else if is_video_file(&p) {
            out.push(p);
        }
    }
}
