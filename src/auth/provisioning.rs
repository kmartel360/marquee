use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    auth::permissions::ROLE_USER,
    db::entities::{roles, user_identities, user_roles, users},
    error::AppError,
};

pub struct ExternalIdentity {
    pub provider: String,
    pub subject: String,
    pub username: String,
    pub email: Option<String>,
    /// Anti-takeover guardrail: email-based auto-linking ONLY happens when `email_verified == true`.
    pub email_verified: bool,
    pub metadata: Option<Value>,
}

pub struct ProvisionOptions<'a> {
    pub auto_provision: bool,
    pub role_source: &'a str,
    pub desired_role_names: Vec<String>,
    pub default_role_name: &'a str,
}

/// Resolves or provisions a Marquee user from an external identity provider,
/// enforcing the anti-takeover email rule and synchronizing provider-sourced roles.
pub async fn resolve_or_provision_user(
    db: &DatabaseConnection,
    identity: ExternalIdentity,
    opts: ProvisionOptions<'_>,
) -> Result<users::Model, AppError> {
    let now = Utc::now().fixed_offset();
    let normalized_email = identity
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    // 1. Look up existing linked identity (provider + provider_subject).
    let existing_link = user_identities::Entity::find()
        .filter(user_identities::Column::Provider.eq(&identity.provider))
        .filter(user_identities::Column::ProviderSubject.eq(&identity.subject))
        .one(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let user = if let Some(link) = existing_link {
        let Some(user) = users::Entity::find_by_id(&link.user_id)
            .one(db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::Unauthorized("Linked user account not found".to_string()));
        };

        if user.disabled {
            return Err(AppError::Forbidden("User account is disabled".to_string()));
        }

        // Refresh identity metadata only when it actually changed (avoids per-request SQLite writes).
        let next_metadata = identity.metadata.map(|v| v.to_string());
        if link.metadata != next_metadata {
            let mut active_link: user_identities::ActiveModel = link.into();
            active_link.metadata = Set(next_metadata);
            active_link.updated_at = Set(now);
            let _ = active_link.update(db).await;
        }

        user
    } else {
        // 2. Anti-takeover rule: ONLY auto-link an existing user by email if `email_verified == true`
        // AND the target account is enabled and NOT a privileged Admin account.
        let matched_by_email = if identity.email_verified {
            if let Some(email) = &normalized_email {
                users::Entity::find()
                    .filter(users::Column::Email.eq(email))
                    .one(db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?
            } else {
                None
            }
        } else {
            None
        };

        if let Some(existing_user) = matched_by_email {
            if existing_user.disabled {
                return Err(AppError::Forbidden("User account is disabled".to_string()));
            }
            // Prevent silent Admin account takeover via email auto-linking.
            let target_roles = user_roles::Entity::find()
                .filter(user_roles::Column::UserId.eq(&existing_user.id))
                .find_also_related(roles::Entity)
                .all(db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            let is_privileged = target_roles.iter().any(|(_, r)| {
                r.as_ref().is_some_and(|role| {
                    role.name == crate::auth::permissions::ROLE_ADMIN
                        || role.permissions.contains("system.users")
                })
            });
            if is_privileged {
                return Err(AppError::Forbidden(
                    "Automatic email linking to an Admin account is disabled for security. Sign in with your existing Admin credentials first."
                        .to_string(),
                ));
            }
            let link = user_identities::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                user_id: Set(existing_user.id.clone()),
                provider: Set(identity.provider.clone()),
                provider_subject: Set(identity.subject.clone()),
                metadata: Set(identity.metadata.map(|v| v.to_string())),
                created_at: Set(now),
                updated_at: Set(now),
            };
            link.insert(db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            existing_user
        } else if !opts.auto_provision {
            return Err(AppError::Forbidden(
                "Account auto-provisioning is disabled for this provider".to_string(),
            ));
        } else {
            // 3. Provision a brand-new user with a unique username.
            let unique_username = find_unique_username(db, &identity.username)
                .await
                .map_err(AppError::Internal)?;

            // Avoid colliding on unique email constraint if an unverified account already has it.
            let email_to_store = match &normalized_email {
                Some(em) => {
                    let exists = users::Entity::find()
                        .filter(users::Column::Email.eq(em))
                        .one(db)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?
                        .is_some();
                    if exists { None } else { Some(em.clone()) }
                }
                None => None,
            };

            let txn = db
                .begin()
                .await
                .map_err(|e| AppError::Internal(e.into()))?;

            let user_id = Uuid::new_v4().to_string();
            let created = users::ActiveModel {
                id: Set(user_id.clone()),
                username: Set(unique_username),
                email: Set(email_to_store),
                password_hash: Set(None),
                disabled: Set(false),
                policy_overrides: Set(None),
                preferences: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

            user_identities::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                user_id: Set(user_id),
                provider: Set(identity.provider),
                provider_subject: Set(identity.subject),
                metadata: Set(identity.metadata.map(|v| v.to_string())),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

            txn.commit()
                .await
                .map_err(|e| AppError::Internal(e.into()))?;

            created
        }
    };

    if user.disabled {
        return Err(AppError::Forbidden("User account is disabled".to_string()));
    }

    // 4. Sync provider-sourced roles (leaving `manual` roles untouched).
    sync_provider_roles(
        db,
        &user.id,
        opts.role_source,
        &opts.desired_role_names,
        opts.default_role_name,
    )
    .await
    .map_err(AppError::Internal)?;

    Ok(user)
}

/// Maps provider group strings to Marquee role names via a configured `group_role_map`.
pub fn map_groups_to_roles(
    groups: &[String],
    group_role_map: &HashMap<String, String>,
) -> Vec<String> {
    let mut matched = BTreeSet::new();
    for g in groups {
        let trimmed = g.trim();
        if let Some(role) = group_role_map.get(trimmed) {
            matched.insert(role.clone());
        } else {
            // Also try case-insensitive match.
            for (k, v) in group_role_map {
                if k.eq_ignore_ascii_case(trimmed) {
                    matched.insert(v.clone());
                }
            }
        }
    }
    matched.into_iter().collect()
}

async fn sync_provider_roles(
    db: &DatabaseConnection,
    user_id: &str,
    source: &str,
    desired_names: &[String],
    default_role_name: &str,
) -> Result<()> {
    let target_names: Vec<String> = if desired_names.is_empty() {
        vec![if default_role_name.is_empty() {
            ROLE_USER.to_string()
        } else {
            default_role_name.to_string()
        }]
    } else {
        desired_names.to_vec()
    };

    let mut matched_roles = roles::Entity::find()
        .filter(roles::Column::Name.is_in(target_names))
        .all(db)
        .await?;

    if matched_roles.is_empty()
        && let Some(fallback) = roles::Entity::find()
            .filter(roles::Column::Name.eq(ROLE_USER))
            .one(db)
            .await?
    {
        matched_roles.push(fallback);
    }

    // Compare existing roles for this `source` first so steady-state requests (especially
    // concurrent Forward-Auth API calls) avoid unnecessary DELETE+INSERT write contention.
    let existing = user_roles::Entity::find()
        .filter(user_roles::Column::UserId.eq(user_id))
        .filter(user_roles::Column::Source.eq(source))
        .all(db)
        .await?;

    let existing_ids: BTreeSet<String> = existing.into_iter().map(|r| r.role_id).collect();
    let desired_ids: BTreeSet<String> = matched_roles.into_iter().map(|r| r.id).collect();
    if existing_ids == desired_ids {
        return Ok(());
    }

    let to_remove: Vec<String> = existing_ids.difference(&desired_ids).cloned().collect();
    let to_add: Vec<String> = desired_ids.difference(&existing_ids).cloned().collect();
    let uid = user_id.to_string();
    let src = source.to_string();

    use sea_orm::TransactionTrait;
    db.transaction::<_, (), sea_orm::DbErr>(|txn| {
        Box::pin(async move {
            if !to_remove.is_empty() {
                user_roles::Entity::delete_many()
                    .filter(user_roles::Column::UserId.eq(&uid))
                    .filter(user_roles::Column::Source.eq(&src))
                    .filter(user_roles::Column::RoleId.is_in(to_remove))
                    .exec(txn)
                    .await?;
            }
            for role_id in to_add {
                let link = user_roles::ActiveModel {
                    user_id: Set(uid.clone()),
                    role_id: Set(role_id),
                    source: Set(src.clone()),
                };
                // Ignore race-condition duplicate insert if another concurrent request inserted first.
                let _ = link.insert(txn).await;
            }
            Ok(())
        })
    })
    .await
    .map_err(|e| anyhow::anyhow!("Failed to sync provider roles: {e}"))?;

    Ok(())
}

async fn find_unique_username(db: &DatabaseConnection, preferred: &str) -> Result<String> {
    let base = preferred
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(48)
        .collect::<String>();
    let base = if base.len() >= 2 {
        base
    } else {
        "user".to_string()
    };

    let exists = users::Entity::find()
        .filter(users::Column::Username.eq(&base))
        .one(db)
        .await?
        .is_some();

    if !exists {
        return Ok(base);
    }

    for i in 2..1000 {
        let candidate = format!("{base}_{i}");
        let taken = users::Entity::find()
            .filter(users::Column::Username.eq(&candidate))
            .one(db)
            .await?
            .is_some();
        if !taken {
            return Ok(candidate);
        }
    }

    Ok(format!("{base}_{}", &Uuid::new_v4().simple().to_string()[..6]))
}
