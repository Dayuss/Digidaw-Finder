//! Eject volume: belum diimplementasikan di Windows (butuh lock/dismount +
//! `IOCTL_STORAGE_EJECT_MEDIA` via `DeviceIoControl`; lihat ADR 0012).

/// Saat ini selalu gagal dengan pesan eksplisit.
pub fn eject_volume(_path: &std::path::Path) -> Result<(), String> {
    Err("eject is not implemented on this platform yet".into())
}
