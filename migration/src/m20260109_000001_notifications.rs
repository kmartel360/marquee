use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(NotificationChannels::Table)
                    .if_not_exists()
                    .col(string(NotificationChannels::Id).primary_key())
                    .col(string_uniq(NotificationChannels::Name))
                    .col(string(NotificationChannels::ChannelType))
                    .col(boolean(NotificationChannels::Enabled).default(true))
                    .col(boolean(NotificationChannels::AllowInsecureTls).default(false))
                    .col(boolean(NotificationChannels::OnGrab).default(true))
                    .col(boolean(NotificationChannels::OnImport).default(true))
                    .col(boolean(NotificationChannels::OnUpgrade).default(true))
                    .col(boolean(NotificationChannels::OnHealthIssue).default(true))
                    .col(text(NotificationChannels::ConfigJson).default("{}"))
                    .col(text_null(NotificationChannels::SecretConfigEnc))
                    .col(string_null(NotificationChannels::LastStatus))
                    .col(text_null(NotificationChannels::LastError))
                    .col(timestamp_with_time_zone_null(NotificationChannels::LastSentAt))
                    .col(timestamp_with_time_zone(NotificationChannels::CreatedAt))
                    .col(timestamp_with_time_zone(NotificationChannels::UpdatedAt))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(NotificationChannels::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum NotificationChannels {
    Table,
    Id,
    Name,
    ChannelType,
    Enabled,
    AllowInsecureTls,
    OnGrab,
    OnImport,
    OnUpgrade,
    OnHealthIssue,
    ConfigJson,
    SecretConfigEnc,
    LastStatus,
    LastError,
    LastSentAt,
    CreatedAt,
    UpdatedAt,
}
