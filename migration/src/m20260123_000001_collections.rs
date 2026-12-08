use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Collections::Table)
                    .if_not_exists()
                    .col(string(Collections::Id).primary_key())
                    .col(integer(Collections::TmdbId).unique_key())
                    .col(string(Collections::Title))
                    .col(text_null(Collections::Overview))
                    .col(text_null(Collections::PosterUrl))
                    .col(text_null(Collections::BackdropUrl))
                    .col(boolean(Collections::Monitored).default(false))
                    .col(string_null(Collections::LibraryId))
                    .col(string_null(Collections::RootFolderId))
                    .col(string_null(Collections::QualityProfileId))
                    .col(string(Collections::MinimumAvailability).default("released"))
                    .col(boolean(Collections::SearchOnAdd).default(false))
                    .col(text(Collections::PartsJson).default("[]"))
                    .col(timestamp_with_time_zone_null(Collections::LastSyncedAt))
                    .col(timestamp_with_time_zone(Collections::CreatedAt))
                    .col(timestamp_with_time_zone(Collections::UpdatedAt))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Collections::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum Collections {
    Table,
    Id,
    TmdbId,
    Title,
    Overview,
    PosterUrl,
    BackdropUrl,
    Monitored,
    LibraryId,
    RootFolderId,
    QualityProfileId,
    MinimumAvailability,
    SearchOnAdd,
    PartsJson,
    LastSyncedAt,
    CreatedAt,
    UpdatedAt,
}
