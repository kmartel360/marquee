use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Quality Profiles
        manager
            .create_table(
                Table::create()
                    .table(QualityProfiles::Table)
                    .if_not_exists()
                    .col(string(QualityProfiles::Id).primary_key())
                    .col(string_uniq(QualityProfiles::Name))
                    .col(string(QualityProfiles::MediaType).default("any"))
                    .col(boolean(QualityProfiles::UpgradeAllowed).default(true))
                    .col(string(QualityProfiles::CutoffQuality))
                    .col(integer(QualityProfiles::MinFormatScore).default(0))
                    .col(integer(QualityProfiles::CutoffFormatScore).default(0))
                    .col(integer(QualityProfiles::MinUpgradeIncrement).default(1))
                    .col(text(QualityProfiles::QualitiesJson))
                    .col(text(QualityProfiles::FormatScoresJson).default("{}"))
                    .col(string(QualityProfiles::Source).default("custom"))
                    .col(string_null(QualityProfiles::ExternalId))
                    .col(timestamp_with_time_zone(QualityProfiles::CreatedAt))
                    .col(timestamp_with_time_zone(QualityProfiles::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_quality_profiles_external_id")
                    .table(QualityProfiles::Table)
                    .col(QualityProfiles::ExternalId)
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        // 2. Custom Formats
        manager
            .create_table(
                Table::create()
                    .table(CustomFormats::Table)
                    .if_not_exists()
                    .col(string(CustomFormats::Id).primary_key())
                    .col(string_uniq(CustomFormats::Name))
                    .col(text_null(CustomFormats::Description))
                    .col(boolean(CustomFormats::IncludeWhenRenaming).default(false))
                    .col(text(CustomFormats::ConditionsJson))
                    .col(string(CustomFormats::Source).default("custom"))
                    .col(string_null(CustomFormats::ExternalId))
                    .col(timestamp_with_time_zone(CustomFormats::CreatedAt))
                    .col(timestamp_with_time_zone(CustomFormats::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_custom_formats_external_id")
                    .table(CustomFormats::Table)
                    .col(CustomFormats::ExternalId)
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        // 3. Profile Sync Sources (Profilarr / TRaSH Guides)
        manager
            .create_table(
                Table::create()
                    .table(ProfileSyncSources::Table)
                    .if_not_exists()
                    .col(string(ProfileSyncSources::Id).primary_key())
                    .col(string(ProfileSyncSources::Name))
                    .col(string(ProfileSyncSources::Kind))
                    .col(string(ProfileSyncSources::RepoUrl))
                    .col(string(ProfileSyncSources::Branch).default("main"))
                    .col(string(ProfileSyncSources::MediaType).default("any"))
                    .col(boolean(ProfileSyncSources::Enabled).default(true))
                    .col(timestamp_with_time_zone_null(
                        ProfileSyncSources::LastSyncedAt,
                    ))
                    .col(string_null(ProfileSyncSources::LastStatus))
                    .col(text_null(ProfileSyncSources::LastError))
                    .col(timestamp_with_time_zone(ProfileSyncSources::CreatedAt))
                    .col(timestamp_with_time_zone(ProfileSyncSources::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ProfileSyncSources::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(CustomFormats::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(QualityProfiles::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum QualityProfiles {
    Table,
    Id,
    Name,
    MediaType,
    UpgradeAllowed,
    CutoffQuality,
    MinFormatScore,
    CutoffFormatScore,
    MinUpgradeIncrement,
    QualitiesJson,
    FormatScoresJson,
    Source,
    ExternalId,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum CustomFormats {
    Table,
    Id,
    Name,
    Description,
    IncludeWhenRenaming,
    ConditionsJson,
    Source,
    ExternalId,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum ProfileSyncSources {
    Table,
    Id,
    Name,
    Kind,
    RepoUrl,
    Branch,
    MediaType,
    Enabled,
    LastSyncedAt,
    LastStatus,
    LastError,
    CreatedAt,
    UpdatedAt,
}
