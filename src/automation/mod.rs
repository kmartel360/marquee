pub mod cdh;
pub mod config;
pub mod delay;
pub mod hygiene;
pub mod rss;
pub mod sweep;

use chrono::{DateTime, Utc};

use crate::db::entities::{episodes, media_items};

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
}
