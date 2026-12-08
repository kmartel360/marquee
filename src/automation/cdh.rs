use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::{Duration, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use uuid::Uuid;

use crate::{
    automation::{
        config::{AutomationConfig, load_automation_config, load_cross_seed_api_key},
        delay::process_due_delayed_grabs,
        hygiene::{HygieneVerdict, inspect_file_paths},
    },
    db::entities::{
        activity_history, download_blocklist, download_clients, episodes, indexers, media_files,
        media_items, tracked_downloads, version_targets,
    },
    downloads::{
        QueueItem,
        manager::{
            cleanup_queue_item_in_client, fetch_all_queues, fetch_torrent_files,
            relocate_queue_item,
        },
    },
    events::AppEvent,
    indexers::search::{InteractiveSearchRequest, run_automatic_search},
    library::{
        importer::{ImportFileRequest, ImportMode, import_downloaded_file},
        media_management,
        parser::{is_video_file, parse_release_name},
    },
    media_servers::notify_media_servers_on_import,
    notifications::{
        NotificationEvent, NotificationPayload, clear_health_issue, dispatch_health_issue,
        dispatch_notification,
    },
    tasks::TaskDeps,
};

#[derive(Debug, Default, Clone)]
pub struct CdhSummary {
    pub disabled: bool,
    pub polled_clients: usize,
    pub tracked_checked: usize,
    pub delayed_grabbed: usize,
    pub relocating: usize,
    pub imported: usize,
    pub seeding_cleaned: usize,
    pub failed: usize,
    pub fallbacks_grabbed: usize,
    pub needs_manual: usize,
}

impl CdhSummary {
    pub fn to_message(&self) -> String {
        if self.disabled {
            return "Completed Download Handling is disabled in settings.".to_string();
        }
        format!(
            "Checked {} tracked download(s) across {} client(s): {} imported, {} delayed grabbed, {} relocating, {} seed(s) cleaned, {} failed ({} fallback grabbed), {} manual.",
            self.tracked_checked,
            self.polled_clients,
            self.imported,
            self.delayed_grabbed,
            self.relocating,
            self.seeding_cleaned,
            self.failed,
            self.fallbacks_grabbed,
            self.needs_manual
        )
    }
}

pub async fn run_completed_download_handling(deps: &TaskDeps) -> Result<CdhSummary> {
    let cfg = load_automation_config(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();

    let mut summary = CdhSummary::default();

    if media_management::is_read_only_effective(
        &deps.db,
        &deps.secret_key,
        deps.config.read_only_mode,
    )
    .await
    {
        tracing::info!("skipping completed download handling and delayed grabs because Read-Only Safe Mode is active");
        summary.disabled = true;
        return Ok(summary);
    }

    // 0. Grab any pending delayed releases whose wait window has expired
    // (runs even if completed-download importing is disabled so RSS delayed grabs never freeze)
    match process_due_delayed_grabs(deps).await {
        Ok(n) => summary.delayed_grabbed = n,
        Err(err) => tracing::warn!(error = ?err, "failed processing due delayed grabs"),
    }

    if !cfg.cdh_enabled {
        summary.disabled = true;
        return Ok(summary);
    }

    let queue = fetch_all_queues(&deps.db, &deps.secret_key, &deps.http_client).await?;
    summary.polled_clients = queue.clients.len();

    for c in &queue.clients {
        let key = format!("download_client:{}", c.client_id);
        if c.ok {
            clear_health_issue(&key);
        } else {
            let err_msg = c
                .error
                .clone()
                .unwrap_or_else(|| "Download client unreachable".to_string());
            dispatch_health_issue(
                &deps.db,
                &deps.secret_key,
                &deps.http_client,
                &key,
                format!("Download client offline: {}", c.client_name),
                err_msg,
                vec![("Client", c.client_name.clone())],
            )
            .await;
        }
    }

    let client_health: HashMap<String, bool> = queue
        .clients
        .iter()
        .map(|c| (c.client_id.clone(), c.ok))
        .collect();

    let clients_by_id: HashMap<String, download_clients::Model> =
        download_clients::Entity::find()
            .all(&deps.db)
            .await?
            .into_iter()
            .map(|c| (c.id.clone(), c))
            .collect();

    let indexers_by_id: HashMap<String, indexers::Model> = indexers::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|i| (i.id.clone(), i))
        .collect();

    let mut tracked_rows = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::State.is_in([
            "queued",
            "downloading",
            "relocating",
            "importing",
            "imported_seeding",
        ]))
        .all(&deps.db)
        .await?;

    summary.tracked_checked = tracked_rows.len();
    if tracked_rows.is_empty() {
        return Ok(summary);
    }

    // Track already-claimed (client_id, external_id) pairs so backfill never double-matches
    let mut claimed: HashSet<(String, String)> = tracked_rows
        .iter()
        .filter_map(|t| {
            t.external_id
                .as_ref()
                .map(|ext| (t.client_id.clone(), ext.clone()))
        })
        .collect();

    // Index queue items by (client_id, external_id)
    let queue_by_key: HashMap<(String, String), &QueueItem> = queue
        .items
        .iter()
        .map(|item| ((item.client_id.clone(), item.external_id.clone()), item))
        .collect();

    // 1. Backfill missing or replaced external_id (e.g. SABnzbd `mode=addurl` either returns
    //    no nzo_id or returns a temporary URL-fetch nzo_id that is replaced once the NZB loads).
    let now = Utc::now();
    for tracked in &mut tracked_rows {
        let already_in_queue = tracked.external_id.as_ref().is_some_and(|ext| {
            queue_by_key.contains_key(&(tracked.client_id.clone(), ext.clone()))
        });
        if already_in_queue {
            continue;
        }
        if tracked.state == "imported_seeding" {
            continue;
        }
        if !client_health.get(&tracked.client_id).copied().unwrap_or(false) {
            continue;
        }
        let age = now - tracked.grabbed_at.with_timezone(&Utc);
        if age > Duration::hours(24) {
            continue;
        }
        let target_norm = normalize_title(&tracked.release_title);
        if target_norm.is_empty() {
            continue;
        }

        if let Some(matched) = queue.items.iter().find(|item| {
            if item.client_id != tracked.client_id {
                return false;
            }
            if claimed.contains(&(item.client_id.clone(), item.external_id.clone())) {
                return false;
            }
            category_matches(tracked.category.as_deref(), item.category.as_deref(), &item.labels)
                && normalize_title(&item.title) == target_norm
        }) {
            let old_ext_id = tracked.external_id.clone();
            let ext_id = matched.external_id.clone();
            let mut active: tracked_downloads::ActiveModel = tracked.clone().into();
            active.external_id = Set(Some(ext_id.clone()));
            active.updated_at = Set(Utc::now().fixed_offset());
            if let Ok(updated) = active.update(&deps.db).await {
                tracing::info!(
                    tracked_id = %tracked.id,
                    old_external_id = ?old_ext_id,
                    new_external_id = %ext_id,
                    title = %tracked.release_title,
                    "re-linked tracked download to client queue item by title"
                );
                *tracked = updated;
                claimed.insert((tracked.client_id.clone(), ext_id));
            }
        }
    }

    // 2. Process each tracked download
    for mut tracked in tracked_rows {
        let Some(client_row) = clients_by_id.get(&tracked.client_id) else {
            continue;
        };

        let Some(ext_id) = tracked.external_id.clone() else {
            if client_health.get(&tracked.client_id).copied().unwrap_or(false) {
                tracing::warn!(
                    tracked_id = %tracked.id,
                    client = %client_row.name,
                    title = %tracked.release_title,
                    category = ?tracked.category,
                    "tracked download has no external_id and did not match any client queue/history item"
                );
            }
            continue;
        };

        let Some(q_item) = queue_by_key.get(&(tracked.client_id.clone(), ext_id.clone()))
        else {
            // If client was reachable and a seeding torrent is no longer present, treat cleanup as done
            if tracked.state == "imported_seeding"
                && client_health.get(&tracked.client_id).copied().unwrap_or(false)
            {
                let _ = update_tracked_state(
                    &deps.db,
                    &tracked,
                    "imported",
                    Some("Torrent no longer present in client; marked imported".to_string()),
                )
                .await;
                summary.seeding_cleaned += 1;
            } else if client_health.get(&tracked.client_id).copied().unwrap_or(false) {
                let age_secs = Utc::now()
                    .signed_duration_since(tracked.grabbed_at.with_timezone(&Utc))
                    .num_seconds();
                if age_secs >= 300
                    && matches!(
                        tracked.state.as_str(),
                        "queued" | "downloading" | "relocating" | "importing"
                    )
                {
                    tracing::warn!(
                        tracked_id = %tracked.id,
                        client = %client_row.name,
                        external_id = %ext_id,
                        title = %tracked.release_title,
                        "tracked download vanished from healthy client; marking removed to free slot"
                    );
                    let _ = update_tracked_state(
                        &deps.db,
                        &tracked,
                        "removed",
                        Some("Download no longer present in client queue or history".to_string()),
                    )
                    .await;
                } else {
                    tracing::warn!(
                        tracked_id = %tracked.id,
                        client = %client_row.name,
                        external_id = %ext_id,
                        title = %tracked.release_title,
                        category = ?tracked.category,
                        state = %tracked.state,
                        "tracked download external_id not found in client queue or history"
                    );
                }
            }
            continue;
        };

        let indexer_opt = tracked
            .indexer_id
            .as_deref()
            .and_then(|id| indexers_by_id.get(id));

        // Case A: Post-seed cleanup for already-imported torrents
        if tracked.state == "imported_seeding" {
            if is_seeding_finished(q_item, &tracked, &cfg, indexer_opt) {
                if client_row.remove_completed
                    && let Err(err) = cleanup_queue_item_in_client(
                        &deps.db,
                        &deps.secret_key,
                        &deps.http_client,
                        &tracked.client_id,
                        &q_item.external_id,
                        true,
                    )
                    .await
                {
                    tracing::warn!(
                        tracked_id = %tracked.id,
                        error = %err,
                        "failed to remove finished seeding torrent"
                    );
                    continue;
                }
                let _ = update_tracked_state(
                    &deps.db,
                    &tracked,
                    "imported",
                    Some("Seeding goal met; torrent cleaned up".to_string()),
                )
                .await;
                deps.events.publish(AppEvent::QueueUpdated);
                summary.seeding_cleaned += 1;
            }
            continue;
        }

        // Case B: Failed downloads
        if q_item.status == "failed" {
            let reason = q_item
                .error_message
                .clone()
                .unwrap_or_else(|| "Download failed in client".to_string());
            let fallback_grabbed = handle_failed_download_with_reason(
                deps,
                &cfg,
                &tracked,
                q_item,
                client_row,
                "download_failed",
                &reason,
                None,
                client_row.remove_failed,
            )
            .await?;
            summary.failed += 1;
            if fallback_grabbed {
                summary.fallbacks_grabbed += 1;
            }
            continue;
        }

        // Hook 1: Mid-download malware/extension check for torrents (as soon as metadata loads)
        if tracked.protocol == "torrent"
            && (tracked.state == "queued" || tracked.state == "downloading")
            && cfg.malware_blocker_enabled
            && !tracked.files_checked
            && !q_item.is_metadata_stalled
        {
            match fetch_torrent_files(
                &deps.db,
                &deps.secret_key,
                &deps.http_client,
                &tracked.client_id,
                &ext_id,
            )
            .await
            {
                Ok(files) if !files.is_empty() => {
                    let path_refs: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
                    match inspect_file_paths(&path_refs, &cfg) {
                        HygieneVerdict::Blocked {
                            reason,
                            offending_file,
                        } => {
                            let msg = format!(
                                "Blocked by malware/hygiene filter ({reason}): {offending_file}"
                            );
                            let fallback_grabbed = handle_failed_download_with_reason(
                                deps,
                                &cfg,
                                &tracked,
                                q_item,
                                client_row,
                                &reason,
                                &msg,
                                Some(&offending_file),
                                true,
                            )
                            .await?;
                            summary.failed += 1;
                            if fallback_grabbed {
                                summary.fallbacks_grabbed += 1;
                            }
                            continue;
                        }
                        HygieneVerdict::Clean | HygieneVerdict::PackedArchiveOnly => {
                            let mut active: tracked_downloads::ActiveModel = tracked.clone().into();
                            active.files_checked = Set(true);
                            active.updated_at = Set(Utc::now().fixed_offset());
                            if let Ok(updated) = active.update(&deps.db).await {
                                tracked = updated;
                            }
                        }
                    }
                }
                Ok(_) => {
                    // Metadata not loaded yet; keep files_checked = false and retry next tick
                }
                Err(err) => {
                    tracing::debug!(
                        tracked_id = %tracked.id,
                        error = %err,
                        "could not fetch torrent file list for mid-download check"
                    );
                }
            }
        }

        // Case B.5: Waiting for opt-in Cache -> Array torrent relocation to finish
        if tracked.state == "relocating" {
            if q_item.status == "moving" {
                continue;
            }
            let reloc_target = client_row
                .seed_relocate_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let moved = match (reloc_target, q_item.remote_output_path.as_deref()) {
                (Some(target), Some(remote)) => path_is_within(remote, target),
                (None, _) => true,
                _ => false,
            };
            if moved {
                match handle_completed_download(deps, &cfg, &tracked, q_item, client_row, indexer_opt).await {
                    Ok(ImportOutcome::Imported) => summary.imported += 1,
                    Ok(ImportOutcome::NeedsManual) => summary.needs_manual += 1,
                    Ok(ImportOutcome::Killed { fallback_grabbed }) => {
                        summary.failed += 1;
                        if fallback_grabbed {
                            summary.fallbacks_grabbed += 1;
                        }
                    }
                    Ok(ImportOutcome::RetryLater) => {}
                    Err(err) => {
                        tracing::error!(
                            tracked_id = %tracked.id,
                            error = ?err,
                            "unexpected error during post-relocation CDH import"
                        );
                    }
                }
            } else if (Utc::now() - tracked.updated_at.with_timezone(&Utc)) > Duration::minutes(10) {
                let msg = format!(
                    "Torrent relocation to '{}' did not complete within 10 minutes (current path: '{}').",
                    reloc_target.unwrap_or(""),
                    q_item.remote_output_path.as_deref().unwrap_or("unknown")
                );
                if let Ok(ImportOutcome::NeedsManual) =
                    record_import_retry(&deps.db, &cfg, &tracked, &msg).await
                {
                    summary.needs_manual += 1;
                }
            }
            continue;
        }

        // Case C: Ready to import (or relocate first if client.seed_relocate_path is configured)
        let is_stale_importing = tracked.state == "importing"
            && (Utc::now() - tracked.updated_at.with_timezone(&Utc)) > Duration::minutes(5);
        if is_ready_to_import(&tracked, q_item)
            && (tracked.state == "queued" || tracked.state == "downloading" || is_stale_importing)
        {
            if tracked.protocol == "torrent"
                && let Some(reloc_path) = client_row
                    .seed_relocate_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                let already_relocated = q_item
                    .remote_output_path
                    .as_deref()
                    .is_some_and(|remote| path_is_within(remote, reloc_path));
                if !already_relocated {
                    match relocate_queue_item(
                        &deps.db,
                        &deps.secret_key,
                        &deps.http_client,
                        &tracked.client_id,
                        &q_item.external_id,
                        reloc_path,
                    )
                    .await
                    {
                        Ok(()) => {
                            let msg = format!(
                                "Relocating torrent to '{reloc_path}' before hardlink import."
                            );
                            let _ = update_tracked_state(
                                &deps.db,
                                &tracked,
                                "relocating",
                                Some(msg),
                            )
                            .await;
                            let _ = insert_activity(
                                &deps.db,
                                "relocated",
                                &tracked,
                                None,
                                client_row,
                                serde_json::json!({
                                    "external_id": q_item.external_id,
                                    "from": q_item.remote_output_path,
                                    "to": reloc_path,
                                }),
                            )
                            .await;
                            deps.events.publish(AppEvent::QueueUpdated);
                            summary.relocating += 1;
                        }
                        Err(err) => {
                            let msg = format!("Failed to relocate completed torrent to '{reloc_path}': {err}");
                            tracing::warn!(
                                tracked_id = %tracked.id,
                                error = %err,
                                "failed to relocate completed torrent"
                            );
                            if let Ok(ImportOutcome::NeedsManual) =
                                record_import_retry(&deps.db, &cfg, &tracked, &msg).await
                            {
                                summary.needs_manual += 1;
                            }
                        }
                    }
                    continue;
                }
            }

            match handle_completed_download(deps, &cfg, &tracked, q_item, client_row, indexer_opt).await {
                Ok(ImportOutcome::Imported) => summary.imported += 1,
                Ok(ImportOutcome::NeedsManual) => summary.needs_manual += 1,
                Ok(ImportOutcome::Killed { fallback_grabbed }) => {
                    summary.failed += 1;
                    if fallback_grabbed {
                        summary.fallbacks_grabbed += 1;
                    }
                }
                Ok(ImportOutcome::RetryLater) => {}
                Err(err) => {
                    tracing::error!(
                        tracked_id = %tracked.id,
                        error = ?err,
                        "unexpected error during CDH import"
                    );
                }
            }
            continue;
        }

        // Case D: Active queued/downloading state sync & Hook 3 (Stalled / Metadata-stuck cleanup)
        if tracked.state == "queued" && q_item.status == "downloading" {
            if let Ok(updated) =
                update_tracked_state(&deps.db, &tracked, "downloading", None).await
            {
                tracked = updated;
            }
        } else if tracked.state == "downloading" && q_item.status == "queued"
            && let Ok(updated) = update_tracked_state(&deps.db, &tracked, "queued", None).await
        {
            tracked = updated;
        }

        if cfg.stalled_cleanup_enabled
            && (tracked.state == "queued" || tracked.state == "downloading")
        {
            let exempt = tracked
                .indexer_id
                .as_deref()
                .and_then(|id| indexers_by_id.get(id))
                .is_some_and(|idx| idx.skip_stalled_strikes);

            if exempt {
                if tracked.stalled_since.is_some() {
                    let mut active: tracked_downloads::ActiveModel = tracked.into();
                    active.stalled_since = Set(None);
                    active.updated_at = Set(Utc::now().fixed_offset());
                    let _ = active.update(&deps.db).await;
                }
            } else {
                let is_meta_stuck = q_item.is_metadata_stalled;
                let is_dl_stalled = !is_meta_stuck
                    && q_item.progress_pct < 100.0
                    && q_item.download_speed_bps == 0
                    && (q_item.is_stalled
                        || (q_item.status == "queued" && q_item.seeder_count == Some(0)));

                if is_meta_stuck || is_dl_stalled {
                    let now_utc = Utc::now();
                    if let Some(since) = tracked.stalled_since {
                        let elapsed_mins = (now_utc - since.with_timezone(&Utc)).num_minutes();
                        let threshold_mins = if is_meta_stuck {
                            i64::from(cfg.max_metadata_mins)
                        } else {
                            i64::from(cfg.max_stalled_mins)
                        };
                        if elapsed_mins >= threshold_mins {
                            let msg = if is_meta_stuck {
                                format!(
                                    "Stuck fetching torrent metadata for {elapsed_mins}m (limit {}m).",
                                    cfg.max_metadata_mins
                                )
                            } else {
                                format!(
                                    "Download stalled with 0 B/s for {elapsed_mins}m (limit {}m).",
                                    cfg.max_stalled_mins
                                )
                            };
                            let fallback_grabbed = handle_failed_download_with_reason(
                                deps,
                                &cfg,
                                &tracked,
                                q_item,
                                client_row,
                                "stalled_download",
                                &msg,
                                None,
                                true,
                            )
                            .await?;
                            summary.failed += 1;
                            if fallback_grabbed {
                                summary.fallbacks_grabbed += 1;
                            }
                        }
                    } else {
                        let mut active: tracked_downloads::ActiveModel = tracked.into();
                        active.stalled_since = Set(Some(now_utc.fixed_offset()));
                        active.updated_at = Set(now_utc.fixed_offset());
                        let _ = active.update(&deps.db).await;
                    }
                } else if tracked.stalled_since.is_some() {
                    let mut active: tracked_downloads::ActiveModel = tracked.into();
                    active.stalled_since = Set(None);
                    active.updated_at = Set(Utc::now().fixed_offset());
                    let _ = active.update(&deps.db).await;
                }
            }
        } else if tracked.stalled_since.is_some() {
            let mut active: tracked_downloads::ActiveModel = tracked.into();
            active.stalled_since = Set(None);
            active.updated_at = Set(Utc::now().fixed_offset());
            let _ = active.update(&deps.db).await;
        }
    }

    Ok(summary)
}

enum ImportOutcome {
    Imported,
    NeedsManual,
    Killed { fallback_grabbed: bool },
    RetryLater,
}

fn is_ready_to_import(tracked: &tracked_downloads::Model, item: &QueueItem) -> bool {
    item.status == "completed"
        || (tracked.protocol == "torrent"
            && item.status == "seeding"
            && item.progress_pct >= 100.0)
}

fn is_seeding_finished(
    item: &QueueItem,
    tracked: &tracked_downloads::Model,
    cfg: &AutomationConfig,
    indexer: Option<&indexers::Model>,
) -> bool {
    if item.status == "completed" || (item.status == "paused" && item.progress_pct >= 100.0) {
        return true;
    }
    if item.status != "seeding" || item.progress_pct < 100.0 {
        return false;
    }

    let ratio_limit = indexer
        .and_then(|i| i.seed_ratio_limit)
        .or(cfg.default_seed_ratio_limit);
    if let Some(limit) = ratio_limit.filter(|r| *r >= 0.0)
        && item.seed_ratio.is_some_and(|r| r >= limit)
    {
        return true;
    }

    let is_season_pack = serde_json::from_str::<Vec<String>>(&tracked.episode_ids_json)
        .map(|eps| eps.len() > 1)
        .unwrap_or(false);
    let time_limit_mins = if is_season_pack {
        indexer
            .and_then(|i| i.season_pack_seed_time_mins)
            .or_else(|| indexer.and_then(|i| i.seed_time_limit_mins))
            .or(cfg.default_seed_time_limit_mins)
    } else {
        indexer
            .and_then(|i| i.seed_time_limit_mins)
            .or(cfg.default_seed_time_limit_mins)
    };
    if let Some(mins) = time_limit_mins.filter(|m| *m >= 0) {
        let limit_secs = i64::from(mins).saturating_mul(60);
        if item.seed_time_secs.is_some_and(|s| s >= limit_secs) {
            return true;
        }
    }

    false
}

async fn handle_completed_download(
    deps: &TaskDeps,
    cfg: &AutomationConfig,
    tracked: &tracked_downloads::Model,
    q_item: &QueueItem,
    client_row: &download_clients::Model,
    indexer_opt: Option<&indexers::Model>,
) -> Result<ImportOutcome> {
    let raw_path = q_item
        .mapped_output_path
        .as_deref()
        .or(q_item.remote_output_path.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let Some(local_path_str) = raw_path else {
        return record_import_retry(
            &deps.db,
            cfg,
            tracked,
            "Download client did not report an output path. Check Remote Path Mappings in Settings → Download Clients.",
        )
        .await;
    };

    if let Err(err) = crate::routes::media_management::validate_import_source_path(
        local_path_str,
        &deps.config.config_dir,
    ) {
        let msg = format!("Refusing to import from blocked path '{local_path_str}': {err:?}");
        mark_needs_manual(&deps.db, tracked, client_row, &msg).await?;
        deps.events.publish(AppEvent::QueueUpdated);
        return Ok(ImportOutcome::NeedsManual);
    }

    let local_path = PathBuf::from(local_path_str);
    let lp_check = local_path.clone();
    let (path_exists, has_unpack, all_disk_files) = tokio::task::spawn_blocking(move || {
        let exists = std::fs::symlink_metadata(&lp_check)
            .map(|m| !m.file_type().is_symlink())
            .unwrap_or(false);
        if !exists {
            return (false, false, Vec::new());
        }
        let unpack = has_active_unpack_markers(&lp_check);
        if unpack {
            return (true, true, Vec::new());
        }
        let files = discover_all_files(&lp_check);
        (true, false, files)
    })
    .await
    .unwrap_or((false, false, Vec::new()));

    if !path_exists {
        return record_import_retry(
            &deps.db,
            cfg,
            tracked,
            &format!(
                "Output path '{}' not accessible locally. Configure a Remote Path Mapping in Settings → Download Clients.",
                local_path.display()
            ),
        )
        .await;
    }

    if has_unpack {
        return record_import_retry(
            &deps.db,
            cfg,
            tracked,
            "Download appears to still be unpacking or writing partial files (.part / _UNPACK_).",
        )
        .await;
    }

    // Hook 2: Pre-import disk hygiene check (Usenet + Torrents)
    if cfg.malware_blocker_enabled && !all_disk_files.is_empty() {
        let disk_strs: Vec<String> = all_disk_files
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        let disk_refs: Vec<&str> = disk_strs.iter().map(String::as_str).collect();
        match inspect_file_paths(&disk_refs, cfg) {
            HygieneVerdict::Blocked {
                reason,
                offending_file,
            } => {
                let msg = format!(
                    "Blocked prior to import ({reason}): {offending_file}"
                );
                let fallback_grabbed = handle_failed_download_with_reason(
                    deps,
                    cfg,
                    tracked,
                    q_item,
                    client_row,
                    &reason,
                    &msg,
                    Some(&offending_file),
                    true,
                )
                .await?;
                return Ok(ImportOutcome::Killed { fallback_grabbed });
            }
            HygieneVerdict::PackedArchiveOnly => {
                let msg = "Packed archive detected (.rar/.zip) — extract before importing";
                mark_needs_manual(&deps.db, tracked, client_row, msg).await?;
                deps.events.publish(AppEvent::QueueUpdated);
                return Ok(ImportOutcome::NeedsManual);
            }
            HygieneVerdict::Clean => {}
        }
    }

    // Transition to importing
    let importing_row = update_tracked_state(&deps.db, tracked, "importing", None).await?;

    // Discover importable video files (off Tokio worker thread)
    let lp_vid = local_path.clone();
    let video_files = tokio::task::spawn_blocking(move || discover_video_files(&lp_vid))
        .await
        .unwrap_or_default();
    if video_files.is_empty() {
        let msg = format!(
            "No importable video files found in '{}'.",
            local_path.display()
        );
        mark_needs_manual(&deps.db, &importing_row, client_row, &msg).await?;
        deps.events.publish(AppEvent::QueueUpdated);
        return Ok(ImportOutcome::NeedsManual);
    }

    // Resolve media_item_id & version_target_id
    let Some(media_item_id) = importing_row.media_item_id.clone() else {
        let msg = "Download is not linked to a library media item; manual import required.";
        mark_needs_manual(&deps.db, &importing_row, client_row, msg).await?;
        deps.events.publish(AppEvent::QueueUpdated);
        return Ok(ImportOutcome::NeedsManual);
    };

    let Some(media_item) = media_items::Entity::find_by_id(&media_item_id)
        .one(&deps.db)
        .await?
    else {
        let msg = format!("Linked media item '{media_item_id}' no longer exists.");
        mark_needs_manual(&deps.db, &importing_row, client_row, &msg).await?;
        deps.events.publish(AppEvent::QueueUpdated);
        return Ok(ImportOutcome::NeedsManual);
    };

    let version_target_id = if let Some(vt_id) = importing_row.version_target_id.clone() {
        vt_id
    } else {
        let targets = version_targets::Entity::find()
            .filter(version_targets::Column::MediaItemId.eq(&media_item.id))
            .all(&deps.db)
            .await?;
        if targets.len() == 1 {
            targets[0].id.clone()
        } else {
            let msg = format!(
                "Ambiguous version target ({} targets for '{}'); manual import required.",
                targets.len(),
                media_item.title
            );
            mark_needs_manual(&deps.db, &importing_row, client_row, &msg).await?;
            deps.events.publish(AppEvent::QueueUpdated);
            return Ok(ImportOutcome::NeedsManual);
        }
    };

    // Match files to (path, Option<episode_id>) before touching disk
    let plan = match build_import_plan(
        &deps.db,
        &media_item,
        &video_files,
        Some(&importing_row.release_title),
    )
    .await?
    {
        Ok(pairs) => pairs,
        Err(ambiguity_msg) => {
            mark_needs_manual(&deps.db, &importing_row, client_row, &ambiguity_msg).await?;
            deps.events.publish(AppEvent::QueueUpdated);
            return Ok(ImportOutcome::NeedsManual);
        }
    };

    let mm_cfg = media_management::load_config(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();
    let import_mode = if importing_row.protocol == "torrent" {
        if mm_cfg.use_hardlinks {
            ImportMode::HardlinkOrCopy
        } else {
            ImportMode::Copy
        }
    } else {
        ImportMode::Move
    };

    let mut copy_fallback_detected = false;
    let mut imported_count = 0usize;

    for (file_path, episode_id) in plan {
        // On retry of a partially imported multi-file torrent, skip files whose slot was
        // already imported from this same release so we don't re-import them as false upgrades.
        if importing_row.retry_count > 0
            && let Some(existing_file) =
                find_existing_media_file(&deps.db, &version_target_id, episode_id.as_deref()).await?
        {
            let file_base = file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let same_release = existing_file.original_filename.as_deref().is_some_and(|orig| {
                (!importing_row.release_title.trim().is_empty()
                    && orig.eq_ignore_ascii_case(importing_row.release_title.trim()))
                    || orig.eq_ignore_ascii_case(file_base)
            });
            if same_release {
                imported_count += 1;
                continue;
            }
        }

        let is_upgrade = detect_existing_media_file(
            &deps.db,
            &version_target_id,
            episode_id.as_deref(),
        )
        .await?;

        let import_res = import_downloaded_file(
            &deps.db,
            &mm_cfg,
            &ImportFileRequest {
                source_path: file_path.to_string_lossy().to_string(),
                version_target_id: version_target_id.clone(),
                episode_id: episode_id.clone(),
                mode: Some(import_mode),
                release_title: (!importing_row.release_title.trim().is_empty())
                    .then(|| importing_row.release_title.clone()),
            },
        )
        .await;

        let res = match import_res {
            Ok(r) => r,
            Err(err) => {
                let msg = format!("Import failed for '{}': {err}", file_path.display());
                insert_activity(
                    &deps.db,
                    "import_failed",
                    &importing_row,
                    episode_id.clone(),
                    client_row,
                    serde_json::json!({
                        "source_path": file_path.to_string_lossy(),
                        "error": err.to_string(),
                    }),
                )
                .await?;
                return record_import_retry(&deps.db, cfg, &importing_row, &msg).await;
            }
        };

        let is_copy_fallback = importing_row.protocol == "torrent"
            && mm_cfg.use_hardlinks
            && res.transfer_method == "copy";
        if is_copy_fallback {
            copy_fallback_detected = true;
        }

        let event_type = if is_upgrade { "upgraded" } else { "imported" };
        insert_activity(
            &deps.db,
            event_type,
            &importing_row,
            episode_id.clone(),
            client_row,
            serde_json::json!({
                "source_path": res.source_path,
                "destination_path": res.destination_path,
                "relative_path": res.relative_path,
                "transfer_method": res.transfer_method,
                "copy_fallback_warning": is_copy_fallback && cfg.warn_on_copy_fallback,
                "is_upgrade": is_upgrade,
                "probed": res.probed,
                "disambiguated": res.disambiguated,
                "warning": res.warning,
            }),
        )
        .await?;

        // Notify media servers (Plex / Jellyfin / Emby) asynchronously so an offline
        // media server never stalls multi-episode imports.
        let ms_db = deps.db.clone();
        let ms_key = deps.secret_key.clone();
        let ms_http = deps.http_client.clone();
        let ms_dest = res.destination_path.clone();
        tokio::spawn(async move {
            notify_media_servers_on_import(&ms_db, &ms_key, &ms_http, Some(&ms_dest), is_upgrade)
                .await;
        });

        // Dispatch Import / Upgrade notification
        let notif_event = if is_upgrade {
            NotificationEvent::Upgrade
        } else {
            NotificationEvent::Import
        };
        let notif_title = if is_upgrade {
            format!("Upgraded: {}", media_item.title)
        } else {
            format!("Imported: {}", media_item.title)
        };
        let payload = NotificationPayload::new(
            notif_event,
            notif_title,
            format!(
                "{} imported via {} ({})",
                importing_row.release_title, res.transfer_method, res.relative_path
            ),
            Some(serde_json::json!({
                "media_item_id": media_item.id,
                "title": media_item.title,
                "release_title": importing_row.release_title,
                "destination_path": res.destination_path,
                "transfer_method": res.transfer_method,
                "is_upgrade": is_upgrade,
            })),
        );
        let notif_db = deps.db.clone();
        let notif_key = deps.secret_key.clone();
        let notif_http = deps.http_client.clone();
        tokio::spawn(async move {
            dispatch_notification(&notif_db, &notif_key, &notif_http, payload).await;
        });

        deps.events.publish(AppEvent::MediaUpdated {
            media_item_id: media_item.id.clone(),
            reason: event_type.to_string(),
        });
        deps.events.publish(AppEvent::DownloadImported {
            tracked_download_id: importing_row.id.clone(),
            media_item_id: Some(media_item.id.clone()),
            title: media_item.title.clone(),
            is_upgrade,
        });

        imported_count += 1;
    }

    if imported_count == 0 {
        return Ok(ImportOutcome::NeedsManual);
    }

    // Post-import state transition & client cleanup
    let now = Utc::now().fixed_offset();
    let copy_warning = if copy_fallback_detected && cfg.warn_on_copy_fallback {
        Some("Hardlink fell back to copy (cross-filesystem mount detected).".to_string())
    } else {
        None
    };

    let final_state = if importing_row.protocol == "usenet" {
        if client_row.remove_completed
            && let Err(err) = cleanup_queue_item_in_client(
                &deps.db,
                &deps.secret_key,
                &deps.http_client,
                &importing_row.client_id,
                &q_item.external_id,
                true,
            )
            .await
        {
            tracing::warn!(
                tracked_id = %importing_row.id,
                error = %err,
                "failed to remove completed usenet job from client"
            );
        }
        "imported"
    } else if client_row.remove_completed
        && is_seeding_finished(q_item, &importing_row, cfg, indexer_opt)
    {
        match cleanup_queue_item_in_client(
            &deps.db,
            &deps.secret_key,
            &deps.http_client,
            &importing_row.client_id,
            &q_item.external_id,
            true,
        )
        .await
        {
            Ok(_) => "imported",
            Err(err) => {
                tracing::warn!(
                    tracked_id = %importing_row.id,
                    error = %err,
                    "failed to remove already-finished torrent from client; keeping imported_seeding for retry"
                );
                "imported_seeding"
            }
        }
    } else if client_row.remove_completed && q_item.status == "seeding" {
        // Private tracker / seeding torrent: wait until client finishes seeding before removing
        "imported_seeding"
    } else {
        "imported"
    };

    let mut active: tracked_downloads::ActiveModel = importing_row.clone().into();
    active.state = Set(final_state.to_string());
    active.status_message = Set(copy_warning);
    active.imported_at = Set(Some(now));
    active.updated_at = Set(now);
    active.update(&deps.db).await?;

    // Optional Cross-Seed webhook notification (bounded to 5s so an offline host cannot stall CDH)
    if importing_row.protocol == "torrent"
        && let Some(cs_url) = cfg
            .cross_seed_webhook_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            dispatch_cross_seed_webhook(
                &deps.db,
                &deps.secret_key,
                &deps.http_client,
                cs_url,
                &q_item.external_id,
                local_path_str,
            ),
        )
        .await;
    }

    deps.events.publish(AppEvent::QueueUpdated);
    Ok(ImportOutcome::Imported)
}

pub(crate) async fn dispatch_cross_seed_webhook(
    db: &DatabaseConnection,
    secret_key: &crate::crypto::SecretKey,
    http_client: &crate::http_client::HttpClientFactory,
    webhook_url: &str,
    info_hash: &str,
    local_path: &str,
) {
    if let Err(err) = crate::http_client::reject_cloud_metadata_url(webhook_url) {
        tracing::warn!(info_hash, error = %err, "cross-seed webhook URL blocked by SSRF policy");
        return;
    }
    let Ok(client) = http_client.build_no_redirects(false, None) else {
        return;
    };
    let api_key = load_cross_seed_api_key(db, secret_key)
        .await
        .ok()
        .flatten();
    let mut req = client.post(webhook_url).json(&serde_json::json!({
        "infoHash": info_hash,
        "path": local_path,
    }));
    if let Some(key) = api_key {
        req = req.header("X-Api-Key", key);
    }
    match req.send().await {
        Ok(res) if !res.status().is_success() => {
            tracing::warn!(
                info_hash,
                status = %res.status(),
                "cross-seed webhook returned non-success HTTP status (non-fatal)"
            );
        }
        Err(err) => {
            tracing::warn!(
                info_hash,
                error = %err.without_url(),
                "cross-seed webhook delivery failed (non-fatal)"
            );
        }
        Ok(_) => {}
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_failed_download_with_reason(
    deps: &TaskDeps,
    cfg: &AutomationConfig,
    tracked: &tracked_downloads::Model,
    q_item: &QueueItem,
    client_row: &download_clients::Model,
    blocklist_reason: &str,
    status_message: &str,
    offending_file: Option<&str>,
    remove_from_client: bool,
) -> Result<bool> {
    let now = Utc::now().fixed_offset();

    // 1. Transition tracked download to failed
    let mut active: tracked_downloads::ActiveModel = tracked.clone().into();
    active.state = Set("failed".to_string());
    active.status_message = Set(Some(status_message.to_string()));
    active.updated_at = Set(now);
    let failed_row = active.update(&deps.db).await?;

    // 2. Insert into download_blocklist (use the detailed failure message when the code is generic `download_failed`)
    let human_reason = if !status_message.trim().is_empty() {
        status_message.trim()
    } else {
        blocklist_reason
    };
    let stored_blocklist_reason = if blocklist_reason == "download_failed" {
        human_reason
    } else {
        blocklist_reason
    };
    download_blocklist::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        media_item_id: Set(failed_row.media_item_id.clone()),
        indexer_name: Set(failed_row.indexer_name.clone()),
        protocol: Set(failed_row.protocol.clone()),
        release_title: Set(failed_row.release_title.clone()),
        download_id: Set(Some(q_item.external_id.clone())),
        reason: Set(stored_blocklist_reason.to_string()),
        created_at: Set(now),
    }
    .insert(&deps.db)
    .await?;

    // 3. Insert activity_history entries (`failed` and `blocklisted`)
    insert_activity(
        &deps.db,
        "failed",
        &failed_row,
        None,
        client_row,
        serde_json::json!({
            "external_id": q_item.external_id,
            "reason": human_reason,
            "blocklist_reason": blocklist_reason,
            "offending_file": offending_file,
        }),
    )
    .await?;
    insert_activity(
        &deps.db,
        "blocklisted",
        &failed_row,
        None,
        client_row,
        serde_json::json!({
            "external_id": q_item.external_id,
            "reason": human_reason,
            "code": blocklist_reason,
            "offending_file": offending_file,
        }),
    )
    .await?;

    // 4. Remove from client if configured / forced by hygiene (without spamming a "removed" history row)
    if remove_from_client
        && let Err(err) = cleanup_queue_item_in_client(
            &deps.db,
            &deps.secret_key,
            &deps.http_client,
            &failed_row.client_id,
            &q_item.external_id,
            true,
        )
        .await
    {
        tracing::warn!(
            tracked_id = %failed_row.id,
            error = %err,
            "failed to remove failed/blocked download from client"
        );
    }

    // 5. Publish SSE event & HealthIssue notification
    deps.events.publish(AppEvent::DownloadFailed {
        tracked_download_id: failed_row.id.clone(),
        media_item_id: failed_row.media_item_id.clone(),
        title: failed_row.release_title.clone(),
        reason: status_message.to_string(),
    });
    deps.events.publish(AppEvent::QueueUpdated);

    let payload = NotificationPayload::new(
        NotificationEvent::DownloadFailed,
        format!("Download Failed: {}", failed_row.release_title),
        format!(
            "Download failed in {} ({status_message}). Release was blocklisted.",
            client_row.name
        ),
        Some(serde_json::json!({
            "tracked_download_id": failed_row.id,
            "media_item_id": failed_row.media_item_id,
            "release_title": failed_row.release_title,
            "client_name": client_row.name,
            "reason": status_message,
            "offending_file": offending_file,
        })),
    );
    let notif_db = deps.db.clone();
    let notif_key = deps.secret_key.clone();
    let notif_http = deps.http_client.clone();
    tokio::spawn(async move {
        dispatch_notification(&notif_db, &notif_key, &notif_http, payload).await;
    });

    // 6. Trigger at most 1x automatic fallback search
    if cfg.auto_fallback_on_failure
        && !failed_row.fallback_triggered
        && let Some(media_item_id) = failed_row.media_item_id.clone()
    {
        // Persist fallback_triggered = true BEFORE invoking search
        let mut mark_fb: tracked_downloads::ActiveModel = failed_row.clone().into();
        mark_fb.fallback_triggered = Set(true);
        mark_fb.updated_at = Set(Utc::now().fixed_offset());
        mark_fb.update(&deps.db).await?;

        let episode_ids: Vec<String> =
            serde_json::from_str(&failed_row.episode_ids_json).unwrap_or_default();

        let mut season: Option<i32> = None;
        let mut episode: Option<i32> = None;
        if episode_ids.len() == 1
            && let Ok(Some(ep)) = episodes::Entity::find_by_id(&episode_ids[0])
                .one(&deps.db)
                .await
        {
            season = Some(ep.season_number);
            episode = Some(ep.episode_number);
        }

        let search_req = InteractiveSearchRequest {
            query: None,
            media_item_id: Some(media_item_id),
            version_target_id: failed_row.version_target_id.clone(),
            episode_ids,
            search_type: None,
            season,
            episode,
            quality_profile_id: None,
            edition: None,
            categories: Vec::new(),
            limit: Some(50),
        };

        match run_automatic_search(
            &deps.db,
            &deps.secret_key,
            &deps.http_client,
            &deps.release_tokens,
            Some(&deps.events),
            search_req,
        )
        .await
        {
            Ok(resp) => {
                if let Some(grabbed) = resp.grabbed {
                    // Mark the newly-created fallback grab with fallback_triggered = true
                    // so a second consecutive failure never loops.
                    if let Ok(Some(new_row)) =
                        tracked_downloads::Entity::find_by_id(&grabbed.tracked_download_id)
                            .one(&deps.db)
                            .await
                    {
                        let mut active_new: tracked_downloads::ActiveModel = new_row.into();
                        active_new.fallback_triggered = Set(true);
                        active_new.updated_at = Set(Utc::now().fixed_offset());
                        let _ = active_new.update(&deps.db).await;
                    }
                    return Ok(true);
                }
            }
            Err(err) => {
                tracing::warn!(
                    tracked_id = %failed_row.id,
                    error = %err,
                    "fallback automatic search failed"
                );
            }
        }
    }

    Ok(false)
}

fn is_anime_extra_dir_component(comp: &str) -> bool {
    matches!(
        comp.trim().to_ascii_lowercase().as_str(),
        "ncop"
            | "nced"
            | "ncop & nced"
            | "ncop_nced"
            | "extras"
            | "extra"
            | "bonus"
            | "menu"
            | "menus"
            | "bdmenu"
            | "pv"
            | "cm"
            | "fonts"
            | "scans"
            | "cds"
            | "ost"
            | "creditless"
            | "op"
            | "ed"
            | "oped"
    )
}

fn is_in_anime_extra_subdir(path: &std::path::Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    parent
        .components()
        .rev()
        .take(2)
        .any(|c| is_anime_extra_dir_component(&c.as_os_str().to_string_lossy()))
}

fn is_movie_extra_dir_component(comp: &str) -> bool {
    matches!(
        comp.trim().to_ascii_lowercase().as_str(),
        "extras"
            | "extra"
            | "featurettes"
            | "featurette"
            | "bonus"
            | "deleted scenes"
            | "deleted_scenes"
            | "behind the scenes"
            | "behind_the_scenes"
            | "interviews"
            | "trailers"
            | "trailer"
            | "sample"
            | "samples"
            | "shorts"
            | "other"
    )
}

fn is_movie_extra_file(path: &std::path::Path) -> bool {
    if let Some(parent) = path.parent()
        && parent
            .components()
            .rev()
            .take(2)
            .any(|c| is_movie_extra_dir_component(&c.as_os_str().to_string_lossy()))
    {
        return true;
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let tokens: Vec<&str> = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    tokens.iter().any(|t| {
        matches!(
            *t,
            "featurette" | "featurettes" | "trailer" | "trailers" | "deleted" | "extras"
        )
    })
}

fn looks_like_multipart_movie(path: &std::path::Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    for tok in stem.split(|c: char| !c.is_ascii_alphanumeric()) {
        if let Some(rest) = tok
            .strip_prefix("disc")
            .or_else(|| tok.strip_prefix("disk"))
            .or_else(|| tok.strip_prefix("cd"))
            .or_else(|| tok.strip_prefix("part"))
            .or_else(|| tok.strip_prefix("pt"))
            && !rest.is_empty()
            && rest.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

pub async fn build_import_plan(
    db: &DatabaseConnection,
    media_item: &media_items::Model,
    video_files: &[PathBuf],
    release_title: Option<&str>,
) -> Result<std::result::Result<Vec<(PathBuf, Option<String>)>, String>> {
    if media_item.media_type == "movies" {
        if video_files.len() == 1 {
            return Ok(Ok(vec![(video_files[0].clone(), None)]));
        }
        // Filter out extras/featurettes/trailers/samples in subdirectories or filenames.
        let main_candidates: Vec<PathBuf> = video_files
            .iter()
            .filter(|p| !is_movie_extra_file(p))
            .cloned()
            .collect();
        if main_candidates.len() == 1 {
            return Ok(Ok(vec![(main_candidates[0].clone(), None)]));
        }
        // If multiple non-extra files exist, never auto-pick multi-part splits (disc1/cd1/part1);
        // otherwise auto-pick the main feature only when it is >= 100 MB and >= 10x larger than
        // every other video file (e.g. a 12 GB feature alongside a 200 MB unflagged bonus clip).
        let any_multipart = main_candidates.iter().any(|p| looks_like_multipart_movie(p));
        if !any_multipart && main_candidates.len() > 1 {
            let mut sized: Vec<(u64, PathBuf)> = main_candidates
                .iter()
                .map(|p| {
                    let sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    (sz, p.clone())
                })
                .collect();
            sized.sort_by_key(|b| std::cmp::Reverse(b.0));
            const MIN_DOMINANT_MOVIE_BYTES: u64 = 100 * 1024 * 1024;
            if sized[0].0 >= MIN_DOMINANT_MOVIE_BYTES
                && sized[0].0 >= sized[1].0.saturating_mul(10)
            {
                return Ok(Ok(vec![(sized[0].1.clone(), None)]));
            }
        }
        return Ok(Err(format!(
            "Found {} video files for movie '{}'; manual import required.",
            video_files.len(),
            media_item.title
        )));
    }

    // TV / Anime: parse every video file and match unambiguously to an episode row
    let eps = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(&media_item.id))
        .all(db)
        .await?;

    let is_anime = media_item.media_type.eq_ignore_ascii_case("anime")
        || media_item.series_type.eq_ignore_ascii_case("anime");

    let release_season = release_title
        .map(parse_release_name)
        .and_then(|p| p.season);

    let mut pairs = Vec::with_capacity(video_files.len());
    let mut matched_ep_ids: HashSet<String> = HashSet::new();

    for path in video_files {
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let parsed = parse_release_name(fname);

        // Skip anime Blu-ray extras (`NCOP`, `NCED`, `PV`, `CM`, `Menu`, `Extras/`, `Fonts/`)
        if is_anime && (parsed.is_extra || is_in_anime_extra_subdir(path)) {
            continue;
        }

        let parent_season = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .and_then(|dir| {
                crate::library::parser::extract_season_from_folder(dir)
                    .or_else(|| parse_release_name(dir).season)
            });
        let effective_season = parsed.season.or(parent_season).or(release_season);
        let bare_ep = if parsed.episode.is_none() && parsed.absolute_episode.is_none() {
            crate::library::parser::extract_bare_episode_number(fname)
        } else {
            None
        };
        let effective_ep = parsed.episode.or(parsed.absolute_episode).or(bare_ep);

        let matched = if let (Some(s), Some(e)) = (effective_season, parsed.episode) {
            eps.iter()
                .find(|ep| ep.season_number == s && ep.episode_number == e)
                .or_else(|| {
                    eps.iter().find(|ep| {
                        ep.scene_season_number == Some(s) && ep.scene_episode_number == Some(e)
                    })
                })
        } else if let Some(abs) = parsed.absolute_episode {
            eps.iter()
                .find(|ep| ep.absolute_number == Some(abs))
                .or_else(|| {
                    eps.iter().find(|ep| ep.scene_absolute_number == Some(abs))
                })
                .or_else(|| {
                    effective_season.and_then(|s| {
                        eps.iter()
                            .find(|ep| ep.season_number == s && ep.episode_number == abs)
                    })
                })
                .or_else(|| {
                    if is_anime {
                        eps.iter().find(|ep| ep.scene_episode_number == Some(abs))
                    } else {
                        None
                    }
                })
        } else if let Some(air_date) = extract_air_date_str(fname) {
            eps.iter()
                .find(|ep| ep.air_date.as_deref() == Some(air_date.as_str()))
        } else if let (Some(s), Some(e)) = (effective_season, effective_ep) {
            eps.iter()
                .find(|ep| ep.season_number == s && ep.episode_number == e)
                .or_else(|| {
                    eps.iter().find(|ep| {
                        ep.scene_season_number == Some(s) && ep.scene_episode_number == Some(e)
                    })
                })
        } else if let Some(e) = bare_ep {
            eps.iter()
                .find(|ep| ep.absolute_number == Some(e) || (ep.season_number == 1 && ep.episode_number == e))
        } else {
            None
        };

        let Some(ep_row) = matched else {
            return Ok(Err(format!(
                "Could not match video file '{fname}' to an episode of '{}'; manual import required.",
                media_item.title
            )));
        };

        if !matched_ep_ids.insert(ep_row.id.clone()) {
            return Ok(Err(format!(
                "Multiple video files matched S{:02}E{:02} of '{}'; manual import required.",
                ep_row.season_number, ep_row.episode_number, media_item.title
            )));
        }

        pairs.push((path.clone(), Some(ep_row.id.clone())));
    }

    if pairs.is_empty() {
        return Ok(Err(format!(
            "No importable episode video files found for '{}'; manual import required.",
            media_item.title
        )));
    }

    Ok(Ok(pairs))
}

fn extract_air_date_str(fname: &str) -> Option<String> {
    static RE_DATE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?:^|[^0-9])((?:19|20)\d{2})[.\-_ ](0[1-9]|1[0-2])[.\-_ ](0[1-9]|[12]\d|3[01])(?:$|[^0-9])",
        )
        .unwrap()
    });
    RE_DATE
        .captures(fname)
        .map(|c| format!("{}-{}-{}", &c[1], &c[2], &c[3]))
}

async fn find_existing_media_file(
    db: &DatabaseConnection,
    version_target_id: &str,
    episode_id: Option<&str>,
) -> Result<Option<media_files::Model>> {
    let mut q = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(version_target_id));
    q = match episode_id {
        Some(ep_id) => q.filter(media_files::Column::EpisodeId.eq(ep_id)),
        None => q.filter(media_files::Column::EpisodeId.is_null()),
    };
    Ok(q.one(db).await?)
}

async fn detect_existing_media_file(
    db: &DatabaseConnection,
    version_target_id: &str,
    episode_id: Option<&str>,
) -> Result<bool> {
    Ok(find_existing_media_file(db, version_target_id, episode_id)
        .await?
        .is_some())
}

async fn record_import_retry(
    db: &DatabaseConnection,
    cfg: &AutomationConfig,
    tracked: &tracked_downloads::Model,
    msg: &str,
) -> Result<ImportOutcome> {
    let next_retry = tracked.retry_count + 1;
    let reached_max = next_retry >= cfg.max_import_retries.max(1);
    let next_state = if reached_max {
        "needs_manual_import"
    } else {
        "downloading"
    };

    let mut active: tracked_downloads::ActiveModel = tracked.clone().into();
    active.retry_count = Set(next_retry);
    active.state = Set(next_state.to_string());
    active.status_message = Set(Some(msg.to_string()));
    active.updated_at = Set(Utc::now().fixed_offset());
    active.update(db).await?;

    if reached_max {
        Ok(ImportOutcome::NeedsManual)
    } else {
        Ok(ImportOutcome::RetryLater)
    }
}

async fn mark_needs_manual(
    db: &DatabaseConnection,
    tracked: &tracked_downloads::Model,
    client_row: &download_clients::Model,
    msg: &str,
) -> Result<()> {
    update_tracked_state(db, tracked, "needs_manual_import", Some(msg.to_string())).await?;
    insert_activity(
        db,
        "import_failed",
        tracked,
        None,
        client_row,
        serde_json::json!({ "reason": msg }),
    )
    .await?;
    Ok(())
}

async fn update_tracked_state(
    db: &DatabaseConnection,
    tracked: &tracked_downloads::Model,
    new_state: &str,
    status_message: Option<String>,
) -> Result<tracked_downloads::Model> {
    let mut active: tracked_downloads::ActiveModel = tracked.clone().into();
    active.state = Set(new_state.to_string());
    if status_message.is_some() {
        active.status_message = Set(status_message);
    }
    active.updated_at = Set(Utc::now().fixed_offset());
    Ok(active.update(db).await?)
}

async fn insert_activity(
    db: &DatabaseConnection,
    event_type: &str,
    tracked: &tracked_downloads::Model,
    episode_id: Option<String>,
    client_row: &download_clients::Model,
    details: serde_json::Value,
) -> Result<()> {
    activity_history::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        event_type: Set(event_type.to_string()),
        media_item_id: Set(tracked.media_item_id.clone()),
        version_target_id: Set(tracked.version_target_id.clone()),
        episode_id: Set(episode_id),
        tracked_download_id: Set(Some(tracked.id.clone())),
        source_title: Set(tracked.release_title.clone()),
        quality: Set(tracked.quality.clone()),
        custom_format_score: Set(tracked.custom_format_score),
        protocol: Set(Some(tracked.protocol.clone())),
        indexer_name: Set(tracked.indexer_name.clone()),
        download_client_name: Set(Some(client_row.name.clone())),
        details_json: Set(details.to_string()),
        created_at: Set(Utc::now().fixed_offset()),
    }
    .insert(db)
    .await?;
    Ok(())
}

fn discover_all_files(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(root_meta) = std::fs::symlink_metadata(path) else {
        return out;
    };
    if root_meta.file_type().is_symlink() {
        return out;
    }
    if root_meta.is_file() {
        out.push(path.to_path_buf());
        return out;
    }

    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            // Never follow symlinks (prevents infinite dir loops and arbitrary file exfiltration).
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file() {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn discover_video_files(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(root_meta) = std::fs::symlink_metadata(path) else {
        return out;
    };
    if root_meta.file_type().is_symlink() {
        return out;
    }
    if root_meta.is_file() {
        if is_video_file(path) {
            out.push(path.to_path_buf());
        }
        return out;
    }

    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(name.as_str(), "sample" | "samples" | "extras" | "featurettes") {
                    continue;
                }
                stack.push(p);
            } else if ft.is_file() && is_video_file(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn is_unpack_marker_name(name: &str) -> bool {
    name.starts_with("_UNPACK_") || name.ends_with(".part") || name.ends_with(".!qB")
}

fn has_active_unpack_markers(path: &Path) -> bool {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && is_unpack_marker_name(name)
    {
        return true;
    }
    let Ok(root_meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return false;
    }
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if is_unpack_marker_name(&name) {
                return true;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    false
}

fn category_matches(
    tracked_cat: Option<&str>,
    item_cat: Option<&str>,
    item_labels: &[String],
) -> bool {
    fn norm(c: Option<&str>) -> Option<&str> {
        c.map(str::trim)
            .filter(|s| !s.is_empty() && *s != "*" && !s.eq_ignore_ascii_case("default"))
    }
    let Some(tc) = norm(tracked_cat) else {
        return true;
    };
    if !item_labels.is_empty() {
        return item_labels
            .iter()
            .filter_map(|l| norm(Some(l.as_str())))
            .any(|l| tc.eq_ignore_ascii_case(l));
    }
    match norm(item_cat) {
        Some(ic) => tc.eq_ignore_ascii_case(ic),
        None => true,
    }
}

fn normalize_title(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let stripped = lower
        .strip_suffix(".nzb")
        .or_else(|| lower.strip_suffix(".torrent"))
        .unwrap_or(&lower);
    stripped
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn path_is_within(remote_path: &str, base_dir: &str) -> bool {
    let norm_remote = remote_path.trim().replace('\\', "/");
    let norm_base = base_dir
        .trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_string();
    if norm_base.is_empty() {
        return false;
    }
    norm_remote == norm_base
        || norm_remote
            .strip_prefix(&norm_base)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_matches_supports_transmission_multi_labels() {
        let labels = vec![
            "4k".to_string(),
            "marquee-movies".to_string(),
            "private".to_string(),
        ];
        // Even though "4k" sorts before "marquee-movies", matching checks all labels.
        assert!(category_matches(
            Some("marquee-movies"),
            Some("4k"),
            &labels
        ));
        assert!(category_matches(
            Some("MARQUEE-MOVIES"),
            Some("4k"),
            &labels
        ));
        assert!(!category_matches(
            Some("marquee-tv"),
            Some("4k"),
            &labels
        ));
        // Clients without multi-labels still compare item_cat directly.
        assert!(category_matches(Some("marquee-tv"), Some("marquee-tv"), &[]));
        assert!(!category_matches(Some("marquee-tv"), Some("marquee-movies"), &[]));
    }
}
