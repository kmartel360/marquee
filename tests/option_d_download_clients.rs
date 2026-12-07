mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{TestApp, body_json, extract_cookie_pair};
use serde_json::json;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_string_contains, header as header_matcher, method, path, query_param},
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
async fn core_5_download_clients_queue_remote_path_mapping_grab_and_blocklist() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // ------------------------------------------------------------------------
    // 1. Mock qBittorrent
    // ------------------------------------------------------------------------
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/auth/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Set-Cookie", "SID=qbit-session-123; Path=/")
                .set_body_string("Ok."),
        )
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/qbit/api/v2/app/version"))
        .respond_with(ResponseTemplate::new(200).set_body_string("v4.6.7"))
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
                "hash": "qbit-hash-1",
                "name": "Dune.Part.Two.2024.2160p.REMUX",
                "category": "marquee-movies",
                "state": "uploading",
                "size": 70000000000_i64,
                "amount_left": 0,
                "progress": 1.0,
                "dlspeed": 0,
                "eta": 8640000,
                "content_path": "/downloads/complete/Dune.Part.Two.2024.2160p.REMUX"
            }
        ])))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/delete"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&mock)
        .await;

    // ------------------------------------------------------------------------
    // 2. Mock Transmission (with 409 X-Transmission-Session-Id handshake!)
    // ------------------------------------------------------------------------
    Mock::given(method("POST"))
        .and(path("/trans/transmission/rpc"))
        .and(header_matcher("X-Transmission-Session-Id", "trans-sid-999"))
        .and(body_string_contains("session-get"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": "success",
            "arguments": { "version": "4.0.5" }
        })))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/trans/transmission/rpc"))
        .and(header_matcher("X-Transmission-Session-Id", "trans-sid-999"))
        .and(body_string_contains("torrent-get"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": "success",
            "arguments": {
                "torrents": [{
                    "id": 7,
                    "hashString": "trans-hash-7",
                    "name": "Severance.S02E01.1080p.WEB-DL",
                    "status": 4,
                    "totalSize": 2500000000_u64,
                    "leftUntilDone": 1250000000_u64,
                    "percentDone": 0.5,
                    "rateDownload": 15000000,
                    "eta": 83,
                    "downloadDir": "/downloads/tv",
                    "error": 0,
                    "errorString": "",
                    "labels": ["4k", "marquee-tv"]
                }]
            }
        })))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/trans/transmission/rpc"))
        .respond_with(
            ResponseTemplate::new(409).insert_header("X-Transmission-Session-Id", "trans-sid-999"),
        )
        .mount(&mock)
        .await;

    // ------------------------------------------------------------------------
    // 3. Mock Deluge Web JSON-RPC
    // ------------------------------------------------------------------------
    Mock::given(method("POST"))
        .and(path("/deluge/json"))
        .and(body_string_contains("auth.login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Set-Cookie", "_session_id=deluge-sess-42; Path=/")
                .set_body_json(json!({ "id": 1, "result": true, "error": null })),
        )
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/deluge/json"))
        .and(body_string_contains("daemon.info"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": 2, "result": "2.1.1", "error": null })),
        )
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/deluge/json"))
        .and(body_string_contains("core.get_torrents_status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 2,
            "result": {
                "deluge-hash-1": {
                    "name": "Frieren.S01E01.1080p",
                    "state": "Seeding",
                    "total_size": 1400000000_u64,
                    "progress": 100.0,
                    "download_payload_rate": 0,
                    "eta": 0,
                    "save_path": "/downloads/anime",
                    "label": "marquee-anime",
                    "message": ""
                }
            },
            "error": null
        })))
        .mount(&mock)
        .await;

    // ------------------------------------------------------------------------
    // 4. Mock SABnzbd
    // ------------------------------------------------------------------------
    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "version": "4.3.2" })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "addurl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["SABnzbd_nzo_abc123"]
        })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "queue": {
                "kbpersec": "45000",
                "slots": [{
                    "nzo_id": "SABnzbd_nzo_active",
                    "filename": "Interstellar.2014.2160p.REMUX",
                    "cat": "marquee-movies",
                    "status": "Downloading",
                    "mb": "60000",
                    "mbleft": "30000",
                    "percentage": "50"
                }]
            }
        })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "history"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "history": {
                "slots": [{
                    "nzo_id": "SABnzbd_nzo_failed",
                    "name": "Bad.Release.2024.Corrupt",
                    "category": "marquee-movies",
                    "status": "Failed",
                    "fail_message": "Unpacking failed, repair failed",
                    "bytes": 1000000,
                    "storage": "/downloads/incomplete/Bad.Release"
                }]
            }
        })))
        .mount(&mock)
        .await;

    // ------------------------------------------------------------------------
    // 5. Mock NZBGet
    // ------------------------------------------------------------------------
    Mock::given(method("POST"))
        .and(path("/nzbget/jsonrpc"))
        .and(body_string_contains("\"method\":\"version\""))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "version": "1.1", "result": "24.2" })),
        )
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/nzbget/jsonrpc"))
        .and(body_string_contains("\"listgroups\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version": "1.1",
            "result": [{
                "NZBID": 42,
                "NZBName": "Andor.S01E01.2160p",
                "Category": "marquee-tv",
                "FileSizeMB": 4000,
                "RemainingSizeMB": 1000,
                "Status": "DOWNLOADING",
                "DestDir": "/downloads/usenet/Andor.S01E01"
            }]
        })))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/nzbget/jsonrpc"))
        .and(body_string_contains("\"history\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version": "1.1",
            "result": []
        })))
        .mount(&mock)
        .await;

    // ------------------------------------------------------------------------
    // Register & Test all Core 5 clients
    // ------------------------------------------------------------------------
    let mut client_ids = std::collections::HashMap::new();
    for (name, ctype, sub, prio) in [
        ("qBit Primary", "qbittorrent", "qbit", 1),
        ("Transmission Secondary", "transmission", "trans", 2),
        ("Deluge Racing", "deluge", "deluge", 3),
        ("SABnzbd Primary", "sabnzbd", "sab", 1),
        ("NZBGet Backup", "nzbget", "nzbget", 2),
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/downloads/clients")
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(
                        json!({
                            "name": name,
                            "client_type": ctype,
                            "base_url": format!("{}/{sub}", mock.uri()),
                            "username": "admin",
                            "secret": "top-secret-password",
                            "tags": [" 4k ", "marquee", "4K", ""],
                            "priority": prio
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let created = body_json(res).await;
        assert_eq!(created["has_secret"], true);
        assert!(created.get("secret_enc").is_none());
        assert_eq!(created["tags"], json!(["4k", "marquee"]));
        let id = created["id"].as_str().unwrap().to_string();

        // Test connection by saved client ID
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/downloads/clients/test")
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(json!({ "id": id }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "test failed for {ctype}");
        let test_res = body_json(res).await;
        assert_eq!(test_res["ok"], true);

        client_ids.insert(ctype, id);
    }

    // Add Remote Path Mapping: /downloads -> /data/downloads
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/mappings")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "host": "*",
                        "remote_path": "/downloads",
                        "local_path": "/data/downloads"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // Fetch aggregated live queue across all 5 clients
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/downloads/queue")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let queue = body_json(res).await;
    assert_eq!(queue["clients"].as_array().unwrap().len(), 5);
    for ch in queue["clients"].as_array().unwrap() {
        assert_eq!(ch["ok"], true, "client queue failed: {ch}");
    }
    let items = queue["items"].as_array().unwrap();
    assert_eq!(items.len(), 6, "queue payload: {queue}");

    // Verify Remote Path Mapping translated qBit path!
    let qbit_item = items
        .iter()
        .find(|i| i["external_id"] == "qbit-hash-1")
        .unwrap();
    assert_eq!(
        qbit_item["mapped_output_path"],
        "/data/downloads/complete/Dune.Part.Two.2024.2160p.REMUX"
    );

    // Verify Transmission preserves all labels for multi-label category matching
    let trans_item = items
        .iter()
        .find(|i| i["external_id"] == "trans-hash-7")
        .unwrap();
    assert_eq!(trans_item["labels"], json!(["4k", "marquee-tv"]));

    // Verify SABnzbd failed history item surfaced with error_message
    let failed_sab = items
        .iter()
        .find(|i| i["external_id"] == "SABnzbd_nzo_failed")
        .unwrap();
    assert_eq!(failed_sab["status"], "failed");
    assert_eq!(
        failed_sab["error_message"],
        "Unpacking failed, repair failed"
    );

    // Grab routing: torznab -> routes to priority-1 torrent client (qBittorrent)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/grab")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "protocol": "torznab",
                        "download_url": "magnet:?xt=urn:btih:abc",
                        "title": "Dune.Part.Two.2024",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let grab_tor = body_json(res).await;
    assert_eq!(grab_tor["client_type"], "qbittorrent");
    assert_eq!(grab_tor["category"], "marquee-movies");

    // Grab routing: newznab -> routes to priority-1 usenet client (SABnzbd)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/grab")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "protocol": "newznab",
                        "download_url": "https://nzb.example/get/1.nzb",
                        "title": "Severance.S02E01",
                        "media_type": "tv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let grab_nzb = body_json(res).await;
    assert_eq!(grab_nzb["client_type"], "sabnzbd");
    assert_eq!(grab_nzb["category"], "marquee-tv");
    assert_eq!(grab_nzb["external_id"], "SABnzbd_nzo_abc123");

    // Remove & Blocklist from qBittorrent -> verify blocklist entry created
    let qbit_id = &client_ids["qbittorrent"];
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!(
                    "/api/v1/downloads/queue/{qbit_id}/qbit-hash-1?delete_files=true&blocklist=true&release_title=Bad.Torrent"
                ))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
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
                .uri("/api/v1/downloads/blocklist")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bl = body_json(res).await;
    assert_eq!(bl.as_array().unwrap().len(), 1);
    assert_eq!(bl[0]["release_title"], "Bad.Torrent");
}

#[tokio::test]
async fn qbittorrent_api_key_rtorrent_and_blackhole_clients_work() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    // 1. qBittorrent v5.2+ API Key mode: expects Authorization: Bearer qbt_testkey123 and NO /auth/login call
    Mock::given(method("GET"))
        .and(path("/qbit-apikey/api/v2/app/version"))
        .and(wiremock::matchers::header(
            "authorization",
            "Bearer qbt_testkey123",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string("v5.2.0"))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit-apikey/api/v2/torrents/add"))
        .and(wiremock::matchers::header(
            "authorization",
            "Bearer qbt_testkey123",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    // 2. rTorrent XML-RPC mocks
    Mock::given(method("POST"))
        .and(path("/rtorrent/RPC2"))
        .and(wiremock::matchers::body_string_contains(
            "<methodName>system.client_version</methodName>",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "<?xml version=\"1.0\"?><methodResponse><params><param><value><string>0.9.8</string></value></param></params></methodResponse>",
        ))
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/rtorrent/RPC2"))
        .and(wiremock::matchers::body_string_contains(
            "<methodName>d.multicall2</methodName>",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<?xml version="1.0"?><methodResponse><params><param><value><array><data>
<value><array><data>
  <value><string>RTORRENTHASH1</string></value>
  <value><string>Arrival.2016.2160p</string></value>
  <value><string>marquee-movies</string></value>
  <value><i8>4000000</i8></value>
  <value><i8>0</i8></value>
  <value><i8>0</i8></value>
  <value><i8>2000</i8></value>
  <value><i8>1</i8></value>
  <value><i8>1</i8></value>
  <value><string>/downloads</string></value>
  <value><string>/downloads/Arrival.2016.2160p</string></value>
  <value><string></string></value>
</data></array></value>
</data></array></value></param></params></methodResponse>"#,
        ))
        .mount(&mock)
        .await;

    // Create qBittorrent client in API Key mode (no username, only secret)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "qBit API Key",
                        "client_type": "qbittorrent",
                        "base_url": format!("{}/qbit-apikey", mock.uri()),
                        "username": null,
                        "secret": "qbt_testkey123",
                        "priority": 1
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let qbit = body_json(res).await;
    let qbit_id = qbit["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": qbit_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let test_res = body_json(res).await;
    assert_eq!(test_res["ok"], true);
    assert!(test_res["message"].as_str().unwrap().contains("API key"));

    // Create & test rTorrent client
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Seedbox rTorrent",
                        "client_type": "rtorrent",
                        "base_url": format!("{}/rtorrent/RPC2", mock.uri()),
                        "username": "seedbox",
                        "secret": "secret",
                        "priority": 2
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let rt_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": rt_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["version"], "0.9.8");

    // 3. Torrent Blackhole client with temp watch & completed folders
    let bh_dir = tempfile::tempdir().unwrap();
    let watch_dir = bh_dir.path().join("watch");
    let completed_dir = bh_dir.path().join("completed");
    std::fs::create_dir_all(&watch_dir).unwrap();
    std::fs::create_dir_all(&completed_dir).unwrap();
    std::fs::write(completed_dir.join("Finished.Movie.2025.mkv"), b"fake video").unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Local Blackhole",
                        "client_type": "torrent_blackhole",
                        "base_url": watch_dir.to_string_lossy(),
                        "seed_relocate_path": completed_dir.to_string_lossy(),
                        "priority": 3
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let bh_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Test blackhole watch folder
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": bh_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Grab magnet directly to Blackhole -> drops .magnet file
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/grab")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "protocol": "torrent",
                        "client_id": bh_id,
                        "download_url": "magnet:?xt=urn:btih:ABCDEF1234567890",
                        "title": "Blackhole.Test.2025",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert!(watch_dir.join("Blackhole.Test.2025.magnet").exists());

    // Fetch live queue -> should include rTorrent item and Blackhole completed file
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/downloads/queue")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let queue = body_json(res).await;
    let items = queue["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["external_id"] == "RTORRENTHASH1"));
    assert!(
        items
            .iter()
            .any(|i| i["external_id"] == "Finished.Movie.2025.mkv" && i["status"] == "completed")
    );
}

#[tokio::test]
async fn qbittorrent_uses_multipart_and_resolves_prowlarr_torrent_and_magnet_redirects() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    // 1. Prowlarr endpoint serving a real bencoded .torrent file
    Mock::given(method("GET"))
        .and(path("/prowlarr/1/download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/x-bittorrent")
                .set_body_bytes(b"d8:announce20:http://tracker.local4:infod4:name4:testee".to_vec()),
        )
        .mount(&mock)
        .await;

    // 2. Prowlarr endpoint returning 302 redirect to a magnet URI
    let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=RedirectShow";
    Mock::given(method("GET"))
        .and(path("/prowlarr/2/download"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", magnet))
        .mount(&mock)
        .await;

    // Mock qBittorrent auth
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/auth/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "SID=qbit_mp_sid; Path=/")
                .set_body_string("Ok."),
        )
        .mount(&mock)
        .await;

    // Expect multipart .torrent upload for download #1
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .and(wiremock::matchers::body_string_contains("name=\"torrents\""))
        .and(wiremock::matchers::body_string_contains("application/x-bittorrent"))
        .and(wiremock::matchers::body_string_contains("http://tracker.local"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .expect(1)
        .mount(&mock)
        .await;

    // Expect multipart magnet URL upload for download #2
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .and(wiremock::matchers::body_string_contains("name=\"urls\""))
        .and(wiremock::matchers::body_string_contains(magnet))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .expect(1)
        .mount(&mock)
        .await;

    // Register qBittorrent client
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "qBit Multipart",
                        "client_type": "qbittorrent",
                        "base_url": format!("{}/qbit", mock.uri()),
                        "username": "admin",
                        "secret": "pass",
                        "enabled": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // Grab #1: Prowlarr serves .torrent bytes -> qBit receives multipart `torrents` file
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/grab")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "protocol": "torrent",
                        "download_url": format!("{}/prowlarr/1/download", mock.uri()),
                        "title": "Test.Show.S01E01.1080p.WEB-DL",
                        "media_type": "tv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // Grab #2: Prowlarr 302 redirects to magnet -> qBit receives multipart `urls` magnet & infohash
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/grab")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "protocol": "torrent",
                        "download_url": format!("{}/prowlarr/2/download", mock.uri()),
                        "title": "Redirect.Show.S01E01.1080p.WEB-DL",
                        "media_type": "tv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let body = body_json(res).await;
    assert_eq!(
        body["external_id"],
        "0123456789abcdef0123456789abcdef01234567"
    );
}

#[tokio::test]
async fn transmission_deluge_rtorrent_upload_prefetched_torrent_bytes_and_ssrf_redirect_blocked() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    let raw_torrent = b"d8:announce20:http://tracker.local4:infod4:name4:testee";
    let expected_b64 = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        raw_torrent,
    );

    // Prowlarr .torrent download endpoint
    Mock::given(method("GET"))
        .and(path("/prowlarr/torrent/download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/x-bittorrent")
                .set_body_bytes(raw_torrent.to_vec()),
        )
        .mount(&mock)
        .await;

    // Malicious SSRF redirect to AWS/cloud metadata endpoint
    Mock::given(method("GET"))
        .and(path("/prowlarr/ssrf/download"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", "http://169.254.169.254/latest/meta-data/"),
        )
        .mount(&mock)
        .await;

    // 1. Transmission mock expecting `metainfo` base64
    Mock::given(method("POST"))
        .and(path("/trans/transmission/rpc"))
        .and(wiremock::matchers::body_string_contains("\"metainfo\""))
        .and(wiremock::matchers::body_string_contains(expected_b64.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": "success",
            "arguments": { "torrent-added": { "hashString": "transhash1" } }
        })))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/trans/transmission/rpc"))
        .and(wiremock::matchers::body_string_contains("\"torrent-set\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": "success",
            "arguments": {}
        })))
        .mount(&mock)
        .await;

    // 2. Deluge mock expecting `core.add_torrent_file` with base64
    Mock::given(method("POST"))
        .and(path("/deluge/json"))
        .and(wiremock::matchers::body_string_contains("\"auth.login\""))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "_session_id=deluge_sid; Path=/")
                .set_body_json(json!({ "result": true, "error": null })),
        )
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/deluge/json"))
        .and(wiremock::matchers::body_string_contains("\"core.add_torrent_file\""))
        .and(wiremock::matchers::body_string_contains(expected_b64.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": "delugehash1",
            "error": null
        })))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/deluge/json"))
        .and(wiremock::matchers::body_string_contains("\"label."))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": null,
            "error": null
        })))
        .mount(&mock)
        .await;

    // 3. rTorrent mock expecting `load.raw_start` with `<base64>`
    Mock::given(method("POST"))
        .and(path("/rtorrent/RPC2"))
        .and(wiremock::matchers::body_string_contains(
            "<methodName>load.raw_start</methodName>",
        ))
        .and(wiremock::matchers::body_string_contains(format!(
            "<base64>{expected_b64}</base64>"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "<?xml version=\"1.0\"?><methodResponse><params><param><value><i4>0</i4></value></param></params></methodResponse>",
        ))
        .expect(1)
        .mount(&mock)
        .await;

    // Register Transmission, Deluge, rTorrent
    let mut client_ids = Vec::new();
    for (name, ctype, subpath) in [
        ("Trans Raw", "transmission", "/trans"),
        ("Deluge Raw", "deluge", "/deluge"),
        ("rTorrent Raw", "rtorrent", "/rtorrent/RPC2"),
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/downloads/clients")
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(
                        json!({
                            "name": name,
                            "client_type": ctype,
                            "base_url": format!("{}{}", mock.uri(), subpath),
                            "username": "admin",
                            "secret": "pass",
                            "enabled": true
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        client_ids.push(body_json(res).await["id"].as_str().unwrap().to_string());
    }

    // Grab into each client -> all 3 must receive pre-fetched base64 torrent bytes
    for cid in &client_ids {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/downloads/grab")
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(
                        json!({
                            "protocol": "torrent",
                            "client_id": cid,
                            "download_url": format!("{}/prowlarr/torrent/download", mock.uri()),
                            "title": "Prefetched.Show.S01E01",
                            "media_type": "tv"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    // SSRF redirect to 169.254.169.254 must be hard-blocked with 400
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/grab")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "protocol": "torrent",
                        "client_id": &client_ids[0],
                        "download_url": format!("{}/prowlarr/ssrf/download", mock.uri()),
                        "title": "Evil.SSRF.Redirect",
                        "media_type": "tv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}
