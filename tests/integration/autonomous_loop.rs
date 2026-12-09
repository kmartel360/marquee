use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::Utc;
use crate::common::{TestApp, extract_cookie_pair};
use marquee::{
    automation::config::{AutomationConfig, save_automation_config, save_cross_seed_api_key},
    db::entities::{
        activity_history, delay_profiles, download_blocklist, download_clients, episodes,
        indexers, libraries, media_files, media_items, media_servers, notification_channels,
        pending_delayed_grabs, quality_profiles, root_folders, seasons, tracked_downloads,
        version_targets,
    },
    downloads::manager::{GrabReleaseRequest, grab_release},
    indexers::search::{InteractiveSearchRequest, run_automatic_search, run_interactive_search},
    library::{
        media_management::{MediaManagementConfig, save_config as save_mm_config},
        tvmaze,
    },
};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, Request as WireRequest, Respond, ResponseTemplate,
    matchers::{body_string_contains, header as header_matcher, method, path, query_param},
};

struct MovieFixture {
    _root_dir: TempDir,
    root_path: PathBuf,
    media_item_id: String,
    version_target_id: String,
}

async fn create_movie_fixture(app: &TestApp, title: &str, year: i32) -> MovieFixture {
    let root_dir = TempDir::new().expect("create root tempdir");
    let root_path = root_dir.path().to_path_buf();
    let now = Utc::now().fixed_offset();

    // Disable ffprobe in tests so we don't depend on real media streams
    let mm = MediaManagementConfig {
        use_ffprobe: false,
        use_hardlinks: true,
        ..Default::default()
    };
    save_mm_config(&app.state.db, &app.state.secret_key, &mm)
        .await
        .expect("save mm config");

    let lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(lib_id.clone()),
        name: Set(format!("Movies {}", &lib_id[..6])),
        media_type: Set("movies".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_monitor_preset: Set("all".to_string()),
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
    .expect("insert library");

    let root_id = Uuid::new_v4().to_string();
    root_folders::ActiveModel {
        id: Set(root_id.clone()),
        library_id: Set(lib_id.clone()),
        path: Set(root_path.to_string_lossy().to_string()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .expect("insert root folder");

    let media_item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(media_item_id.clone()),
        media_type: Set("movies".to_string()),
        tmdb_id: Set(Some(693134)),
        tvdb_id: Set(None),
        imdb_id: Set(Some("tt15239678".to_string())),
        title: Set(title.to_string()),
        sort_title: Set(title.to_ascii_lowercase()),
        year: Set(Some(year)),
        overview: Set(None),
        status: Set("released".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(166)),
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
        tags_json: Set("[]".to_string()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .expect("insert media item");

    let version_target_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(version_target_id.clone()),
        media_item_id: Set(media_item_id.clone()),
        library_id: Set(lib_id),
        root_folder_id: Set(root_id),
        label: Set("Default".to_string()),
        folder_path: Set(root_path.to_string_lossy().to_string()),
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
    .expect("insert version target");

    MovieFixture {
        _root_dir: root_dir,
        root_path,
        media_item_id,
        version_target_id,
    }
}

async fn insert_qbit_client(app: &TestApp, base_url: &str) -> String {
    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();
    download_clients::ActiveModel {
        id: Set(id.clone()),
        name: Set(format!("qBit {}", &id[..6])),
        client_type: Set("qbittorrent".to_string()),
        protocol: Set("torrent".to_string()),
        base_url: Set(base_url.to_string()),
        username: Set(None),
        secret_enc: Set(None),
        category_movies: Set("marquee-movies".to_string()),
        category_tv: Set("marquee-tv".to_string()),
        category_anime: Set("marquee-anime".to_string()),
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
    .expect("insert qbit client");
    id
}

async fn insert_sab_client(app: &TestApp, base_url: &str) -> String {
    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();
    let key_enc = app
        .state
        .secret_key
        .encrypt("sab-test-key")
        .expect("encrypt key");
    download_clients::ActiveModel {
        id: Set(id.clone()),
        name: Set(format!("SAB {}", &id[..6])),
        client_type: Set("sabnzbd".to_string()),
        protocol: Set("usenet".to_string()),
        base_url: Set(base_url.to_string()),
        username: Set(None),
        secret_enc: Set(Some(key_enc)),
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
    .expect("insert sab client");
    id
}

async fn insert_torznab_indexer(
    app: &TestApp,
    base_url: &str,
    seed_ratio_limit: Option<f64>,
    seed_time_limit_mins: Option<i32>,
) -> String {
    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();
    indexers::ActiveModel {
        id: Set(id.clone()),
        name: Set(format!("PrivateTracker {}", &id[..6])),
        protocol: Set("torznab".to_string()),
        base_url: Set(base_url.to_string()),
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
        seed_ratio_limit: Set(seed_ratio_limit),
        seed_time_limit_mins: Set(seed_time_limit_mins),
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
    .expect("insert indexer");
    id
}

struct DynamicJsonResponder {
    state: Arc<std::sync::RwLock<serde_json::Value>>,
}

impl Respond for DynamicJsonResponder {
    fn respond(&self, _request: &WireRequest) -> ResponseTemplate {
        let val = self.state.read().unwrap().clone();
        ResponseTemplate::new(200).set_body_json(val)
    }
}

#[tokio::test]
async fn torrent_happy_path_seed_limits_hardlink_import_and_post_seed_cleanup() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Dune Part Two", 2024).await;

    // Create download dir inside same filesystem as root_path so hardlink succeeds
    let dl_dir = fixture.root_path.join("_downloads_sim");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let release_title = "Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.H265-GRP";
    let src_file = dl_dir.join(format!("{release_title}.mkv"));
    std::fs::write(&src_file, b"fake-mkv-payload-for-hardlink-test").unwrap();

    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let indexer_id = insert_torznab_indexer(&app, &mock.uri(), Some(2.0), Some(10080)).await;

    // Configure Plex media server + Webhook notification channel
    let now = Utc::now().fixed_offset();
    let plex_token_enc = app.state.secret_key.encrypt("plex-tok").unwrap();
    media_servers::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("Test Plex".to_string()),
        server_type: Set("plex".to_string()),
        base_url: Set(format!("{}/plex", mock.uri())),
        api_token_enc: Set(Some(plex_token_enc)),
        allow_insecure_tls: Set(false),
        enabled: Set(true),
        notify_on_import: Set(true),
        notify_on_upgrade: Set(true),
        notify_on_rename: Set(true),
        notify_on_delete: Set(true),
        path_mappings_json: Set("[]".to_string()),
        server_name: Set(None),
        server_version: Set(None),
        last_status: Set(None),
        last_error: Set(None),
        last_synced_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    notification_channels::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("Test Webhook".to_string()),
        channel_type: Set("webhook".to_string()),
        enabled: Set(true),
        allow_insecure_tls: Set(false),
        on_grab: Set(true),
        on_import: Set(true),
        on_upgrade: Set(true),
        on_rename: Set(true),
        on_delete: Set(false),
        on_download_failed: Set(true),
        on_health_issue: Set(true),
        config_json: Set(json!({ "url": format!("{}/webhook", mock.uri()) }).to_string()),
        secret_config_enc: Set(None),
        last_status: Set(None),
        last_error: Set(None),
        last_sent_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Mock qBit /torrents/add asserting multipart ratioLimit=2.00 and seedingTimeLimit=10080
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .and(body_string_contains("name=\"ratioLimit\""))
        .and(body_string_contains("2.00"))
        .and(body_string_contains("name=\"seedingTimeLimit\""))
        .and(body_string_contains("10080"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .expect(1)
        .mount(&mock)
        .await;

    // Dynamic qBit /torrents/info responder
    let qbit_state = Arc::new(std::sync::RwLock::new(json!([
        {
            "hash": "abc123hash",
            "name": release_title,
            "category": "marquee-movies",
            "state": "uploading",
            "size": 1024,
            "amount_left": 0,
            "progress": 1.0,
            "dlspeed": 0,
            "eta": 8640000,
            "ratio": 0.5,
            "seeding_time": 120,
            "content_path": src_file.to_string_lossy().to_string()
        }
    ])));
    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(DynamicJsonResponder {
            state: qbit_state.clone(),
        })
        .mount(&mock)
        .await;

    let delete_calls = Arc::new(AtomicUsize::new(0));
    let delete_calls_clone = delete_calls.clone();
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/delete"))
        .respond_with(move |_req: &WireRequest| {
            delete_calls_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    // Mock Plex sections + refresh
    Mock::given(method("GET"))
        .and(path("/plex/library/sections"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaContainer": {
                "Directory": [{
                    "key": "1",
                    "title": "Movies",
                    "type": "movie",
                    "Location": [{ "path": fixture.root_path.to_string_lossy().to_string() }]
                }]
            }
        })))
        .mount(&mock)
        .await;

    let plex_refreshes = Arc::new(AtomicUsize::new(0));
    let plex_refreshes_clone = plex_refreshes.clone();
    Mock::given(method("GET"))
        .and(path("/plex/library/sections/1/refresh"))
        .respond_with(move |_req: &WireRequest| {
            plex_refreshes_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    let webhook_calls = Arc::new(AtomicUsize::new(0));
    let webhook_calls_clone = webhook_calls.clone();
    Mock::given(method("POST"))
        .and(path("/webhook"))
        .respond_with(move |_req: &WireRequest| {
            webhook_calls_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    // 1. Grab release with per-indexer seed limits
    let grab_res = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "torrent".to_string(),
            release_token: None,
            download_url: "magnet:?xt=urn:btih:abc123hash".to_string(),
            title: release_title.to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id.clone()),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            indexer_id: Some(indexer_id),
            indexer_name: Some("PrivateTracker".to_string()),
            quality: Some("WEBDL-2160p".to_string()),
            custom_format_score: Some(150),
            size_bytes: Some(1024),
        },
    )
    .await
    .expect("grab release");

    assert!(grab_res.external_id.is_none());
    // Grab notification is dispatched asynchronously in the background; wait briefly for delivery.
    for _ in 0..50 {
        if webhook_calls.load(Ordering::SeqCst) >= 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(webhook_calls.load(Ordering::SeqCst), 1); // Grab notification fired

    // 2. Run CDH while torrent is actively seeding at 100%
    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH #1");

    let tracked = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tracked.external_id.as_deref(), Some("abc123hash"));
    assert_eq!(tracked.state, "imported_seeding");
    assert!(tracked.imported_at.is_some());
    assert_eq!(
        delete_calls.load(Ordering::SeqCst),
        0,
        "torrent must NOT be deleted while still seeding"
    );
    // Media server refresh & notifications are dispatched asynchronously in the background; wait briefly for delivery.
    for _ in 0..100 {
        if plex_refreshes.load(Ordering::SeqCst) >= 1 && webhook_calls.load(Ordering::SeqCst) >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(plex_refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(webhook_calls.load(Ordering::SeqCst), 2); // Grab + Import

    // Verify media file exists in DB and on disk, and source still exists (hardlinked)
    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&fixture.version_target_id))
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(files.len(), 1);
    let dest_path = fixture.root_path.join(&files[0].relative_path);
    assert!(dest_path.is_file(), "imported media file should exist");
    assert!(src_file.is_file(), "seeding source file must remain intact");

    // 3. Flip mock qBit to pausedUP (seed ratio/time goal met) and run CDH again
    *qbit_state.write().unwrap() = json!([
        {
            "hash": "abc123hash",
            "name": release_title,
            "category": "marquee-movies",
            "state": "pausedUP",
            "size": 1024,
            "amount_left": 0,
            "progress": 1.0,
            "dlspeed": 0,
            "eta": 8640000,
            "ratio": 2.05,
            "seeding_time": 604800,
            "content_path": src_file.to_string_lossy().to_string()
        }
    ]);

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH #2");

    let tracked_after = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tracked_after.state, "imported");
    assert_eq!(delete_calls.load(Ordering::SeqCst), 1);
    assert!(
        dest_path.is_file(),
        "imported hardlink in library must remain intact after torrent cleanup"
    );

    // Check activity_history has both `grabbed` and `imported`
    let history = activity_history::Entity::find()
        .filter(activity_history::Column::TrackedDownloadId.eq(&grab_res.tracked_download_id))
        .all(&app.state.db)
        .await
        .unwrap();
    let event_types: Vec<&str> = history.iter().map(|h| h.event_type.as_str()).collect();
    assert!(event_types.contains(&"grabbed"));
    assert!(event_types.contains(&"imported"));
}

#[tokio::test]
async fn usenet_happy_path_move_import_and_cleanup() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Arrival", 2016).await;

    let dl_dir = fixture.root_path.join("_sab_complete");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let release_title = "Arrival.2016.1080p.BluRay.x264-GRP";
    let src_file = dl_dir.join(format!("{release_title}.mkv"));
    std::fs::write(&src_file, b"fake-usenet-mkv").unwrap();

    let client_id = insert_sab_client(&app, &format!("{}/sab", mock.uri())).await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "addurl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["SABnzbd_nzo_001"]
        })))
        .expect(1)
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "queue"))
        .and(query_param("name", "delete"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": true })))
        .mount(&mock)
        .await;

    let hist_deletes = Arc::new(AtomicUsize::new(0));
    let hist_deletes_clone = hist_deletes.clone();
    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "history"))
        .and(query_param("name", "delete"))
        .respond_with(move |_req: &WireRequest| {
            hist_deletes_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({ "status": true }))
        })
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "queue": { "kbpersec": "0", "slots": [] }
        })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "history"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "history": {
                "slots": [{
                    "nzo_id": "SABnzbd_nzo_001",
                    "name": release_title,
                    "category": "movies",
                    "status": "Completed",
                    "bytes": 1024,
                    "storage": dl_dir.to_string_lossy().to_string()
                }]
            }
        })))
        .mount(&mock)
        .await;

    let grab_res = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "usenet".to_string(),
            release_token: None,
            download_url: "https://nzb.example/arrival.nzb".to_string(),
            title: release_title.to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            indexer_id: None,
            indexer_name: Some("NZBGeek".to_string()),
            quality: Some("Bluray-1080p".to_string()),
            custom_format_score: Some(0),
            size_bytes: Some(1024),
        },
    )
    .await
    .expect("grab usenet");

    assert_eq!(grab_res.external_id.as_deref(), Some("SABnzbd_nzo_001"));

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH");

    let tracked = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tracked.state, "imported");
    assert_eq!(hist_deletes.load(Ordering::SeqCst), 1);

    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&fixture.version_target_id))
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(files.len(), 1);
    let dest_path = fixture.root_path.join(&files[0].relative_path);
    assert!(dest_path.is_file());
    assert!(!src_file.exists(), "usenet import should move the source file");
}

#[tokio::test]
async fn usenet_relinks_replaced_sabnzbd_nzo_id_and_wildcard_category() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(
        &app,
        "The Lord of the Rings: The Fellowship of the Ring",
        2001,
    )
    .await;

    let dl_dir = fixture.root_path.join("_sab_complete_relink");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let release_title = "The.Lord.of.the.Rings.The.Fellowship.of.the.Ring.2001.Extended.1080p.BluRay.10Bit.X265.DD.5.1-Chivaman";
    let src_file = dl_dir.join(format!("{release_title}.mkv"));
    std::fs::write(&src_file, b"fake-usenet-mkv").unwrap();

    let client_id = insert_sab_client(&app, &format!("{}/sab", mock.uri())).await;

    // SABnzbd `mode=addurl` returns a temporary URL-fetch nzo_id that gets replaced
    // with a different nzo_id once the NZB finishes loading, and falls back to `*` category
    // when the configured category doesn't exist in SABnzbd.
    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "addurl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["SABnzbd_nzo_urlfetch_tmp"]
        })))
        .expect(1)
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "queue"))
        .and(query_param("name", "delete"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": true })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "history"))
        .and(query_param("name", "delete"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": true })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "queue": { "kbpersec": "0", "slots": [] }
        })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "history"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "history": {
                "slots": [{
                    "nzo_id": "SABnzbd_nzo_actual_999",
                    "name": release_title,
                    "category": "*",
                    "status": "Completed",
                    "bytes": 2048,
                    "storage": src_file.to_string_lossy().to_string()
                }]
            }
        })))
        .mount(&mock)
        .await;

    let grab_res = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "usenet".to_string(),
            release_token: None,
            download_url: "https://nzb.example/lotr.nzb".to_string(),
            title: release_title.to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            indexer_id: None,
            indexer_name: Some("NZBGeek".to_string()),
            quality: Some("Bluray-1080p".to_string()),
            custom_format_score: Some(0),
            size_bytes: Some(2048),
        },
    )
    .await
    .expect("grab usenet");

    assert_eq!(grab_res.external_id.as_deref(), Some("SABnzbd_nzo_urlfetch_tmp"));

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH");

    let tracked = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tracked.external_id.as_deref(), Some("SABnzbd_nzo_actual_999"));
    assert_eq!(tracked.state, "imported");

    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&fixture.version_target_id))
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(files.len(), 1);
    assert!(!src_file.exists());
}

#[tokio::test]
async fn failed_download_blocklist_and_single_fallback_no_loop() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Interstellar", 2014).await;

    let _client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let _indexer_id = insert_torznab_indexer(&app, &format!("{}/torznab", mock.uri()), None, None).await;

    // Torznab feed with 3 releases ranked by seeders: A (50), B (30), C (10)
    let rss_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Interstellar.2014.1080p.WEB-DL-BAD1</title>
      <guid>guid-a</guid>
      <link>magnet:?xt=urn:btih:hasha</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="50"/>
    </item>
    <item>
      <title>Interstellar.2014.1080p.WEB-DL-BAD2</title>
      <guid>guid-b</guid>
      <link>magnet:?xt=urn:btih:hashb</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="30"/>
    </item>
    <item>
      <title>Interstellar.2014.1080p.WEB-DL-GOOD3</title>
      <guid>guid-c</guid>
      <link>magnet:?xt=urn:btih:hashc</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="10"/>
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/torznab/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss_xml))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/delete"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&mock)
        .await;

    let qbit_state = Arc::new(std::sync::RwLock::new(json!([])));
    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(DynamicJsonResponder {
            state: qbit_state.clone(),
        })
        .mount(&mock)
        .await;

    // 1. Initial automatic search grabs Release A
    let auto1 = run_automatic_search(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        &app.state.release_tokens,
        Some(&app.state.events),
        InteractiveSearchRequest {
            query: Some("Interstellar".to_string()),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            search_type: Some("movie".to_string()),
            season: None,
            episode: None,
            quality_profile_id: None,
            edition: None,
            categories: Vec::new(),
            limit: Some(20),
        },
    )
    .await
    .expect("auto search #1");

    let grabbed1 = auto1.grabbed.expect("should grab release A");
    assert_eq!(grabbed1.title, "Interstellar.2014.1080p.WEB-DL-BAD1");

    // 2. Flip Release A to failed in qBit and run CDH
    *qbit_state.write().unwrap() = json!([
        {
            "hash": "hasha",
            "name": "Interstellar.2014.1080p.WEB-DL-BAD1",
            "category": "marquee-movies",
            "state": "error",
            "size": 2000000000_i64,
            "amount_left": 2000000000_i64,
            "progress": 0.0,
            "dlspeed": 0,
            "eta": 0,
            "content_path": ""
        }
    ]);

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH after failure #1");

    // Verify Release A is failed, blocklisted, fallback_triggered == true
    let row_a = tracked_downloads::Entity::find_by_id(&grabbed1.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row_a.state, "failed");
    assert!(row_a.fallback_triggered);

    let blocklist = download_blocklist::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(blocklist.len(), 1);
    assert_eq!(blocklist[0].release_title, "Interstellar.2014.1080p.WEB-DL-BAD1");

    // Verify fallback grabbed Release B (skipping blocklisted A) and marked B with fallback_triggered = true
    let all_tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(all_tracked.len(), 2);
    let row_b = all_tracked
        .iter()
        .find(|t| t.id != row_a.id)
        .expect("fallback row B");
    assert_eq!(row_b.release_title, "Interstellar.2014.1080p.WEB-DL-BAD2");
    assert_eq!(row_b.state, "queued");
    assert!(row_b.fallback_triggered);

    // 3. Now flip Release B to failed as well and run CDH — must NOT grab Release C!
    *qbit_state.write().unwrap() = json!([
        {
            "hash": "hashb",
            "name": "Interstellar.2014.1080p.WEB-DL-BAD2",
            "category": "marquee-movies",
            "state": "error",
            "size": 2000000000_i64,
            "amount_left": 2000000000_i64,
            "progress": 0.0,
            "dlspeed": 0,
            "eta": 0,
            "content_path": ""
        }
    ]);

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH after failure #2");

    let all_tracked_after = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        all_tracked_after.len(),
        2,
        "second consecutive failure must NOT trigger another fallback grab"
    );
    let row_b_after = tracked_downloads::Entity::find_by_id(&row_b.id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row_b_after.state, "failed");

    let blocklist_after = download_blocklist::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(blocklist_after.len(), 2);
}

#[tokio::test]
async fn ambiguous_multi_file_movie_transitions_to_needs_manual_import() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Blade Runner 2049", 2017).await;

    let dl_dir = fixture.root_path.join("_ambiguous_dl");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let f1 = dl_dir.join("disc1.mkv");
    let f2 = dl_dir.join("disc2.mkv");
    std::fs::write(&f1, b"part1").unwrap();
    std::fs::write(&f2, b"part2").unwrap();

    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let release_title = "Blade.Runner.2049.2017.1080p.BluRay";

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "hash": "ambighash1",
                "name": release_title,
                "category": "marquee-movies",
                "state": "uploading",
                "size": 1000,
                "amount_left": 0,
                "progress": 1.0,
                "dlspeed": 0,
                "eta": 0,
                "content_path": dl_dir.to_string_lossy().to_string()
            }
        ])))
        .mount(&mock)
        .await;

    let grab_res = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "torrent".to_string(),
            release_token: None,
            download_url: "magnet:?xt=urn:btih:ambighash1".to_string(),
            title: release_title.to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            indexer_id: None,
            indexer_name: None,
            quality: Some("Bluray-1080p".to_string()),
            custom_format_score: None,
            size_bytes: Some(1000),
        },
    )
    .await
    .expect("grab");

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH");

    let tracked = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tracked.state, "needs_manual_import");
    assert!(
        tracked
            .status_message
            .as_deref()
            .unwrap_or("")
            .contains("2 video files")
    );

    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&fixture.version_target_id))
        .all(&app.state.db)
        .await
        .unwrap();
    assert!(files.is_empty(), "no files should be imported on ambiguity");
    assert!(f1.is_file());
    assert!(f2.is_file());
}

#[tokio::test]
async fn torrent_cache_to_array_relocation_before_hardlink_import() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Mad Max Fury Road", 2015).await;

    let cache_dir = fixture.root_path.join("_nvme_cache");
    let array_seed_dir = fixture.root_path.join("_array_seed");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::create_dir_all(&array_seed_dir).unwrap();

    let release_title = "Mad.Max.Fury.Road.2015.2160p.BluRay.x265-GRP";
    let cache_file = cache_dir.join(format!("{release_title}.mkv"));
    let array_file = array_seed_dir.join(format!("{release_title}.mkv"));
    std::fs::write(&cache_file, b"fake-4k-mkv").unwrap();

    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    // Configure seed_relocate_path on the client
    let client_row = download_clients::Entity::find_by_id(&client_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut active_client: download_clients::ActiveModel = client_row.into();
    active_client.seed_relocate_path = Set(Some(array_seed_dir.to_string_lossy().to_string()));
    active_client.update(&app.state.db).await.unwrap();

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    let set_loc_calls = Arc::new(AtomicUsize::new(0));
    let set_loc_clone = set_loc_calls.clone();
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/setLocation"))
        .and(body_string_contains("hashes=relochash1"))
        .respond_with(move |_req: &WireRequest| {
            set_loc_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    let qbit_state = Arc::new(std::sync::RwLock::new(json!([
        {
            "hash": "relochash1",
            "name": release_title,
            "category": "marquee-movies",
            "state": "uploading",
            "size": 2048,
            "amount_left": 0,
            "progress": 1.0,
            "dlspeed": 0,
            "eta": 0,
            "content_path": cache_file.to_string_lossy().to_string()
        }
    ])));
    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(DynamicJsonResponder {
            state: qbit_state.clone(),
        })
        .mount(&mock)
        .await;

    let grab_res = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "torrent".to_string(),
            release_token: None,
            download_url: "magnet:?xt=urn:btih:relochash1".to_string(),
            title: release_title.to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            indexer_id: None,
            indexer_name: None,
            quality: Some("Bluray-2160p".to_string()),
            custom_format_score: None,
            size_bytes: Some(2048),
        },
    )
    .await
    .expect("grab");

    // 1. CDH #1 triggers setLocation and moves state to relocating
    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("CDH #1");
    assert_eq!(set_loc_calls.load(Ordering::SeqCst), 1);
    let t1 = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(t1.state, "relocating");

    // 2. While client reports "moving", CDH #2 waits
    *qbit_state.write().unwrap() = json!([
        {
            "hash": "relochash1",
            "name": release_title,
            "category": "marquee-movies",
            "state": "moving",
            "size": 2048,
            "amount_left": 0,
            "progress": 1.0,
            "dlspeed": 0,
            "eta": 0,
            "content_path": cache_file.to_string_lossy().to_string()
        }
    ]);
    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("CDH #2");
    let t2 = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(t2.state, "relocating");

    // 3. Simulate client finishing move to array_seed_dir -> CDH #3 hardlinks into library
    std::fs::rename(&cache_file, &array_file).unwrap();
    *qbit_state.write().unwrap() = json!([
        {
            "hash": "relochash1",
            "name": release_title,
            "category": "marquee-movies",
            "state": "uploading",
            "size": 2048,
            "amount_left": 0,
            "progress": 1.0,
            "dlspeed": 0,
            "eta": 0,
            "content_path": array_file.to_string_lossy().to_string()
        }
    ]);
    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("CDH #3");

    let t3 = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(t3.state, "imported_seeding");
    assert!(array_file.is_file(), "relocated seed file must remain for seeding");

    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&fixture.version_target_id))
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(files.len(), 1);
    assert!(fixture.root_path.join(&files[0].relative_path).is_file());
}

#[tokio::test]
async fn rss_sync_matches_monitored_movie_grabs_and_advances_cursor() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let _fixture = create_movie_fixture(&app, "Dune Part Two", 2024).await;

    let _client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let indexer_id = insert_torznab_indexer(&app, &format!("{}/torznab", mock.uri()), None, None).await;

    let rss_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Dune.Part.Two.2024.2160p.WEB-DL-RSS1</title>
      <guid>rss-guid-newest</guid>
      <link>magnet:?xt=urn:btih:rsshash1</link>
      <pubDate>Mon, 01 Jan 2024 00:00:00 +0000</pubDate>
      <size>4000000000</size>
      <torznab:attr name="tmdbid" value="693134"/>
      <torznab:attr name="seeders" value="42"/>
    </item>
    <item>
      <title>Some.Unrelated.Movie.2025.1080p.WEB-DL</title>
      <guid>rss-guid-older</guid>
      <link>magnet:?xt=urn:btih:rsshash2</link>
      <pubDate>Sun, 31 Dec 2023 00:00:00 +0000</pubDate>
      <size>2000000000</size>
      <torznab:attr name="tmdbid" value="999999"/>
      <torznab:attr name="seeders" value="15"/>
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/torznab/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss_xml))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    // 1. First RSS sync grabs matching movie & advances high-water cursor
    app.state
        .tasks
        .run_now("rss_sync")
        .await
        .expect("run rss_sync #1");

    let tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tracked.len(), 1);
    assert_eq!(tracked[0].release_title, "Dune.Part.Two.2024.2160p.WEB-DL-RSS1");

    let idx = indexers::Entity::find_by_id(&indexer_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(idx.last_rss_guid.as_deref(), Some("rss-guid-newest"));

    // 2. Second RSS sync with same feed stops at high-water cursor and grabs 0
    app.state
        .tasks
        .run_now("rss_sync")
        .await
        .expect("run rss_sync #2");
    let tracked_after = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tracked_after.len(), 1);
}

#[tokio::test]
async fn missing_sweep_respects_opt_in_and_queue_backpressure() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let _f1 = create_movie_fixture(&app, "Inception", 2010).await;
    let _f2 = create_movie_fixture(&app, "Tenet", 2020).await;

    let _client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let _indexer_id = insert_torznab_indexer(&app, &format!("{}/torznab", mock.uri()), None, None).await;

    let rss_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Inception.2010.1080p.BluRay-SWEEP</title>
      <guid>sweep-guid-1</guid>
      <link>magnet:?xt=urn:btih:sweep1</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="20"/>
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/torznab/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss_xml))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    // 1. Explicitly disabled sweep -> 0 grabs
    let disabled_cfg = AutomationConfig {
        sweep_enabled: false,
        upgrade_sweep_enabled: false,
        ..Default::default()
    };
    save_automation_config(&app.state.db, &app.state.secret_key, &disabled_cfg)
        .await
        .unwrap();

    let info_disabled = app
        .state
        .tasks
        .run_now("missing_upgrade_sweep")
        .await
        .expect("sweep disabled");
    assert!(
        info_disabled
            .last_message
            .as_deref()
            .unwrap_or("")
            .contains("disabled")
    );
    assert_eq!(
        tracked_downloads::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .len(),
        0
    );

    // 2. Default config has sweep_enabled = true (upgrade_sweep_enabled = false).
    // With max_active_downloads = 1 -> grabs only 1, pauses on 2nd
    let cfg = AutomationConfig {
        sweep_enabled: true,
        upgrade_sweep_enabled: false,
        sweep_batch_size: 10,
        max_active_downloads: 1,
        max_auto_grabs_per_hour: 20,
        ..Default::default()
    };
    save_automation_config(&app.state.db, &app.state.secret_key, &cfg)
        .await
        .unwrap();

    app.state
        .tasks
        .run_now("missing_upgrade_sweep")
        .await
        .expect("sweep enabled");
    assert_eq!(
        tracked_downloads::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .len(),
        1
    );

    // 3. Running sweep again while active == 1 hits backpressure immediately
    let info_bp = app
        .state
        .tasks
        .run_now("missing_upgrade_sweep")
        .await
        .expect("sweep backpressure");
    assert!(
        info_bp
            .last_message
            .as_deref()
            .unwrap_or("")
            .contains("reached cap")
    );
    assert_eq!(
        tracked_downloads::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn mid_download_malware_kill_blocklists_and_triggers_fallback() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "The Matrix", 1999).await;

    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let _indexer_id =
        insert_torznab_indexer(&app, &format!("{}/torznab", mock.uri()), None, None).await;

    // Fallback feed returns clean release (and the bad one, which will be blocklisted)
    let rss_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>The.Matrix.1999.1080p.WEB-DL-FAKE</title>
      <guid>mal-guid-1</guid>
      <link>magnet:?xt=urn:btih:malhash1</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="100"/>
    </item>
    <item>
      <title>The.Matrix.1999.1080p.WEB-DL-CLEAN</title>
      <guid>mal-guid-2</guid>
      <link>magnet:?xt=urn:btih:cleanhash2</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="50"/>
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/torznab/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss_xml))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "hash": "malhash1",
                "name": "The.Matrix.1999.1080p.WEB-DL-FAKE",
                "category": "marquee-movies",
                "state": "downloading",
                "size": 2000000000_i64,
                "amount_left": 2000000000_i64,
                "progress": 0.0,
                "dlspeed": 100000,
                "eta": 600,
                "content_path": ""
            }
        ])))
        .mount(&mock)
        .await;

    // qBit file list exposes a malicious .lnk payload at 0% downloaded!
    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/files"))
        .and(query_param("hash", "malhash1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "name": "The.Matrix.1999.mkv.lnk", "size": 4096 }
        ])))
        .mount(&mock)
        .await;

    let delete_calls = Arc::new(AtomicUsize::new(0));
    let delete_clone = delete_calls.clone();
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/delete"))
        .and(body_string_contains("deleteFiles=true"))
        .respond_with(move |_req: &WireRequest| {
            delete_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    let grab_res = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "torrent".to_string(),
            release_token: None,
            download_url: "magnet:?xt=urn:btih:malhash1".to_string(),
            title: "The.Matrix.1999.1080p.WEB-DL-FAKE".to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            indexer_id: None,
            indexer_name: None,
            quality: Some("WEBDL-1080p".to_string()),
            custom_format_score: None,
            size_bytes: Some(2_000_000_000),
        },
    )
    .await
    .expect("grab malware torrent");

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH");

    assert_eq!(delete_calls.load(Ordering::SeqCst), 1);

    let bl = download_blocklist::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(bl.len(), 1);
    assert_eq!(bl[0].reason, "blocked_file_extension:.lnk");

    let hist = activity_history::Entity::find()
        .filter(activity_history::Column::TrackedDownloadId.eq(&grab_res.tracked_download_id))
        .filter(activity_history::Column::EventType.eq("blocklisted"))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("blocklisted history row");
    assert!(hist.details_json.contains("The.Matrix.1999.mkv.lnk"));

    // Fallback search must have grabbed the CLEAN release
    let all_tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(all_tracked.len(), 2);
    assert!(
        all_tracked
            .iter()
            .any(|t| t.release_title == "The.Matrix.1999.1080p.WEB-DL-CLEAN")
    );
}

#[tokio::test]
async fn packed_rar_archive_is_safe_mid_download_and_manual_on_complete() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Heat", 1995).await;

    let rar_dir = fixture.root_path.join("_scene_rar");
    std::fs::create_dir_all(&rar_dir).unwrap();
    std::fs::write(rar_dir.join("heat.1995.rar"), b"rar-header").unwrap();
    std::fs::write(rar_dir.join("heat.1995.r00"), b"rar-part0").unwrap();

    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let release_title = "Heat.1995.1080p.BluRay-SCENE";

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/files"))
        .and(query_param("hash", "rarhash1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "name": "heat.1995.rar", "size": 50000000 },
            { "name": "heat.1995.r00", "size": 50000000 }
        ])))
        .mount(&mock)
        .await;

    let delete_calls = Arc::new(AtomicUsize::new(0));
    let delete_clone = delete_calls.clone();
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/delete"))
        .respond_with(move |_req: &WireRequest| {
            delete_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    let qbit_state = Arc::new(std::sync::RwLock::new(json!([
        {
            "hash": "rarhash1",
            "name": release_title,
            "category": "marquee-movies",
            "state": "downloading",
            "size": 100000000_i64,
            "amount_left": 50000000_i64,
            "progress": 0.5,
            "dlspeed": 5000000,
            "eta": 10,
            "content_path": rar_dir.to_string_lossy().to_string()
        }
    ])));
    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(DynamicJsonResponder {
            state: qbit_state.clone(),
        })
        .mount(&mock)
        .await;

    let grab_res = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "torrent".to_string(),
            release_token: None,
            download_url: "magnet:?xt=urn:btih:rarhash1".to_string(),
            title: release_title.to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id),
            media_item_id: Some(fixture.media_item_id.clone()),
            version_target_id: Some(fixture.version_target_id.clone()),
            episode_ids: Vec::new(),
            indexer_id: None,
            indexer_name: None,
            quality: Some("Bluray-1080p".to_string()),
            custom_format_score: None,
            size_bytes: Some(100_000_000),
        },
    )
    .await
    .expect("grab rar torrent");

    // 1. Mid-download check passes safely without killing .rar
    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("CDH #1");
    assert_eq!(delete_calls.load(Ordering::SeqCst), 0);
    let t1 = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert!(t1.files_checked);
    assert_eq!(t1.state, "downloading");

    // 2. Upon completion, transitions cleanly to needs_manual_import (no delete, no blocklist)
    *qbit_state.write().unwrap() = json!([
        {
            "hash": "rarhash1",
            "name": release_title,
            "category": "marquee-movies",
            "state": "uploading",
            "size": 100000000_i64,
            "amount_left": 0,
            "progress": 1.0,
            "dlspeed": 0,
            "eta": 0,
            "content_path": rar_dir.to_string_lossy().to_string()
        }
    ]);
    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("CDH #2");

    assert_eq!(delete_calls.load(Ordering::SeqCst), 0);
    assert!(
        download_blocklist::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .is_empty()
    );
    let t2 = tracked_downloads::Entity::find_by_id(&grab_res.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(t2.state, "needs_manual_import");
    assert!(
        t2.status_message
            .as_deref()
            .unwrap_or("")
            .contains("Packed archive")
    );
}

#[tokio::test]
async fn stalled_cleanup_kills_public_torrent_and_protects_private_tracker() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let f1 = create_movie_fixture(&app, "Public Stalled", 2020).await;
    let f2 = create_movie_fixture(&app, "Private Stalled", 2021).await;

    let cfg = AutomationConfig {
        stalled_cleanup_enabled: true,
        max_stalled_mins: 10,
        malware_blocker_enabled: false,
        auto_fallback_on_failure: false,
        ..Default::default()
    };
    save_automation_config(&app.state.db, &app.state.secret_key, &cfg)
        .await
        .unwrap();

    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let pub_idx = insert_torznab_indexer(&app, &mock.uri(), None, None).await;
    let priv_idx = insert_torznab_indexer(&app, &mock.uri(), None, None).await;

    // Mark private indexer as skip_stalled_strikes = true
    let priv_row = indexers::Entity::find_by_id(&priv_idx)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut priv_active: indexers::ActiveModel = priv_row.into();
    priv_active.skip_stalled_strikes = Set(true);
    priv_active.update(&app.state.db).await.unwrap();

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    let delete_calls = Arc::new(AtomicUsize::new(0));
    let delete_clone = delete_calls.clone();
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/delete"))
        .respond_with(move |_req: &WireRequest| {
            delete_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "hash": "pubstall1",
                "name": "Public.Stalled.2020.1080p",
                "category": "marquee-movies",
                "state": "stalledDL",
                "size": 1000,
                "amount_left": 900,
                "progress": 0.1,
                "dlspeed": 0,
                "eta": 8640000,
                "content_path": ""
            },
            {
                "hash": "privstall2",
                "name": "Private.Stalled.2021.1080p",
                "category": "marquee-movies",
                "state": "stalledDL",
                "size": 1000,
                "amount_left": 900,
                "progress": 0.1,
                "dlspeed": 0,
                "eta": 8640000,
                "content_path": ""
            }
        ])))
        .mount(&mock)
        .await;

    let g_pub = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "torrent".to_string(),
            release_token: None,
            download_url: "magnet:?xt=urn:btih:pubstall1".to_string(),
            title: "Public.Stalled.2020.1080p".to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id.clone()),
            media_item_id: Some(f1.media_item_id),
            version_target_id: Some(f1.version_target_id),
            episode_ids: Vec::new(),
            indexer_id: Some(pub_idx),
            indexer_name: None,
            quality: None,
            custom_format_score: None,
            size_bytes: Some(1000),
        },
    )
    .await
    .unwrap();

    let g_priv = grab_release(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        Some(&app.state.events),
        GrabReleaseRequest {
            protocol: "torrent".to_string(),
            release_token: None,
            download_url: "magnet:?xt=urn:btih:privstall2".to_string(),
            title: "Private.Stalled.2021.1080p".to_string(),
            media_type: Some("movies".to_string()),
            client_id: Some(client_id),
            media_item_id: Some(f2.media_item_id),
            version_target_id: Some(f2.version_target_id),
            episode_ids: Vec::new(),
            indexer_id: Some(priv_idx),
            indexer_name: None,
            quality: None,
            custom_format_score: None,
            size_bytes: Some(1000),
        },
    )
    .await
    .unwrap();

    // Backdate stalled_since on both rows to 20 minutes ago
    let twenty_mins_ago = (Utc::now() - chrono::Duration::minutes(20)).fixed_offset();
    for id in [&g_pub.tracked_download_id, &g_priv.tracked_download_id] {
        let row = tracked_downloads::Entity::find_by_id(id)
            .one(&app.state.db)
            .await
            .unwrap()
            .unwrap();
        let mut active: tracked_downloads::ActiveModel = row.into();
        active.stalled_since = Set(Some(twenty_mins_ago));
        active.update(&app.state.db).await.unwrap();
    }

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .expect("run CDH");

    assert_eq!(delete_calls.load(Ordering::SeqCst), 1);

    let pub_after = tracked_downloads::Entity::find_by_id(&g_pub.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pub_after.state, "failed");

    let priv_after = tracked_downloads::Entity::find_by_id(&g_priv.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(priv_after.state, "failed", "private tracker must be exempt from stalled strikes");
    assert!(
        priv_after.stalled_since.is_none(),
        "exempt private tracker must have stale stalled_since cleared"
    );

    let bl = download_blocklist::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(bl.len(), 1);
    assert_eq!(bl[0].reason, "stalled_download");
    assert_eq!(bl[0].release_title, "Public.Stalled.2020.1080p");

    // Saving config with stalled_cleanup_enabled = false clears any existing stalled_since timestamps
    let mut priv_active: tracked_downloads::ActiveModel = priv_after.into();
    priv_active.stalled_since = Set(Some(twenty_mins_ago));
    priv_active.update(&app.state.db).await.unwrap();

    let disabled_cfg = AutomationConfig {
        stalled_cleanup_enabled: false,
        ..cfg
    };
    save_automation_config(&app.state.db, &app.state.secret_key, &disabled_cfg)
        .await
        .unwrap();

    let priv_cleared = tracked_downloads::Entity::find_by_id(&g_priv.tracked_download_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert!(
        priv_cleared.stalled_since.is_none(),
        "disabling stalled_cleanup_enabled must clear existing stalled_since timestamps"
    );
}

#[tokio::test]
async fn freeleech_only_and_usenet_first_protocol_preference() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;

    // 1. Torznab indexer with freeleech_mode = "only"
    let tor_idx = insert_torznab_indexer(&app, &format!("{}/tor", mock.uri()), None, None).await;
    let row = indexers::Entity::find_by_id(&tor_idx)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut active: indexers::ActiveModel = row.into();
    active.freeleech_mode = Set("only".to_string());
    active.update(&app.state.db).await.unwrap();

    // 2. Newznab (Usenet) indexer
    let now = Utc::now().fixed_offset();
    indexers::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("UsenetIdx".to_string()),
        protocol: Set("newznab".to_string()),
        base_url: Set(format!("{}/nzb", mock.uri())),
        api_key_enc: Set(None),
        categories_json: Set("[2000]".to_string()),
        enabled: Set(true),
        enable_rss: Set(true),
        enable_interactive_search: Set(true),
        enable_automatic_search: Set(true),
        priority: Set(1),
        rate_limit_per_min: Set(60),
        minimum_seeders: Set(0),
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

    // Set protocol_preference = "usenet_first"
    let cfg = AutomationConfig {
        protocol_preference: "usenet_first".to_string(),
        ..Default::default()
    };
    save_automation_config(&app.state.db, &app.state.secret_key, &cfg)
        .await
        .unwrap();

    let tor_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Oppenheimer.2023.1080p.WEB-DL-NOTFL</title>
      <guid>tor-1</guid>
      <link>magnet:?xt=urn:btih:notfl</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="200"/>
      <torznab:attr name="downloadvolumefactor" value="1"/>
    </item>
    <item>
      <title>Oppenheimer.2023.1080p.WEB-DL-FREELEECH</title>
      <guid>tor-2</guid>
      <link>magnet:?xt=urn:btih:isfl</link>
      <size>2000000000</size>
      <torznab:attr name="seeders" value="100"/>
      <torznab:attr name="downloadvolumefactor" value="0"/>
    </item>
  </channel>
</rss>"#;

    let nzb_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Oppenheimer.2023.1080p.WEB-DL-USENET</title>
      <guid>nzb-1</guid>
      <link>https://nzb.example/opp.nzb</link>
      <size>2000000000</size>
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/tor/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(tor_xml))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/nzb/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(nzb_xml))
        .mount(&mock)
        .await;

    let res = run_interactive_search(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        &app.state.release_tokens,
        InteractiveSearchRequest {
            query: Some("Oppenheimer".to_string()),
            media_item_id: None,
            version_target_id: None,
            episode_ids: Vec::new(),
            search_type: Some("movie".to_string()),
            season: None,
            episode: None,
            quality_profile_id: None,
            edition: None,
            categories: Vec::new(),
            limit: Some(20),
        },
    )
    .await
    .expect("interactive search");

    assert_eq!(res.releases.len(), 3);
    // Usenet ranks #1 due to protocol_preference = "usenet_first"
    assert_eq!(res.releases[0].release.title, "Oppenheimer.2023.1080p.WEB-DL-USENET");
    assert!(res.releases[0].accepted);
    // Freeleech torrent ranks #2 and is accepted
    assert_eq!(res.releases[1].release.title, "Oppenheimer.2023.1080p.WEB-DL-FREELEECH");
    assert!(res.releases[1].accepted);
    assert!(res.releases[1].release.is_freeleech);
    // Non-freeleech torrent is rejected due to freeleech_mode = "only"
    assert_eq!(res.releases[2].release.title, "Oppenheimer.2023.1080p.WEB-DL-NOTFL");
    assert!(!res.releases[2].accepted);
    assert!(
        res.releases[2]
            .rejection_reasons
            .iter()
            .any(|r| r.contains("Freeleech Only"))
    );
}

async fn insert_newznab_indexer(app: &TestApp, base_url: &str) -> String {
    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();
    indexers::ActiveModel {
        id: Set(id.clone()),
        name: Set(format!("PaidNZB {}", &id[..6])),
        protocol: Set("newznab".to_string()),
        base_url: Set(base_url.to_string()),
        api_key_enc: Set(None),
        categories_json: Set("[2000,5000]".to_string()),
        enabled: Set(true),
        enable_rss: Set(true),
        enable_interactive_search: Set(true),
        enable_automatic_search: Set(true),
        priority: Set(1),
        rate_limit_per_min: Set(60),
        minimum_seeders: Set(0),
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
    .expect("insert newznab indexer");
    id
}

struct TvFixture {
    _root_dir: TempDir,
    media_item_id: String,
    _version_target_id: String,
    episode_id: String,
}

async fn create_tv_fixture(
    app: &TestApp,
    title: &str,
    imdb_id: &str,
    quality_profile_id: Option<String>,
) -> TvFixture {
    let root_dir = TempDir::new().expect("create tv root");
    let root_path = root_dir.path().to_path_buf();
    let now = Utc::now().fixed_offset();

    let lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(lib_id.clone()),
        name: Set(format!("TV {}", &lib_id[..6])),
        media_type: Set("tv".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(quality_profile_id.clone()),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_monitor_preset: Set("all".to_string()),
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

    let root_id = Uuid::new_v4().to_string();
    root_folders::ActiveModel {
        id: Set(root_id.clone()),
        library_id: Set(lib_id.clone()),
        path: Set(root_path.to_string_lossy().to_string()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let media_item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(media_item_id.clone()),
        media_type: Set("tv".to_string()),
        tmdb_id: Set(None),
        tvdb_id: Set(None),
        imdb_id: Set(Some(imdb_id.to_string())),
        title: Set(title.to_string()),
        sort_title: Set(title.to_ascii_lowercase()),
        year: Set(Some(2025)),
        overview: Set(None),
        status: Set("returning".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(45)),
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
        tags_json: Set("[]".to_string()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let season_id = Uuid::new_v4().to_string();
    seasons::ActiveModel {
        id: Set(season_id.clone()),
        media_item_id: Set(media_item_id.clone()),
        season_number: Set(1),
        name: Set(Some("Season 1".to_string())),
        overview: Set(None),
        poster_url: Set(None),
        air_date: Set(None),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let episode_id = Uuid::new_v4().to_string();
    episodes::ActiveModel {
        id: Set(episode_id.clone()),
        media_item_id: Set(media_item_id.clone()),
        season_id: Set(season_id),
        season_number: Set(1),
        episode_number: Set(1),
        absolute_number: Set(None),
        scene_season_number: Set(None),
        scene_episode_number: Set(None),
        scene_absolute_number: Set(None),
        title: Set(Some("Pilot".to_string())),
        overview: Set(None),
        air_date: Set(Some("2025-01-01".to_string())),
        air_timestamp: Set(None),
        runtime_mins: Set(Some(45)),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let version_target_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(version_target_id.clone()),
        media_item_id: Set(media_item_id.clone()),
        library_id: Set(lib_id),
        root_folder_id: Set(root_id),
        label: Set("Default".to_string()),
        folder_path: Set(root_path.to_string_lossy().to_string()),
        quality_profile_id: Set(quality_profile_id),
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

    TvFixture {
        _root_dir: root_dir,
        media_item_id,
        _version_target_id: version_target_id,
        episode_id,
    }
}

struct DynamicXmlResponder {
    xml: Arc<std::sync::RwLock<String>>,
}

impl Respond for DynamicXmlResponder {
    fn respond(&self, _request: &WireRequest) -> ResponseTemplate {
        let body = self.xml.read().unwrap().clone();
        ResponseTemplate::new(200).set_body_string(body)
    }
}

#[tokio::test]
async fn stage4_broadcast_abc_pre_air_guard_quality_delay_and_webdl_bypass() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;

    // Create a QualityProfile where WEBDL-1080p is cutoff and HDTV-1080p is allowed below cutoff
    let now = Utc::now().fixed_offset();
    let prof_id = Uuid::new_v4().to_string();
    quality_profiles::ActiveModel {
        id: Set(prof_id.clone()),
        name: Set("TV 1080p WEB-DL".to_string()),
        media_type: Set("tv".to_string()),
        upgrade_allowed: Set(true),
        cutoff_quality: Set("WEBDL-1080p".to_string()),
        cutoff_format_score: Set(0),
        min_format_score: Set(0),
        min_upgrade_increment: Set(1),
        qualities_json: Set(json!([
            { "name": "WEBDL-1080p", "allowed": true },
            { "name": "HDTV-1080p", "allowed": true }
        ])
        .to_string()),
        format_scores_json: Set("{}".to_string()),
        source: Set("user".to_string()),
        external_id: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Update default delay profile to wait 6h (360m) for higher quality
    let dp = delay_profiles::Entity::find()
        .filter(delay_profiles::Column::IsDefault.eq(true))
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut dp_active: delay_profiles::ActiveModel = dp.into();
    dp_active.usenet_delay_mins = Set(360);
    dp_active.min_usenet_age_mins = Set(15);
    dp_active.bypass_if_highest_quality = Set(true);
    dp_active.update(&app.state.db).await.unwrap();

    let tv = create_tv_fixture(&app, "Abbott Elementary", "tt14218830", Some(prof_id)).await;
    let _sab_id = insert_sab_client(&app, &format!("{}/sab", mock.uri())).await;
    let _nzb_idx = insert_newznab_indexer(&app, &format!("{}/nzb", mock.uri())).await;

    // Mock TVMaze returning network: ABC with future airstamp
    let future_air = (Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
    Mock::given(method("GET"))
        .and(path("/lookup/shows"))
        .and(query_param("imdb", "tt14218830"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 55101,
            "network": { "name": "ABC" },
            "webChannel": null
        })))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/shows/55101/episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "season": 1,
                "number": 1,
                "airstamp": future_air,
                "runtime": 30
            }
        ])))
        .mount(&mock)
        .await;

    let enriched = tvmaze::enrich_tv_item(
        &app.state.db,
        &app.state.http_client,
        &tv.media_item_id,
        Some(&mock.uri()),
    )
    .await
    .unwrap();
    assert!(enriched);
    let item = media_items::Entity::find_by_id(&tv.media_item_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(item.broadcast_type.as_deref(), Some("broadcast"));
    assert_eq!(item.network_name.as_deref(), Some("ABC"));

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "addurl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["nzo-abc-1"]
        })))
        .mount(&mock)
        .await;

    let pub_20m_ago = (Utc::now() - chrono::Duration::minutes(20)).to_rfc2822();
    let rss_state = Arc::new(std::sync::RwLock::new(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Abbott.Elementary.S01E01.1080p.HDTV.x264-PREAIR</title>
      <guid>abc-guid-1</guid>
      <link>https://nzb.example/abc-hdtv.nzb</link>
      <pubDate>{pub_20m_ago}</pubDate>
      <size>1500000000</size>
      <newznab:attr name="imdb" value="tt14218830"/>
    </item>
  </channel>
</rss>"#
    )));
    Mock::given(method("GET"))
        .and(path("/nzb/api"))
        .respond_with(DynamicXmlResponder {
            xml: rss_state.clone(),
        })
        .mount(&mock)
        .await;

    // 1. Before airstamp -> pre-air guard rejects HDTV release
    app.state.tasks.run_now("rss_sync").await.unwrap();
    assert_eq!(
        pending_delayed_grabs::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        tracked_downloads::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .len(),
        0
    );

    // 2. Advance airstamp to 1h ago & reset RSS cursor -> HDTV is held in pending_delayed_grabs (6h)
    let ep_row = episodes::Entity::find_by_id(&tv.episode_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut ep_active: episodes::ActiveModel = ep_row.into();
    ep_active.air_timestamp = Set(Some((Utc::now() - chrono::Duration::hours(1)).fixed_offset()));
    ep_active.update(&app.state.db).await.unwrap();

    let pub_19m_ago = (Utc::now() - chrono::Duration::minutes(19)).to_rfc2822();
    *rss_state.write().unwrap() = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Abbott.Elementary.S01E01.1080p.HDTV.x264-GRP</title>
      <guid>abc-guid-2</guid>
      <link>https://nzb.example/abc-hdtv2.nzb</link>
      <pubDate>{pub_19m_ago}</pubDate>
      <size>1500000000</size>
      <newznab:attr name="imdb" value="tt14218830"/>
    </item>
  </channel>
</rss>"#
    );
    app.state.tasks.run_now("rss_sync").await.unwrap();

    let pending = pending_delayed_grabs::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].state, "pending");
    assert!(pending[0].reason.contains("WEBDL-1080p"));

    // 3. WEBDL-1080p arrives (published 20m ago, past 15m age & meets cutoff) -> bypasses delay, grabs immediately, supersedes HDTV!
    let pub_18m_ago = (Utc::now() - chrono::Duration::minutes(18)).to_rfc2822();
    *rss_state.write().unwrap() = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Abbott.Elementary.S01E01.1080p.WEB-DL.DDP5.1.H264-NTb</title>
      <guid>abc-guid-3</guid>
      <link>https://nzb.example/abc-webdl.nzb</link>
      <pubDate>{pub_18m_ago}</pubDate>
      <size>2000000000</size>
      <newznab:attr name="imdb" value="tt14218830"/>
    </item>
  </channel>
</rss>"#
    );
    app.state.tasks.run_now("rss_sync").await.unwrap();

    let tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tracked.len(), 1);
    assert!(tracked[0].release_title.contains("WEB-DL"));

    let old_pending = pending_delayed_grabs::Entity::find_by_id(&pending[0].id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(old_pending.state, "superseded");
}

#[tokio::test]
async fn stage4_netflix_streaming_drop_skips_pre_air_guard_and_waits_propagation() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;

    let tv = create_tv_fixture(&app, "Severance Drop", "tt99001122", None).await;
    let _sab_id = insert_sab_client(&app, &format!("{}/sab", mock.uri())).await;
    let _nzb_idx = insert_newznab_indexer(&app, &format!("{}/nzb", mock.uri())).await;

    let future_air = (Utc::now() + chrono::Duration::hours(4)).to_rfc3339();
    Mock::given(method("GET"))
        .and(path("/lookup/shows"))
        .and(query_param("imdb", "tt99001122"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 77202,
            "network": null,
            "webChannel": { "name": "Netflix" }
        })))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/shows/77202/episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "season": 1,
                "number": 1,
                "airstamp": future_air,
                "runtime": 55
            }
        ])))
        .mount(&mock)
        .await;

    tvmaze::enrich_tv_item(
        &app.state.db,
        &app.state.http_client,
        &tv.media_item_id,
        Some(&mock.uri()),
    )
    .await
    .unwrap();

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "addurl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["nzo-nf-1"]
        })))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "queue": { "kbpersec": "0", "slots": [] }
        })))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "history"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "history": { "slots": [] }
        })))
        .mount(&mock)
        .await;

    // Fresh release published 5m ago (needs 15m Usenet propagation buffer)
    let pub_5m_ago = (Utc::now() - chrono::Duration::minutes(5)).to_rfc2822();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Severance.Drop.S01E01.1080p.NF.WEB-DL-GRP</title>
      <guid>nf-guid-1</guid>
      <link>https://nzb.example/nf.nzb</link>
      <pubDate>{pub_5m_ago}</pubDate>
      <size>2500000000</size>
      <newznab:attr name="imdb" value="tt99001122"/>
    </item>
  </channel>
</rss>"#
    );
    Mock::given(method("GET"))
        .and(path("/nzb/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(xml))
        .mount(&mock)
        .await;

    // 1. Streaming drop skips pre-air guard and is held for Usenet propagation buffer
    app.state.tasks.run_now("rss_sync").await.unwrap();
    let pending = pending_delayed_grabs::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].reason.contains("propagation"));

    // 2. Expire grab_after_at and run CDH -> auto-grabs!
    let mut active: pending_delayed_grabs::ActiveModel = pending[0].clone().into();
    active.grab_after_at = Set((Utc::now() - chrono::Duration::minutes(1)).fixed_offset());
    active.update(&app.state.db).await.unwrap();

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .unwrap();

    assert_eq!(
        tracked_downloads::Entity::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .len(),
        1
    );
    let after = pending_delayed_grabs::Entity::find_by_id(&pending[0].id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.state, "grabbed");
}

#[tokio::test]
async fn stage4_paid_nzb_priority_and_torrent_fallback() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let _movie = create_movie_fixture(&app, "Dune Part Two", 2024).await;

    let _qbit_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let _sab_id = insert_sab_client(&app, &format!("{}/sab", mock.uri())).await;
    let _tor_idx = insert_torznab_indexer(&app, &format!("{}/tor", mock.uri()), None, None).await;
    let _nzb_idx = insert_newznab_indexer(&app, &format!("{}/nzb", mock.uri())).await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "addurl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["nzo-priority-1"]
        })))
        .mount(&mock)
        .await;

    let pub_5m_ago = (Utc::now() - chrono::Duration::minutes(5)).to_rfc2822();
    let tor_xml = Arc::new(std::sync::RwLock::new(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Dune.Part.Two.2024.1080p.WEB-DL-TOR</title>
      <guid>tor-prio-1</guid>
      <link>magnet:?xt=urn:btih:torprio1</link>
      <pubDate>{pub_5m_ago}</pubDate>
      <size>4000000000</size>
      <torznab:attr name="tmdbid" value="693134"/>
      <torznab:attr name="seeders" value="100"/>
    </item>
  </channel>
</rss>"#
    )));
    let nzb_xml = Arc::new(std::sync::RwLock::new(
        r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel></channel></rss>"#
            .to_string(),
    ));

    Mock::given(method("GET"))
        .and(path("/tor/api"))
        .respond_with(DynamicXmlResponder { xml: tor_xml })
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/nzb/api"))
        .respond_with(DynamicXmlResponder {
            xml: nzb_xml.clone(),
        })
        .mount(&mock)
        .await;

    // 1. Torrent lands first -> held 60m waiting for Paid NZB
    app.state.tasks.run_now("rss_sync").await.unwrap();
    let pending = pending_delayed_grabs::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].protocol, "torrent");
    assert_eq!(pending[0].reason, "Waiting for Paid NZB");

    // 2. Paid NZB arrives (past 15m age) -> grabs NZB immediately & supersedes Torrent!
    let pub_20m_ago = (Utc::now() - chrono::Duration::minutes(20)).to_rfc2822();
    *nzb_xml.write().unwrap() = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Dune.Part.Two.2024.1080p.WEB-DL-PAIDNZB</title>
      <guid>nzb-prio-1</guid>
      <link>https://nzb.example/dune.nzb</link>
      <pubDate>{pub_20m_ago}</pubDate>
      <size>4000000000</size>
      <newznab:attr name="tmdbid" value="693134"/>
    </item>
  </channel>
</rss>"#
    );
    app.state.tasks.run_now("rss_sync").await.unwrap();

    let tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tracked.len(), 1);
    assert_eq!(tracked[0].protocol, "usenet");

    let tor_pending = pending_delayed_grabs::Entity::find_by_id(&pending[0].id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tor_pending.state, "superseded");
}

#[tokio::test]
async fn stage4_manual_grab_now_override_and_cross_seed_webhook() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;

    // Bootstrap admin session for HTTP API call
    let setup_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "username": "admin", "password": "supersecurepassword" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(setup_res.status(), StatusCode::CREATED);
    let cookie = extract_cookie_pair(&setup_res);

    let fixture = create_movie_fixture(&app, "Ex Machina", 2014).await;
    let dl_dir = fixture.root_path.join("_cs_dl");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let release_title = "Ex.Machina.2014.1080p.BluRay-CS";
    let src_file = dl_dir.join(format!("{release_title}.mkv"));
    std::fs::write(&src_file, b"fake-mkv-cross-seed").unwrap();

    let _client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;

    // Configure Cross-Seed webhook URL + encrypted API key
    let cfg = AutomationConfig {
        cross_seed_webhook_url: Some(format!("{}/cross-seed/webhook", mock.uri())),
        ..Default::default()
    };
    save_automation_config(&app.state.db, &app.state.secret_key, &cfg)
        .await
        .unwrap();
    save_cross_seed_api_key(&app.state.db, &app.state.secret_key, Some("cs-secret-key"))
        .await
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "hash": "cshash999",
                "name": release_title,
                "category": "marquee-movies",
                "state": "uploading",
                "size": 1024,
                "amount_left": 0,
                "progress": 1.0,
                "dlspeed": 0,
                "eta": 0,
                "content_path": src_file.to_string_lossy().to_string()
            }
        ])))
        .mount(&mock)
        .await;

    let cs_hits = Arc::new(AtomicUsize::new(0));
    let cs_hits_clone = cs_hits.clone();
    Mock::given(method("POST"))
        .and(path("/cross-seed/webhook"))
        .and(header_matcher("X-Api-Key", "cs-secret-key"))
        .and(body_string_contains("cshash999"))
        .respond_with(move |_req: &WireRequest| {
            cs_hits_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(204)
        })
        .mount(&mock)
        .await;

    // Insert a pending delayed grab (held 60m in the future)
    let now = Utc::now().fixed_offset();
    let delayed_id = Uuid::new_v4().to_string();
    let enc_url = app
        .state
        .secret_key
        .encrypt("magnet:?xt=urn:btih:cshash999")
        .unwrap();
    pending_delayed_grabs::ActiveModel {
        id: Set(delayed_id.clone()),
        delay_profile_id: Set(None),
        media_item_id: Set(fixture.media_item_id.clone()),
        version_target_id: Set(fixture.version_target_id.clone()),
        episode_ids_json: Set("[]".to_string()),
        indexer_id: Set(None),
        indexer_name: Set(Some("PrivateTracker".to_string())),
        protocol: Set("torrent".to_string()),
        release_title: Set(release_title.to_string()),
        download_url_enc: Set(enc_url),
        quality: Set(Some("Bluray-1080p".to_string())),
        custom_format_score: Set(Some(50)),
        size_bytes: Set(Some(1024)),
        reason: Set("Waiting for Paid NZB".to_string()),
        published_at: Set(now),
        grab_after_at: Set((Utc::now() + chrono::Duration::minutes(60)).fixed_offset()),
        state: Set("pending".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 1. Call POST /api/v1/downloads/delayed/{id}/grab-now
    let grab_now_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/downloads/delayed/{delayed_id}/grab-now"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(grab_now_res.status(), StatusCode::OK);

    let delayed_after = pending_delayed_grabs::Entity::find_by_id(&delayed_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delayed_after.state, "grabbed");

    // 2. Run CDH to import the completed torrent -> assert Cross-Seed webhook fires with X-Api-Key + infoHash!
    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .unwrap();
    assert_eq!(cs_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn torrent_cdh_respects_use_hardlinks_false_without_copy_fallback_warning() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Copy Mode Movie", 2024).await;

    // Disable use_hardlinks in Media Management config
    let mut mm_cfg = marquee::library::media_management::load_config(
        &app.state.db,
        &app.state.secret_key,
    )
    .await
    .unwrap();
    mm_cfg.use_hardlinks = false;
    marquee::library::media_management::save_config(
        &app.state.db,
        &app.state.secret_key,
        &mm_cfg,
    )
    .await
    .unwrap();

    // Put download dir on the same filesystem as root_path so hardlink WOULD succeed if attempted
    let dl_dir = fixture.root_path.join("_downloads_copy_test");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let release_title = "Copy.Mode.Movie.2024.1080p.WEB-DL.H264-GRP";
    let src_file = dl_dir.join(format!("{release_title}.mkv"));
    std::fs::write(&src_file, b"fake-mkv-payload-for-copy-mode-test").unwrap();

    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let now = Utc::now().fixed_offset();

    let tracked_id = Uuid::new_v4().to_string();
    tracked_downloads::ActiveModel {
        id: Set(tracked_id.clone()),
        client_id: Set(client_id),
        external_id: Set(Some("copyhash123".to_string())),
        protocol: Set("torrent".to_string()),
        category: Set(Some("marquee-movies".to_string())),
        release_title: Set(release_title.to_string()),
        media_item_id: Set(Some(fixture.media_item_id.clone())),
        version_target_id: Set(Some(fixture.version_target_id.clone())),
        episode_ids_json: Set("[]".to_string()),
        indexer_id: Set(None),
        indexer_name: Set(Some("TestTracker".to_string())),
        quality: Set(Some("WEBDL-1080p".to_string())),
        custom_format_score: Set(Some(0)),
        size_bytes: Set(Some(35)),
        state: Set("downloading".to_string()),
        status_message: Set(None),
        retry_count: Set(0),
        fallback_triggered: Set(false),
        files_checked: Set(true),
        stalled_since: Set(None),
        grabbed_at: Set(now),
        imported_at: Set(None),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "hash": "copyhash123",
                "name": release_title,
                "category": "marquee-movies",
                "state": "uploading",
                "size": 35,
                "amount_left": 0,
                "progress": 1.0,
                "dlspeed": 0,
                "eta": 8640000,
                "ratio": 0.5,
                "seeding_time": 120,
                "content_path": src_file.to_string_lossy().to_string()
            }
        ])))
        .mount(&mock)
        .await;

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .unwrap();

    let tracked = tracked_downloads::Entity::find_by_id(&tracked_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tracked.state, "imported_seeding");
    assert!(
        tracked
            .status_message
            .as_deref()
            .unwrap_or("")
            .is_empty(),
        "copy_fallback warning should not be set when use_hardlinks=false, got: {:?}",
        tracked.status_message
    );

    let history = activity_history::Entity::find()
        .filter(activity_history::Column::TrackedDownloadId.eq(&tracked_id))
        .all(&app.state.db)
        .await
        .unwrap();
    let imported = history
        .iter()
        .find(|h| h.event_type == "imported")
        .expect("expected imported activity event");
    let details: serde_json::Value = serde_json::from_str(&imported.details_json).unwrap();
    assert_eq!(details["transfer_method"], "copy");
    assert_eq!(details["copy_fallback_warning"], false);

    let dest_path = PathBuf::from(details["destination_path"].as_str().unwrap());
    assert!(src_file.exists(), "source torrent file must remain for seeding");
    assert!(dest_path.exists(), "copied destination file must exist");

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let src_ino = std::fs::metadata(&src_file).unwrap().ino();
        let dst_ino = std::fs::metadata(&dest_path).unwrap().ino();
        assert_ne!(
            src_ino, dst_ino,
            "use_hardlinks=false must create an independent copy, not a hardlink"
        );
    }
}

#[tokio::test]
async fn upgrade_sweep_skips_same_or_lower_quality_and_grabs_genuine_upgrade() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Upgrade Loop Movie", 2024).await;

    // Assign built-in HD-1080p profile (cutoff = Bluray-1080p, cutoff_format_score = 10000)
    let hd_profile = quality_profiles::Entity::find()
        .filter(quality_profiles::Column::Name.eq("HD-1080p"))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("seeded HD-1080p profile must exist");
    let vt = version_targets::Entity::find_by_id(&fixture.version_target_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut vt_active: version_targets::ActiveModel = vt.into();
    vt_active.quality_profile_id = Set(Some(hd_profile.id.clone()));
    vt_active.update(&app.state.db).await.unwrap();

    // Existing WEBDL-1080p file on disk (below Bluray-1080p cutoff and below CF cutoff 10000)
    let now = Utc::now().fixed_offset();
    media_files::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        version_target_id: Set(fixture.version_target_id.clone()),
        episode_id: Set(None),
        relative_path: Set("Upgrade Loop Movie (2024)/Upgrade Loop Movie (2024) [WEBDL-1080p].mkv".to_string()),
        size_bytes: Set(3_000_000_000),
        resolution: Set(Some("1080p".to_string())),
        video_codec: Set(Some("x264".to_string())),
        hdr_format: Set(None),
        audio_codec: Set(Some("DDP".to_string())),
        audio_channels: Set(Some("5.1".to_string())),
        release_group: Set(Some("GRP".to_string())),
        quality_source: Set(Some("WEBDL".to_string())),
        quality_tier: Set(Some("WEBDL-1080p".to_string())),
        custom_format_score: Set(None),
        edition: Set(None),
        original_filename: Set(Some("Upgrade.Loop.Movie.2024.1080p.WEB-DL.DDP5.1.H264-GRP.mkv".to_string())),
        media_info_json: Set(None),
        discovered_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Enable upgrade sweep with zero cooldown so we can test two consecutive ticks
    let mut auto_cfg =
        marquee::automation::config::load_automation_config(&app.state.db, &app.state.secret_key)
            .await
            .unwrap();
    auto_cfg.sweep_enabled = false;
    auto_cfg.upgrade_sweep_enabled = true;
    auto_cfg.sweep_cooldown_hours = 0;
    save_automation_config(&app.state.db, &app.state.secret_key, &auto_cfg)
        .await
        .unwrap();

    insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    insert_torznab_indexer(&app, &mock.uri(), None, None).await;

    let pub_date = (Utc::now() - chrono::Duration::hours(1)).to_rfc2822();
    let indexer_xml = Arc::new(std::sync::RwLock::new(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Upgrade.Loop.Movie.2024.1080p.WEB-DL.DDP5.1.H264-OTHER</title>
      <guid>same-quality-1</guid>
      <link>magnet:?xt=urn:btih:1111111111111111111111111111111111111111</link>
      <pubDate>{pub_date}</pubDate>
      <size>3000000000</size>
      <torznab:attr name="seeders" value="20"/>
    </item>
    <item>
      <title>Upgrade.Loop.Movie.2024.1080p.HDTV.H264-LOWER</title>
      <guid>lower-quality-1</guid>
      <link>magnet:?xt=urn:btih:2222222222222222222222222222222222222222</link>
      <pubDate>{pub_date}</pubDate>
      <size>2500000000</size>
      <torznab:attr name="seeders" value="30"/>
    </item>
  </channel>
</rss>"#
    )));

    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(DynamicXmlResponder {
            xml: indexer_xml.clone(),
        })
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    // 1. Tick 1: only same-quality WEBDL-1080p and lower HDTV-1080p exist -> MUST NOT grab!
    app.state
        .tasks
        .run_now("missing_upgrade_sweep")
        .await
        .unwrap();
    let tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        tracked.len(),
        0,
        "upgrade sweep must not re-grab same or lower quality release"
    );

    // 2. Tick 2: a genuine Bluray-1080p upgrade appears -> MUST grab it!
    *indexer_xml.write().unwrap() = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Upgrade.Loop.Movie.2024.1080p.BluRay.x264-UPGRADE</title>
      <guid>bluray-upgrade-1</guid>
      <link>magnet:?xt=urn:btih:3333333333333333333333333333333333333333</link>
      <pubDate>{pub_date}</pubDate>
      <size>14000000000</size>
      <torznab:attr name="seeders" value="25"/>
    </item>
  </channel>
</rss>"#
    );

    app.state
        .tasks
        .run_now("missing_upgrade_sweep")
        .await
        .unwrap();
    let tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tracked.len(), 1, "upgrade sweep must grab genuine higher-tier upgrade");
    assert!(tracked[0].release_title.contains("BluRay"));
}

#[tokio::test]
async fn cdh_enforces_seed_time_goal_and_runs_delayed_grabs_when_cdh_disabled() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Seed Time Movie", 2024).await;

    // 1. Seed-time enforcement in CDH for an already-imported seeding torrent (e.g. Deluge/Transmission)
    let client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let indexer_id = insert_torznab_indexer(&app, &mock.uri(), Some(5.0), Some(60)).await; // 60 mins = 3600s
    let now = Utc::now().fixed_offset();

    let tracked_id = Uuid::new_v4().to_string();
    tracked_downloads::ActiveModel {
        id: Set(tracked_id.clone()),
        client_id: Set(client_id),
        external_id: Set(Some("seedhash60".to_string())),
        protocol: Set("torrent".to_string()),
        category: Set(Some("marquee-movies".to_string())),
        release_title: Set("Seed.Time.Movie.2024.1080p.WEB-DL-GRP".to_string()),
        media_item_id: Set(Some(fixture.media_item_id.clone())),
        version_target_id: Set(Some(fixture.version_target_id.clone())),
        episode_ids_json: Set("[]".to_string()),
        indexer_id: Set(Some(indexer_id)),
        indexer_name: Set(Some("TestTracker".to_string())),
        quality: Set(Some("WEBDL-1080p".to_string())),
        custom_format_score: Set(Some(0)),
        size_bytes: Set(Some(1024)),
        state: Set("imported_seeding".to_string()),
        status_message: Set(None),
        retry_count: Set(0),
        fallback_triggered: Set(false),
        files_checked: Set(true),
        stalled_since: Set(None),
        grabbed_at: Set(now),
        imported_at: Set(Some(now)),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Torrent is still actively "seeding" (ratio 0.1 < 5.0), but seeding_time = 3700s >= 3600s!
    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "hash": "seedhash60",
                "name": "Seed.Time.Movie.2024.1080p.WEB-DL-GRP",
                "category": "marquee-movies",
                "state": "uploading",
                "size": 1024,
                "amount_left": 0,
                "progress": 1.0,
                "dlspeed": 0,
                "eta": 8640000,
                "ratio": 0.1,
                "seeding_time": 3700,
                "content_path": "/downloads/seed.mkv"
            }
        ])))
        .mount(&mock)
        .await;

    let delete_calls = Arc::new(AtomicUsize::new(0));
    let delete_calls_clone = delete_calls.clone();
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/delete"))
        .respond_with(move |_req: &WireRequest| {
            delete_calls_clone.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
        })
        .mount(&mock)
        .await;

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .unwrap();

    assert_eq!(delete_calls.load(Ordering::SeqCst), 1, "CDH must remove torrent once seed_time_secs meets limit");
    let after = tracked_downloads::Entity::find_by_id(&tracked_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.state, "imported");

    // 2. Disabling cdh_enabled must NOT freeze due pending_delayed_grabs
    let mut auto_cfg =
        marquee::automation::config::load_automation_config(&app.state.db, &app.state.secret_key)
            .await
            .unwrap();
    auto_cfg.cdh_enabled = false;
    save_automation_config(&app.state.db, &app.state.secret_key, &auto_cfg)
        .await
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .expect(1)
        .mount(&mock)
        .await;

    let dp = delay_profiles::Entity::find()
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let delayed_id = Uuid::new_v4().to_string();
    let enc_url = app
        .state
        .secret_key
        .encrypt("magnet:?xt=urn:btih:4444444444444444444444444444444444444444")
        .unwrap();
    pending_delayed_grabs::ActiveModel {
        id: Set(delayed_id.clone()),
        delay_profile_id: Set(Some(dp.id)),
        media_item_id: Set(fixture.media_item_id.clone()),
        version_target_id: Set(fixture.version_target_id.clone()),
        episode_ids_json: Set("[]".to_string()),
        indexer_id: Set(None),
        indexer_name: Set(Some("TestTracker".to_string())),
        protocol: Set("torrent".to_string()),
        release_title: Set("Seed.Time.Movie.2024.1080p.BluRay-DELAYED".to_string()),
        download_url_enc: Set(enc_url),
        quality: Set(Some("Bluray-1080p".to_string())),
        custom_format_score: Set(Some(0)),
        size_bytes: Set(Some(8_000_000_000)),
        reason: Set("Due now".to_string()),
        published_at: Set((Utc::now() - chrono::Duration::hours(2)).fixed_offset()),
        grab_after_at: Set((Utc::now() - chrono::Duration::minutes(1)).fixed_offset()),
        state: Set("pending".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    app.state
        .tasks
        .run_now("completed_download_handling")
        .await
        .unwrap();

    let delayed_after = pending_delayed_grabs::Entity::find_by_id(&delayed_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        delayed_after.state, "grabbed",
        "due delayed grabs must still be processed when cdh_enabled is false"
    );
}

#[tokio::test]
async fn sweep_respects_movie_and_target_minimum_availability() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let fixture = create_movie_fixture(&app, "Future SciFi", 2027).await;

    // Mark the movie as unreleased ("planned") with item minimum_availability = "released"
    let item = media_items::Entity::find_by_id(&fixture.media_item_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut item_active: media_items::ActiveModel = item.into();
    item_active.status = Set("planned".to_string());
    item_active.minimum_availability = Set("released".to_string());
    item_active.digital_release_date = Set(None);
    item_active.physical_release_date = Set(None);
    item_active.update(&app.state.db).await.unwrap();

    let _client_id = insert_qbit_client(&app, &format!("{}/qbit", mock.uri())).await;
    let _indexer_id =
        insert_torznab_indexer(&app, &format!("{}/torznab", mock.uri()), None, None).await;

    let cfg = AutomationConfig {
        sweep_enabled: true,
        sweep_cooldown_hours: 0,
        ..Default::default()
    };
    save_automation_config(&app.state.db, &app.state.secret_key, &cfg)
        .await
        .unwrap();

    let pub_date = (Utc::now() - chrono::Duration::hours(2)).to_rfc2822();
    let rss_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Future.SciFi.2027.1080p.WEB-DL.x264-GRP</title>
      <guid>future-scifi-1</guid>
      <link>magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</link>
      <pubDate>{pub_date}</pubDate>
      <size>4000000000</size>
      <torznab:attr name="seeders" value="20"/>
    </item>
  </channel>
</rss>"#
    );

    Mock::given(method("GET"))
        .and(path("/torznab/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss_xml))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    // 1. Without a target override, unreleased movie must NOT be swept or grabbed
    app.state
        .tasks
        .run_now("missing_upgrade_sweep")
        .await
        .unwrap();
    let tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        tracked.len(),
        0,
        "sweep must skip unreleased movies when minimum_availability is 'released'"
    );

    // 2. Override target.minimum_availability to "announced" -> sweep MUST grab it
    let target = version_targets::Entity::find_by_id(&fixture.version_target_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut target_active: version_targets::ActiveModel = target.into();
    target_active.minimum_availability = Set(Some("announced".to_string()));
    target_active.update(&app.state.db).await.unwrap();

    app.state
        .tasks
        .run_now("missing_upgrade_sweep")
        .await
        .unwrap();
    let tracked = tracked_downloads::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        tracked.len(),
        1,
        "sweep must honor per-target minimum_availability override"
    );
}
