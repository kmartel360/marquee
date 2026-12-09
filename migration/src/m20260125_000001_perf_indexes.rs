use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_version_targets_media_item_id")
                    .table(VersionTargets::Table)
                    .col(VersionTargets::MediaItemId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_version_targets_library_id")
                    .table(VersionTargets::Table)
                    .col(VersionTargets::LibraryId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_media_files_episode_id")
                    .table(MediaFiles::Table)
                    .col(MediaFiles::EpisodeId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_episodes_air_date")
                    .table(Episodes::Table)
                    .col(Episodes::AirDate)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_media_items_sort_title")
                    .table(MediaItems::Table)
                    .col(MediaItems::SortTitle)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_media_items_tvdb_id")
                    .table(MediaItems::Table)
                    .col(MediaItems::TvdbId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_media_items_imdb_id")
                    .table(MediaItems::Table)
                    .col(MediaItems::ImdbId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for (name, table) in [
            ("idx_media_items_imdb_id", Alias::new("media_items")),
            ("idx_media_items_tvdb_id", Alias::new("media_items")),
            ("idx_media_items_sort_title", Alias::new("media_items")),
            ("idx_episodes_air_date", Alias::new("episodes")),
            ("idx_media_files_episode_id", Alias::new("media_files")),
            ("idx_version_targets_library_id", Alias::new("version_targets")),
            ("idx_version_targets_media_item_id", Alias::new("version_targets")),
        ] {
            manager
                .drop_index(
                    Index::drop()
                        .if_exists()
                        .name(name)
                        .table(table)
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }
}

#[derive(DeriveIden)]
enum VersionTargets {
    Table,
    MediaItemId,
    LibraryId,
}

#[derive(DeriveIden)]
enum MediaFiles {
    Table,
    EpisodeId,
}

#[derive(DeriveIden)]
enum Episodes {
    Table,
    AirDate,
}

#[derive(DeriveIden)]
enum MediaItems {
    Table,
    SortTitle,
    TvdbId,
    ImdbId,
}
