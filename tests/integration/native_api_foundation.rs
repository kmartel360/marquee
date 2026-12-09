use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

use crate::common::{TestApp, body_json, extract_cookie_pair};

async fn setup_admin_and_create_api_key(
    app: &TestApp,
    name: &str,
    scopes: Option<Vec<&str>>,
) -> (String, String) {
    let setup_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "username": "admin",
                        "password": "Password123!",
                        "display_name": "Admin"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(setup_res.status(), StatusCode::CREATED);
    let cookie = extract_cookie_pair(&setup_res);

    let key_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header("cookie", &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": name,
                        "scopes": scopes
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(key_res.status(), StatusCode::CREATED);
    let key_json = body_json(key_res).await;
    let raw_key = key_json["raw_key"].as_str().unwrap().to_string();
    (cookie, raw_key)
}

#[tokio::test]
async fn bearer_auth_works_and_bypasses_csrf_and_enforces_scopes() {
    let app = TestApp::new().await;
    let (_cookie, scoped_key) =
        setup_admin_and_create_api_key(&app, "dashboard", Some(vec!["library.view"])).await;

    // 1. Authorization: Bearer authenticates on GET /api/v1/system/status
    let status_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/status")
                .header(header::AUTHORIZATION, format!("Bearer {scoped_key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_res.status(), StatusCode::OK);
    let status = body_json(status_res).await;
    assert_eq!(status["app"], "marquee");
    assert_eq!(status["api_version"], "v1");
    assert_eq!(status["openapi_url"], "/api/v1/openapi.json");
    assert!(status["uptime_seconds"].as_i64().unwrap() >= 0);

    // 2. Authorization: Bearer bypasses CSRF on mutating requests (no X-Requested-With),
    //    while still enforcing RBAC scopes (403 Forbidden for library.manage).
    let forbidden_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::AUTHORIZATION, format!("Bearer {scoped_key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forbidden_res.status(), StatusCode::FORBIDDEN);
    let err = body_json(forbidden_res).await;
    assert_eq!(err["code"], "forbidden");
    assert!(
        err["error"]
            .as_str()
            .unwrap()
            .contains("system.settings")
    );

    // 3. Invalid Bearer token returns 401 (never falls through)
    let unauth_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/status")
                .header(header::AUTHORIZATION, "Bearer mq_not_a_real_key")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn system_summary_and_diskspace_return_unified_metrics() {
    let app = TestApp::new().await;
    let (_cookie, admin_key) = setup_admin_and_create_api_key(&app, "full", None).await;

    let media_dir = tempfile::tempdir().unwrap();
    let lib_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::AUTHORIZATION, format!("Bearer {admin_key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lib_res.status(), StatusCode::CREATED);
    let lib_id = body_json(lib_res).await["id"].as_str().unwrap().to_string();

    let rf_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/root-folders"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "path": media_dir.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rf_res.status(), StatusCode::CREATED);

    let summary_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/summary")
                .header(header::AUTHORIZATION, format!("Bearer {admin_key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(summary_res.status(), StatusCode::OK);
    let summary = body_json(summary_res).await;
    assert_eq!(summary["libraries"], 1);
    assert_eq!(summary["movies"]["total"], 0);
    assert_eq!(summary["series"]["total"], 0);
    assert_eq!(summary["queue"]["active"], 0);
    assert_eq!(summary["disk"]["root_folders"], 1);
    assert_eq!(summary["health"]["status"], "ok");

    let disk_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/diskspace")
                .header(header::AUTHORIZATION, format!("Bearer {admin_key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disk_res.status(), StatusCode::OK);
    let disks = body_json(disk_res).await;
    let arr = disks.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["library_name"], "Movies");
    assert_eq!(arr[0]["exists"], true);
}

#[tokio::test]
async fn openapi_spec_and_self_contained_docs_are_served() {
    let app = TestApp::new().await;

    let spec_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(spec_res.status(), StatusCode::OK);
    let spec = body_json(spec_res).await;
    assert_eq!(spec["info"]["title"], "Marquee API");
    assert!(spec["paths"]["/api/v1/health"].is_object());
    assert!(spec["paths"]["/api/v1/system/status"].is_object());
    assert!(spec["paths"]["/api/v1/system/summary"].is_object());
    assert!(spec["paths"]["/api/v1/system/diskspace"].is_object());
    assert!(spec["paths"]["/api/v1/library/lookup"].is_object());
    assert!(spec["paths"]["/api/v1/library/files"].is_object());
    assert!(spec["paths"]["/api/v1/wanted/missing"].is_object());
    assert!(spec["paths"]["/api/v1/wanted/cutoff"].is_object());
    assert!(spec["paths"]["/api/v1/tags"].is_object());
    assert!(spec["paths"]["/api/v1/calendar"].is_object());
    assert!(spec["paths"]["/api/v1/quality/profiles"].is_object());
    assert!(spec["paths"]["/api/v1/quality/profiles/{id}"].is_object());
    assert!(spec["paths"]["/api/v1/quality/formats/{id}"].is_object());
    assert!(spec["paths"]["/api/v1/indexers/{id}"].is_object());
    assert!(spec["paths"]["/api/v1/downloads/clients/{id}"].is_object());
    assert!(spec["paths"]["/api/v1/downloads/queue"].is_object());
    assert!(spec["paths"]["/api/v1/media-servers/{id}"].is_object());
    assert!(spec["paths"]["/api/v1/notifications/{id}"].is_object());
    assert!(spec["components"]["schemas"]["NotificationPayload"].is_object());
    assert!(spec["components"]["schemas"]["CalendarResponse"].is_object());
    assert!(spec["components"]["securitySchemes"]["BearerAuth"].is_object());
    assert!(spec["components"]["securitySchemes"]["ApiKeyAuth"].is_object());

    let docs_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/docs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(docs_res.status(), StatusCode::OK);
    let docs_html = String::from_utf8_lossy(
        &docs_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .to_string();
    assert!(docs_html.contains("Marquee API Reference"));
    assert!(docs_html.contains("/api/docs/app.js"));

    let js_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/docs/app.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(js_res.status(), StatusCode::OK);
}

#[tokio::test]
async fn arr_v3_delete_requires_library_delete_and_supports_rescan_command() {
    let app = TestApp::new().await;
    let (cookie, manage_only_key) = setup_admin_and_create_api_key(
        &app,
        "manage-only",
        Some(vec!["library.view", "library.manage"]),
    )
    .await;

    // Create a second key that also has library.delete
    let del_key_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header("cookie", &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "delete-capable",
                        "scopes": ["library.view", "library.manage", "library.delete"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_key_res.status(), StatusCode::CREATED);
    let delete_key = body_json(del_key_res).await["raw_key"]
        .as_str()
        .unwrap()
        .to_string();

    let media_dir = tempfile::tempdir().unwrap();
    let lib_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header("cookie", &cookie)
                .header("x-requested-with", "Marquee")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lib_res.status(), StatusCode::CREATED);
    let lib_id = body_json(lib_res).await["id"].as_str().unwrap().to_string();

    let rf_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/root-folders"))
                .header("cookie", &cookie)
                .header("x-requested-with", "Marquee")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "path": media_dir.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rf_res.status(), StatusCode::CREATED);

    // Add a movie via Radarr v3 shim
    let add_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/movie")
                .header("x-api-key", &manage_only_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "title": "Inception",
                        "tmdbId": 27205,
                        "year": 2010,
                        "rootFolderPath": media_dir.path().to_string_lossy(),
                        "monitored": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_res.status(), StatusCode::CREATED);
    let movie_id = body_json(add_res).await["id"].as_i64().unwrap();

    // RescanMovie works with library.manage (no queue.manage needed)
    let rescan_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/command")
                .header("x-api-key", &manage_only_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "name": "RescanMovie",
                        "movieId": movie_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rescan_res.status(), StatusCode::CREATED);

    // DELETE /movie/{id} with only library.manage must be 403 Forbidden
    let denied_del = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/radarr/api/v3/movie/{movie_id}?addImportExclusion=true"))
                .header("x-api-key", &manage_only_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied_del.status(), StatusCode::FORBIDDEN);

    // DELETE /movie/{id} with library.delete succeeds and records import exclusion
    let ok_del = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/radarr/api/v3/movie/{movie_id}?addImportExclusion=true"))
                .header("x-api-key", &delete_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_del.status(), StatusCode::OK);

    // Verify import exclusion was created
    let excl_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media-management/exclusions")
                .header("x-api-key", &delete_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(excl_res.status(), StatusCode::OK);
    let excls = body_json(excl_res).await;
    assert!(
        excls
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["tmdb_id"] == 27205)
    );
}

#[tokio::test]
async fn step2_filters_pagination_lookup_files_wanted_and_tags_work() {
    use chrono::Utc;
    use marquee::db::entities::{episodes, media_files, media_items, seasons, version_targets};
    use sea_orm::{ActiveModelTrait, Set};

    let app = TestApp::new().await;
    let (_cookie, admin_key) = setup_admin_and_create_api_key(&app, "step2", None).await;
    let bearer = format!("Bearer {admin_key}");

    let media_dir = tempfile::tempdir().unwrap();
    let lib_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::AUTHORIZATION, &bearer)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lib_res.status(), StatusCode::CREATED);
    let lib_id = body_json(lib_res).await["id"].as_str().unwrap().to_string();

    let rf_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/root-folders"))
                .header(header::AUTHORIZATION, &bearer)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "path": media_dir.path().to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rf_res.status(), StatusCode::CREATED);
    let rf_id = body_json(rf_res).await["id"].as_str().unwrap().to_string();

    // Seed two movies (one with file, one missing) and one TV show with an episode
    let now = Utc::now().fixed_offset();
    let m1_id = "movie-1-uuid".to_string();
    let m2_id = "movie-2-uuid".to_string();
    let tv_id = "series-1-uuid".to_string();
    let ep1_id = "ep-1-uuid".to_string();

    for (id, mt, tmdb, title, year, tags) in [
        (&m1_id, "movies", 603, "The Matrix", 1999, r#"["sci-fi"]"#),
        (&m2_id, "movies", 157336, "Interstellar", 2014, r#"["sci-fi","4k"]"#),
        (&tv_id, "tv", 1396, "Breaking Bad", 2008, r#"["drama"]"#),
    ] {
        media_items::ActiveModel {
            id: Set(id.clone()),
            media_type: Set(mt.to_string()),
            tmdb_id: Set(Some(tmdb)),
            tvdb_id: Set(None),
            imdb_id: Set(None),
            title: Set(title.to_string()),
            sort_title: Set(title.to_ascii_lowercase()),
            year: Set(Some(year)),
            overview: Set(None),
            status: Set("released".to_string()),
            poster_url: Set(None),
            backdrop_url: Set(None),
            runtime_mins: Set(None),
            genres: Set(None),
            content_rating: Set(None),
            original_language: Set(None),
            in_cinemas_date: Set(None),
            digital_release_date: Set(None),
            physical_release_date: Set(None),
            minimum_availability: Set("released".to_string()),
            collection_tmdb_id: Set(None),
            collection_name: Set(None),
            series_type: Set("standard".to_string()),
            use_season_folders: Set(true),
            broadcast_type: Set(None),
            network_name: Set(None),
            tvmaze_id: Set(None),
            anilist_id: Set(None),
            anidb_id: Set(None),
            mal_id: Set(None),
            episode_ordering: Set("tmdb_aired".to_string()),
            tmdb_episode_group_id: Set(None),
            aliases_json: Set("[]".to_string()),
            tags_json: Set(tags.to_string()),
            last_metadata_sync_at: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&app.state.db)
        .await
        .unwrap();
    }

    for (vt_id, item_id, folder) in [
        ("vt-m1", &m1_id, "The Matrix (1999)"),
        ("vt-m2", &m2_id, "Interstellar (2014)"),
        ("vt-tv1", &tv_id, "Breaking Bad (2008)"),
    ] {
        version_targets::ActiveModel {
            id: Set(vt_id.to_string()),
            media_item_id: Set(item_id.clone()),
            library_id: Set(lib_id.clone()),
            root_folder_id: Set(rf_id.clone()),
            label: Set("Movies".to_string()),
            folder_path: Set(folder.to_string()),
            quality_profile_id: Set(None),
            monitored: Set(true),
            monitor_preset: Set("all".to_string()),
            edition: Set(None),
            minimum_availability: Set(None),
            tags_json: Set("[]".to_string()),
            cutoff_met: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&app.state.db)
        .await
        .unwrap();
    }

    media_files::ActiveModel {
        id: Set("mf-1".to_string()),
        version_target_id: Set("vt-m1".to_string()),
        episode_id: Set(None),
        relative_path: Set("The Matrix (1999)/The Matrix (1999).mkv".to_string()),
        size_bytes: Set(4_000_000_000),
        resolution: Set(Some("1080p".to_string())),
        video_codec: Set(Some("x265".to_string())),
        hdr_format: Set(None),
        audio_codec: Set(Some("DTS-HD MA".to_string())),
        audio_channels: Set(Some("5.1".to_string())),
        release_group: Set(Some("TESTGRP".to_string())),
        quality_source: Set(Some("Bluray".to_string())),
        quality_tier: Set(Some("Bluray-1080p".to_string())),
        custom_format_score: Set(Some(0)),
        edition: Set(None),
        original_filename: Set(None),
        media_info_json: Set(Some(
            r#"{"audio_languages":["en"],"subtitle_languages":["en","es"]}"#.to_string(),
        )),
        discovered_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    seasons::ActiveModel {
        id: Set("season-1-uuid".to_string()),
        media_item_id: Set(tv_id.clone()),
        season_number: Set(1),
        name: Set(Some("Season 1".to_string())),
        overview: Set(None),
        poster_url: Set(None),
        air_date: Set(Some("2008-01-20".to_string())),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    episodes::ActiveModel {
        id: Set(ep1_id.clone()),
        media_item_id: Set(tv_id.clone()),
        season_id: Set("season-1-uuid".to_string()),
        season_number: Set(1),
        episode_number: Set(1),
        absolute_number: Set(Some(1)),
        scene_season_number: Set(None),
        scene_episode_number: Set(None),
        scene_absolute_number: Set(None),
        title: Set(Some("Pilot".to_string())),
        overview: Set(None),
        air_date: Set(Some("2008-01-20".to_string())),
        air_timestamp: Set(None),
        runtime_mins: Set(Some(58)),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 1. External-ID filter + pagination headers on GET /api/v1/library/items
    let tmdb_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/items?tmdb_id=603")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(tmdb_res.status(), StatusCode::OK);
    assert_eq!(tmdb_res.headers().get("x-total-count").unwrap(), "1");
    let tmdb_items = body_json(tmdb_res).await;
    assert_eq!(tmdb_items.as_array().unwrap().len(), 1);
    assert_eq!(tmdb_items[0]["title"], "The Matrix");

    let page_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/items?tag=sci-fi&sort=year&order=desc&page=1&page_size=1")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(page_res.status(), StatusCode::OK);
    assert_eq!(page_res.headers().get("x-total-count").unwrap(), "2");
    assert_eq!(page_res.headers().get("x-has-more").unwrap(), "true");
    let page_items = body_json(page_res).await;
    assert_eq!(page_items.as_array().unwrap().len(), 1);
    assert_eq!(page_items[0]["title"], "Interstellar");

    // 2. GET /api/v1/library/lookup validation error & local match
    let bad_lookup = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/lookup")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_lookup.status(), StatusCode::BAD_REQUEST);
    let bad_json = body_json(bad_lookup).await;
    assert_eq!(bad_json["code"], "validation_error");
    assert!(bad_json["details"]["fields"].is_object());

    let ok_lookup = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/lookup?tmdb_id=603")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_lookup.status(), StatusCode::OK);
    let lookup_arr = body_json(ok_lookup).await;
    assert_eq!(lookup_arr[0]["in_library"], true);
    assert_eq!(lookup_arr[0]["has_file"], true);
    assert_eq!(lookup_arr[0]["media_item_id"], m1_id);

    // 3. GET /api/v1/library/files returns absolute path + audio/subtitle tracks
    let files_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/files?page=1&page_size=10")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(files_res.status(), StatusCode::OK);
    let files_json = body_json(files_res).await;
    assert_eq!(files_json["meta"]["total"], 1);
    assert_eq!(files_json["data"][0]["title"], "The Matrix");
    assert!(
        files_json["data"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("The Matrix (1999)/The Matrix (1999).mkv")
    );
    assert_eq!(files_json["data"][0]["subtitle_languages"], json!(["en", "es"]));

    // 4. Episodes list + bulk monitoring toggle
    let eps_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items/{tv_id}/episodes"))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(eps_res.status(), StatusCode::OK);
    let eps_json = body_json(eps_res).await;
    assert_eq!(eps_json.as_array().unwrap().len(), 1);
    assert_eq!(eps_json[0]["monitored"], true);

    let mon_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/v1/library/episodes/monitoring")
                .header(header::AUTHORIZATION, &bearer)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "episode_ids": [ep1_id], "monitored": false }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mon_res.status(), StatusCode::OK);
    assert_eq!(body_json(mon_res).await["updated"], 1);

    // 5. Wanted missing (Interstellar is missing; Pilot was just unmonitored!)
    let missing_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/wanted/missing")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_res.status(), StatusCode::OK);
    let missing_json = body_json(missing_res).await;
    assert_eq!(missing_json["meta"]["total"], 1);
    assert_eq!(missing_json["data"][0]["title"], "Interstellar");

    // 6. Tags CRUD + rename propagation
    let create_tag_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/tags")
                .header(header::AUTHORIZATION, &bearer)
                .header("content-type", "application/json")
                .body(Body::from(json!({ "name": "anime-hd" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_tag_res.status(), StatusCode::CREATED);

    let rename_tag_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/v1/tags/sci-fi")
                .header(header::AUTHORIZATION, &bearer)
                .header("content-type", "application/json")
                .body(Body::from(json!({ "name": "scifi" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rename_tag_res.status(), StatusCode::OK);
    let renamed = body_json(rename_tag_res).await;
    assert_eq!(renamed["name"], "scifi");
    assert_eq!(renamed["media_items"], 2);

    let del_tag_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/v1/tags/scifi")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_tag_res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn arr_v3_put_body_id_queue_details_and_delete_media_file_work() {
    use chrono::Utc;
    use marquee::db::entities::media_files;
    use marquee::routes::arr_v3::uuid_to_arr_id;
    use sea_orm::{ActiveModelTrait, EntityTrait, Set};

    let app = TestApp::new().await;
    let (_cookie, admin_key) = setup_admin_and_create_api_key(&app, "arr-fixes", None).await;

    let media_dir = tempfile::tempdir().unwrap();
    let lib_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header("x-api-key", &admin_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "name": "Movies", "media_type": "movies" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lib_res.status(), StatusCode::CREATED);
    let lib_id = body_json(lib_res).await["id"].as_str().unwrap().to_string();

    let rf_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/root-folders"))
                .header("x-api-key", &admin_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "path": media_dir.path().to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rf_res.status(), StatusCode::CREATED);

    // 1. Add movie, then update via PUT /radarr/api/v3/movie (ID in body, Seerr/Maintainerr pattern)
    let add_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/movie")
                .header("x-api-key", &admin_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "title": "Dune",
                        "tmdbId": 438631,
                        "year": 2021,
                        "rootFolderPath": media_dir.path().to_string_lossy(),
                        "monitored": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_res.status(), StatusCode::CREATED);
    let movie_id = body_json(add_res).await["id"].as_i64().unwrap();

    let put_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/radarr/api/v3/movie")
                .header("x-api-key", &admin_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "id": movie_id, "monitored": false }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_res.status(), StatusCode::OK);
    assert_eq!(body_json(put_res).await["monitored"], false);

    // 2. GET /radarr/api/v3/queue/details returns a bare JSON array (Homepage widget pattern)
    let qd_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/queue/details")
                .header("x-api-key", &admin_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(qd_res.status(), StatusCode::OK);
    assert!(body_json(qd_res).await.is_array());

    // 3. DELETE /radarr/api/v3/moviefile/{id} removes the file row (Maintainerr pattern)
    let vts = marquee::db::entities::version_targets::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    let vt_id = vts[0].id.clone();
    let mf_uuid = "mf-arr-delete-test".to_string();
    media_files::ActiveModel {
        id: Set(mf_uuid.clone()),
        version_target_id: Set(vt_id),
        episode_id: Set(None),
        relative_path: Set("Dune (2021)/Dune (2021).mkv".to_string()),
        size_bytes: Set(1024),
        resolution: Set(None),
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
        discovered_at: Set(Utc::now().fixed_offset()),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let mf_arr_id = uuid_to_arr_id(&mf_uuid);
    let del_mf = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/radarr/api/v3/moviefile/{mf_arr_id}"))
                .header("x-api-key", &admin_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_mf.status(), StatusCode::OK);
    assert!(
        media_files::Entity::find_by_id(&mf_uuid)
            .one(&app.state.db)
            .await
            .unwrap()
            .is_none()
    );
}
