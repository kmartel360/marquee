mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{TestApp, body_json, extract_cookie_pair};
use marquee::notifications::{
    NotificationEvent, NotificationPayload, dispatch_notification, hmac_sha256_hex,
};
use serde_json::json;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as match_header, header_exists, method, path},
};

async fn setup_admin(app: &TestApp) -> String {
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "username": "notifadmin",
                        "email": "notifadmin@example.com",
                        "password": "StrongPassword123!"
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
async fn discord_and_signed_webhook_channels_test_dispatch_and_ssrf_guardrail() {
    let mock = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/discord-hook"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/custom-webhook"))
        .and(match_header("x-marquee-event", "test"))
        .and(header_exists("x-marquee-signature-256"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/custom-webhook"))
        .and(match_header("x-marquee-event", "import"))
        .and(header_exists("x-marquee-signature-256"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&mock)
        .await;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. SSRF guardrail blocks cloud metadata URLs
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Bad SSRF",
                        "channel_type": "webhook",
                        "config": { "url": "http://169.254.169.254/latest/meta-data/" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 2. Create Discord channel (on_import = false so dispatch skips it)
    let discord_url = format!("{}/discord-hook", mock.uri());
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Homelab Discord",
                        "channel_type": "discord",
                        "on_import": false,
                        "secrets": { "webhook_url": discord_url }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let discord_view = body_json(res).await;
    assert_eq!(discord_view["has_secret"], true);
    assert!(!discord_view.to_string().contains("discord-hook"));
    let discord_id = discord_view["id"].as_str().unwrap().to_string();

    // 3. Send test notification to saved Discord channel
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": discord_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 4. Create HMAC-signed generic webhook channel (on_import = true)
    let signing_secret = "super-secret-hmac-key";
    let webhook_url = format!("{}/custom-webhook", mock.uri());
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "n8n Webhook",
                        "channel_type": "webhook",
                        "on_import": true,
                        "config": { "url": webhook_url },
                        "secrets": { "signing_secret": signing_secret }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let wh_view = body_json(res).await;
    assert_eq!(wh_view["has_secret"], true);
    assert!(!wh_view.to_string().contains(signing_secret));
    let wh_id = wh_view["id"].as_str().unwrap().to_string();

    // 5. Send test notification to signed webhook
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": wh_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 6. Dispatch Import event: only n8n Webhook receives it (Discord has on_import=false)
    let payload = NotificationPayload::new(
        NotificationEvent::Import,
        "Media Imported",
        "Imported Dune (2024)/Dune.mkv",
        Some(json!({ "relative_path": "Dune (2024)/Dune.mkv" })),
    );
    dispatch_notification(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        payload,
    )
    .await;

    // Verify HMAC signature on received webhook requests
    let received = mock.received_requests().await.unwrap();
    let import_req = received
        .iter()
        .find(|r| {
            r.url.path() == "/custom-webhook"
                && r.headers
                    .get("x-marquee-event")
                    .and_then(|v| v.to_str().ok())
                    == Some("import")
        })
        .expect("should have received import webhook");
    let expected_sig = format!(
        "sha256={}",
        hmac_sha256_hex(signing_secret.as_bytes(), &import_req.body)
    );
    assert_eq!(
        import_req
            .headers
            .get("x-marquee-signature-256")
            .and_then(|v| v.to_str().ok()),
        Some(expected_sig.as_str())
    );

    // 7. Delete channel
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/notifications/{discord_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn ntfy_delivers_non_ascii_utf8_titles_via_json_publish() {
    let app = TestApp::new().await;
    let mock = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "ntfy-1" })))
        .mount(&mock)
        .await;

    let cookie = setup_admin(&app).await;
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Homelab ntfy",
                        "channel_type": "ntfy",
                        "enabled": true,
                        "on_import": true,
                        "config": { "url": format!("{}/marquee-alerts", mock.uri()), "priority": 4 },
                        "secrets": {}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let payload = NotificationPayload::new(
        NotificationEvent::Import,
        "Imported: Amélie — 千と千尋の神隠し 🎬",
        "Saved to library",
        None,
    );
    dispatch_notification(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        payload,
    )
    .await;

    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(body["topic"], "marquee-alerts");
    assert_eq!(body["title"], "Imported: Amélie — 千と千尋の神隠し 🎬");
    assert_eq!(body["priority"], 4);
}

#[tokio::test]
async fn ntfy_preserves_subpath_and_handles_trailing_slash() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    // Expect JSON publish to `/ntfy/` (preserving the subpath) even when topic URL ends with `/`
    Mock::given(method("POST"))
        .and(path("/ntfy/"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&mock)
        .await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Subpath ntfy",
                        "channel_type": "ntfy",
                        "enabled": true,
                        "on_import": true,
                        "config": {
                            "url": format!("{}/ntfy/marquee-alerts/", mock.uri())
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let payload = NotificationPayload::new(
        NotificationEvent::Import,
        "Subpath Test",
        "Delivered via subpath",
        None,
    );
    dispatch_notification(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        payload,
    )
    .await;

    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].url.path(), "/ntfy/");
    let body: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(body["topic"], "marquee-alerts");
}

#[tokio::test]
async fn notification_details_fields_new_events_and_error_snippets_work() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/discord-rich"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/discord-bad"))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({ "code": 10015, "message": "Unknown Webhook" })),
        )
        .expect(1)
        .mount(&mock)
        .await;

    // 1. Create Discord channel subscribed to DownloadFailed, NOT Delete
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Rich Discord",
                        "channel_type": "discord",
                        "on_grab": false,
                        "on_import": false,
                        "on_upgrade": false,
                        "on_rename": false,
                        "on_delete": false,
                        "on_download_failed": true,
                        "on_health_issue": false,
                        "secrets": { "webhook_url": format!("{}/discord-rich", mock.uri()) }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = body_json(res).await;
    assert_eq!(created["on_download_failed"], true);
    assert_eq!(created["on_delete"], false);

    // 2. Dispatch Delete (should be skipped) and DownloadFailed (should include rich embed fields)
    dispatch_notification(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        NotificationPayload::new(
            NotificationEvent::Delete,
            "Deleted Movie",
            "Removed from disk",
            None,
        ),
    )
    .await;

    dispatch_notification(
        &app.state.db,
        &app.state.secret_key,
        &app.state.http_client,
        NotificationPayload::new(
            NotificationEvent::DownloadFailed,
            "Download Failed",
            "Release was blocklisted.",
            Some(json!({
                "media_item_id": "internal-uuid-skipped",
                "release_title": "Dune.2024.2160p.REMUX",
                "download_client": "qBittorrent",
                "reason": "Stalled"
            })),
        ),
    )
    .await;

    let received = mock.received_requests().await.unwrap();
    let rich_req = received
        .iter()
        .find(|r| r.url.path() == "/discord-rich")
        .expect("should receive download_failed discord embed");
    let body: serde_json::Value = serde_json::from_slice(&rich_req.body).unwrap();
    let fields = body["embeds"][0]["fields"]
        .as_array()
        .expect("embed should include structured detail fields");
    assert!(fields.iter().any(|f| f["name"] == "Release" && f["value"] == "Dune.2024.2160p.REMUX"));
    assert!(fields.iter().any(|f| f["name"] == "Client" && f["value"] == "qBittorrent"));
    assert!(fields.iter().all(|f| f["name"] != "Media Item Id"));

    // 3. Test channel against failing endpoint surfaces provider error message snippet
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "channel_type": "discord",
                        "secrets": { "webhook_url": format!("{}/discord-bad", mock.uri()) }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let err_body = body_json(res).await;
    assert!(
        err_body["error"]
            .as_str()
            .unwrap_or("")
            .contains("Unknown Webhook"),
        "expected provider error snippet in {:?}",
        err_body
    );
}
