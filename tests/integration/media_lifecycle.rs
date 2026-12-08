use axum::{
    Json, Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
    routing::get,
};
use crate::common::{TestApp, body_json, extract_cookie_pair};
use marquee::{
    db::{
        entities::{
            download_clients, episodes, import_exclusions, indexers, media_items, seasons,
            tracked_downloads,
        },
        settings_store::set_setting,
    },
    library::tmdb::{SETTING_TMDB_API_KEY, SETTING_TMDB_BASE_URL},
};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::json;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

async fn setup_admin(app: &TestApp) -> String {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({
                "username": "admin",
                "password": "supersecurepassword"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    extract_cookie_pair(&res)
}

async fn start_mock_tmdb() -> String {
    let router = Router::new()
        .route(
            "/movie/575264",
            get(|| async {
                Json(json!({
                    "id": 575264,
                    "title": "Mission: Impossible - Dead Reckoning",
                    "release_date": "2023-07-08",
                    "overview": "Ethan Hunt races against time.",
                    "status": "Released",
                    "runtime": 163,
                    "imdb_id": "tt9603212",
                    "genres": [{"name": "Action"}],
                    "external_ids": {"imdb_id": "tt9603212"},
                    "belongs_to_collection": {"id": 87359, "name": "Mission: Impossible Collection"},
                    "release_dates": {
                        "results": [{
                            "iso_3166_1": "US",
                            "release_dates": [
                                {"certification": "PG-13", "release_date": "2023-07-12T00:00:00.000Z", "type": 3},
                                {"certification": "", "release_date": "2023-10-10T00:00:00.000Z", "type": 4},
                                {"certification": "", "release_date": "2023-10-31T00:00:00.000Z", "type": 5}
                            ]
                        }]
                    }
                }))
            }),
        )
        .route(
            "/tv/1399",
            get(|| async {
                Json(json!({
                    "id": 1399,
                    "name": "Test Series",
                    "first_air_date": "2020-01-01",
                    "overview": "A great test show.",
                    "status": "Returning Series",
                    "original_language": "es",
                    "episode_run_time": [50],
                    "genres": [{"name": "Drama"}],
                    "external_ids": {"tvdb_id": 121361, "imdb_id": "tt0944947"},
                    "content_ratings": {"results": [{"iso_3166_1": "US", "rating": "TV-MA"}]},
                    "seasons": [
                        {"season_number": 1, "name": "Season 1", "air_date": "2020-01-01"},
                        {"season_number": 2, "name": "Season 2", "air_date": "2022-01-01"}
                    ]
                }))
            }),
        )
        .route(
            "/tv/1399/season/1",
            get(|| async {
                Json(json!({
                    "episodes": [
                        {"season_number": 1, "episode_number": 1, "name": "Pilot", "air_date": "2020-01-01", "runtime": 50},
                        {"season_number": 1, "episode_number": 2, "name": "Second", "air_date": "2020-01-08", "runtime": 50}
                    ]
                }))
            }),
        )
        .route(
            "/tv/1399/season/2",
            get(|| async {
                Json(json!({
                    "episodes": [
                        {"season_number": 2, "episode_number": 1, "name": "Return", "air_date": "2022-01-01", "runtime": 52}
                    ]
                }))
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn media_lifecycle_add_multi_version_profiles_monitoring_and_delete() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock_tmdb = start_mock_tmdb().await;

    // Configure mock TMDB URL + dummy API key
    set_setting(&app.state.db, &app.state.secret_key, SETTING_TMDB_BASE_URL, &mock_tmdb, false)
        .await
        .unwrap();
    set_setting(&app.state.db, &app.state.secret_key, SETTING_TMDB_API_KEY, "test-tmdb-key", true)
        .await
        .unwrap();

    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let tv_dir = tmp.path().join("tv");
    std::fs::create_dir_all(&movies_dir).unwrap();
    std::fs::create_dir_all(&tv_dir).unwrap();

    // Fetch seeded quality profiles
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/quality/profiles")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let profiles = body_json(res).await;
    let profile_1080 = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "HD-1080p")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let profile_4k = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Ultra-HD (4K HDR)")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let simple_1080 = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "1080p Movies")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let simple_4k = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "4K Movies")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 1. Create a Movies library (auto-resolves HD-1080p default profile) and a TV library
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies",
                        "default_tier": "1080p",
                        "root_paths": [movies_dir.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let movie_lib = body_json(res).await;
    let movie_lib_id = movie_lib["id"].as_str().unwrap().to_string();
    // Creating a library without an explicit default profile must NOT auto-force one
    assert!(movie_lib["default_quality_profile_id"].is_null());

    // Create a library with NO root folder to verify validation prevents orphan items
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "Empty Movies",
                        "media_type": "movies",
                        "default_tier": "4K"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let empty_lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // 2. Adding with empty targets OR library without root folder must fail cleanly (400)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": 575264,
                        "targets": []
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": 575264,
                        "targets": [{ "library_id": empty_lib_id }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert!(media_items::Entity::find().all(&app.state.db).await.unwrap().is_empty());

    // 3. Add Movie with TWO version targets in the SAME library (1080p + 4K IMAX edition)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": 575264,
                        "minimum_availability": "in_cinemas",
                        "tags": ["action", "family"],
                        "targets": [
                            {
                                "library_id": movie_lib_id,
                                "label": "1080p",
                                "monitored": true
                            },
                            {
                                "library_id": movie_lib_id,
                                "quality_profile_id": profile_4k,
                                "label": "4K IMAX",
                                "edition": "IMAX",
                                "monitored": true
                            }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let movie = body_json(res).await;
    let movie_id = movie["id"].as_str().unwrap().to_string();
    assert_eq!(movie["minimum_availability"], "in_cinemas");
    assert_eq!(movie["in_cinemas_date"], "2023-07-12");
    assert_eq!(movie["digital_release_date"], "2023-10-10");
    assert_eq!(movie["physical_release_date"], "2023-10-31");
    assert_eq!(movie["collection_tmdb_id"], 87359);
    assert_eq!(movie["versions"].as_array().unwrap().len(), 2);

    let v0 = &movie["versions"][0];
    let v1 = &movie["versions"][1];
    assert!(
        v0["quality_profile_id"].is_null(),
        "target without explicit profile in a library with no default profile must stay None (no silent default_tier fallback)"
    );
    assert_eq!(v1["quality_profile_id"], profile_4k);
    assert_eq!(v1["edition"], "IMAX");
    // Folder path must be sanitized (no colon from "Mission: Impossible")
    let folder0 = v0["folder_path"].as_str().unwrap();
    let leaf0 = folder0.rsplit('/').next().unwrap();
    assert!(!leaf0.contains(':'), "folder leaf should sanitize colons: {leaf0}");

    // 4. Toggle monitored on v0 and remove v1
    let v0_id = v0["id"].as_str().unwrap().to_string();
    let v1_id = v1["id"].as_str().unwrap().to_string();
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/library/items/{movie_id}/versions/{v0_id}"))
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "monitored": false }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let updated = body_json(res).await;
    assert_eq!(
        updated["versions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == v0_id)
            .unwrap()["monitored"],
        false
    );

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{movie_id}/versions/{v1_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["versions"].as_array().unwrap().len(), 1);

    // 5. Delete movie with add_exclusion=true
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{movie_id}?add_exclusion=true"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        import_exclusions::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .len(),
        1
    );

    // 5b. Verify Import Exclusions API lists it, blocks re-add with 409 Conflict, and allows removal
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media-management/exclusions")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let excls = body_json(res).await;
    assert_eq!(excls.as_array().unwrap().len(), 1);
    let excl_id = excls[0]["id"].as_str().unwrap().to_string();
    let excl_tmdb_id = excls[0]["tmdb_id"].as_i64().unwrap();

    // Attempting to re-add the excluded movie without ignore_exclusion returns 409 Conflict
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": excl_tmdb_id,
                        "library_ids": [movie_lib_id]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);

    // Delete exclusion via API
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/media-management/exclusions/{excl_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // Manual exclusion creation is idempotent
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/exclusions")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": 999999,
                        "title": "Excluded Test Movie",
                        "year": 2025
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let manual_excl_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/media-management/exclusions/{manual_excl_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 6. TV Show with 2 Version Targets + Independent Per-Target Episode Monitoring
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "TV Shows",
                        "media_type": "tv",
                        "default_tier": "1080p",
                        "root_paths": [tv_dir.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let tv_lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "tv",
                        "tmdb_id": 1399,
                        "targets": [
                            {
                                "library_id": tv_lib_id,
                                "quality_profile_id": profile_1080,
                                "label": "1080p",
                                "monitor_preset": "first_season"
                            },
                            {
                                "library_id": tv_lib_id,
                                "quality_profile_id": profile_4k,
                                "label": "4K",
                                "monitor_preset": "latest_season"
                            }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let tv_item = body_json(res).await;
    let tv_id = tv_item["id"].as_str().unwrap().to_string();
    let tv_v1080 = tv_item["versions"][0]["id"].as_str().unwrap().to_string();
    let tv_v4k = tv_item["versions"][1]["id"].as_str().unwrap().to_string();

    // Seed episodes directly (so test doesn't race with background spawn) and apply presets
    let s1 = seasons::Entity::find().all(&app.state.db).await.unwrap();
    for s in &s1 {
        let ep_id = Uuid::new_v4().to_string();
        let _ = episodes::ActiveModel {
            id: Set(ep_id),
            media_item_id: Set(tv_id.clone()),
            season_id: Set(s.id.clone()),
            season_number: Set(s.season_number),
            episode_number: Set(1),
            absolute_number: Set(None),
            scene_season_number: Set(None),
            scene_episode_number: Set(None),
            scene_absolute_number: Set(None),
            title: Set(Some(format!("S{}E01", s.season_number))),
            overview: Set(None),
            air_date: Set(Some("2020-01-01".to_string())),
            air_timestamp: Set(None),
            runtime_mins: Set(Some(50)),
        }
        .insert(&app.state.db)
        .await;
    }

    // Apply first_season to 1080p and latest_season to 4K
    for (vt_id, preset) in [(&tv_v1080, "first_season"), (&tv_v4k, "latest_season")] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri(format!("/api/v1/library/items/{tv_id}/versions/{vt_id}/monitoring"))
                    .header(header::COOKIE, &cookie)
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .body(Body::from(json!({ "preset": preset }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{tv_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let tv_detail = body_json(res).await;
    let s1_ep = &tv_detail["seasons"][0]["episodes"][0]["version_status"];
    let s2_ep = &tv_detail["seasons"][1]["episodes"][0]["version_status"];

    // Season 1: 1080p monitored = true, 4K monitored = false
    assert_eq!(
        s1_ep.as_array().unwrap().iter().find(|s| s["version_target_id"] == tv_v1080).unwrap()["monitored"],
        true
    );
    assert_eq!(
        s1_ep.as_array().unwrap().iter().find(|s| s["version_target_id"] == tv_v4k).unwrap()["monitored"],
        false
    );
    // Season 2: 1080p monitored = false, 4K monitored = true
    assert_eq!(
        s2_ep.as_array().unwrap().iter().find(|s| s["version_target_id"] == tv_v1080).unwrap()["monitored"],
        false
    );
    assert_eq!(
        s2_ep.as_array().unwrap().iter().find(|s| s["version_target_id"] == tv_v4k).unwrap()["monitored"],
        true
    );

    // 7. Disk scan of existing folder with 1080p + 4K {edition-Extended Super Cut LaLa}
    //    must create 2 distinct Version Targets, match each file to its tightest profile,
    //    and respect monitor_new=false!
    let lotr_dir = movies_dir.join("The Lord of the Rings (2001)");
    std::fs::create_dir_all(&lotr_dir).unwrap();
    std::fs::write(
        lotr_dir.join("The.Lord.of.the.Rings.2001.1080p.BluRay.x264-GRP.mkv"),
        b"fake-1080p",
    )
    .unwrap();
    std::fs::write(
        lotr_dir.join("The Lord of the Rings (2001) {edition-Extended Super Cut LaLa} [Bluray-2160p].mkv"),
        b"fake-4k-extended",
    )
    .unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{movie_lib_id}/scan?monitor_new=false"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items?library_id={movie_lib_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let scanned_items = body_json(res).await;
    let lotr = scanned_items
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["title"].as_str().unwrap_or("").contains("Lord of the Rings"))
        .expect("LOTR should be scanned");
    let lotr_versions = lotr["versions"].as_array().unwrap();
    assert_eq!(lotr_versions.len(), 2, "same-folder 1080p + 4K Extended should split into 2 versions");
    assert!(
        lotr_versions.iter().all(|v| v["monitored"] == false),
        "monitor_new=false should leave scanned versions unmonitored"
    );
    assert!(
        lotr_versions.iter().all(|v| v["quality_profile_id"].is_null() && v["cutoff_met"] == true),
        "default Keep Existing scan mode should leave scanned versions without a quality profile and cutoff_met=true"
    );
    assert!(
        lotr_versions.iter().any(|v| v["label"] == "1080p" && v["edition"].is_null()),
        "1080p file should preserve detected 1080p label without forcing a profile"
    );
    assert!(
        lotr_versions
            .iter()
            .any(|v| v["label"] == "2160p" && v["edition"] == "Extended Super Cut LaLa"),
        "4K Extended file should preserve detected 2160p label and parse custom Plex edition"
    );

    // Assigning a profile explicitly and then clearing it back to No Profile must both work.
    let v0_id = lotr_versions[0]["id"].as_str().unwrap();
    let lotr_id = lotr["id"].as_str().unwrap();
    let assign_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/library/items/{lotr_id}/versions/{v0_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({ "quality_profile_id": profile_4k, "label": "Ultra-HD (4K HDR)" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(assign_res.status(), StatusCode::OK);
    let assigned = body_json(assign_res).await;
    assert!(
        assigned["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == v0_id && v["quality_profile_id"] == profile_4k)
    );

    let clear_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/library/items/{lotr_id}/versions/{v0_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "clear_quality_profile": true }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(clear_res.status(), StatusCode::OK);
    let cleared = body_json(clear_res).await;
    assert!(
        cleared["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == v0_id && v["quality_profile_id"].is_null() && v["cutoff_met"] == true)
    );
    let _ = (&simple_1080, &simple_4k);

    // 8. Edition matcher helper
    assert!(marquee::library::lifecycle::release_matches_edition(
        "The.Lord.of.the.Rings.2001.Extended.Super.Cut.LaLa.2160p.UHD.BluRay-GRP",
        "Extended Super Cut LaLa"
    ));
    assert!(!marquee::library::lifecycle::release_matches_edition(
        "The.Lord.of.the.Rings.2001.Theatrical.2160p.UHD.BluRay-GRP",
        "Extended Super Cut LaLa"
    ));

    // 9. Deleting a library must prune media_items that ONLY belonged to that library,
    //    while keeping multi-library items that still have versions in another library.
    let movies_4k_dir = tmp.path().join("movies-4k");
    std::fs::create_dir_all(&movies_4k_dir).unwrap();
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "4K Movies",
                        "media_type": "movies",
                        "root_paths": [movies_4k_dir.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let movies_4k_lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Add Mission Impossible to BOTH movie_lib_id and movies_4k_lib_id
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": 575264,
                        "targets": [
                            { "library_id": movie_lib_id, "quality_profile_id": profile_1080 },
                            { "library_id": movies_4k_lib_id, "quality_profile_id": profile_4k }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let shared_movie_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Delete movie_lib_id: LOTR (only in movie_lib_id) must be pruned, while Mission Impossible stays with its 4K version
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/libraries/{movie_lib_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/library/items?media_type=movies")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let remaining_movies = body_json(res).await;
    let remaining_arr = remaining_movies.as_array().unwrap();
    assert_eq!(remaining_arr.len(), 1, "LOTR orphan should be removed on library delete");
    assert_eq!(remaining_arr[0]["id"], shared_movie_id);
    assert_eq!(remaining_arr[0]["versions"].as_array().unwrap().len(), 1);
    assert_eq!(remaining_arr[0]["versions"][0]["library_id"], movies_4k_lib_id);

    // 10. Virtual Libraries: create "4K Movies" and "Spanish TV Shows", verify dynamic filtering
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries/virtual")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "4K Movies",
                        "media_type": "movies",
                        "rules": { "resolution": "2160p" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let vl_4k_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries/virtual")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "Spanish TV Shows",
                        "media_type": "tv",
                        "rules": { "language": "es" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let vl_es_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Query "4K Movies" virtual library -> should include shared_movie_id (4K profile)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items?virtual_library_id={vl_4k_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let vl_4k_items = body_json(res).await;
    assert_eq!(vl_4k_items.as_array().unwrap().len(), 1);
    assert_eq!(vl_4k_items[0]["id"], shared_movie_id);

    // Query "Spanish TV Shows" virtual library -> should include tv_id (original_language = "es")
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items?virtual_library_id={vl_es_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let vl_es_items = body_json(res).await;
    assert_eq!(vl_es_items.as_array().unwrap().len(), 1);
    assert_eq!(vl_es_items[0]["id"], tv_id);

    // Update "4K Movies" with rules.library_ids and disable it -> verify enabled_only + 404 on items
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/libraries/virtual/{vl_4k_id}"))
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "4K Movies",
                        "media_type": "movies",
                        "enabled": false,
                        "rules": {
                            "resolution": "2160p",
                            "library_ids": [movies_4k_lib_id, movies_4k_lib_id]
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let patched_vl = body_json(res).await;
    assert_eq!(patched_vl["enabled"], false);
    assert_eq!(
        patched_vl["rules"]["library_ids"],
        json!([movies_4k_lib_id]),
        "library_ids should be preserved and deduplicated on update"
    );

    // ?enabled_only=true excludes disabled virtual library; default list keeps it for Settings
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/libraries/virtual?enabled_only=true")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let enabled_vls = body_json(res).await;
    let enabled_ids: Vec<&str> = enabled_vls
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_str())
        .collect();
    assert!(!enabled_ids.contains(&vl_4k_id.as_str()));
    assert!(enabled_ids.contains(&vl_es_id.as_str()));

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/libraries/virtual")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await.as_array().unwrap().len(), 2);

    // Querying items for a disabled virtual library returns 404
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items?virtual_library_id={vl_4k_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // Re-enable "4K Movies" and verify library_ids filter still matches shared_movie_id
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/libraries/virtual/{vl_4k_id}"))
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "4K Movies",
                        "media_type": "movies",
                        "enabled": true,
                        "rules": {
                            "resolution": "2160p",
                            "library_ids": [movies_4k_lib_id]
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items?virtual_library_id={vl_4k_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let reenabled_items = body_json(res).await;
    assert_eq!(reenabled_items.as_array().unwrap().len(), 1);
    assert_eq!(reenabled_items[0]["id"], shared_movie_id);

    // Delete virtual library cleanly
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/libraries/virtual/{vl_es_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn search_on_add_grabs_monitored_targets_and_skips_unmonitored() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let tmdb_base = start_mock_tmdb().await;

    set_setting(&app.state.db, &app.state.secret_key, SETTING_TMDB_API_KEY, "test-key", true)
        .await
        .unwrap();
    set_setting(&app.state.db, &app.state.secret_key, SETTING_TMDB_BASE_URL, &tmdb_base, false)
        .await
        .unwrap();

    // Mock Torznab indexer returning a 1080p WEB-DL release
    let indexer_server = MockServer::start().await;
    let torznab_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Mission.Impossible.Dead.Reckoning.2023.1080p.WEB-DL.DDP5.1.H.264-TEST</title>
      <guid>mi-1080p-guid</guid>
      <link>magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567</link>
      <size>8500000000</size>
      <pubDate>Tue, 10 Oct 2023 12:00:00 +0000</pubDate>
      <torznab:attr name="seeders" value="42"/>
      <torznab:attr name="peers" value="50"/>
    </item>
  </channel>
</rss>"#;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/xml")
                .set_body_string(torznab_xml),
        )
        .mount(&indexer_server)
        .await;

    // Mock qBittorrent client accepting login + torrent add
    let qbit_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "SID=testsid")
                .set_body_string("Ok."),
        )
        .mount(&qbit_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit_server)
        .await;

    let now = chrono::Utc::now().fixed_offset();
    indexers::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("MockTorznab".to_string()),
        protocol: Set("torznab".to_string()),
        base_url: Set(indexer_server.uri()),
        api_key_enc: Set(None),
        categories_json: Set("[2000]".to_string()),
        enabled: Set(true),
        enable_rss: Set(true),
        enable_interactive_search: Set(true),
        enable_automatic_search: Set(true),
        priority: Set(1),
        rate_limit_per_min: Set(60),
        minimum_seeders: Set(1),
        use_proxy: Set(false),
        tags_json: Set("[]".to_string()),
        download_client_id: Set(None),
        api_path: Set("/api".to_string()),
        additional_params: Set(None),
        retention_days: Set(None),
        allow_insecure_tls: Set(false),
        total_queries: Set(0),
        total_failures: Set(0),
        consecutive_failures: Set(0),
        avg_response_ms: Set(0),
        last_error: Set(None),
        backoff_until: Set(None),
        last_checked_at: Set(None),
        seed_ratio_limit: Set(None),
        seed_time_limit_mins: Set(None),
        season_pack_seed_time_mins: Set(None),
        freeleech_mode: Set("none".to_string()),
        skip_stalled_strikes: Set(false),
        last_rss_guid: Set(None),
        last_rss_pub_date: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let secret_enc = app.state.secret_key.encrypt("adminpass").unwrap();
    download_clients::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("MockQBit".to_string()),
        client_type: Set("qbittorrent".to_string()),
        protocol: Set("torrent".to_string()),
        base_url: Set(qbit_server.uri()),
        username: Set(Some("admin".to_string())),
        secret_enc: Set(Some(secret_enc)),
        category_movies: Set("movies".to_string()),
        category_tv: Set("tv".to_string()),
        category_anime: Set("anime".to_string()),
        tags_json: Set("[]".to_string()),
        priority: Set(1),
        enabled: Set(true),
        remove_completed: Set(true),
        remove_failed: Set(true),
        add_paused: Set(false),
        ignore_tls_errors: Set(false),
        seed_relocate_path: Set(None),
        last_error: Set(None),
        last_checked_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Find the seeded HD-1080p quality profile
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/quality/profiles")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let profiles = body_json(res).await;
    let hd_profile_id = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "HD-1080p")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Create two movie libraries (one monitored target, one unmonitored target)
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "Movies Monitored",
                        "media_type": "movies",
                        "default_tier": "1080p",
                        "root_paths": [dir_a.path().to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_a_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "Movies Unmonitored",
                        "media_type": "movies",
                        "default_tier": "1080p",
                        "root_paths": [dir_b.path().to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_b_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Add movie with search_on_add: true and 2 targets (1 monitored, 1 unmonitored)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": 575264,
                        "search_on_add": true,
                        "targets": [
                            {
                                "library_id": lib_a_id,
                                "quality_profile_id": hd_profile_id,
                                "monitored": true
                            },
                            {
                                "library_id": lib_b_id,
                                "quality_profile_id": hd_profile_id,
                                "monitored": false
                            }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = body_json(res).await;
    let monitored_vt_id = created["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["library_id"] == lib_a_id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Wait briefly for the background search_on_add task to grab the release
    let mut grabbed = Vec::new();
    for _ in 0..30 {
        grabbed = tracked_downloads::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap();
        if !grabbed.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    assert_eq!(grabbed.len(), 1, "only the monitored target should be searched and grabbed");
    assert_eq!(grabbed[0].version_target_id.as_deref(), Some(monitored_vt_id.as_str()));
    assert!(grabbed[0].release_title.contains("1080p.WEB-DL"));
}
