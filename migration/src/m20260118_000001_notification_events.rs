use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(NotificationChannels::Table)
                    .add_column(
                        ColumnDef::new(NotificationChannels::OnRename)
                            .boolean()
                            .not_null()
                            .default(true),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(NotificationChannels::Table)
                    .add_column(
                        ColumnDef::new(NotificationChannels::OnDelete)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(NotificationChannels::Table)
                    .add_column(
                        ColumnDef::new(NotificationChannels::OnDownloadFailed)
                            .boolean()
                            .not_null()
                            .default(true),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(NotificationChannels::Table)
                    .drop_column(NotificationChannels::OnDownloadFailed)
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(NotificationChannels::Table)
                    .drop_column(NotificationChannels::OnDelete)
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(NotificationChannels::Table)
                    .drop_column(NotificationChannels::OnRename)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }
}

#[derive(DeriveIden)]
enum NotificationChannels {
    Table,
    OnRename,
    OnDelete,
    OnDownloadFailed,
}
