//! Operasi file. Tidak ada yang pernah menimpa atau menghapus permanen: konflik nama
//! diselesaikan dengan "Keep Both" (`a 2.txt`), penghapusan selalu lewat [`Trash`].

use std::io;
use std::path::{Path, PathBuf};

use crate::error::{CoreError, IoContext, Result};
use crate::sys;
use crate::trash::Trash;
use crate::undo::UndoRecord;

/// Satu perpindahan/penyalinan: `from` → `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Debug)]
pub struct ItemError {
    pub path: PathBuf,
    pub error: CoreError,
}

/// Hasil operasi batch: bagian yang berhasil (bisa di-undo) dan error per item.
#[derive(Debug, Default)]
#[must_use]
pub struct Outcome {
    pub record: Option<UndoRecord>,
    pub errors: Vec<ItemError>,
}

impl Outcome {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub(crate) fn from_parts(
        transfers: Vec<Transfer>,
        errors: Vec<ItemError>,
        make: impl FnOnce(Vec<Transfer>) -> UndoRecord,
    ) -> Self {
        let record = (!transfers.is_empty()).then(|| make(transfers));
        Self { record, errors }
    }
}

/// Validasi nama file/folder baru.
pub fn validate_name(name: &str) -> Result<()> {
    let bad = name.is_empty()
        || name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\0')
        || name.len() > 255;
    if bad {
        Err(CoreError::InvalidName(name.to_owned()))
    } else {
        Ok(())
    }
}

pub(crate) fn exists(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

/// Path bebas di `dir` untuk `name`: `name`, lalu `name 2`, `name 3`, ...
///
/// `keep_extension`: sisipkan nomor sebelum ekstensi (`a 2.txt`). Pakai `false` untuk folder
/// agar `v1.2` menjadi `v1.2 2`.
pub fn unique_child(dir: &Path, name: &str, keep_extension: bool) -> PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = match (keep_extension, name.rfind('.')) {
        (true, Some(i)) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    // "file 2" → mulai dari 3, bukan "file 2 2".
    let (base, start) = match stem.rsplit_once(' ') {
        Some((b, n)) if !b.is_empty() => match n.parse::<u64>() {
            Ok(n) if n >= 2 && !n.to_string().starts_with('0') => (b, n + 1),
            _ => (stem, 2),
        },
        _ => (stem, 2),
    };
    (start..)
        .map(|n| dir.join(format!("{base} {n}{ext}")))
        .find(|p| !exists(p))
        .unwrap_or(first)
}

fn file_name(src: &Path) -> Result<String> {
    src.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| CoreError::InvalidName(src.display().to_string()))
}

fn is_dir_nofollow(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn ensure_not_into_itself(src: &Path, dest_dir: &Path) -> Result<()> {
    if !is_dir_nofollow(src) {
        return Ok(());
    }
    let s = src.canonicalize().ctx("resolve path", src)?;
    let d = dest_dir.canonicalize().ctx("resolve path", dest_dir)?;
    if d.starts_with(&s) {
        Err(CoreError::IntoItself(src.to_path_buf()))
    } else {
        Ok(())
    }
}

/// Salin rekursif. Folder dibuat lalu diisi; izin folder diterapkan di akhir agar folder
/// read-only tetap bisa diisi.
pub(crate) fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let meta = from.symlink_metadata().ctx("read metadata", from)?;
    if meta.is_dir() {
        std::fs::create_dir(to).ctx("create folder", to)?;
        for entry in std::fs::read_dir(from).ctx("read folder", from)? {
            let entry = entry.ctx("read folder", from)?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        std::fs::set_permissions(to, meta.permissions()).ctx("set permissions", to)?;
        Ok(())
    } else {
        sys::copy_noreplace(from, to).ctx("copy", to)
    }
}

/// Pindahkan `from` ke `to` (yang belum ada). Lintas volume: salin lalu Trash sumber.
pub(crate) fn move_path(from: &Path, to: &Path, trash: &dyn Trash) -> Result<()> {
    match sys::rename_noreplace(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => move_across_volumes(from, to, trash),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            Err(CoreError::AlreadyExists(to.to_path_buf()))
        }
        Err(source) => Err(CoreError::Io {
            op: "move",
            path: from.to_path_buf(),
            source,
        }),
    }
}

pub(crate) fn move_across_volumes(from: &Path, to: &Path, trash: &dyn Trash) -> Result<()> {
    if let Err(e) = copy_tree(from, to) {
        // Bersihkan salinan parsial lewat Trash (tidak pernah hapus permanen).
        if exists(to) {
            let _ = trash.trash(to);
        }
        return Err(e);
    }
    trash.trash(from).map(|_| ()).map_err(|e| CoreError::Trash {
        path: from.to_path_buf(),
        reason: format!(
            "copied to {}, but the original could not be removed: {e}",
            to.display()
        ),
    })
}

/// Rename `from` → `to`, termasuk rename yang hanya mengubah huruf besar/kecil di volume
/// case-insensitive.
pub(crate) fn rename_path(from: &Path, to: &Path) -> Result<()> {
    if same_file(from, to) {
        return std::fs::rename(from, to).ctx("rename", from);
    }
    sys::rename_noreplace(from, to).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            CoreError::AlreadyExists(to.to_path_buf())
        } else {
            CoreError::Io {
                op: "rename",
                path: from.to_path_buf(),
                source: e,
            }
        }
    })
}

fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.symlink_metadata(), b.symlink_metadata()) {
        (Ok(ma), Ok(mb)) => ma.dev() == mb.dev() && ma.ino() == mb.ino(),
        _ => false,
    }
}

/// Salin item ke `dest_dir`. Konflik nama → "Keep Both".
pub fn copy_items(srcs: &[PathBuf], dest_dir: &Path, trash: &dyn Trash) -> Outcome {
    let mut done = Vec::new();
    let mut errors = Vec::new();
    for src in srcs {
        let result = (|| {
            let name = file_name(src)?;
            ensure_not_into_itself(src, dest_dir)?;
            let to = unique_child(dest_dir, &name, !is_dir_nofollow(src));
            if let Err(e) = copy_tree(src, &to) {
                if exists(&to) {
                    let _ = trash.trash(&to);
                }
                return Err(e);
            }
            Ok(to)
        })();
        match result {
            Ok(to) => done.push(Transfer {
                from: src.clone(),
                to,
            }),
            Err(error) => errors.push(ItemError {
                path: src.clone(),
                error,
            }),
        }
    }
    Outcome::from_parts(done, errors, UndoRecord::Copied)
}

/// Pindahkan item ke `dest_dir`. Item yang sudah ada di `dest_dir` dilewati.
pub fn move_items(srcs: &[PathBuf], dest_dir: &Path, trash: &dyn Trash) -> Outcome {
    let mut done = Vec::new();
    let mut errors = Vec::new();
    for src in srcs {
        if src.parent() == Some(dest_dir) {
            continue;
        }
        let result = (|| {
            let name = file_name(src)?;
            ensure_not_into_itself(src, dest_dir)?;
            let to = unique_child(dest_dir, &name, !is_dir_nofollow(src));
            move_path(src, &to, trash)?;
            Ok(to)
        })();
        match result {
            Ok(to) => done.push(Transfer {
                from: src.clone(),
                to,
            }),
            Err(error) => errors.push(ItemError {
                path: src.clone(),
                error,
            }),
        }
    }
    Outcome::from_parts(done, errors, UndoRecord::Moved)
}

/// Ganti nama item. `Ok(None)` jika nama tidak berubah.
pub fn rename(path: &Path, new_name: &str) -> Result<Option<UndoRecord>> {
    validate_name(new_name)?;
    let parent = path
        .parent()
        .ok_or_else(|| CoreError::InvalidName(path.display().to_string()))?;
    let to = parent.join(new_name);
    if to == path {
        return Ok(None);
    }
    rename_path(path, &to)?;
    Ok(Some(UndoRecord::Renamed(Transfer {
        from: path.to_path_buf(),
        to,
    })))
}

/// Buat folder baru. Gagal jika nama sudah dipakai.
pub fn create_dir(parent: &Path, name: &str) -> Result<UndoRecord> {
    validate_name(name)?;
    let path = parent.join(name);
    std::fs::create_dir(&path).ctx("create folder", &path)?;
    Ok(UndoRecord::CreatedDir(path))
}

/// Pindahkan item ke Trash.
pub fn trash_items(paths: &[PathBuf], trash: &dyn Trash) -> Outcome {
    let mut done = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        match trash.trash(path) {
            Ok(to) => done.push(Transfer {
                from: path.clone(),
                to,
            }),
            Err(error) => errors.push(ItemError {
                path: path.clone(),
                error,
            }),
        }
    }
    Outcome::from_parts(done, errors, UndoRecord::Trashed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::*;
    use std::fs;

    #[test]
    fn names_validation() {
        for bad in ["", " ", ".", "..", "a/b", "a\0b", &"x".repeat(256)] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        for ok in ["a", ".env", "a:b", "nama dengan spasi", "ünï"] {
            assert!(validate_name(ok).is_ok(), "{ok:?}");
        }
    }

    #[test]
    fn unique_child_variants() {
        let (_t, w, _) = setup();
        fs::write(w.join("a.txt"), "").unwrap();
        assert_eq!(unique_child(&w, "a.txt", true), w.join("a 2.txt"));
        fs::write(w.join("a 2.txt"), "").unwrap();
        assert_eq!(unique_child(&w, "a.txt", true), w.join("a 3.txt"));
        assert_eq!(unique_child(&w, "a 2.txt", true), w.join("a 3.txt"));
        assert_eq!(unique_child(&w, "new.txt", true), w.join("new.txt"));

        fs::create_dir(w.join("v1.2")).unwrap();
        assert_eq!(unique_child(&w, "v1.2", false), w.join("v1.2 2"));
        fs::write(w.join(".env"), "").unwrap();
        assert_eq!(unique_child(&w, ".env", true), w.join(".env 2"));
    }

    #[test]
    fn copy_file_dir_and_conflicts() {
        let (_t, w, trash) = setup();
        let dest = w.join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(w.join("a.txt"), "A").unwrap();
        fs::create_dir_all(w.join("dir/sub")).unwrap();
        fs::write(w.join("dir/sub/x.rs"), "X").unwrap();
        std::os::unix::fs::symlink("sub/x.rs", w.join("dir/link")).unwrap();

        let out = copy_items(&[w.join("a.txt"), w.join("dir")], &dest, &trash);
        assert!(out.is_ok());
        assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(dest.join("dir/sub/x.rs")).unwrap(), "X");
        assert_eq!(
            fs::read_link(dest.join("dir/link")).unwrap(),
            Path::new("sub/x.rs")
        );
        assert_eq!(fs::read_to_string(w.join("a.txt")).unwrap(), "A");

        // Salin ke folder yang sama → Keep Both.
        let out = copy_items(&[w.join("a.txt")], &w, &trash);
        let Some(UndoRecord::Copied(t)) = out.record else {
            panic!("expected Copied");
        };
        assert_eq!(t[0].to, w.join("a 2.txt"));
    }

    #[test]
    fn copy_or_move_into_itself_is_rejected() {
        let (_t, w, trash) = setup();
        fs::create_dir_all(w.join("dir/sub")).unwrap();
        let out = copy_items(&[w.join("dir")], &w.join("dir/sub"), &trash);
        assert!(matches!(out.errors[0].error, CoreError::IntoItself(_)));
        assert!(out.record.is_none());
        let out = move_items(&[w.join("dir")], &w.join("dir/sub"), &trash);
        assert!(matches!(out.errors[0].error, CoreError::IntoItself(_)));
        assert!(w.join("dir/sub").is_dir());
    }

    #[test]
    fn move_items_keeps_both_and_reports_partial_errors() {
        let (_t, w, trash) = setup();
        let dest = w.join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(w.join("a.txt"), "new").unwrap();
        fs::write(dest.join("a.txt"), "old").unwrap();

        let out = move_items(&[w.join("a.txt"), w.join("missing")], &dest, &trash);
        assert_eq!(out.errors.len(), 1);
        assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(dest.join("a 2.txt")).unwrap(), "new");
        assert!(matches!(out.record, Some(UndoRecord::Moved(ref t)) if t.len() == 1));

        // Pindah ke folder asalnya sendiri = no-op.
        let out = move_items(&[dest.join("a.txt")], &dest, &trash);
        assert!(out.record.is_none() && out.is_ok());
    }

    #[test]
    fn cross_volume_fallback_copies_then_trashes() {
        let (_t, w, trash) = setup();
        fs::create_dir_all(w.join("dir/sub")).unwrap();
        fs::write(w.join("dir/sub/f"), "F").unwrap();
        move_across_volumes(&w.join("dir"), &w.join("moved"), &trash).unwrap();
        assert!(!w.join("dir").exists());
        assert_eq!(fs::read_to_string(w.join("moved/sub/f")).unwrap(), "F");
        assert!(trash.root().join("dir/sub/f").exists());
    }

    #[test]
    fn rename_rules() {
        let (_t, w, _) = setup();
        fs::write(w.join("a.txt"), "A").unwrap();
        fs::write(w.join("b.txt"), "B").unwrap();

        assert!(matches!(
            rename(&w.join("a.txt"), "b.txt"),
            Err(CoreError::AlreadyExists(_))
        ));
        assert!(matches!(
            rename(&w.join("a.txt"), "x/y"),
            Err(CoreError::InvalidName(_))
        ));
        assert!(rename(&w.join("a.txt"), "a.txt").unwrap().is_none());

        // Hanya mengubah huruf (volume APFS default case-insensitive).
        rename(&w.join("a.txt"), "A.txt").unwrap();
        assert!(dir_names(&w).contains(&"A.txt".to_string()));
        assert_eq!(fs::read_to_string(w.join("b.txt")).unwrap(), "B");
    }

    #[test]
    fn create_dir_and_trash() {
        let (_t, w, trash) = setup();
        assert!(matches!(
            create_dir(&w, "New"),
            Ok(UndoRecord::CreatedDir(_))
        ));
        assert!(matches!(
            create_dir(&w, "New"),
            Err(CoreError::AlreadyExists(_))
        ));

        let out = trash_items(&[w.join("New"), w.join("missing")], &trash);
        assert_eq!(out.errors.len(), 1);
        assert!(!w.join("New").exists());
        assert!(trash.root().join("New").is_dir());
    }
}
