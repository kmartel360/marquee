<p align="center">
  <img src="./ui/public/favicon.svg" alt="Marquee" width="72" height="72" />
</p>

<h1 align="center">Marquee</h1>

**Marquee** is a single-binary, self-contained **Rust + embedded Vue 3** media management application designed to unify Movies & TV management (libraries, quality profiles, indexers, download clients, media servers, and notifications) on top of community-grade authentication and reverse-proxy reliability.

> **New to the codebase?** Start here for setup and overview, then read [`ARCHITECTURE.md`](./ARCHITECTURE.md) for the module map and data flows. AI coding agents should follow [`AGENTS.md`](./AGENTS.md). For the original Phase 0 design spec and long-term vision, see [`SPEC.md`](./SPEC.md).

---

## Current Capabilities

- **Single Self-Contained Package:** Rust (`axum`, `tokio`, `sea-orm`, 100% `rustls` — no OpenSSL) with the Vue 3 + TypeScript + Tailwind CSS + shadcn-vue frontend compiled into `ui/dist/` and embedded via `rust-embed`. One binary, one port (`9898`), no external Node/Redis/Nginx runtime required.
- **Dual Database Support & Large-Library Performance:** SQLite (default, zero-config at `$CONFIG_DIR/marquee.db` in WAL mode with tuned page cache & mmap pragmas) or PostgreSQL (`DATABASE_URL=postgres://...`), sharing 25 unified SeaORM migrations, server-paginated library browsing (`/api/v1/library/browse`), persisted quality-cutoff tracking, and event-invalidated in-memory `moka` caches.
- **Authentication & IAM:**
  - Local accounts (Argon2id) with guided First-Run Setup.
  - External providers: OIDC (PKCE + discovery + group mapping), Plex PIN OAuth, Jellyfin/Emby login, and Trusted Header / Forward-Auth (Authelia, Authentik, Pangolin, Cloudflare Access with optional JWKS verification).
  - Role-Based Access Control (built-in `Admin`, `Moderator`, `User`, `Viewer` + custom roles, per-user policy overrides, scoped API keys, session management, and security audit logs).
- **Reverse Proxy Hardening:** Trusted proxy CIDR matching (`TRUSTED_PROXIES`), `PUBLIC_URL` + subpath routing, CSRF protection, security headers, per-IP rate limiting, outbound HTTP/SOCKS5 proxy + custom CA certificates (`$CONFIG_DIR/certs/`), and live Proxy & Auth Diagnostics.
- **Media Management Core:**
  - Libraries (per-library default tags, item/size stats, switchable default root folders with disk capacity & read-only health checks, Scan All, Mass Edit & Season Pass bulk editing), virtual libraries, dedicated **Unmatched Media** review queue (`/unmatched` to search TMDB and fix or merge unmatched movies/episodes), TMDB movie **Collections** (`/collections` franchise tracking, monitoring, and auto-adding missing sequels), **Discover** (`/discover` TMDB release-window shelves — Digital, Physical, In Theaters, Upcoming, TV — plus Plex watch-history / library-seeded *For You* recommendations), filesystem scanner, filename parser (including fansub/anime batch, `v2`/`v3`, CRC32, Dual Audio, 10-bit, and `NCOP`/`NCED` extra filtering), `ffprobe`/mediainfo inspection, TMDB metadata & Episode Groups, optional TVDB v4 User-Supported PIN, AniList/Fribb/TheXEM anime enrichment, franchise watch-order links & alias mapping, naming templates, importer, and media lifecycle tracking.
  - Quality profiles, custom formats, TRaSH/Profilarr-compatible profile/format sync, Simple Lifecycle Mode with Dictionarry/Custom file size controls, curated anime Simple Lifecycle presets (Subbed Fast, Subbed → Dual Audio upgrade, Archival / SeaDex Best), community bad-groups feed, native SeaDex release badges & scoring, global/per-profile size limits, Release Profiles (Must Contain / Must Not Contain keyword & regex rules scoped by tag or indexer), and multi-version targets.
  - Indexers (native Newznab/Torznab/Torrent RSS + built-in presets, `?t=caps` category discovery, custom API path & additional params, Usenet retention filtering, per-indexer Download Client override, sliding-window rate limiting, self-signed TLS, and Prowlarr integration), per-indexer torrent seed ratio/time & season-pack limits, freeleech filtering/preference, private-tracker stalled-strike exemption, hybrid Usenet/Torrent protocol preference, blocklist-aware release search, and tracked grabbing.
  - Download clients: qBittorrent (WebUI login + v5.2+ API key), Transmission, Deluge, rTorrent / ruTorrent (XML-RPC), Torrent & Usenet Blackhole (watch/completed folders), SABnzbd, and NZBGet, plus remote path mappings, blocklists, tag-based Delay Profiles (Paid NZB priority, quality patience with cutoff bypass, Usenet propagation buffer, TVMaze broadcast vs. streaming pre-air guard, and Queue "Delayed · Waiting" overrides), built-in mid-download & pre-import malware/extension blocking (`.rar`-safe), optional stalled/metadata-stuck cleanup, optional Cache → Array torrent seed relocation (`seed_relocate_path`), optional Cross-Seed webhook, and autonomous Completed/Failed Download Handling (hardlink-first import, private-tracker post-seed cleanup, manual import fallback, and 1× automatic failure fallback search).
  - Media server integrations (Plex/Jellyfin/Emby refresh), notification channels, and a unified Release Calendar (`/calendar` with Month/Week/Agenda views and `.ics` iCal feed).
  - Native `/api/v1` REST API with scoped `Authorization: Bearer` / `X-Api-Key` auth, auto-generated OpenAPI 3.1 spec (`/api/v1/openapi.json` across Health, System, Library, Wanted, Tags, Calendar, Quality, Indexers, Downloads, Media Servers & Notifications), self-contained interactive explorer (`/api/docs`), single-call dashboard summary (`/api/v1/system/summary`), external-ID lookup & pagination (`/api/v1/library/lookup`, `/api/v1/library/files`, `/api/v1/wanted/{missing,cutoff}`, `/api/v1/tags`), HMAC-signed webhooks, and copy-paste setup snippets in **Settings → External Apps**, alongside an optional Legacy Sonarr/Radarr v3 compatibility bridge (`/api/v3`, `/radarr/api/v3`, `/sonarr/api/v3`).
- **Dashboard, Operations & Realtime:** Customizable Dashboard (`/` with Focused Ops, Balanced, Media & Discover, and Complete presets, per-user persisted widget layouts, Overnight Activity, and 14-day Upcoming Calendar), Server-Sent Events (`/api/v1/events`), background task scheduler (`session_cleanup`, `audit_log_pruning`, `config_backup`, `recycle_bin_cleanup`, `completed_download_handling`, `rss_sync`, `missing_upgrade_sweep` with queue backpressure & hourly caps, `profile_sync`, `prowlarr_sync`, `anime_mapping_sync`, `metadata_refresh`, `library_rescan`, `collection_sync`), activity history timeline, encrypted v2 JSON settings backups + downloadable atomic SQLite DB snapshots, and live log viewer.

---

## Quick Start (Docker / Unraid)

See [`docker-compose.unraid.yml`](./docker-compose.unraid.yml) for a full example, or run directly:

```bash
docker run -d \
  --name marquee \
  -p 9898:9898 \
  -e PUID=1000 \
  -e PGID=1000 \
  -e TZ=UTC \
  -v /path/to/config:/config \
  -v /path/to/media:/data \
  ghcr.io/kmartel360/marquee:latest
```

Open `http://localhost:9898` to complete the First-Run Setup wizard.

> **Image tags:** `:latest` tracks `main` (recommended). `:develop` tracks the `develop` branch for early testing.

---

## Local Development

### Prerequisites
- **Rust** 1.94+ (edition 2024)
- **Node.js** 22+ and **npm**
- Optional: `ffmpeg`/`ffprobe` on `PATH` for media file inspection

### 1. Build the Frontend Once (Required for Embedded Assets)
`src/routes/mod.rs` embeds `ui/dist/` at compile time via `rust-embed`. Build it before running `cargo`:

```bash
cd ui
npm ci
npm run build
cd ..
```

### 2. Run Backend + Frontend Dev Servers
In terminal 1 (Rust backend on `http://127.0.0.1:9898`, SQLite DB in `./config/marquee.db`):

```bash
cargo run
```

In terminal 2 (Vite dev server on `http://localhost:5173`, proxying `/api` and `/healthz` to `127.0.0.1:9898`):

```bash
cd ui
npm run dev
```

### 3. Run Tests & Linters

```bash
# Frontend: i18n check, typecheck, Vitest unit tests, and production build
npm --prefix ui run i18n:check
npm --prefix ui run typecheck
npm --prefix ui test
npm --prefix ui run build

# Backend: Clippy (CI treats warnings as errors) and Cargo unit + integration tests
cargo clippy --all-targets -- -D warnings
cargo test
```

> **Note:** CI ([`.github/workflows/ci-docker.yml`](./.github/workflows/ci-docker.yml)) runs `npm ci`, `npm audit --omit=dev --audit-level=high`, `npm run i18n:check`, `npm test`, `npm run build`, Trivy FS scan, `cargo clippy --all-targets -- -D warnings`, and `cargo test`. Weekly security DAST scans run via [`.github/workflows/security-dast.yml`](./.github/workflows/security-dast.yml).

---

## Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CONFIG_DIR` | `/config` (if exists) else `./config` | Storage for SQLite DB (`marquee.db`), auto-generated `secret.key`, `backups/`, `certs/`, and logs |
| `DATABASE_URL` | *(empty → SQLite)* | Optional `postgres://...` or `postgresql://...` connection string |
| `MARQUEE_BIND` | `0.0.0.0:9898` | TCP bind address and port |
| `PUBLIC_URL` | *(optional)* | Canonical external URL (e.g. `https://marquee.example.com` or `https://example.com/marquee`) |
| `TRUSTED_PROXIES` | *(empty)* | Comma-separated IPs/CIDRs allowed to supply `X-Forwarded-*` and Forward-Auth headers |
| `MARQUEE_SECRET_KEY` | *(auto-generated)* | 32-byte key (base64 or 64-char hex) for ChaCha20-Poly1305 encryption of DB secrets; falls back to `$CONFIG_DIR/secret.key` |
| `TMDB_API_KEY` | *(optional)* | Optional fallback TMDB v3 API key or v4 Read Access Token when not configured in the database |
| `FRAME_ANCESTORS` | `'none'` | CSP `frame-ancestors` directive (e.g. allow framing in Homarr/Homepage) |
| `RUST_LOG` | `marquee=info,tower_http=info` | Tracing log filter |
| `LOG_FORMAT` | `pretty` | `pretty` or `json` structured logging |
| `MARQUEE_READ_ONLY` | `false` | Hard-locks Read-Only Safe Mode on (blocks all disk writes, imports, renames, recycle bin purges, and file deletions; cannot be disabled from the UI while set) |
| `PUID` / `PGID` / `UMASK` / `TZ` | `1000` / `1000` / `022` / `UTC` | Docker runtime user/group IDs, file creation mask (use `002` for TRaSH/Unraid shared folders), and timezone |

---

## CLI Recovery Commands

If you lock yourself out with a misconfigured OIDC/Forward-Auth provider or forgotten password:

```bash
# Default: start the HTTP server
marquee serve

# Re-enable local password login and disable external auth lockouts
marquee reset-auth

# Reset a local user's password (omit --password to enter interactively)
marquee reset-password <username> [--password <new-password>]
```

In Docker: `docker exec -it marquee marquee reset-auth`.

---

## Documentation Map

- [`ARCHITECTURE.md`](./ARCHITECTURE.md) — Codebase layout, backend/frontend architecture, database migrations, API routes, and core data flows.
- [`docs/FEATURE_FREEZE_QA.md`](./docs/FEATURE_FREEZE_QA.md) — Active feature freeze policy, readiness evaluation, identified gaps, and end-to-end QA test plan.
- [`docs/FUTURE_FEATURES.md`](./docs/FUTURE_FEATURES.md) — Scoped post-freeze feature backlog and architectural notes.
- [`ui/UI_GUIDELINES.md`](./ui/UI_GUIDELINES.md) — Responsive, mobile-first, and accessibility guidelines for the Vue 3 UI.
- [`AGENTS.md`](./AGENTS.md) — Engineering invariants, verification commands, and documentation maintenance rules for AI coding agents.
- [`SPEC.md`](./SPEC.md) — Original Phase 0 foundation specification and long-term product vision (historical reference; defer to `ARCHITECTURE.md` and code for current behavior).

---

## License

Marquee is licensed under the [MIT License](./LICENSE).
