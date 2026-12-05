# Marquee — Foundation Specification (Phase 0: Core, Auth & Proxy Hardening)

## Goal
Build **Marquee** as a single, self-contained, cross-platform **Rust + embedded Vite/Vue 3** application focused strictly on **community-grade security, authentication, database flexibility, and reverse-proxy reliability**.

Phase 0 intentionally contains **no media management logic** — it delivers a production-ready login experience, a clean blank Home page, and a comprehensive Settings & Diagnostics UI that works reliably behind every popular self-hosted proxy and identity stack.

---

## Core Architecture

- **Single self-contained package:**
  - **Backend:** Rust (`axum`, `tokio`, `tower`, `tower-http`), 100% `rustls` (zero OpenSSL cross-compile dependencies).
  - **Frontend:** Vite + Vue 3 + TypeScript + Tailwind CSS + **shadcn-vue** (`reka-ui` + `lucide-vue-next`), dark-mode-first, compiled to static assets (`ui/dist/`) and baked directly into the Rust binary via `rust-embed`.
  - **Runtime:** 1 binary / 1 Docker container, 1 port, zero external Node/Redis/Nginx runtimes.
  - **Docker:** Multi-stage `Dockerfile` (`linux/amd64`, `linux/arm64`), non-root (`PUID`/`PGID`), `/config` volume, `TZ`.

- **Database (Dual Engine from Day 1):**
  - **SeaORM** (backed by `sqlx` with `runtime-tokio-rustls`) with unified entities and migrations (`migration/` crate) supporting both:
    - **SQLite** (default, zero-config at `$CONFIG_DIR/marquee.db`, WAL mode enabled).
    - **PostgreSQL** (opt-in via `DATABASE_URL=postgres://...`).
  - **No Redis:** Sessions live in the DB (`sessions` table, SHA-256 hashed opaque tokens) with an in-memory TTL cache (`moka`) in front, invalidated on logout/revocation. Short-lived OIDC/Plex login flows and per-IP rate limiting (`governor`) also run in memory.

---

## Repository Layout

```text
marquee/
├── Cargo.toml              # Workspace root (backend binary + migration crate)
├── SPEC.md                 # This specification
├── Dockerfile              # Multi-stage: Node (Vite build) -> Rust (embed ui/dist) -> minimal runtime
├── src/
│   ├── main.rs             # CLI entrypoint (serve, reset-auth, reset-password)
│   ├── config.rs           # Env vars, PUBLIC_URL, TRUSTED_PROXIES, secret key lifecycle
│   ├── crypto.rs           # Argon2id, ChaCha20-Poly1305 AEAD, SHA-256 token hashing
│   ├── db/                 # SeaORM connection pool, SQLite WAL init, entities
│   ├── auth/               # Local, OIDC (PKCE), Plex PIN OAuth, Forward-Auth, API keys, sessions
│   ├── middleware/         # Trusted proxy extractor, CSRF guard, rate limiter, security headers
│   ├── routes/             # /api/v1/*, /healthz, SSE stream, embedded static asset fallback
│   └── diagnostics.rs      # Proxy & Auth live diagnostics payload
├── migration/              # SeaORM migrations (SQLite + PostgreSQL compatible)
└── ui/                     # Vite + Vue 3 + TS + Tailwind + shadcn-vue (outputs to ui/dist/)
```

---

## Crate & Frontend Stack

### Rust Crates (`rustls` only — no OpenSSL)
- **Web & Embedded UI:** `axum`, `tokio`, `tower`, `tower-http`, `rust-embed`, `mime_guess`, `axum-extra` (cookies)
- **Database:** `sea-orm` (`sqlx-sqlite`, `sqlx-postgres`, `runtime-tokio-rustls`, `macros`), `sea-orm-migration`
- **Auth & Crypto:** `argon2`, `openidconnect`, `jsonwebtoken` (Cloudflare Access JWKS verification), `chacha20poly1305`, `sha2`, `rand`, `base64`
- **Cache & Rate Limiting:** `moka` (async TTL cache), `governor` (per-IP rate limiting)
- **HTTP & Proxy:** `reqwest` (`rustls-tls`, `json`), `ipnet` (CIDR matching), `url`
- **CLI & Observability:** `clap`, `tracing`, `tracing-subscriber`
- **Type Sharing (optional):** `ts-rs`

### Frontend (`ui/`)
- **Core:** Vite, Vue 3 (`<script setup lang="ts">`), TypeScript, Vue Router, Pinia
- **UI:** Tailwind CSS + **shadcn-vue** (`reka-ui` primitives + `lucide-vue-next` icons) — 100% open-source, zero paywalls/signups, owned components.

---

## Environment Variables & CLI

| Variable | Default | Purpose |
| :--- | :--- | :--- |
| `CONFIG_DIR` | `/config` (or `./config` locally) | Directory for SQLite DB and auto-generated `secret.key` |
| `DATABASE_URL` | *(empty → SQLite)* | Optional `postgres://...` connection string |
| `MARQUEE_BIND` | `0.0.0.0:9898` | Listen address and port |
| `PUBLIC_URL` | *(optional)* | Canonical external URL (e.g. `https://marquee.example.com` or with subpath) |
| `TRUSTED_PROXIES` | *(empty)* | Comma-separated CIDR list (e.g. `127.0.0.1/32,172.16.0.0/12,10.0.0.0/8`) |
| `MARQUEE_SECRET_KEY` | *(auto-generated)* | 32-byte key (base64/hex) for encrypting DB secrets; falls back to `$CONFIG_DIR/secret.key` (`0600`) |
| `FRAME_ANCESTORS` | `'none'` | Optional CSP `frame-ancestors` override (e.g. for Homarr/Homepage iframes) |
| `RUST_LOG` | `marquee=info,tower_http=info` | Log level filter |
| `LOG_FORMAT` | `pretty` | `pretty` or `json` structured logging |

### Emergency Recovery CLI Subcommands
- `marquee serve` *(default)* — Run the server.
- `marquee reset-auth` — Re-enable local password login and disable broken forward-auth/OIDC lockout.
- `marquee reset-password <username>` — Reset a local user's password directly via `docker exec`.

---

## Authentication & Security Requirements

### Database Schema (Unified Identity, RBAC & Audit)
- `users`: `id`, `username`, `email`, `password_hash` (nullable Argon2id), `disabled`, `policy_overrides` (nullable JSON: per-user permission/quota/profile overrides), timestamps.
- `roles`: `id`, `name`, `description`, `is_system` (bool — `Admin` locked), `permissions` (JSON array of permission keys), `policy` (JSON: `allowed_profile_ids`, `auto_approve_profile_ids`, `movie_quota`, `tv_quota`, `watchlist_sync`, `max_content_rating`), timestamps.
- `user_roles`: `user_id`, `role_id`, `source` (`manual` | `oidc_group` | `forward_auth_group` | `plex_default` | `jellyfin_default`).
- `user_identities`: `id`, `user_id`, `provider` (`oidc` | `plex` | `jellyfin` | `emby`), `provider_subject`, `metadata`, timestamps.
- `sessions`: `id`, `user_id`, `token_hash` (SHA-256), `user_agent`, `ip_address`, `expires_at`, `created_at`.
- `api_keys`: `id`, `user_id`, `name`, `key_prefix`, `key_hash` (SHA-256), `scopes` (nullable JSON — null inherits user permissions, or explicit subset), `last_used_at`, `created_at`.
- `settings`: typed/key-value config table with **AEAD encryption at rest** (`ChaCha20-Poly1305`) for sensitive fields (OIDC client secret, Plex tokens, etc.).
- `audit_logs`: `id`, `user_id` (nullable), `event_type`, `provider`, `ip_address`, `user_agent`, `details`, `created_at`.

### IAM: Roles, Permissions & Policies (Simple by Default, Granular When Needed)

#### Seeded Built-In Roles (Ready Out of the Box)
| Role | Locked? | Default Permissions | Default Request Policy |
| :--- | :--- | :--- | :--- |
| **`Admin`** | Yes | All 15 permissions (`*`) | All profiles, auto-approve all, unlimited quotas |
| **`Moderator`** | Editable | `library.view`, `library.manage`, `queue.view`, `queue.manage`, `requests.*`, `calendar.view`, `system.audit` | All profiles, auto-approve all, unlimited quotas *(cannot change settings, users, lists, or delete media)* |
| **`User`** *(default signup role)* | Editable | `library.view`, `calendar.view`, `requests.view_own`, `requests.create.movie`, `requests.create.tv` | Default profile only (e.g. 1080p), approval required, 5 movies & 2 TV seasons / 7 days |
| **`Viewer`** | Editable | `library.view`, `calendar.view` | Read-only (no requests) |

Admins can also create custom roles (e.g., `Family (1080p)`, `4K VIP`, `Kids`) by cloning any existing role.

#### Complete Permission Set (15 Permissions Across 5 Buckets)
- **System & IAM:** `system.settings`, `system.users`, `system.audit`
- **Library:** `library.view`, `library.manage`, `library.delete` *(separated from manage to prevent accidental deletion)*
- **Queue & Activity:** `queue.view`, `queue.manage`
- **Requests:** `requests.view_own`, `requests.view_all`, `requests.create.movie`, `requests.create.tv`, `requests.auto_approve.movie`, `requests.auto_approve.tv`, `requests.manage`
- **Calendar & Lists:** `calendar.view`, `lists.manage`

#### Scoped Policies & IAM Rules
- **Scoped Policies** (on Role, overridable per User): `allowed_profile_ids`, `auto_approve_profile_ids`, sliding-window `movie_quota` / `tv_quota`, `watchlist_sync` (bool), and optional `max_content_rating` (reserved for Kids roles).
- **Multi-Role Union:** A user may hold multiple roles (ideal for OIDC/Authentik/Authelia group mapping, e.g., `User` + `4K VIP`); effective permissions are the union of assigned roles, with explicit per-user overrides taking highest precedence.
- **Last-Admin Protection:** Backend refuses to delete, disable, or demote the last active `Admin` user, and `Admin` system permissions cannot be stripped.
- **Provider Role Mapping:** Plex / Jellyfin / Emby server admin → `Admin`, shared users → configurable default role (`User`); OIDC & Forward-Auth map provider groups → Marquee roles with fallback to default role.

### Supported Auth Methods
1. **First-Run Setup & Local Auth:**
   - Guided first-run admin creation (Argon2id).
   - Toggle to disable local password login once an external provider is verified (with lockout guardrails).
2. **OIDC (Standard, PKCE):**
   - `openidconnect` crate with `.well-known/openid-configuration` discovery, PKCE, `state`, `nonce`.
   - Compatible with Authentik, Authelia, Pocket ID, Keycloak, Zitadel, Google, Entra ID.
   - Configurable Issuer URL, Client ID, Client Secret, Scopes, custom button label, admin group claim mapping, and auto-provisioning toggle.
   - **Anti-takeover rule:** Never auto-link by email unless `email_verified == true` (or explicit user linking).
3. **Plex Login (PIN OAuth):**
   - Native Plex PIN flow (`plex.tv/api/v2/pins` → `app.plex.tv/auth` → `plex.tv/api/v2/user`).
   - Configurable Plex Media Server verification (only allow owner and/or shared users of the configured PMS).
4. **Jellyfin / Emby Login:**
   - Authenticate directly against a configured Jellyfin or Emby server (`/Users/AuthenticateByName`), mapping server admins → `Admin` and regular server users → configurable default role (`User`).
5. **Trusted Header / Forward-Auth (Opt-in):**
   - Supports Authelia (`Remote-User`, `Remote-Email`, `Remote-Groups`), Authentik (`X-authentik-username`, etc.), Pangolin, and Cloudflare Access (`Cf-Access-Authenticated-User-Email` + optional `Cf-Access-Jwt-Assertion` JWKS verification).
   - **Hard guardrail:** Cannot be enabled unless `TRUSTED_PROXIES` is explicitly configured.
6. **API Keys:**
   - `X-Api-Key` header support for `/api/*` routes, decoupled from browser session cookies/CSRF.

### Reverse Proxy & HTTP Hardening
Must work cleanly behind **Nginx / NPM / SWAG, Caddy, Traefik, Cloudflare Tunnels & Access, Pangolin, Authelia, and Authentik**:
- Honor `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host` **only** when TCP peer IP matches `TRUSTED_PROXIES`.
- Derive OIDC redirect URIs, Plex callback URLs, cookie `Secure` flag, and optional subpath routing from `PUBLIC_URL`.
- **Cookies:** `HttpOnly`, `SameSite=Lax`, `Secure` when HTTPS.
- **CSRF defense:** Require custom header (`X-Requested-With: Marquee`) + `Origin` validation against `PUBLIC_URL` on cookie-authenticated `POST`/`PUT`/`PATCH`/`DELETE` requests.
- **Security headers:** `X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, `Content-Security-Policy` (including configurable `frame-ancestors`), and `Strict-Transport-Security` when `PUBLIC_URL` is HTTPS.
- **Rate limiting:** Per-IP rate limiting (`governor`) on auth/login endpoints using trusted client IP.
- **Realtime:** SSE endpoint with 15–20s heartbeat comments and `X-Accel-Buffering: no`.
- **Healthcheck & API Namespace:** Unauthenticated `GET /healthz` returning app version + DB status. Native API lives under `/api/v1/*` with consistent JSON error envelopes (`{ error, code, details }`), reserving `/api/v3/*` for an optional future Sonarr/Radarr compatibility shim.
- **Outbound HTTP Proxy & Custom CA Certs:** Shared `reqwest` client factory supporting optional `HTTP_PROXY`/`HTTPS_PROXY`/`SOCKS5` (e.g., Gluetun/VPN), automatic loading of custom CA certificates from `$CONFIG_DIR/certs/`, and per-integration TLS verification overrides for self-signed homelab services.
- **Built-in Task Runner & Backups:** Lightweight `TaskRegistry` (`System → Tasks`) tracking scheduled background jobs (last run, next run, status, manual **"Run Now"** trigger), starting with `SessionCleanup` and `ConfigBackup` (scheduled SQLite snapshot + encrypted settings export with one-click download/restore in `System → Backups`).
- **Postgres key warning:** Warn in Settings if `DATABASE_URL` is PostgreSQL while using an auto-generated local `secret.key` (remind user to back up or set `MARQUEE_SECRET_KEY`).

---

## Phase 0 UI Scope (`ui/` — Vite + Vue 3 + shadcn-vue)

1. **First-Run Setup Page:** Create initial admin account.
2. **Login Page:** Dynamically renders enabled providers (Local form, OIDC button with custom label, "Sign in with Plex", and "Sign in with Jellyfin/Emby"); auto-authenticates seamlessly when Forward-Auth is active.
3. **Blank Home Page:** Authenticated dark-mode app shell (sidebar/topbar, user menu, logout) with a clean empty canvas ready for future features.
4. **Settings Section:**
   - **General / Reverse Proxy:** View/manage `PUBLIC_URL`, `TRUSTED_PROXIES`, outbound proxy / custom CA status, and Postgres key backup warning.
   - **Authentication:** Configure Local login, OIDC (with live **"Test Discovery"** button), Plex Login (with server selection/verification), Jellyfin/Emby Login (with server connection test), and Trusted Header / Forward-Auth (with Cloudflare Access JWKS option).
   - **Users & Roles (IAM):** Manage users (simple Role dropdown + collapsed **"Per-User Overrides"** drawer), manage built-in & custom roles (with **"Clone from preset"**), configure request quotas & future profile restrictions, and map OIDC/Forward-Auth groups & Plex/Jellyfin defaults to roles.
   - **Security, Sessions & Audit Log:** Active sessions list with revoke / "Log out all devices", scoped API key management (create / copy-once / revoke), and recent security audit log table.
   - **System (Tasks, Backups, Logs & Diagnostics):**
     - **Tasks:** Scheduled background jobs table (`SessionCleanup`, `ConfigBackup`, etc.) with last/next run and **"Run Now"** triggers.
     - **Backups:** Scheduled backup config, download/restore snapshots.
     - **Logs:** Live log viewer with downloadable log files and runtime log-level toggle.
     - **Proxy & Auth Diagnostics:** Live diagnostic screen showing configured `PUBLIC_URL` vs. observed `Host` / `Proto` / client IP, whether the current request matched `TRUSTED_PROXIES`, detected forward-auth headers, and copy-paste OIDC & Plex callback URLs.

---

## Phase 0 Implementation Milestones

1. **Milestone 1 — Skeleton & Single Binary:** Cargo workspace (`src/` + `migration/`), SeaORM dual SQLite/Postgres bootstrap, `/healthz`, `ui/` Vite + Vue 3 + Tailwind + shadcn-vue scaffold embedded via `rust-embed`, multi-stage `Dockerfile`.
2. **Milestone 2 — Proxy, Crypto, Local Auth & IAM:** `PUBLIC_URL` + `TRUSTED_PROXIES` middleware, CSRF & security headers, `secret.key` AEAD encryption, `users`/`roles`/`user_roles`/`sessions`/`api_keys`/`settings`/`audit_logs` migrations + seeded built-in roles, RBAC permission middleware, `moka` session cache, `governor` rate limiting, first-run setup + login + blank Home page + CLI recovery commands.
3. **Milestone 3 — Community Auth Providers:** OIDC (PKCE + discovery + test button + group-to-role mapping), Plex PIN OAuth (+ PMS user verification & default role assignment), Jellyfin/Emby Login (+ admin/user role mapping), Trusted Header / Forward-Auth (+ Cloudflare Access JWKS & group-to-role mapping), shared `reqwest` proxy/custom-CA client factory.
4. **Milestone 4 — Settings, IAM UI, System Ops & Polish:** Full Settings UI (Auth, Users & Roles with progressive disclosure, Sessions, Scoped API Keys, Audit Log, System Tasks, Backups, Live Logs, Proxy & Auth Diagnostics), SSE heartbeat test endpoint, end-to-end tests across SQLite & Postgres.

---

## Future Vision & Media Core Requirements (Post-Phase 0)

While **Phase 0** intentionally contains **no media logic**, the core architecture is designed around a clear long-term product goal: replacing the fragmented **Sonarr + Radarr + Prowlarr** trio with **one single download/container** and a unified Movies + TV experience.

The requirements below define the target parity checklist for **Phase 1+** so architectural decisions stay aligned from the start.

### 1. Indexers (2-Layer System — Eliminating Prowlarr as a Requirement)
- **Native Newznab / Torznab:** First-class support for Usenet indexers out of the box, plus optional compatibility with existing Prowlarr/Jackett instances for gradual migration.
- **Data-Driven Indexer Add-ons:** Lightweight definition engine (Cardigann-style YAML or community add-on definitions stored/synced in `$CONFIG_DIR/indexers/`) so public/private trackers can be updated independently without hardcoding scrapers in Rust.
- Per-indexer rate limits, priorities, tags, and optional FlareSolverr/Byparr proxy support.
- **Indexer Health & Analytics:** Track response times, grab counts, failure rates, and automatic exponential backoff on flaky indexers.

### 2. Library, Root Folders, Metadata & Multi-Version Targets
- **Unified Media Model:** Movies + TV Series (Seasons, Episodes, Specials `S00`) backed by TMDB (with TVDB/IMDb ID cross-referencing for Plex/Jellyfin/scene matching).
- **First-Class Multi-Version Support (Eliminates `radarr-4k` / `sonarr-4k`):**
  - A single Movie or TV Series can track **multiple independent Version Targets** (e.g., `1080p` for remote/family streaming + `4K HDR/Remux` for local playback, or different movie editions like *Theatrical* + *Director's Cut*).
  - Each target independently defines its own **Quality Profile**, **Root Folder** (separate `/movies` vs `/movies-4k` libraries, *or* same folder using Plex/Jellyfin multi-version naming), **monitored state**, **upgrade cutoff**, and **attached media file(s)**.
  - Replaces up to **5 containers** (`radarr`, `radarr-4k`, `sonarr`, `sonarr-4k`, `prowlarr`) with **1**.
- **Root Folders:** Multiple root folders with free-space monitoring and Unraid/Docker hardlink-path awareness.
- **Library Import:** Scan and import existing Plex/Jellyfin libraries cleanly without re-downloading.
- **Monitoring & Tags:**
  - Movies: monitored state + minimum availability (`Announced`, `In Cinemas`, `Released`), optional Collection monitoring.
  - TV: monitoring presets (`All`, `Future`, `Missing`, `Existing`, `First Season`, `Latest Season`, or per-season/episode).
  - Tags to route specific titles to dedicated indexers, download clients, or delay profiles.

### 3. Directory & File Naming (Plex / Jellyfin / TRaSH-Guides Compatible)
- **Configurable Naming Templates** with live preview in Settings:
  - Movies: folder + file tokens (`{Movie Title}`, `{Release Year}`, `{ImdbId}`, `{TmdbId}`, `{Edition}`, `{Quality Full}`, `{MediaInfo VideoDynamicRangeType}`, `{MediaInfo AudioCodec}`, `{MediaInfo AudioChannels}`, `{Release Group}`).
  - TV: series folder, season folder (`Season {Season:00}`), episode file (`S{Season:00}E{Episode:00}`), multi-episode (`S01E01-E02`), daily (`YYYY-MM-DD`), anime absolute numbering, and specials (`Season 00`).
- **Cross-Platform Character Sanitization:** Safe handling of illegal SMB/Windows/Linux characters (`:`, `?`, `*`, `/`, etc.) with configurable colon replacement.
- **Preview & Bulk Organize:** Dry-run preview and bulk rename/move for existing library files when templates change.

### 4. File Handling, Hardlinks & MediaInfo Inspection
- **Hardlinks & Atomic Moves First:** Default to hardlinking torrents (zero duplicate disk space while seeding on Unraid/Linux `/data` mounts) with automatic fallback to copy+delete across filesystems.
- **`ffprobe` / MediaInfo Verification:** Inspect actual imported media files for real resolution, video codec (HEVC/AV1/x264), HDR/Dolby Vision, audio codec/channels, and embedded subtitles rather than trusting release titles.
- **Import Hygiene:** Ignore samples/extras, optionally import sidecar subtitles (`.srt`/`.ass`), optional Recycling Bin path on upgrades/deletions, and optional file permission (`chmod`/ownership) enforcement.

### 5. Release Parsing, Quality Profiles & Custom Formats
- **Release Parser:** Resolution, source (`REMUX`, `BluRay`, `WEB-DL`, `WEBRip`, `HDTV`), codec, HDR/DV, audio, release group, `PROPER`/`REPACK`, editions (`Director's Cut`, `Extended`, `IMAX`), season packs, multi-episode, and scene/XEM numbering hooks.
- **Quality Definitions & Profiles:** Unified size limits (MB/min), allowed qualities, and upgrade cutoffs (shareable across Movies & TV or specialized).
- **Custom Formats, Scoring & Community Profile Sync (TRaSH Guides + Profilarr):**
  - Regex/condition-based Custom Format scoring rules (positive/negative scores, minimum score, upgrade-until-score).
  - **Native Profilarr Integration:** First-class support for syncing **Profilarr / Dictionarry Git-backed YAML databases** (Quality Profiles, Custom Formats, Regex patterns, versioned updates, and merge/conflict handling) directly inside Marquee—no external Profilarr container required.
  - **Native TRaSH Guides Sync:** One-click import/sync of TRaSH Guides JSON profiles & Custom Formats—no external Recyclarr/Configarr container required.
- **Delay Profiles:** Prefer Usenet vs. Torrent and configurable wait windows before grabbing lower-priority releases.

### 6. Download Clients, Queue & Failed Download Handling
- **First-Class Clients:** qBittorrent, SABnzbd, NZBGet, Transmission, Deluge — with category/label isolation and Remote Path Mappings for Docker/Unraid setups.
- **Live Queue & Manual Import:** Real-time progress via SSE, ETA, ambiguity warnings, and a clean Manual Import UI when auto-matching isn't 100% certain.
- **Failed Download Handling & Blocklisting:** Detect failed/stalled/corrupt downloads, automatically blocklist the bad release, and trigger a fallback search.

### 7. Search, RSS Sync & Unified Calendar
- **RSS Sync:** Periodic indexer feed polling (primary low-API-load acquisition loop).
- **Interactive & Automatic Search:** Interactive search displays full score breakdown (Quality + Custom Format scores + rejection reasons) with one-click manual override grab; automatic search supports single title, season pack, and missing-items sweeps.
- **Unified Calendar:** Upcoming TV episodes and movie cinema/digital/physical release dates in one view, plus iCal feed export.

### 8. Notifications, Media Server Sync & Ecosystem Compatibility
- **Media Server Sync & Triggers:** Targeted library refresh *and* availability sync for Plex, Jellyfin, and Emby (tracking what is already on the media server, including 1080p vs. 4K availability badges).
- **Notifications & Custom Scripts:** Discord, Pushover, Telegram, Notifiarr, generic Webhooks/Apprise, and custom post-import shell scripts for Grab, Import, Upgrade, and Health alerts.
- **Health Checks Dashboard:** Live checks for unreachable download clients, failing indexers, missing root folders, low disk space, and misconfigured hardlink paths.
- **One-Click Migration Importer:** Point Marquee at existing **Sonarr, Radarr, Prowlarr, and Overseerr/Jellyseerr** instances (URL + API key) to import libraries, root folders, indexers, profiles, and users cleanly.
- **Optional Sonarr/Radarr v3 API Shim:** Compatibility endpoints (`/api/v3/*`) so external tools, Bazarr, Homarr/Homepage widgets, and mobile apps (LunaSea/nzb360) can integrate cleanly.

### 9. Built-In User Requests & Issue Reporting (Eliminating Overseerr / Jellyseerr)
- Native discovery & request flow for non-admin users (Plex, Jellyfin/Emby, OIDC, Forward-Auth, or Local accounts).
- Strictly enforced by the Phase 0 IAM engine: `allowed_profile_ids` (e.g., 1080p vs. 4K), `auto_approve_profile_ids`, sliding-window movie/TV quotas, and optional per-user Plex Watchlist auto-requests.
- Admin/Moderator approval queue with ability to approve, decline (with reason), or adjust target quality profile / root folder before grabbing.
- **Issue Reporting:** Non-admin users can flag media issues (*wrong audio*, *out of sync*, *bad subtitles*, *missing episode*) on any title → creates an Admin/Moderator ticket with one-click re-search/re-download.
- Request & issue status notifications back to the user (Available, Approved, Declined, Issue Resolved).

### 10. Import Lists & Automated Discovery
- Scheduled sync from **Trakt**, **IMDb**, **MDBList**, **TMDB Lists**, **Plex Watchlists**, and custom JSON/RSS lists.
- Configurable per-list Version Target / Quality Profile, Root Folder, monitoring preset, tags, and exclusion list (so deleted/rejected titles aren't re-added on the next sync).

