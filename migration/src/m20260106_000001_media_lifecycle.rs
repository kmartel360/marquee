use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. libraries defaults (one ALTER TABLE ADD COLUMN per call for SQLite compatibility)
        for col in [
            ColumnDef::new(Libraries::DefaultQualityProfileId)
                .string_len(36)
                .null()
                .to_owned(),
            ColumnDef::new(Libraries::DefaultMonitorPreset)
                .string_len(32)
                .not_null()
                .default("all")
                .to_owned(),
            ColumnDef::new(Libraries::DefaultMinimumAvailability)
                .string_len(32)
                .not_null()
                .default("released")
                .to_owned(),
            ColumnDef::new(Libraries::DefaultUseSeasonFolders)
                .boolean()
                .not_null()
                .default(true)
                .to_owned(),
        ] {
            manager
                .alter_table(
                    Table::alter()
                        .table(Libraries::Table)
                        .add_column(col)
                        .to_owned(),
                )
                .await?;
        }

        // 2. media_items lifecycle fields
        for col in [
            ColumnDef::new(MediaItems::InCinemasDate)
                .string_len(32)
                .null()
                .to_owned(),
            ColumnDef::new(MediaItems::DigitalReleaseDate)
                .string_len(32)
                .null()
                .to_owned(),
            ColumnDef::new(MediaItems::PhysicalReleaseDate)
                .string_len(32)
                .null()
                .to_owned(),
            ColumnDef::new(MediaItems::MinimumAvailability)
                .string_len(32)
                .not_null()
                .default("released")
                .to_owned(),
            ColumnDef::new(MediaItems::CollectionTmdbId)
                .integer()
                .null()
                .to_owned(),
            ColumnDef::new(MediaItems::CollectionName)
                .string_len(255)
                .null()
                .to_owned(),
            ColumnDef::new(MediaItems::SeriesType)
                .string_len(32)
                .not_null()
                .default("standard")
                .to_owned(),
            ColumnDef::new(MediaItems::UseSeasonFolders)
                .boolean()
                .not_null()
                .default(true)
                .to_owned(),
            ColumnDef::new(MediaItems::TagsJson)
                .text()
                .not_null()
                .default("[]")
                .to_owned(),
            ColumnDef::new(MediaItems::LastMetadataSyncAt)
                .timestamp_with_time_zone()
                .null()
                .to_owned(),
        ] {
            manager
                .alter_table(
                    Table::alter()
                        .table(MediaItems::Table)
                        .add_column(col)
                        .to_owned(),
                )
                .await?;
        }

        // 3. version_targets per-target overrides
        for col in [
            ColumnDef::new(VersionTargets::MinimumAvailability)
                .string_len(32)
                .null()
                .to_owned(),
            ColumnDef::new(VersionTargets::TagsJson)
                .text()
                .not_null()
                .default("[]")
                .to_owned(),
        ] {
            manager
                .alter_table(
                    Table::alter()
                        .table(VersionTargets::Table)
                        .add_column(col)
                        .to_owned(),
                )
                .await?;
        }

        // 4. media_files quality/edition tracking
        for col in [
            ColumnDef::new(MediaFiles::QualityTier)
                .string_len(64)
                .null()
                .to_owned(),
            ColumnDef::new(MediaFiles::CustomFormatScore)
                .integer()
                .null()
                .to_owned(),
            ColumnDef::new(MediaFiles::Edition)
                .string_len(128)
                .null()
                .to_owned(),
            ColumnDef::new(MediaFiles::OriginalFilename)
                .string_len(512)
                .null()
                .to_owned(),
            ColumnDef::new(MediaFiles::MediaInfoJson)
                .text()
                .null()
                .to_owned(),
        ] {
            manager
                .alter_table(
                    Table::alter()
                        .table(MediaFiles::Table)
                        .add_column(col)
                        .to_owned(),
                )
                .await?;
        }

        // 5. version_target_episodes (per-version-target episode monitoring)
        manager
            .create_table(
                Table::create()
                    .table(VersionTargetEpisodes::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(VersionTargetEpisodes::VersionTargetId)
                            .string_len(36)
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(VersionTargetEpisodes::EpisodeId)
                            .string_len(36)
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(VersionTargetEpisodes::Monitored)
                            .boolean()
                            .not_null()
                            .default(true),
                    )
                    .primary_key(
                        Index::create()
                            .col(VersionTargetEpisodes::VersionTargetId)
                            .col(VersionTargetEpisodes::EpisodeId),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_vte_version_target")
                            .from(
                                VersionTargetEpisodes::Table,
                                VersionTargetEpisodes::VersionTargetId,
                            )
                            .to(VersionTargets::Table, VersionTargets::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_vte_episode")
                            .from(
                                VersionTargetEpisodes::Table,
                                VersionTargetEpisodes::EpisodeId,
                            )
                            .to(Episodes::Table, Episodes::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // 6. import_exclusions
        manager
            .create_table(
                Table::create()
                    .table(ImportExclusions::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ImportExclusions::Id)
                            .string_len(36)
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(ImportExclusions::MediaType)
                            .string_len(32)
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ImportExclusions::TmdbId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ImportExclusions::Title)
                            .string_len(255)
                            .not_null(),
                    )
                    .col(ColumnDef::new(ImportExclusions::Year).integer().null())
                    .col(
                        ColumnDef::new(ImportExclusions::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .unique()
                    .name("idx_import_exclusions_type_tmdb")
                    .table(ImportExclusions::Table)
                    .col(ImportExclusions::MediaType)
                    .col(ImportExclusions::TmdbId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            Alias::new("import_exclusions"),
            Alias::new("version_target_episodes"),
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
    DefaultQualityProfileId,
    DefaultMonitorPreset,
    DefaultMinimumAvailability,
    DefaultUseSeasonFolders,
}

#[derive(DeriveIden)]
enum MediaItems {
    Table,
    InCinemasDate,
    DigitalReleaseDate,
    PhysicalReleaseDate,
    MinimumAvailability,
    CollectionTmdbId,
    CollectionName,
    SeriesType,
    UseSeasonFolders,
    TagsJson,
    LastMetadataSyncAt,
}

#[derive(DeriveIden)]
enum VersionTargets {
    Table,
    Id,
    MinimumAvailability,
    TagsJson,
}

#[derive(DeriveIden)]
enum Episodes {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum MediaFiles {
    Table,
    QualityTier,
    CustomFormatScore,
    Edition,
    OriginalFilename,
    MediaInfoJson,
}

#[derive(DeriveIden)]
enum VersionTargetEpisodes {
    Table,
    VersionTargetId,
    EpisodeId,
    Monitored,
}

#[derive(DeriveIden)]
enum ImportExclusions {
    Table,
    Id,
    MediaType,
    TmdbId,
    Title,
    Year,
    CreatedAt,
}
