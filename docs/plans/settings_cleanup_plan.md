# Unfinished Settings & Feature Creep — Cleanup & Wiring Plan

A prioritized working tracker for auditing, fixing, wiring, or pruning dead, ignored, and partially-wired settings across Marquee.

## How to Use This Document

Work through items top-to-bottom by priority tier. For each item, decide one of:
- **Fix** — Bug or behavioral mismatch in an active feature; fix code/UI to match intent.
- **Wire** — Finish connecting the backend/scheduler/logic so the setting actually takes effect.
- **Add UI** — Backend is already wired; expose controls in the Vue settings UI.
- **Prune** — Remove dead DB columns, struct fields, API payload fields, and unused code (requires dual SQLite/PostgreSQL migration if dropping columns/tables).
- **Defer** — Intentionally keep as-is for a planned future subsystem (document in `docs/FUTURE_FEATURES.md` if not already tracked).

### Summary by Priority

| Tier | Focus | Items |
| :--- | :--- | :---: |
| **P0** | Active bugs, silent data loss, & misleading behavior | 7 |
| **P1** | Core media, scanner, & automation pipeline gaps | 9 |
| **P2** | Backend already wired — missing UI (high ROI) | 7 |
| **P3** | Dead / unwired fields — Wire vs. Prune decisions | 7 |
| **Total** | | **30** |

---

## P0 — Active Bugs, Silent Data Loss & Misleading Behavior

Fix these first: they silently lose configuration, break external integrations, or violate explicit user toggles.

### - [x] P0.1 — Virtual Libraries: `enabled` & `rules.library_ids`
- **Where:** `virtual_libraries.rs`, `LibrariesSettings.vue`
- **Current Status:** Resolved.
- **Impact:** **Silent data loss** — `rules.library_ids` works in the backend, but editing a virtual library in the UI wipes it. Additionally, `enabled` is never filtered on read and is hardcoded `true` on save.
- **Recommended Action:** **Fix + Add UI** — Preserve `rules.library_ids` in the edit form (and expose a library multi-select), filter by `enabled` on read, and add an enable/disable toggle (or prune `enabled` if unused).
- **Decision:** **Keep & Wire + Add UI** — Added `?enabled_only=true` filtering on `GET /api/v1/libraries/virtual`, enforced `enabled` on `GET /api/v1/library/items?virtual_library_id=...` (returns 404 when disabled), normalized `rules.library_ids` on upsert, and added inline Enable/Disable toggle + modal Enabled checkbox and Source Libraries multi-select in `LibrariesSettings.vue`.

### - [x] P0.2 — Downloads: `tags` (`tags_json`)
- **Where:** `downloads/manager.rs`, `downloads/clients/transmission.rs`, `downloads/clients/qbittorrent.rs`, `automation/cdh.rs`, `routes/downloads.rs`, `DownloadClientsSettings.vue`
- **Current Status:** Resolved.
- **Impact:** **Active integration bug** — Sent to qBittorrent and Transmission, where it breaks Transmission category matching. Ignored by Deluge, SABnzbd, and NZBGet; no UI to configure or clear it.
- **Recommended Action:** **Fix or Prune** — Decide whether download-client tags are needed. If yes, fix Transmission handling and implement/document per-client behavior + UI. If no, stop sending tags to Transmission/qBit and prune `tags_json`.
- **Decision:** **Fix + Add UI** — Added `labels: Vec<String>` to `QueueItem` populated from Transmission's full `labels` array, updated `cdh::category_matches` to match against all Transmission labels (fixing alphabetical label ordering breaking category checks), normalized/deduplicated tags on client upsert and qBit/Transmission grabs, and added a Tags input + tag pills + client-specific capability notes in `DownloadClientsSettings.vue`.

### - [x] P0.3 — Libraries: `version_targets.minimum_availability`
- **Where:** `automation/mod.rs`, `automation/rss.rs`, `automation/sweep.rs`
- **Current Status:** Resolved.
- **Impact:** Per-target availability override is never checked in `rss.rs`, and `sweep.rs` ignores movie `minimum_availability` altogether — causing unwanted grabs of unreleased/early titles.
- **Recommended Action:** **Fix / Wire** — Enforce effective `minimum_availability` (target override → library default) consistently in both `rss.rs` and `sweep.rs`.
- **Decision:** **Fix / Wire** — Promoted `movie_is_available(item, target_override, today)` into `src/automation/mod.rs` (precedence: `target.minimum_availability` → `item.minimum_availability`), moved RSS availability checking into the per-target loop in `rss.rs`, and added the same check to movie targets in `sweep.rs`.

### - [x] P0.4 — Automation: `broadcast_pre_air_guard_enabled`
- **Where:** `automation/mod.rs`, `automation/delay.rs`, `automation/sweep.rs`, `automation/rss.rs`
- **Current Status:** Resolved.
- **Impact:** Respected by RSS delay logic, but `sweep.rs` unconditionally enforces `air_timestamp <= now` regardless of this setting or streaming release type.
- **Recommended Action:** **Fix** — Make `sweep.rs` respect `broadcast_pre_air_guard_enabled` and streaming type consistently with `delay.rs`.
- **Decision:** **Fix** — Added `episode_is_sweep_eligible()` in `src/automation/mod.rs` so `sweep.rs` blocks pre-air `broadcast` episodes only when `broadcast_pre_air_guard_enabled` is true, allows same-day `streaming` drops (and broadcast episodes when the guard is disabled) without prematurely sweeping future dates, and gated `rss.rs`'s fallback `air_date` guard behind `broadcast_pre_air_guard_enabled`.

### - [x] P0.5 — Automation: `block_no_video_torrents`
- **Where:** `cdh.rs`, `config.rs`, `DownloadClientsSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Labeled in UI as torrents-only, but CDH Hook 2 enforces it on Usenet downloads as well, unexpectedly blocking valid Usenet grabs.
- **Recommended Action:** **Fix** — Either scope CDH Hook 2 strictly to torrent clients, or rename the setting/UI copy to reflect that it applies to all downloads (e.g., `block_no_video_downloads`).
- **Decision:** **Option A (Keep on Torrents & Usenet, update UI copy)** — Updated `DownloadClientsSettings.vue` card description and checkbox copy to clarify that the check applies to both torrents and Usenet downloads, and documented backwards-compatible field naming in `src/automation/config.rs`.

### - [x] P0.6 — Media Mgmt: `delete_empty_folders`
- **Where:** `importer.rs`, `routes/libraries.rs`
- **Current Status:** Resolved.
- **Impact:** Respected in `execute_organize`, but `delete_target_files_on_disk` *always* deletes empty folders (ignoring `false`) and `delete_media_file` *never* deletes them (ignoring `true`).
- **Recommended Action:** **Fix** — Read `delete_empty_folders` consistently across all three code paths (`execute_organize`, `delete_target_files_on_disk`, `delete_media_file`).
- **Decision:** **Fix** — Exported `importer::cleanup_empty_parents`, gated folder & empty-parent removal in `delete_target_files_on_disk` behind `mm_cfg.delete_empty_folders`, and added `cleanup_empty_parents` gated by `mm_config.delete_empty_folders` in `delete_media_file`.

### - [x] P0.7 — Automation: `stalled_cleanup_enabled`
- **Where:** `automation/config.rs`, `automation/cdh.rs`, `DownloadClientsSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Disabling the setting never clears existing `stalled_since` timestamps (risking immediate cleanup if re-enabled later). Also torrent-only since SABnzbd/NZBGet hardcode `is_stalled: false`.
- **Recommended Action:** **Fix** — Clear `stalled_since` when `stalled_cleanup_enabled` is disabled, and clearly label the UI option as torrent-only (unless Usenet stalled detection is planned).
- **Decision:** **Fix** — Cleared `tracked_downloads.stalled_since` immediately in `save_automation_config()` when `stalled_cleanup_enabled` is saved as `false`, added cleanup in `cdh.rs` whenever cleanup is disabled or the indexer is exempt, and clarified torrent-only scope in `DownloadClientsSettings.vue`.

---

## P1 — Core Media, Scanner & Automation Pipeline Gaps

High-impact inconsistencies where users configure a setting in the UI and expect it to apply across scanning, naming, exclusions, and scheduled tasks.

### - [x] P1.1 — Libraries: `default_minimum_availability` (Scanner parity)
- **Where:** `libraries.rs`, `scanner.rs`
- **Current Status:** Resolved.
- **Impact:** Used on Discover add, but ignored by disk scanner (hardcodes `"released"`).
- **Recommended Action:** **Wire** — Read the library's `default_minimum_availability` during disk scans.
- **Decision:** **Wire** — Passed `library` to `upsert_media_item()` and initialized `minimum_availability` from `library.default_minimum_availability` (normalized).

### - [x] P1.2 — Libraries: `default_use_season_folders` (Scanner parity)
- **Where:** `libraries.rs`, `scanner.rs`
- **Current Status:** Resolved.
- **Impact:** Used on Discover add, but ignored by disk scanner (hardcodes `true`).
- **Recommended Action:** **Wire** — Read the library's `default_use_season_folders` during disk scans.
- **Decision:** **Wire** — Initialized `media_items.use_season_folders` from `library.default_use_season_folders` in `upsert_media_item()`.

### - [x] P1.3 — Libraries: `default_monitor_preset` (Scanner parity)
- **Where:** `libraries.rs`, `scanner.rs`
- **Current Status:** Resolved.
- **Impact:** Stored on scanned `version_targets`, but `scan_series_root()` never populates `version_target_episodes`, so all episodes default to monitored regardless of preset.
- **Recommended Action:** **Wire** — Apply the monitor preset in `scan_series_root()` to populate `version_target_episodes` accurately.
- **Decision:** **Wire** — Updated `upsert_version_target()` to return `(id, created)` and invoked `apply_monitor_preset_to_target()` in `scan_series_root()` after indexing episode files on newly created targets (preserving manual overrides on subsequent rescans).

### - [x] P1.4 — Media Mgmt: `use_ffprobe`
- **Where:** `media_management.rs`, `scanner.rs`, `routes/libraries.rs`
- **Current Status:** Resolved.
- **Impact:** Checked by importer, completely ignored by `scan_library` and `rescan_media_item` (users disabling ffprobe for NAS/IO performance still incur probe calls on scan).
- **Recommended Action:** **Wire** — Gate ffprobe calls in `scan_library` and `rescan_media_item` behind `use_ffprobe`.
- **Decision:** **Wire** — Added `is_probe_enabled(db, secret_key)` in `scanner.rs` checking `media_management::load_config().use_ffprobe && ffprobe_available()` for both `scan_library()` and `rescan_media_item()`.

### - [x] P1.5 — Media Mgmt: `rename_movies` / `rename_episodes`
- **Where:** `naming.rs`, `MediaManagementSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Respected for filenames, ignored for folder names (`render_movie_folder` / `render_series_folder`).
- **Recommended Action:** **Fix / Clarify** — Decide whether folder renaming should follow `rename_movies` / `rename_episodes` (like Radarr/Sonarr) or remain always-on and update UI help text accordingly.
- **Decision:** **Clarify (Match Radarr/Sonarr)** — Kept `rename_movies` / `rename_episodes` scoped strictly to media files while folder formats always apply on create/organize, and added explicit helper copy in `MediaManagementSettings.vue`.

### - [x] P1.6 — Media Mgmt: `import_exclusions` table
- **Where:** `routes/media_management.rs`, `routes/libraries.rs`, `library/scanner.rs`, `MediaManagementSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Deleting with `?add_exclusion=true` inserts rows, but there are zero read sites and no list/delete API or UI. Users believe excluded titles won't be re-imported, which is false.
- **Recommended Action:** **Wire or Prune** — Either enforce exclusions in scanner/Discover/import + add list/delete API & UI, or remove `?add_exclusion=true` and drop the table.
- **Decision:** **Wire + Add UI** — Added `GET/POST /api/v1/media-management/exclusions` and `DELETE /api/v1/media-management/exclusions/{id}`, enforced exclusions in `scanner.rs` (skipping excluded TMDB IDs on disk scan) and `routes/libraries.rs::add_media_item` (returns `409 Conflict` unless `ignore_exclusion: true`), and added an **Import Exclusions** tab in `MediaManagementSettings.vue`.

### - [x] P1.7 — Quality: `profile_sync_sources` auto-sync & `enabled`
- **Where:** `quality/sync.rs`, `tasks.rs`, `routes/quality.rs`, `CommunitySyncTab.vue`
- **Current Status:** Resolved.
- **Impact:** UI labels this "Saved Auto-Sync Sources" with an `enabled` column, but no scheduled task exists in `tasks.rs`.
- **Recommended Action:** **Wire or Relabel** — Add a periodic sync task in `tasks.rs` that honors `enabled`, or remove `enabled` and relabel the UI to "Saved Sync Sources" (manual).
- **Decision:** **Wire + Add UI** — Added `run_all_enabled_sync_sources()` in `src/quality/sync.rs`, registered a daily `profile_sync` scheduled task in `src/tasks.rs` (also triggerable on-demand from System Tasks), added `PATCH /api/v1/quality/sync/sources/{id}` to toggle `enabled`, and added a Pause/Enable button + `Paused` badge in `CommunitySyncTab.vue`.

### - [x] P1.8 — Libraries: `libraries.default_tier`
- **Where:** `library/lifecycle.rs`, `routes/libraries.rs`, `MediaDetailView.vue`
- **Current Status:** Resolved.
- **Impact:** Hardcoded `"1080p"` default silently assigns `HD-1080p` on Discover add when profile is `"None"`, surprising users who explicitly chose no profile.
- **Recommended Action:** **Fix or Prune** — Remove the silent fallback when profile is `"None"` (or expose `default_tier` in library settings if it's meant to be user-configurable).
- **Decision:** **Fix (Make `default_quality_profile_id` the single source of truth)** — Removed the silent `default_tier` fallback in `resolve_quality_profile_id()` so `"None"` genuinely leaves `quality_profile_id` unset, and updated `MediaDetailView.vue` to display `default_quality_profile_name` instead of stale `default_tier`.

### - [x] P1.9 — Notifications: `on_health_issue`
- **Where:** `notifications/mod.rs`, `automation/cdh.rs`, `automation/rss.rs`, `media_servers/mod.rs`, `library/scanner.rs`
- **Current Status:** Resolved.
- **Impact:** Only fires on download failure/blocklist — never fires for actual health issues (offline download clients, failing indexers, unwritable folders, failed media server refreshes).
- **Recommended Action:** **Wire** — Hook `on_health_issue` into the health check / system diagnostics layer (with deduplication/cooldown so it doesn't spam) so it matches its name.
- **Decision:** **Wire** — Added `dispatch_health_issue()` (with 6h per-issue cooldown) and `clear_health_issue()` (resets on recovery) in `notifications/mod.rs`, and hooked them into offline download clients (`cdh.rs`), failing indexers (`rss.rs`), failed media server refreshes (`media_servers/mod.rs`), and missing/unreadable/unwritable library root folders (`scanner.rs`).

---

## P2 — Backend Already Wired, Missing UI (High ROI)

The backend already supports these settings. Most are quick UI additions — or quick prunes if you decide they aren't worth the UI complexity.

### - [x] P2.1 — Security: API key `scopes`
- **Where:** `security.rs`, `SecuritySettings.vue`
- **Current Status:** Resolved.
- **Impact:** Backend validates and enforces scopes, but UI hardcodes `scopes: null` (full access) and never displays scopes on existing keys.
- **Recommended Action:** **Add UI** — Expose scope selection on API key creation and display active scopes in the key table (high security value).
- **Decision:** **Add UI** — Added Full access vs. Restricted scopes selector (grouped by permission prefix + Read-Only preset) on API key creation and rendered `Full access` / per-scope badges on existing keys in `SecuritySettings.vue`.

### - [x] P2.2 — Auth: `group_role_map` (OIDC & Forward-Auth)
- **Where:** `oidc.rs`, `forward_auth.rs`, `AuthSettings.vue`
- **Current Status:** Resolved.
- **Impact:** UI exposes `group_claim` / `groups_header`, which appear broken/useless because `group_role_map` stays `{}` unless edited directly via API.
- **Recommended Action:** **Add UI** — Add a key-value group → role mapping editor in `AuthSettings.vue` for OIDC and Forward-Auth.
- **Decision:** **Add UI** — Added inline Group → Role mapping editors (add, update role, remove) for both OIDC (under Advanced OIDC options) and Forward-Auth in `AuthSettings.vue`.

### - [x] P2.3 — Auth: `cf_verify_jwt`
- **Where:** `forward_auth.rs`, `AuthSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Defaults safely to `true`, but cannot be viewed or toggled in the Cloudflare Access preset form.
- **Recommended Action:** **Add UI** — Add a toggle (defaulting to `true`, with a security warning if disabled) in the Cloudflare preset section of `AuthSettings.vue`.
- **Decision:** **Add UI** — Added the `cf_verify_jwt` checkbox with an amber security warning when unchecked in the Cloudflare Access preset section of `AuthSettings.vue`.

### - [x] P2.4 — Quality: Per-profile `min_mb_per_min` / `max_mb_per_min`
- **Where:** `FileSizeLimitsTab.vue`, `QualityProfilesTab.vue`
- **Current Status:** Resolved.
- **Impact:** Populated by Profilarr YAML imports and actively scored by the backend, but invisible in the UI; hints misleadingly show global limits.
- **Recommended Action:** **Add UI** — Display and allow editing per-profile size limits in `QualityProfilesTab.vue` and clarify global vs. per-profile override hints.
- **Decision:** **Add UI** — Updated `tierSizeHint()` in `QualityProfilesTab.vue` to compute effective per-profile vs. global limits, added a `Custom Limits` badge and collapsible Min/Max MB/min editor (with Reset to Global) on tier rows.

### - [x] P2.5 — Quality: `CustomFormat.include_when_renaming`
- **Where:** `QualityProfilesTab.vue`
- **Current Status:** Resolved.
- **Impact:** Hardcoded `false` on UI create with no toggle to enable/edit.
- **Recommended Action:** **Add UI** — Add an "Include when renaming" toggle to the Custom Format editor in `QualityProfilesTab.vue`.
- **Decision:** **Add UI** — Added an "Include when renaming" checkbox to the Create Custom Format form, a `Rename` badge on enabled custom formats, and an inline toggle in Advanced mode in `QualityProfilesTab.vue`.

### - [x] P2.6 — Libraries: `libraries.enabled`
- **Where:** `libraries.rs`, `routes/libraries.rs`, `automation/rss.rs`, `automation/sweep.rs`, `LibrariesSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Only checked by `scan_all_libraries`; ignored by single library scan, RSS, and sweep. No UI toggle.
- **Recommended Action:** **Wire + Add UI, or Prune** — If disabling a library is a desired feature, enforce `enabled` in single scan, RSS, and sweep + add a UI toggle. Otherwise prune the column.
- **Decision:** **Wire + Add UI** — Added inline Enable/Disable toggle and Edit modal checkbox in `LibrariesSettings.vue`, filtered disabled libraries out of `shell.libraries`, and enforced `libraries.enabled == true` in `automation/rss.rs` and `automation/sweep.rs` (in addition to `scan_all_libraries`).

### - [x] P2.7 — Notifications: Pushover `priority` & custom `url` override (Pushover/Telegram)
- **Where:** `notifications/client.rs`, `NotificationsSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Supported by the delivery client, but not exposed in `NotificationsSettings.vue`.
- **Recommended Action:** **Add UI (or Prune)** — Low-effort optional inputs in `NotificationsSettings.vue` (Pushover priority select + optional custom URL override).
- **Decision:** **Add UI** — Exposed Pushover priority select (`-2`..`1`) and optional custom API URL override for both Pushover and Telegram in `NotificationsSettings.vue`.

---

## P3 — Dead / Unwired Features (Wire vs. Prune Decisions)

Completely dead code/columns today. Decide for each whether it belongs on the roadmap (**Defer**), should be built now (**Wire**), or should be deleted (**Prune**).

### - [x] P3.1 — Media Mgmt: `recycle_bin_cleanup_days`
- **Where:** `media_management.rs`, `importer.rs`, `tasks.rs`, `MediaManagementSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Default `7`; no UI, never read, no cleanup task in `tasks.rs` (recycle bin grows unbounded if used).
- **Recommended Action:** **Wire + Add UI** (if recycle bin is actively used) or **Prune**.
- **Decision:** **Wire + Add UI** — Added `importer::cleanup_recycle_bin()` purging files older than `recycle_bin_cleanup_days` (with `0` disabling auto-purge), registered a daily `recycle_bin_cleanup` task in `src/tasks.rs`, and exposed the numeric input in `MediaManagementSettings.vue`.

### - [x] P3.2 — Quality: `media_files.custom_format_score`
- **Where:** `library/lifecycle.rs`, `library/scanner.rs`, `library/importer.rs`, `MediaDetailView.vue`
- **Current Status:** Resolved.
- **Impact:** Always written as `None`; never populated or read.
- **Recommended Action:** **Wire or Prune** — Wire if you want persisted CF scores for UI display/upgrade decisions without re-parsing filenames; otherwise prune in a cleanup migration.
- **Decision:** **Wire + Add UI** — Added `lifecycle::compute_file_cf_score_for_target()`, populated `media_files.custom_format_score` on import (`importer.rs`) and scan/rescan backfill (`scanner.rs`), and displayed a `CF` score badge on file rows in `MediaDetailView.vue`.

### - [x] P3.3 — Indexers: `rate_limit_per_min`
- **Where:** `entities/indexers.rs`, `indexers/client.rs`, `IndexersSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Persisted in DB & API, never enforced in client/search/RSS, no UI.
- **Recommended Action:** **Wire or Prune** — Useful for protecting private trackers/indexers from rate-limit bans, or prune if Prowlarr handles rate limiting upstream.
- **Decision:** **Wire + Add UI** — Enforced per-indexer sliding-window rate limiting (`INDEXER_RATE_LIMITER`) in `src/indexers/client.rs` and exposed the Rate Limit (req/min) input under Routing & Advanced in `IndexersSettings.vue`.

### - [x] P3.4 — Indexers: `use_proxy`
- **Where:** `entities/indexers.rs`, `indexers/client.rs`, `IndexersSettings.vue`
- **Current Status:** Deferred (hidden from UI).
- **Impact:** Persisted in DB, ignored by HTTP client (`default_client()`), no UI and no proxy URL setting exists anywhere.
- **Recommended Action:** **Prune or Defer** — Wiring requires a full proxy configuration subsystem. Strong candidate to prune until proxy support is explicitly designed.
- **Decision:** **Defer** — Removed unused `editingUseProxy` state from `IndexersSettings.vue` so no misleading toggle is exposed; DB column kept dormant until an explicit Outbound Proxy settings subsystem is designed.

### - [x] P3.5 — Indexers: `tags` (`tags_json`)
- **Where:** `entities/indexers.rs`, `indexers/mod.rs`, `indexers/search.rs`, `automation/rss.rs`, `IndexersSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Populated by API/Prowlarr sync, never read by search, RSS, or delay profiles; no UI.
- **Recommended Action:** **Prune or Defer** — Unless tag-based indexer routing/filtering is planned soon, prune or document as deferred.
- **Decision:** **Wire + Add UI** — Added `indexer_matches_tags()` (untagged indexers match all media; tagged indexers require at least one overlapping tag with the item or version target), enforced it in `indexers/search.rs` and `automation/rss.rs`, and exposed tag editing/chips in `IndexersSettings.vue`.

### - [x] P3.6 — Media Mgmt: `create_empty_folders`
- **Where:** `media_management.rs`, `routes/libraries.rs`, `MediaManagementSettings.vue`
- **Current Status:** Resolved.
- **Impact:** Default `false`; no UI, never read anywhere in `src/`.
- **Recommended Action:** **Prune** — Legacy *arr setting with minimal practical value.
- **Decision:** **Wire + Add UI** — Wired `create_empty_folders` in `create_version_target_for_item()` (pre-creating the rendered target folder on disk with configured `chmod_folder` permissions) and exposed the checkbox in `MediaManagementSettings.vue`.

### - [x] P3.7 — `RolePolicy.*` (`allowed_profile_ids`, `auto_approve_profile_ids`, `movie_quota`, `tv_quota`, `watchlist_sync`, `max_content_rating`)
- **Where:** `auth/permissions.rs`, `db/seed.rs`, `routes/iam.rs`
- **Current Status:** Resolved (Pruned).
- **Impact:** Persisted on roles and `UserPolicyOverrides`; never read anywhere because the requests/quotas subsystem is not yet built.
- **Recommended Action:** **Defer** — Keep as documented future schema if the Requests/Quotas subsystem is on the roadmap (track in `docs/FUTURE_FEATURES.md`), or prune until that subsystem is designed.
- **Decision:** **Prune** — Removed `QuotaLimit`, `RolePolicy`, and the 6 dead quota/request fields from `UserPolicyOverrides` (`permissions.rs`), `seed.rs`, and `routes/iam.rs` (requests/quotas are delegated to Seerr/Overseerr/Jellyseerr).

---

## Suggested Execution Batches

To keep changes clean, testable, and easy to review, items group naturally into these working batches:

1. **Batch A — P0 Quick Fixes & Data Loss (`P0.1`, `P0.2`, `P0.4`, `P0.5`, `P0.6`, `P0.7`)**
   Small, targeted backend/UI bugfixes with high immediate payoff.
2. **Batch B — Library & Scanner Consistency (`P0.3`, `P1.1`, `P1.2`, `P1.3`, `P1.4`, `P1.8`, `P2.6`)**
   Touches `libraries.rs`, `scanner.rs`, `rss.rs`, and `sweep.rs` together so library settings behave uniformly everywhere.
3. **Batch C — Media Management & Naming (`P1.5`, `P1.6`, `P3.1`, `P3.6`)**
   Naming rules, import exclusions, recycle bin cleanup, and pruning `create_empty_folders`.
4. **Batch D — Auth, Security & Notifications UI (`P2.1`, `P2.2`, `P2.3`, `P2.7`, `P1.9`)**
   Expose already-wired auth/security/notification features in Vue + wire `on_health_issue`.
5. **Batch E — Quality Profiles & Community Sync (`P1.7`, `P2.4`, `P2.5`, `P3.2`)**
   Auto-sync scheduler, per-profile size limits UI, custom format renaming toggle, and `custom_format_score` decision.
6. **Batch F — Indexer Cleanup & Future Schema (`P3.3`, `P3.4`, `P3.5`, `P3.7`)**
   Final prune/defer pass + single consolidated SeaORM migration (SQLite + PostgreSQL compatible) for any dropped columns/tables.
