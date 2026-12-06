use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();

        // Deduplicate any pre-existing duplicate rows before adding unique indexes
        // so upgrades on live SQLite or PostgreSQL databases succeed cleanly.
        db.execute_unprepared(
            "DELETE FROM media_files
             WHERE id NOT IN (
                 SELECT MIN(id) FROM media_files GROUP BY version_target_id, relative_path
             )",
        )
        .await?;

        db.execute_unprepared(
            "DELETE FROM episodes
             WHERE id NOT IN (
                 SELECT MIN(id) FROM episodes GROUP BY media_item_id, season_number, episode_number
             )",
        )
        .await?;

        db.execute_unprepared(
            "DELETE FROM seasons
             WHERE id NOT IN (
                 SELECT MIN(id) FROM seasons GROUP BY media_item_id, season_number
             )",
        )
        .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_seasons_item_num_unique")
                    .table(Seasons::Table)
                    .col(Seasons::MediaItemId)
                    .col(Seasons::SeasonNumber)
                    .unique()
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_episodes_item_se_ep_unique")
                    .table(Episodes::Table)
                    .col(Episodes::MediaItemId)
                    .col(Episodes::SeasonNumber)
                    .col(Episodes::EpisodeNumber)
                    .unique()
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_media_files_target_path_unique")
                    .table(MediaFiles::Table)
                    .col(MediaFiles::VersionTargetId)
                    .col(MediaFiles::RelativePath)
                    .unique()
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name("idx_media_files_target_path_unique")
                    .table(MediaFiles::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .drop_index(
                Index::drop()
                    .name("idx_episodes_item_se_ep_unique")
                    .table(Episodes::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .drop_index(
                Index::drop()
                    .name("idx_seasons_item_num_unique")
                    .table(Seasons::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Seasons {
    Table,
    MediaItemId,
    SeasonNumber,
}

#[derive(DeriveIden)]
enum Episodes {
    Table,
    MediaItemId,
    SeasonNumber,
    EpisodeNumber,
}

#[derive(DeriveIden)]
enum MediaFiles {
    Table,
    VersionTargetId,
    RelativePath,
}
