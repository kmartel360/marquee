use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use uuid::Uuid;

use crate::auth::permissions::{ROLE_ADMIN, ROLE_MODERATOR, ROLE_USER, ROLE_VIEWER};
use crate::db::entities::{delay_profiles, roles};

struct BuiltInRoleSpec {
    name: &'static str,
    description: &'static str,
    is_system: bool,
    permissions: &'static [&'static str],
}

pub async fn seed_builtin_roles(db: &DatabaseConnection) -> Result<()> {
    let specs = vec![
        BuiltInRoleSpec {
            name: ROLE_ADMIN,
            description: "Full administrative access to all settings, users, and media.",
            is_system: true,
            permissions: &["*"],
        },
        BuiltInRoleSpec {
            name: ROLE_MODERATOR,
            description: "Manage library, delete media, control download queue, and view audit logs without changing system settings or users.",
            is_system: false,
            permissions: &[
                "library.view",
                "library.manage",
                "library.delete",
                "queue.view",
                "queue.manage",
                "calendar.view",
                "system.audit",
            ],
        },
        BuiltInRoleSpec {
            name: ROLE_USER,
            description: "Standard user able to browse, add, and manage library items and view queue and calendar.",
            is_system: false,
            permissions: &[
                "library.view",
                "library.manage",
                "queue.view",
                "calendar.view",
            ],
        },
        BuiltInRoleSpec {
            name: ROLE_VIEWER,
            description: "Read-only access to browse the library and calendar.",
            is_system: false,
            permissions: &["library.view", "calendar.view"],
        },
    ];

    let now = Utc::now().fixed_offset();
    for spec in &specs {
        let existing = roles::Entity::find()
            .filter(roles::Column::Name.eq(spec.name))
            .one(db)
            .await?;

        if let Some(role) = existing {
            // Upgrade legacy seeded built-in roles that still carry removed `requests.*` / `lists.manage`
            // permissions or outdated request-system descriptions.
            let current_perms: Vec<String> =
                serde_json::from_str(&role.permissions).unwrap_or_default();
            let has_legacy = current_perms
                .iter()
                .any(|p| p.starts_with("requests.") || p == "lists.manage");
            let has_legacy_desc = role.description.to_ascii_lowercase().contains("request");
            if !role.is_system && (has_legacy || has_legacy_desc) {
                let mut active: roles::ActiveModel = role.into();
                active.description = Set(spec.description.to_string());
                active.permissions = Set(serde_json::to_string(&spec.permissions)?);
                active.updated_at = Set(now);
                active.update(db).await?;
                tracing::info!(role = spec.name, "migrated legacy built-in role permissions");
            }
        } else {
            let model = roles::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                name: Set(spec.name.to_string()),
                description: Set(spec.description.to_string()),
                is_system: Set(spec.is_system),
                permissions: Set(serde_json::to_string(&spec.permissions)?),
                policy: Set("{}".to_string()),
                created_at: Set(now),
                updated_at: Set(now),
            };
            model.insert(db).await?;
            tracing::debug!(role = spec.name, "seeded built-in role");
        }
    }

    // Strip any removed legacy permissions (`requests.*`, `lists.manage`) from custom roles.
    let all_roles = roles::Entity::find().all(db).await?;
    for role in all_roles {
        if role.is_system {
            continue;
        }
        let current_perms: Vec<String> =
            serde_json::from_str(&role.permissions).unwrap_or_default();
        let cleaned: Vec<String> = current_perms
            .iter()
            .filter(|p| !p.starts_with("requests.") && p.as_str() != "lists.manage")
            .cloned()
            .collect();
        if cleaned.len() != current_perms.len() {
            let role_name = role.name.clone();
            let mut active: roles::ActiveModel = role.into();
            active.permissions = Set(serde_json::to_string(&cleaned)?);
            active.updated_at = Set(now);
            active.update(db).await?;
            tracing::info!(role = %role_name, "stripped legacy permissions from role");
        }
    }

    Ok(())
}

pub async fn seed_default_delay_profile(db: &DatabaseConnection) -> Result<()> {
    let existing = delay_profiles::Entity::find().one(db).await?;
    if existing.is_some() {
        return Ok(());
    }

    let now = Utc::now().fixed_offset();
    delay_profiles::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("Default".to_string()),
        priority: Set(100),
        enabled: Set(true),
        is_default: Set(true),
        preferred_protocol: Set("usenet".to_string()),
        usenet_delay_mins: Set(0),
        torrent_delay_mins: Set(0),
        fallback_protocol_delay_mins: Set(60),
        min_usenet_age_mins: Set(15),
        bypass_if_highest_quality: Set(true),
        bypass_if_above_cf_score: Set(None),
        tags_json: Set("[]".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    tracing::debug!("seeded default delay profile");
    Ok(())
}
