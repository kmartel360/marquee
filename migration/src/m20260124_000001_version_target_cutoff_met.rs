use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(VersionTargets::Table)
                    .add_column(ColumnDef::new(VersionTargets::CutoffMet).boolean().null())
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_version_targets_monitored_cutoff")
                    .table(VersionTargets::Table)
                    .col(VersionTargets::Monitored)
                    .col(VersionTargets::CutoffMet)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .if_exists()
                    .name("idx_version_targets_monitored_cutoff")
                    .table(VersionTargets::Table)
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(VersionTargets::Table)
                    .drop_column(VersionTargets::CutoffMet)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum VersionTargets {
    Table,
    Monitored,
    CutoffMet,
}
