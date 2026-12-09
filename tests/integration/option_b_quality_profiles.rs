use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use crate::common::{TestApp, body_json, extract_cookie_pair};
use serde_json::json;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

async fn setup_admin(app: &TestApp) -> String {
    let res = app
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
                        "password": "supersecurepassword"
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
async fn seeded_profiles_scoring_size_limits_and_upgrade_decisions() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Seeded profiles and custom formats exist immediately on startup
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/quality/profiles")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let profiles = body_json(res).await;
    let profiles_arr = profiles.as_array().unwrap();
    assert!(profiles_arr.len() >= 4);

    let remux_profile_id = profiles_arr
        .iter()
        .find(|p| p["name"] == "Remux 2160p")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 2. High-quality 4K Remux with DV+HDR10 + TrueHD Atmos -> Accepted with +2000 score, upgrades WEBDL-2160p
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/evaluate")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "profile_id": remux_profile_id,
                        "release_title": "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR.mkv",
                        "current_release_title": "Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.H.265-NTb.mkv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let eval = body_json(res).await;
    assert_eq!(eval["evaluation"]["accepted"], true);
    assert_eq!(eval["evaluation"]["quality"], "Remux-2160p");
    assert_eq!(eval["evaluation"]["custom_format_score"], 2000);
    assert_eq!(eval["upgrade_decision"]["should_upgrade"], true);

    // 3. CAM release -> Rejected by LQ / Cam / Telesync (-10000)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/evaluate")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "profile_id": remux_profile_id,
                        "release_title": "Dune.Part.Two.2024.2160p.WEB-DL.HDCAM-BADGRP.mkv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cam_eval = body_json(res).await;
    assert_eq!(cam_eval["evaluation"]["accepted"], false);
    assert_eq!(cam_eval["evaluation"]["custom_format_score"], -10000);

    // 4. Create custom profile with strict size cap (max 50 MB/min) -> reject oversized 68 GB / 100 min release
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/profiles")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Compact 4K",
                        "media_type": "movies",
                        "upgrade_allowed": true,
                        "cutoff_quality": "WEBDL-2160p",
                        "qualities": [
                            { "name": "WEBDL-2160p", "allowed": true, "min_mb_per_min": 5.0, "max_mb_per_min": 50.0 }
                        ],
                        "format_scores": {}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let compact_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/evaluate")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "profile_id": compact_id,
                        "release_title": "Movie.2024.2160p.WEB-DL.H.265-GRP.mkv",
                        "size_bytes": 20_u64 * 1024 * 1024 * 1024,
                        "runtime_mins": 100
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let size_eval = body_json(res).await;
    assert_eq!(size_eval["evaluation"]["accepted"], false);
    assert!(
        size_eval["evaluation"]["rejection_reasons"][0]
            .as_str()
            .unwrap()
            .contains("exceeds maximum")
    );
}

#[tokio::test]
async fn native_profilarr_yaml_and_trash_json_sync_and_idempotent_resync() {
    let mock_repo = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Mock Profilarr YAML mirror
    Mock::given(method("GET"))
        .and(path("/profilarr/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "custom_formats": ["cf/imax.yml"],
            "profiles": ["profiles/dictionarry-4k.yml"]
        })))
        .mount(&mock_repo)
        .await;

    Mock::given(method("GET"))
        .and(path("/profilarr/cf/imax.yml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"
name: IMAX Enhanced
description: Matches IMAX Enhanced releases
conditions:
  - name: IMAX Tag
    type: release_title
    pattern: '\bIMAX\b'
    required: true
    negate: false
"#,
        ))
        .mount(&mock_repo)
        .await;

    Mock::given(method("GET"))
        .and(path("/profilarr/profiles/dictionarry-4k.yml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"
name: Dictionarry 4K Balanced
upgradesAllowed: true
cutoff: Bluray-2160p
minCustomFormatScore: 0
upgradeUntilScore: 5000
qualities:
  - name: Bluray-2160p
    allowed: true
  - name: WEBDL-2160p
    allowed: true
custom_formats:
  - name: IMAX Enhanced
    score: 800
"#,
        ))
        .mount(&mock_repo)
        .await;

    // 2. Mock TRaSH Guides JSON mirror
    Mock::given(method("GET"))
        .and(path("/trash/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "custom_formats": ["cf/remux-tier-01.json"],
            "profiles": ["profiles/trash-uhd.json"]
        })))
        .mount(&mock_repo)
        .await;

    Mock::given(method("GET"))
        .and(path("/trash/cf/remux-tier-01.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "trash_id": "4d74ac4c4db0b64bff6ce0cffef99bf0",
            "name": "TRaSH Remux Tier 01",
            "includeCustomFormatWhenRenaming": false,
            "specifications": [
                {
                    "name": "FraMeSToR",
                    "implementation": "ReleaseGroupSpecification",
                    "negate": false,
                    "required": false,
                    "fields": { "value": "^FraMeSToR$" }
                }
            ]
        })))
        .mount(&mock_repo)
        .await;

    Mock::given(method("GET"))
        .and(path("/trash/profiles/trash-uhd.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "trash_id": "64fb5f9858489bdac2af690e27c8f42f",
            "name": "TRaSH UHD Bluray + WEB",
            "upgradeAllowed": true,
            "cutoff": "Remux-2160p",
            "minFormatScore": 0,
            "cutoffFormatScore": 10000,
            "items": [
                { "name": "Remux-2160p", "allowed": true },
                { "name": "WEBDL-2160p", "allowed": true }
            ],
            "formatItems": {
                "TRaSH Remux Tier 01": "4d74ac4c4db0b64bff6ce0cffef99bf0"
            },
            "formatScores": {
                "TRaSH Remux Tier 01": 1950
            }
        })))
        .mount(&mock_repo)
        .await;

    // Create & run Profilarr sync source
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/sync/sources")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Test Profilarr",
                        "kind": "profilarr",
                        "repo_url": format!("{}/profilarr", mock_repo.uri()),
                        "branch": "main",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let prof_src_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/quality/sync/sources/{prof_src_id}/run"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let summary = body_json(res).await;
    assert_eq!(summary["formats_synced"], 1);
    assert_eq!(summary["profiles_synced"], 1);

    // Create & run TRaSH sync source TWICE to verify idempotent upsert
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/sync/sources")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Test TRaSH",
                        "kind": "trash",
                        "repo_url": format!("{}/trash", mock_repo.uri()),
                        "branch": "master",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let trash_src_id = body_json(res).await["id"].as_str().unwrap().to_string();

    for _ in 0..2 {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/v1/quality/sync/sources/{trash_src_id}/run"))
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    // Verify synced profiles exist and evaluate a FraMeSToR IMAX release against TRaSH profile
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/quality/profiles")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let profiles = body_json(res).await;
    let trash_profiles: Vec<_> = profiles
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"] == "TRaSH UHD Bluray + WEB")
        .collect();
    assert_eq!(trash_profiles.len(), 1, "idempotent re-sync must not duplicate profiles");
    let trash_profile_id = trash_profiles[0]["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/evaluate")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "profile_id": trash_profile_id,
                        "release_title": "Interstellar.2014.IMAX.2160p.UHD.BluRay.REMUX.HEVC-FraMeSToR.mkv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let eval = body_json(res).await;
    assert_eq!(eval["evaluation"]["accepted"], true);
    assert_eq!(eval["evaluation"]["custom_format_score"], 1950);

    // Direct paste import of a Profilarr YAML Custom Format
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/import")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "kind": "profilarr",
                        "media_type": "movies",
                        "payload": "name: Repack Proper\nconditions:\n  - name: Repack\n    type: release_title\n    pattern: '\\b(REPACK|PROPER)\\b'\n    required: true\n"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let imported = body_json(res).await;
    assert_eq!(imported["formats_synced"], 1);
}

#[tokio::test]
async fn global_size_limits_and_profile_simulator() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Default global size limits are TRaSH Recommended
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/quality/size-limits")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let limits = body_json(res).await;
    assert_eq!(limits["preset"], "trash");
    assert!(limits["tiers"].as_array().unwrap().len() >= 10);

    // 2. Switch to Home Server Balanced preset
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/size-limits/preset")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "preset": "balanced" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let balanced = body_json(res).await;
    assert_eq!(balanced["preset"], "balanced");

    // 3. Simulate seeded HD-1080p profile
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/quality/profiles")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let profiles = body_json(res).await;
    let hd_id = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "HD-1080p")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/simulate")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "profile_id": hd_id,
                        "custom_release_title": "The.Matrix.1999.1080p.BluRay.TrueHD.Atmos.x264-SPARKS",
                        "custom_size_gb": 12.0,
                        "runtime_mins": 120
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sim = body_json(res).await;
    assert!(!sim["summary"]["will_download"].as_array().unwrap().is_empty());
    assert!(!sim["summary"]["will_block"].as_array().unwrap().is_empty());
    assert!(sim["best_pick"].is_object());
    assert_eq!(sim["best_pick"]["accepted"], true);
    assert_eq!(sim["best_pick"]["quality"], "Bluray-1080p");
}

#[tokio::test]
async fn external_profilarr_arr_v3_compatibility_shim() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Create a Marquee API key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "name": "Profilarr" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let key_json = body_json(res).await;
    let api_key = key_json["raw_key"].as_str().unwrap().to_string();

    // 2. Radarr system/status via ?apikey= query param
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/radarr/api/v3/system/status?apikey={api_key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let radarr_status = body_json(res).await;
    assert_eq!(radarr_status["appName"], "Radarr");

    // 3. Sonarr system/status via X-Api-Key header
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sonarr/api/v3/system/status")
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sonarr_status = body_json(res).await;
    assert_eq!(sonarr_status["appName"], "Sonarr");

    // 4. Push a Custom Format from Profilarr to /radarr/api/v3/customformat
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/customformat")
                .header("content-type", "application/json")
                .header("x-api-key", &api_key)
                .body(Body::from(
                    json!({
                        "name": "Profilarr IMAX Test",
                        "includeCustomFormatWhenRenaming": false,
                        "specifications": [
                            {
                                "name": "IMAX",
                                "implementation": "ReleaseTitleSpecification",
                                "negate": false,
                                "required": true,
                                "fields": [{ "name": "value", "value": "\\bIMAX\\b" }]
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
    let cf = body_json(res).await;
    let cf_int_id = cf["id"].as_i64().unwrap();
    assert!(cf_int_id > 0);

    // 5. Push a Quality Profile from Profilarr to /radarr/api/v3/qualityprofile
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/qualityprofile")
                .header("content-type", "application/json")
                .header("x-api-key", &api_key)
                .body(Body::from(
                    json!({
                        "name": "Profilarr 1080p Balanced",
                        "upgradeAllowed": true,
                        "cutoff": 6,
                        "minFormatScore": 0,
                        "cutoffFormatScore": 1000,
                        "minUpgradeFormatScore": 1,
                        "items": [
                            { "allowed": true, "quality": { "id": 6, "name": "Bluray-1080p" } },
                            { "allowed": true, "quality": { "id": 7, "name": "WEBDL-1080p" } }
                        ],
                        "formatItems": [
                            { "format": cf_int_id, "name": "Profilarr IMAX Test", "score": 800 }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let qp = body_json(res).await;
    let qp_int_id = qp["id"].as_i64().unwrap();
    assert_eq!(qp["name"], "Profilarr 1080p Balanced");

    // 6. Delete created profile & format cleanly via /radarr/api/v3
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/radarr/api/v3/qualityprofile/{qp_int_id}"))
                .header("x-api-key", &api_key)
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
                .method(Method::DELETE)
                .uri(format!("/radarr/api/v3/customformat/{cf_int_id}"))
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn arr_v3_json_404_subpath_urlbase_and_media_type_preservation() {
    let app = TestApp::with_options(Some("https://media.example.com/marquee"), None, 100).await;
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/marquee/api/v1/auth/setup")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "username": "v3admin",
                        "email": "v3admin@example.com",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let cookie = extract_cookie_pair(&res);

    // Create API key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/marquee/api/v1/security/api-keys")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "name": "Recyclarr" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let api_key = body_json(res).await["raw_key"]
        .as_str()
        .unwrap()
        .to_string();

    // 1. system/status reports urlBase including PUBLIC_URL subpath
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/marquee/radarr/api/v3/system/status")
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let status = body_json(res).await;
    assert_eq!(status["urlBase"], "/marquee/radarr");

    // 2. Unmatched Arr v3 endpoint returns 404 JSON (not 200 index.html)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/marquee/radarr/api/v3/does-not-exist")
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let ct = res
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(ct.contains("application/json"), "expected JSON 404, got {ct}");

    // 3. Updating a built-in "any" quality profile via /radarr preserves media_type="any"
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/marquee/radarr/api/v3/qualityprofile")
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let profiles = body_json(res).await;
    let hd_profile = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "HD-1080p")
        .expect("HD-1080p should exist")
        .clone();
    let hd_id = hd_profile["id"].as_i64().unwrap();

    // Empty name must be rejected with 400
    let mut bad_profile = hd_profile.clone();
    bad_profile["name"] = json!("   ");
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/marquee/radarr/api/v3/qualityprofile/{hd_id}"))
                .header("content-type", "application/json")
                .header("x-api-key", &api_key)
                .body(Body::from(bad_profile.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Valid PUT via /radarr must NOT remove HD-1080p from /sonarr
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/marquee/radarr/api/v3/qualityprofile/{hd_id}"))
                .header("content-type", "application/json")
                .header("x-api-key", &api_key)
                .body(Body::from(hd_profile.to_string()))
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
                .uri("/marquee/sonarr/api/v3/qualityprofile")
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sonarr_profiles = body_json(res).await;
    assert!(
        sonarr_profiles
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "HD-1080p"),
        "HD-1080p ('any') must remain visible on /sonarr after PUT via /radarr"
    );

    // /radarr/api & /sonarr/api return JSON version discovery (not SPA HTML)
    for discovery_uri in ["/marquee/api", "/marquee/radarr/api", "/marquee/sonarr/api"] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(discovery_uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "expected 200 for {discovery_uri}");
        let body = body_json(res).await;
        assert_eq!(body["current"], "v3");
    }

    // GET /customformat/schema returns specification templates
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/marquee/radarr/api/v3/customformat/schema")
                .header("x-api-key", &api_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let schema = body_json(res).await;
    assert!(
        schema
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["implementation"] == "ReleaseTitleSpecification")
    );
}

#[tokio::test]
async fn arr_v3_wave1_bazarr_and_dashboard_read_endpoints() {
    use chrono::Utc;
    use marquee::db::entities::{
        episodes, libraries, media_files, media_items, root_folders, seasons, version_targets,
    };
    use sea_orm::{ActiveModelTrait, Set};
    use uuid::Uuid;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Seed a Movie library + TV library + root folders + items + files
    let now = Utc::now().fixed_offset();
    let movie_dir = tempfile::tempdir().unwrap();
    let tv_dir = tempfile::tempdir().unwrap();

    let movie_lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(movie_lib_id.clone()),
        name: Set("Movies".to_string()),
        media_type: Set("movies".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_minimum_availability: Set("released".to_string()),
        default_monitor_preset: Set("all".to_string()),
        default_use_season_folders: Set(true),
        default_tags_json: Set(json!(["4k"]).to_string()),
        monitor_on_scan: Set(false),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let movie_rf_id = Uuid::new_v4().to_string();
    root_folders::ActiveModel {
        id: Set(movie_rf_id.clone()),
        library_id: Set(movie_lib_id.clone()),
        path: Set(movie_dir.path().to_string_lossy().into_owned()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let movie_item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(movie_item_id.clone()),
        media_type: Set("movies".to_string()),
        tmdb_id: Set(Some(693134)),
        tvdb_id: Set(None),
        imdb_id: Set(Some("tt15239678".to_string())),
        title: Set("Dune: Part Two".to_string()),
        sort_title: Set("dune: part two".to_string()),
        year: Set(Some(2024)),
        overview: Set(Some("Paul Atreides unites with the Fremen.".to_string())),
        status: Set("released".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(166)),
        genres: Set(None),
        content_rating: Set(Some("PG-13".to_string())),
        original_language: Set(Some("en".to_string())),
        in_cinemas_date: Set(Some("2024-03-01".to_string())),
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
        tags_json: Set(json!(["sci-fi"]).to_string()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let movie_vt_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(movie_vt_id.clone()),
        media_item_id: Set(movie_item_id.clone()),
        library_id: Set(movie_lib_id.clone()),
        root_folder_id: Set(movie_rf_id.clone()),
        label: Set("4K".to_string()),
        folder_path: Set("Dune Part Two (2024)".to_string()),
        quality_profile_id: Set(None),
        monitored: Set(true),
        monitor_preset: Set("all".to_string()),
        edition: Set(None),
        minimum_availability: Set(None),
        tags_json: Set(json!(["4k"]).to_string()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    media_files::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        version_target_id: Set(movie_vt_id.clone()),
        episode_id: Set(None),
        relative_path: Set("Dune Part Two (2024)/Dune.2024.2160p.mkv".to_string()),
        size_bytes: Set(10_000_000_000),
        resolution: Set(Some("2160p".to_string())),
        video_codec: Set(Some("HEVC".to_string())),
        hdr_format: Set(Some("DV".to_string())),
        audio_codec: Set(Some("TrueHD".to_string())),
        audio_channels: Set(Some("7.1".to_string())),
        release_group: Set(Some("FraMeSToR".to_string())),
        quality_source: Set(Some("bluray".to_string())),
        quality_tier: Set(Some("Remux-2160p".to_string())),
        custom_format_score: Set(None),
        edition: Set(None),
        original_filename: Set(None),
        media_info_json: Set(Some(
            json!({ "audio_languages": ["eng"], "subtitle_languages": ["eng", "spa"] }).to_string(),
        )),
        discovered_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let tv_lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(tv_lib_id.clone()),
        name: Set("TV".to_string()),
        media_type: Set("tv".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_minimum_availability: Set("released".to_string()),
        default_monitor_preset: Set("all".to_string()),
        default_use_season_folders: Set(true),
        default_tags_json: Set("[]".to_string()),
        monitor_on_scan: Set(false),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let tv_rf_id = Uuid::new_v4().to_string();
    root_folders::ActiveModel {
        id: Set(tv_rf_id.clone()),
        library_id: Set(tv_lib_id.clone()),
        path: Set(tv_dir.path().to_string_lossy().into_owned()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let tv_item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(tv_item_id.clone()),
        media_type: Set("tv".to_string()),
        tmdb_id: Set(Some(1396)),
        tvdb_id: Set(Some(81189)),
        imdb_id: Set(Some("tt0903747".to_string())),
        title: Set("Breaking Bad".to_string()),
        sort_title: Set("breaking bad".to_string()),
        year: Set(Some(2008)),
        overview: Set(None),
        status: Set("ended".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(45)),
        genres: Set(None),
        content_rating: Set(Some("TV-MA".to_string())),
        original_language: Set(Some("en".to_string())),
        in_cinemas_date: Set(None),
        digital_release_date: Set(None),
        physical_release_date: Set(None),
        minimum_availability: Set("released".to_string()),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        series_type: Set("standard".to_string()),
        use_season_folders: Set(true),
        broadcast_type: Set(None),
        network_name: Set(Some("AMC".to_string())),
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
        media_item_id: Set(tv_item_id.clone()),
        season_number: Set(1),
        name: Set(Some("Season 1".to_string())),
        overview: Set(None),
        poster_url: Set(None),
        air_date: Set(Some("2008-01-20".to_string())),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let ep_id = Uuid::new_v4().to_string();
    episodes::ActiveModel {
        id: Set(ep_id.clone()),
        media_item_id: Set(tv_item_id.clone()),
        season_id: Set(season_id),
        season_number: Set(1),
        episode_number: Set(1),
        absolute_number: Set(Some(1)),
        scene_season_number: Set(None),
        scene_episode_number: Set(None),
        scene_absolute_number: Set(None),
        title: Set(Some("Pilot".to_string())),
        overview: Set(None),
        air_date: Set(Some(Utc::now().format("%Y-%m-%d").to_string())),
        air_timestamp: Set(Some(now)),
        runtime_mins: Set(Some(58)),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let tv_vt_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(tv_vt_id.clone()),
        media_item_id: Set(tv_item_id.clone()),
        library_id: Set(tv_lib_id),
        root_folder_id: Set(tv_rf_id),
        label: Set("1080p".to_string()),
        folder_path: Set("Breaking Bad (2008)".to_string()),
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

    media_files::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        version_target_id: Set(tv_vt_id.clone()),
        episode_id: Set(Some(ep_id)),
        relative_path: Set("Breaking Bad (2008)/Season 01/S01E01.mkv".to_string()),
        size_bytes: Set(2_000_000_000),
        resolution: Set(Some("1080p".to_string())),
        video_codec: Set(Some("H.264".to_string())),
        hdr_format: Set(None),
        audio_codec: Set(Some("DTS".to_string())),
        audio_channels: Set(Some("5.1".to_string())),
        release_group: Set(None),
        quality_source: Set(Some("bluray".to_string())),
        quality_tier: Set(Some("Bluray-1080p".to_string())),
        custom_format_score: Set(None),
        edition: Set(None),
        original_filename: Set(None),
        media_info_json: Set(None),
        discovered_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 2. Create Bazarr-scoped API key (library.view only) and Dashboard-scoped API key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({ "name": "Bazarr", "scopes": ["library.view"] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let bazarr_key = body_json(res).await["raw_key"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Homepage",
                        "scopes": ["library.view", "queue.view", "calendar.view"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let dash_key = body_json(res).await["raw_key"].as_str().unwrap().to_string();

    // 3. Bazarr key reads movies, movieFile mediaInfo, tags, rootfolders, series, episodes, episodefiles
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/movie?tmdbId=693134")
                .header("x-api-key", &bazarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let movies = body_json(res).await;
    assert_eq!(movies.as_array().unwrap().len(), 1);
    assert_eq!(movies[0]["title"], "Dune: Part Two");
    assert_eq!(movies[0]["hasFile"], true);
    assert_eq!(movies[0]["movieFile"]["mediaInfo"]["subtitles"], "eng/spa");

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/tag")
                .header("x-api-key", &bazarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let tags = body_json(res).await;
    assert!(tags.as_array().unwrap().iter().any(|t| t["label"] == "4k"));
    assert!(tags.as_array().unwrap().iter().any(|t| t["label"] == "sci-fi"));

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sonarr/api/v3/series?tvdbId=81189")
                .header("x-api-key", &bazarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let series = body_json(res).await;
    assert_eq!(series.as_array().unwrap().len(), 1);
    let series_arr_id = series[0]["id"].as_i64().unwrap();
    assert_eq!(series[0]["statistics"]["episodeFileCount"], 1);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sonarr/api/v3/episode?seriesId={series_arr_id}"))
                .header("x-api-key", &bazarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let eps = body_json(res).await;
    assert_eq!(eps.as_array().unwrap().len(), 1);
    assert_eq!(eps[0]["hasFile"], true);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sonarr/api/v3/episodefile?seriesId={series_arr_id}"))
                .header("x-api-key", &bazarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let efs = body_json(res).await;
    assert_eq!(efs.as_array().unwrap().len(), 1);
    assert_eq!(efs[0]["seasonNumber"], 1);

    // 4. Least-privilege enforcement: Bazarr key (library.view only) is forbidden on /queue & /calendar
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/queue")
                .header("x-api-key", &bazarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sonarr/api/v3/calendar")
                .header("x-api-key", &bazarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // 5. Dashboard key succeeds on /queue, /queue/status, /calendar, /health, /history
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/queue/status")
                .header("x-api-key", &dash_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["totalCount"], 0);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sonarr/api/v3/calendar")
                .header("x-api-key", &dash_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await.as_array().unwrap().len(), 1);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/health")
                .header("x-api-key", &dash_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn arr_v3_wave2_seerr_requests_and_recyclarr_naming_sync() {
    use chrono::Utc;
    use marquee::db::entities::{libraries, root_folders};
    use sea_orm::{ActiveModelTrait, Set};
    use uuid::Uuid;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let now = Utc::now().fixed_offset();
    let movie_dir = tempfile::tempdir().unwrap();
    let tv_dir = tempfile::tempdir().unwrap();

    let movie_lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(movie_lib_id.clone()),
        name: Set("Movies".to_string()),
        media_type: Set("movies".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_minimum_availability: Set("released".to_string()),
        default_monitor_preset: Set("all".to_string()),
        default_use_season_folders: Set(true),
        default_tags_json: Set("[]".to_string()),
        monitor_on_scan: Set(false),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let movie_root = movie_dir.path().to_string_lossy().into_owned();
    root_folders::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        library_id: Set(movie_lib_id),
        path: Set(movie_root.clone()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let tv_lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(tv_lib_id.clone()),
        name: Set("TV".to_string()),
        media_type: Set("tv".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_minimum_availability: Set("released".to_string()),
        default_monitor_preset: Set("all".to_string()),
        default_use_season_folders: Set(true),
        default_tags_json: Set("[]".to_string()),
        monitor_on_scan: Set(false),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let tv_root = tv_dir.path().to_string_lossy().into_owned();
    root_folders::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        library_id: Set(tv_lib_id),
        path: Set(tv_root.clone()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 1. Create Seerr-scoped API key & Recyclarr-scoped API key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Seerr",
                        "scopes": ["library.view", "library.manage", "queue.manage"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let seerr_key = body_json(res).await["raw_key"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Recyclarr",
                        "scopes": ["library.view", "system.settings"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let recyclarr_key = body_json(res).await["raw_key"].as_str().unwrap().to_string();

    // 2. Seerr creates tag -> adds movie with tag -> looks it up -> triggers MoviesSearch command
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/tag")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &seerr_key)
                .body(Body::from(json!({ "label": "1-alice" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let tag = body_json(res).await;
    let tag_id = tag["id"].as_i64().unwrap();
    assert_eq!(tag["label"], "1-alice");

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/movie")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &seerr_key)
                .body(Body::from(
                    json!({
                        "title": "Inception",
                        "tmdbId": 27205,
                        "year": 2010,
                        "rootFolderPath": movie_root,
                        "monitored": true,
                        "tags": [tag_id],
                        "addOptions": { "searchForMovie": false }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created_movie = body_json(res).await;
    let movie_arr_id = created_movie["id"].as_i64().unwrap();
    assert_eq!(created_movie["tmdbId"], 27205);
    assert_eq!(created_movie["tags"], json!([tag_id]));

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/movie/lookup?term=tmdb:27205")
                .header("x-api-key", &seerr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let lookup = body_json(res).await;
    assert_eq!(lookup[0]["title"], "Inception");

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/sonarr/api/v3/series")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &seerr_key)
                .body(Body::from(
                    json!({
                        "title": "Severance",
                        "tvdbId": 371980,
                        "tmdbId": 95396,
                        "year": 2022,
                        "rootFolderPath": tv_root,
                        "monitored": true,
                        "seasonFolder": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(body_json(res).await["tvdbId"], 371980);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/radarr/api/v3/command")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &seerr_key)
                .body(Body::from(
                    json!({ "name": "MoviesSearch", "movieIds": [movie_arr_id] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(body_json(res).await["status"], "queued");

    // 3. Seerr key is forbidden on PUT /config/naming (requires system.settings)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/radarr/api/v3/config/naming")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &seerr_key)
                .body(Body::from(json!({ "renameMovies": false }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // 4. Recyclarr key reads & updates /config/naming and reads /config/mediamanagement
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/radarr/api/v3/config/naming")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &recyclarr_key)
                .body(Body::from(
                    json!({
                        "renameMovies": true,
                        "colonReplacementFormat": 2,
                        "standardMovieFormat": "{Movie Title} ({Release Year})"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let updated_naming = body_json(res).await;
    assert_eq!(updated_naming["colonReplacementFormat"], "spaceDash");
    assert_eq!(
        updated_naming["standardMovieFormat"],
        "{Movie Title} ({Release Year})"
    );

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/config/mediamanagement")
                .header("x-api-key", &recyclarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["copyUsingHardlinks"], true);

    // 5. Wave 3 Arr v3 parity: Radarr v5 string enum + Sonarr v4 int naming, PUT mediamanagement,
    //    delayprofile, moviefile, language, languageprofile, diskspace, wanted/missing, wanted/cutoff,
    //    parse, command GET, and tag CRUD.
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/radarr/api/v3/config/naming/1")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &recyclarr_key)
                .body(Body::from(
                    json!({ "colonReplacementFormat": "smart" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["colonReplacementFormat"], "smart");

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sonarr/api/v3/config/naming/1")
                .header("x-api-key", &recyclarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["colonReplacementFormat"], 4);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/radarr/api/v3/config/mediamanagement/1")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &recyclarr_key)
                .body(Body::from(
                    json!({ "copyUsingHardlinks": false }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["copyUsingHardlinks"], false);

    // Delay profile GET & PUT /1
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/radarr/api/v3/delayprofile")
                .header("x-api-key", &recyclarr_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let dps = body_json(res).await;
    assert!(dps.as_array().is_some_and(|a| !a.is_empty()));

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/radarr/api/v3/delayprofile/1")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &recyclarr_key)
                .body(Body::from(
                    json!({
                        "id": 1,
                        "enableUsenet": true,
                        "enableTorrent": true,
                        "preferredProtocol": "usenet",
                        "usenetDelay": 15,
                        "torrentDelay": 30,
                        "bypassIfHighestQuality": true,
                        "bypassIfAboveCustomFormatScore": false,
                        "minimumCustomFormatScore": 0,
                        "order": 1,
                        "tags": []
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["usenetDelay"], 15);

    // /moviefile, /language, /languageprofile, /diskspace, /wanted/missing, /wanted/cutoff, /parse, /command
    for uri in [
        "/radarr/api/v3/moviefile",
        "/radarr/api/v3/language",
        "/radarr/api/v3/language/1",
        "/sonarr/api/v3/languageprofile",
        "/radarr/api/v3/diskspace",
        "/radarr/api/v3/wanted/missing?pageSize=5",
        "/sonarr/api/v3/wanted/cutoff?pageSize=5",
        "/radarr/api/v3/parse?title=Inception.2010.1080p.BluRay.x264-GROUP",
        "/radarr/api/v3/command",
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header("x-api-key", &recyclarr_key)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "expected 200 for {uri}");
    }
}
