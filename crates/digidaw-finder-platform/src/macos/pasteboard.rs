//! Clipboard file sistem (`NSPasteboard.generalPasteboard`) sebagai daftar URL file, agar
//! ⌘C/⌘V bekerja dua arah dengan Finder dan aplikasi lain.

use std::path::PathBuf;

use objc2::ClassType;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, ProtocolObject};
use objc2_app_kit::{NSPasteboard, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSURL};

/// Tulis path sebagai URL file ke clipboard umum. Mengembalikan `false` jika gagal.
pub fn write_file_paths(paths: &[PathBuf]) -> bool {
    write_to(&NSPasteboard::generalPasteboard(), paths)
}

/// Baca URL file dari clipboard umum (kosong jika isinya bukan file).
pub fn read_file_paths() -> Vec<PathBuf> {
    read_from(&NSPasteboard::generalPasteboard())
}

fn write_to(board: &NSPasteboard, paths: &[PathBuf]) -> bool {
    let writers: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = paths
        .iter()
        .filter_map(NSURL::from_file_path)
        .map(ProtocolObject::from_retained)
        .collect();
    if writers.is_empty() {
        return false;
    }
    board.clearContents();
    board.writeObjects(&NSArray::from_retained_slice(&writers))
}

fn read_from(board: &NSPasteboard) -> Vec<PathBuf> {
    let classes = NSArray::from_slice(&[NSURL::class() as &AnyClass]);
    // SAFETY: `classes` hanya berisi NSURL, jadi setiap objek hasil adalah NSURL.
    let Some(objects) = (unsafe { board.readObjectsForClasses_options(&classes, None) }) else {
        return Vec::new();
    };
    objects
        .iter()
        .filter_map(|o| o.downcast::<NSURL>().ok())
        .filter(|u| u.isFileURL())
        .filter_map(|u| u.to_file_path())
        .filter(|p| p.exists())
        .collect()
}

#[cfg(test)]
mod tests {
    use objc2_app_kit::NSPasteboard;

    /// Pakai pasteboard unik agar test tidak menimpa clipboard pengguna.
    #[test]
    fn file_paths_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.txt");
        let b = tmp.path().join("b dir");
        std::fs::write(&a, "x").unwrap();
        std::fs::create_dir(&b).unwrap();
        let board = NSPasteboard::pasteboardWithUniqueName();
        assert!(super::write_to(&board, &[a.clone(), b.clone()]));
        let back = super::read_from(&board);
        let canon = |p: &std::path::Path| p.canonicalize().unwrap();
        let back: Vec<_> = back.iter().map(|p| canon(p)).collect();
        assert_eq!(back, vec![canon(&a), canon(&b)]);
    }
}
