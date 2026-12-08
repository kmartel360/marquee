pub mod anime;
pub mod collections;
pub mod fs;
pub mod importer;
pub mod lifecycle;
pub mod media_management;
pub mod mediainfo;
pub mod naming;
pub mod parser;
pub mod scanner;
pub mod tmdb;
pub mod tvdb;
pub mod tvmaze;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Movies,
    Tv,
    Anime,
    Music,
    Audiobooks,
    Books,
}

impl MediaType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movies => "movies",
            Self::Tv => "tv",
            Self::Anime => "anime",
            Self::Music => "music",
            Self::Audiobooks => "audiobooks",
            Self::Books => "books",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "movies" | "movie" => Some(Self::Movies),
            "tv" | "series" | "shows" => Some(Self::Tv),
            "anime" => Some(Self::Anime),
            "music" => Some(Self::Music),
            "audiobooks" | "audiobook" => Some(Self::Audiobooks),
            "books" | "book" => Some(Self::Books),
            _ => None,
        }
    }

    pub fn is_video(self) -> bool {
        matches!(self, Self::Movies | Self::Tv | Self::Anime)
    }
}
