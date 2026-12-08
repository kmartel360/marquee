use axum::{
    extract::{Request, State},
    http::{HeaderValue, Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use url::Url;

use crate::{error::AppError, middleware::proxy::RequestContext, runtime_config::ProxyConfigStore};

pub const CSRF_HEADER_NAME: &str = "x-requested-with";
pub const CSRF_HEADER_VALUE: &str = "Marquee";
pub const API_KEY_HEADER_NAME: &str = "x-api-key";

pub async fn security_headers_middleware(
    State(proxy_config): State<ProxyConfigStore>,
    req: Request,
    next: Next,
) -> Response {
    let is_https = req
        .extensions()
        .get::<RequestContext>()
        .is_some_and(|ctx| ctx.is_https);

    let frame_ancestors = proxy_config.snapshot().frame_ancestors;

    let mut res = next.run(req).await;
    let headers = res.headers_mut();

    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-embedder-policy"),
        HeaderValue::from_static("credentialless"),
    );

    let csp = format!(
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; connect-src 'self'; object-src 'none'; frame-ancestors {}; base-uri 'self'; form-action 'self'",
        frame_ancestors
    );
    if let Ok(val) = HeaderValue::from_str(&csp) {
        headers.insert(header::CONTENT_SECURITY_POLICY, val);
    }

    if is_https {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }

    res
}

pub async fn csrf_guard_middleware(
    State(proxy_config): State<ProxyConfigStore>,
    req: Request,
    next: Next,
) -> Response {
    let is_mutating = matches!(
        *req.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );

    if !is_mutating {
        return next.run(req).await;
    }

    // API key requests (X-Api-Key or Authorization: Bearer) are decoupled from
    // browser session cookies & CSRF. Only bypass CSRF when a non-empty token is present.
    let has_non_empty_api_key = req
        .headers()
        .get(API_KEY_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let has_non_empty_bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| {
            let trimmed = raw.trim();
            trimmed
                .get(..7)
                .filter(|p| p.eq_ignore_ascii_case("bearer "))
                .map(|_| trimmed[7..].trim())
        })
        .is_some_and(|s| !s.is_empty());
    if has_non_empty_api_key || has_non_empty_bearer {
        return next.run(req).await;
    }

    // 1. Require custom header X-Requested-With: Marquee
    let xrw = req
        .headers()
        .get(CSRF_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(str::trim);

    if xrw != Some(CSRF_HEADER_VALUE) {
        return AppError::Forbidden("Missing or invalid X-Requested-With header".to_string())
            .into_response();
    }

    // 2. Validate Origin (or Referer fallback) against PUBLIC_URL origin or effective request origin.
    let origin_header = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            req.headers()
                .get(header::REFERER)
                .and_then(|v| v.to_str().ok())
                .and_then(|r| Url::parse(r).ok())
                .map(|u| u.origin().ascii_serialization())
                .filter(|o| o != "null")
        });

    if let Some(origin) = origin_header {
        let effective_origin = req
            .extensions()
            .get::<RequestContext>()
            .and_then(RequestContext::effective_origin);

        let snapshot = proxy_config.snapshot();
        let matches_public = snapshot
            .public_origin
            .as_deref()
            .is_some_and(|pub_orig| pub_orig.eq_ignore_ascii_case(&origin));

        let matches_effective = effective_origin
            .as_deref()
            .is_some_and(|eff| eff.eq_ignore_ascii_case(&origin));

        if !matches_public && !matches_effective {
            return AppError::Forbidden(format!(
                "Cross-origin request rejected (origin: {origin})"
            ))
            .into_response();
        }
    }

    next.run(req).await
}
