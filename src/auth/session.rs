use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, FixedOffset, Utc};
use moka::future::Cache;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use uuid::Uuid;

use crate::crypto::{generate_opaque_token, sha256_hex};
use crate::db::entities::sessions;

pub const SESSION_COOKIE_NAME: &str = "marquee_session";
pub const DEFAULT_SESSION_TTL_DAYS: i64 = 30;

#[derive(Debug, Clone)]
pub struct CachedSession {
    pub session_id: String,
    pub user_id: String,
    pub expires_at: DateTime<FixedOffset>,
}

#[derive(Clone)]
pub struct SessionStore {
    cache: Cache<String, CachedSession>,
}

impl SessionStore {
    pub fn new() -> Self {
        let cache = Cache::builder()
            .max_capacity(10_000)
            .time_to_live(Duration::from_secs(300))
            .build();
        Self { cache }
    }

    pub fn invalidate_cache(&self) {
        self.cache.invalidate_all();
    }

    /// Creates a new session in DB and returns `(raw_token, session_id)`.
    pub async fn create(
        &self,
        db: &DatabaseConnection,
        user_id: &str,
        ip_address: Option<String>,
        user_agent: Option<String>,
    ) -> Result<(String, String)> {
        let raw_token = generate_opaque_token();
        let token_hash = sha256_hex(&raw_token);
        let session_id = Uuid::new_v4().to_string();
        let now = Utc::now().fixed_offset();
        let expires_at = (Utc::now() + chrono::Duration::days(DEFAULT_SESSION_TTL_DAYS)).fixed_offset();

        let model = sessions::ActiveModel {
            id: Set(session_id.clone()),
            user_id: Set(user_id.to_string()),
            token_hash: Set(token_hash.clone()),
            user_agent: Set(user_agent),
            ip_address: Set(ip_address),
            expires_at: Set(expires_at),
            created_at: Set(now),
        };
        model.insert(db).await?;

        self.cache
            .insert(
                token_hash,
                CachedSession {
                    session_id: session_id.clone(),
                    user_id: user_id.to_string(),
                    expires_at,
                },
            )
            .await;

        Ok((raw_token, session_id))
    }

    pub async fn validate(
        &self,
        db: &DatabaseConnection,
        raw_token: &str,
    ) -> Result<Option<CachedSession>> {
        let token_hash = sha256_hex(raw_token);
        let now = Utc::now().fixed_offset();

        if let Some(cached) = self.cache.get(&token_hash).await {
            if cached.expires_at > now {
                return Ok(Some(cached));
            }
            self.cache.invalidate(&token_hash).await;
            return Ok(None);
        }

        let Some(row) = sessions::Entity::find()
            .filter(sessions::Column::TokenHash.eq(&token_hash))
            .one(db)
            .await?
        else {
            return Ok(None);
        };

        if row.expires_at <= now {
            let _ = sessions::Entity::delete_by_id(&row.id).exec(db).await;
            return Ok(None);
        }

        let cached = CachedSession {
            session_id: row.id,
            user_id: row.user_id,
            expires_at: row.expires_at,
        };
        self.cache.insert(token_hash, cached.clone()).await;
        Ok(Some(cached))
    }

    pub async fn revoke_by_token(&self, db: &DatabaseConnection, raw_token: &str) -> Result<()> {
        let token_hash = sha256_hex(raw_token);
        sessions::Entity::delete_many()
            .filter(sessions::Column::TokenHash.eq(&token_hash))
            .exec(db)
            .await?;
        self.cache.invalidate(&token_hash).await;
        Ok(())
    }

    pub async fn revoke_by_id(&self, db: &DatabaseConnection, session_id: &str) -> Result<()> {
        if let Some(row) = sessions::Entity::find_by_id(session_id).one(db).await? {
            sessions::Entity::delete_by_id(session_id).exec(db).await?;
            self.cache.invalidate(&row.token_hash).await;
        }
        Ok(())
    }

    pub async fn revoke_all_for_user(&self, db: &DatabaseConnection, user_id: &str) -> Result<()> {
        let rows = sessions::Entity::find()
            .filter(sessions::Column::UserId.eq(user_id))
            .all(db)
            .await?;

        sessions::Entity::delete_many()
            .filter(sessions::Column::UserId.eq(user_id))
            .exec(db)
            .await?;

        for row in &rows {
            self.cache.invalidate(&row.token_hash).await;
        }
        Ok(())
    }

    pub async fn cleanup_expired(&self, db: &DatabaseConnection) -> Result<u64> {
        let now = Utc::now().fixed_offset();
        let res = sessions::Entity::delete_many()
            .filter(sessions::Column::ExpiresAt.lte(now))
            .exec(db)
            .await?;
        Ok(res.rows_affected)
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}
