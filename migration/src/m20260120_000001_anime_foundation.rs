use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Anime IDs, episode ordering, and title aliases on media_items
        // (one ALTER TABLE per column for SQLite compatibility)
        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(ColumnDef::new(MediaItems::AnilistId).integer().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(ColumnDef::new(MediaItems::AnidbId).integer().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(ColumnDef::new(MediaItems::MalId).integer().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(
                        ColumnDef::new(MediaItems::EpisodeOrdering)
                            .string()
                            .not_null()
                            .default("tmdb_aired"),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(
                        ColumnDef::new(MediaItems::TmdbEpisodeGroupId)
                            .string()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(MediaItems::Table)
                    .add_column(
                        ColumnDef::new(MediaItems::AliasesJson)
                            .text()
                            .not_null()
                            .default("[]"),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_media_items_anilist_id")
                    .table(MediaItems::Table)
                    .col(MediaItems::AnilistId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_media_items_anidb_id")
                    .table(MediaItems::Table)
                    .col(MediaItems::AnidbId)
                    .to_owned(),
            )
            .await?;

        // 2. Scene / mapped episode numbering on episodes
        manager
            .alter_table(
                Table::alter()
                    .table(Episodes::Table)
                    .add_column(ColumnDef::new(Episodes::SceneSeasonNumber).integer().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Episodes::Table)
                    .add_column(
                        ColumnDef::new(Episodes::SceneEpisodeNumber)
                            .integer()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Episodes::Table)
                    .add_column(
                        ColumnDef::new(Episodes::SceneAbsoluteNumber)
                            .integer()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        // 3. Cached cross-database anime ID mapping table (Fribb anime-lists / TheXEM / manual)
        manager
            .create_table(
                Table::create()
                    .table(AnimeIdMappings::Table)
                    .if_not_exists()
                    .col(string(AnimeIdMappings::Id).primary_key())
                    .col(integer_null(AnimeIdMappings::AnilistId))
                    .col(integer_null(AnimeIdMappings::AnidbId))
                    .col(integer_null(AnimeIdMappings::MalId))
                    .col(integer_null(AnimeIdMappings::TmdbId))
                    .col(integer_null(AnimeIdMappings::TvdbId))
                    .col(string_null(AnimeIdMappings::ImdbId))
                    .col(string(AnimeIdMappings::MediaType).default("tv"))
                    .col(integer_null(AnimeIdMappings::SeasonTmdb))
                    .col(integer_null(AnimeIdMappings::SeasonTvdb))
                    .col(string(AnimeIdMappings::Source).default("fribb"))
                    .col(timestamp_with_time_zone(AnimeIdMappings::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        for (idx_name, col) in [
            ("idx_anime_id_mappings_anilist_id", AnimeIdMappings::AnilistId),
            ("idx_anime_id_mappings_anidb_id", AnimeIdMappings::AnidbId),
            ("idx_anime_id_mappings_mal_id", AnimeIdMappings::MalId),
            ("idx_anime_id_mappings_tmdb_id", AnimeIdMappings::TmdbId),
            ("idx_anime_id_mappings_tvdb_id", AnimeIdMappings::TvdbId),
        ] {
            manager
                .create_index(
                    Index::create()
                        .if_not_exists()
                        .name(idx_name)
                        .table(AnimeIdMappings::Table)
                        .col(col)
                        .to_owned(),
                )
                .await?;
        }

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(AnimeIdMappings::Table).to_owned())
            .await?;

        for col in [
            Episodes::SceneAbsoluteNumber,
            Episodes::SceneEpisodeNumber,
            Episodes::SceneSeasonNumber,
        ] {
            manager
                .alter_table(Table::alter().table(Episodes::Table).drop_column(col).to_owned())
                .await?;
        }

        for col in [
            MediaItems::AliasesJson,
            MediaItems::TmdbEpisodeGroupId,
            MediaItems::EpisodeOrdering,
            MediaItems::MalId,
            MediaItems::AnidbId,
            MediaItems::AnilistId,
        ] {
            manager
                .alter_table(
                    Table::alter()
                        .table(MediaItems::Table)
                        .drop_column(col)
                        .to_owned(),
                )
                .await?;
        }

        Ok(())
    }
}

#[derive(DeriveIden)]
enum MediaItems {
    Table,
    AnilistId,
    AnidbId,
    MalId,
    EpisodeOrdering,
    TmdbEpisodeGroupId,
    AliasesJson,
}

#[derive(DeriveIden)]
enum Episodes {
    Table,
    SceneSeasonNumber,
    SceneEpisodeNumber,
    SceneAbsoluteNumber,
}

#[derive(DeriveIden)]
enum AnimeIdMappings {
    Table,
    Id,
    AnilistId,
    AnidbId,
    MalId,
    TmdbId,
    TvdbId,
    ImdbId,
    MediaType,
    SeasonTmdb,
    SeasonTvdb,
    Source,
    UpdatedAt,
}
