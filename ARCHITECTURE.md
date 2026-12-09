# Marquee Architecture Guide

This document explains how Marquee is structured today so a new developer or coding agent can navigate the codebase, understand key invariants, and make safe changes.

---

## 1. High-Level Architecture

Marquee is a **monolithic single-binary web application**:

- **Backend (`src/`, `migration/`):** Rust (edition 2024) using `axum` 0.8, `tokio`, `tower`/`tower-http`, and `sea-orm` 2.0 (`sqlx-sqlite` + `sqlx-postgres` with `runtime-tokio-rustls`). Zero OpenSSL dependencies.
- **Frontend (`ui/`):** Vue 3 (`<script setup lang="ts">`), TypeScript, Vue Router, Pinia, Tailwind CSS v4, and shadcn-vue (`reka-ui` + `lucide-vue-next`). Compiled to `ui/dist/` and embedded into the Rust binary via `rust-embed` (`src/routes/mod.rs`).
- **State & Caching:** All persistent state lives in SQLite (WAL mode with tuned `cache_size`, `temp_store = MEMORY`, and `mmap_size` pragmas) or PostgreSQL. No Redis is used — sessions are stored as SHA-256 hashes in the `sessions` table with an in-memory `moka` TTL cache (`SessionStore`); hot read endpoints (`/library/browse`, `/dashboard`, `/libraries`, `/collections`, `/calendar`, `/discover/shelves`) use short-TTL event-invalidated `moka` caches; rate limiting uses `governor`; short-lived OIDC/Plex/release flows live in in-memory stores on `AppState`.
- **Realtime:** Server-Sent Events (`GET /api/v1/events`) backed by a `tokio::sync::broadcast` `EventBus` (`src/events.rs`), mounted outside the 30-second HTTP timeout layer.
- **Runtime Packaging (`Dockerfile`, `docker/entrypoint.sh`):** Multi-stage Docker build (Node 24 → `cargo-chef` Rust trixie dependency cache + release build → Debian trixie-slim with `ffmpeg`, `ca-certificates`, `tzdata`, `gosu`, `curl`).

---

## 2. Request & Middleware Pipeline

Defined in `src/routes/mod.rs` (`build_router`):

```text
Incoming HTTP Request
  └─ Outer Layers (all routes):
       1. TraceLayer (tower-http)
       2. CompressionLayer (gzip)
       3. proxy_context_middleware (resolves client IP, proto, host if peer ∈ TRUSTED_PROXIES)
       4. request_id_middleware (attaches X-Request-Id)
       5. security_headers_middleware (CSP, X-Content-Type-Options, Referrer-Policy, HSTS)
  └─ Subpath nesting (optional base_path derived from PUBLIC_URL; /healthz always also at root)
  └─ Route Groups:
       ├─ GET  /healthz                  → unauthenticated DB health + version check
       ├─ GET  /api/docs                 → self-contained interactive OpenAPI 3.1 explorer
       ├─ GET  /api/v1/events            → SSE stream (no 30s timeout)
       ├─ /api/v1/*                      → CSRF guard (bypassed for X-Api-Key & Bearer) + 30s TimeoutLayer + JSON 404 fallback + /openapi.json
       ├─ /api/v3/*, /radarr/api/v3/*, /sonarr/api/v3/*
       │                                 → Arr v3 compatibility API (X-Api-Key or ?apikey=, 30s timeout)
       └─ /* fallback                    → rust-embed static assets or SPA index.html
                                           (injects <base href> & <meta name="marquee-base">)
```

### Security Invariants
- **Trusted Proxy Boundary (`src/middleware/proxy.rs`):** `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host`, and Forward-Auth headers are honored **only** when the TCP peer IP matches `TRUSTED_PROXIES`.
- **CSRF Guard (`src/middleware/security.rs`):** Cookie-authenticated state-changing requests (`POST`/`PUT`/`PATCH`/`DELETE`) require `X-Requested-With: Marquee` and valid `Origin` checks. `X-Api-Key` and `Authorization: Bearer` API key requests bypass cookie CSRF.
- **Secrets at Rest (`src/crypto.rs`, `src/db/settings_store.rs`):** Sensitive settings (OIDC secret, Plex tokens, API credentials, etc.) are encrypted with ChaCha20-Poly1305 using `MARQUEE_SECRET_KEY` or `$CONFIG_DIR/secret.key`.
- **RBAC (`src/auth/permissions.rs`, `src/auth/extractor.rs`):** 9 active canonical permissions across 3 buckets (`library.*` & `calendar.view`, `queue.*`, `system.*`), computed as the union of a user's roles plus explicit per-user grant/deny overrides.

---

## 3. Repository & Module Map

### Backend (`src/`)

| Path | Responsibility |
| :--- | :--- |
| `src/main.rs` | CLI (`serve`, `reset-auth`, `reset-password`), startup wiring, `AppState` construction, graceful shutdown |
| `src/lib.rs` | Public library exports (used by integration tests in `tests/`) |
| `src/config.rs` | Environment variable parsing (`CONFIG_DIR`, `DATABASE_URL`, `MARQUEE_BIND`, `PUBLIC_URL`, `TRUSTED_PROXIES`, etc.) |
| `src/runtime_config.rs` | Runtime-overridable proxy configuration (`ProxyConfigStore`) layered over env config |
| `src/crypto.rs` | Argon2id password hashing, ChaCha20-Poly1305 AEAD encryption, SHA-256 token hashing |
| `src/error.rs` | `AppError` enum mapping domain errors to consistent JSON envelopes (`{ error, code, details }`) |
| `src/http_client.rs` | Shared `reqwest` (`rustls`) client factory with outbound HTTP/SOCKS5 proxy + `$CONFIG_DIR/certs/` custom CA loading |
| `src/logging.rs` | `tracing` setup (pretty/JSON), rolling log files, and runtime log-level reload handle |
| `src/events.rs` | `EventBus` (`AppEvent` broadcast) and `ScanJobStore` (in-memory scan progress tracking) |
| `src/tasks.rs` | `TaskRegistry` background scheduler (13 tasks: `session_cleanup`, `audit_log_pruning`, `config_backup`, `recycle_bin_cleanup`, `completed_download_handling`, `rss_sync`, `missing_upgrade_sweep`, `profile_sync`, `prowlarr_sync`, `anime_mapping_sync`, `metadata_refresh`, `library_rescan`, `collection_sync`) with `TaskDeps` & concurrency guard + full v2 config backup bundle export/restore + atomic SQLite `VACUUM INTO` DB snapshots |
| `src/health.rs` | Centralized system health check engine (`RootFolderCheck`, `MountCheck`, `DownloadClientCheck`, `DownloadClientRootFolderCheck`, `IndexerStatusCheck`, `MediaServerCheck`, `FfprobeCheck`, `ReadOnlyModeCheck`) powering `/api/v1/system/health` and Arr v3 `/health` |
| `src/automation/` | Autonomous media pipeline: `config.rs` (`automation.config` + encrypted Cross-Seed key), `delay.rs` (Delay Profiles, Paid NZB priority, Usenet propagation buffer, TVMaze pre-air guard, due-grab processor), `hygiene.rs` (malware/blocked-extension & `.rar`-safe archive inspection), `cdh.rs` (Completed/Failed Download Handling, mid-download malware kill, stalled cleanup, optional Cache → Array torrent relocation, hardlink-first import, post-seed cleanup, Cross-Seed webhook, 1× fallback search), `rss.rs` (RSS Sync with high-water cursors & Delay Profiles), and `sweep.rs` (bounded opt-in Missing/Upgrade Sweep with queue backpressure) |
| `src/diagnostics.rs` | Live proxy & auth diagnostic payload |
| `src/auth/` | `extractor.rs`, `permissions.rs`, `session.rs`, `oidc.rs`, `plex.rs`, `jellyfin.rs`, `forward_auth.rs`, `provisioning.rs`, `audit.rs`, `recovery.rs` |
| `src/middleware/` | `proxy.rs`, `security.rs`, `rate_limit.rs`, `request_id.rs` |
| `src/db/` | `mod.rs` (pool + SQLite WAL/performance pragmas + migrations), `seed.rs` (built-in roles/default delay profile), `settings_store.rs`, `entities/` (33 SeaORM entity modules) |
| `src/library/` | `anime.rs` (AniList GraphQL client, Fribb `anime-lists` ETag-cached mapping sync, TheXEM scene-number mapping, TMDB Episode Group application), `collections.rs` (TMDB movie collection & franchise tracking, monitoring, and auto-adding missing sequels), `scanner.rs`, `parser.rs` (including fansub/batch/CRC32/Dual Audio/10-bit/NCOP/NCED parsing), `importer.rs`, `lifecycle.rs`, `media_management.rs`, `mediainfo.rs`, `naming.rs`, `tmdb.rs` (including TMDB Episode Groups), `tvdb.rs` (optional TVDB v4 User-Supported PIN client), `tvmaze.rs`, `fs.rs` |
| `src/quality/` | `mod.rs`, `release_profiles.rs` (Must Contain / Must Not Contain keyword & regex release filters scoped by tag or indexer), `scorer.rs` (custom format & quality scoring), `seadex.rs` (native SeaDex PocketBase API client & 6h `moka` cache), `simple.rs` (Simple Lifecycle Mode rules, curated anime presets, Dictionarry/Custom size controls, & auto-updating TRaSH/Dictionarry/custom bad-groups feed), `sync.rs` (TRaSH/Profilarr profile & format sync) |
| `src/indexers/` | `client.rs` (Newznab/Torznab), `prowlarr.rs`, `search.rs`, `ReleaseTokenStore` |
| `src/downloads/` | `manager.rs` + `clients/` (`qbittorrent.rs` (cookie + v5.2+ API key), `transmission.rs`, `deluge.rs`, `rtorrent.rs`, `blackhole.rs`, `sabnzbd.rs`, `nzbget.rs`) |
| `src/media_servers/` | Media server integration client (`client.rs`) for library refresh / connectivity, plus `plex_discovery.rs` (`PlexDiscoveryStore`) for Plex.tv PIN OAuth & server discovery |
| `src/notifications/` | Notification channel delivery client |
| `src/routes/` | Axum route handlers mounted in `src/routes/mod.rs` (see Section 4) |

### Database Migrations (`migration/src/`)

Migrations run automatically on startup via `db::connect_and_migrate` and **must stay compatible with both SQLite and PostgreSQL**:

1. `m20260101_000001_initial_auth_iam` — `users`, `roles`, `user_roles`, `user_identities`, `sessions`, `api_keys`, `settings`, `audit_logs`
2. `m20260102_000001_libraries_and_media` — `libraries`, `root_folders`, `media_items`, `seasons`, `episodes`, `media_files`
3. `m20260103_000001_quality_and_formats` — `quality_profiles`, `custom_formats`, `profile_sync_sources`, `version_targets`, `version_target_episodes`
4. `m20260104_000001_indexers` — `indexers`
5. `m20260105_000001_download_clients` — `download_clients`, `remote_path_mappings`, `download_blocklist`
6. `m20260106_000001_media_lifecycle` — `import_exclusions` and media lifecycle fields
7. `m20260107_000001_library_monitor_on_scan` — library monitor-on-scan setting
8. `m20260108_000001_media_servers` — `media_servers`
9. `m20260109_000001_notifications` — `notification_channels`
10. `m20260110_000001_virtual_libraries` — `virtual_libraries`
11. `m20260111_000001_user_preferences` — user UI/appearance preferences
12. `m20260112_000001_tracked_downloads_and_history` — `tracked_downloads`, `activity_history`, indexer seeding/RSS columns, and download client `seed_relocate_path`
13. `m20260113_000001_queue_hygiene_and_tracker_rules` — `tracked_downloads` (`files_checked`, `stalled_since`) and `indexers` (`season_pack_seed_time_mins`, `freeleech_mode`, `skip_stalled_strikes`)
14. `m20260114_000001_delay_profiles_and_airtimes` — `delay_profiles`, `pending_delayed_grabs`, TVMaze `broadcast_type`/`network_name`/`tvmaze_id` on `media_items`, and `air_timestamp` on `episodes`
15. `m20260115_000001_indexer_parity` — `indexers` (`download_client_id`, `api_path`, `additional_params`, `retention_days`, `allow_insecure_tls`)
16. `m20260116_000001_library_default_tags` — `libraries` (`default_tags_json`)
17. `m20260117_000001_media_server_triggers` — `media_servers` (`notify_on_rename`, `notify_on_delete`)
18. `m20260118_000001_notification_events` — `notification_channels` (`on_rename`, `on_delete`, `on_download_failed`)
19. `m20260119_000001_media_unique_indexes` — unique indexes on `seasons(media_item_id, season_number)`, `episodes(media_item_id, season_number, episode_number)`, and `media_files(version_target_id, relative_path)`
20. `m20260120_000001_anime_foundation` — anime cross-IDs (`anilist_id`, `anidb_id`, `mal_id`), `episode_ordering`, `tmdb_episode_group_id`, and `aliases_json` on `media_items`; `scene_season_number`/`scene_episode_number`/`scene_absolute_number` on `episodes`; and cached `anime_id_mappings` table
21. `m20260121_000001_library_scan_profile_mode` — `libraries` (`scan_quality_profile_mode`, `scan_quality_profile_id`) to keep scanned existing files unmanaged (`none`) by default until a user explicitly assigns a profile
22. `m20260122_000001_release_profiles` — `release_profiles` table for Must Contain / Must Not Contain keyword & regex rules scoped by tag and/or indexer
23. `m20260123_000001_collections` — `collections` table for TMDB movie franchise tracking, monitoring, and auto-adding missing sequels
24. `m20260124_000001_version_target_cutoff_met` — nullable `cutoff_met` column and `(monitored, cutoff_met)` index on `version_targets` for lazily backfilled, persisted quality-cutoff evaluation
25. `m20260125_000001_perf_indexes` — secondary lookup indexes on `version_targets(media_item_id, library_id)`, `media_files(episode_id)`, `episodes(air_date)`, and `media_items(sort_title, tvdb_id, imdb_id)`

### Frontend (`ui/src/`)

| Path | Responsibility |
| :--- | :--- |
| `ui/src/main.ts`, `App.vue` | Vue 3 app bootstrap, Pinia, Vue Router |
| `ui/src/router/index.ts` | Client-side routes (`/`, `/queue`, `/calendar`, `/discover`, `/wanted`, `/collections`, `/unmatched`, `/library/:libraryId`, `/virtual-library/:virtualLibraryId`, `/media/:id`, `/search`, `/account/*`, `/settings/*`, `/setup`, `/login`), stale-chunk auto-reload guard, and auth/setup navigation guards |
| `ui/src/i18n/` | `vue-i18n` v11 bootstrap (`index.ts`), locale registry & browser-language resolver (`locales.ts`), and canonical English catalog (`locales/en.json`) with lazy-loaded non-default locale support |
| `ui/src/stores/` | Pinia stores: `auth.ts`, `dashboard.ts`, `appearance.ts`, `locale.ts`, `shell.ts` (+ Vitest specs) |
| `ui/src/lib/` | `api.ts` (fetch wrapper adding `X-Requested-With: Marquee` and base-path handling), `clipboard.ts` (HTTPS + plain-HTTP clipboard fallback), `format.ts` (locale-aware `Intl` date/number/relative-time helpers + `posterThumbUrl` TMDB thumbnail sizing), `libraryView.ts`, `quality.ts`, `search.ts`, `settingsNav.ts`, `themes.ts`, `logger.ts`, `utils.ts` |
| `ui/src/components/` | `AppShell.vue`, `AddMediaModal.vue`, `AnimeMetadataPanel.vue`, `DownloadClientFormModal.vue`, `FolderBrowser.vue`, `GlobalSearch.vue`, `IndexerFormModal.vue`, `LibraryFormModal.vue`, `LibraryScrubber.vue`, `MarqueeLogo.vue`, `MassEditModal.vue`, `MediaServerFormModal.vue`, `PageTabs.vue`, `ReleaseProfileModal.vue`, `quality/*`, and owned shadcn-vue primitives in `ui/*` |
| `ui/src/views/` | Top-level pages (`DashboardView`, `HomeView`, `MediaDetailView`, `QueueView`, `CalendarView`, `DiscoverView`, `WantedView`, `CollectionsView`, `UnmatchedView`, `SearchView`, `AccountView`, `LoginView`, `SetupView`) and `settings/*` (14 settings panels under `SettingsLayout`, including the dedicated `Integrations` group: `MediaServersSettings`, `ExternalAppsSettings`, `MetadataProvidersSettings`, `NotificationsSettings`) |
| `ui/vite.config.ts` | Custom Vite plugins (`lucideDirectImports`, `rekaDirectImports`) to avoid Rollup traversing unused barrel modules, plus dev proxy to `127.0.0.1:9898` |

### Integration Tests (`tests/integration/`)

End-to-end Rust integration tests are consolidated into a single test binary (`tests/integration/main.rs`) that boots the real Axum router against temporary SQLite databases (with `wiremock` for external HTTP services) via `tests/integration/common/mod.rs`:
- `smoke.rs`, `milestone2_auth_proxy.rs`, `milestone3_providers.rs`, `milestone4_settings_ops.rs`, `security_hardening.rs`
- `phase1a_library.rs`, `option_a_scanner_seasons.rs`, `option_b_quality_profiles.rs`, `option_c_indexers.rs`, `option_d_download_clients.rs`
- `media_lifecycle.rs`, `media_management.rs`, `media_servers.rs`, `native_api_foundation.rs`, `notifications.rs`, `calendar.rs`, `autonomous_loop.rs`, `anime_foundation.rs`, `freeze_stabilization.rs`

---

## 4. API Surface Overview

All native endpoints live under `/api/v1` (relative to `PUBLIC_URL` base path if configured):

| Prefix | Module | Purpose |
| :--- | :--- | :--- |
| `/healthz`, `/api/v1/health`, `/api/v1/openapi.json`, `/api/docs` | `routes/mod.rs`, `routes/openapi.rs` | Health check + DB engine status, auto-generated OpenAPI 3.1 spec (`utoipa` covering Health, System, Library, Wanted, Tags, Calendar, Quality, Indexers, Downloads, Media Servers & Notifications), and self-contained interactive API explorer |
| `/api/v1/events` | `routes/system.rs` | SSE stream (`scan_started`, `scan_progress`, `scan_completed`, `scan_failed`, `media_updated`, `queue_updated`, `download_imported`, `download_failed`) |
| `/api/v1/auth/*` | `routes/auth.rs`, `routes/providers.rs` | Setup (Quick/Full first-run wizard + pre-auth backup restore), persisted onboarding state & checklist (`/onboarding`), login/logout, session bootstrap, self-service profile, OIDC, Plex PIN, Jellyfin/Emby, Forward-Auth, user preferences |
| `/api/v1/iam/*` | `routes/iam.rs` | Users, roles, permissions, policy overrides |
| `/api/v1/security/*` | `routes/security.rs` | Active sessions, API keys, audit logs |
| `/api/v1/settings/*` | `routes/settings.rs`, `routes/libraries.rs` | General/proxy settings, auth provider config, automation & seeding config (`/settings/automation`), delay profiles (`/settings/delay-profiles`), metadata (TMDB, TVMaze, optional TVDB v4 User PIN `/settings/metadata/tvdb/test`, and `/settings/metadata/anime/sync-mappings`) settings |
| `/api/v1/dashboard`, `/api/v1/system/*`, `/api/v1/logs/*` | `routes/system.rs`, `routes/logs.rs` | Aggregated dashboard overview (`/dashboard`), system status (`/status`), unified summary (`/summary`), root folder disk space (`/diskspace`), tasks, backups, diagnostics, live logs & client log ingestion |
| `/api/v1/libraries/*`, `/api/v1/library/*` | `routes/libraries.rs`, `routes/library_browse.rs`, `routes/native_api.rs` | Libraries, virtual libraries, root folders, filesystem browse, scan triggers, cached server-paginated library browse (`/library/browse`), unmatched media review (`/library/unmatched`), paginated/filterable media items (`tmdb_id`/`tvdb_id`/`imdb_id`/`tag`/`monitored`/`has_file`), bulk mass-edit & Season Pass (`/library/items/bulk-edit`), unified `/lookup`, paginated `/files` with absolute paths & track languages, episode listings & bulk monitoring (`/items/{id}/episodes`, `/episodes/monitoring`), TMDB Episode Groups (`/items/{id}/episode-groups`, `/episode-ordering`), anime enrichment (`/items/{id}/anime-enrich`), franchise relations (`/items/{id}/anime-relations`), and SeaDex lookup (`/items/{id}/seadex`) |
| `/api/v1/wanted/*`, `/api/v1/tags/*` | `routes/native_api.rs` | Paginated missing media (`/wanted/missing`), cutoff-unmet targets (`/wanted/cutoff`), and first-class tag registry (`/tags`) |
| `/api/v1/calendar/*` | `routes/calendar.rs` | Unified release & episode air-date calendar (`GET /api/v1/calendar`) and iCal subscription feed (`GET /api/v1/calendar/feed.ics`) |
| `/api/v1/collections/*` | `routes/collections.rs` | TMDB movie collection & franchise tracking (`GET /`, `PUT /{id}`, `POST /sync`, `POST /{id}/sync`, `POST /{id}/add-missing`) |
| `/api/v1/discover/*` | `routes/discover.rs` | Cached TMDB release-window shelves (`digital`, `physical`, `theaters`, `upcoming`, `tv`) and Plex watch-history / library-seeded `foryou` recommendations |
| `/api/v1/media-management/*` | `routes/media_management.rs` | Naming templates, file management, import exclusions, mediainfo/re-scan |
| `/api/v1/quality/*` | `routes/quality.rs` | Quality profiles (`GET/POST /profiles`, `GET/PUT/DELETE /profiles/{id}`, Simple Lifecycle Mode + curated anime presets `/anime-presets` + TRaSH/Profilarr advanced), custom formats (`GET/POST /formats`, `GET/PUT/DELETE /formats/{id}`), community bad-groups feed (`/bad-groups`), profile sync sources, global size limits, live simulator |
| `/api/v1/indexers/*` | `routes/indexers.rs` | Indexer CRUD (`GET/POST /`, `GET/PUT/DELETE /{id}`), Release Profiles (`GET/POST /release-profiles`, `GET/PUT/DELETE /release-profiles/{id}`), presets (`/presets` including AnimeTosho & Nyaa.si), Prowlarr sync & removal, release search (with dual-format anime search & alias/scene matching) & grab |
| `/api/v1/downloads/*` | `routes/downloads.rs` | Download client CRUD (`GET/POST /clients`, `GET/PUT/DELETE /clients/{id}`), queue inspection, tracked downloads (`/tracked`, `/candidates`, `/retry-import`, `/manual-import`, `/dismiss`), delayed grabs (`/delayed`, `/grab-now`), activity history (`/history`), remote path mappings, blocklist |
| `/api/v1/media-servers/*` | `routes/media_servers.rs` | Media server connections (`GET/POST /`, `GET/PUT/DELETE /{id}`), Plex PIN OAuth server discovery (`/plex/pin`), test & library refresh |
| `/api/v1/notifications/*` | `routes/notifications.rs` | Notification channels & HMAC-SHA256 signed webhooks (`GET/POST /`, `GET/PUT/DELETE /{id}`) & test delivery |
| `/api/v3/*`, `/radarr/api/v3/*`, `/sonarr/api/v3/*` | `routes/arr_v3.rs`, `routes/arr_v3_read.rs`, `routes/arr_v3_write.rs` | Legacy Sonarr/Radarr v3 compatibility bridge (Recyclarr, Profilarr, Seerr/Overseerr/Jellyseerr, Bazarr, Maintainerr, Homepage/Homarr): profiles, custom formats, delay profiles, release profiles (`/releaseprofile`), movies (`PUT /movie` + `/{id}`, `DELETE` with `library.delete` & exclusions), `moviefile` (`GET`/`DELETE`), series (`PUT /series` + `/{id}`), episodes/`episodefile` (`GET`/`DELETE`), tags, commands (`*Search`, `Rescan*`, `Refresh*`, `RssSync`), `queue`/`queue/details`/`queue/status`, calendar, wanted/missing/cutoff, diskspace, language/languageprofile, naming/media management, parse, health, history + `/api` version discovery |

---

## 5. Core Data Flows

### A. Authentication & Session Lifecycle
1. Client sends credentials (local, OIDC callback, Plex PIN poll, Jellyfin/Emby, or trusted Forward-Auth headers).
2. Backend verifies identity, provisions/maps roles (`src/auth/provisioning.rs`), records an audit log (`src/auth/audit.rs`), creates a session token, stores its SHA-256 hash in `sessions`, caches it in `SessionStore` (`moka`), and sets an `HttpOnly`, `SameSite=Lax` (`Secure` on HTTPS) cookie.
3. Subsequent requests resolve `AuthUser` via `src/auth/extractor.rs` (session cookie, `Authorization: Bearer`, or `X-Api-Key` with 5-minute debounced `last_used_at` writes), checking cached permissions before handler execution.

### B. Media Discovery → Grab → Import → Notify
1. **Library Scan (`src/library/scanner.rs`):** Walks root folders, parses filenames (`parser.rs`), probes media metadata (`mediainfo.rs` via `ffprobe`), enriches via TMDB (`tmdb.rs`), upserts `media_items`/`seasons`/`episodes`/`media_files`, and broadcasts `AppEvent::Scan*` events over `EventBus`.
2. **Release Search & Scoring (`src/indexers/search.rs`, `src/quality/scorer.rs`):** Queries enabled indexers (Newznab/Torznab/Prowlarr), filters against `download_blocklist`, scores releases against the target `QualityProfile` + `CustomFormat` rules + global size limits, and issues short-lived release tokens (`ReleaseTokenStore`).
3. **Tracked Grab & Autonomous Import (`src/downloads/manager.rs`, `src/automation/cdh.rs`, `src/library/importer.rs`):** Submits grabbed releases to the configured download client (pushing per-indexer or global torrent seed ratio/time limits), records `tracked_downloads` and `activity_history`, and polls queues via `completed_download_handling` to hardlink torrents (`imported_seeding` until seed goal completes) or move Usenet downloads, trigger media server refreshes (`media_servers/`), dispatch notifications (`notifications/`), and blocklist + trigger a 1× fallback search on failed downloads.
