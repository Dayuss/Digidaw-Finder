//! Integrasi platform. Saat ini hanya macOS.

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "macos")]
pub use macos::drag::{DragError, start_file_drag};
#[cfg(target_os = "macos")]
pub use macos::eject::eject_volume;
#[cfg(target_os = "macos")]
pub use macos::iphone::{DeviceBrowser, DeviceError, DeviceEvent};
#[cfg(target_os = "macos")]
pub use macos::pasteboard::{read_file_paths, write_file_paths};
#[cfg(target_os = "macos")]
pub use macos::preview::{PreviewError, pdf_page_count, quicklook_thumbnail, render_pdf_page};
#[cfg(target_os = "macos")]
#[cfg(target_os = "macos")]
pub use macos::system;
#[cfg(target_os = "macos")]
pub use macos::trash::MacTrash;
