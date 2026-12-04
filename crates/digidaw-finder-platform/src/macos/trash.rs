//! Trash sistem via `-[NSFileManager trashItemAtURL:resultingItemURL:error:]`.
//!
//! Signature dicek dari objc2-foundation 0.3.2 (`src/generated/NSFileManager.rs`):
//! `fn trashItemAtURL_resultingItemURL_error(&self, url: &NSURL,
//!   out_resulting_url: Option<&mut Option<Retained<NSURL>>>) -> Result<(), Retained<NSError>>`.

use std::path::{Path, PathBuf};

use digidaw_finder_core::{CoreError, Result, Trash};
use objc2_foundation::{NSFileManager, NSURL};

/// Trash macOS. Item bisa dipulihkan lewat Finder ("Put Back") maupun undo Digidaw Finder.
#[derive(Debug, Default, Clone, Copy)]
pub struct MacTrash;

impl Trash for MacTrash {
    fn trash(&self, path: &Path) -> Result<PathBuf> {
        let fail = |reason: String| CoreError::Trash {
            path: path.to_path_buf(),
            reason,
        };
        let url = NSURL::from_file_path(path).ok_or_else(|| fail("invalid path".into()))?;
        // `defaultManager` aman dipakai lintas thread (dokumentasi NSFileManager).
        let manager = NSFileManager::defaultManager();
        let mut resulting = None;
        manager
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut resulting))
            .map_err(|err| fail(err.localizedDescription().to_string()))?;
        resulting
            .and_then(|u| u.to_file_path())
            .ok_or_else(|| fail("Trash did not report the new location".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Memakai Trash sungguhan: file dibuat di tempdir, dibuang, lalu dipulihkan.
    #[test]
    fn trash_and_restore_real_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("digidaw-finder-trash-test.txt");
        fs::write(&file, "restore me").unwrap();

        let in_trash = MacTrash.trash(&file).unwrap();
        assert!(!file.exists());
        assert!(in_trash.exists(), "{}", in_trash.display());

        fs::rename(&in_trash, &file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "restore me");
    }

    #[test]
    fn missing_file_is_error() {
        let tmp = tempfile::tempdir().unwrap();
        let err = MacTrash.trash(&tmp.path().join("missing")).unwrap_err();
        assert!(matches!(err, CoreError::Trash { .. }));
    }
}
