use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Tracked Downloads
        manager
            .create_table(
                Table::create()
                    .table(TrackedDownloads::Table)
                    .if_not_exists()
                    .col(string(TrackedDownloads::Id).primary_key())
                    .col(string(TrackedDownloads::ClientId))
                    .col(string_null(TrackedDownloads::ExternalId))
                    .col(string(TrackedDownloads::Protocol))
                    .col(string_null(TrackedDownloads::Category))
                    .col(string(TrackedDownloads::ReleaseTitle))
                    .col(string_null(TrackedDownloads::IndexerId))
                    .col(string_null(TrackedDownloads::IndexerName))
                    .col(string_null(TrackedDownloads::MediaItemId))
                    .col(string_null(TrackedDownloads::VersionTargetId))
                    .col(text(TrackedDownloads::EpisodeIdsJson).default("[]"))
                    .col(string_null(TrackedDownloads::Quality))
                    .col(integer_null(TrackedDownloads::CustomFormatScore))
                    .col(big_integer_null(TrackedDownloads::SizeBytes))
                    .col(string(TrackedDownloads::State))
                    .col(text_null(TrackedDownloads::StatusMessage))
                    .col(integer(TrackedDownloads::RetryCount).default(0))
                    .col(boolean(TrackedDownloads::FallbackTriggered).default(false))
                    .col(timestamp_with_time_zone(TrackedDownloads::GrabbedAt))
                    .col(timestamp_with_time_zone_null(TrackedDownloads::ImportedAt))
                    .col(timestamp_with_time_zone(TrackedDownloads::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_tracked_downloads_client_id")
                    .table(TrackedDownloads::Table)
                    .col(TrackedDownloads::ClientId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_tracked_downloads_external_id")
                    .table(TrackedDownloads::Table)
                    .col(TrackedDownloads::ExternalId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_tracked_downloads_media_item_id")
                    .table(TrackedDownloads::Table)
                    .col(TrackedDownloads::MediaItemId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_tracked_downloads_version_target_id")
                    .table(TrackedDownloads::Table)
                    .col(TrackedDownloads::VersionTargetId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_tracked_downloads_state")
                    .table(TrackedDownloads::Table)
                    .col(TrackedDownloads::State)
                    .to_owned(),
            )
            .await?;

        // 2. Activity History
        manager
            .create_table(
                Table::create()
                    .table(ActivityHistory::Table)
                    .if_not_exists()
                    .col(string(ActivityHistory::Id).primary_key())
                    .col(string(ActivityHistory::EventType))
                    .col(string_null(ActivityHistory::MediaItemId))
                    .col(string_null(ActivityHistory::VersionTargetId))
                    .col(string_null(ActivityHistory::EpisodeId))
                    .col(string_null(ActivityHistory::TrackedDownloadId))
                    .col(string(ActivityHistory::SourceTitle))
                    .col(string_null(ActivityHistory::Quality))
                    .col(integer_null(ActivityHistory::CustomFormatScore))
                    .col(string_null(ActivityHistory::Protocol))
                    .col(string_null(ActivityHistory::IndexerName))
                    .col(string_null(ActivityHistory::DownloadClientName))
                    .col(text(ActivityHistory::DetailsJson).default("{}"))
                    .col(timestamp_with_time_zone(ActivityHistory::CreatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_activity_history_event_type")
                    .table(ActivityHistory::Table)
                    .col(ActivityHistory::EventType)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_activity_history_media_item_id")
                    .table(ActivityHistory::Table)
                    .col(ActivityHistory::MediaItemId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_activity_history_created_at")
                    .table(ActivityHistory::Table)
                    .col(ActivityHistory::CreatedAt)
                    .to_owned(),
            )
            .await?;

        // 3. Indexer seeding & RSS high-water columns (one ALTER TABLE per column for SQLite)
        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(ColumnDef::new(Indexers::SeedRatioLimit).double().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(ColumnDef::new(Indexers::SeedTimeLimitMins).integer().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(ColumnDef::new(Indexers::LastRssGuid).string().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(
                        ColumnDef::new(Indexers::LastRssPubDate)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        // 4. Download client optional seed relocation path
        manager
            .alter_table(
                Table::alter()
                    .table(DownloadClients::Table)
                    .add_column(
                        ColumnDef::new(DownloadClients::SeedRelocatePath)
                            .string()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ActivityHistory::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(TrackedDownloads::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum TrackedDownloads {
    Table,
    Id,
    ClientId,
    ExternalId,
    Protocol,
    Category,
    ReleaseTitle,
    IndexerId,
    IndexerName,
    MediaItemId,
    VersionTargetId,
    EpisodeIdsJson,
    Quality,
    CustomFormatScore,
    SizeBytes,
    State,
    StatusMessage,
    RetryCount,
    FallbackTriggered,
    GrabbedAt,
    ImportedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum ActivityHistory {
    Table,
    Id,
    EventType,
    MediaItemId,
    VersionTargetId,
    EpisodeId,
    TrackedDownloadId,
    SourceTitle,
    Quality,
    CustomFormatScore,
    Protocol,
    IndexerName,
    DownloadClientName,
    DetailsJson,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Indexers {
    Table,
    SeedRatioLimit,
    SeedTimeLimitMins,
    LastRssGuid,
    LastRssPubDate,
}

#[derive(DeriveIden)]
enum DownloadClients {
    Table,
    SeedRelocatePath,
}
