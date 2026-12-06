use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // One ALTER TABLE per column for SQLite + PostgreSQL compatibility.
        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(ColumnDef::new(Indexers::DownloadClientId).string().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(
                        ColumnDef::new(Indexers::ApiPath)
                            .string()
                            .not_null()
                            .default("/api"),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(ColumnDef::new(Indexers::AdditionalParams).string().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(ColumnDef::new(Indexers::RetentionDays).integer().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(
                        ColumnDef::new(Indexers::AllowInsecureTls)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Indexers {
    Table,
    DownloadClientId,
    ApiPath,
    AdditionalParams,
    RetentionDays,
    AllowInsecureTls,
}
