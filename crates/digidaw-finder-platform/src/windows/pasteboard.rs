//! Clipboard file: belum diimplementasikan di Windows (butuh `CF_HDROP` via `DROPFILES`
//! + `GlobalAlloc`/`SetClipboardData` di main thread; lihat ADR 0012).

use std::path::PathBuf;

/// Saat ini selalu `false` (UI menampilkan kegagalan tempel/salin ke clipboard sistem).
pub fn write_file_paths(_paths: &[PathBuf]) -> bool {
    false
}

/// Saat ini selalu kosong.
pub fn read_file_paths() -> Vec<PathBuf> {
    Vec::new()
}
