use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set};

use crate::crypto::SecretKey;
use crate::db::entities::settings;

pub const SETTING_LOCAL_AUTH_ENABLED: &str = "auth.local.enabled";
pub const SETTING_FORWARD_AUTH_ENABLED: &str = "auth.forward_auth.enabled";
pub const SETTING_OIDC_ENABLED: &str = "auth.oidc.enabled";
pub const SETTING_ONBOARDING_STATE: &str = "onboarding.state";

pub async fn get_setting(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    key: &str,
) -> Result<Option<String>> {
    let Some(row) = settings::Entity::find_by_id(key).one(db).await? else {
        return Ok(None);
    };

    if row.encrypted {
        Ok(Some(secret_key.decrypt(&row.value)?))
    } else {
        Ok(Some(row.value))
    }
}

pub async fn get_bool_setting(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    key: &str,
    default: bool,
) -> Result<bool> {
    match get_setting(db, secret_key, key).await? {
        Some(v) => Ok(matches!(v.to_lowercase().as_str(), "true" | "1" | "yes")),
        None => Ok(default),
    }
}

pub async fn set_setting(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    key: &str,
    value: &str,
    encrypt: bool,
) -> Result<()> {
    let stored = if encrypt {
        secret_key.encrypt(value)?
    } else {
        value.to_string()
    };
    let now = Utc::now().fixed_offset();

    if let Some(existing) = settings::Entity::find_by_id(key).one(db).await? {
        let mut active: settings::ActiveModel = existing.into();
        active.value = Set(stored);
        active.encrypted = Set(encrypt);
        active.updated_at = Set(now);
        active.update(db).await?;
    } else {
        let active = settings::ActiveModel {
            key: Set(key.to_string()),
            value: Set(stored),
            encrypted: Set(encrypt),
            updated_at: Set(now),
        };
        active.insert(db).await?;
    }

    Ok(())
}

pub async fn delete_setting(db: &DatabaseConnection, key: &str) -> Result<()> {
    settings::Entity::delete_by_id(key).exec(db).await?;
    Ok(())
}
