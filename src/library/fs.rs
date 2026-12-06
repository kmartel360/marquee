use std::path::{Component, Path, PathBuf};

use serde::Serialize;

/// Normalize a root folder path: trim whitespace, resolve lexical `.` / `..` segments,
/// and strip trailing slashes while preserving `/` and Windows drive roots like `C:\`.
pub fn normalize_root_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let normalized = normalize_lexical_path(Path::new(trimmed));
    let s = normalized.to_string_lossy().to_string();
    if s == "/" || s == "\\" {
        return s;
    }
    // Preserve Windows drive root like `C:\`
    if s.len() == 3
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.as_bytes()[1] == b':'
        && matches!(s.as_bytes()[2], b'\\' | b'/')
    {
        return s;
    }
    s.trim_end_matches(['/', '\\']).to_string()
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !out.has_root() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

pub async fn inspect_path_async(raw: String) -> PathHealth {
    tokio::task::spawn_blocking(move || inspect_path(&raw))
        .await
        .unwrap_or_else(|_| PathHealth {
            path: String::new(),
            exists: false,
            is_dir: false,
            readable: false,
            writable: false,
            free_bytes: None,
            total_bytes: None,
            device_id: None,
        })
}

pub async fn browse_directory_async(requested: Option<String>) -> BrowseResponse {
    tokio::task::spawn_blocking(move || browse_directory(requested.as_deref()))
        .await
        .unwrap_or_else(|_| browse_directory(None))
}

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
    let requested_trimmed = requested.map(str::trim).filter(|s| !s.is_empty());

    #[cfg(windows)]
    if requested_trimmed.is_none() {
        let mut drives = Vec::new();
        for letter in b'A'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            if Path::new(&root).is_dir() {
                drives.push(FsEntry {
                    name: root.clone(),
                    path: root,
                    is_dir: true,
                });
            }
        }
        return BrowseResponse {
            current_path: String::new(),
            parent_path: None,
            health: PathHealth {
                path: String::new(),
                exists: true,
                is_dir: true,
                readable: true,
                writable: false,
                free_bytes: None,
                total_bytes: None,
                device_id: None,
            },
            directories: drives,
        };
    }

    let raw = requested_trimmed.unwrap_or("/");
    let path = normalize_lexical_path(Path::new(raw));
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

#[cfg(unix)]
fn check_writable(dir: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let Ok(c_path) = CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(c_path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn check_writable(dir: &Path) -> bool {
    // Non-destructive check: inspect metadata readonly flag on non-Unix platforms.
    std::fs::metadata(dir)
        .map(|m| !m.permissions().readonly())
        .unwrap_or(false)
}

#[cfg(unix)]
fn stat_filesystem(
    path: &Path,
    meta: Option<&std::fs::Metadata>,
) -> (Option<u64>, Option<u64>, Option<u64>) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    let dev = meta.map(|m| m.dev());
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (None, None, dev);
    };

    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return (None, None, dev);
    }

    // Use f_frsize (fundamental block size) when non-zero, falling back to f_bsize.
    // Use f_bavail (blocks available to unprivileged users) rather than f_bfree so
    // reported free space matches `df` and reflects what the service can actually write.
    #[allow(clippy::unnecessary_cast)]
    let block_size = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    #[allow(clippy::unnecessary_cast)]
    let free_bytes = (stat.f_bavail as u64).saturating_mul(block_size);
    #[allow(clippy::unnecessary_cast)]
    let total_bytes = (stat.f_blocks as u64).saturating_mul(block_size);

    if total_bytes == 0 {
        return (None, None, dev);
    }

    (Some(free_bytes), Some(total_bytes), dev)
}

#[cfg(windows)]
fn stat_filesystem(
    path: &Path,
    _meta: Option<&std::fs::Metadata>,
) -> (Option<u64>, Option<u64>, Option<u64>) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_bytes_available: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free_bytes: u64 = 0;

    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_bytes_available,
            &mut total_bytes,
            &mut total_free_bytes,
        )
    };
    if ok == 0 || total_bytes == 0 {
        return (None, None, None);
    }

    (Some(free_bytes_available), Some(total_bytes), None)
}

#[cfg(not(any(unix, windows)))]
fn stat_filesystem(
    _path: &Path,
    _meta: Option<&std::fs::Metadata>,
) -> (Option<u64>, Option<u64>, Option<u64>) {
    (None, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_existing_dir_reports_disk_space() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path_str = dir.path().to_string_lossy();
        let health = inspect_path(&path_str);

        assert!(health.exists);
        assert!(health.is_dir);
        assert!(health.readable);
        let free = health.free_bytes.expect("free_bytes should be populated");
        let total = health.total_bytes.expect("total_bytes should be populated");
        assert!(total > 0);
        assert!(free <= total);
    }

    #[test]
    fn inspect_missing_path_reports_no_disk_space() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let missing = dir.path().join("does-not-exist");
        let health = inspect_path(&missing.to_string_lossy());

        assert!(!health.exists);
        assert!(health.free_bytes.is_none());
        assert!(health.total_bytes.is_none());
        assert!(health.device_id.is_none());
    }

    #[test]
    fn normalize_root_path_trims_trailing_slashes_and_dotdot() {
        assert_eq!(normalize_root_path("/media/movies/"), "/media/movies");
        assert_eq!(normalize_root_path("/media/movies///"), "/media/movies");
        assert_eq!(normalize_root_path("/"), "/");
        assert_eq!(normalize_root_path("/media/movies/../tv/"), "/media/tv");
    }
}
