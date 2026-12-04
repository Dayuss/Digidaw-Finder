//! Drag keluar: belum diimplementasikan di Windows (butuh `IDropSource` + `IDataObject`
//! + `DoDragDrop` di main thread STA; lihat ADR 0012). Stub ini menjaga kontrak facade.

use std::path::PathBuf;

use raw_window_handle::HasWindowHandle;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DragError {
    #[error("drag must start on the main thread")]
    NotMainThread,
    #[error("window has no Win32 view")]
    NoView,
    #[error("no mouse event to start the drag from")]
    NoMouseEvent,
    #[error("nothing to drag")]
    Empty,
    #[error("drag is not implemented on this platform yet")]
    Unsupported,
}

/// Saat ini selalu `Unsupported`. Struktur `Ok`/pemeriksaan handle mengikuti implementasi
/// macOS agar perbedaan platform tinggal di isi fungsi.
pub fn start_file_drag(window: &impl HasWindowHandle, paths: &[PathBuf]) -> Result<(), DragError> {
    if paths.is_empty() {
        return Err(DragError::Empty);
    }
    if !matches!(
        window.window_handle().map(|h| h.as_raw()),
        Ok(raw_window_handle::RawWindowHandle::Win32(_))
    ) {
        return Err(DragError::NoView);
    }
    Err(DragError::Unsupported)
}
