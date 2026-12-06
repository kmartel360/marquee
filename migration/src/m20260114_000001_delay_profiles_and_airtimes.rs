use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Delay Profiles
        manager
            .create_table(
                Table::create()
                    .table(DelayProfiles::Table)
                    .if_not_exists()
                    .col(string(DelayProfiles::Id).primary_key())
                    .col(string(DelayProfiles::Name))
                    .col(integer(DelayProfiles::Priority).default(10))
                    .col(boolean(DelayProfiles::Enabled).default(true))
                    .col(boolean(DelayProfiles::IsDefault).default(false))
                    .col(string(DelayProfiles::PreferredProtocol).default("usenet"))
                    .col(integer(DelayProfiles::UsenetDelayMins).default(0))
                    .col(integer(DelayProfiles::TorrentDelayMins).default(0))
                    .col(integer(DelayProfiles::FallbackProtocolDelayMins).default(60))
                    .col(integer(DelayProfiles::MinUsenetAgeMins).default(15))
                    .col(boolean(DelayProfiles::BypassIfHighestQuality).default(true))
                    .col(integer_null(DelayProfiles::BypassIfAboveCfScore))
                    .col(text(DelayProfiles::TagsJson).default("[]"))
                    .col(timestamp_with_time_zone(DelayProfiles::CreatedAt))
                    .col(timestamp_with_time_zone(DelayProfiles::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        // 2. Pending Delayed Grabs
        manager
            .create_table(
                Table::create()
                    .table(PendingDelayedGrabs::Table)
                    .if_not_exists()
                    .col(string(PendingDelayedGrabs::Id).primary_key())
                    .col(string_null(PendingDelayedGrabs::DelayProfileId))
                    .col(string(PendingDelayedGrabs::MediaItemId))
                    .col(string(PendingDelayedGrabs::VersionTargetId))
                    .col(text(PendingDelayedGrabs::EpisodeIdsJson).default("[]"))
                    .col(string_null(PendingDelayedGrabs::IndexerId))
                    .col(string_null(PendingDelayedGrabs::IndexerName))
                    .col(string(PendingDelayedGrabs::Protocol))
                    .col(string(PendingDelayedGrabs::ReleaseTitle))
                    .col(text(PendingDelayedGrabs::DownloadUrlEnc))
                    .col(string_null(PendingDelayedGrabs::Quality))
                    .col(integer_null(PendingDelayedGrabs::CustomFormatScore))
                    .col(big_integer_null(PendingDelayedGrabs::SizeBytes))
                    .col(string(PendingDelayedGrabs::Reason))
                    .col(timestamp_with_time_zone(PendingDelayedGrabs::PublishedAt))
                    .col(timestamp_with_time_zone(PendingDelayedGrabs::GrabAfterAt))
                    .col(string(PendingDelayedGrabs::State).default("pending"))
                    .col(timestamp_with_time_zone(PendingDelayedGrabs::CreatedAt))
                    .col(timestamp_with_time_zone(PendingDelayedGrabs::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_pending_delayed_grabs_media_item_id")
                    .table(PendingDelayedGrabs::Table)
                    .col(PendingDelayedGrabs::MediaItemId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_pending_delayed_grabs_version_target_id")
                    .table(PendingDelayedGrabs::Table)
                    .col(PendingDelayedGrabs::VersionTargetId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_pending_delayed_grabs_grab_after_at")
                    .table(PendingDelayedGrabs::Table)
                    .col(PendingDelayedGrabs::GrabAfterAt)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_pending_delayed_grabs_state")
                    .table(PendingDelayedGrabs::Table)
                    .col(PendingDelayedGrabs::State)
                    .to_owned(),
            )
            .await?;

        // 3. TVMaze broadcast/streaming metadata on media_items (one ALTER TABLE per column for SQLite)
        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(ColumnDef::new(MediaItems::BroadcastType).string().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(ColumnDef::new(MediaItems::NetworkName).string().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(ColumnDef::new(MediaItems::TvmazeId).big_integer().null())
                    .to_owned(),
            )
            .await?;

        // 4. Exact air_timestamp on episodes (`runtime_mins` already exists from migration #2)
        manager
            .alter_table(
                Table::alter()
                    .table(Episodes::Table)
                    .add_column(
                        ColumnDef::new(Episodes::AirTimestamp)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(PendingDelayedGrabs::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(DelayProfiles::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum DelayProfiles {
    Table,
    Id,
    Name,
    Priority,
    Enabled,
    IsDefault,
    PreferredProtocol,
    UsenetDelayMins,
    TorrentDelayMins,
    FallbackProtocolDelayMins,
    MinUsenetAgeMins,
    BypassIfHighestQuality,
    BypassIfAboveCfScore,
    TagsJson,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum PendingDelayedGrabs {
    Table,
    Id,
    DelayProfileId,
    MediaItemId,
    VersionTargetId,
    EpisodeIdsJson,
    IndexerId,
    IndexerName,
    Protocol,
    ReleaseTitle,
    DownloadUrlEnc,
    Quality,
    CustomFormatScore,
    SizeBytes,
    Reason,
    PublishedAt,
    GrabAfterAt,
    State,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum MediaItems {
    Table,
    BroadcastType,
    NetworkName,
    TvmazeId,
}

#[derive(DeriveIden)]
enum Episodes {
    Table,
    AirTimestamp,
}
