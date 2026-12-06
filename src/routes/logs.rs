use std::sync::Arc;

use axum::{
    Json, Router,
    http::StatusCode,
    middleware,
    routing::post,
};
use serde::Deserialize;

use crate::{
    auth::extractor::AuthUser,
    error::AppError,
    middleware::{proxy::RequestContext, rate_limit::auth_rate_limit_middleware},
    routes::AppState,
};

const MAX_MSG_LEN: usize = 1024;
const MAX_STACK_LEN: usize = 4096;
const MAX_FIELD_LEN: usize = 256;

#[derive(Debug, Deserialize)]
pub struct ClientLogEntry {
    #[serde(default = "default_level")]
    pub level: String,
    #[serde(default = "default_source")]
    pub source: String,
    pub message: String,
    pub route: Option<String>,
    pub stack: Option<String>,
    pub request_id: Option<String>,
    pub status: Option<u16>,
}

fn default_level() -> String {
    "error".to_string()
}

fn default_source() -> String {
    "ui".to_string()
}

pub fn router(state: Arc<AppState>) -> Router<Arc<AppState>> {
    Router::new()
        .route("/client", post(ingest_client_log))
        .route_layer(middleware::from_fn_with_state(
            state.client_log_rate_limiter.clone(),
            auth_rate_limit_middleware,
        ))
}

async fn ingest_client_log(
    auth: AuthUser,
    ctx: RequestContext,
    Json(entry): Json<ClientLogEntry>,
) -> Result<StatusCode, AppError> {
    let message = truncate(&entry.message, MAX_MSG_LEN);
    if message.trim().is_empty() {
        return Err(AppError::BadRequest("Log message cannot be empty".to_string()));
    }

    let source = truncate(&entry.source, MAX_FIELD_LEN);
    let route = entry.route.as_deref().map(|s| truncate(s, MAX_FIELD_LEN));
    let stack = entry.stack.as_deref().map(|s| truncate(s, MAX_STACK_LEN));
    let req_id = entry
        .request_id
        .as_deref()
        .map(|s| truncate(s, MAX_FIELD_LEN));
    let client_ip = ctx.client_ip.to_string();
    let user_agent = ctx.user_agent.as_deref().unwrap_or("");
    let user_id = auth.user.id.as_str();

    match entry.level.to_ascii_lowercase().as_str() {
        "warn" | "warning" => {
            tracing::warn!(
                target: "marquee::ui",
                user_id = %user_id,
                source = %source,
                route = route.as_deref().unwrap_or(""),
                correlated_request_id = req_id.as_deref().unwrap_or(""),
                http_status = entry.status,
                client_ip = %client_ip,
                user_agent = %user_agent,
                stack = stack.as_deref().unwrap_or(""),
                "{message}"
            );
        }
        "info" => {
            tracing::info!(
                target: "marquee::ui",
                user_id = %user_id,
                source = %source,
                route = route.as_deref().unwrap_or(""),
                correlated_request_id = req_id.as_deref().unwrap_or(""),
                http_status = entry.status,
                client_ip = %client_ip,
                "{message}"
            );
        }
        _ => {
            tracing::error!(
                target: "marquee::ui",
                user_id = %user_id,
                source = %source,
                route = route.as_deref().unwrap_or(""),
                correlated_request_id = req_id.as_deref().unwrap_or(""),
                http_status = entry.status,
                client_ip = %client_ip,
                user_agent = %user_agent,
                stack = stack.as_deref().unwrap_or(""),
                "{message}"
            );
        }
    }

    Ok(StatusCode::NO_CONTENT)
}

fn truncate(s: &str, max_bytes: usize) -> String {
    // Flatten CR/LF and strip control characters to prevent log forging in line-oriented logs.
    let sanitized: String = s
        .chars()
        .map(|c| match c {
            '\r' | '\n' => ' ',
            c if c.is_control() => ' ',
            other => other,
        })
        .collect();
    if sanitized.len() <= max_bytes {
        return sanitized;
    }
    let mut end = max_bytes;
    while !sanitized.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &sanitized[..end])
}
