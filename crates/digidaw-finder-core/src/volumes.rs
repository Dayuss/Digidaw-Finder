//! Lokasi: volume terpasang dan iCloud Drive.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Volume {
    pub name: String,
    pub path: PathBuf,
}

/// Volume di `root` (biasanya `/Volumes`). Volume boot muncul sebagai symlink ke `/` dan
/// dilewati karena sudah diwakili Home/Applications.
pub fn list_volumes(root: &Path) -> Vec<Volume> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut v: Vec<_> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| Volume {
            name: e.file_name().to_string_lossy().into_owned(),
            path: e.path(),
        })
        .filter(|v| !v.name.starts_with('.'))
        .collect();
    v.sort();
    v
}

/// Folder iCloud Drive pengguna jika iCloud Drive aktif.
pub fn icloud_drive(home: &Path) -> Option<PathBuf> {
    let p = home.join("Library/Mobile Documents/com~apple~CloudDocs");
    p.is_dir().then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Buat symlink di temp yang mendukungnya; test dilewati (bukan gagal) jika tidak.
    #[allow(unused)]
    fn symlink(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        {
            if std::os::unix::fs::symlink(target, link).is_err() {
                eprintln!("skipped: cannot create symlink");
                return false;
            }
            true
        }
        #[cfg(windows)]
        {
            let ok = if target.is_dir() {
                std::os::windows::fs::symlink_dir(target, link)
            } else {
                std::os::windows::fs::symlink_file(target, link)
            };
            if ok.is_err() {
                eprintln!("skipped: cannot create symlink (need Developer Mode)");
                return false;
            }
            true
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (target, link);
            false
        }
    }

    #[test]
    fn lists_dirs_skips_links_and_hidden() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("Backup")).unwrap();
        fs::create_dir(root.join("Archive")).unwrap();
        fs::create_dir(root.join(".timemachine")).unwrap();
        symlink(Path::new("/"), &root.join("Macintosh HD"));
        let names: Vec<_> = list_volumes(root).into_iter().map(|v| v.name).collect();
        assert_eq!(names, ["Archive", "Backup"]);
        assert!(list_volumes(&root.join("missing")).is_empty());
    }

    #[test]
    fn icloud_detection() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(icloud_drive(tmp.path()).is_none());
        let p = tmp
            .path()
            .join("Library/Mobile Documents/com~apple~CloudDocs");
        fs::create_dir_all(&p).unwrap();
        assert_eq!(icloud_drive(tmp.path()), Some(p));
    }
}
