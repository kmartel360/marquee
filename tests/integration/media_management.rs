use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::Utc;
use crate::common::{TestApp, body_json, extract_cookie_pair};
use marquee::db::entities::{media_items, root_folders, version_targets};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::json;
use std::fs;
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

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

#[tokio::test]
async fn media_management_settings_import_hardlink_sidecars_recycle_and_organize() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Fetch default settings & presets
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["config"]["use_hardlinks"], true);
    assert!(
        body["previews"]["movie_folder"]
            .as_str()
            .unwrap()
            .contains("Dune - Part Two (2024)")
    );

    // 2. Setup temp workspace (downloads, library root, recycle bin on same filesystem for hardlinks)
    let tmp = TempDir::new().unwrap();
    let downloads_dir = tmp.path().join("downloads");
    let movies_dir = tmp.path().join("movies");
    let recycle_dir = tmp.path().join("recycle");
    fs::create_dir_all(&downloads_dir).unwrap();
    fs::create_dir_all(&movies_dir).unwrap();

    // Configure recycle bin & disable ffprobe for deterministic test speed
    let mut cfg = body["config"].clone();
    cfg["recycle_bin_path"] = json!(recycle_dir.to_string_lossy().to_string());
    cfg["use_ffprobe"] = json!(false);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(cfg.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 3. Create a Movies library & a MediaItem + VersionTarget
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
                        "default_tier": "4K",
                        "root_paths": [movies_dir.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_json = body_json(res).await;
    let lib_id = lib_json["id"].as_str().unwrap().to_string();

    let rf = root_folders::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();

    let now = Utc::now().fixed_offset();
    let item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(item_id.clone()),
        media_type: Set("movies".to_string()),
        tmdb_id: Set(Some(693134)),
        tvdb_id: Set(None),
        imdb_id: Set(Some("tt15239678".to_string())),
        title: Set("Dune: Part Two".to_string()),
        sort_title: Set("dune: part two".to_string()),
        year: Set(Some(2024)),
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
    .unwrap();

    let target_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(target_id.clone()),
        media_item_id: Set(item_id.clone()),
        library_id: Set(lib_id.clone()),
        root_folder_id: Set(rf.id.clone()),
        label: Set("4K".to_string()),
        folder_path: Set(movies_dir.join("old-folder").to_string_lossy().to_string()),
        quality_profile_id: Set(None),
        monitored: Set(true),
        monitor_preset: Set("all".to_string()),
        edition: Set(Some("IMAX".to_string())),
        minimum_availability: Set(None),
        tags_json: Set("[]".to_string()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 4. Create a downloaded video file + sidecar subtitle
    let dl_video = downloads_dir
        .join("Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR.mkv");
    let dl_sub = downloads_dir
        .join("Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR.eng.srt");
    fs::write(&dl_video, b"fake-video-content").unwrap();
    fs::write(&dl_sub, b"1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();

    // 5. Post-download import via API
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/import")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "source_path": dl_video.to_string_lossy(),
                        "version_target_id": target_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let import_json = body_json(res).await;
    assert_eq!(import_json["transfer_method"], "hardlink");
    assert_eq!(
        import_json["relative_path"],
        "Dune - Part Two (2024) {tmdb-693134}/Dune - Part Two (2024) {edition-IMAX} [Remux-2160p][DV HDR10][TrueHD Atmos 7.1][HEVC]-FraMeSToR.mkv"
    );
    assert_eq!(import_json["sidecars_imported"].as_array().unwrap().len(), 1);
    let dest_path = std::path::PathBuf::from(import_json["destination_path"].as_str().unwrap());
    assert!(dest_path.is_file());
    let dest_sub = dest_path.with_file_name(
        "Dune - Part Two (2024) {edition-IMAX} [Remux-2160p][DV HDR10][TrueHD Atmos 7.1][HEVC]-FraMeSToR.eng.srt",
    );
    assert!(dest_sub.is_file());

    // 6. Switch template to Plex preset and run Organize Preview + Apply
    let mut plex_cfg = body["presets"]["plex"].clone();
    plex_cfg["recycle_bin_path"] = json!(recycle_dir.to_string_lossy().to_string());
    plex_cfg["use_ffprobe"] = json!(false);
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(plex_cfg.to_string()))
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
                .method(Method::POST)
                .uri("/api/v1/media-management/organize/preview")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "library_id": lib_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let preview = body_json(res).await;
    assert_eq!(preview["changes_count"], 1);
    assert_eq!(
        preview["items"][0]["target_relative_path"],
        "Dune - Part Two (2024) {tmdb-693134}/Dune - Part Two (2024) {edition-IMAX}.mkv"
    );
    assert_eq!(preview["items"][0]["sidecars"].as_array().unwrap().len(), 1);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/organize/apply")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "library_id": lib_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let applied = body_json(res).await;
    assert_eq!(applied["renamed"], 1);
    assert_eq!(applied["sidecars_moved"], 1);
    assert_eq!(applied["failed"], 0);

    let renamed_video = movies_dir
        .join("Dune - Part Two (2024) {tmdb-693134}")
        .join("Dune - Part Two (2024) {edition-IMAX}.mkv");
    let renamed_sub = movies_dir
        .join("Dune - Part Two (2024) {tmdb-693134}")
        .join("Dune - Part Two (2024) {edition-IMAX}.eng.srt");
    assert!(renamed_video.is_file());
    assert!(renamed_sub.is_file());
    assert!(!dest_path.exists());
}

#[tokio::test]
async fn scan_prunes_moved_files_and_organizes_multi_version_same_folder() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let old_folder = movies_dir.join("Spider.Man.Brand.New.Day.2026.m1080p.BluRay.x264-GeneMige");
    fs::create_dir_all(&old_folder).unwrap();

    let f_1080p =
        old_folder.join("Spider-Man - Brand New Day (2026) [BluRay-1080p][AC3 5.1][H.264]-GeneMige.mkv");
    let f_4k = old_folder.join("Spider.Man.Brand.New.Day.2026.2160p.UHD.BluRay.REMUX.mkv");
    fs::write(&f_1080p, b"fake-1080p").unwrap();
    fs::write(&f_4k, b"fake-4k-remux").unwrap();

    // Create a Movies library pointing at `movies_dir`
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
    let lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // 1. Initial scan discovers both versions as distinct version targets
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let scan1 = body_json(res).await;
    assert_eq!(scan1["files_indexed"], 2);
    assert_eq!(scan1["files_pruned"], 0);

    let items = media_items::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    let item_id = items[0].id.clone();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{item_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let detail1 = body_json(res).await;
    assert_eq!(detail1["versions"].as_array().unwrap().len(), 2);

    // 2. Organize preview + apply renames BOTH files into the new folder and cleans up the old folder
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/organize/preview")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "media_item_id": item_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let preview = body_json(res).await;
    assert_eq!(preview["total_files"], 2);
    assert_eq!(preview["changes_count"], 2);
    assert!(preview["items"][0]["version_label"].as_str().is_some());

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/organize/apply")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "media_item_id": item_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let applied = body_json(res).await;
    assert_eq!(applied["renamed"], 2);
    assert_eq!(applied["failed"], 0);
    assert!(!old_folder.exists(), "old folder should be removed once empty");

    // 3. Simulate external file move back into the old folder, then rescan:
    // ghost media_files row must be pruned so total files stays 2 (not 3!).
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{item_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let detail2 = body_json(res).await;
    let first_rel = detail2["versions"][0]["files"][0]["relative_path"]
        .as_str()
        .unwrap()
        .to_string();
    let current_file = movies_dir.join(&first_rel);
    fs::create_dir_all(&old_folder).unwrap();
    let moved_back = old_folder.join(current_file.file_name().unwrap());
    fs::rename(&current_file, &moved_back).unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let scan2 = body_json(res).await;
    assert_eq!(scan2["files_pruned"], 1);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{item_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let detail3 = body_json(res).await;
    let total_files: usize = detail3["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["files"].as_array().unwrap().len())
        .sum();
    assert_eq!(total_files, 2, "rescan must prune missing ghost file rows");

    // 4. Single-item Rescan Folder: delete one file on disk, drop an unrelated movie in root,
    // call POST /api/v1/library/items/{id}/rescan, and verify only this item's folder is rescanned.
    fs::remove_file(&moved_back).unwrap();
    let other_movie = movies_dir.join("Unrelated Movie (2025)");
    fs::create_dir_all(&other_movie).unwrap();
    fs::write(other_movie.join("Unrelated.Movie.2025.1080p.WEB-DL.mkv"), b"other").unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/library/items/{item_id}/rescan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let rescan_body = body_json(res).await;
    assert_eq!(rescan_body["summary"]["files_pruned"], 1);
    assert_eq!(rescan_body["summary"]["files_indexed"], 1);

    let total_files_after: usize = rescan_body["item"]["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["files"].as_array().unwrap().len())
        .sum();
    assert_eq!(total_files_after, 1);

    // Unrelated movie folder must NOT have been scanned into media_items
    let all_items = media_items::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(all_items.len(), 1);
}

#[tokio::test]
async fn simple_naming_template_disambiguates_multi_version_imports_and_organize() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let dl_dir = tmp.path().join("downloads");
    fs::create_dir_all(&movies_dir).unwrap();
    fs::create_dir_all(&dl_dir).unwrap();

    // Configure a simple naming template with NO quality and NO edition tokens.
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut cfg = body_json(res).await["config"].clone();
    cfg["movie_folder_format"] = json!("{Movie Title} ({Release Year})");
    cfg["movie_file_format"] = json!("{Movie Title} ({Release Year})");
    cfg["use_ffprobe"] = json!(false);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(cfg.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Create library via API + movie + 3 version targets sharing the same root folder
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
    let lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let root_id = root_folders::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap()
        .id;

    let now = Utc::now().fixed_offset();
    let item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(item_id.clone()),
        media_type: Set("movies".to_string()),
        tmdb_id: Set(Some(120)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        title: Set("The Fellowship of the Ring".to_string()),
        sort_title: Set("fellowship of the ring".to_string()),
        year: Set(Some(2001)),
        overview: Set(None),
        status: Set("released".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(178)),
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

    let vt_std = Uuid::new_v4().to_string();
    let vt_ext = Uuid::new_v4().to_string();
    let vt_4k = Uuid::new_v4().to_string();
    for (id, label, edition) in [
        (&vt_std, "HD-1080p", None),
        (&vt_ext, "HD-1080p (Extended)", Some("Extended".to_string())),
        (&vt_4k, "Ultra-HD", None),
    ] {
        version_targets::ActiveModel {
            id: Set(id.clone()),
            media_item_id: Set(item_id.clone()),
            library_id: Set(lib_id.clone()),
            root_folder_id: Set(root_id.clone()),
            label: Set(label.to_string()),
            folder_path: Set(movies_dir
                .join("The Fellowship of the Ring (2001)")
                .to_string_lossy()
                .to_string()),
            quality_profile_id: Set(None),
            monitored: Set(true),
            monitor_preset: Set("all".to_string()),
            edition: Set(edition),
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

    // Create 3 distinct downloaded source files
    let src_std = dl_dir.join("The.Fellowship.of.the.Ring.2001.1080p.BluRay.x264-GRP.mkv");
    let src_ext = dl_dir.join("The.Fellowship.of.the.Ring.2001.Extended.1080p.BluRay.x265-GRP.mkv");
    let src_4k = dl_dir.join("The.Fellowship.of.the.Ring.2001.2160p.UHD.BluRay.REMUX-GRP.mkv");
    fs::write(&src_std, b"standard-1080p-bytes").unwrap();
    fs::write(&src_ext, b"extended-1080p-bytes").unwrap();
    fs::write(&src_4k, b"uhd-2160p-bytes").unwrap();

    // 1. Import Standard -> uses exact simple template
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/import")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "source_path": src_std.to_string_lossy(),
                        "version_target_id": vt_std,
                        "mode": "move"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let imp_std = body_json(res).await;
    assert_eq!(imp_std["disambiguated"], false);
    assert_eq!(
        imp_std["relative_path"],
        "The Fellowship of the Ring (2001)/The Fellowship of the Ring (2001).mkv"
    );

    // 2. Import Extended -> must NOT overwrite Standard; auto-appends `{edition-Extended}`
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/import")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "source_path": src_ext.to_string_lossy(),
                        "version_target_id": vt_ext,
                        "mode": "move"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let imp_ext = body_json(res).await;
    assert_eq!(imp_ext["disambiguated"], true);
    assert!(imp_ext["warning"].as_str().is_some());
    assert_eq!(
        imp_ext["relative_path"],
        "The Fellowship of the Ring (2001)/The Fellowship of the Ring (2001) {edition-Extended}.mkv"
    );

    // 3. Import 4K -> must NOT overwrite Standard or Extended; auto-appends ` - 2160p`
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/import")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "source_path": src_4k.to_string_lossy(),
                        "version_target_id": vt_4k,
                        "mode": "move"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let imp_4k = body_json(res).await;
    assert_eq!(imp_4k["disambiguated"], true);
    assert_eq!(
        imp_4k["relative_path"],
        "The Fellowship of the Ring (2001)/The Fellowship of the Ring (2001) - 2160p.mkv"
    );

    // All 3 files exist intact on disk
    let folder = movies_dir.join("The Fellowship of the Ring (2001)");
    assert_eq!(
        fs::read(folder.join("The Fellowship of the Ring (2001).mkv")).unwrap(),
        b"standard-1080p-bytes"
    );
    assert_eq!(
        fs::read(folder.join("The Fellowship of the Ring (2001) {edition-Extended}.mkv")).unwrap(),
        b"extended-1080p-bytes"
    );
    assert_eq!(
        fs::read(folder.join("The Fellowship of the Ring (2001) - 2160p.mkv")).unwrap(),
        b"uhd-2160p-bytes"
    );

    // 4. Organize preview is completely idempotent (0 changes, 0 conflicts, warning surfaced)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/organize/preview")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "media_item_id": item_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let preview = body_json(res).await;
    assert_eq!(preview["total_files"], 3);
    assert_eq!(preview["changes_count"], 0);
    assert_eq!(preview["conflicts_count"], 0);
    assert!(!preview["warnings"].as_array().unwrap().is_empty());

    // 5. Deleting a single version in a shared folder deletes only its file, keeping folder + siblings
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!(
                    "/api/v1/library/items/{item_id}/versions/{vt_4k}?delete_files=true"
                ))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!folder.join("The Fellowship of the Ring (2001) - 2160p.mkv").exists());
    assert!(folder.is_dir(), "shared folder must stay when sibling versions remain");
    assert!(folder.join("The Fellowship of the Ring (2001).mkv").exists());

    // Add a leftover sidecar/subtitle in the folder to verify full folder cleanup on title delete
    fs::write(folder.join("The Fellowship of the Ring (2001).en.srt"), b"subs").unwrap();

    // 6. Deleting the entire movie with delete_files=true deletes remaining files AND the folder
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{item_id}?delete_files=true"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(!folder.exists(), "movie folder should be removed on title delete");
    assert!(movies_dir.is_dir(), "library root folder must never be deleted");
}

#[tokio::test]
async fn obfuscated_import_and_reorganize_preserves_edition_and_original_filename() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let downloads_dir = tmp.path().join("downloads");
    fs::create_dir_all(&movies_dir).unwrap();
    fs::create_dir_all(&downloads_dir).unwrap();

    // Start with a minimal template that omits {edition-{Edition}} and -{Release Group}
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut cfg = body_json(res).await["config"].clone();
    cfg["movie_folder_format"] = json!("{Movie Title} ({Release Year})");
    cfg["movie_file_format"] = json!("{Movie Title} ({Release Year})");
    cfg["use_ffprobe"] = json!(false);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(cfg.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Create library + movie item + standard version target (no edition locked on target)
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
                        "default_tier": "2160p",
                        "root_paths": [movies_dir.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_id = body_json(res).await["id"].as_str().unwrap().to_string();
    let root_id = root_folders::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap()
        .id;

    let now = Utc::now().fixed_offset();
    let item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(item_id.clone()),
        media_type: Set("movies".into()),
        tmdb_id: Set(Some(693134)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        title: Set("Dune: Part Two".into()),
        sort_title: Set("dune: part two".into()),
        year: Set(Some(2024)),
        overview: Set(None),
        status: Set("released".into()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(166)),
        genres: Set(None),
        content_rating: Set(None),
        original_language: Set(None),
        in_cinemas_date: Set(None),
        digital_release_date: Set(None),
        physical_release_date: Set(None),
        minimum_availability: Set("released".into()),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        series_type: Set("standard".into()),
        use_season_folders: Set(true),
        broadcast_type: Set(None),
        network_name: Set(None),
        tvmaze_id: Set(None),
        anilist_id: Set(None),
        anidb_id: Set(None),
        mal_id: Set(None),
        episode_ordering: Set("tmdb_aired".into()),
        tmdb_episode_group_id: Set(None),
        aliases_json: Set("[]".into()),
        tags_json: Set("[]".into()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let vt_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(vt_id.clone()),
        media_item_id: Set(item_id.clone()),
        library_id: Set(lib_id),
        root_folder_id: Set(root_id),
        label: Set("4K".into()),
        folder_path: Set(movies_dir
            .join("Dune - Part Two (2024)")
            .to_string_lossy()
            .to_string()),
        quality_profile_id: Set(None),
        monitored: Set(true),
        monitor_preset: Set("all".into()),
        edition: Set(None),
        minimum_availability: Set(None),
        tags_json: Set("[]".into()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // Import an obfuscated Usenet file with the grabbed release_title
    let src_file = downloads_dir.join("9a8b7c6d5e4f.mkv");
    fs::write(&src_file, b"obfuscated-imax-remux").unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/import")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "source_path": src_file.to_string_lossy(),
                        "version_target_id": vt_id,
                        "mode": "move",
                        "release_title": "Dune.Part.Two.2024.IMAX.2160p.UHD.BluRay.REMUX-FraMeSToR"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Detail API exposes both file-level edition and original_filename
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{item_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let detail = body_json(res).await;
    let file_json = &detail["versions"][0]["files"][0];
    assert_eq!(file_json["edition"], "IMAX");
    assert_eq!(
        file_json["original_filename"],
        "Dune.Part.Two.2024.IMAX.2160p.UHD.BluRay.REMUX-FraMeSToR.mkv"
    );
    assert_eq!(file_json["release_group"], "FraMeSToR");

    // Switch template to include {edition-{Edition}} and -{Release Group}, then preview organize
    cfg["movie_file_format"] =
        json!("{Movie Title} ({Release Year}) {edition-{Edition}} [{Quality Full}]-{Release Group}");
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(cfg.to_string()))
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
                .method(Method::POST)
                .uri("/api/v1/media-management/organize/preview")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "media_item_id": item_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let preview = body_json(res).await;
    assert_eq!(preview["changes_count"], 1);
    let target_rel = preview["items"][0]["target_relative_path"].as_str().unwrap();
    assert!(
        target_rel.contains("{edition-IMAX}"),
        "expected {{edition-IMAX}} in target path, got: {target_rel}"
    );
    assert!(
        target_rel.contains("-FraMeSToR.mkv"),
        "expected -FraMeSToR.mkv in target path, got: {target_rel}"
    );
}

#[tokio::test]
async fn delete_empty_folders_respected_by_file_and_target_deletes() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("movies");
    let movie_a_dir = root.join("Movie A (2024)");
    let movie_b_dir = root.join("Movie B (2024)");
    std::fs::create_dir_all(&movie_a_dir).unwrap();
    std::fs::create_dir_all(&movie_b_dir).unwrap();
    let file_a = movie_a_dir.join("Movie A (2024).mkv");
    let file_b = movie_b_dir.join("Movie B (2024).mkv");
    std::fs::write(&file_a, b"movie-a-bytes").unwrap();
    std::fs::write(&file_b, b"movie-b-bytes").unwrap();

    // Create library + root folder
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
                        "root_paths": [root.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_json = body_json(res).await;
    let lib_id = lib_json["id"].as_str().unwrap().to_string();

    // Scan library to create media_items, version_targets, and media_files
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Fetch library items
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items?library_id={lib_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let items = body_json(res).await;
    let arr = items.as_array().unwrap();
    let item_a = arr.iter().find(|i| i["title"] == "Movie A").unwrap();
    let item_b = arr.iter().find(|i| i["title"] == "Movie B").unwrap();
    let item_a_id = item_a["id"].as_str().unwrap().to_string();
    let file_a_id = item_a["versions"][0]["files"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let item_b_id = item_b["id"].as_str().unwrap().to_string();

    // 1. Default delete_empty_folders = true -> DELETE single media file removes empty parent folder
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{item_a_id}/files/{file_a_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!file_a.exists(), "Movie A file should be deleted");
    assert!(
        !movie_a_dir.exists(),
        "empty parent folder should be deleted when delete_empty_folders is true"
    );
    assert!(root.exists(), "library root folder must never be deleted");

    // 2. Disable delete_empty_folders -> DELETE item with ?delete_files=true deletes file but keeps empty folder
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let mut cfg = body_json(res).await;
    cfg["delete_empty_folders"] = json!(false);
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(cfg.to_string()))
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
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{item_b_id}?delete_files=true"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(!file_b.exists(), "Movie B file should be deleted");
    assert!(
        movie_b_dir.exists(),
        "empty folder should be preserved when delete_empty_folders is false"
    );
}

#[tokio::test]
async fn media_management_recycle_cleanup_unmonitor_deleted_and_settings_roundtrip() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let root = tempfile::tempdir().unwrap();
    let recycle = tempfile::tempdir().unwrap();
    let movie_dir = root.path().join("Dune (2021)");
    std::fs::create_dir_all(&movie_dir).unwrap();
    let movie_file = movie_dir.join("Dune.2021.1080p.BluRay.mkv");
    std::fs::write(&movie_file, b"video").unwrap();

    // Update settings with recycle_bin_path, recycle_bin_cleanup_days, minimum_free_space_mb,
    // create_empty_folders, and unmonitor_deleted_media
    let cfg = marquee::library::media_management::MediaManagementConfig {
        recycle_bin_path: Some(recycle.path().to_string_lossy().to_string()),
        recycle_bin_cleanup_days: 7,
        minimum_free_space_mb: 50,
        create_empty_folders: true,
        unmonitor_deleted_media: true,
        ..Default::default()
    };

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(serde_json::to_string(&cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let saved = body_json(res).await;
    assert_eq!(saved["config"]["recycle_bin_cleanup_days"], 7);
    assert_eq!(saved["config"]["minimum_free_space_mb"], 50);
    assert_eq!(saved["config"]["create_empty_folders"], true);
    assert_eq!(saved["config"]["unmonitor_deleted_media"], true);

    // Recycle bin cleanup skips fresh files and purges expired files
    let fresh_file = recycle.path().join("fresh.mkv");
    std::fs::write(&fresh_file, b"fresh").unwrap();
    let removed = marquee::library::importer::cleanup_recycle_bin(&cfg).unwrap();
    assert_eq!(removed, 0);
    assert!(fresh_file.exists());

    // Create library with monitor_on_scan = true, scan movie, delete file on disk, rescan -> unmonitored!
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
                        "monitor_on_scan": true,
                        "root_paths": [root.path().to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Confirm initially monitored
    let targets = marquee::db::entities::version_targets::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(targets.len(), 1);
    assert!(targets[0].monitored);

    // Delete file on disk and rescan -> target becomes unmonitored
    std::fs::remove_file(&movie_file).unwrap();
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let targets_after = marquee::db::entities::version_targets::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(targets_after.len(), 1);
    assert!(
        !targets_after[0].monitored,
        "deleted movie target should be unmonitored when unmonitor_deleted_media is enabled"
    );
}

#[tokio::test]
async fn safety_guards_protect_unmounted_roots_non_marquee_recycle_files_and_blackhole_overlap() {
    use sea_orm::EntityTrait;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Recycle bin cleanup must ONLY delete files with Marquee's YYYYMMDDHHMMSS_<8hex>_ prefix,
    // never arbitrary pre-existing files (even if old).
    let recycle = tempfile::tempdir().unwrap();
    let non_marquee_file = recycle.path().join("personal_backup_2019.mkv");
    let expired_recycled_file = recycle
        .path()
        .join("20200101000000_deadbeef_old_upgrade.mkv");
    std::fs::write(&non_marquee_file, b"keep-me").unwrap();
    std::fs::write(&expired_recycled_file, b"purge-me").unwrap();

    let mm_cfg = marquee::library::media_management::MediaManagementConfig {
        recycle_bin_path: Some(recycle.path().to_string_lossy().to_string()),
        recycle_bin_cleanup_days: 7,
        ..Default::default()
    };
    let removed = marquee::library::importer::cleanup_recycle_bin(&mm_cfg).unwrap();
    assert_eq!(removed, 1, "only the expired Marquee-recycled file should be purged");
    assert!(!expired_recycled_file.exists());
    assert!(
        non_marquee_file.exists(),
        "pre-existing non-Marquee file must never be deleted by recycle bin cleanup"
    );

    // 2. Empty-mountpoint guard: if a root folder with indexed files suddenly reads 0 entries
    // (simulating an unmounted NFS/SMB share), scanning must skip pruning and keep DB rows intact.
    let root = tempfile::tempdir().unwrap();
    let movie_dir = root.path().join("Safe Movie (2024)");
    std::fs::create_dir_all(&movie_dir).unwrap();
    let movie_file = movie_dir.join("Safe.Movie.2024.1080p.WEB-DL.mkv");
    std::fs::write(&movie_file, b"video").unwrap();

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
                        "name": "Safety Movies",
                        "media_type": "movies",
                        "monitor_on_scan": true,
                        "root_paths": [root.path().to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let files_before = marquee::db::entities::media_files::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(files_before.len(), 1);

    // Simulate an unmounted share: root directory still exists and is readable, but has 0 entries.
    std::fs::remove_dir_all(&movie_dir).unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let files_after = marquee::db::entities::media_files::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        files_after.len(),
        1,
        "empty root folder with indexed files must not prune media_files rows"
    );

    // 3. Blackhole completed_path / watch_path cannot overlap with a configured library root folder.
    let bh_watch = tempfile::tempdir().unwrap();
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "name": "Bad Blackhole",
                        "client_type": "torrent_blackhole",
                        "base_url": bh_watch.path().to_string_lossy(),
                        "seed_relocate_path": root.path().to_string_lossy(),
                        "priority": 10,
                        "enabled": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::BAD_REQUEST,
        "Blackhole completed_path overlapping a library root folder must be rejected"
    );

    // 4. Read-Only Safe Mode blocks disk deletions and organize/apply while preserving files on disk.
    let ro_cfg = marquee::library::media_management::MediaManagementConfig {
        read_only_mode: true,
        ..Default::default()
    };
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(serde_json::to_string(&ro_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Confirm /api/v1/auth/status advertises read_only_mode = true
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let auth_status = body_json(res).await;
    assert_eq!(auth_status["read_only_mode"], true);
    assert_eq!(auth_status["recycle_bin_configured"], false);

    // Attempting to delete the indexed item with delete_files=true must be rejected with 403
    let item_id = marquee::db::entities::media_items::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap()[0]
        .id
        .clone();
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{item_id}?delete_files=true"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Attempting to run organize/apply must also be rejected with 403
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-management/organize/apply")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "library_id": lib_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[test]
fn recycle_or_remove_refuses_directories_even_with_recycle_bin_configured() {
    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let recycle_dir = tmp.path().join("recycle");
    let sibling_dir = movies_dir.join("Sibling Movie (2024)");
    fs::create_dir_all(&sibling_dir).unwrap();
    fs::create_dir_all(&recycle_dir).unwrap();
    let sibling_file = sibling_dir.join("Sibling Movie (2024).mkv");
    fs::write(&sibling_file, b"precious-movie").unwrap();

    let cfg = marquee::library::media_management::MediaManagementConfig {
        recycle_bin_path: Some(recycle_dir.to_string_lossy().to_string()),
        ..Default::default()
    };

    // Must refuse to move or remove a directory even when recycle_bin_path is configured
    let err = marquee::library::importer::recycle_or_remove(&movies_dir, &cfg)
        .expect_err("recycle_or_remove must reject directories");
    assert!(
        err.to_string().to_lowercase().contains("directory"),
        "unexpected error: {err}"
    );
    assert!(movies_dir.is_dir(), "library root folder must remain intact");
    assert!(sibling_file.is_file(), "sibling movie must remain intact");
    assert!(
        fs::read_dir(&recycle_dir).unwrap().next().is_none(),
        "recycle bin must remain empty"
    );
}

#[tokio::test]
async fn blast_radius_poisoned_relative_path_cannot_wipe_root_folder() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let recycle_dir = tmp.path().join("recycle");
    let sibling_dir = movies_dir.join("Keep Me (2024)");
    fs::create_dir_all(&sibling_dir).unwrap();
    fs::create_dir_all(&recycle_dir).unwrap();
    let sibling_file = sibling_dir.join("Keep Me (2024).mkv");
    fs::write(&sibling_file, b"do-not-delete").unwrap();

    // Configure recycle bin on the same filesystem (the scenario where rename() works on dirs)
    let cfg = marquee::library::media_management::MediaManagementConfig {
        recycle_bin_path: Some(recycle_dir.to_string_lossy().to_string()),
        use_ffprobe: false,
        ..Default::default()
    };
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(serde_json::to_string(&cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Create library pointing at movies_dir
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
    let lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let rf = root_folders::Entity::find()
        .all(&app.state.db)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();

    let now = Utc::now().fixed_offset();
    let item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(item_id.clone()),
        media_type: Set("movies".to_string()),
        tmdb_id: Set(Some(999001)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        title: Set("Poisoned Path Test".to_string()),
        sort_title: Set("poisoned path test".to_string()),
        year: Set(Some(2024)),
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
        tags_json: Set("[]".to_string()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let target_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(target_id.clone()),
        media_item_id: Set(item_id.clone()),
        library_id: Set(lib_id),
        root_folder_id: Set(rf.id),
        label: Set("1080p".to_string()),
        folder_path: Set(movies_dir.to_string_lossy().to_string()),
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

    // Insert poisoned media_files rows pointing to "." and ""
    let dot_file_id = Uuid::new_v4().to_string();
    marquee::db::entities::media_files::ActiveModel {
        id: Set(dot_file_id.clone()),
        version_target_id: Set(target_id.clone()),
        episode_id: Set(None),
        relative_path: Set(".".to_string()),
        size_bytes: Set(100),
        resolution: Set(None),
        video_codec: Set(None),
        hdr_format: Set(None),
        audio_codec: Set(None),
        audio_channels: Set(None),
        release_group: Set(None),
        quality_source: Set(None),
        quality_tier: Set(None),
        custom_format_score: Set(Some(0)),
        edition: Set(None),
        original_filename: Set(None),
        media_info_json: Set(None),
        discovered_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let empty_file_id = Uuid::new_v4().to_string();
    marquee::db::entities::media_files::ActiveModel {
        id: Set(empty_file_id),
        version_target_id: Set(target_id),
        episode_id: Set(None),
        relative_path: Set(String::new()),
        size_bytes: Set(100),
        resolution: Set(None),
        video_codec: Set(None),
        hdr_format: Set(None),
        audio_codec: Set(None),
        audio_channels: Set(None),
        release_group: Set(None),
        quality_source: Set(None),
        quality_tier: Set(None),
        custom_format_score: Set(Some(0)),
        edition: Set(None),
        original_filename: Set(None),
        media_info_json: Set(None),
        discovered_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 1. Direct file delete on "." must return 400 Bad Request and leave root intact
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{item_id}/files/{dot_file_id}"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert!(movies_dir.is_dir());
    assert!(sibling_file.is_file());

    // 2. Deleting the entire media item with delete_files=true must NOT touch root or sibling
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/library/items/{item_id}?delete_files=true"))
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(movies_dir.is_dir(), "library root folder must survive");
    assert!(sibling_file.is_file(), "sibling movie must survive");
    assert!(
        fs::read_dir(&recycle_dir).unwrap().next().is_none(),
        "recycle bin must remain empty"
    );
}

#[tokio::test]
async fn arr_v3_media_management_validates_recycle_bin_path() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let nested_recycle = movies_dir.join(".trash");
    let safe_recycle = tmp.path().join("recycle");
    fs::create_dir_all(&movies_dir).unwrap();
    fs::create_dir_all(&safe_recycle).unwrap();

    // Create an API key for /api/v3
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::COOKIE, &cookie)
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "name": "arr-test", "scopes": ["system.settings"] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let api_key = body_json(res).await["raw_key"].as_str().unwrap().to_string();

    // Create library pointing at movies_dir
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

    // 1. Overlapping recycleBin (root folder itself) must be rejected via /api/v3
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v3/config/mediamanagement")
                .header("x-api-key", &api_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "recycleBin": movies_dir.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 2. Subdirectory inside root folder must also be rejected
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v3/config/mediamanagement")
                .header("x-api-key", &api_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "recycleBin": nested_recycle.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 3. Separate non-overlapping recycleBin must succeed
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v3/config/mediamanagement")
                .header("x-api-key", &api_key)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "recycleBin": safe_recycle.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}
