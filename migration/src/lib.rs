pub use sea_orm_migration::prelude::*;

mod m20260101_000001_initial_auth_iam;
mod m20260102_000001_libraries_and_media;
mod m20260103_000001_quality_and_formats;
mod m20260104_000001_indexers;
mod m20260105_000001_download_clients;
mod m20260106_000001_media_lifecycle;
mod m20260107_000001_library_monitor_on_scan;
mod m20260108_000001_media_servers;
mod m20260109_000001_notifications;
mod m20260110_000001_virtual_libraries;
mod m20260111_000001_user_preferences;
mod m20260112_000001_tracked_downloads_and_history;
mod m20260113_000001_queue_hygiene_and_tracker_rules;
mod m20260114_000001_delay_profiles_and_airtimes;
mod m20260115_000001_indexer_parity;
mod m20260116_000001_library_default_tags;
mod m20260117_000001_media_server_triggers;
mod m20260118_000001_notification_events;
mod m20260119_000001_media_unique_indexes;
mod m20260120_000001_anime_foundation;
mod m20260121_000001_library_scan_profile_mode;
mod m20260122_000001_release_profiles;
mod m20260123_000001_collections;
mod m20260124_000001_version_target_cutoff_met;
mod m20260125_000001_perf_indexes;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20260101_000001_initial_auth_iam::Migration),
            Box::new(m20260102_000001_libraries_and_media::Migration),
            Box::new(m20260103_000001_quality_and_formats::Migration),
            Box::new(m20260104_000001_indexers::Migration),
            Box::new(m20260105_000001_download_clients::Migration),
            Box::new(m20260106_000001_media_lifecycle::Migration),
            Box::new(m20260107_000001_library_monitor_on_scan::Migration),
            Box::new(m20260108_000001_media_servers::Migration),
            Box::new(m20260109_000001_notifications::Migration),
            Box::new(m20260110_000001_virtual_libraries::Migration),
            Box::new(m20260111_000001_user_preferences::Migration),
            Box::new(m20260112_000001_tracked_downloads_and_history::Migration),
            Box::new(m20260113_000001_queue_hygiene_and_tracker_rules::Migration),
            Box::new(m20260114_000001_delay_profiles_and_airtimes::Migration),
            Box::new(m20260115_000001_indexer_parity::Migration),
            Box::new(m20260116_000001_library_default_tags::Migration),
            Box::new(m20260117_000001_media_server_triggers::Migration),
            Box::new(m20260118_000001_notification_events::Migration),
            Box::new(m20260119_000001_media_unique_indexes::Migration),
            Box::new(m20260120_000001_anime_foundation::Migration),
            Box::new(m20260121_000001_library_scan_profile_mode::Migration),
            Box::new(m20260122_000001_release_profiles::Migration),
            Box::new(m20260123_000001_collections::Migration),
            Box::new(m20260124_000001_version_target_cutoff_met::Migration),
            Box::new(m20260125_000001_perf_indexes::Migration),
        ]
    }
}
