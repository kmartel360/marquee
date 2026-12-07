use std::path::Path;

use serde::Serialize;

const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "ts", "m2ts", "webm", "flv", "mpg", "mpeg",
];

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ParsedRelease {
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub episodes: Vec<i32>,
    pub absolute_episode: Option<i32>,
    pub resolution: Option<String>,
    pub quality_source: Option<String>,
    pub video_codec: Option<String>,
    pub hdr_format: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<String>,
    pub edition: Option<String>,
    pub release_group: Option<String>,
    pub languages: Vec<String>,
}

pub fn is_video_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if !VIDEO_EXTENSIONS
        .iter()
        .any(|v| v.eq_ignore_ascii_case(ext))
    {
        return false;
    }

    // Ignore sample / trailer files using whole-token matching so titles like
    // "Free Samples (2012).mkv" are not skipped.
    let lower = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let is_sample = lower == "sample"
        || tokens.first() == Some(&"sample")
        || tokens.last() == Some(&"sample");
    let is_trailer = lower.ends_with("-trailer") || lower.contains(".trailer");
    !(is_sample || is_trailer)
}

/// Strip a leading path and trailing media/archive extension if present, without truncating
/// dotted scene release titles like `Movie.2024.2160p.BluRay.REMUX-FraMeSToR`.
fn strip_known_extension(raw_name: &str) -> &str {
    let trimmed = raw_name.trim();
    let basename = trimmed
        .rsplit_once(['/', '\\'])
        .map(|(_, tail)| tail)
        .unwrap_or(trimmed);
    if let Some((head, ext)) = basename.rsplit_once('.')
        && !head.is_empty()
        && (VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(ext))
            || matches!(
                ext.to_ascii_lowercase().as_str(),
                "nzb" | "torrent" | "rar" | "zip" | "srt" | "ass" | "ssa" | "sub" | "idx" | "vtt" | "nfo"
            ))
    {
        return head.trim();
    }
    basename
}

/// Fast, zero-dependency release & media filename parser.
pub fn parse_release_name(raw_name: &str) -> ParsedRelease {
    let stem = strip_known_extension(raw_name);

    let upper = stem.to_ascii_uppercase();

    let resolution = if upper.contains("2160P") || upper.contains("4K") || upper.contains("UHD") {
        Some("2160p".to_string())
    } else if upper.contains("1080P") {
        Some("1080p".to_string())
    } else if upper.contains("720P") {
        Some("720p".to_string())
    } else if upper.contains("480P") || upper.contains("576P") {
        Some("480p".to_string())
    } else {
        None
    };

    let quality_source = if has_token(&upper, "CAM")
        || has_token(&upper, "HDCAM")
        || has_token(&upper, "CAMRIP")
        || has_token(&upper, "WORKPRINT")
    {
        Some("CAM".to_string())
    } else if has_token(&upper, "HDTS")
        || has_token(&upper, "TSRIP")
        || has_token(&upper, "TELESYNC")
        || has_token(&upper, "TELECINE")
        || has_token(&upper, "HDTC")
        || has_token(&upper, "DVDSCR")
        || has_token(&upper, "BDSCR")
        || has_token(&upper, "WEBSCR")
        || has_token(&upper, "SCREENER")
    {
        Some("Telesync".to_string())
    } else if upper.contains("REMUX") {
        Some("REMUX".to_string())
    } else if upper.contains("BLURAY")
        || upper.contains("BLU-RAY")
        || upper.contains("BDRIP")
        || upper.contains("BRRIP")
    {
        Some("BluRay".to_string())
    } else if upper.contains("WEB-DL") || upper.contains("WEBDL") {
        Some("WEB-DL".to_string())
    } else if upper.contains("WEBRIP") || upper.contains("WEB-RIP") {
        Some("WEBRip".to_string())
    } else if upper.contains("HDTV") || has_token(&upper, "PDTV") || has_token(&upper, "TVRIP") {
        Some("HDTV".to_string())
    } else if upper.contains("DVDRIP") || has_token(&upper, "DVD") || has_token(&upper, "SDTV") {
        Some("DVD".to_string())
    } else if has_token(&upper, "WP") {
        Some("CAM".to_string())
    } else if has_token(&upper, "TS") || has_token(&upper, "TC") || has_token(&upper, "SCR") {
        Some("Telesync".to_string())
    } else {
        None
    };

    let video_codec = if upper.contains("AV1") {
        Some("AV1".to_string())
    } else if upper.contains("HEVC")
        || upper.contains("X265")
        || upper.contains("H.265")
        || upper.contains("H265")
    {
        Some("HEVC".to_string())
    } else if upper.contains("X264")
        || upper.contains("H.264")
        || upper.contains("H264")
        || upper.contains("AVC")
    {
        Some("H.264".to_string())
    } else {
        None
    };

    let hdr_format = if upper.contains("HDR10+") || upper.contains("HDR10PLUS") {
        Some("HDR10+".to_string())
    } else if (upper.contains("DOVI") || upper.contains("DOLBY VISION") || has_token(&upper, "DV"))
        && upper.contains("HDR")
    {
        Some("DV HDR10".to_string())
    } else if upper.contains("DOVI") || upper.contains("DOLBY VISION") || has_token(&upper, "DV") {
        Some("DV".to_string())
    } else if upper.contains("HDR10") || has_token(&upper, "HDR") {
        Some("HDR10".to_string())
    } else {
        None
    };

    let audio_codec = if upper.contains("TRUEHD") && upper.contains("ATMOS") {
        Some("TrueHD Atmos".to_string())
    } else if upper.contains("TRUEHD") {
        Some("TrueHD".to_string())
    } else if upper.contains("DTS-HD") || upper.contains("DTSHD") {
        Some("DTS-HD MA".to_string())
    } else if upper.contains("DDP") || upper.contains("DD+") || upper.contains("EAC3") {
        if upper.contains("ATMOS") {
            Some("DDP Atmos".to_string())
        } else {
            Some("DDP".to_string())
        }
    } else if upper.contains("AC3") || has_token(&upper, "DD") {
        Some("AC3".to_string())
    } else if upper.contains("FLAC") {
        Some("FLAC".to_string())
    } else if has_token(&upper, "AAC") {
        Some("AAC".to_string())
    } else if has_token(&upper, "DTS") {
        Some("DTS".to_string())
    } else {
        None
    };

    let audio_channels = if upper.contains("7.1") {
        Some("7.1".to_string())
    } else if upper.contains("5.1") {
        Some("5.1".to_string())
    } else if upper.contains("2.0") {
        Some("2.0".to_string())
    } else {
        None
    };

    let edition = extract_edition(stem);
    let languages = extract_languages(&upper);
    let (season, episodes) = extract_season_episodes(&upper);
    let episode = episodes.first().copied();
    let year = extract_year(stem);
    let release_group = extract_release_group(stem);
    let absolute_episode = if season.is_none() {
        extract_anime_episode(stem)
    } else {
        None
    };
    let title = extract_clean_title(stem, year, season.is_some());

    ParsedRelease {
        title,
        year,
        season,
        episode,
        episodes,
        absolute_episode,
        resolution,
        quality_source,
        video_codec,
        hdr_format,
        audio_codec,
        audio_channels,
        edition,
        release_group,
        languages,
    }
}

pub fn make_sort_title(title: &str) -> String {
    let lower = title.trim().to_ascii_lowercase();
    for prefix in ["the ", "an ", "a "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    lower
}

fn has_token(upper: &str, token: &str) -> bool {
    upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

pub fn extract_languages(upper: &str) -> Vec<String> {
    let mut langs: Vec<String> = Vec::new();
    let mut push_unique = |name: &str| {
        if !langs.iter().any(|l| l.eq_ignore_ascii_case(name)) {
            langs.push(name.to_string());
        }
    };

    if has_token(upper, "MULTI") || has_token(upper, "MULTILINGUAL") {
        push_unique("Multi");
    }
    if upper.contains("DUAL.AUDIO")
        || upper.contains("DUAL AUDIO")
        || upper.contains("DUAL-AUDIO")
        || has_token(upper, "DUALAUDIO")
    {
        push_unique("Dual Audio");
    }

    const TOKEN_MAP: &[(&[&str], &str)] = &[
        (&["ENGLISH", "ENG"], "English"),
        (&["FRENCH", "TRUEFRENCH", "VFF", "VFQ", "VFI", "VF2", "SUBFRENCH", "FRA", "FRE"], "French"),
        (&["GERMAN", "DEUTSCH", "DL", "GER", "DEU"], "German"),
        (&["SPANISH", "ESPANOL", "CASTELLANO", "LATINO", "SPA", "ESP"], "Spanish"),
        (&["ITALIAN", "ITALIANO", "ITA"], "Italian"),
        (&["JAPANESE", "JAP", "JPN"], "Japanese"),
        (&["KOREAN", "KOR"], "Korean"),
        (&["CHINESE", "MANDARIN", "CANTONESE", "CHI", "ZHO"], "Chinese"),
        (&["RUSSIAN", "RUS"], "Russian"),
        (&["PORTUGUESE", "BRAZILIAN", "POR", "PTBR"], "Portuguese"),
        (&["POLISH", "POL", "PLDUB", "LEKTOR"], "Polish"),
        (&["DUTCH", "FLEMISH", "NLD", "DUT"], "Dutch"),
        (&["SWEDISH", "SWE"], "Swedish"),
        (&["NORWEGIAN", "NOR"], "Norwegian"),
        (&["DANISH", "DAN"], "Danish"),
        (&["FINNISH", "FIN"], "Finnish"),
        (&["HINDI", "HIN"], "Hindi"),
        (&["ARABIC", "ARA"], "Arabic"),
        (&["TURKISH", "TUR"], "Turkish"),
        (&["CZECH", "CZE", "CES"], "Czech"),
        (&["HUNGARIAN", "HUN"], "Hungarian"),
        (&["GREEK", "GRE", "ELL"], "Greek"),
        (&["HEBREW", "HEB"], "Hebrew"),
        (&["THAI", "THA"], "Thai"),
        (&["VIETNAMESE", "VIE"], "Vietnamese"),
        (&["UKRAINIAN", "UKR"], "Ukrainian"),
    ];

    for (tokens, label) in TOKEN_MAP {
        // Avoid matching "DL" from "WEB-DL" as German
        if *label == "German" {
            if ["GERMAN", "DEUTSCH", "GER", "DEU"]
                .iter()
                .any(|t| has_token(upper, t))
            {
                push_unique(label);
            }
            continue;
        }
        if tokens.iter().any(|t| has_token(upper, t)) {
            push_unique(label);
        }
    }

    if langs.is_empty() {
        langs.push("English".to_string());
    }

    langs
}

fn extract_edition(stem: &str) -> Option<String> {
    let lower = stem.to_ascii_lowercase();
    if let Some(idx) = lower.find("{edition-") {
        let rest = &stem[idx + 9..];
        if let Some(end) = rest.find('}') {
            let val = rest[..end].trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }

    // Tokenize with apostrophes stripped so "Director's Cut" and "Directors.Cut" normalize identically,
    // and whole-token matching prevents false positives like "Climax" matching "IMAX".
    let normalized = stem.replace(['\'', '’'], "");
    let tokens: Vec<String> = normalized
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let has_seq = |seq: &[&str]| -> bool {
        if seq.is_empty() || tokens.len() < seq.len() {
            return false;
        }
        tokens
            .windows(seq.len())
            .any(|w| w.iter().zip(seq.iter()).all(|(a, b)| a == b))
    };

    const MULTI_WORD_EDITIONS: &[(&[&str], &str)] = &[
        (&["imax", "enhanced"], "IMAX Enhanced"),
        (&["directors", "cut"], "Director's Cut"),
        (&["director", "cut"], "Director's Cut"),
        (&["extended", "cut"], "Extended Cut"),
        (&["extended", "edition"], "Extended Edition"),
        (&["final", "cut"], "Final Cut"),
        (&["ultimate", "cut"], "Ultimate Cut"),
        (&["ultimate", "edition"], "Ultimate Edition"),
        (&["special", "edition"], "Special Edition"),
        (&["collectors", "edition"], "Collector's Edition"),
        (&["anniversary", "edition"], "Anniversary Edition"),
        (&["theatrical", "cut"], "Theatrical"),
        (&["theatrical", "edition"], "Theatrical"),
        (&["open", "matte"], "Open Matte"),
        (&["criterion", "collection"], "Criterion"),
        (&["criterion", "edition"], "Criterion"),
        (&["rogue", "cut"], "Rogue Cut"),
        (&["assembly", "cut"], "Assembly Cut"),
        (&["unrated", "cut"], "Unrated"),
        (&["unrated", "edition"], "Unrated"),
    ];

    for (seq, label) in MULTI_WORD_EDITIONS {
        if has_seq(seq) {
            return Some((*label).to_string());
        }
    }

    const SINGLE_TOKEN_EDITIONS: &[(&str, &str)] = &[
        ("imax", "IMAX"),
        ("extended", "Extended"),
        ("unrated", "Unrated"),
        ("theatrical", "Theatrical"),
        ("uncut", "Uncut"),
        ("remastered", "Remastered"),
        ("redux", "Redux"),
        ("criterion", "Criterion"),
        ("hybrid", "Hybrid"),
    ];

    for (tok, label) in SINGLE_TOKEN_EDITIONS {
        if tokens.iter().any(|t| t == tok) {
            return Some((*label).to_string());
        }
    }

    None
}

fn extract_season_episodes(upper: &str) -> (Option<i32>, Vec<i32>) {
    if let Some((_, s, eps)) = find_sxxexx(upper) {
        return (Some(s), eps);
    }
    if let Some((_, s, e)) = find_nxnn(upper) {
        return (Some(s), vec![e]);
    }
    if let Some((_, s)) = find_season_pack(upper) {
        return (Some(s), Vec::new());
    }
    (None, Vec::new())
}

/// Extract a season number from a parent folder name such as `Season 01`, `S02`, or `Specials`.
pub fn extract_season_from_folder(folder_name: &str) -> Option<i32> {
    let trimmed = folder_name.trim();
    if trimmed.eq_ignore_ascii_case("specials") || trimmed.eq_ignore_ascii_case("special") {
        return Some(0);
    }
    let upper = trimmed.to_ascii_uppercase();
    find_season_pack(&upper).map(|(_, s)| s)
}

/// Extract a bare episode number from a filename inside a season folder when no `SxxExx`
/// marker is present (e.g. `01 - Pilot.mkv`, `Ep 02 - Title.mkv`, `E03.mkv`, `04. Title.mkv`).
pub fn extract_bare_episode_number(raw_name: &str) -> Option<i32> {
    let stem = strip_known_extension(raw_name).trim();
    if stem.is_empty() {
        return None;
    }
    let upper = stem.to_ascii_uppercase();
    let bytes = upper.as_bytes();

    // Form 1: Leading `E01` / `EP01` / `EP 01` / `EPISODE 01`
    for prefix in ["EPISODE", "EP", "E"] {
        if let Some(rest) = upper.strip_prefix(prefix) {
            let trimmed = rest.trim_start_matches([' ', '.', '_', '-']);
            let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
            if (1..=3).contains(&digits.len())
                && let Ok(ep) = digits.parse::<i32>()
                && (0..=999).contains(&ep)
            {
                let after_idx = digits.len();
                if after_idx == trimmed.len()
                    || !trimmed.as_bytes()[after_idx].is_ascii_alphanumeric()
                {
                    return Some(ep);
                }
            }
        }
    }

    // Form 2: Leading 1-3 digit number followed by separator (`01 - Pilot`, `01. Pilot`, `01_Pilot`)
    if bytes[0].is_ascii_digit() {
        let mut j = 0;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if (1..=3).contains(&j)
            && (j == bytes.len() || matches!(bytes[j], b' ' | b'.' | b'_' | b'-'))
            && let Ok(ep) = upper[..j].parse::<i32>()
            && (0..=999).contains(&ep)
        {
            return Some(ep);
        }
    }

    // Form 3: ` - 01` or `OVA 01` / `Part 01`
    if let Some(num) = extract_anime_episode(stem) {
        return Some(num);
    }

    None
}

/// Matches season-only pack markers like `S01`, `S1`, `Season.1`, or `Season 01`
/// (never matching `S01E01`, which `find_sxxexx` handles first).
fn find_season_pack(upper: &str) -> Option<(usize, i32)> {
    let bytes = upper.as_bytes();
    for i in 0..bytes.len() {
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            continue;
        }
        // Form 1: S01 / S1 (1-2 digits, bounded by non-alphanumeric)
        if bytes[i] == b'S' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let len = j - (i + 1);
            if (1..=2).contains(&len)
                && (j == bytes.len() || !bytes[j].is_ascii_alphanumeric())
                && let Ok(s) = upper[i + 1..j].parse::<i32>()
            {
                return Some((i, s));
            }
        }
        // Form 2: SEASON 1 / SEASON.01 / SEASON_1
        if bytes[i..].starts_with(b"SEASON") {
            let mut j = i + 6;
            if j < bytes.len() && matches!(bytes[j], b' ' | b'.' | b'_' | b'-') {
                while j < bytes.len() && matches!(bytes[j], b' ' | b'.' | b'_' | b'-') {
                    j += 1;
                }
                let start_digits = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                let len = j - start_digits;
                if (1..=2).contains(&len)
                    && (j == bytes.len() || !bytes[j].is_ascii_alphanumeric())
                    && let Ok(s) = upper[start_digits..j].parse::<i32>()
                {
                    return Some((i, s));
                }
            }
        }
    }
    None
}

fn find_sxxexx(upper: &str) -> Option<(usize, i32, Vec<i32>)> {
    let bytes = upper.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'S'
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
        {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j < bytes.len()
                && bytes[j] == b'E'
                && j + 1 < bytes.len()
                && bytes[j + 1].is_ascii_digit()
            {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if let (Ok(s), Ok(first_ep)) =
                    (upper[i + 1..j].parse::<i32>(), upper[j + 1..k].parse::<i32>())
                {
                    let mut eps = vec![first_ep];
                    let mut pos = k;
                    // Consume chained multi-episode markers: E01E02, E01-E02, E01.E02, E01-E03
                    while pos < bytes.len() {
                        let is_range = bytes[pos] == b'-';
                        let next_pos = if matches!(bytes[pos], b'-' | b'.' | b'_') {
                            pos + 1
                        } else {
                            pos
                        };
                        if next_pos < bytes.len()
                            && bytes[next_pos] == b'E'
                            && next_pos + 1 < bytes.len()
                            && bytes[next_pos + 1].is_ascii_digit()
                        {
                            let mut m = next_pos + 1;
                            while m < bytes.len() && bytes[m].is_ascii_digit() {
                                m += 1;
                            }
                            if let Ok(next_ep) = upper[next_pos + 1..m].parse::<i32>() {
                                let prev = *eps.last().unwrap_or(&first_ep);
                                if is_range && next_ep > prev && (next_ep - prev) <= 10 {
                                    for ep in (prev + 1)..=next_ep {
                                        if !eps.contains(&ep) {
                                            eps.push(ep);
                                        }
                                    }
                                } else if !eps.contains(&next_ep) {
                                    eps.push(next_ep);
                                }
                                pos = m;
                                continue;
                            }
                        }
                        break;
                    }
                    return Some((i, s, eps));
                }
            }
        }
    }
    None
}

/// Matches `NxNN` / `NNxNN` (including bracketed forms like `[1x21]`, `01x05`).
/// Guards against resolutions (`1920x1080`, `720x480`), aspect ratios (`4x3`, `16x9`),
/// and codec tags (`x264`, `x265`).
fn find_nxnn(upper: &str) -> Option<(usize, i32, i32)> {
    let bytes = upper.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let season_len = j - i;
            if (1..=2).contains(&season_len)
                && j < bytes.len()
                && bytes[j] == b'X'
                && j + 1 < bytes.len()
                && bytes[j + 1].is_ascii_digit()
            {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                let ep_len = k - (j + 1);
                if (2..=3).contains(&ep_len)
                    && (k == bytes.len() || !bytes[k].is_ascii_alphanumeric())
                    && let (Ok(s), Ok(e)) =
                        (upper[i..j].parse::<i32>(), upper[j + 1..k].parse::<i32>())
                {
                    let marker_start = if i > 0 && matches!(bytes[i - 1], b'[' | b'(') {
                        i - 1
                    } else {
                        i
                    };
                    return Some((marker_start, s, e));
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    None
}

fn extract_anime_episode(stem: &str) -> Option<i32> {
    // Matches patterns like `[SubsPlease] Frieren - 01 (1080p)`
    let parts: Vec<&str> = stem.split(" - ").collect();
    if parts.len() >= 2 {
        let after = parts[1].trim();
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty()
            && let Ok(num) = digits.parse::<i32>()
            && (1..=2000).contains(&num)
        {
            return Some(num);
        }
    }
    None
}

fn extract_year(stem: &str) -> Option<i32> {
    let bytes = stem.as_bytes();

    // Pass 1: Prefer parenthesized year `(2024)` (taking the last one in case title has a year).
    let mut paren_year = None;
    for i in 0..bytes.len() {
        if bytes[i] == b'('
            && i + 5 < bytes.len()
            && bytes[i + 5] == b')'
            && bytes[i + 1..i + 5].iter().all(|b| b.is_ascii_digit())
            && let Ok(slice) = std::str::from_utf8(&bytes[i + 1..i + 5])
            && let Ok(y) = slice.parse::<i32>()
            && (1920..=2035).contains(&y)
        {
            paren_year = Some(y);
        }
    }
    if paren_year.is_some() {
        return paren_year;
    }

    // Pass 2: Standalone 4-digit year, excluding resolution tokens like `1920x1080` or `2160p`.
    let mut found = None;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i - start == 4 {
                let prev_is_x = start > 0 && matches!(bytes[start - 1], b'x' | b'X');
                let next_is_res = i < bytes.len()
                    && (matches!(bytes[i], b'p' | b'P' | b'i' | b'I')
                        || (matches!(bytes[i], b'x' | b'X')
                            && i + 1 < bytes.len()
                            && bytes[i + 1].is_ascii_digit()));
                if !prev_is_x
                    && !next_is_res
                    && let Ok(y) = stem[start..i].parse::<i32>()
                    && (1920..=2035).contains(&y)
                {
                    found = Some(y);
                }
            }
        } else {
            i += 1;
        }
    }
    found
}

fn extract_release_group(stem: &str) -> Option<String> {
    // Leading bracketed anime group `[SubsPlease]`
    if let Some(rest) = stem.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let grp = rest[..end].trim();
        if !grp.is_empty() && grp.len() <= 32 {
            return Some(grp.to_string());
        }
    }

    // Trailing `-GROUP`
    let cleaned = stem.trim_end_matches([']', ')']);
    if let Some((_, tail)) = cleaned.rsplit_once('-') {
        let grp = tail.trim();
        if !grp.is_empty()
            && grp.len() <= 24
            && grp.chars().all(|c| c.is_ascii_alphanumeric())
            && !matches!(
                grp.to_ascii_uppercase().as_str(),
                "DL" | "RIP" | "HD" | "MA" | "RAY" | "1080P" | "2160P" | "720P"
            )
        {
            return Some(grp.to_string());
        }
    }
    None
}

fn extract_clean_title(stem: &str, year: Option<i32>, is_tv: bool) -> String {
    let mut working = stem.to_string();

    // Strip leading `[Group]` tag if present
    if working.starts_with('[')
        && let Some(end) = working.find(']')
    {
        working = working[end + 1..].trim().to_string();
    }

    // Truncate at SxxExx if TV
    if is_tv {
        let upper = working.to_ascii_uppercase();
        if let Some(idx) = find_season_marker(&upper) {
            working = working[..idx].to_string();
        }
    }

    // Truncate at `(YYYY)` or `YYYY`
    if let Some(y) = year {
        let y_str = y.to_string();
        if let Some(idx) = working.find(&format!("({y_str})")) {
            working = working[..idx].to_string();
        } else if let Some(idx) = working.find(&y_str)
            && idx > 1
        {
            working = working[..idx].to_string();
        }
    }

    // Truncate at ` - <num>` for anime
    if let Some(idx) = working.find(" - ") {
        let after = working[idx + 3..].trim();
        if after.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            working = working[..idx].to_string();
        }
    }

    // Truncate at first `[` or `{`
    for ch in ['[', '{'] {
        if let Some(idx) = working.find(ch)
            && idx > 1
        {
            working = working[..idx].to_string();
        }
    }

    // Truncate at the first technical quality/codec/source token when present
    // (critical for movies without a year like `Inception.1080p.BluRay.x264-GROUP.mkv`).
    if let Some(idx) = find_first_technical_token(&working)
        && idx > 1
    {
        working = working[..idx].to_string();
    }

    working
        .replace(['.', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(['-', '(', ' '])
        .trim()
        .to_string()
}

fn find_first_technical_token(s: &str) -> Option<usize> {
    const TECH_TOKENS: &[&str] = &[
        "2160P", "1080P", "720P", "480P", "576P", "4K", "UHD", "BLURAY", "BDRIP", "REMUX",
        "WEBDL", "WEBRIP", "HDTV", "DVDRIP", "X264", "X265", "H264", "H265", "HEVC", "AV1",
        "XVID", "HDR10", "DOVI", "ATMOS", "TRUEHD", "PROPER", "REPACK",
    ];
    let upper = s.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphanumeric() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let tok = &upper[start..i];
            if TECH_TOKENS.contains(&tok) {
                return Some(start);
            }
            // Handle hyphenated WEB-DL / WEB-RIP / BLU-RAY
            if (tok == "WEB" || tok == "BLU")
                && i < bytes.len()
                && bytes[i] == b'-'
                && i + 1 < bytes.len()
            {
                let mut end = i + 1;
                while end < bytes.len() && bytes[end].is_ascii_alphanumeric() {
                    end += 1;
                }
                let combined = &upper[start..end];
                if matches!(combined, "WEB-DL" | "WEB-RIP" | "BLU-RAY") {
                    return Some(start);
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

fn find_season_marker(upper: &str) -> Option<usize> {
    if let Some((idx, _, _)) = find_sxxexx(upper) {
        return Some(idx);
    }
    if let Some((idx, _, _)) = find_nxnn(upper) {
        return Some(idx);
    }
    if let Some((idx, _)) = find_season_pack(upper) {
        return Some(idx);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_common_and_scene_editions() {
        assert_eq!(
            parse_release_name("Blade.Runner.1982.Final.Cut.2160p.UHD.BluRay.REMUX-FraMeSToR.mkv")
                .edition
                .as_deref(),
            Some("Final Cut")
        );
        assert_eq!(
            parse_release_name("Kingdom.of.Heaven.2005.Directors.Cut.1080p.BluRay.x264-GROUP.mkv")
                .edition
                .as_deref(),
            Some("Director's Cut")
        );
        assert_eq!(
            parse_release_name("Dune.Part.Two.2024.IMAX.Enhanced.2160p.WEB-DL.mkv")
                .edition
                .as_deref(),
            Some("IMAX Enhanced")
        );
        assert_eq!(
            parse_release_name("Dune.Part.Two.2024.IMAX.2160p.REMUX.mkv")
                .edition
                .as_deref(),
            Some("IMAX")
        );
        assert_eq!(
            parse_release_name("Spider-Man.2002.Open.Matte.1080p.WEB-DL.mkv")
                .edition
                .as_deref(),
            Some("Open Matte")
        );
        assert_eq!(
            parse_release_name("The.Lord.of.the.Rings.2001.Extended.Edition.2160p.mkv")
                .edition
                .as_deref(),
            Some("Extended Edition")
        );
        assert_eq!(
            parse_release_name("Movie (2024) {edition-Custom Super Cut} [Remux-2160p].mkv")
                .edition
                .as_deref(),
            Some("Custom Super Cut")
        );
    }

    #[test]
    fn avoids_substring_edition_false_positives() {
        assert_eq!(
            parse_release_name("Climax.2018.1080p.BluRay.x264-GROUP.mkv").edition,
            None
        );
    }

    #[test]
    fn parses_season_packs_separately_from_single_episodes() {
        let pack_s = parse_release_name("1883.S01.1080p.WEB-DL.DDP5.1.H.264-GROUP");
        assert_eq!(pack_s.season, Some(1));
        assert_eq!(pack_s.episode, None);
        assert_eq!(pack_s.title, "1883");

        let pack_word = parse_release_name("1883.Season.1.Complete.2160p.WEB-DL-GROUP");
        assert_eq!(pack_word.season, Some(1));
        assert_eq!(pack_word.episode, None);
        assert_eq!(pack_word.title, "1883");

        let single_ep = parse_release_name("1883.S01E01.1080p.WEB-DL.DDP5.1.H.264-GROUP");
        assert_eq!(single_ep.season, Some(1));
        assert_eq!(single_ep.episode, Some(1));
        assert_eq!(single_ep.episodes, vec![1]);
        assert_eq!(single_ep.title, "1883");
    }

    #[test]
    fn handles_sample_tokens_resolution_years_and_yearless_titles() {
        assert!(is_video_file(Path::new("Free Samples (2012).mkv")));
        assert!(!is_video_file(Path::new("Inception.2010-sample.mkv")));
        assert!(!is_video_file(Path::new("sample.mkv")));

        let res_year = parse_release_name("Movie (2020) [1920x1080].mkv");
        assert_eq!(res_year.year, Some(2020));
        assert_eq!(res_year.title, "Movie");

        let no_paren_res = parse_release_name("Movie.2020.1920x1080.x264.mkv");
        assert_eq!(no_paren_res.year, Some(2020));

        let yearless = parse_release_name("Inception.1080p.BluRay.x264-GROUP.mkv");
        assert_eq!(yearless.year, None);
        assert_eq!(yearless.title, "Inception");
    }

    #[test]
    fn parses_multi_episodes_and_season_folder_fallbacks() {
        let multi = parse_release_name("Show.S01E01E02.1080p.WEB-DL.mkv");
        assert_eq!(multi.season, Some(1));
        assert_eq!(multi.episode, Some(1));
        assert_eq!(multi.episodes, vec![1, 2]);

        let ranged = parse_release_name("Show.S02E03-E05.720p.mkv");
        assert_eq!(ranged.season, Some(2));
        assert_eq!(ranged.episodes, vec![3, 4, 5]);

        assert_eq!(extract_season_from_folder("Season 01"), Some(1));
        assert_eq!(extract_season_from_folder("Specials"), Some(0));
        assert_eq!(extract_bare_episode_number("01 - Pilot.mkv"), Some(1));
        assert_eq!(extract_bare_episode_number("Ep 04 - Finale.mkv"), Some(4));
    }

    #[test]
    fn parses_multibyte_utf8_titles_without_panicking() {
        // Curly apostrophe ’ (3 UTF-8 bytes) previously panicked in find_season_pack
        // when scanning byte-by-byte with `upper[i..].starts_with("SEASON")`.
        let movie = parse_release_name(
            "Marvel’s.What.If.2024.2160p.WEB-DL.DDP5.1.Atmos.H.265-GROUP.mkv",
        );
        assert_eq!(movie.year, Some(2024));
        assert_eq!(movie.resolution.as_deref(), Some("2160p"));

        let season_pack = parse_release_name(
            "Schitt’s.Creek.Season.01.1080p.BluRay.x264-GROUP",
        );
        assert_eq!(season_pack.season, Some(1));
        assert!(season_pack.episodes.is_empty());

        let intl = parse_release_name(
            "Amélie – Le Fabuleux Destin (2001) 1080p BluRay x265-GRP.mkv",
        );
        assert_eq!(intl.year, Some(2001));
        assert_eq!(intl.resolution.as_deref(), Some("1080p"));

        let cjk = parse_release_name("鬼滅の刃.S01E01.1080p.WEB-DL.mkv");
        assert_eq!(cjk.season, Some(1));
        assert_eq!(cjk.episode, Some(1));
    }
}
