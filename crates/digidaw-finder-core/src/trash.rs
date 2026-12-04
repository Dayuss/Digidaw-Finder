use std::path::{Path, PathBuf};

use crate::error::{CoreError, IoContext, Result};
use crate::ops::unique_child;
use crate::sys;

/// Tempat penghapusan yang bisa dipulihkan. Implementasi macOS ada di `digidaw-finder-platform`.
pub trait Trash: Send + Sync {
    /// Pindahkan `path` ke Trash dan kembalikan lokasinya di Trash (untuk undo).
    fn trash(&self, path: &Path) -> Result<PathBuf>;
}

/// Trash berbasis folder biasa: item dipindah ke `root` dengan nama unik.
///
/// Dipakai di test, dan sebagai fallback jika Trash sistem tidak tersedia.
#[derive(Debug, Clone)]
pub struct DirTrash {
    root: PathBuf,
}

impl DirTrash {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root).ctx("create trash folder", &root)?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl Trash for DirTrash {
    fn trash(&self, path: &Path) -> Result<PathBuf> {
        let name = path
            .file_name()
            .ok_or_else(|| CoreError::Trash {
                path: path.to_path_buf(),
                reason: "path has no file name".into(),
            })?
            .to_string_lossy()
            .into_owned();
        let keep_ext = !path.is_dir();
        // Ulangi jika nama unik direbut proses lain di antara cek dan rename.
        for _ in 0..8 {
            let dest = unique_child(&self.root, &name, keep_ext);
            match sys::rename_noreplace(path, &dest) {
                Ok(()) => return Ok(dest),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(CoreError::Trash {
                        path: path.to_path_buf(),
                        reason: e.to_string(),
                    });
                }
            }
        }
        Err(CoreError::Trash {
            path: path.to_path_buf(),
            reason: "could not find a free name in trash".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn dir_trash_moves_with_unique_names() {
        let tmp = tempfile::tempdir().unwrap();
        let trash = DirTrash::new(tmp.path().join("Trash")).unwrap();
        let work = tmp.path().join("work");
        fs::create_dir(&work).unwrap();

        fs::write(work.join("a.txt"), b"1").unwrap();
        let first = trash.trash(&work.join("a.txt")).unwrap();
        fs::write(work.join("a.txt"), b"2").unwrap();
        let second = trash.trash(&work.join("a.txt")).unwrap();

        assert!(!work.join("a.txt").exists());
        assert_eq!(first.file_name().unwrap(), "a.txt");
        assert_eq!(second.file_name().unwrap(), "a 2.txt");
        assert_eq!(fs::read(first).unwrap(), b"1");
        assert_eq!(fs::read(second).unwrap(), b"2");
    }

    #[test]
    fn dir_trash_reports_missing_item() {
        let tmp = tempfile::tempdir().unwrap();
        let trash = DirTrash::new(tmp.path().join("Trash")).unwrap();
        assert!(matches!(
            trash.trash(&tmp.path().join("missing")),
            Err(CoreError::Trash { .. })
        ));
    }
}
