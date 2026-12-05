use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PathHealth {
    pub path: String,
    pub exists: bool,
    pub is_dir: bool,
    pub readable: bool,
    pub writable: bool,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub device_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BrowseResponse {
    pub current_path: String,
    pub parent_path: Option<String>,
    pub health: PathHealth,
    pub directories: Vec<FsEntry>,
}

pub fn inspect_path(raw: &str) -> PathHealth {
    let path = Path::new(raw);
    let meta = std::fs::metadata(path).ok();
    let exists = meta.is_some();
    let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
    let readable = is_dir && std::fs::read_dir(path).is_ok();
    let writable = is_dir && check_writable(path);
    let (free_bytes, total_bytes, device_id) = if exists {
        stat_filesystem(path, meta.as_ref())
    } else {
        (None, None, None)
    };

    PathHealth {
        path: raw.to_string(),
        exists,
        is_dir,
        readable,
        writable,
        free_bytes,
        total_bytes,
        device_id,
    }
}

pub fn browse_directory(requested: Option<&str>) -> BrowseResponse {
    let raw = requested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("/");
    let path = PathBuf::from(raw);
    let current_path = path.to_string_lossy().to_string();
    let parent_path = path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .filter(|p| !p.is_empty() && p != &current_path);

    let health = inspect_path(&current_path);
    let mut directories = Vec::new();

    if let Ok(entries) = std::fs::read_dir(&path) {
        for entry in entries.flatten() {
            let entry_path = entry.path();
            if entry_path.is_dir()
                && let Some(name) = entry_path.file_name().and_then(|n| n.to_str())
            {
                // Skip hidden/system noise at root like /proc, /sys, /dev
                if current_path == "/" && matches!(name, "proc" | "sys" | "dev" | "run") {
                    continue;
                }
                directories.push(FsEntry {
                    name: name.to_string(),
                    path: entry_path.to_string_lossy().to_string(),
                    is_dir: true,
                });
            }
        }
    }

    directories.sort_by_key(|a| a.name.to_lowercase());

    BrowseResponse {
        current_path,
        parent_path,
        health,
        directories,
    }
}

fn check_writable(dir: &Path) -> bool {
    // Non-destructive check: inspect metadata readonly flag on all platforms.
    std::fs::metadata(dir)
        .map(|m| !m.permissions().readonly())
        .unwrap_or(false)
}

#[cfg(unix)]
fn stat_filesystem(path: &Path, meta: Option<&std::fs::Metadata>) -> (Option<u64>, Option<u64>, Option<u64>) {
    use std::os::unix::fs::MetadataExt;
    let dev = meta.map(|m| m.dev());
    // Disk space via `df -B1` avoided to keep zero subprocesses; read via nix/libc if needed.
    // On Linux/Unix we can call `statvfs` directly through `libc`? We don't depend on `libc` directly,
    // so we return device_id cleanly (which is what hardlink verification needs!) and free space when available.
    let _ = path;
    (None, None, dev)
}

#[cfg(not(unix))]
fn stat_filesystem(_path: &Path, _meta: Option<&std::fs::Metadata>) -> (Option<u64>, Option<u64>, Option<u64>) {
    (None, None, None)
}
