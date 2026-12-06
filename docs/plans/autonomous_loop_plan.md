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

## 5. Stage 3 Handoff — Queue Hygiene, Mid-Download Malware Blocker & Private Tracker Protection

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

## 6. Stage 4 (Future Roadmap — Do Not Build in Stage 3)

- Native `.rar`/`.zip` temporary extraction before import (eliminating Unpackerr while keeping torrent `.rar` files untouched for seeding).
- Tag-based Delay Profiles (configurable per-tag Usenet-vs-Torrent wait windows on RSS).
- Cross-seed webhook integration.

---

## 7. Verification & Documentation Checklist (All Stages)

Before finishing each stage (per `AGENTS.md`):
1. `npm --prefix ui run typecheck`
2. `npm --prefix ui test`
3. `npm --prefix ui run build`
4. `cargo clippy --all-targets -- -D warnings`
5. `cargo test` (including `tests/autonomous_loop.rs` covering CDH, seeding cleanup, relocation, RSS sync, and backpressure)
6. Update `ARCHITECTURE.md` (new `src/automation/` module, migration #12, new entities/routes/UI sections) and `README.md` (autonomous loop, private tracker seed goals, optional Cache → Array relocation).
