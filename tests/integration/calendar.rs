use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::Utc;
use crate::common::{TestApp, body_json, extract_cookie_pair};
use http_body_util::BodyExt;
use marquee::db::entities::{
    episodes, libraries, media_files, media_items, root_folders, seasons, version_targets,
};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use tower::ServiceExt;
use uuid::Uuid;

async fn setup_admin_cookie(app: &TestApp) -> String {
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .header("X-Requested-With", "Marquee")
                .body(Body::from(
                    json!({
                        "username": "admin",
                        "email": "admin@example.com",
                        "password": "Password123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    extract_cookie_pair(&res)
}

#[tokio::test]
async fn calendar_returns_episodes_movies_and_ical_feed() {
    let app = TestApp::new().await;
    let cookie = setup_admin_cookie(&app).await;
    let now = Utc::now().fixed_offset();

    // Seed a TV library + Movie library
    let tv_lib_id = Uuid::new_v4().to_string();
    let tv_root_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(tv_lib_id.clone()),
        name: Set("TV".to_string()),
        media_type: Set("tv".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_monitor_preset: Set("all".to_string()),
        default_minimum_availability: Set("released".to_string()),
        default_use_season_folders: Set(true),
        monitor_on_scan: Set(true),
        default_tags_json: Set("[]".to_string()),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();
    root_folders::ActiveModel {
        id: Set(tv_root_id.clone()),
        library_id: Set(tv_lib_id.clone()),
        path: Set("/tmp/cal-tv".to_string()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let mov_lib_id = Uuid::new_v4().to_string();
    let mov_root_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(mov_lib_id.clone()),
        name: Set("Movies".to_string()),
        media_type: Set("movies".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_monitor_preset: Set("all".to_string()),
        default_minimum_availability: Set("released".to_string()),
        default_use_season_folders: Set(true),
        monitor_on_scan: Set(true),
        default_tags_json: Set("[]".to_string()),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();
    root_folders::ActiveModel {
        id: Set(mov_root_id.clone()),
        library_id: Set(mov_lib_id.clone()),
        path: Set("/tmp/cal-movies".to_string()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Seed a monitored TV show with a downloaded episode
    let show_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(show_id.clone()),
        media_type: Set("tv".to_string()),
        title: Set("Severance".to_string()),
        sort_title: Set("severance".to_string()),
        year: Set(Some(2022)),
        tmdb_id: Set(Some(95396)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        tvmaze_id: Set(None),
        anilist_id: Set(None),
        anidb_id: Set(None),
        mal_id: Set(None),
        episode_ordering: Set("tmdb_aired".to_string()),
        tmdb_episode_group_id: Set(None),
        aliases_json: Set("[]".to_string()),
        overview: Set(Some("Workplace thriller".to_string())),
        status: Set("continuing".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        genres: Set(None),
        original_language: Set(None),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        last_metadata_sync_at: Set(None),
        runtime_mins: Set(Some(50)),
        content_rating: Set(None),
        minimum_availability: Set("released".to_string()),
        series_type: Set("standard".to_string()),
        use_season_folders: Set(true),
        tags_json: Set("[]".to_string()),
        in_cinemas_date: Set(None),
        digital_release_date: Set(None),
        physical_release_date: Set(None),
        network_name: Set(Some("Apple TV+".to_string())),
        broadcast_type: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let tv_vt_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(tv_vt_id.clone()),
        media_item_id: Set(show_id.clone()),
        library_id: Set(tv_lib_id.clone()),
        root_folder_id: Set(tv_root_id.clone()),
        label: Set("4K".to_string()),
        folder_path: Set("/tmp/cal-tv/Severance".to_string()),
        monitored: Set(true),
        quality_profile_id: Set(None),
        edition: Set(None),
        monitor_preset: Set("all".to_string()),
        minimum_availability: Set(None),
        tags_json: Set("[]".to_string()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let season_id = Uuid::new_v4().to_string();
    seasons::ActiveModel {
        id: Set(season_id.clone()),
        media_item_id: Set(show_id.clone()),
        season_number: Set(2),
        name: Set(Some("Season 2".to_string())),
        overview: Set(None),
        air_date: Set(None),
        poster_url: Set(None),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let ep1_id = Uuid::new_v4().to_string();
    episodes::ActiveModel {
        id: Set(ep1_id.clone()),
        media_item_id: Set(show_id.clone()),
        season_id: Set(season_id.clone()),
        season_number: Set(2),
        episode_number: Set(1),
        absolute_number: Set(None),
        scene_season_number: Set(None),
        scene_episode_number: Set(None),
        scene_absolute_number: Set(None),
        title: Set(Some("Hello, Ms. Cobel".to_string())),
        overview: Set(Some("Mark returns to work.".to_string())),
        air_date: Set(Some("2026-12-10".to_string())),
        air_timestamp: Set(None),
        runtime_mins: Set(Some(50)),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    media_files::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        version_target_id: Set(tv_vt_id.clone()),
        episode_id: Set(Some(ep1_id.clone())),
        relative_path: Set("Severance/Season 02/Severance - S02E01.mkv".to_string()),
        size_bytes: Set(1_000_000),
        resolution: Set(Some("2160p".to_string())),
        video_codec: Set(None),
        hdr_format: Set(None),
        audio_codec: Set(None),
        audio_channels: Set(None),
        release_group: Set(None),
        quality_source: Set(None),
        quality_tier: Set(None),
        custom_format_score: Set(None),
        edition: Set(None),
        original_filename: Set(None),
        media_info_json: Set(None),
        discovered_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Seed an unmonitored movie with a digital release date in the window
    let movie_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(movie_id.clone()),
        media_type: Set("movies".to_string()),
        title: Set("Dune: Messiah".to_string()),
        sort_title: Set("dune messiah".to_string()),
        year: Set(Some(2026)),
        tmdb_id: Set(Some(123456)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        tvmaze_id: Set(None),
        anilist_id: Set(None),
        anidb_id: Set(None),
        mal_id: Set(None),
        episode_ordering: Set("tmdb_aired".to_string()),
        tmdb_episode_group_id: Set(None),
        aliases_json: Set("[]".to_string()),
        overview: Set(Some("Sci-fi epic".to_string())),
        status: Set("announced".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        genres: Set(None),
        original_language: Set(None),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        last_metadata_sync_at: Set(None),
        runtime_mins: Set(Some(160)),
        content_rating: Set(None),
        minimum_availability: Set("released".to_string()),
        series_type: Set("standard".to_string()),
        use_season_folders: Set(true),
        tags_json: Set("[]".to_string()),
        in_cinemas_date: Set(None),
        digital_release_date: Set(Some("2026-12-18".to_string())),
        physical_release_date: Set(None),
        network_name: Set(None),
        broadcast_type: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    version_targets::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        media_item_id: Set(movie_id.clone()),
        library_id: Set(mov_lib_id.clone()),
        root_folder_id: Set(mov_root_id.clone()),
        label: Set("4K".to_string()),
        folder_path: Set("/tmp/cal-movies/Dune Messiah".to_string()),
        monitored: Set(false),
        quality_profile_id: Set(None),
        edition: Set(None),
        monitor_preset: Set("all".to_string()),
        minimum_availability: Set(None),
        tags_json: Set("[]".to_string()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 1. Default query (include_unmonitored=false) returns only monitored/downloaded Severance S02E01
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/calendar?start=2026-12-01&end=2026-12-31")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let events = body["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["media_title"], "Severance");
    assert_eq!(events[0]["status"], "downloaded");
    assert_eq!(events[0]["season_number"], 2);
    assert_eq!(events[0]["episode_number"], 1);

    // 2. include_unmonitored=true includes Dune: Messiah digital release
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/calendar?start=2026-12-01&end=2026-12-31&include_unmonitored=true")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let events = body["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1]["media_title"], "Dune: Messiah");
    assert_eq!(events[1]["release_kind"], "digital");
    assert_eq!(events[1]["status"], "unmonitored");

    // 3. iCal feed returns valid VCALENDAR
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/calendar/feed.ics?start=2026-12-01&end=2026-12-31&include_unmonitored=true")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/calendar")
    );
    let ics_bytes = res.into_body().collect().await.unwrap().to_bytes();
    let ics = String::from_utf8(ics_bytes.to_vec()).unwrap();
    assert!(ics.contains("BEGIN:VCALENDAR"));
    assert!(ics.contains("SUMMARY:Severance - S02E01 - Hello\\, Ms. Cobel"));
    assert!(ics.contains("SUMMARY:Dune: Messiah (Digital Release)"));
    assert!(ics.contains("END:VCALENDAR"));

    // 4. Unauthenticated request is rejected
    let unauth = app
        .router
        .oneshot(
            Request::builder()
                .uri("/api/v1/calendar")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn monitoring_single_season_on_unmonitored_show_promotes_target_without_monitoring_other_seasons() {
    let app = TestApp::new().await;
    let cookie = setup_admin_cookie(&app).await;
    let now = Utc::now().fixed_offset();

    let tv_lib_id = Uuid::new_v4().to_string();
    let tv_root_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(tv_lib_id.clone()),
        name: Set("TV".to_string()),
        media_type: Set("tv".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_monitor_preset: Set("none".to_string()),
        default_minimum_availability: Set("released".to_string()),
        default_use_season_folders: Set(true),
        monitor_on_scan: Set(false),
        default_tags_json: Set("[]".to_string()),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();
    root_folders::ActiveModel {
        id: Set(tv_root_id.clone()),
        library_id: Set(tv_lib_id.clone()),
        path: Set("/tmp/cal-tv-partial".to_string()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let show_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(show_id.clone()),
        media_type: Set("tv".to_string()),
        title: Set("Silo".to_string()),
        sort_title: Set("silo".to_string()),
        year: Set(Some(2023)),
        tmdb_id: Set(Some(125988)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        tvmaze_id: Set(None),
        anilist_id: Set(None),
        anidb_id: Set(None),
        mal_id: Set(None),
        episode_ordering: Set("tmdb_aired".to_string()),
        tmdb_episode_group_id: Set(None),
        aliases_json: Set("[]".to_string()),
        overview: Set(None),
        status: Set("continuing".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        genres: Set(None),
        original_language: Set(None),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        last_metadata_sync_at: Set(None),
        runtime_mins: Set(Some(50)),
        content_rating: Set(None),
        minimum_availability: Set("released".to_string()),
        series_type: Set("standard".to_string()),
        use_season_folders: Set(true),
        tags_json: Set("[]".to_string()),
        in_cinemas_date: Set(None),
        digital_release_date: Set(None),
        physical_release_date: Set(None),
        network_name: Set(Some("Apple TV+".to_string())),
        broadcast_type: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Show target starts unmonitored with NO version_target_episodes rows
    let vt_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(vt_id.clone()),
        media_item_id: Set(show_id.clone()),
        library_id: Set(tv_lib_id.clone()),
        root_folder_id: Set(tv_root_id.clone()),
        label: Set("1080p".to_string()),
        folder_path: Set("/tmp/cal-tv-partial/Silo".to_string()),
        monitored: Set(false),
        quality_profile_id: Set(None),
        edition: Set(None),
        monitor_preset: Set("none".to_string()),
        minimum_availability: Set(None),
        tags_json: Set("[]".to_string()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    for (season_num, air_date) in [(1, "2025-12-01"), (2, "2025-12-05"), (3, "2025-12-10")] {
        let s_id = Uuid::new_v4().to_string();
        seasons::ActiveModel {
            id: Set(s_id.clone()),
            media_item_id: Set(show_id.clone()),
            season_number: Set(season_num),
            name: Set(Some(format!("Season {season_num}"))),
            overview: Set(None),
            air_date: Set(Some(air_date.to_string())),
            poster_url: Set(None),
        }
        .insert(&app.state.db)
        .await
        .unwrap();

        episodes::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            media_item_id: Set(show_id.clone()),
            season_id: Set(s_id),
            season_number: Set(season_num),
            episode_number: Set(1),
            absolute_number: Set(None),
            scene_season_number: Set(None),
            scene_episode_number: Set(None),
            scene_absolute_number: Set(None),
            title: Set(Some(format!("S{season_num} Premiere"))),
            overview: Set(None),
            air_date: Set(Some(air_date.to_string())),
            air_timestamp: Set(None),
            runtime_mins: Set(Some(50)),
        }
        .insert(&app.state.db)
        .await
        .unwrap();
    }

    // Prime calendar cache: nothing should appear while unmonitored
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/calendar?start=2025-12-01&end=2025-12-31")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["events"].as_array().unwrap().len(), 0);

    // Monitor ONLY Season 3 on the unmonitored show
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/v1/library/items/{show_id}/versions/{vt_id}/monitoring"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .header("X-Requested-With", "Marquee")
                .body(Body::from(
                    json!({ "season_number": 3, "monitored": true }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let detail = body_json(res).await;
    assert_eq!(detail["versions"][0]["monitored"], true);

    let seasons_arr = detail["seasons"].as_array().unwrap();
    assert_eq!(seasons_arr.len(), 3);
    assert_eq!(seasons_arr[0]["season_number"], 1);
    assert_eq!(seasons_arr[0]["episodes"][0]["version_status"][0]["monitored"], false);
    assert_eq!(seasons_arr[1]["season_number"], 2);
    assert_eq!(seasons_arr[1]["episodes"][0]["version_status"][0]["monitored"], false);
    assert_eq!(seasons_arr[2]["season_number"], 3);
    assert_eq!(seasons_arr[2]["episodes"][0]["version_status"][0]["monitored"], true);

    // Calendar immediately (cache invalidated) shows ONLY Season 3
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/calendar?start=2025-12-01&end=2025-12-31")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let events = body["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["media_title"], "Silo");
    assert_eq!(events[0]["season_number"], 3);
    assert_eq!(events[0]["episode_number"], 1);
    assert_eq!(events[0]["monitored"], true);

    // Wanted/missing also includes ONLY Season 3, not Seasons 1 or 2
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/wanted/missing")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let missing = body_json(res).await;
    let missing_rows = missing["data"].as_array().unwrap();
    assert_eq!(missing_rows.len(), 1);
    assert_eq!(missing_rows[0]["season_number"], 3);
    assert_eq!(missing_rows[0]["episode_number"], 1);
}
