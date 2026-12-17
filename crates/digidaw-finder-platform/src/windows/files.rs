//! "Open With" lewat dialog sistem Windows. Tag Finder tidak ada di Windows.

use std::path::{Path, PathBuf};

pub const SUPPORTS_APP_LIST: bool = false;
pub const SUPPORTS_TAGS: bool = false;
/// Recycle Bin bukan folder biasa; belum bisa dibuka di panel.
pub const SUPPORTS_TRASH_FOLDER: bool = false;

pub fn apps_for(_path: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// Tanpa `app`: dialog "Open with" bawaan Windows.
pub fn open_with_command(app: Option<&Path>, path: &Path) -> (PathBuf, Vec<String>) {
    let file = path.to_string_lossy().into_owned();
    match app {
        Some(app) => (app.to_path_buf(), vec![file]),
        None => {
            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            let program = PathBuf::from(root).join("System32").join("rundll32.exe");
            (program, vec!["shell32.dll,OpenAs_RunDLL".into(), file])
        }
    }
}

/// Windows memakai dialog sistem, jadi ikon tidak diperlukan.
pub fn app_icon(_app: &Path) -> Option<Vec<u8>> {
    None
}

pub fn read_tags(_path: &Path) -> Vec<String> {
    Vec::new()
}

pub fn write_tags(_path: &Path, _tags: &[String]) -> Result<(), String> {
    Err("tags are only available on macOS".into())
}
