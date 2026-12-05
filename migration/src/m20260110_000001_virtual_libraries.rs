use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Add original_language to media_items (ISO-639-1 from TMDB, e.g. "en", "es", "ja")
        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(
                        ColumnDef::new(MediaItems::OriginalLanguage)
                            .string_len(16)
                            .null()
                            .to_owned(),
                    )
                    .to_owned(),
            )
            .await?;

        // 2. Create virtual_libraries table
        manager
            .create_table(
                Table::create()
                    .table(VirtualLibraries::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(VirtualLibraries::Id)
                            .string_len(36)
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(VirtualLibraries::Name)
                            .string_len(128)
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(VirtualLibraries::MediaType)
                            .string_len(32)
                            .not_null()
                            .default("any"),
                    )
                    .col(
                        ColumnDef::new(VirtualLibraries::RulesJson)
                            .text()
                            .not_null()
                            .default("{}"),
                    )
                    .col(
                        ColumnDef::new(VirtualLibraries::Enabled)
                            .boolean()
                            .not_null()
                            .default(true),
                    )
                    .col(
                        ColumnDef::new(VirtualLibraries::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(VirtualLibraries::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(VirtualLibraries::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum MediaItems {
    Table,
    OriginalLanguage,
}

#[derive(DeriveIden)]
enum VirtualLibraries {
    Table,
    Id,
    Name,
    MediaType,
    RulesJson,
    Enabled,
    CreatedAt,
    UpdatedAt,
}
