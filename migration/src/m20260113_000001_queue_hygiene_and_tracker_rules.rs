use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Tracked downloads hygiene columns (one ALTER TABLE per column for SQLite compatibility)
        manager
            .alter_table(
                Table::alter()
                    .table(TrackedDownloads::Table)
                    .add_column(
                        ColumnDef::new(TrackedDownloads::FilesChecked)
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
                    .table(TrackedDownloads::Table)
                    .add_column(
                        ColumnDef::new(TrackedDownloads::StalledSince)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        // 2. Indexer private tracker rule columns
        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(
                        ColumnDef::new(Indexers::SeasonPackSeedTimeMins)
                            .integer()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(
                        ColumnDef::new(Indexers::FreeleechMode)
                            .string()
                            .not_null()
                            .default("none"),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Indexers::Table)
                    .add_column(
                        ColumnDef::new(Indexers::SkipStalledStrikes)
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
enum TrackedDownloads {
    Table,
    FilesChecked,
    StalledSince,
}

#[derive(DeriveIden)]
enum Indexers {
    Table,
    SeasonPackSeedTimeMins,
    FreeleechMode,
    SkipStalledStrikes,
}
