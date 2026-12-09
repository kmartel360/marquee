use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use crate::common::{TestApp, body_json, extract_cookie_pair};
use serde_json::json;
use tower::ServiceExt;

async fn setup_admin(app: &TestApp) -> (String, String) {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({
                "username": "admin",
                "email": "admin@example.com",
                "password": "supersecurepassword"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let cookie = extract_cookie_pair(&res);
    let id = body_json(res).await["id"].as_str().unwrap().to_string();
    (id, cookie)
}

#[tokio::test]
async fn settings_general_and_local_lockout_guardrail() {
    let app = TestApp::with_options(
        Some("https://marquee.example.com"),
        Some("172.16.0.0/12"),
        100,
    )
    .await;
    let (_id, cookie) = setup_admin(&app).await;

    // General settings
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/settings/general")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let general = body_json(res).await;
    assert_eq!(general["database_engine"], "sqlite");
    assert_eq!(general["postgres_key_warning"], false);

    // Hot-reload PUBLIC_URL & TRUSTED_PROXIES via UI API (no restart needed)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/general")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "public_url": "https://marquee.example.com",
                        "trusted_proxies": "127.0.0.1/32,172.16.0.0/12",
                        "frame_ancestors": "'self'"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let updated = body_json(res).await;
    assert_eq!(updated["public_url"], "https://marquee.example.com");
    assert_eq!(updated["frame_ancestors"], "'self'");

    // Immediately verify new Origin https://marquee.example.com passes CSRF guard!
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/logs/client")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header("origin", "https://marquee.example.com")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "message": "pangolin origin ok" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // Lockout guardrail: cannot disable local login when no external provider is enabled
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/local")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "enabled": false }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn iam_users_roles_and_last_admin_guardrails() {
    let app = TestApp::new().await;
    let (admin_id, cookie) = setup_admin(&app).await;

    // Cannot disable the sole admin
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{admin_id}"))
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "disabled": true }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Create a custom role "4K VIP"
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/roles")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Library Operator",
                        "description": "Manage library and queue",
                        "permissions": ["library.view", "library.manage", "queue.view"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let role_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Create a new user with the custom role
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "username": "vipuser",
                        "password": "vippassword123",
                        "role_names": ["Library Operator"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let vip_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Delete user & custom role cleanly
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/iam/users/{vip_id}"))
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
                .method(Method::DELETE)
                .uri(format!("/api/v1/iam/roles/{role_id}"))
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
async fn security_sessions_api_keys_and_audit_logs() {
    let app = TestApp::new().await;
    let (_id, cookie) = setup_admin(&app).await;

    // Create scoped API key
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
                .body(Body::from(
                    json!({ "name": "CI Bot", "scopes": ["library.view"] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = body_json(res).await;
    let raw_key = created["raw_key"].as_str().unwrap().to_string();
    let key_id = created["key"]["id"].as_str().unwrap().to_string();
    assert!(raw_key.starts_with("mq_"));

    // Use the new key on /api/v1/auth/me
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header("x-api-key", &raw_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["permissions"], json!(["library.view"]));

    // Revoke key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/security/api-keys/{key_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // Audit logs should contain setup + key creation
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/security/audit-logs")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let logs = body_json(res).await;
    assert!(logs.as_array().unwrap().len() >= 2);
}

#[tokio::test]
async fn system_tasks_backups_diagnostics_and_sse_headers() {
    let app = TestApp::with_options(Some("https://marquee.example.com"), None, 100).await;
    let (_id, cookie) = setup_admin(&app).await;

    // Run ConfigBackup task via Run Now
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/tasks/config_backup/run")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["status"], "ok");

    // List backups -> should have 1 backup, download & restore it
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/backups")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let backups = body_json(res).await;
    let backup_list = backups.as_array().unwrap();
    let config_backup = backup_list
        .iter()
        .find(|b| b["kind"] == "config")
        .expect("expected config JSON backup in list");
    let filename = config_backup["filename"].as_str().unwrap().to_string();

    // On SQLite, the full DB snapshot should also be surfaced for download
    if let Some(sqlite_backup) = backup_list.iter().find(|b| b["kind"] == "sqlite") {
        let sqlite_name = sqlite_backup["filename"].as_str().unwrap().to_string();
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/system/backups/{sqlite_name}/download"))
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/x-sqlite3")
        );
    }

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/system/backups/{filename}/restore"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Diagnostics with untrusted forwarded header -> includes CIDR suggestion
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/diagnostics")
                .header(header::COOKIE, &cookie)
                .header("x-forwarded-proto", "https")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let diag = body_json(res).await;
    assert_eq!(
        diag["oidc_callback_url"],
        "https://marquee.example.com/api/v1/auth/oidc/callback"
    );
    assert!(!diag["suggestions"].as_array().unwrap().is_empty());

    // SSE endpoint returns text/event-stream and X-Accel-Buffering: no
    let res = app
        .router
        .oneshot(
            Request::builder()
                .uri("/api/v1/events")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get("x-accel-buffering").unwrap(), "no");
    assert!(
        res.headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/event-stream")
    );
}

#[tokio::test]
async fn onboarding_state_and_checklist_lifecycle() {
    let app = TestApp::new().await;

    // Fresh install: setup_required = true, onboarding_completed = false
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let st = body_json(res).await;
    assert_eq!(st["setup_required"], true);
    assert_eq!(st["onboarding_completed"], false);

    // Create admin with mode = "full"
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
                        "username": "wizardadmin",
                        "email": "admin@example.com",
                        "password": "SuperStrongPassword123!",
                        "mode": "full"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let cookie = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|s| s.split(';').next().map(str::to_string))
        .expect("session cookie");

    // Status now has setup_required = false, onboarding_completed = false
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let st = body_json(res).await;
    assert_eq!(st["setup_required"], false);
    assert_eq!(st["onboarding_completed"], false);

    // Fetch onboarding state & checklist
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/onboarding")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let ob = body_json(res).await;
    assert_eq!(ob["state"]["mode"], "full");
    assert_eq!(ob["state"]["current_step"], "metadata");
    assert_eq!(ob["state"]["completed"], false);
    assert_eq!(ob["checklist"]["libraries_count"], 0);

    // Update step and complete onboarding
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/v1/auth/onboarding")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "current_step": "finish",
                        "completed": true,
                        "checklist_dismissed": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let updated = body_json(res).await;
    assert_eq!(updated["completed"], true);
    assert_eq!(updated["checklist_dismissed"], true);

    // Status now reflects onboarding_completed = true
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let st = body_json(res).await;
    assert_eq!(st["onboarding_completed"], true);
}

#[tokio::test]
async fn full_backup_and_setup_restore_boundary() {
    let app = TestApp::new().await;
    let (_id, cookie) = setup_admin(&app).await;

    // Create a library so the full backup captures non-settings tables too
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies",
                        "default_tier": "1080p",
                        "root_paths": []
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // Create full backup
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/backups")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let backup_info = body_json(res).await;
    let filename = backup_info["filename"].as_str().unwrap().to_string();

    // Download backup and verify v2 schema includes users & libraries
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/system/backups/{filename}/download"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let raw_bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let bundle: serde_json::Value = serde_json::from_slice(&raw_bytes).unwrap();
    assert_eq!(bundle["schema_version"], 2);
    assert_eq!(bundle["users"].as_array().unwrap().len(), 1);
    assert_eq!(bundle["libraries"].as_array().unwrap().len(), 1);

    // Upload restore via authenticated endpoint succeeds and reports full summary
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/backups/restore")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(raw_bytes.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let summary = body_json(res).await;
    assert_eq!(summary["schema_version"], 2);
    assert_eq!(summary["restored_users"], 1);
    assert_eq!(summary["restored_libraries"], 1);

    // Pre-auth setup restore MUST be rejected with 409 once any user exists
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup/restore")
                .header("x-requested-with", "Marquee")
                .body(Body::from(raw_bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
}
