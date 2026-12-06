# Deep Dive & Staged Agent Handoff: Closing the Autonomous Media Loop

## 1. Goal & Architecture Overview

Marquee already has all the individual building blocks of a unified Sonarr + Radarr + Prowlarr replacement:
- **Media & Files:** `src/library/` (`scanner.rs`, `parser.rs`, `importer.rs`, `lifecycle.rs`, `mediainfo.rs`, `naming.rs`, `tmdb.rs`)
- **Quality & Multi-Version:** `src/quality/` (`scorer.rs`, `sync.rs`) + `version_targets`
- **Indexers:** `src/indexers/` (Newznab/Torznab + Prowlarr + `search.rs`)
- **Download Clients:** `src/downloads/` (qBittorrent, SABnzbd, NZBGet, Transmission, Deluge + `remote_path_mappings` + `download_blocklist`)
- **Downstream Hooks:** `media_servers::notify_media_servers_on_import` and `notifications::dispatch_notification`

`TaskRegistry` (`src/tasks.rs`) currently only runs `session_cleanup` and `config_backup`. This plan closes the **autonomous background loop** in **two clean, independently shippable stages**, with first-class support for **private tracker seeding/ratio rules** and **Unraid Cache → Array workflows**.

```mermaid
flowchart LR
    RSS["RSS Sync / Bounded Sweep"] -->|"Score + Filter Blocklist + Backpressure"| Grab["grab_release() + Push Seed Limits"]
    Grab -->|"Insert tracked_downloads + history + Grab notif"| Client["Download Client"]
    Client -->|"CDH Poller (60s)"| Check{"Status?"}
    Check -->|"Completed (opt-in relocate enabled)"| Reloc["API setLocation / move_storage (NVMe -> Array Seed Dir)"]
    Reloc -->|"Move Complete"| Import["importer::import_file() (Hardlink / Move)"]
    Check -->|"Completed / Seeding (direct)"| Import
    Import -->|"ffprobe + Rename + Media Server Refresh + Notif"| Seed{"Torrent Seeding?"}
    Seed -->|"Yes"| Seeding["State: imported_seeding (wait for ratio/time limit)"]
    Seeding -->|"Client Paused/Done & remove_completed"| Cleanup["Remove Torrent + Torrent-Side Hardlink"]
    Seed -->|"Usenet / Done"| Done["State: imported"]
    Check -->|"Ambiguous"| Manual["State: needs_manual_import (Queue UI)"]
    Check -->|"Failed / Errored"| Fail["Blocklist + Remove + 1x Fallback Search"]
```

---

## 2. Database Schema & Migration

### Migration: `migration/src/m20260112_000001_tracked_downloads_and_history.rs`
*(Dual SQLite + PostgreSQL compatible. Register in `migration/src/lib.rs` and add SeaORM entities in `src/db/entities/`.)*

#### A. New Table: `tracked_downloads`
Links a download client job (`client_id` + `external_id`) to Marquee's internal media model (`media_item_id`, `version_target_id`, `episode_ids_json`).

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `String` (UUID PK) | |
| `client_id` | `String` (indexed) | Ref to `download_clients.id` |
| `external_id` | `Option<String>` (indexed) | Infohash / NZO ID / torrent ID (nullable if client didn't return one on add; backfilled on first poll match) |
| `protocol` | `String` | `torrent` \| `usenet` |
| `category` | `Option<String>` | Category submitted to client |
| `release_title` | `String` | Original grabbed release title |
| `indexer_id` | `Option<String>` | Source indexer |
| `indexer_name` | `Option<String>` | Denormalized for history/blocklist |
| `media_item_id` | `Option<String>` (indexed) | Target movie/series |
| `version_target_id` | `Option<String>` (indexed) | Target multi-version slot (1080p vs 4K, etc.) |
| `episode_ids_json` | `String` | JSON array of target `episodes.id` (empty for movies; 1 or many for TV/season packs) |
| `quality` | `Option<String>` | Parsed canonical quality at grab time |
| `custom_format_score` | `Option<i32>` | Score at grab time |
| `size_bytes` | `Option<i64>` | |
| `state` | `String` (indexed) | `queued` \| `downloading` \| `relocating` \| `importing` \| `imported_seeding` \| `imported` \| `needs_manual_import` \| `failed` \| `removed` |
| `status_message` | `Option<String>` | Human-readable status, ambiguity details, copy-fallback warning, or error |
| `retry_count` | `i32` (default `0`) | Guards against infinite import/relocate loops |
| `fallback_triggered` | `bool` (default `false`) | Ensures failed download triggers at most 1 automatic fallback search |
| `grabbed_at` | `DateTimeWithTimeZone` | |
| `imported_at` | `Option<DateTimeWithTimeZone>` | |
| `updated_at` | `DateTimeWithTimeZone` | |

#### B. New Table: `activity_history`
Immutable timeline of automation and user actions.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `String` (UUID PK) | |
| `event_type` | `String` (indexed) | `grabbed` \| `imported` \| `upgraded` \| `failed` \| `blocklisted` \| `import_failed` \| `relocated` \| `deleted` |
| `media_item_id` | `Option<String>` (indexed) | |
| `version_target_id` | `Option<String>` | |
| `episode_id` | `Option<String>` | |
| `tracked_download_id` | `Option<String>` | |
| `source_title` | `String` | Release title or filename |
| `quality` | `Option<String>` | |
| `custom_format_score` | `Option<i32>` | |
| `protocol` | `Option<String>` | `torrent` \| `usenet` |
| `indexer_name` | `Option<String>` | |
| `download_client_name` | `Option<String>` | |
| `details_json` | `String` | JSON metadata (destination path, transfer method, hardlink vs copy, old file replaced on upgrade, error reason) |
| `created_at` | `DateTimeWithTimeZone` (indexed) | |

#### C. Column Additions on Existing Tables
- On `indexers`:
  - `seed_ratio_limit: Option<f64>` (nullable — per-tracker ratio goal, e.g., `1.0`, `2.0`)
  - `seed_time_limit_mins: Option<i32>` (nullable — per-tracker minimum seed time in minutes, e.g., `10080` for 7 days)
  - `last_rss_guid: Option<String>` (nullable — RSS high-water mark)
  - `last_rss_pub_date: Option<DateTimeWithTimeZone>` (nullable — RSS high-water mark)
- On `download_clients`:
  - `seed_relocate_path: Option<String>` (nullable — opt-in remote path in the client's filesystem to relocate completed torrents to before hardlink import, e.g., `/data/torrents-seed` for Unraid NVMe → Array setups)

---

## 3. Stage 1 Handoff — Core Autonomous Pipeline (Backend) ✅ Implemented

> **Scope for Coding Agent (PR 1):** Migration, `TaskRegistry` dependency wiring, tracked grabs + seed-limit push, blocklist filtering in search, Completed Download Handling (CDH) with hardlink-first & private-tracker `imported_seeding` lifecycle, Failed Download Handling with 1× fallback search, and end-to-end `wiremock` integration tests.

### 1.1 `TaskRegistry` Wiring (`src/tasks.rs`, `src/main.rs`)
- Extend `TaskRegistry::new` to accept a `TaskDeps` bundle containing `secret_key: Arc<SecretKey>`, `http_client: HttpClientFactory`, `events: EventBus`, and `release_tokens: ReleaseTokenStore` alongside `db`, `sessions`, `config`.
- Enforce an atomic check-and-set on `TaskStatus::Running` inside `run_now` so a manual "Run Now" and a scheduler tick can never execute the same task concurrently.
- Register the `completed_download_handling` task (default interval: `60s`).

### 1.2 Tracked Grabs, Per-Indexer Seed Limits & Blocklist Filtering
- **Push Seed Limits to Torrent Clients (`src/downloads/mod.rs`, `src/downloads/clients/{qbittorrent,transmission,deluge}.rs`):**
  - Extend `AddDownloadRequest` with `seed_ratio_limit: Option<f64>` and `seed_time_limit_mins: Option<i32>`.
  - **qBittorrent:** pass `ratioLimit` and `seedingTimeLimit` on `POST /api/v2/torrents/add` when set.
  - **Transmission:** apply `seedRatioLimit` / `seedRatioMode` (and `seedIdleLimit` when supported) via `torrent-set` after `torrent-add` returns the hash.
  - **Deluge:** apply `stop_at_ratio` / `stop_ratio` via `core.set_torrent_options` when set.
  - Resolve effective limits as: `indexer override` → `global torrent settings fallback` → `None` (defer to client defaults).
- **Record Tracked Grabs (`src/downloads/manager.rs`, `src/indexers/search.rs`, `src/routes/downloads.rs`):**
  - Extend `GrabReleaseRequest` with optional `media_item_id`, `version_target_id`, `episode_ids`, `indexer_id`, `indexer_name`, `quality`, `custom_format_score`, `size_bytes`.
  - On successful `grab_release`:
    1. Insert `tracked_downloads` (`state = "queued"`).
    2. Insert `activity_history` (`event_type = "grabbed"`).
    3. Dispatch `notifications::dispatch_notification(..., NotificationEvent::Grab, ...)`.
    4. Publish `AppEvent::QueueUpdated`.
  - **External ID Backfill:** When `add_download` returns `None` (e.g., qBittorrent URL add), CDH matches `tracked_downloads` rows where `external_id IS NULL` and `grabbed_at` is within 30 minutes by `(client_id, category)` + normalized `release_title`, and backfills `external_id`.
- **Enforce `download_blocklist` in Search (`src/indexers/search.rs`):**
  - Load blocklist entries during `run_search_internal` and mark matching releases rejected (`"Release is blocklisted"`) so automatic searches and fallback searches never re-grab a failed/bad release.

### 1.3 Completed & Failed Download Handling (`src/automation/cdh.rs`)
Create `src/automation/` (`mod.rs`, `config.rs`, `cdh.rs`).

1. Poll `downloads::manager::fetch_all_queues(&db, &secret_key, &http_client)`.
2. Load `tracked_downloads` with `state IN ('queued', 'downloading', 'importing', 'imported_seeding')`.
3. **Active downloads (`queued` / `downloading`):** Sync `tracked_downloads.state` and backfill `external_id` if needed.
4. **Ready to import (`status == "completed"` OR (`protocol == "torrent"` AND `status == "seeding"` AND `progress_pct >= 100.0`)):**
   - Skip if already `importing`, `imported_seeding`, `imported`, or `needs_manual_import`.
   - Resolve `mapped_output_path` (fallback `remote_output_path`). Verify local path exists and contains no active unpack markers (`.part`, `_UNPACK_`). If missing, increment `retry_count` and record a clear `status_message` pointing to Remote Path Mappings; after `max_import_retries`, transition to `needs_manual_import`.
   - Transition `state = "importing"`.
   - Discover video files via `parser::is_video_file` (ignoring samples/extras).
   - Choose `ImportMode`:
     - **Torrent:** `ImportMode::HardlinkOrCopy` (never moves a seeding torrent). If `ImportFileResult.transfer_method` fell back to `"copy"`, record a non-fatal warning in `status_message` and `activity_history.details_json` (cross-filesystem mount detected).
     - **Usenet:** `ImportMode::Move`.
   - Match Movie (1 main file) or TV/Anime (parse `SxxExx` per file → match `episodes`). If ambiguous, transition to `needs_manual_import` with details (never guess destructively).
   - Detect upgrade (whether `version_target_id` / `episode_id` already had an attached `media_files` row) and call `library::importer::import_file(...)`.
   - **Post-Import Side Effects:**
     - Insert `activity_history` (`imported` or `upgraded`).
     - Call `media_servers::notify_media_servers_on_import(&db, &secret_key, &http_client, Some(&dest_path), is_upgrade)`.
     - Call `notifications::dispatch_notification(..., NotificationEvent::Import | Upgrade, ...)`.
     - Publish `AppEvent::MediaUpdated` + `AppEvent::DownloadImported`.
   - **Post-Import State & Client Cleanup:**
     - **Usenet:** Set `state = "imported"`, `imported_at = Some(now)`. If `client.remove_completed == true`, remove from client (`delete_files = true`).
     - **Torrent:** Set `imported_at = Some(now)`. If `client.remove_completed == true` and client is still actively seeding (`status == "seeding"`), set `state = "imported_seeding"` and **do not remove**. If `client.remove_completed == false`, set `state = "imported"`.
5. **Post-Seed Cleanup (`state == "imported_seeding"`):**
   - On subsequent CDH ticks, check the torrent's client status.
   - Only once the client reports seeding completed/paused (`status == "completed"` or `status == "paused"` with `progress_pct >= 100.0` — e.g. qBit `pausedUP`/`stoppedUP` after hitting its ratio/seed-time limit), call `remove_queue_item(..., delete_files = true, blocklist = false)` to remove the torrent-side hardlink (leaving the `/data/media/...` hardlink 100% intact) and transition `state = "imported"`.
   - *(Note: Expose torrent ratio/seeding state cleanly on `QueueItem` in `src/downloads/mod.rs` so qBit/Transmission/Deluge distinguish `seeding` vs `completed`/seed-goal-met accurately!)*
6. **Failed Downloads (`status == "failed"`):**
   - Transition `state = "failed"`, insert into `download_blocklist` (`reason = "download_failed"`), insert `activity_history` (`failed` + `blocklisted`).
   - If `client.remove_failed == true`, remove from client (`delete_files = true, blocklist = false`).
   - Publish `AppEvent::DownloadFailed` + `NotificationEvent::HealthIssue`.
   - If `auto_fallback_on_failure == true` and `!tracked.fallback_triggered` and `tracked.media_item_id.is_some()`: set `fallback_triggered = true` in DB first, then call `run_automatic_search` for that target.

### 1.4 Stage 1 Integration Tests (`tests/autonomous_loop.rs`)
Using `tests/common/mod.rs` + `wiremock` + `tempfile`:
- **Happy Path (Torrent):** Grab with per-indexer seed limits → assert `ratioLimit`/`seedingTimeLimit` sent to mock qBit → flip to `seeding` (100%) → run CDH → assert hardlink in root folder, `state == "imported_seeding"`, torrent NOT removed while seeding, Plex refresh + Import notif fired → flip mock qBit to `pausedUP` (`completed`) → run CDH → assert torrent removed and `state == "imported"` while media file still exists!
- **Happy Path (Usenet):** Grab → flip SABnzbd to `completed` → run CDH → assert moved, `state == "imported"`, removed from SAB.
- **Failed → Blocklist → 1× Fallback:** Flip to `failed` → run CDH → assert blocklisted, `fallback_triggered == true`, next best release grabbed, and a second failure does NOT loop.
- **Ambiguous Import:** Unparseable/multi-file folder → run CDH → assert `state == "needs_manual_import"` and no files moved.

---

## 4. Stage 2 Handoff — RSS Sync, Bounded Sweeps, Optional Relocation & UI ✅ Implemented

> **Scope for Coding Agent (PR 2):** RSS Sync task, bounded Missing/Upgrade Sweep with queue backpressure, opt-in Cache → Array torrent relocation (`seed_relocate_path`), Automation & Torrent/Seeding Settings API + UI, and Queue / Activity History / Manual Import UI.

### 2.1 Automation & Torrent/Seeding Config (`src/automation/config.rs`, `src/routes/settings.rs`)
Stored in `settings` under `automation.config` (and exposed via `GET/PUT /api/v1/settings/automation`, guarded by `system.settings`):
- **Core Loop:** `cdh_enabled` (`true`), `cdh_interval_secs` (`60`), `auto_fallback_on_failure` (`true`), `max_import_retries` (`3`)
- **RSS Sync:** `rss_enabled` (`true`), `rss_interval_secs` (`900` — 15m)
- **Missing / Upgrade Sweep (Safely Bounded):**
  - `sweep_enabled: bool` (**`false` by default** — opt-in so large freshly-imported libraries never blast indexers)
  - `sweep_interval_secs: u64` (`21600` — 6h)
  - `sweep_batch_size: usize` (`10` items max per run)
  - `max_active_downloads: usize` (`15` — **queue backpressure**: pause sweep if active `queued`/`downloading` count ≥ cap)
  - `max_auto_grabs_per_hour: usize` (`20` — rolling 1-hour cap across automated grabs)
- **Torrent & Seeding Defaults:**
  - `default_seed_ratio_limit: Option<f64>` (fallback when indexer has no override)
  - `default_seed_time_limit_mins: Option<i32>` (fallback when indexer has no override)
  - `warn_on_copy_fallback: bool` (`true` — flag cross-filesystem copy fallbacks)

### 2.2 Optional Cache → Array Torrent Relocation (`src/automation/cdh.rs`, `src/downloads/clients/*`)
For Unraid/Docker users with a dedicated NVMe download pool separate from their Array `/media` share:
- Add `relocate_download(http, conn, external_id, destination_path)` to:
  - **qBittorrent:** `POST /api/v2/torrents/setLocation` (`hashes`, `location`)
  - **Transmission:** `torrent-set-location` (`ids`, `location`, `move: true`)
  - **Deluge:** `core.move_storage([id], dest)`
- **Opt-in CDH behavior when `client.seed_relocate_path` is configured (non-empty):**
  1. When a torrent reaches 100% and its `remote_output_path` is NOT already inside `seed_relocate_path`:
     - Call `relocate_download` to move it into `seed_relocate_path` (e.g., `/data/torrents-seed/<category>`).
     - Set `tracked_downloads.state = "relocating"`, insert `activity_history` (`relocated`).
  2. On subsequent CDH ticks, while `state == "relocating"`:
     - Wait until client reports the torrent is no longer moving (`status != "moving"`) AND `remote_output_path` starts with `seed_relocate_path`.
     - Proceed directly into normal `ImportMode::HardlinkOrCopy` — now both the relocated torrent and `/data/media` live on the Array filesystem, so hardlinking succeeds with **0 extra bytes** and the NVMe cache is immediately freed!

### 2.3 RSS Sync Task (`src/automation/rss.rs`, task id `rss_sync`)
1. Query enabled indexers with `enable_rss == true` and `backoff_until <= now`.
2. Fetch latest RSS feed (empty query, respecting `categories_json` & `rate_limit_per_min`), stopping at `last_rss_guid` / `last_rss_pub_date` and updating the cursor on success.
3. Match incoming releases against monitored `media_items` (respecting `min_availability` for movies and `air_date <= now` for monitored TV episodes) via TMDB/IMDb/TVDB ID attributes first, falling back to parsed title + year.
4. Skip targets with active `tracked_downloads` or matching `download_blocklist`.
5. Score via `quality::scorer::score_release`, enforce upgrade rules (`upgrade_allowed`, cutoff & CF cutoff score) against existing `media_files`, and grab the highest-scoring eligible release per `(version_target_id, episode_id)`.

### 2.4 Missing & Upgrade Sweep Task (`src/automation/sweep.rs`, task id `missing_upgrade_sweep`)
- Skip immediately if `!config.sweep_enabled`, or if active download count ≥ `max_active_downloads`, or if recent 1h automated grabs ≥ `max_auto_grabs_per_hour`.
- Fetch up to `sweep_batch_size` monitored missing or cutoff-unmet `version_targets` (ordered fairly by least-recently-updated/searched) and call `run_automatic_search` with a polite delay between items.

### 2.5 API Routes & Frontend UI
- **Backend Routes (`src/routes/downloads.rs`):**
  - `GET /api/v1/downloads/tracked` (`queue.view`)
  - `POST /api/v1/downloads/tracked/{id}/retry-import` (`queue.manage`)
  - `POST /api/v1/downloads/tracked/{id}/manual-import` (`queue.manage`)
  - `GET /api/v1/downloads/history` (`queue.view`)
- **Frontend (`ui/src/`):**
  - **`ui/src/views/QueueView.vue`:**
    - Show tracked state badges (`Queued`, `Downloading`, `Relocating`, `Importing`, `Imported (Seeding)`, `Needs Manual Import`, `Failed`) + link to `/media/:id`.
    - Add **Manual Import** modal for `needs_manual_import` items.
    - Add **Activity History** tab (`grabbed` / `imported` / `upgraded` / `relocated` / `failed` / `blocklisted`) with one-click "Blocklist & Re-search".
  - **`ui/src/views/settings/DownloadClientsSettings.vue`:**
    - Add a dedicated **Torrent & Seeding Settings** tab/section (global default seed ratio/time limits, copy-fallback warning toggle, and per-client optional **Seed Relocation Path** for Cache → Array setups).
  - **`ui/src/views/settings/IndexersSettings.vue`:**
    - Add optional per-indexer **Seed Ratio Limit** and **Seed Time Limit (minutes)** fields.
  - **`ui/src/views/settings/SystemSettings.vue`:**
    - Surface `completed_download_handling`, `rss_sync`, and `missing_upgrade_sweep` in the Tasks table + compact **Automation** settings card (intervals, sweep opt-in toggle, batch size, queue backpressure cap, hourly grab cap).

---

## 5. Stage 3 Handoff — Queue Hygiene, Mid-Download Malware Blocker & Private Tracker Protection ✅ Implemented

> **Scope for Coding Agent (PR 3):** Built-in Cleanuparr-style mid-download malware/extension blocking (at 0%+ downloaded via torrent client file-list APIs), pre-import disk safety check, `.rar`-safe archive detection, optional stalled/metadata-stuck cleanup with private-tracker protection, per-indexer private tracker rules (`season_pack_seed_time_mins`, `freeleech_only` / `prefer_freeleech`, `skip_stalled_strikes`), hybrid protocol preference (`usenet_first` / `torrent_first` / `score_only`), UI controls, and `wiremock` integration tests.

### 3.1 Migration: `migration/src/m20260113_000001_queue_hygiene_and_tracker_rules.rs`
*(Dual SQLite + PostgreSQL compatible. Register in `migration/src/lib.rs` and update corresponding SeaORM entities.)*

- **On `tracked_downloads`:**
  - `files_checked: bool` (default `false` — ensures torrent file-list API is queried once metadata arrives, avoiding per-tick spam)
  - `stalled_since: Option<DateTimeWithTimeZone>` (nullable — timestamp when download first entered stalled/metadata-stuck state; cleared whenever progress/speed resumes)
- **On `indexers`:**
  - `season_pack_seed_time_mins: Option<i32>` (nullable — stricter minimum seed time for TV season packs, overriding `seed_time_limit_mins` when grabbing a season pack)
  - `freeleech_mode: String` (default `"none"` — `"none"` | `"prefer"` | `"only"`)
  - `skip_stalled_strikes: bool` (default `false` — protects private trackers from premature Hit & Run strikes on slow seeders)

### 3.2 `AutomationConfig` Extensions (`src/automation/config.rs`)
Add `#[serde(default)]`-backed fields (backward compatible with existing `automation.config` JSON):
- **Malware / Blocked Extensions:**
  - `malware_blocker_enabled: bool` (default `true`)
  - `blocked_extensions: Vec<String>` (default: `[".lnk", ".exe", ".scr", ".bat", ".cmd", ".com", ".pif", ".vbs", ".vbe", ".js", ".jse", ".msi", ".msp", ".ps1", ".hta", ".arj", ".zipx"]`; note: keep `.iso` excluded by default to avoid breaking Blu-ray ISO users)
  - `block_no_video_torrents: bool` (default `true` — rejects torrents whose metadata lists 0 video files AND 0 archive files `.rar`/`.r00`/`.zip`/`.7z`)
- **Stalled / Metadata-Stuck Cleanup:**
  - `stalled_cleanup_enabled: bool` (default `false` — opt-in)
  - `max_stalled_mins: u32` (default `120`)
  - `max_metadata_mins: u32` (default `20` — for magnets stuck in `metaDL` with no peers)
- **Protocol Preference (Hybrid Usenet + Torrent):**
  - `protocol_preference: String` (default `"score_only"` — `"score_only"` | `"usenet_first"` | `"torrent_first"`)

### 3.3 Download Client File-List API (`src/downloads/mod.rs`, `src/downloads/clients/{qbittorrent,transmission,deluge}.rs`)
Add `pub struct TorrentFileEntry { pub path: String, pub size_bytes: u64 }` and `fetch_torrent_files(http, conn, external_id) -> Result<Vec<TorrentFileEntry>>`:
- **qBittorrent:** `GET /api/v2/torrents/files?hash=<external_id>` → map `name`, `size`.
- **Transmission:** `torrent-get` with `ids: [external_id]`, `fields: ["files"]` → map `name`, `length`.
- **Deluge:** `core.get_torrent_status(external_id, ["files"])` → map `path`, `size`.
- Also expose `is_metadata_stalled: bool` and `seeder_count: Option<i32>` (or `download_speed_bps == 0` + `status == "stalled"` / `"metaDL"`) on `QueueItem` so CDH can detect metadata-stuck vs. stalled downloads cleanly.

### 3.4 Mid-Download Malware Blocker & Stalled Strikes (`src/automation/cdh.rs`, new `src/automation/hygiene.rs`)
Create `src/automation/hygiene.rs` with pure, unit-tested inspection helpers:
- `inspect_file_paths(paths: &[&str], cfg: &AutomationConfig) -> HygieneVerdict` (`Clean` | `PackedArchiveOnly` | `Blocked { reason, offending_file }`):
  - Normalize extensions lowercase. If any file matches `cfg.blocked_extensions` → `Blocked { reason: format!("blocked_file_extension:{ext}"), offending_file }`.
  - If `paths.is_empty()` → `Clean` (magnet metadata not loaded yet — do NOT set `files_checked = true`!).
  - Check if any file is a video (`parser::is_video_file`) or archive (`.rar`, `.r00`–`.r99`, `.zip`, `.7z`, `.tar`).
  - If `0` video files and `>= 1` archive files → `PackedArchiveOnly` (safe for private tracker scene `.rar`s; never kill as malware!).
  - If `0` video files and `0` archive files and `cfg.block_no_video_torrents` → `Blocked { reason: "no_video_files", offending_file }`.
- **Hook 1 — Mid-Download Check in CDH (Torrents in `queued` / `downloading`):**
  - If `cfg.malware_blocker_enabled && !tracked.files_checked` and `external_id` is present:
    - Call `fetch_torrent_files`. If non-empty:
      - Run `inspect_file_paths`.
      - If `Blocked { reason, offending_file }`: immediately call `remove_queue_item(..., delete_files = true, blocklist = false)`, insert `download_blocklist` (`reason`), insert `activity_history` (`failed` + `blocklisted` with `offending_file` in `details_json`), set `state = "failed"`, notify (`NotificationEvent::HealthIssue`), publish `AppEvent::DownloadFailed`, and trigger 1× automatic fallback search (if `auto_fallback_on_failure && !fallback_triggered`).
      - Otherwise set `tracked.files_checked = true`.
- **Hook 2 — Pre-Import Disk Check in CDH (Usenet + Torrents):**
  - Right before `importer::import_file`, run `inspect_file_paths` over all files discovered in `mapped_output_path`:
    - If `Blocked`: abort import, remove from client (`delete_files = true`), blocklist, record `activity_history`, and trigger 1× fallback search.
    - If `PackedArchiveOnly`: set `state = "needs_manual_import"`, `status_message = "Packed archive detected (.rar/.zip) — extract before importing"` (do not delete or blocklist).
- **Hook 3 — Stalled / Metadata-Stuck Cleanup in CDH:**
  - If `cfg.stalled_cleanup_enabled` and `tracked.state` is `queued`/`downloading`:
    - Skip if linked indexer has `skip_stalled_strikes == true`.
    - If download is stuck in metadata (`is_metadata_stalled`) or stalled (`download_speed_bps == 0` and `progress_pct < 100.0` and `status` is stalled/queued with 0 peers):
      - Set `stalled_since = Some(now)` if `None`.
      - If elapsed ≥ `max_metadata_mins` (for metadata) or `max_stalled_mins` (for stalled): remove (`delete_files = true`), blocklist (`reason = "stalled_download"`), log `activity_history`, and trigger 1× fallback search.
    - Otherwise clear `stalled_since = None`.

### 3.5 Private Tracker Rules & Protocol Preference (`src/indexers/client.rs`, `src/indexers/search.rs`, `src/downloads/manager.rs`)
- **Freeleech Parsing (`src/indexers/client.rs`):** Parse `<torznab:attr name="downloadvolumefactor" value="..."/>` onto `RawRelease` (`pub download_volume_factor: Option<f64>`, `pub is_freeleech: bool` when `<= 0.0`).
- **Search & RSS Filtering/Scoring (`src/indexers/search.rs`, `src/automation/rss.rs`):**
  - If indexer `freeleech_mode == "only"` and `!release.is_freeleech`: reject with `"Non-freeleech release skipped (indexer set to Freeleech Only)"`.
  - If indexer `freeleech_mode == "prefer"` and `release.is_freeleech`: apply a tie-breaking / score bonus when sorting accepted candidates.
  - Apply `cfg.protocol_preference` (`"usenet_first"` | `"torrent_first"` | `"score_only"`) when ranking accepted candidates in automatic search & RSS sync.
- **Season Pack Seed Time (`src/downloads/manager.rs`):**
  - When grabbing a TV release with multiple episodes / parsed season pack (`parsed.is_season_pack` or `episode_ids.len() > 1`), prefer `indexer.season_pack_seed_time_mins` over `indexer.seed_time_limit_mins`.

### 3.6 Frontend UI (`ui/src/views/settings/`)
- **`DownloadClientsSettings.vue` (Torrent & Seeding / Queue Hygiene section):**
  - **Queue Hygiene & Malware Blocker** card: toggle `malware_blocker_enabled`, editable chip/tag list for `blocked_extensions`, toggle `block_no_video_torrents`, opt-in `stalled_cleanup_enabled` + `max_stalled_mins` / `max_metadata_mins`, and `protocol_preference` selector (`Score Only` / `Prefer Usenet` / `Prefer Torrent`).
- **`IndexersSettings.vue`:**
  - Add per-indexer fields for `season_pack_seed_time_mins`, `freeleech_mode` (`None` / `Prefer Freeleech` / `Freeleech Only`), and `skip_stalled_strikes` ("Protect private tracker from stalled strikes").

### 3.7 Stage 3 Tests (`tests/autonomous_loop.rs` + unit tests in `src/automation/hygiene.rs`)
- **Mid-Download Malware Kill:** Mock qBit returns a torrent at `0%` downloading with `Movie.2026.mkv.lnk` in `/api/v2/torrents/files` → run CDH → assert torrent is immediately deleted (`deleteFiles=true`), `download_blocklist` has `blocked_file_extension:.lnk`, `activity_history` logs the offending filename, and 1× fallback search grabs the clean release.
- **Packed `.rar` Safety:** Mock qBit returns `Movie.r00` + `Movie.rar` → assert NOT killed as malware mid-download, and upon completion transitions cleanly to `needs_manual_import` with archive message.
- **Stalled Cleanup + Private Tracker Exemption:** Verify stalled download is killed & blocklisted after `max_stalled_mins`, while an indexer with `skip_stalled_strikes = true` is left untouched.
- **Freeleech Only & Protocol Preference:** Verify `freeleech_mode = "only"` rejects `downloadvolumefactor="1"` and accepts `"0"`, and `usenet_first` selects Usenet over an equal-scoring Torrent.

---

## 6. Stage 4 Handoff — Human-Friendly Delay Profiles, Paid NZB Priority, TVMaze Pre-Air Guard & Cross-Seed Webhook

> **Scope for Coding Agent (PR 4):** Tag-based Delay Profiles with human-friendly presets & live plain-English summary, Paid NZB (Usenet) priority with fallback wait window, Usenet propagation age buffer, TVMaze broadcast `airstamp` vs. streaming `webChannel` pre-air guard, Queue "Delayed · Waiting" UI with one-click Grab Now / Cancel, optional Cross-Seed webhook in Torrent Settings, and `wiremock` integration tests. *(Note: Native `.rar` extraction / Unpackerr is intentionally NOT part of Stage 4.)*

### 4.1 Migration: `migration/src/m20260114_000001_delay_profiles_and_airtimes.rs`
*(Dual SQLite + PostgreSQL compatible. Register in `migration/src/lib.rs` and add/update SeaORM entities in `src/db/entities/`.)*

- **New Table: `delay_profiles`**
  - `id` (`String` UUID PK), `name` (`String`), `priority` (`i32`), `enabled` (`bool`, default `true`), `is_default` (`bool`, default `false`)
  - `preferred_protocol` (`String` — `"usenet"` | `"torrent"` | `"none"`, default `"usenet"`)
  - `usenet_delay_mins` (`i32`, default `0` — quality patience wait for Usenet releases below cutoff)
  - `torrent_delay_mins` (`i32`, default `0` — quality patience wait for Torrent releases below cutoff)
  - `fallback_protocol_delay_mins` (`i32`, default `60` — wait window before falling back from preferred protocol to non-preferred protocol, e.g., hold Torrent 60m for Paid NZB)
  - `min_usenet_age_mins` (`i32`, default `15` — Usenet propagation & anti-spam buffer measured from `published_at`)
  - `bypass_if_highest_quality` (`bool`, default `true` — skip quality wait when release meets target's cutoff quality & CF cutoff score)
  - `bypass_if_above_cf_score` (`Option<i32>` — optional CF score threshold to skip quality wait)
  - `tags_json` (`String`, default `"[]"` — empty = default fallback profile; non-empty = applies to `media_items` matching any tag)
  - `created_at`, `updated_at` (`DateTimeWithTimeZone`)
  - Seed 1 default profile in `src/db/seed.rs` if `delay_profiles` is empty (`name = "Default"`, `is_default = true`, `preferred_protocol = "usenet"`, `usenet_delay_mins = 0`, `torrent_delay_mins = 0`, `fallback_protocol_delay_mins = 60`, `min_usenet_age_mins = 15`, `bypass_if_highest_quality = true`).
- **New Table: `pending_delayed_grabs`**
  - `id` (`String` UUID PK), `delay_profile_id` (`Option<String>`)
  - `media_item_id` (`String` indexed), `version_target_id` (`String` indexed), `episode_ids_json` (`String`)
  - `indexer_id` (`Option<String>`), `indexer_name` (`Option<String>`), `protocol` (`String`)
  - `release_title` (`String`), `download_url_enc` (`String` — **MUST be ChaCha20-Poly1305 encrypted via `SecretKey`** since Newznab/Torznab URLs contain indexer API keys!)
  - `quality` (`Option<String>`), `custom_format_score` (`Option<i32>`), `size_bytes` (`Option<i64>`)
  - `reason` (`String` — human-readable reason shown in Queue UI, e.g. `"Waiting for 1080p WEB-DL"`, `"Waiting for Paid NZB"`, `"Usenet propagation buffer"`)
  - `published_at` (`DateTimeWithTimeZone`), `grab_after_at` (`DateTimeWithTimeZone` indexed)
  - `state` (`String` indexed — `"pending"` | `"grabbed"` | `"superseded"` | `"cancelled"`)
  - `created_at`, `updated_at` (`DateTimeWithTimeZone`)
- **Column Additions:**
  - On `media_items`: `broadcast_type: Option<String>` (`"broadcast"` | `"streaming"`), `network_name: Option<String>`, `tvmaze_id: Option<i64>`
  - On `episodes`: `air_timestamp: Option<DateTimeWithTimeZone>`, `runtime_mins: Option<i32>`

### 4.2 `AutomationConfig` & Secret Storage (`src/automation/config.rs`)
- Add `#[serde(default)]` fields to `AutomationConfig`:
  - `broadcast_pre_air_guard_enabled: bool` (default `true`)
  - `cross_seed_webhook_url: Option<String>` (default `None`)
- Store optional Cross-Seed API key encrypted in `settings` under `automation.cross_seed_api_key` (`encrypted = true` via `settings_store::set_setting`) — never store plaintext API keys inside `automation.config` JSON! Expose `has_cross_seed_api_key: bool` in the GET response and allow updating/clearing it on PUT.

### 4.3 TVMaze Broadcast vs. Streaming Enrichment (`src/library/tvmaze.rs`)
- Lightweight, zero-API-key client using `HttpClientFactory` (configurable base URL for `wiremock` tests, defaulting to `https://api.tvmaze.com`):
  - Look up show by IMDb ID (`/lookup/shows?imdb=...`) or TVDB ID (`/lookup/shows?thetvdb=...`), falling back to `/singlesearch/shows?q=...`.
  - Classify `broadcast_type`:
    - If `network` is present → `"broadcast"`, `network_name = network.name`.
    - Else if `webChannel` is present → `"streaming"`, `network_name = webChannel.name`.
  - Fetch `/shows/{tvmaze_id}/episodes` and populate `episodes.air_timestamp` (from `airstamp`) and `episodes.runtime_mins` (from `runtime`) for matching `(season, episode)`.
  - Run best-effort/non-blocking during TV metadata refresh/scan so TVMaze outages never block library scans.

### 4.4 Delay Profile Engine (`src/automation/delay.rs`) & RSS/CDH Integration
Create `src/automation/delay.rs` with pure, unit-tested decision logic:
- `evaluate_delay(candidate, target_ctx, profile, cfg, now) -> DelayDecision`:
  - `RejectPreAir { reason }` | `GrabNow` | `Hold { grab_after_at, reason }`
  - **Rule 1 (Broadcast Pre-Air Guard):** If `cfg.broadcast_pre_air_guard_enabled` AND `media_item.broadcast_type == Some("broadcast")` AND target episode has `air_timestamp` AND `now < air_timestamp` (or `air_timestamp + runtime_mins`, configurable or `air_timestamp`): return `RejectPreAir`. *(Automatically skipped for `broadcast_type == "streaming"` like Netflix/Hulu/Apple TV+, or when `air_timestamp` is unknown.)*
  - **Rule 2 (Usenet Propagation Buffer):** If `protocol == "usenet"` and `profile.min_usenet_age_mins > 0`: compute `prop_ready_at = published_at + min_usenet_age_mins`.
  - **Rule 3 (Protocol Priority Delay):** If `profile.preferred_protocol != "none"` and `protocol != profile.preferred_protocol` and `profile.fallback_protocol_delay_mins > 0`: compute `proto_ready_at = published_at + fallback_protocol_delay_mins`.
  - **Rule 4 (Quality Patience Delay):** Let `qual_delay = if usenet { usenet_delay_mins } else { torrent_delay_mins }`. If `qual_delay > 0` AND NOT bypassed (`bypass_if_highest_quality && meets_cutoff` OR `bypass_if_above_cf_score.is_some_and(|t| cf_score >= t)`): compute `qual_ready_at = published_at + qual_delay`.
  - Take `grab_after_at = max(prop_ready_at, proto_ready_at, qual_ready_at)`. If `grab_after_at > now` → `Hold { grab_after_at, reason }`; else → `GrabNow`.
- **Important:** Delay Profiles apply **only** to passive **RSS Sync** (`src/automation/rss.rs`) — manual interactive/auto searches always grab immediately!
- **RSS Sync Integration (`src/automation/rss.rs`):**
  - On `RejectPreAir`: skip candidate (log debug reason).
  - On `Hold`: upsert into `pending_delayed_grabs` (encrypting `download_url_enc`); if an existing `pending` row for the same `(version_target_id, episode_ids_json)` is worse (lower protocol priority / quality / CF score), mark the old one `superseded` and insert the better one.
  - On `GrabNow`: call `grab_release(...)` and mark any `pending` rows for the same `(version_target_id, episode_ids_json)` as `superseded`.
- **CDH Integration (`src/automation/cdh.rs`):**
  - On every 60s CDH tick, call `delay::process_due_delayed_grabs(...)`: find `pending_delayed_grabs` where `state == "pending"` AND `grab_after_at <= now`, skip/cancel if target is already satisfied/downloading/blocklisted, decrypt `download_url_enc`, call `grab_release(...)`, and mark `state = "grabbed"`.
  - **Cross-Seed Webhook:** After a torrent import succeeds in CDH, if `cfg.cross_seed_webhook_url` is set, send a best-effort `POST` to that URL with `{ "infoHash": external_id, "path": mapped_output_path }` (and optional `X-Api-Key` header if encrypted key is stored) without blocking or failing the import on webhook errors.

### 4.5 API Endpoints (`src/routes/settings.rs`, `src/routes/downloads.rs`)
- `GET /api/v1/settings/delay-profiles` (`system.settings`)
- `POST /api/v1/settings/delay-profiles` (`system.settings`)
- `PUT /api/v1/settings/delay-profiles/{id}` (`system.settings`)
- `DELETE /api/v1/settings/delay-profiles/{id}` (`system.settings` — refuse deleting `is_default == true`)
- `GET /api/v1/downloads/delayed` (`queue.view`) — list `pending` delayed grabs (never return `download_url_enc`)
- `POST /api/v1/downloads/delayed/{id}/grab-now` (`queue.manage`) — immediately decrypt & call `grab_release`, mark `grabbed`
- `DELETE /api/v1/downloads/delayed/{id}` (`queue.manage`) — mark `cancelled`

### 4.6 Frontend UI (`ui/src/views/` — follow `ui/UI_GUIDELINES.md`)
- **Delay Profiles & Source Priority UI** (in `DownloadClientsSettings.vue` or `SystemSettings.vue` Automation tab):
  - Clean, human-friendly editor matching the approved mockup:
    - **Source Priority** cards: `Prefer Paid NZB (Usenet)` | `Prefer Torrents` | `Best Score Wins` (with progressive-disclosure fallback wait selector)
    - **Quality Patience** presets: `Immediate (0m)` | `Short Wait (1h)` | `Balanced (3h)` | `Overnight Wait (6h)` | `Custom`
    - **Instant-Grab Cutoff Bypass** toggle + optional CF score threshold
    - **Broadcast Pre-Air Guard (TVMaze)** toggle + **Minimum Usenet Age** slider (`0–60 min`)
    - **Live Plain-English Behavior** preview sentence that updates dynamically as settings change
    - Tag-scoped profile support (plus locked Default profile)
  - **Cross-Seed Webhook** URL + masked API key inputs inside the **Torrent & Seeding Settings** section.
- **`QueueView.vue`:**
  - Display `pending` delayed grabs with a `Delayed · Waiting` badge, countdown (`grab_after_at`), human-readable `reason`, and one-click **Grab Now** + **Cancel** buttons.

### 4.7 Stage 4 Integration Tests (`tests/autonomous_loop.rs` + unit tests in `src/automation/delay.rs`)
1. **9:00 PM ABC Broadcast Scenario:** Mock TVMaze returns `network: ABC`, `airstamp` in future → pre-air RSS release is rejected → advance/set `airstamp` past → `1080p HDTV` is held in `pending_delayed_grabs` (6h) → `1080p WEB-DL` arrives → bypasses delay (after 15m age), grabs immediately, and marks held HDTV `superseded`.
2. **2:00 AM Netflix Streaming Drop:** Mock TVMaze returns `webChannel: Netflix`, `network: null` → skips clock-time pre-air guard, waits 15m Usenet propagation, grabs immediately once due.
3. **Paid NZB Priority & Torrent Fallback:** Torrent hits RSS first → held 1h for Paid NZB → Paid NZB hits RSS 15m later → NZB wins & Torrent `superseded` (plus test case where timer expires and Torrent is auto-grabbed on CDH tick).
4. **Manual Grab Now Override & Cross-Seed Webhook:** Call `POST /api/v1/downloads/delayed/{id}/grab-now` → assert immediate grab; on torrent import completion → assert mock Cross-Seed webhook receives `POST` with `infoHash` + `X-Api-Key`.

---

## 7. Verification & Documentation Checklist (All Stages)

Before finishing each stage (per `AGENTS.md`):
1. `npm --prefix ui run typecheck`
2. `npm --prefix ui test`
3. `npm --prefix ui run build`
4. `cargo clippy --all-targets -- -D warnings`
5. `cargo test` (including `tests/autonomous_loop.rs` covering CDH, seeding cleanup, relocation, RSS sync, and backpressure)
6. Update `ARCHITECTURE.md` (new `src/automation/` module, migration #12, new entities/routes/UI sections) and `README.md` (autonomous loop, private tracker seed goals, optional Cache → Array relocation).
