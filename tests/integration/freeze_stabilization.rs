use axum::{
    Json, Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
    routing::get,
};
use crate::common::{TestApp, body_json, extract_cookie_pair};
use marquee::{
    db::{
        entities::{import_exclusions, version_target_episodes},
        settings_store::set_setting,
    },
    library::tmdb::{SETTING_TMDB_API_KEY, SETTING_TMDB_BASE_URL},
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tower::ServiceExt;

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

async fn api_request(
    app: &TestApp,
    cookie: &str,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header("x-requested-with", "Marquee");
    let req_body = if let Some(json_body) = body {
        builder = builder.header("content-type", "application/json");
        Body::from(json_body.to_string())
    } else {
        Body::empty()
    };
    let res = app
        .router
        .clone()
        .oneshot(builder.body(req_body).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let parsed = if status == StatusCode::NO_CONTENT {
        Value::Null
    } else {
        body_json(res).await
    };
    (status, parsed)
}

async fn start_mock_tmdb_for_collections_and_tv() -> String {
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
                    "belongs_to_collection": {"id": 87359, "name": "Mission: Impossible Collection"}
                }))
            }),
        )
        .route(
            "/movie/575265",
            get(|| async {
                Json(json!({
                    "id": 575265,
                    "title": "Mission: Impossible - The Final Reckoning",
                    "release_date": "2025-05-23",
                    "overview": "The final chapter.",
                    "status": "Released",
                    "runtime": 169,
                    "imdb_id": "tt9603208",
                    "genres": [{"name": "Action"}],
                    "external_ids": {"imdb_id": "tt9603208"},
                    "belongs_to_collection": {"id": 87359, "name": "Mission: Impossible Collection"}
                }))
            }),
        )
        .route(
            "/collection/87359",
            get(|| async {
                Json(json!({
                    "id": 87359,
                    "name": "Mission: Impossible Collection",
                    "overview": "IMF espionage franchise.",
                    "poster_path": "/mi-poster.jpg",
                    "backdrop_path": "/mi-backdrop.jpg",
                    "parts": [
                        {
                            "id": 575264,
                            "title": "Mission: Impossible - Dead Reckoning",
                            "release_date": "2023-07-08",
                            "overview": "Ethan Hunt races against time.",
                            "poster_path": "/dr.jpg"
                        },
                        {
                            "id": 575265,
                            "title": "Mission: Impossible - The Final Reckoning",
                            "release_date": "2025-05-23",
                            "overview": "The final chapter.",
                            "poster_path": "/fr.jpg"
                        }
                    ]
                }))
            }),
        )
        .route(
            "/tv/1399",
            get(|| async {
                Json(json!({
                    "id": 1399,
                    "name": "Season Pass Alpha",
                    "first_air_date": "2020-01-01",
                    "overview": "Alpha test series.",
                    "status": "Returning Series",
                    "episode_run_time": [45],
                    "genres": [{"name": "Drama"}],
                    "external_ids": {"tvdb_id": 121361, "imdb_id": "tt0944947"},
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
                        {"season_number": 1, "episode_number": 1, "name": "Pilot", "air_date": "2020-01-01", "runtime": 45},
                        {"season_number": 1, "episode_number": 2, "name": "Ep 2", "air_date": "2020-01-08", "runtime": 45}
                    ]
                }))
            }),
        )
        .route(
            "/tv/1399/season/2",
            get(|| async {
                Json(json!({
                    "episodes": [
                        {"season_number": 2, "episode_number": 1, "name": "S2 Premiere", "air_date": "2022-01-01", "runtime": 48}
                    ]
                }))
            }),
        )
        .route(
            "/tv/1400",
            get(|| async {
                Json(json!({
                    "id": 1400,
                    "name": "Season Pass Beta",
                    "first_air_date": "2021-01-01",
                    "overview": "Beta test series.",
                    "status": "Ended",
                    "episode_run_time": [40],
                    "genres": [{"name": "Sci-Fi"}],
                    "external_ids": {"tvdb_id": 222222, "imdb_id": "tt2222222"},
                    "seasons": [
                        {"season_number": 1, "name": "Season 1", "air_date": "2021-01-01"}
                    ]
                }))
            }),
        )
        .route(
            "/tv/1400/season/1",
            get(|| async {
                Json(json!({
                    "episodes": [
                        {"season_number": 1, "episode_number": 1, "name": "Beta Pilot", "air_date": "2021-01-01", "runtime": 40}
                    ]
                }))
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn collections_sync_monitor_and_add_missing_end_to_end() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock_tmdb = start_mock_tmdb_for_collections_and_tv().await;

    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_API_KEY,
        "test-tmdb-key",
        true,
    )
    .await
    .unwrap();
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_BASE_URL,
        &mock_tmdb,
        false,
    )
    .await
    .unwrap();

    let media_dir = TempDir::new().unwrap();
    let (status, lib) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/libraries",
        Some(json!({
            "name": "Movies",
            "media_type": "movies",
            "root_paths": [media_dir.path().to_string_lossy()]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let lib_id = lib["id"].as_str().unwrap().to_string();

    // Add first movie in the collection
    let (status, added_movie) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/library/items",
        Some(json!({
            "tmdb_id": 575264,
            "media_type": "movies",
            "monitored": true,
            "targets": [{ "library_id": lib_id }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "add movie failed: {added_movie}");
    assert_eq!(added_movie["collection_tmdb_id"], 87359);

    // Sync collections (verifies library.manage permission works on mutations)
    let (status, sync_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/collections/sync",
        Some(json!({ "include_unmonitored": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sync failed: {sync_res}");
    assert_eq!(sync_res["discovered"], 1);
    assert_eq!(sync_res["synced"], 1);

    // List collections and verify counts
    let (status, cols) = api_request(&app, &cookie, Method::GET, "/api/v1/collections", None).await;
    assert_eq!(status, StatusCode::OK);
    let arr = cols.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    let col_id = arr[0]["id"].as_str().unwrap().to_string();
    assert_eq!(arr[0]["tmdb_id"], 87359);
    assert_eq!(arr[0]["total_parts"], 2);
    assert_eq!(arr[0]["in_library_count"], 1);
    assert_eq!(arr[0]["missing_count"], 1);

    // Update collection settings
    let (status, updated) = api_request(
        &app,
        &cookie,
        Method::PUT,
        &format!("/api/v1/collections/{col_id}"),
        Some(json!({
            "monitored": true,
            "minimum_availability": "in_cinemas",
            "search_on_add": false
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "update failed: {updated}");
    assert_eq!(updated["monitored"], true);
    assert_eq!(updated["minimum_availability"], "in_cinemas");

    // Add missing sequel via collection endpoint
    let (status, added_missing) = api_request(
        &app,
        &cookie,
        Method::POST,
        &format!("/api/v1/collections/{col_id}/add-missing"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "add-missing failed: {added_missing}");
    let added_arr = added_missing.as_array().unwrap();
    assert_eq!(added_arr.len(), 1);
    assert_eq!(added_arr[0]["tmdb_id"], 575265);

    // Verify collection now shows both parts in library
    let (status, cols_after) =
        api_request(&app, &cookie, Method::GET, "/api/v1/collections", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cols_after[0]["in_library_count"], 2);
    assert_eq!(cols_after[0]["missing_count"], 0);
}

#[tokio::test]
async fn release_profiles_crud_arr_v3_and_backup_restore() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Validation: empty required & ignored rejected
    let (status, _) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/indexers/release-profiles",
        Some(json!({
            "name": "Empty Profile",
            "required": [],
            "ignored": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Validation: invalid regex rejected
    let (status, _) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/indexers/release-profiles",
        Some(json!({
            "name": "Bad Regex",
            "required": ["/[unclosed/"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Create valid release profile
    let (status, created) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/indexers/release-profiles",
        Some(json!({
            "name": "Anime SubsPlease Guard",
            "enabled": true,
            "required": ["SubsPlease", "/1080p/i"],
            "ignored": ["CAM", "/\\bTS\\b/i"],
            "tags": ["anime"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create failed: {created}");
    let rp_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["name"], "Anime SubsPlease Guard");
    assert_eq!(created["required"].as_array().unwrap().len(), 2);
    assert_eq!(created["ignored"].as_array().unwrap().len(), 2);

    // Update release profile
    let (status, updated) = api_request(
        &app,
        &cookie,
        Method::PUT,
        &format!("/api/v1/indexers/release-profiles/{rp_id}"),
        Some(json!({
            "name": "Anime Preferred",
            "enabled": true,
            "required": ["SubsPlease"],
            "ignored": ["CAM"],
            "tags": ["anime", "subbed"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "update failed: {updated}");
    assert_eq!(updated["name"], "Anime Preferred");
    assert_eq!(updated["tags"].as_array().unwrap().len(), 2);

    // Verify Arr v3 /api/v3/releaseprofile exposes it (using an API key)
    let (status, key_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/security/api-keys",
        Some(json!({ "name": "Arr v3 test key" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let api_key = key_res["raw_key"].as_str().unwrap().to_string();

    let arr_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v3/releaseprofile")
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(arr_res.status(), StatusCode::OK);
    let arr_body = body_json(arr_res).await;
    let arr_list = arr_body.as_array().unwrap();
    assert_eq!(arr_list.len(), 1);
    assert_eq!(arr_list[0]["name"], "Anime Preferred");

    // Create a config backup, delete the release profile, then restore and confirm round-trip
    let (status, backup_res) =
        api_request(&app, &cookie, Method::POST, "/api/v1/system/backups", None).await;
    assert_eq!(status, StatusCode::CREATED, "backup failed: {backup_res}");
    let filename = backup_res["filename"].as_str().unwrap().to_string();

    let (status, _) = api_request(
        &app,
        &cookie,
        Method::DELETE,
        &format!("/api/v1/indexers/release-profiles/{rp_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, list_empty) = api_request(
        &app,
        &cookie,
        Method::GET,
        "/api/v1/indexers/release-profiles",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(list_empty.as_array().unwrap().is_empty());

    let (status, restore_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        &format!("/api/v1/system/backups/{filename}/restore"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "restore failed: {restore_res}");
    assert_eq!(restore_res["restored_release_profiles"], 1);

    let (status, list_restored) = api_request(
        &app,
        &cookie,
        Method::GET,
        "/api/v1/indexers/release-profiles",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let restored_arr = list_restored.as_array().unwrap();
    assert_eq!(restored_arr.len(), 1);
    assert_eq!(restored_arr[0]["id"], rp_id);
    assert_eq!(restored_arr[0]["name"], "Anime Preferred");
}

#[tokio::test]
async fn mass_edit_and_season_pass_bulk_operations() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock_tmdb = start_mock_tmdb_for_collections_and_tv().await;

    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_API_KEY,
        "test-tmdb-key",
        true,
    )
    .await
    .unwrap();
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_BASE_URL,
        &mock_tmdb,
        false,
    )
    .await
    .unwrap();

    let tv_dir = TempDir::new().unwrap();
    let (status, lib) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/libraries",
        Some(json!({
            "name": "TV Shows",
            "media_type": "tv",
            "root_paths": [tv_dir.path().to_string_lossy()]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let lib_id = lib["id"].as_str().unwrap().to_string();

    // Fetch a seeded quality profile ID to assign during bulk edit
    let (status, profiles) =
        api_request(&app, &cookie, Method::GET, "/api/v1/quality/profiles", None).await;
    assert_eq!(status, StatusCode::OK);
    let qp_id = profiles
        .as_array()
        .unwrap()
        .first()
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Add two TV series
    let (status, s1) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/library/items",
        Some(json!({
            "tmdb_id": 1399,
            "media_type": "tv",
            "monitored": true,
            "targets": [{ "library_id": lib_id, "monitor_preset": "all" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "add s1 failed: {s1}");
    let s1_id = s1["id"].as_str().unwrap().to_string();

    let (status, s2) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/library/items",
        Some(json!({
            "tmdb_id": 1400,
            "media_type": "tv",
            "monitored": true,
            "targets": [{ "library_id": lib_id, "monitor_preset": "all" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "add s2 failed: {s2}");
    let s2_id = s2["id"].as_str().unwrap().to_string();

    // Bulk edit: unmonitor, assign profile, add tags, and apply Season Pass `latest_season`
    let (status, bulk_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/library/items/bulk-edit",
        Some(json!({
            "media_item_ids": [s1_id, s2_id],
            "monitored": false,
            "quality_profile_id": qp_id,
            "tag_mode": "add",
            "tags": ["favorite", "hd"],
            "monitor_preset": "latest_season"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "bulk edit failed: {bulk_res}");
    assert_eq!(bulk_res["updated_items"], 2);
    assert!(bulk_res["updated_targets"].as_u64().unwrap() >= 2);
    assert_eq!(bulk_res["deleted_items"], 0);

    // Verify item 1 updated fields and Season Pass monitoring (Season 1 unmonitored, Season 2 monitored)
    let (status, detail1) = api_request(
        &app,
        &cookie,
        Method::GET,
        &format!("/api/v1/library/items/{s1_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail1["versions"][0]["monitored"], false);
    assert_eq!(detail1["versions"][0]["quality_profile_id"], qp_id);
    let tags1: Vec<String> = detail1["tags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    assert!(tags1.contains(&"favorite".to_string()));
    assert!(tags1.contains(&"hd".to_string()));

    let target1_id = detail1["versions"][0]["id"].as_str().unwrap();
    let vte_rows = version_target_episodes::Entity::find()
        .filter(version_target_episodes::Column::VersionTargetId.eq(target1_id))
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(vte_rows.len(), 3);
    let monitored_count = vte_rows.iter().filter(|r| r.monitored).count();
    assert_eq!(
        monitored_count, 1,
        "latest_season should monitor only Season 2's episode"
    );

    // Bulk remove a tag from item 1
    let (status, _) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/library/items/bulk-edit",
        Some(json!({
            "media_item_ids": [s1_id],
            "tag_mode": "remove",
            "tags": ["favorite"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, detail1_after) = api_request(
        &app,
        &cookie,
        Method::GET,
        &format!("/api/v1/library/items/{s1_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tags1_after: Vec<String> = detail1_after["tags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    assert!(!tags1_after.contains(&"favorite".to_string()));
    assert!(tags1_after.contains(&"hd".to_string()));

    // Bulk delete item 2 with import exclusion
    let (status, del_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/library/items/bulk-edit",
        Some(json!({
            "media_item_ids": [s2_id],
            "delete": true,
            "delete_files": false,
            "add_exclusion": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "bulk delete failed: {del_res}");
    assert_eq!(del_res["deleted_items"], 1);

    let exclusions = import_exclusions::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert!(
        exclusions.iter().any(|e| e.tmdb_id == 1400),
        "expected import exclusion for deleted series 1400"
    );
}

#[tokio::test]
async fn release_profiles_filter_indexer_search_results() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Spin up a mock Torznab indexer returning 3 releases
    let torznab_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>[SubsPlease] Test Movie 2024 (1080p) [WEB-DL].mkv</title>
      <guid>guid-good-1</guid>
      <link>http://127.0.0.1/download/1.torrent</link>
      <size>2500000000</size>
      <pubDate>Mon, 01 Jan 2026 00:00:00 +0000</pubDate>
      <torznab:attr name="seeders" value="50"/>
      <torznab:attr name="peers" value="55"/>
    </item>
    <item>
      <title>[SubsPlease] Test Movie 2024 CAM (1080p).mkv</title>
      <guid>guid-cam-2</guid>
      <link>http://127.0.0.1/download/2.torrent</link>
      <size>1500000000</size>
      <pubDate>Mon, 01 Jan 2026 00:00:00 +0000</pubDate>
      <torznab:attr name="seeders" value="40"/>
      <torznab:attr name="peers" value="45"/>
    </item>
    <item>
      <title>[OtherGroup] Test Movie 2024 (1080p) [WEB-DL].mkv</title>
      <guid>guid-other-3</guid>
      <link>http://127.0.0.1/download/3.torrent</link>
      <size>2400000000</size>
      <pubDate>Mon, 01 Jan 2026 00:00:00 +0000</pubDate>
      <torznab:attr name="seeders" value="60"/>
      <torznab:attr name="peers" value="65"/>
    </item>
  </channel>
</rss>"#;

    let idx_router = Router::new().route(
        "/api",
        get(move || {
            let xml = torznab_xml.to_string();
            async move { ([(header::CONTENT_TYPE, "application/xml")], xml) }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let idx_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, idx_router).await.unwrap();
    });

    // Register Torznab indexer
    let (status, idx_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/indexers",
        Some(json!({
            "name": "Mock Torznab",
            "protocol": "torznab",
            "base_url": format!("http://{idx_addr}"),
            "api_key": "dummy-key",
            "enabled": true,
            "enable_interactive_search": true,
            "categories": [2000]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create indexer failed: {idx_res}");

    // Create global Release Profile requiring SubsPlease and rejecting CAM
    let (status, rp_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/indexers/release-profiles",
        Some(json!({
            "name": "SubsPlease Only No CAM",
            "enabled": true,
            "required": ["SubsPlease"],
            "ignored": ["/\\bCAM\\b/i"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create rp failed: {rp_res}");

    let (status, profiles) =
        api_request(&app, &cookie, Method::GET, "/api/v1/quality/profiles", None).await;
    assert_eq!(status, StatusCode::OK);
    let qp_id = profiles.as_array().unwrap()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Run search and confirm release profile rejections apply
    let (status, search_res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/indexers/search",
        Some(json!({
            "query": "Test Movie 2024",
            "search_type": "movie",
            "quality_profile_id": qp_id
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "search failed: {search_res}");
    let releases = search_res["releases"].as_array().unwrap();
    assert_eq!(releases.len(), 3);

    let find_rel = |needle: &str| {
        releases
            .iter()
            .find(|r| r["release"]["title"].as_str().unwrap_or("").contains(needle))
            .expect("release present")
    };

    let good = find_rel("[SubsPlease] Test Movie 2024 (1080p)");
    let cam = find_rel("CAM");
    let other = find_rel("[OtherGroup]");

    assert_eq!(good["accepted"], true, "good release should be accepted: {good}");
    assert_eq!(cam["accepted"], false, "CAM release should be rejected: {cam}");
    assert_eq!(other["accepted"], false, "OtherGroup release should be rejected: {other}");
}

#[tokio::test]
async fn read_only_safe_mode_blocks_destructive_disk_operations() {
    let app = TestApp::with_read_only().await;
    let cookie = setup_admin(&app).await;

    // Health check reports Read-Only Safe Mode active
    let (status, health) =
        api_request(&app, &cookie, Method::GET, "/api/v1/system/health", None).await;
    assert_eq!(status, StatusCode::OK);
    let issues = health["issues"].as_array().unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i["source"].as_str().unwrap_or("").contains("ReadOnly")),
        "expected ReadOnlyModeCheck health issue: {health}"
    );

    // Bulk edit with delete_files=true is blocked with 403 Forbidden
    let (status, res) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/library/items/bulk-edit",
        Some(json!({
            "media_item_ids": ["nonexistent-id"],
            "delete": true,
            "delete_files": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "expected 403 in read-only mode: {res}");
}

#[tokio::test]
async fn openapi_spec_and_explorer_work_under_subpath() {
    let app = TestApp::with_options(Some("https://media.example.com/marquee"), None, 100).await;

    // OpenAPI 3.1 JSON under subpath
    let spec_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/marquee/api/v1/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(spec_res.status(), StatusCode::OK);
    let spec = body_json(spec_res).await;
    assert_eq!(spec["info"]["title"], "Marquee API");
    assert!(spec["paths"]["/api/v1/collections"].is_object());
    assert!(spec["paths"]["/api/v1/indexers/release-profiles"].is_object());

    // Interactive explorer HTML injects marquee-base subpath
    let docs_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/marquee/api/docs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(docs_res.status(), StatusCode::OK);
    let docs_bytes = http_body_util::BodyExt::collect(docs_res.into_body())
        .await
        .unwrap()
        .to_bytes();
    let docs_html = String::from_utf8_lossy(&docs_bytes);
    assert!(docs_html.contains(r#"<meta name="marquee-base" content="/marquee" />"#));
    assert!(docs_html.contains(r#"<script src="/marquee/api/docs/app.js"></script>"#));

    // Same-origin JS script loads cleanly
    let js_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/marquee/api/docs/app.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(js_res.status(), StatusCode::OK);
}

#[tokio::test]
async fn simple_lifecycle_anime_autoseed_and_bad_groups_feed() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Creating an Anime library auto-seeds the curated anime Simple Lifecycle profiles
    let anime_dir = TempDir::new().unwrap();
    let (status, lib) = api_request(
        &app,
        &cookie,
        Method::POST,
        "/api/v1/libraries",
        Some(json!({
            "name": "Anime",
            "media_type": "anime",
            "root_paths": [anime_dir.path().to_string_lossy()]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create anime lib failed: {lib}");

    let (status, profiles) =
        api_request(&app, &cookie, Method::GET, "/api/v1/quality/profiles", None).await;
    assert_eq!(status, StatusCode::OK);
    let profile_names: Vec<&str> = profiles
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert!(
        profile_names
            .iter()
            .any(|n| n.to_ascii_lowercase().contains("anime")),
        "expected auto-seeded anime quality profile in {profile_names:?}"
    );

    // Bad-groups feed GET + PUT custom source persistence
    let (status, feed) =
        api_request(&app, &cookie, Method::GET, "/api/v1/quality/bad-groups", None).await;
    assert_eq!(status, StatusCode::OK, "get bad-groups failed: {feed}");
    assert!(feed["groups"].is_array());

    let (status, updated_feed) = api_request(
        &app,
        &cookie,
        Method::PUT,
        "/api/v1/quality/bad-groups",
        Some(json!({
            "source": "both",
            "custom_additions": ["TestBadGrp"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "update bad-groups failed: {updated_feed}");
    assert_eq!(updated_feed["source"], "both");
}

#[tokio::test]
async fn csrf_https_proxy_scheme_mismatch_returns_actionable_hint() {
    let app = TestApp::new().await;

    // Same host over HTTPS behind an untrusted HTTP proxy -> 403 with PUBLIC_URL / TRUSTED_PROXIES hint
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::HOST, "marquee.example.com")
                .header(header::ORIGIN, "https://marquee.example.com")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "username": "admin", "password": "supersecurepassword" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let body = body_json(res).await;
    let err_msg = body["error"].as_str().unwrap_or("");
    assert!(err_msg.contains("PUBLIC_URL=https://marquee.example.com"), "got: {err_msg}");
    assert!(err_msg.contains("TRUSTED_PROXIES"), "got: {err_msg}");

    // Truly different origin -> 403 without the proxy hint
    let evil_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::HOST, "marquee.example.com")
                .header(header::ORIGIN, "https://evil.example.com")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "username": "admin", "password": "supersecurepassword" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(evil_res.status(), StatusCode::FORBIDDEN);
    let evil_body = body_json(evil_res).await;
    let evil_msg = evil_body["error"].as_str().unwrap_or("");
    assert!(evil_msg.contains("Cross-origin request rejected"), "got: {evil_msg}");
    assert!(!evil_msg.contains("PUBLIC_URL"), "unexpected proxy hint: {evil_msg}");
}
