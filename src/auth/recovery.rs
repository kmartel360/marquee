use anyhow::{Context, Result, bail};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        session::SessionStore,
    },
    crypto::{SecretKey, hash_password},
    db::{
        entities::users,
        settings_store::{
            SETTING_FORWARD_AUTH_ENABLED, SETTING_LOCAL_AUTH_ENABLED, SETTING_OIDC_ENABLED,
            set_setting,
        },
    },
};

/// Re-enables local password login and disables forward-auth/OIDC lockouts.
pub async fn reset_auth(db: &DatabaseConnection, secret_key: &SecretKey) -> Result<()> {
    set_setting(db, secret_key, SETTING_LOCAL_AUTH_ENABLED, "true", false).await?;
    set_setting(db, secret_key, SETTING_FORWARD_AUTH_ENABLED, "false", false).await?;
    set_setting(db, secret_key, SETTING_OIDC_ENABLED, "false", false).await?;

    record_audit(
        db,
        AuditEvent {
            user_id: None,
            event_type: "auth.reset_auth",
            provider: Some("cli"),
            ip_address: None,
            user_agent: None,
            details: None,
        },
    )
    .await;

    Ok(())
}

/// Resets a local user's password, re-enables the account if disabled, and revokes existing sessions.
pub async fn reset_password(
    db: &DatabaseConnection,
    sessions: &SessionStore,
    username: &str,
    new_password: &str,
) -> Result<()> {
    if new_password.len() < 8 {
        bail!("Password must be at least 8 characters long");
    }

    let Some(user) = users::Entity::find()
        .filter(users::Column::Username.eq(username))
        .one(db)
        .await?
    else {
        bail!("User '{username}' not found");
    };

    let pw = new_password.to_string();
    let hash = tokio::task::spawn_blocking(move || hash_password(&pw))
        .await
        .context("Password hashing task failed")??;

    let user_id = user.id.clone();
    let mut active: users::ActiveModel = user.into();
    active.password_hash = Set(Some(hash));
    active.disabled = Set(false);
    active.updated_at = Set(Utc::now().fixed_offset());
    active.update(db).await?;

    sessions.revoke_all_for_user(db, &user_id).await?;

    record_audit(
        db,
        AuditEvent {
            user_id: Some(&user_id),
            event_type: "auth.reset_password",
            provider: Some("cli"),
            ip_address: None,
            user_agent: None,
            details: None,
        },
    )
    .await;

    Ok(())
}
