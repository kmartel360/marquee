pub mod cdh;
pub mod config;
pub mod delay;
pub mod hygiene;
pub mod rss;
pub mod sweep;

use std::collections::HashSet;

use chrono::{DateTime, Utc};

use crate::db::entities::{download_blocklist, episodes, media_items};

/// Multi-key blocklist index supporting exact title, punctuation-normalized title,
/// external download/GUID IDs, and torrent infohashes (40-hex / 32-base32 / magnet `btih:`).
#[derive(Debug, Default, Clone)]
pub struct BlocklistIndex {
    exact_titles: HashSet<String>,
    normalized_titles: HashSet<String>,
    ids_and_hashes: HashSet<String>,
}

impl BlocklistIndex {
    pub fn from_models<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = download_blocklist::Model>,
    {
        let mut idx = Self::default();
        for row in rows {
            let trimmed = row.release_title.trim().to_ascii_lowercase();
            if !trimmed.is_empty() {
                idx.exact_titles.insert(trimmed);
                let norm = normalize_blocklist_title(&row.release_title);
                if !norm.is_empty() {
                    idx.normalized_titles.insert(norm);
                }
            }
            if let Some(dl_id) = row.download_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                idx.ids_and_hashes.insert(dl_id.to_ascii_lowercase());
                if let Some(hash) = extract_infohash(dl_id) {
                    idx.ids_and_hashes.insert(hash);
                }
            }
        }
        idx
    }

    pub fn is_blocked(
        &self,
        title: &str,
        guid: Option<&str>,
        download_url: Option<&str>,
    ) -> bool {
        let lower = title.trim().to_ascii_lowercase();
        if !lower.is_empty() && self.exact_titles.contains(&lower) {
            return true;
        }
        let norm = normalize_blocklist_title(title);
        if !norm.is_empty() && self.normalized_titles.contains(&norm) {
            return true;
        }
        for candidate in [guid, download_url].into_iter().flatten() {
            let clean = candidate.trim();
            if clean.is_empty() {
                continue;
            }
            if self.ids_and_hashes.contains(&clean.to_ascii_lowercase()) {
                return true;
            }
            if let Some(hash) = extract_infohash(clean)
                && self.ids_and_hashes.contains(&hash)
            {
                return true;
            }
        }
        false
    }
}

/// Strip punctuation/separators and collapse whitespace so minor title reformatting
/// (e.g. dots vs spaces or brackets) still matches a blocklisted release.
pub fn normalize_blocklist_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

/// Extract a lowercase torrent infohash (40-char hex or 32-char base32) from a magnet URI,
/// tracker GUID/URL, or bare download client hash.
pub fn extract_infohash(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    if let Some(idx) = lower.find("urn:btih:") {
        let after = &lower[idx + 9..];
        let token: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if (token.len() == 40 && token.chars().all(|c| c.is_ascii_hexdigit()))
            || (token.len() == 32
                && token
                    .chars()
                    .all(|c| matches!(c, 'a'..='z' | '2'..='7')))
        {
            return Some(token);
        }
    }
    // Check standalone 40-char hex segments separated by non-hex characters
    for seg in lower.split(|c: char| !c.is_ascii_hexdigit()) {
        if seg.len() == 40 {
            return Some(seg.to_string());
        }
    }
    None
}

/// Sonarr-style `FullSeasonSpecification`: returns `true` only when a season has at least one
/// episode and every episode in that season has aired (preventing premature incomplete season-pack grabs).
pub fn full_season_is_aired(
    item: &media_items::Model,
    season_episodes: &[&episodes::Model],
    broadcast_pre_air_guard_enabled: bool,
    now: DateTime<Utc>,
    today: &str,
) -> bool {
    if season_episodes.is_empty() {
        return false;
    }
    let show_ended = item.status.eq_ignore_ascii_case("ended");
    season_episodes.iter().all(|ep| {
        if let Some(ts) = ep.air_timestamp {
            let air_ts = ts.with_timezone(&Utc);
            if air_ts <= now {
                return true;
            }
            if broadcast_pre_air_guard_enabled && item.broadcast_type.as_deref() != Some("streaming")
            {
                return false;
            }
            if let Some(air_date) = ep.air_date.as_deref().filter(|s| !s.is_empty()) {
                return air_date <= today;
            }
            return air_ts.date_naive() <= now.date_naive();
        }
        if let Some(air_date) = ep.air_date.as_deref().filter(|s| !s.is_empty()) {
            return air_date <= today;
        }
        show_ended
    })
}

/// Evaluate whether a movie satisfies its effective `minimum_availability` threshold.
/// Precedence: per-target `minimum_availability` override -> `media_item.minimum_availability`.
pub fn movie_is_available(
    item: &media_items::Model,
    target_override: Option<&str>,
    today: &str,
) -> bool {
    let effective = target_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(item.minimum_availability.as_str());

    match effective {
        "announced" => true,
        "in_cinemas" => {
            item.status.eq_ignore_ascii_case("released")
                || item
                    .in_cinemas_date
                    .as_deref()
                    .is_some_and(|d| !d.is_empty() && d <= today)
        }
        _ => {
            if item.status.eq_ignore_ascii_case("released") {
                return true;
            }
            if let Some(d) = item
                .digital_release_date
                .as_deref()
                .filter(|s| !s.is_empty())
            {
                return d <= today;
            }
            if let Some(p) = item
                .physical_release_date
                .as_deref()
                .filter(|s| !s.is_empty())
            {
                return p <= today;
            }
            false
        }
    }
}

/// Evaluate whether a TV/anime episode is eligible for active missing-episode sweeping.
/// - Episodes with `air_timestamp <= now` are always eligible.
/// - Broadcast episodes (`broadcast_type == Some("broadcast")`) with a future `air_timestamp`
///   are blocked while `broadcast_pre_air_guard_enabled` is true.
/// - Streaming drops (`broadcast_type == Some("streaming")`) and broadcast episodes when
///   `broadcast_pre_air_guard_enabled` is false are eligible on their air date (`air_date <= today`
///   or `air_timestamp.date_naive() <= now.date_naive()`), without prematurely sweeping episodes
///   scheduled for future dates.
pub fn episode_is_sweep_eligible(
    item: &media_items::Model,
    ep: &episodes::Model,
    broadcast_pre_air_guard_enabled: bool,
    now: DateTime<Utc>,
    today: &str,
) -> bool {
    if let Some(ts) = ep.air_timestamp {
        let air_ts = ts.with_timezone(&Utc);
        if air_ts <= now {
            return true;
        }
        if broadcast_pre_air_guard_enabled && item.broadcast_type.as_deref() == Some("broadcast") {
            return false;
        }
        if let Some(air_date) = ep.air_date.as_deref().filter(|s| !s.is_empty()) {
            return air_date <= today;
        }
        return air_ts.date_naive() <= now.date_naive();
    }

    ep.air_date
        .as_deref()
        .is_some_and(|d| !d.is_empty() && d <= today)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn sample_movie(
        status: &str,
        min_avail: &str,
        in_cinemas: Option<&str>,
        digital: Option<&str>,
    ) -> media_items::Model {
        let now = Utc::now().fixed_offset();
        media_items::Model {
            id: "m1".to_string(),
            media_type: "movies".to_string(),
            tmdb_id: None,
            tvdb_id: None,
            imdb_id: None,
            title: "Test Movie".to_string(),
            sort_title: "test movie".to_string(),
            year: Some(2026),
            overview: None,
            status: status.to_string(),
            poster_url: None,
            backdrop_url: None,
            runtime_mins: Some(120),
            genres: None,
            content_rating: None,
            original_language: None,
            in_cinemas_date: in_cinemas.map(str::to_string),
            digital_release_date: digital.map(str::to_string),
            physical_release_date: None,
            minimum_availability: min_avail.to_string(),
            collection_tmdb_id: None,
            collection_name: None,
            series_type: "standard".to_string(),
            use_season_folders: true,
            broadcast_type: None,
            network_name: None,
            tvmaze_id: None,
            anilist_id: None,
            anidb_id: None,
            mal_id: None,
            episode_ordering: "tmdb_aired".to_string(),
            tmdb_episode_group_id: None,
            aliases_json: "[]".to_string(),
            tags_json: "[]".to_string(),
            last_metadata_sync_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn target_override_takes_precedence_over_item_minimum_availability() {
        let in_theaters_only = sample_movie(
            "in_production",
            "released",
            Some("2026-10-01"),
            Some("2026-12-20"),
        );
        // Item default is "released", digital date is in the future -> unavailable without override
        assert!(!movie_is_available(&in_theaters_only, None, "2026-12-06"));
        // Target override loosens to "in_cinemas" -> available
        assert!(movie_is_available(
            &in_theaters_only,
            Some("in_cinemas"),
            "2026-12-06"
        ));
        // Target override loosens to "announced" -> available
        assert!(movie_is_available(
            &in_theaters_only,
            Some("announced"),
            "2026-12-06"
        ));

        let announced_item = sample_movie("planned", "announced", None, None);
        // Item default is "announced" -> available without override
        assert!(movie_is_available(&announced_item, None, "2026-12-06"));
        // Target override tightens to "released" -> unavailable
        assert!(!movie_is_available(
            &announced_item,
            Some("released"),
            "2026-12-06"
        ));
    }

    fn sample_episode(
        air_date: Option<&str>,
        air_timestamp: Option<DateTime<Utc>>,
    ) -> episodes::Model {
        episodes::Model {
            id: "ep1".to_string(),
            media_item_id: "tv1".to_string(),
            season_id: "s1".to_string(),
            season_number: 1,
            episode_number: 1,
            absolute_number: None,
            scene_season_number: None,
            scene_episode_number: None,
            scene_absolute_number: None,
            title: Some("Pilot".to_string()),
            overview: None,
            air_date: air_date.map(str::to_string),
            air_timestamp: air_timestamp.map(|dt| dt.fixed_offset()),
            runtime_mins: Some(45),
        }
    }

    #[test]
    fn sweep_eligibility_respects_broadcast_pre_air_guard_and_streaming_type() {
        let now = DateTime::parse_from_rfc3339("2026-12-06T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let today = "2026-12-06";
        let later_today = DateTime::parse_from_rfc3339("2026-12-06T20:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let next_week = DateTime::parse_from_rfc3339("2026-12-13T20:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let mut broadcast_show = sample_movie("returning", "released", None, None);
        broadcast_show.media_type = "tv".to_string();
        broadcast_show.broadcast_type = Some("broadcast".to_string());

        let mut streaming_show = broadcast_show.clone();
        streaming_show.broadcast_type = Some("streaming".to_string());

        let ep_later_today = sample_episode(Some("2026-12-06"), Some(later_today));
        let ep_next_week = sample_episode(Some("2026-12-13"), Some(next_week));

        // Broadcast with guard enabled -> blocked before airstamp
        assert!(!episode_is_sweep_eligible(
            &broadcast_show,
            &ep_later_today,
            true,
            now,
            today
        ));
        // Broadcast with guard disabled -> allowed on air date
        assert!(episode_is_sweep_eligible(
            &broadcast_show,
            &ep_later_today,
            false,
            now,
            today
        ));
        // Streaming drop with guard enabled -> allowed on air date
        assert!(episode_is_sweep_eligible(
            &streaming_show,
            &ep_later_today,
            true,
            now,
            today
        ));
        // Future air date -> still blocked for both streaming and disabled guard
        assert!(!episode_is_sweep_eligible(
            &streaming_show,
            &ep_next_week,
            true,
            now,
            today
        ));
        assert!(!episode_is_sweep_eligible(
            &broadcast_show,
            &ep_next_week,
            false,
            now,
            today
        ));
    }

    #[test]
    fn blocklist_index_matches_normalized_titles_guids_and_infohashes() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let row = download_blocklist::Model {
            id: "bl-1".to_string(),
            media_item_id: Some("m1".to_string()),
            indexer_name: Some("Tracker".to_string()),
            protocol: "torznab".to_string(),
            release_title: "Dune.Part.Two.2024.1080p.WEB-DL-BADGRP".to_string(),
            download_id: Some(hash.to_uppercase()),
            reason: "Download failed".to_string(),
            created_at: Utc::now().fixed_offset(),
        };
        let idx = BlocklistIndex::from_models([row]);

        // Exact match
        assert!(idx.is_blocked("Dune.Part.Two.2024.1080p.WEB-DL-BADGRP", None, None));
        // Punctuation/separator variation
        assert!(idx.is_blocked("Dune Part Two 2024 1080p WEB DL BADGRP", None, None));
        // Different title, same magnet infohash
        let magnet = format!("magnet:?xt=urn:btih:{hash}&dn=Repackaged.Title");
        assert!(idx.is_blocked("Completely.Different.Title.1080p", None, Some(&magnet)));
        // Different title, same GUID containing infohash
        let guid = format!("https://tracker.example/torrent/{hash}");
        assert!(idx.is_blocked("Another.Title.1080p", Some(&guid), None));
        // Unrelated release passes
        assert!(!idx.is_blocked(
            "Dune.Part.Two.2024.1080p.BluRay-GOODGRP",
            Some("https://tracker.example/torrent/99999"),
            None
        ));
    }

    #[test]
    fn full_season_is_aired_requires_every_episode_in_season_to_have_aired() {
        let now = DateTime::parse_from_rfc3339("2026-12-06T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let today = "2026-12-06";
        let past = DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let future = DateTime::parse_from_rfc3339("2026-12-20T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let mut show = sample_movie("returning", "released", None, None);
        show.media_type = "tv".to_string();
        show.broadcast_type = Some("broadcast".to_string());
        let ep1 = sample_episode(Some("2026-12-01"), Some(past));
        let ep2 = sample_episode(Some("2026-12-20"), Some(future));

        assert!(!full_season_is_aired(&show, &[], true, now, today));
        assert!(!full_season_is_aired(&show, &[&ep1, &ep2], true, now, today));
        assert!(full_season_is_aired(&show, &[&ep1], true, now, today));
    }
}
