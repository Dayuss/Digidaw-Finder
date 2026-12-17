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

// --- Mengosongkan Trash ----------------------------------------------------------------------
//
// Satu-satunya tempat aplikasi menghapus permanen (ADR 0014): hanya isi folder Trash milik
// pengguna, selalu lewat konfirmasi, tidak bisa di-undo.

/// Folder Trash pengguna di macOS.
pub fn user_trash(home: &Path) -> PathBuf {
    home.join(".Trash")
}

/// Hanya folder bernama `.Trash` (Trash pengguna) atau di dalam `.Trashes` (Trash per volume)
/// yang boleh dikosongkan, agar salah path tidak pernah menghapus folder biasa.
pub fn is_trash_dir(path: &Path) -> bool {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    name(path).as_deref() == Some(".Trash")
        || path.parent().and_then(name).as_deref() == Some(".Trashes")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrashStats {
    pub count: usize,
    pub bytes: u64,
}

const KEEP: &str = ".DS_Store";

fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let read = std::fs::read_dir(dir).ctx("read the Trash", dir)?;
    Ok(read
        .flatten()
        .filter(|e| e.file_name() != KEEP)
        .map(|e| e.path())
        .collect())
}

/// Ukuran total tanpa mengikuti symlink.
fn size_of(path: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            if let Ok(read) = std::fs::read_dir(&p) {
                stack.extend(read.flatten().map(|e| e.path()));
            }
        } else {
            total += meta.len();
        }
    }
    total
}

/// Jumlah item teratas dan total ukuran isi Trash.
pub fn trash_stats(dir: &Path) -> Result<TrashStats> {
    if !is_trash_dir(dir) {
        return Err(not_trash(dir));
    }
    let items = entries(dir)?;
    Ok(TrashStats {
        count: items.len(),
        bytes: items.iter().map(|p| size_of(p)).sum(),
    })
}

/// Hasil mengosongkan: yang terhapus dan yang gagal (mis. file terkunci).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Emptied {
    pub count: usize,
    pub bytes: u64,
    pub failed: Vec<String>,
}

/// Hapus permanen semua isi `dir` (harus folder Trash). Item yang gagal dilaporkan, sisanya lanjut.
pub fn empty_trash(dir: &Path) -> Result<Emptied> {
    if !is_trash_dir(dir) {
        return Err(not_trash(dir));
    }
    let mut out = Emptied::default();
    for path in entries(dir)? {
        let bytes = size_of(&path);
        let is_dir = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        let result = if is_dir {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match result {
            Ok(()) => {
                out.count += 1;
                out.bytes += bytes;
            }
            Err(e) => out.failed.push(format!(
                "{}: {e}",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            )),
        }
    }
    Ok(out)
}

fn not_trash(path: &Path) -> CoreError {
    CoreError::Trash {
        path: path.to_path_buf(),
        reason: "not a Trash folder".into(),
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

    #[test]
    fn empty_trash_only_touches_trash_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let ordinary = tmp.path().join("Documents");
        fs::create_dir(&ordinary).unwrap();
        fs::write(ordinary.join("keep.txt"), "x").unwrap();
        assert!(empty_trash(&ordinary).is_err() && trash_stats(&ordinary).is_err());
        assert!(
            ordinary.join("keep.txt").exists(),
            "ordinary folder untouched"
        );

        let trash = user_trash(tmp.path());
        fs::create_dir_all(trash.join("dir/sub")).unwrap();
        fs::write(trash.join("dir/sub/a.bin"), vec![0u8; 100]).unwrap();
        fs::write(trash.join("b.txt"), vec![0u8; 20]).unwrap();
        fs::write(trash.join(".DS_Store"), "meta").unwrap();
        assert_eq!(
            trash_stats(&trash).unwrap(),
            TrashStats {
                count: 2,
                bytes: 120
            }
        );
        let done = empty_trash(&trash).unwrap();
        assert_eq!((done.count, done.bytes, done.failed.len()), (2, 120, 0));
        assert!(
            trash.exists() && trash.join(".DS_Store").exists(),
            "folder itself stays"
        );
        assert_eq!(trash_stats(&trash).unwrap().count, 0);
        // Trash per volume dikenali; folder lain di `.Trashes` induk tidak.
        assert!(is_trash_dir(Path::new("/Volumes/X/.Trashes/501")));
        assert!(!is_trash_dir(Path::new("/Volumes/X")) && !is_trash_dir(Path::new("/")));
    }
}
