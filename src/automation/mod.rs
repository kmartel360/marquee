pub mod cdh;
pub mod config;
pub mod delay;
pub mod hygiene;
pub mod rss;
pub mod sweep;

use crate::db::entities::media_items;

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
}
