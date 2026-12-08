use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ReleaseProfiles::Table)
                    .if_not_exists()
                    .col(string(ReleaseProfiles::Id).primary_key())
                    .col(string(ReleaseProfiles::Name))
                    .col(boolean(ReleaseProfiles::Enabled).default(true))
                    .col(text(ReleaseProfiles::RequiredJson).default("[]"))
                    .col(text(ReleaseProfiles::IgnoredJson).default("[]"))
                    .col(string_null(ReleaseProfiles::IndexerId))
                    .col(text(ReleaseProfiles::TagsJson).default("[]"))
                    .col(timestamp_with_time_zone(ReleaseProfiles::CreatedAt))
                    .col(timestamp_with_time_zone(ReleaseProfiles::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_release_profiles_indexer_id")
                    .table(ReleaseProfiles::Table)
                    .col(ReleaseProfiles::IndexerId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ReleaseProfiles::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum ReleaseProfiles {
    Table,
    Id,
    Name,
    Enabled,
    RequiredJson,
    IgnoredJson,
    IndexerId,
    TagsJson,
    CreatedAt,
    UpdatedAt,
}
