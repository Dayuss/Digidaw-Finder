//! Perangkat (iPhone/kamera): butuh WPD/MTP (`IPortableDeviceManager`); lihat ADR 0012.
//! Stub ini menjaga kontrak facade; UI menampilkan pesan "tidak didukung".

use std::path::{Path, PathBuf};

use digidaw_finder_core::{MediaItem, Trash};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DeviceError {
    #[error("device access must start on the main thread")]
    NotMainThread,
    #[error("the device is no longer connected")]
    Gone,
    #[error("that item is no longer on the device")]
    NoSuchItem,
    #[error("device access is not implemented on this platform yet")]
    Unsupported,
}

#[derive(Debug, Clone)]
pub enum DeviceEvent {
    Added {
        id: u64,
        name: String,
    },
    Removed {
        id: u64,
    },
    SessionFailed {
        id: u64,
        message: String,
    },
    CatalogReady {
        id: u64,
        items: Vec<MediaItem>,
    },
    Downloaded {
        id: u64,
        index: usize,
        result: Result<PathBuf, String>,
    },
}

/// Selalu gagal dengan [`DeviceError::Unsupported`]; tidak ada event yang dikirim.
pub struct DeviceBrowser;

impl DeviceBrowser {
    pub fn start(_on_event: impl Fn(DeviceEvent) + 'static) -> Result<Self, DeviceError> {
        Err(DeviceError::Unsupported)
    }

    pub fn download(
        &self,
        _id: u64,
        _index: usize,
        _dir: &Path,
        _file_name: &str,
    ) -> Result<(), DeviceError> {
        Err(DeviceError::Unsupported)
    }

    pub fn connected(&self) -> usize {
        0
    }
}

// Import ini hanya untuk mengikat kontrak `Trash` seperti implementasi macOS; hapus bersama
// stub ketika implementasi WPD asli datang.
#[allow(unused)]
fn _trash_contract(_t: &dyn Trash) {}
