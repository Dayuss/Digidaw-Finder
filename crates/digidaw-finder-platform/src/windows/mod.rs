//! Integrasi platform untuk Windows.
//!
//! Fase 0 (lihat ADR 0012): hanya [`system`] yang berfungsi penuh (API Win32 murni). Kemampuan
//! lain diekspor dengan kontrak yang sama seperti macOS tetapi mengembalikan
//! `Unsupported`/kosong secara eksplisit, sehingga UI tetap compile dan bisa menampilkan
//! pesan yang jujur. Implementasi aslinya (Recycle Bin via `IFileOperation`, clipboard
//! `CF_HDROP`, drag `IDropSource`, thumbnail `IShellItemImageFactory`, PDF, WPD) menyusul
//! satu per satu tanpa mengubah call site.

pub mod drag;
pub mod eject;
pub mod files;
pub mod input;
pub mod iphone;
pub mod network;
pub mod pasteboard;
pub mod preview;
pub mod system;
pub mod trash;
