use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Download Clients
        manager
            .create_table(
                Table::create()
                    .table(DownloadClients::Table)
                    .if_not_exists()
                    .col(string(DownloadClients::Id).primary_key())
                    .col(string_uniq(DownloadClients::Name))
                    .col(string(DownloadClients::ClientType))
                    .col(string(DownloadClients::Protocol))
                    .col(string(DownloadClients::BaseUrl))
                    .col(string_null(DownloadClients::Username))
                    .col(text_null(DownloadClients::SecretEnc))
                    .col(string(DownloadClients::CategoryMovies).default("marquee-movies"))
                    .col(string(DownloadClients::CategoryTv).default("marquee-tv"))
                    .col(string(DownloadClients::CategoryAnime).default("marquee-anime"))
                    .col(text(DownloadClients::TagsJson).default("[]"))
                    .col(integer(DownloadClients::Priority).default(1))
                    .col(boolean(DownloadClients::Enabled).default(true))
                    .col(boolean(DownloadClients::RemoveCompleted).default(true))
                    .col(boolean(DownloadClients::RemoveFailed).default(true))
                    .col(boolean(DownloadClients::AddPaused).default(false))
                    .col(boolean(DownloadClients::IgnoreTlsErrors).default(false))
                    .col(text_null(DownloadClients::LastError))
                    .col(timestamp_with_time_zone_null(DownloadClients::LastCheckedAt))
                    .col(timestamp_with_time_zone(DownloadClients::CreatedAt))
                    .col(timestamp_with_time_zone(DownloadClients::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        // 2. Remote Path Mappings
        manager
            .create_table(
                Table::create()
                    .table(RemotePathMappings::Table)
                    .if_not_exists()
                    .col(string(RemotePathMappings::Id).primary_key())
                    .col(string(RemotePathMappings::Host))
                    .col(string(RemotePathMappings::RemotePath))
                    .col(string(RemotePathMappings::LocalPath))
                    .col(timestamp_with_time_zone(RemotePathMappings::CreatedAt))
                    .col(timestamp_with_time_zone(RemotePathMappings::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        // 3. Download Blocklist
        manager
            .create_table(
                Table::create()
                    .table(DownloadBlocklist::Table)
                    .if_not_exists()
                    .col(string(DownloadBlocklist::Id).primary_key())
                    .col(string_null(DownloadBlocklist::MediaItemId))
                    .col(string_null(DownloadBlocklist::IndexerName))
                    .col(string(DownloadBlocklist::Protocol))
                    .col(string(DownloadBlocklist::ReleaseTitle))
                    .col(string_null(DownloadBlocklist::DownloadId))
                    .col(string(DownloadBlocklist::Reason))
                    .col(timestamp_with_time_zone(DownloadBlocklist::CreatedAt))
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(DownloadBlocklist::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(RemotePathMappings::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(DownloadClients::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum DownloadClients {
    Table,
    Id,
    Name,
    ClientType,
    Protocol,
    BaseUrl,
    Username,
    SecretEnc,
    CategoryMovies,
    CategoryTv,
    CategoryAnime,
    TagsJson,
    Priority,
    Enabled,
    RemoveCompleted,
    RemoveFailed,
    AddPaused,
    IgnoreTlsErrors,
    LastError,
    LastCheckedAt,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum RemotePathMappings {
    Table,
    Id,
    Host,
    RemotePath,
    LocalPath,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum DownloadBlocklist {
    Table,
    Id,
    MediaItemId,
    IndexerName,
    Protocol,
    ReleaseTitle,
    DownloadId,
    Reason,
    CreatedAt,
}
