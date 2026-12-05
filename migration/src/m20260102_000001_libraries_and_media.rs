use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. libraries
        manager
            .create_table(
                Table::create()
                    .table(Libraries::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(Libraries::Id).string_len(36).not_null().primary_key())
                    .col(ColumnDef::new(Libraries::Name).string_len(128).not_null())
                    .col(ColumnDef::new(Libraries::MediaType).string_len(32).not_null())
                    .col(ColumnDef::new(Libraries::DefaultTier).string_len(64).not_null().default("1080p"))
                    .col(ColumnDef::new(Libraries::Enabled).boolean().not_null().default(true))
                    .col(ColumnDef::new(Libraries::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(Libraries::UpdatedAt).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await?;

        // 2. root_folders
        manager
            .create_table(
                Table::create()
                    .table(RootFolders::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(RootFolders::Id).string_len(36).not_null().primary_key())
                    .col(ColumnDef::new(RootFolders::LibraryId).string_len(36).not_null())
                    .col(ColumnDef::new(RootFolders::Path).string_len(512).not_null().unique_key())
                    .col(ColumnDef::new(RootFolders::IsDefault).boolean().not_null().default(false))
                    .col(ColumnDef::new(RootFolders::CreatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_root_folders_library")
                            .from(RootFolders::Table, RootFolders::LibraryId)
                            .to(Libraries::Table, Libraries::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // 3. media_items
        manager
            .create_table(
                Table::create()
                    .table(MediaItems::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(MediaItems::Id).string_len(36).not_null().primary_key())
                    .col(ColumnDef::new(MediaItems::MediaType).string_len(32).not_null())
                    .col(ColumnDef::new(MediaItems::TmdbId).integer().null())
                    .col(ColumnDef::new(MediaItems::TvdbId).integer().null())
                    .col(ColumnDef::new(MediaItems::ImdbId).string_len(32).null())
                    .col(ColumnDef::new(MediaItems::Title).string_len(255).not_null())
                    .col(ColumnDef::new(MediaItems::SortTitle).string_len(255).not_null())
                    .col(ColumnDef::new(MediaItems::Year).integer().null())
                    .col(ColumnDef::new(MediaItems::Overview).text().null())
                    .col(ColumnDef::new(MediaItems::Status).string_len(32).not_null().default("unknown"))
                    .col(ColumnDef::new(MediaItems::PosterUrl).text().null())
                    .col(ColumnDef::new(MediaItems::BackdropUrl).text().null())
                    .col(ColumnDef::new(MediaItems::RuntimeMins).integer().null())
                    .col(ColumnDef::new(MediaItems::Genres).text().null())
                    .col(ColumnDef::new(MediaItems::ContentRating).string_len(32).null())
                    .col(ColumnDef::new(MediaItems::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(MediaItems::UpdatedAt).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_media_items_type_tmdb")
                    .table(MediaItems::Table)
                    .col(MediaItems::MediaType)
                    .col(MediaItems::TmdbId)
                    .to_owned(),
            )
            .await?;

        // 4. seasons
        manager
            .create_table(
                Table::create()
                    .table(Seasons::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(Seasons::Id).string_len(36).not_null().primary_key())
                    .col(ColumnDef::new(Seasons::MediaItemId).string_len(36).not_null())
                    .col(ColumnDef::new(Seasons::SeasonNumber).integer().not_null())
                    .col(ColumnDef::new(Seasons::Name).string_len(255).null())
                    .col(ColumnDef::new(Seasons::Overview).text().null())
                    .col(ColumnDef::new(Seasons::PosterUrl).text().null())
                    .col(ColumnDef::new(Seasons::AirDate).string_len(32).null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_seasons_media_item")
                            .from(Seasons::Table, Seasons::MediaItemId)
                            .to(MediaItems::Table, MediaItems::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // 5. episodes
        manager
            .create_table(
                Table::create()
                    .table(Episodes::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(Episodes::Id).string_len(36).not_null().primary_key())
                    .col(ColumnDef::new(Episodes::MediaItemId).string_len(36).not_null())
                    .col(ColumnDef::new(Episodes::SeasonId).string_len(36).not_null())
                    .col(ColumnDef::new(Episodes::SeasonNumber).integer().not_null())
                    .col(ColumnDef::new(Episodes::EpisodeNumber).integer().not_null())
                    .col(ColumnDef::new(Episodes::AbsoluteNumber).integer().null())
                    .col(ColumnDef::new(Episodes::Title).string_len(255).null())
                    .col(ColumnDef::new(Episodes::Overview).text().null())
                    .col(ColumnDef::new(Episodes::AirDate).string_len(32).null())
                    .col(ColumnDef::new(Episodes::RuntimeMins).integer().null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_episodes_media_item")
                            .from(Episodes::Table, Episodes::MediaItemId)
                            .to(MediaItems::Table, MediaItems::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_episodes_season")
                            .from(Episodes::Table, Episodes::SeasonId)
                            .to(Seasons::Table, Seasons::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // 6. version_targets (first-class Multi-Version support)
        manager
            .create_table(
                Table::create()
                    .table(VersionTargets::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(VersionTargets::Id).string_len(36).not_null().primary_key())
                    .col(ColumnDef::new(VersionTargets::MediaItemId).string_len(36).not_null())
                    .col(ColumnDef::new(VersionTargets::LibraryId).string_len(36).not_null())
                    .col(ColumnDef::new(VersionTargets::RootFolderId).string_len(36).not_null())
                    .col(ColumnDef::new(VersionTargets::Label).string_len(64).not_null())
                    .col(ColumnDef::new(VersionTargets::FolderPath).string_len(512).not_null())
                    .col(ColumnDef::new(VersionTargets::QualityProfileId).string_len(36).null())
                    .col(ColumnDef::new(VersionTargets::Monitored).boolean().not_null().default(true))
                    .col(ColumnDef::new(VersionTargets::MonitorPreset).string_len(32).not_null().default("all"))
                    .col(ColumnDef::new(VersionTargets::Edition).string_len(128).null())
                    .col(ColumnDef::new(VersionTargets::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(VersionTargets::UpdatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_version_targets_media_item")
                            .from(VersionTargets::Table, VersionTargets::MediaItemId)
                            .to(MediaItems::Table, MediaItems::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_version_targets_library")
                            .from(VersionTargets::Table, VersionTargets::LibraryId)
                            .to(Libraries::Table, Libraries::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_version_targets_root_folder")
                            .from(VersionTargets::Table, VersionTargets::RootFolderId)
                            .to(RootFolders::Table, RootFolders::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // 7. media_files
        manager
            .create_table(
                Table::create()
                    .table(MediaFiles::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(MediaFiles::Id).string_len(36).not_null().primary_key())
                    .col(ColumnDef::new(MediaFiles::VersionTargetId).string_len(36).not_null())
                    .col(ColumnDef::new(MediaFiles::EpisodeId).string_len(36).null())
                    .col(ColumnDef::new(MediaFiles::RelativePath).string_len(512).not_null())
                    .col(ColumnDef::new(MediaFiles::SizeBytes).big_integer().not_null().default(0))
                    .col(ColumnDef::new(MediaFiles::Resolution).string_len(32).null())
                    .col(ColumnDef::new(MediaFiles::VideoCodec).string_len(32).null())
                    .col(ColumnDef::new(MediaFiles::HdrFormat).string_len(32).null())
                    .col(ColumnDef::new(MediaFiles::AudioCodec).string_len(32).null())
                    .col(ColumnDef::new(MediaFiles::AudioChannels).string_len(16).null())
                    .col(ColumnDef::new(MediaFiles::ReleaseGroup).string_len(64).null())
                    .col(ColumnDef::new(MediaFiles::QualitySource).string_len(32).null())
                    .col(ColumnDef::new(MediaFiles::DiscoveredAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_media_files_version_target")
                            .from(MediaFiles::Table, MediaFiles::VersionTargetId)
                            .to(VersionTargets::Table, VersionTargets::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_media_files_episode")
                            .from(MediaFiles::Table, MediaFiles::EpisodeId)
                            .to(Episodes::Table, Episodes::Id)
                            .on_delete(ForeignKeyAction::SetNull),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            Alias::new("media_files"),
            Alias::new("version_targets"),
            Alias::new("episodes"),
            Alias::new("seasons"),
            Alias::new("media_items"),
            Alias::new("root_folders"),
            Alias::new("libraries"),
        ] {
            manager
                .drop_table(Table::drop().table(table).if_exists().to_owned())
                .await?;
        }
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Libraries {
    Table,
    Id,
    Name,
    MediaType,
    DefaultTier,
    Enabled,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum RootFolders {
    Table,
    Id,
    LibraryId,
    Path,
    IsDefault,
    CreatedAt,
}

#[derive(DeriveIden)]
enum MediaItems {
    Table,
    Id,
    MediaType,
    TmdbId,
    TvdbId,
    ImdbId,
    Title,
    SortTitle,
    Year,
    Overview,
    Status,
    PosterUrl,
    BackdropUrl,
    RuntimeMins,
    Genres,
    ContentRating,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Seasons {
    Table,
    Id,
    MediaItemId,
    SeasonNumber,
    Name,
    Overview,
    PosterUrl,
    AirDate,
}

#[derive(DeriveIden)]
enum Episodes {
    Table,
    Id,
    MediaItemId,
    SeasonId,
    SeasonNumber,
    EpisodeNumber,
    AbsoluteNumber,
    Title,
    Overview,
    AirDate,
    RuntimeMins,
}

#[derive(DeriveIden)]
enum VersionTargets {
    Table,
    Id,
    MediaItemId,
    LibraryId,
    RootFolderId,
    Label,
    FolderPath,
    QualityProfileId,
    Monitored,
    MonitorPreset,
    Edition,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum MediaFiles {
    Table,
    Id,
    VersionTargetId,
    EpisodeId,
    RelativePath,
    SizeBytes,
    Resolution,
    VideoCodec,
    HdrFormat,
    AudioCodec,
    AudioChannels,
    ReleaseGroup,
    QualitySource,
    DiscoveredAt,
}
