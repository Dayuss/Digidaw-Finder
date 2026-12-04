//! Info folder: jumlah item (murah) dan ukuran total (rekursif, bisa dibatalkan). Juga file
//! terbaru untuk layar Home.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ignore::WalkBuilder;
use rayon::prelude::*;

use crate::cancel::CancelToken;

/// Jumlah item langsung (tanpa yang tersembunyi), seperti Finder.
pub fn count_items(dir: &Path) -> std::io::Result<usize> {
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .count())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderSize {
    pub bytes: u64,
    pub files: u64,
}

/// Ukuran total folder (termasuk item tersembunyi; symlink tidak diikuti).
/// `None` jika dibatalkan.
pub fn folder_size(dir: &Path, cancel: &CancelToken) -> Option<FolderSize> {
    let entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    let parts: Vec<Option<FolderSize>> = entries
        .par_iter()
        .map(|e| {
            if cancel.is_cancelled() {
                return None;
            }
            let meta = e.path().symlink_metadata().ok()?;
            if meta.is_dir() {
                folder_size(&e.path(), cancel)
            } else {
                Some(FolderSize {
                    bytes: meta.len(),
                    files: 1,
                })
            }
        })
        .collect();
    if cancel.is_cancelled() {
        return None;
    }
    Some(
        parts
            .into_iter()
            .flatten()
            .fold(FolderSize::default(), |a, b| FolderSize {
                bytes: a.bytes + b.bytes,
                files: a.files + b.files,
            }),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFile {
    pub path: PathBuf,
    pub modified: SystemTime,
}

/// File yang diubah sejak `since` di bawah `roots` (kedalaman ≤ `depth`), terbaru dulu.
pub fn recent_files(
    roots: &[PathBuf],
    since: SystemTime,
    depth: usize,
    limit: usize,
    cancel: &CancelToken,
) -> Vec<RecentFile> {
    let mut out = Vec::new();
    for root in roots {
        let walk = WalkBuilder::new(root)
            .hidden(true)
            .git_ignore(true)
            .require_git(false)
            .max_depth(Some(depth))
            .build();
        for entry in walk.flatten() {
            if cancel.is_cancelled() {
                return Vec::new();
            }
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            if let Ok(modified) = entry
                .metadata()
                .and_then(|m| m.modified().map_err(Into::into))
                && modified >= since
            {
                out.push(RecentFile {
                    path: entry.into_path(),
                    modified,
                });
            }
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.modified));
    out.dedup_by(|a, b| a.path == b.path);
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    #[test]
    fn counts_and_sizes() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::write(p.join("a"), vec![0u8; 100]).unwrap();
        fs::write(p.join(".hidden"), vec![0u8; 10]).unwrap();
        fs::create_dir_all(p.join("sub/deep")).unwrap();
        fs::write(p.join("sub/deep/b"), vec![0u8; 1000]).unwrap();
        assert_eq!(count_items(p).unwrap(), 2);
        assert_eq!(
            folder_size(p, &CancelToken::new()),
            Some(FolderSize {
                bytes: 1110,
                files: 3
            })
        );
        let c = CancelToken::new();
        c.cancel();
        assert_eq!(folder_size(p, &c), None);
    }

    #[test]
    fn recent_files_sorted_and_filtered() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::write(p.join("old.txt"), "x").unwrap();
        let since = SystemTime::now();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(p.join("new1.txt"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::create_dir(p.join("d")).unwrap();
        fs::write(p.join("d/new2.txt"), "x").unwrap();
        let r = recent_files(&[p.to_path_buf()], since, 3, 10, &CancelToken::new());
        let names: Vec<_> = r
            .iter()
            .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["new2.txt", "new1.txt"]);
    }
}
