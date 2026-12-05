use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Indexers::Table)
                    .if_not_exists()
                    .col(string(Indexers::Id).primary_key())
                    .col(string_uniq(Indexers::Name))
                    .col(string(Indexers::Protocol))
                    .col(string(Indexers::BaseUrl))
                    .col(text_null(Indexers::ApiKeyEnc))
                    .col(text(Indexers::CategoriesJson).default("[]"))
                    .col(boolean(Indexers::Enabled).default(true))
                    .col(boolean(Indexers::EnableRss).default(true))
                    .col(boolean(Indexers::EnableInteractiveSearch).default(true))
                    .col(boolean(Indexers::EnableAutomaticSearch).default(true))
                    .col(integer(Indexers::Priority).default(25))
                    .col(integer(Indexers::RateLimitPerMin).default(30))
                    .col(integer(Indexers::MinimumSeeders).default(1))
                    .col(boolean(Indexers::UseProxy).default(false))
                    .col(text(Indexers::TagsJson).default("[]"))
                    .col(big_integer(Indexers::TotalQueries).default(0))
                    .col(big_integer(Indexers::TotalFailures).default(0))
                    .col(integer(Indexers::ConsecutiveFailures).default(0))
                    .col(integer(Indexers::AvgResponseMs).default(0))
                    .col(text_null(Indexers::LastError))
                    .col(timestamp_with_time_zone_null(Indexers::BackoffUntil))
                    .col(timestamp_with_time_zone_null(Indexers::LastCheckedAt))
                    .col(timestamp_with_time_zone(Indexers::CreatedAt))
                    .col(timestamp_with_time_zone(Indexers::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Indexers::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum Indexers {
    Table,
    Id,
    Name,
    Protocol,
    BaseUrl,
    ApiKeyEnc,
    CategoriesJson,
    Enabled,
    EnableRss,
    EnableInteractiveSearch,
    EnableAutomaticSearch,
    Priority,
    RateLimitPerMin,
    MinimumSeeders,
    UseProxy,
    TagsJson,
    TotalQueries,
    TotalFailures,
    ConsecutiveFailures,
    AvgResponseMs,
    LastError,
    BackoffUntil,
    LastCheckedAt,
    CreatedAt,
    UpdatedAt,
}
