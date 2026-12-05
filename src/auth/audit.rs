use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseConnection, Set};
use serde_json::Value;
use uuid::Uuid;

use crate::db::entities::audit_logs;

pub struct AuditEvent<'a> {
    pub user_id: Option<&'a str>,
    pub event_type: &'a str,
    pub provider: Option<&'a str>,
    pub ip_address: Option<&'a str>,
    pub user_agent: Option<&'a str>,
    pub details: Option<Value>,
}

pub async fn record_audit(db: &DatabaseConnection, event: AuditEvent<'_>) {
    let model = audit_logs::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        user_id: Set(event.user_id.map(str::to_string)),
        event_type: Set(event.event_type.to_string()),
        provider: Set(event.provider.map(str::to_string)),
        ip_address: Set(event.ip_address.map(str::to_string)),
        user_agent: Set(event.user_agent.map(str::to_string)),
        details: Set(event.details.map(|v| v.to_string())),
        created_at: Set(Utc::now().fixed_offset()),
    };

    if let Err(err) = model.insert(db).await {
        tracing::error!(error = ?err, event_type = event.event_type, "failed to record audit log");
    }
}
