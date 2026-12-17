//! Integrasi platform. Satu facade, dua implementasi: `macos` dan `windows`.
//!
//! Aturan: UI/core hanya memanggil item yang diekspor dari crate ini, tanpa `cfg` sendiri.
//! Detail kemampuan per OS ada di `docs/CONTEXT.md` §7 dan ADR 0012.

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub use macos::drag::{DragError, start_file_drag};
#[cfg(target_os = "windows")]
pub use windows::drag::{DragError, start_file_drag};

#[cfg(target_os = "macos")]
pub use macos::eject::eject_volume;
#[cfg(target_os = "windows")]
pub use windows::eject::eject_volume;

#[cfg(target_os = "macos")]
pub use macos::network::mount_server;
#[cfg(target_os = "windows")]
pub use windows::network::mount_server;

#[cfg(target_os = "macos")]
pub use macos::input::{RENAME_ON_ENTER, SUPPORTS_DRAG_OUT, drag_keys, reduce_motion};
#[cfg(target_os = "windows")]
pub use windows::input::{RENAME_ON_ENTER, SUPPORTS_DRAG_OUT, drag_keys, reduce_motion};

#[cfg(target_os = "macos")]
pub use macos::iphone::{DeviceBrowser, DeviceError, DeviceEvent};
#[cfg(target_os = "windows")]
pub use windows::iphone::{DeviceBrowser, DeviceError, DeviceEvent};

#[cfg(target_os = "macos")]
pub use macos::pasteboard::{read_file_paths, write_file_paths};
#[cfg(target_os = "windows")]
pub use windows::pasteboard::{read_file_paths, write_file_paths};

#[cfg(target_os = "macos")]
pub use macos::preview::{PreviewError, pdf_page_count, quicklook_thumbnail, render_pdf_page};
#[cfg(target_os = "windows")]
pub use windows::preview::{PreviewError, pdf_page_count, quicklook_thumbnail, render_pdf_page};

#[cfg(target_os = "macos")]
pub use macos::system;
#[cfg(target_os = "windows")]
pub use windows::system;

#[cfg(target_os = "macos")]
pub use macos::trash::MacTrash;
#[cfg(target_os = "windows")]
pub use windows::trash::WindowsTrash;

/// Nama netral untuk ringkasan sistem (struct `SystemSummary` di kedua OS;
/// alias lama `MacSummary` tetap diekspor per-OS untuk kompatibilitas).
#[cfg(target_os = "macos")]
pub use macos::system::SystemSummary;
#[cfg(target_os = "windows")]
pub use windows::system::SystemSummary;

/// Nama netral untuk trash sistem (alias `MacTrash` / `WindowsTrash`).
#[cfg(target_os = "macos")]
pub use macos::trash::MacTrash as SystemTrash;
#[cfg(target_os = "windows")]
pub use windows::trash::WindowsTrash as SystemTrash;

#[cfg(target_os = "macos")]
pub use macos::files::{
    SUPPORTS_APP_LIST, SUPPORTS_TAGS, SUPPORTS_TRASH_FOLDER, app_icon, apps_for, open_with_command,
    read_tags, write_tags,
};
#[cfg(target_os = "windows")]
pub use windows::files::{
    SUPPORTS_APP_LIST, SUPPORTS_TAGS, SUPPORTS_TRASH_FOLDER, app_icon, apps_for, open_with_command,
    read_tags, write_tags,
};
