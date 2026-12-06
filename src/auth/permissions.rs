use std::collections::BTreeSet;

use anyhow::Result;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::db::entities::{roles, user_roles, users};

pub const ROLE_ADMIN: &str = "Admin";
pub const ROLE_MODERATOR: &str = "Moderator";
pub const ROLE_USER: &str = "User";
pub const ROLE_VIEWER: &str = "Viewer";

/// Returns `true` for the four built-in roles seeded by Marquee (`Admin`,
/// `Moderator`, `User`, `Viewer`). Built-in roles cannot be deleted because
/// user creation and external-provider provisioning rely on them.
pub fn is_builtin_role(name: &str) -> bool {
    matches!(name, ROLE_ADMIN | ROLE_MODERATOR | ROLE_USER | ROLE_VIEWER)
}

/// All 15 canonical permissions across the 5 buckets defined in SPEC.md.
pub const ALL_PERMISSIONS: &[&str] = &[
    // System & IAM
    "system.settings",
    "system.users",
    "system.audit",
    // Library
    "library.view",
    "library.manage",
    "library.delete",
    // Queue & Activity
    "queue.view",
    "queue.manage",
    // Requests
    "requests.view_own",
    "requests.view_all",
    "requests.create.movie",
    "requests.create.tv",
    "requests.auto_approve.movie",
    "requests.auto_approve.tv",
    "requests.manage",
    // Calendar & Lists
    "calendar.view",
    "lists.manage",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuotaLimit {
    pub limit: u32,
    pub window_days: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RolePolicy {
    /// Empty or None = unrestricted (all profiles) when wildcard, or specific profile IDs.
    #[serde(default)]
    pub allowed_profile_ids: Option<Vec<String>>,
    #[serde(default)]
    pub auto_approve_profile_ids: Option<Vec<String>>,
    #[serde(default)]
    pub movie_quota: Option<QuotaLimit>,
    #[serde(default)]
    pub tv_quota: Option<QuotaLimit>,
    #[serde(default)]
    pub watchlist_sync: bool,
    #[serde(default)]
    pub max_content_rating: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserPolicyOverrides {
    #[serde(default)]
    pub grant_permissions: Vec<String>,
    #[serde(default)]
    pub deny_permissions: Vec<String>,
    #[serde(default)]
    pub allowed_profile_ids: Option<Vec<String>>,
    #[serde(default)]
    pub auto_approve_profile_ids: Option<Vec<String>>,
    #[serde(default)]
    pub movie_quota: Option<QuotaLimit>,
    #[serde(default)]
    pub tv_quota: Option<QuotaLimit>,
    #[serde(default)]
    pub watchlist_sync: Option<bool>,
    #[serde(default)]
    pub max_content_rating: Option<String>,
}

/// Expands a single role's permissions into a canonical set of permission
/// strings (expanding `"*"` and system `Admin` to `ALL_PERMISSIONS`).
pub fn expand_role_permissions(role: &roles::Model) -> BTreeSet<String> {
    let mut perms = BTreeSet::new();
    if role.is_system && role.name == ROLE_ADMIN {
        for p in ALL_PERMISSIONS {
            perms.insert((*p).to_string());
        }
        return perms;
    }

    if let Ok(list) = serde_json::from_str::<Vec<String>>(&role.permissions) {
        for entry in list {
            if entry == "*" {
                for p in ALL_PERMISSIONS {
                    perms.insert((*p).to_string());
                }
            } else {
                perms.insert(entry);
            }
        }
    }
    perms
}

/// Computes the union of permissions across all assigned roles, then applies
/// explicit per-user overrides. System `Admin` role always retains all permissions.
pub fn compute_effective_permissions(
    assigned_roles: &[roles::Model],
    overrides: Option<&UserPolicyOverrides>,
) -> BTreeSet<String> {
    let mut perms = BTreeSet::new();
    let mut is_system_admin = false;

    for role in assigned_roles {
        if role.is_system && role.name == ROLE_ADMIN {
            is_system_admin = true;
        }
        perms.extend(expand_role_permissions(role));
    }

    if let Some(ov) = overrides {
        for p in &ov.grant_permissions {
            perms.insert(p.clone());
        }
        // Admin system permissions cannot be stripped via overrides.
        if !is_system_admin {
            for p in &ov.deny_permissions {
                perms.remove(p);
            }
        }
    }

    perms
}

/// Loads all roles currently assigned to a user.
pub async fn load_user_roles(
    db: &DatabaseConnection,
    user_id: &str,
) -> Result<Vec<roles::Model>> {
    let links = user_roles::Entity::find()
        .filter(user_roles::Column::UserId.eq(user_id))
        .all(db)
        .await?;

    if links.is_empty() {
        return Ok(Vec::new());
    }

    let role_ids: Vec<String> = links.into_iter().map(|l| l.role_id).collect();
    let found = roles::Entity::find()
        .filter(roles::Column::Id.is_in(role_ids))
        .all(db)
        .await?;

    Ok(found)
}

/// Returns how many active (non-disabled) users currently hold the system `Admin` role.
pub async fn count_active_admins(db: &DatabaseConnection) -> Result<usize> {
    let Some(admin_role) = roles::Entity::find()
        .filter(roles::Column::Name.eq(ROLE_ADMIN))
        .one(db)
        .await?
    else {
        return Ok(0);
    };

    let links = user_roles::Entity::find()
        .filter(user_roles::Column::RoleId.eq(&admin_role.id))
        .all(db)
        .await?;

    let mut admin_user_ids: Vec<String> = links.into_iter().map(|l| l.user_id).collect();
    admin_user_ids.sort();
    admin_user_ids.dedup();

    if admin_user_ids.is_empty() {
        return Ok(0);
    }

    let active_admins = users::Entity::find()
        .filter(users::Column::Id.is_in(admin_user_ids))
        .filter(users::Column::Disabled.eq(false))
        .all(db)
        .await?;

    Ok(active_admins.len())
}

/// Guardrail: returns `Err` if removing/disabling/demoting `target_user_id` would
/// leave zero active `Admin` users.
pub async fn ensure_not_last_admin(db: &DatabaseConnection, target_user_id: &str) -> Result<()> {
    let Some(target_user) = users::Entity::find_by_id(target_user_id).one(db).await? else {
        return Ok(());
    };
    // An already-disabled Admin does not contribute to the active admin count,
    // so deleting or demoting them cannot lock out the system.
    if target_user.disabled {
        return Ok(());
    }

    let target_roles = load_user_roles(db, target_user_id).await?;
    let is_admin = target_roles
        .iter()
        .any(|r| r.is_system && r.name == ROLE_ADMIN);

    if !is_admin {
        return Ok(());
    }

    let active_count = count_active_admins(db).await?;
    if active_count <= 1 {
        anyhow::bail!("Cannot delete, disable, or demote the last active Admin user");
    }

    Ok(())
}
