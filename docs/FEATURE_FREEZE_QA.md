# Marquee — Feature Freeze & QA Readiness Plan

> **Status:** **ACTIVE FEATURE FREEZE**  
> **Effective Date:** `2026-12-08`  
> **Baseline Commit:** `7689455` on `main`  
> **Goal:** Stop adding new features, close test/reliability gaps across everything already built, verify dual-database and real-world download/media workflows end-to-end, and reach a clean release candidate.

---

## 1. Feature Freeze Policy

Until the **Exit Criteria** in Section 5 are met, `main` is under a strict feature freeze:

### Allowed During Freeze
- **Bug fixes** (backend, frontend, migrations, Docker/entrypoint, Arr v3 bridge)
- **Security & hardening fixes** (auth, RBAC, CSRF, proxy trust, secret handling, dependency audits)
- **Automated tests** (Rust unit tests, `wiremock` integration tests, Vitest component/view specs, PostgreSQL verification)
- **Data-integrity fixes** (e.g., backup/restore completeness, dual-DB SQLite/PostgreSQL parity)
- **UI/UX polish & responsive fixes** (mobile `390px` / tablet `768px` overflow, i18n keys, error states, accessibility)
- **Documentation updates** (`README.md`, `ARCHITECTURE.md`, `docs/*`, OpenAPI annotations)

### Deferred Until Post-Freeze
- New user-facing features or subsystems (anything in [`FUTURE_FEATURES.md`](./FUTURE_FEATURES.md))
- New database migrations unless strictly required to fix a data-loss or dual-DB bug
- New external integrations, download clients, or notification providers
- Large refactors that are not fixing a verified bug

---

## 2. Where We Stand — Codebase & Readiness Evaluation

Marquee has grown rapidly (**87 commits in the last 30 days**) into a feature-complete unified Movies, TV, and Anime manager. The architectural foundation is strong — all 30 items in [`docs/plans/settings_cleanup_plan.md`](./plans/settings_cleanup_plan.md) (P0–P3) are resolved, and both Stage 1 & Stage 2 of the autonomous pipeline are implemented.

### Current Footprint
| Area | Inventory |
| :--- | :--- |
| **Database Schema** | 23 SeaORM migrations (`migration/src/`), 34 SeaORM entities (`src/db/entities/`), dual SQLite + PostgreSQL |
| **Backend Routes** | 21 route modules (`src/routes/`), native `/api/v1/*` + OpenAPI 3.1 (`/api/docs`) + Arr v3 bridge (`/api/v3/*`) |
| **Background Tasks** | 13 registered scheduled tasks in `src/tasks.rs` |
| **Download Clients** | 7 adapters (`qbittorrent`, `transmission`, `deluge`, `rtorrent`, `blackhole`, `sabnzbd`, `nzbget`) |
| **Frontend Views** | 11 top-level views + 14 settings panels + 13 shared modals/components (`ui/src/`) |
| **Localization** | 3,302 canonical i18n keys (`ui/src/i18n/locales/en.json`, `i18n:check` passing) |

### Automated Verification Baseline
| Check | Current Count / Status | Notes |
| :--- | :--- | :--- |
| `ui` i18n check (`check-i18n.mjs`) | **Passing** (3,302 keys, 1 locale) | Verified locally |
| `ui` TypeScript (`vue-tsc --noEmit`) | **Passing** (0 errors) | Verified locally |
| `ui` Vitest (`npm --prefix ui test`) | **71 test cases** across 32 spec files | Verified passing locally & in CI |
| Rust unit tests (`src/`) | **50 tests** | Verified passing (`cargo test`) |
| Rust integration tests (`tests/integration/`) | **137 tests** across 19 suites | Boots real Axum router + temp SQLite + `wiremock` (verified passing) |
| Responsive & Smoke Browser Audit (`npm --prefix ui run qa:responsive`) | **66 checks** (22 routes × `390px`/`768px`/`1440px`) | **Passing** (0 overflows, 0 JS/console errors, 0 failed API calls, 0 `<16px` mobile inputs) |
| CI & Security (`ci-docker.yml`, `security-dast.yml`) | Active on `main` + weekly DAST | Runs `npm audit`, Trivy FS + image scan, `clippy -D warnings`, SQLite `cargo test`, and **PostgreSQL 16** dual-DB job |

---

## 3. Priority Gaps & Risks to Address During Freeze

These are concrete gaps found during the pre-freeze audit, ordered by risk:

### High Priority (Must Fix / Verify Before Lifting Freeze)
1. **Integration Tests for Newest Major Features:**
   - ~~**Collections**, **Release Profiles**, and **Mass Edit / Season Pass**~~ — **Added** in `tests/integration/freeze_stabilization.rs` (also caught & fixed a P0 RBAC bug where `src/routes/collections.rs` checked nonexistent `library.edit` instead of `library.manage`).
   - **Simple Lifecycle Mode & Dictionarry/Custom Size Controls + Bad Groups Feed** — verify end-to-end scoring and cutoff behavior after recent fixes (`5357a2e`, `3b7747f`).
2. **Config Backup Bundle Missing `release_profiles`:**
   - **Fixed** in `src/tasks.rs` (`ConfigBackupBundle` now exports/restores `release_profiles` after `indexers`, covered by round-trip integration test in `freeze_stabilization.rs`).
3. **PostgreSQL Dual-DB Verification Gap:**
   - **Verified locally** against ephemeral `postgres:16-alpine`: all 23 migrations (34 tables + `seaql_migrations`) apply cleanly and `smoke` + all 3 `freeze_stabilization` suites (Collections, Release Profiles + Backup/Restore, Mass Edit / Season Pass) pass with zero SQL errors. *(Optional: add a Postgres service job to CI post-freeze or during Track 1.)*
4. **Live Download Client Parity:**
   - `docker-compose.downloaders-test.yml` (currently untracked) sets up Transmission, Deluge, rTorrent/ruTorrent, and NZBGet test containers. Every supported client (including qBittorrent v5.2+ API key, SABnzbd, and Torrent/Usenet Blackhole) needs a live grab → poll → import → post-seed cleanup smoke test.

### Medium Priority (Should Close During Freeze)
5. **Frontend Spec Coverage on Newer Views & Modals:**
   - Added Vitest specs for `CollectionsView.vue`, `MassEditModal.vue`, and `ReleaseProfileModal.vue` (now 30 spec files / 69 tests). Remaining views without `.test.ts` coverage: `SetupView.vue`, `WantedView.vue`, `AccountView.vue`, `QualitySettings.vue`, `DownloadClientsSettings.vue`, `MediaManagementSettings.vue`, `MetadataProvidersSettings.vue`, `NotificationsSettings.vue`.
6. **Untracked Test Compose File Hygiene:**
   - Decide whether `docker-compose.downloaders-test.yml` should be kept locally (gitignored) or generalized and tracked under `docs/` or `docker/` without personal network names (`wg1`) or host paths.
7. **OpenAPI Spec Completeness Check:**
   - Verify `/api/v1/openapi.json` and `/api/docs` cover all newly added public `/api/v1/*` routes (Collections sync/update/add-missing, Release Profiles CRUD, Mass Edit) and that "Try it out" works both at root and under a `PUBLIC_URL` subpath.

---

## 4. Structured QA Test Plan

Work through each track systematically, filing bugs as small focused fixes on `main` (or a stabilization branch) with regression tests for every bug found.

### Track 1 — Automated CI & Dual-Database Parity
- [x] Run full Linux/WSL verification suite (`i18n:check`, `typecheck`, `vitest`, `clippy -D warnings`, `cargo test` — all passing; run `npm --prefix ui run build` before final binary packaging).
- [x] Add integration tests for **Collections**, **Release Profiles**, and **Mass Edit / Season Pass** (`tests/integration/freeze_stabilization.rs`).
- [x] Add `release_profiles` to `ConfigBackupBundle` export/restore in `src/tasks.rs` + round-trip test.
- [x] Run Marquee against a fresh **PostgreSQL 16+** database (`postgres:16-alpine`):
  - [x] All 23 migrations apply cleanly (`m20260101` → `m20260123`, all 34 tables created).
  - [x] First-run setup, healthz, collections sync/add-missing, release profiles CRUD + Arr v3 + backup/restore, and mass edit / Season Pass succeed with zero SQL errors.
- [ ] Verify fresh **SQLite** startup AND upgrade from an older DB snapshot.

### Track 2 — Setup Wizard, Auth, IAM & Reverse Proxy
- [ ] **First-Run Setup (`/setup`):** Quick setup, Full setup (including Prowlarr config save `PUT /api/v1/indexers/prowlarr`), pre-auth backup restore, and mid-wizard browser refresh resume.
- [ ] **Local Auth & Recovery:** Login/logout, password change, `marquee reset-auth`, `marquee reset-password`.
- [ ] **External Providers:** OIDC (PKCE + group→role mapping), Plex PIN OAuth (including fail-closed server check & account linking), Jellyfin/Emby login, Forward-Auth (Authelia/Authentik/Cloudflare Access JWT verification).
- [ ] **RBAC & Security:** Custom roles, per-user grant/deny overrides (including explicit `null` reset), last-Admin lockout protection, scoped API keys (full vs restricted scopes), session revocation, CSRF guard rejection on missing `X-Requested-With`.
- [ ] **Reverse Proxy:** `TRUSTED_PROXIES` CIDR enforcement (untrusted peer spoofing rejected), `PUBLIC_URL` subpath routing (`/marquee`), Live Proxy & Auth Diagnostics, and `FRAME_ANCESTORS`.

### Track 3 — Libraries, Scanner, Metadata, Collections & Anime
- [ ] **Libraries & Root Folders:** Create Movie/TV/Anime libraries, default tags, switchable default root folders, disk space & read-only checks, `scan_quality_profile_mode` (`none` leaves existing files unmanaged by default), `enabled` toggle, virtual libraries.
- [ ] **Scanner & Importer:** Disk scan, `ffprobe` toggle (`use_ffprobe`), naming templates (`rename_movies` / `rename_episodes`), Organize/Rename, recycle bin + `recycle_bin_cleanup`, import exclusions (`409` conflict + scanner skip), `delete_empty_folders` consistency.
- [ ] **Mass Edit & Season Pass:** Bulk monitor/unmonitor, profile/root-folder/tag updates, and Season Pass episode monitoring across multiple items.
- [ ] **Collections (`/collections`):** Sync TMDB movie collections, toggle monitoring, add missing sequels, verify `collection_sync` background task.
- [ ] **Anime Pipeline:** Anime library creation auto-seeds anime profiles; Fribb/TheXEM `anime_mapping_sync`; AniList enrichment & franchise relations; TMDB Episode Groups & optional TVDB v4 PIN; SeaDex badges/scoring; fansub filename parsing (`v2`, CRC32, batch, `NCOP`/`NCED` skip).

### Track 4 — Quality Profiles, Release Profiles & Bad Groups
- [ ] **Simple Lifecycle Mode:** Pre-seeded profiles, persistent quick templates, Dictionarry/Custom file size controls, cutoff behavior (confirm no unreachable 10000 CF cutoff), sticky Save/Discard bar.
- [ ] **TRaSH / Profilarr Advanced Mode:** Profile & Custom Format sync, daily `profile_sync` task + Pause/Enable toggle, per-profile `min_mb_per_min` / `max_mb_per_min`, `include_when_renaming`, live quality simulator.
- [ ] **Community Bad Groups Feed:** Refresh feed, verify bad groups rejected (and bypassed on CAM/Telesync as intended), custom additions/overrides.
- [ ] **Release Profiles:** Must Contain / Must Not Contain (plain + regex), tag scoping, indexer scoping, and verification that search/RSS honors them.

### Track 5 — Indexers & Release Search
- [ ] **Native Indexers:** Newznab, Torznab, Torrent RSS, built-in presets (including AnimeTosho/Nyaa.si), `?t=caps` category discovery, custom API path & params, Usenet retention filter, per-indexer download client override, `rate_limit_per_min`, tag routing, self-signed TLS.
- [ ] **Prowlarr Integration:** Config save, `prowlarr_sync`, synced indexer updates & removal.
- [ ] **Interactive Search:** Movie, episode, season-pack, and dual-format anime search; blocklist rejection; score breakdown; manual grab.

### Track 6 — Download Clients & Autonomous Loop
- [ ] **Clients (Live Test):** qBittorrent (cookie + v5.2+ API key), Transmission (tags + labels), Deluge, rTorrent/ruTorrent, SABnzbd, NZBGet, Torrent/Usenet Blackhole, Remote Path Mappings.
- [ ] **Delay Profiles:** Paid NZB priority, quality patience with cutoff bypass, Usenet propagation buffer, TVMaze broadcast vs streaming pre-air guard, Queue "Delayed · Waiting" manual Grab Now override.
- [ ] **Queue Hygiene & CDH:** Mid-download & pre-import malware/blocked-extension check (`.rar`-safe), `block_no_video_torrents` on torrent & Usenet, stalled cleanup + private-tracker exemption, optional Cache → Array `seed_relocate_path`, hardlink-first import, `imported_seeding` → post-seed cleanup, Manual Import fallback, 1× automatic failure fallback search + blocklist, Cross-Seed webhook.
- [ ] **RSS Sync & Missing/Upgrade Sweep:** High-water cursor progression, `minimum_availability` (target override → item default), queue backpressure & hourly caps.

### Track 7 — External Ecosystem & Integrations
- [ ] **Native API & Explorer:** `/api/v1/openapi.json`, `/api/docs`, `/api/v1/system/summary`, `/api/v1/library/lookup`, `/api/v1/wanted/{missing,cutoff}`, `/api/v1/tags`, `/api/v1/calendar/feed.ics`.
- [ ] **Arr v3 Compatibility Bridge (`/api/v3`, `/radarr/api/v3`, `/sonarr/api/v3`):** Test with at least one real client from each category (e.g., Seerr/Overseerr/Jellyseerr, Recyclarr/Profilarr, Bazarr, Homepage/Homarr).
- [ ] **Media Servers & Notifications:** Plex/Jellyfin/Emby refresh on import/rename/delete; Discord/Slack/Pushover/Telegram/HMAC-signed webhook delivery; `on_health_issue` cooldown & recovery clear.

### Track 8 — Operations, Safety & Responsive UI QA
- [x] **Read-Only Safe Mode (`MARQUEE_READ_ONLY=true`):** Verified via integration test (`read_only_safe_mode_blocks_destructive_disk_operations`) that health check reports Read-Only Mode and file deletions are blocked with `403`.
- [ ] **Backups & Logs:** v2 JSON config backup export & restore, SQLite `VACUUM INTO` snapshot, live log viewer + runtime log-level change, SSE live updates (`/api/v1/events`).
- [x] **Responsive & Mobile QA (`ui/UI_GUIDELINES.md`, automated via `ui/scripts/qa-responsive-audit.mjs`):**
  - [x] Zero horizontal overflow at `390px` (phone), `768px` (tablet), and `1440px` (desktop) across all 22 authenticated routes.
  - [x] Zero `<16px` mobile inputs (fixed `Input.vue` default to `text-base sm:text-sm`).
  - [x] Zero uncaught JS/console errors and zero `>= 400` API responses (caught & fixed `/account/profile` i18n `@` syntax crash and `/wanted` `{ data, meta }` pagination crash).

---

## 5. Exit Criteria (When to Lift the Freeze)

The feature freeze can be lifted and a release tagged when:
1. All **Track 1** automated checks pass cleanly in CI (`i18n:check`, `typecheck`, `vitest`, `npm audit`, Trivy FS + image scan, `clippy -D warnings`, `cargo test`).
2. Integration tests exist and pass for **Collections**, **Release Profiles**, and **Mass Edit**, and `release_profiles` is included in `ConfigBackupBundle`.
3. A full **PostgreSQL** migration + smoke test has passed.
4. All **P0/P1** bugs discovered during Tracks 2–8 are fixed with regression tests.
5. Zero unresolved horizontal-overflow or broken-workflow issues remain at `390px`, `768px`, and desktop viewports.
