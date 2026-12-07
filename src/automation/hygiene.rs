use std::collections::HashSet;
use std::path::Path;

use crate::{automation::config::AutomationConfig, library::parser::is_video_file};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HygieneVerdict {
    Clean,
    PackedArchiveOnly,
    Blocked {
        reason: String,
        offending_file: String,
    },
}

/// Inspect a list of relative or absolute file paths (from a torrent client's file-list API
/// or discovered on disk before import) against malware/blocked-extension and archive rules.
pub fn inspect_file_paths(paths: &[&str], cfg: &AutomationConfig) -> HygieneVerdict {
    if paths.is_empty() {
        // Magnet metadata not loaded yet — treat as clean and let caller retry next tick.
        return HygieneVerdict::Clean;
    }

    let blocked_exts: HashSet<String> = cfg
        .blocked_extensions
        .iter()
        .map(|e| {
            let clean = e.trim().to_ascii_lowercase();
            if clean.starts_with('.') {
                clean
            } else {
                format!(".{clean}")
            }
        })
        .filter(|e| e.len() > 1)
        .collect();

    let mut video_count = 0usize;
    let mut archive_count = 0usize;

    for raw in paths {
        let p = Path::new(raw);
        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            let dot_ext = format!(".{}", ext.to_ascii_lowercase());
            if blocked_exts.contains(&dot_ext) {
                return HygieneVerdict::Blocked {
                    reason: format!("blocked_file_extension:{dot_ext}"),
                    offending_file: (*raw).to_string(),
                };
            }
            if is_archive_extension(&dot_ext) {
                archive_count += 1;
            }
        }

        if is_video_file(p) && !is_in_extra_subdir(p) {
            video_count += 1;
        }
    }

    if video_count == 0 && archive_count > 0 {
        return HygieneVerdict::PackedArchiveOnly;
    }

    if video_count == 0 && archive_count == 0 && cfg.block_no_video_torrents {
        return HygieneVerdict::Blocked {
            reason: "no_video_files".to_string(),
            offending_file: paths[0].to_string(),
        };
    }

    HygieneVerdict::Clean
}

fn is_in_extra_subdir(p: &Path) -> bool {
    p.parent().is_some_and(|parent| {
        parent.components().any(|c| {
            c.as_os_str()
                .to_str()
                .map(|s| s.to_ascii_lowercase())
                .is_some_and(|s| {
                    matches!(s.as_str(), "sample" | "samples" | "extras" | "featurettes")
                })
        })
    })
}

pub fn is_archive_extension(dot_ext: &str) -> bool {
    if matches!(dot_ext, ".rar" | ".zip" | ".7z" | ".tar" | ".iso" | ".001") {
        return true;
    }
    // Split RAR volumes: .r00 .. .r99 and .s00 .. .s99
    if let Some(rest) = dot_ext
        .strip_prefix(".r")
        .or_else(|| dot_ext.strip_prefix(".s"))
        && rest.len() == 2
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_lnk_and_exe_malware() {
        let cfg = AutomationConfig::default();
        let verdict = inspect_file_paths(&["Movie.2026.1080p.mkv.lnk"], &cfg);
        assert_eq!(
            verdict,
            HygieneVerdict::Blocked {
                reason: "blocked_file_extension:.lnk".to_string(),
                offending_file: "Movie.2026.1080p.mkv.lnk".to_string(),
            }
        );

        let verdict2 = inspect_file_paths(&["Movie.2026/Movie.mkv", "Movie.2026/Codec.EXE"], &cfg);
        assert_eq!(
            verdict2,
            HygieneVerdict::Blocked {
                reason: "blocked_file_extension:.exe".to_string(),
                offending_file: "Movie.2026/Codec.EXE".to_string(),
            }
        );
    }

    #[test]
    fn allows_scene_rar_archives_without_blocking() {
        let cfg = AutomationConfig::default();
        let verdict = inspect_file_paths(
            &["Show.S01E01/show.s01e01.rar", "Show.S01E01/show.s01e01.r00", "Show.S01E01/show.nfo"],
            &cfg,
        );
        assert_eq!(verdict, HygieneVerdict::PackedArchiveOnly);
    }

    #[test]
    fn blocks_no_video_torrents_when_enabled() {
        let cfg = AutomationConfig::default();
        let verdict = inspect_file_paths(&["Readme.txt", "Poster.jpg"], &cfg);
        assert_eq!(
            verdict,
            HygieneVerdict::Blocked {
                reason: "no_video_files".to_string(),
                offending_file: "Readme.txt".to_string(),
            }
        );
    }

    #[test]
    fn empty_file_list_stays_clean_for_unloaded_magnet() {
        let cfg = AutomationConfig::default();
        assert_eq!(inspect_file_paths(&[], &cfg), HygieneVerdict::Clean);
    }
}
