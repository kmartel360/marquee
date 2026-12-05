use axum::{
    extract::Request,
    http::HeaderValue,
    middleware::Next,
    response::Response,
};
use tracing::Instrument;
use uuid::Uuid;

use crate::middleware::proxy::RequestContext;

pub const REQUEST_ID_HEADER: &str = "x-request-id";

#[derive(Debug, Clone)]
pub struct RequestId(pub String);

/// Assigns a unique `X-Request-Id` to every request (or preserves a valid incoming one),
/// attaches a structured `tracing` span with `request_id`, `method`, `path`, and `client_ip`,
/// and echoes `X-Request-Id` back on the HTTP response so UI errors can be correlated to logs.
pub async fn request_id_middleware(mut req: Request, next: Next) -> Response {
    let id = req
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().simple().to_string()[..12].to_string());

    req.extensions_mut().insert(RequestId(id.clone()));

    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let client_ip = req
        .extensions()
        .get::<RequestContext>()
        .map(|ctx| ctx.client_ip.to_string())
        .unwrap_or_else(|| "unknown".to_string());

    let span = tracing::info_span!(
        "http_request",
        request_id = %id,
        method = %method,
        path = %path,
        client_ip = %client_ip,
    );

    let mut res = next.run(req).instrument(span.clone()).await;

    let status = res.status().as_u16();
    if status >= 500 {
        tracing::error!(parent: &span, status, "request failed with server error");
    } else if status >= 400 && status != 401 {
        tracing::warn!(parent: &span, status, "request rejected");
    }

    if let Ok(val) = HeaderValue::from_str(&id) {
        res.headers_mut().insert(REQUEST_ID_HEADER, val);
    }

    res
}
