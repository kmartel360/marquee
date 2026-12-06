use anyhow::Result;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use uuid::Uuid;

use crate::auth::permissions::{
    QuotaLimit, ROLE_ADMIN, ROLE_MODERATOR, ROLE_USER, ROLE_VIEWER, RolePolicy,
};
use crate::db::entities::{delay_profiles, roles};

struct BuiltInRoleSpec {
    name: &'static str,
    description: &'static str,
    is_system: bool,
    permissions: &'static [&'static str],
    policy: RolePolicy,
}

pub async fn seed_builtin_roles(db: &DatabaseConnection) -> Result<()> {
    let specs = vec![
        BuiltInRoleSpec {
            name: ROLE_ADMIN,
            description: "Full administrative access to all settings, users, and media.",
            is_system: true,
            permissions: &["*"],
            policy: RolePolicy {
                allowed_profile_ids: None,
                auto_approve_profile_ids: None,
                movie_quota: None,
                tv_quota: None,
                watchlist_sync: true,
                max_content_rating: None,
            },
        },
        BuiltInRoleSpec {
            name: ROLE_MODERATOR,
            description: "Manage library, queue, and user requests without changing system settings or deleting media.",
            is_system: false,
            permissions: &[
                "library.view",
                "library.manage",
                "queue.view",
                "queue.manage",
                "requests.view_own",
                "requests.view_all",
                "requests.create.movie",
                "requests.create.tv",
                "requests.auto_approve.movie",
                "requests.auto_approve.tv",
                "requests.manage",
                "calendar.view",
                "system.audit",
            ],
            policy: RolePolicy {
                allowed_profile_ids: None,
                auto_approve_profile_ids: None,
                movie_quota: None,
                tv_quota: None,
                watchlist_sync: true,
                max_content_rating: None,
            },
        },
        BuiltInRoleSpec {
            name: ROLE_USER,
            description: "Standard user able to browse library and submit media requests within quotas.",
            is_system: false,
            permissions: &[
                "library.view",
                "calendar.view",
                "requests.view_own",
                "requests.create.movie",
                "requests.create.tv",
            ],
            policy: RolePolicy {
                allowed_profile_ids: Some(vec!["default".to_string()]),
                auto_approve_profile_ids: Some(vec![]),
                movie_quota: Some(QuotaLimit {
                    limit: 5,
                    window_days: 7,
                }),
                tv_quota: Some(QuotaLimit {
                    limit: 2,
                    window_days: 7,
                }),
                watchlist_sync: false,
                max_content_rating: None,
            },
        },
        BuiltInRoleSpec {
            name: ROLE_VIEWER,
            description: "Read-only access to library and calendar.",
            is_system: false,
            permissions: &["library.view", "calendar.view"],
            policy: RolePolicy {
                allowed_profile_ids: Some(vec![]),
                auto_approve_profile_ids: Some(vec![]),
                movie_quota: Some(QuotaLimit {
                    limit: 0,
                    window_days: 7,
                }),
                tv_quota: Some(QuotaLimit {
                    limit: 0,
                    window_days: 7,
                }),
                watchlist_sync: false,
                max_content_rating: None,
            },
        },
    ];

    let now = Utc::now().fixed_offset();
    for spec in specs {
        let existing = roles::Entity::find()
            .filter(roles::Column::Name.eq(spec.name))
            .one(db)
            .await?;

        if existing.is_none() {
            let model = roles::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                name: Set(spec.name.to_string()),
                description: Set(spec.description.to_string()),
                is_system: Set(spec.is_system),
                permissions: Set(serde_json::to_string(&spec.permissions)?),
                policy: Set(serde_json::to_string(&spec.policy)?),
                created_at: Set(now),
                updated_at: Set(now),
            };
            model.insert(db).await?;
            tracing::debug!(role = spec.name, "seeded built-in role");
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
