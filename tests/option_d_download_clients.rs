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
