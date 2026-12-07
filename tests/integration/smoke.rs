use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use crate::common::{TestApp, body_json};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn healthz_returns_ok_with_request_id() {
    let app = TestApp::new().await;

    let res = app
        .router
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().get("x-request-id").is_some());
    let json = body_json(res).await;
    assert_eq!(json["status"], "ok");
    assert_eq!(json["database"]["status"], "ok");
}

#[tokio::test]
async fn unknown_api_route_returns_json_error_envelope() {
    let app = TestApp::new().await;

    let res = app
        .router
        .oneshot(
            Request::builder()
                .uri("/api/v1/does-not-exist")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert!(res.headers().get("x-request-id").is_some());
    let json = body_json(res).await;
    assert_eq!(json["code"], "not_found");
    assert!(json["error"].is_string());
}

#[tokio::test]
async fn root_serves_embedded_spa_html_with_security_headers() {
    let app = TestApp::new().await;

    let res = app
        .router
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert!(res.headers().get("content-security-policy").is_some());
    assert!(res.headers().get("strict-transport-security").is_none());

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8_lossy(&body);
    assert!(html.contains("<div id=\"app\"></div>"));
    assert!(html.contains("<base href=\"/\">"));
    assert!(html.contains("<base href=\"/\">"));
    assert!(html.contains("<meta name=\"marquee-base\" content=\"\">"));
}

#[tokio::test]
async fn nested_spa_route_injects_base_href_and_missing_asset_returns_404() {
    let app = TestApp::new().await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/settings/libraries")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8_lossy(&body);
    let base_pos = html.find("<base href=\"/\">").expect("base href present");
    let asset_pos = html.find("./assets/").expect("asset link present");
    assert!(base_pos < asset_pos, "<base href> must precede asset tags");

    let missing_asset = app
        .router
        .oneshot(
            Request::builder()
                .uri("/assets/does-not-exist.css")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_asset.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn client_log_endpoint_accepts_ui_errors_and_rejects_empty() {
    let app = TestApp::new().await;

    // Unauthenticated client log ingestion must be rejected
    let unauth = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/logs/client")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({
                "level": "error",
                "source": "vue.errorHandler",
                "message": "Should require auth"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(unauth).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // Bootstrap an authenticated session
    let setup = app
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
                        "username": "smokeadmin",
                        "email": "smoke@example.com",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(setup.status(), StatusCode::CREATED);
    let cookie = crate::common::extract_cookie_pair(&setup);

    let valid = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/logs/client")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .header(axum::http::header::COOKIE, &cookie)
        .body(Body::from(
            json!({
                "level": "error",
                "source": "vue.errorHandler",
                "message": "TypeError: Cannot read properties of undefined",
                "route": "/login",
                "request_id": "abc123456789",
                "status": 500
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(valid).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let empty = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/logs/client")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .header(axum::http::header::COOKIE, &cookie)
        .body(Body::from(json!({ "message": "   " }).to_string()))
        .unwrap();
    let res = app.router.oneshot(empty).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}
