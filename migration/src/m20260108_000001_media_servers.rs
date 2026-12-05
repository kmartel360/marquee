use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(MediaServers::Table)
                    .if_not_exists()
                    .col(string(MediaServers::Id).primary_key())
                    .col(string_uniq(MediaServers::Name))
                    .col(string(MediaServers::ServerType))
                    .col(string(MediaServers::BaseUrl))
                    .col(text_null(MediaServers::ApiTokenEnc))
                    .col(boolean(MediaServers::AllowInsecureTls).default(false))
                    .col(boolean(MediaServers::Enabled).default(true))
                    .col(boolean(MediaServers::NotifyOnImport).default(true))
                    .col(boolean(MediaServers::NotifyOnUpgrade).default(true))
                    .col(text(MediaServers::PathMappingsJson).default("[]"))
                    .col(string_null(MediaServers::ServerName))
                    .col(string_null(MediaServers::ServerVersion))
                    .col(string_null(MediaServers::LastStatus))
                    .col(text_null(MediaServers::LastError))
                    .col(timestamp_with_time_zone_null(MediaServers::LastSyncedAt))
                    .col(timestamp_with_time_zone(MediaServers::CreatedAt))
                    .col(timestamp_with_time_zone(MediaServers::UpdatedAt))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(MediaServers::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum MediaServers {
    Table,
    Id,
    Name,
    ServerType,
    BaseUrl,
    ApiTokenEnc,
    AllowInsecureTls,
    Enabled,
    NotifyOnImport,
    NotifyOnUpgrade,
    PathMappingsJson,
    ServerName,
    ServerVersion,
    LastStatus,
    LastError,
    LastSyncedAt,
    CreatedAt,
    UpdatedAt,
}
