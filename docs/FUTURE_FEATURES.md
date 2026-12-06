# Marquee — Future Features & Backlog

This document tracks scoped feature ideas and architectural notes that are intentionally parked on the back burner for future implementation.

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
