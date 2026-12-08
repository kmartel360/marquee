# Marquee — Future Features & Backlog

This document tracks scoped feature ideas and architectural notes that are intentionally parked on the back burner for future implementation.

> **Feature Freeze Notice:** Marquee is currently in a **feature freeze** for QA and stabilization (see [`FEATURE_FREEZE_QA.md`](./FEATURE_FREEZE_QA.md)). No items from this backlog should be started until the freeze exit criteria are met.

---

## 1. Media-Folder Metadata Export (`.nfo` Files & Local Artwork)

**Status:** Back burner (researched, not yet implemented)  
**Area:** Library & Media Management (`src/library/`, Settings → Media Management)

### Goal
Provide an opt-in metadata exporter (similar to Radarr/Sonarr's Kodi/Emby/Jellyfin metadata consumer) that writes `.nfo` XML files and downloads artwork directly into media folders for users whose media servers (Jellyfin, Emby, Kodi, Infuse, or Plex with "Use local assets") consume local metadata.

### Proposed Settings (Opt-In, Disabled by Default)
Under **Settings → Media Management → Metadata Export**:
- **Enable Kodi / Jellyfin / Emby Metadata** (master toggle, off by default)
- Individual asset toggles:
  - Movie / Series `.nfo` (`movie.nfo`, `tvshow.nfo`)
  - Episode `.nfo` (`<episode-stem>.nfo`)
  - Movie / Series Artwork (`poster.jpg`, `fanart.jpg`)
  - Season Posters (`season01-poster.jpg`, `season-specials-poster.jpg`)
  - Episode Thumbnails (`<episode-stem>-thumb.jpg`)
- **Overwrite Policy:**
  - Never overwrite existing images by default (protects user-customized posters from ThePosterDB / Kometa).
  - Optional toggle to overwrite/refresh `.nfo` files when metadata is refreshed.

### Expected File Formats
- **Movies (`<movie>` XML):** `<title>`, `<originaltitle>`, `<sorttitle>`, `<year>`, `<premiered>`, `<plot>`, `<runtime>`, `<mpaa>`, `<genre>`, `<set><name>...</name></set>`, `<uniqueid type="tmdb" default="true">`, `<uniqueid type="imdb">`, plus optional `<fileinfo><streamdetails>` from `ffprobe`.
- **TV Series (`<tvshow>` XML):** `<title>`, `<year>`, `<plot>`, `<status>`, `<studio>` (network), `<mpaa>`, `<genre>`, `<uniqueid type="tmdb">`, `<uniqueid type="tvdb">`, `<uniqueid type="imdb">`.
- **Episodes (`<episodedetails>` XML):** `<title>`, `<season>`, `<episode>`, `<aired>`, `<plot>`, `<runtime>`, `<uniqueid>`, plus optional `<fileinfo>`.
- **Plex note:** Plex ignores `.nfo` files by default (preferring `{tmdb-<id>}` folder tags), but honors local `poster.jpg`, `fanart.jpg`/`backdrop.jpg`, and `seasonXX.jpg` when "Use local assets" is enabled.

### Marquee-Specific Design Considerations
1. **Multi-version movies in the same folder:**
   - Share folder-level assets (`poster.jpg`, `fanart.jpg`, `movie.nfo`) once per folder.
   - If per-file `<fileinfo>` or `<edition>` is later desired, support optional `<video-stem>.nfo` alongside each version file.
2. **Multi-root-folder libraries:**
   - Write metadata/artwork to each `version_targets.folder_path` that **already exists on disk**; never create empty directories for unimported/missing targets.
3. **Organize / Rename awareness:**
   - Extend `src/library/importer.rs` so folder-level assets (`poster.jpg`, `fanart.jpg`, `movie.nfo`, `tvshow.nfo`, `season*-poster.jpg`) move along with the movie/series folder when Organize renames a directory.
4. **DB / TMDB additions needed for full TV artwork:**
   - `media_items` already stores `poster_url` and `backdrop_url`.
   - `seasons` and `episodes` will need `poster_url` / `still_url` columns (via a dual-DB SQLite + PostgreSQL migration) populated during TMDB sync in `src/library/tmdb.rs`.
5. **Triggers:**
   - Automatic on post-download import and metadata refresh.
   - On-demand **Write Metadata** action (per-item and library-wide).

---

## 2. Local UI Artwork Cache (`/config/cache/images`)

**Status:** Back burner (separate from media-folder export)  
**Area:** Backend / UI performance

### Goal
Cache TMDB posters, backdrops, and episode stills locally under `/config/cache/images` and serve them through Marquee so the UI loads instantaneously, works offline/LAN-only, and avoids repeated requests to TMDB's image CDN.

### Notes
- Keep this decoupled from Media-Folder Metadata Export so users get fast, reliable UI artwork without cluttering their media directories.
- Include bounded disk cache cleanup / eviction and `Cache-Control` headers.

---

## 3. First-Class Anime Support — Remaining Post-Freeze Enhancements

**Status:** Core foundation **implemented**; remaining polish parked post-freeze  
**Area:** Parser (`src/library/parser.rs`), Metadata (`src/library/`), CDH/Importer (`src/automation/cdh.rs`, `src/library/importer.rs`), Series UI (`ui/src/`)

### Already Implemented (in `main`)
- **Cross-ID & Mapping Foundation (`m20260120_000001_anime_foundation`, `src/library/anime.rs`, `anime_mapping_sync`):** AniList GraphQL client, ETag-cached `Fribb/anime-lists` sync into `anime_id_mappings`, TheXEM scene-number mapping, TMDB Episode Groups, and optional TVDB v4 User-Supported PIN (`src/library/tvdb.rs`).
- **Fansub Parser & Extras Filtering (`src/library/parser.rs`):** Leading `[Group]`, batch ranges (`absolute_episode_end`, `is_batch`), release versions (`v2`/`v3`), 8-char hex `crc32`, Dual Audio / 10-bit detection, and `NCOP`/`NCED`/anime extra filtering.
- **Anime Quality, SeaDex & Search (`src/quality/seadex.rs`, `src/quality/simple.rs`, `src/indexers/`):** Curated anime Simple Lifecycle presets (auto-seeded on anime library creation), native SeaDex release badges & scoring, AnimeTosho & Nyaa.si presets, dual-format anime search, and `tests/integration/anime_foundation.rs`.

### Remaining Enhancements (Post-Freeze Backlog)
The original deep-dive notes below remain as reference for optional follow-on enhancements after the current feature freeze:
- Swapping/augmenting the regex fansub parser with pure-Rust `anitomy-ng` for exotic hyphenated/fractional (`13.5`) fansub titles.
- User-editable custom scene-mapping overrides & per-season offset (`+N`) drawer in `MediaDetailView.vue`.
- Interactive **"Preview Remap"** flow before switching `metadata_provider` or `episode_order` on an existing series with files on disk.
- Recursive multi-season batch pack CDH import with partial-match isolation for ambiguous OVAs.

<details>
<summary>Original Pre-Implementation Research Notes</summary>

### Goal
Deliver end-to-end, reliable anime automation across Marquee without brittle hacks or AniDB IP-ban risks. Unlike Western TV (one canonical title, `SxxExx` numbering, ID-based indexer search), anime requires Marquee to translate cleanly between:
1. **Release groups & indexers** (Romaji titles, `[Group] Title - 12v2 [1080p][CRC32].mkv`, absolute numbering `01`–`1100+`, batch ranges `01-24`, decimal recaps `13.5`, text-only Nyaa search in category `5070`).
2. **Metadata databases** (**TheTVDB v4** with Aired/DVD/Absolute ordering, **TMDB** + Episode Groups, and **AniDB/MAL/AniList** IDs via community crosswalks).
3. **Media servers** (Plex/Jellyfin libraries that may be pinned to TVDB or TMDB ordering).

### What Marquee Already Has (Existing Scaffolding)
- `media_items` (`src/db/entities/media_items.rs`) already has `tvdb_id: Option<i32>` and `series_type: String`.
- `episodes` (`src/db/entities/episodes.rs`) already has `absolute_number: Option<i32>`.
- `ParsedRelease` (`src/library/parser.rs`) already has `absolute_episode: Option<i32>`, leading `[Group]` extraction in `extract_release_group()`, and `"Dual Audio"` / `"Multi"` / `"Japanese"` tokens in `extract_languages()`.
- `src/library/naming.rs` already has `anime_episode`, `{Absolute:000}`, and `{tvdb-{TvdbId}}`.

### Critical External Provider Realities & Constraints
1. **TheTVDB API v4 (`https://api4.thetvdb.com/v4`):**
   - **Licensing / Auth:** TVDB v4 no longer issues free personal API keys to end-users. Self-hosted open-source apps must use either a negotiated project key or TVDB's **User-Supported Model** (project key + end-user's ~\$12/yr Subscriber PIN passed to `POST /v4/login` → 30-day Bearer JWT).
   - **Design:** Support `metadata.tvdb.api_key` and optional `metadata.tvdb.user_pin` (both encrypted at rest via `src/crypto.rs` / `src/db/settings_store.rs`), cache the JWT in memory with proactive refresh, and use `GET /v4/updates?since=<ts>&type=series` for incremental sync instead of hammering live endpoints.
   - **Free fallback:** Also support **TMDB Episode Groups** (`GET /tv/{id}/episode_groups`) so users without a TVDB subscription PIN still have alternative anime orderings.
2. **AniDB (Use Indirectly — Avoid Live Scraping & ED2K/UDP Hashing):**
   - AniDB requires mandatory client registration (`client` + `clientver`), enforces ≥2s request spacing on HTTP API and a strict 24–36h cooldown on `anime-titles.xml.gz`, and issues automatic 24h+ IP bans that escalate on retry.
   - **Do NOT implement live per-request AniDB scraping or ED2K/UDP file hashing in core.** Instead, consume community crosswalks (`Fribb/anime-lists` + `TheXEM`) which provide cross-IDs, Romaji aliases, and scene episode maps with zero ban risk.
3. **Community Mapping Datasets (Free, Zero-Key):**
   - **`Fribb/anime-lists` (`anime-list-full.json`):** Daily-updated GitHub JSON crosswalk linking `tmdb_id ↔ tvdb_id ↔ anidb_id ↔ mal_id ↔ anilist_id ↔ kitsu_id` (fetch with `ETag` / `If-None-Match`).
   - **`TheXEM` (`https://thexem.info`):** Community Scene ↔ TVDB ↔ AniDB translation API:
     - `GET /map/allNames?origin=tvdb&seasonNumbers=True` — bulk Romaji & season-scoped scene aliases.
     - `GET /map/havemap?origin=tvdb` — lightweight list of TVDB IDs that have episode remappings.
     - `GET /map/all?id=<tvdb_id>&origin=tvdb` — fetched *only* for anime series actually in the user's library whose `tvdb_id` is in `havemap`.

---

### Database Schema Additions (Dual-DB: SQLite & PostgreSQL)
Add a single SeaORM migration (strictly compatible with both SQLite and PostgreSQL):
1. **`media_items` columns:**
   - `metadata_provider: String` (default `"tmdb"`; values: `"tmdb"` | `"tvdb"` — locked per series once synced; changeable only via an explicit preview/remap flow).
   - `episode_order: String` (default `"aired"`; values: `"aired"` | `"dvd"` | `"absolute"` | `"tmdb_group:<id>"`).
   - `anidb_id: Option<i32>`, `anilist_id: Option<i32>`, `mal_id: Option<i32>`.
2. **`episodes` columns:**
   - `scene_season_number: Option<i32>`, `scene_episode_number: Option<i32>`, `scene_absolute_number: Option<i32>` (computed active scene numbers for fast search & UI "Scene" badges).
   - `episode_number_display: Option<String>` (optional display label for decimal/special episodes like `"13.5"` without breaking integer sorting).
3. **`media_aliases` table:**
   - `id`, `media_item_id` (FK cascade), `title`, `normalized_title` (indexed), `language` (`en` | `ja-Latn` | `ja`), `season_number: Option<i32>` (critical for sequels with distinct titles, e.g. *Attack on Titan: The Final Season* → Season 4), `source` (`tmdb` | `tvdb` | `xem` | `user`).
4. **`episode_scene_mappings` table:**
   - `id`, `media_item_id` (FK cascade), `source` (`xem` | `user`), `scene_season: Option<i32>`, `scene_episode: Option<i32>`, `scene_absolute: Option<i32>`, `target_season: i32`, `target_episode: i32`, `target_absolute: Option<i32>`.
   - Precedence rule: `source = "user"` rows (including UI-generated per-season offsets like `+12`) **always override** `xem`.
5. **`anime_crosswalk` table (global cache from Fribb):**
   - `anidb_id`, `tvdb_id`, `tmdb_id`, `imdb_id`, `mal_id`, `anilist_id`, `media_type` (indexed on `tmdb_id`, `tvdb_id`, `anidb_id`).

---

### Backend Architecture & Exact Code Touchpoints

#### 1. Pure-Rust Filename Parser (`src/library/parser.rs`)
- **Known bugs in current `parser.rs` for anime:**
  - `extract_anime_episode()` splits on `" - "` and reads `parts[1]`, which fails on hyphenated titles like `[SubsPlease] 86 - Eighty Six - 12v2 (1080p) [BAD7A16A].mkv`.
  - `extract_year()` matches any 4-digit token in `1920..=2035`, which can misfire on numeric CRC32 hashes or episode ranges.
  - `extract_languages()` defaults to `["English"]` when no language tag is present, which is wrong for Japanese-audio subbed anime releases.
  - `is_video_file()` only excludes `sample` and `trailer`, not anime extras.
- **Implementation:**
  - Add pure-Rust crate **`anitomy-ng`** (`#![forbid(unsafe_code)]`, zero C++ toolchain, zero OpenSSL — preserves Marquee's single-binary cross-compile invariant).
  - Invoke `anitomy-ng` when `series_type == "anime"`, when a release starts with `[Group]`, or when standard `SxxExx`/`NxNN` parsing finds no episode.
  - Extend `ParsedRelease` with:
    - `absolute_episode_end: Option<i32>` (batch ranges `01-12`, `01~24`)
    - `fractional_episode: Option<String>` (`13.5`, `18.5`)
    - `release_version: Option<u8>` (`05v2` → `Some(2)`)
    - `is_batch: bool` (`Batch`, `Complete`, `01-24`, `S01-S03`)
    - `crc32: Option<String>` (stripped so 8-char hex hashes never pollute episode/year/resolution parsing)
    - `is_anime_extra: bool` (`NCOP`, `NCED`, `OP01`, `ED01`, `PV`, `CM`, `Menu`, `Credits`, `Teaser`, `Creditless`)
  - Keep `extract_languages()` context-aware for anime (don't blindly default sub-only anime to `"English"` audio; respect `Dual Audio` / `Multi` / `DUB` / `Sub` cues).

#### 2. TVDB v4 Client & Metadata Router (`src/library/tvdb.rs`, `src/library/tmdb.rs`)
- Implement `src/library/tvdb.rs` using Marquee's shared `HttpClientFactory` (`rustls`-only):
  - `POST /v4/login`, `GET /v4/search?query=...&type=series`, `GET /v4/series/{id}/extended`, `GET /v4/series/{id}/episodes/{season_type}?page=N`, `GET /v4/updates?since=<ts>&type=series`.
  - Populate `episodes.absolute_number` from TVDB's `absoluteNumber` field and populate `media_aliases` from TVDB aliases + TMDB `/alternative_titles`.
- Add a unified `CanonicalSeriesDetails` / `CanonicalEpisode` mapping layer so library sync works identically whether a series uses `tmdb` or `tvdb`.
- Add a **"Preview Remap"** flow before switching `metadata_provider` or `episode_order` on an existing series so `media_files` on disk are never silently orphaned or scrambled.

#### 3. Community Mapping Sync Task (`src/library/anime_mappings.rs`, `src/tasks.rs`)
- Register a daily background task `anime_mapping_sync` in `src/tasks.rs` (plus a manual "Sync Now" API endpoint):
  1. Fetch `Fribb/anime-lists` (`ETag`-cached) → upsert `anime_crosswalk` → backfill missing `tvdb_id` / `anidb_id` / `mal_id` / `anilist_id` on existing `media_items`.
  2. Fetch TheXEM `/map/allNames` & `/map/havemap` → update `media_aliases` and per-library `episode_scene_mappings` + `episodes.scene_*`.

#### 4. Indexer Search & RSS Sync (`src/indexers/search.rs`, `src/automation/rss.rs`)
- **Category `5070`:** For `series_type == "anime"`, query Torznab/Newznab category `5070` (Anime) on indexers supporting it (Nyaa, AnimeTosho, private anime trackers).
- **Multi-Alias & Absolute Query Plan (`src/indexers/search.rs`):** Because Nyaa ignores `tvdbid`/`tmdbid` and only accepts text `q=`, build a deduplicated, rate-limit-safe query plan (capped at ~3–4 queries per episode search):
  1. Preferred Romaji/XEM alias (or season-scoped alias) + scene absolute number (`01`/`001`) or scene `SxxExx`.
  2. Primary English title + `SxxExx` / absolute number.
  3. For season/batch searches: `<Alias> Batch`, `<Alias> 01-<N>`, and `<Alias> S01` / `Season 1`.
- **O(1) Alias-Indexed RSS Sync (`src/automation/rss.rs`):** Update `match_release_to_media_item()` and `normalize_match_title()` to build an in-memory `HashMap<normalized_alias, Vec<MediaItemId>>` at the start of `run_rss_sync()`, resolve parsed `(season, episode, absolute)` through `episode_scene_mappings`, and support anime release matching seamlessly via RSS (critical because Nyaa rate-limits active search).

#### 5. Quality Scoring & TRaSH Anime Parity (`src/quality/scorer.rs`, `src/quality/sync.rs`)
- **Version Upgrades:** Treat `parsed.release_version` (`v2 > v1`, `v3 > v2`, `v4 > v3`) in `is_upgrade()` / `UpgradeDecision` identically to `PROPER`/`REPACK`.
- **Batch Size Normalization:** In `score_release()`, when `parsed.is_batch` is true (e.g. `01-12` or a season pack covering `N` episodes), divide `size_bytes` by `N` before evaluating `min_mb_per_min` / `max_mb_per_min` so 15–50 GB Blu-ray batches aren't falsely rejected as oversized single episodes.
- **TRaSH Anime Presets (`src/quality/sync.rs`):** Expose TRaSH Guides' Anime Custom Formats and profiles (`Anime BD Tier 01–08`, `Anime Web Tier 01–06`, `Anime Dual Audio`, `Uncensored`, `v0`/`v2`/`v3`/`v4`, `10bit`, `LQ`) in the profile catalog.

#### 6. Completed Download Handling & Multi-Season Batches (`src/automation/cdh.rs`, `src/library/importer.rs`)
- **Extras Filtering:** In `discover_video_files()` and `build_import_plan()` (`src/automation/cdh.rs`), skip files where `parsed.is_anime_extra == true` or whose relative path contains `Extras/`, `Bonus/`, `NCOP/`, `NCED/`, `PV/`, `CM/`, `Menus/`, `Scans/`, `CDs/`, `OST/`. Log skipped extras in `activity_history` instead of stalling the download in `needs_manual`.
- **Multi-Season Batch Import:** Resolve each video file in a batch directory independently via `anitomy-ng` + `episode_scene_mappings` + parent subfolder hints (`Season 2/`, `Specials/`) so a single multi-season pack imports cleanly across multiple season folders in one pass.
- **Partial / Unmatched Safety:** Import all matched main episodes cleanly while surfacing only truly ambiguous video files (e.g. unmapped OVAs or `13.5` recaps) in Manual Import rather than failing the whole batch.

#### 7. Naming & UI (`src/library/naming.rs`, `ui/src/`)
- **Naming tokens:** Add `{anidb-{AnidbId}}` and `{Release Version}` (`v2`) alongside existing `{Absolute:000}` and `{tvdb-{TvdbId}}`; ship a TRaSH-aligned default `anime_episode` template.
- **Settings → Metadata Providers (`ui/src/views/settings/MetadataProvidersSettings.vue`):** Add **TheTVDB v4** card (API Key, optional Subscriber PIN, Test Connection, JWT status) and **Anime Mappings** card (Fribb + TheXEM sync status, mapped count, Sync Now button).
- **Add Media & Series Detail (`AddMediaModal.vue`, `MediaDetailView.vue`):** Expose `Series Type` (`Standard` | `Daily` | `Anime`), `Metadata Provider` (`TMDB` | `TVDB`), `Episode Ordering` (`Aired` | `DVD` | `Absolute` | `TMDB Group`), a **Media Server Ordering Hint** badge, and a **Scene Mappings & Aliases** drawer with "+ Add Custom Alias" and "Set Season Offset (`+N`)" controls.

---

### Phased Rollout & Required Test Fixtures
1. **Phase 1 — Parser, Extras & Scoring:** Integrate `anitomy-ng`, extend `ParsedRelease`, add extras filtering, `v2 > v1` upgrades, batch `MB/min` division, and TRaSH Anime CF presets.
2. **Phase 2 — Crosswalk, TheXEM & Manual Overrides:** DB migration, `anime_mapping_sync` task (Fribb + TheXEM), and API/UI for aliases & per-season offsets.
3. **Phase 3 — TVDB v4 Provider & Ordering:** `src/library/tvdb.rs`, TMDB Episode Groups, Settings UI, and safe "Preview Remap" provider/ordering switcher.
4. **Phase 4 — Anime Search, RSS & Batch CDH:** Nyaa/Torznab `5070` multi-alias search, O(1) alias-indexed RSS Sync, and recursive multi-season batch import in `cdh.rs`.

**Mandatory Nightmare Test Suite (Unit + Integration with `wiremock`):**
- `[SubsPlease] 86 - Eighty Six - 12v2 (1080p) [BAD7A16A].mkv` (hyphenated numeric title + `v2` + CRC32)
- `[Erai-raws] Mob Psycho 100 II - 05 [1080p][Multiple Subtitle].mkv` (number in title + Roman numeral season)
- `[Judas] Shingeki no Kyojin (Attack on Titan) - S04E29 (Final Chapters Special 1) [1080p][HEVC x265 10bit][Dual-Audio].mkv` (Romaji + English + split-cour/special + Dual Audio)
- `[SubsPlease] One Piece - 1071 (1080p) [12345678].mkv` (4-digit absolute episode + all-digit CRC32)
- `[EMBER] Demon Slayer (Kimetsu no Yaiba) - 01-26 (Batch) [1080p BD 10bit Dual Audio]` + nested `Extras/NCOP1.mkv`, `Extras/NCED1.mkv`, `OVA 13.5.mkv` (multi-file batch + extras skipping + fractional episode)

</details>
