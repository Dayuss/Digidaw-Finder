//! Sambung share jaringan (SMB/AFP/NFS) seperti Connect to Server di Finder.
//!
//! `osascript … mount volume <url>`: macOS yang menampilkan dialog login dan menyimpan kata
//! sandi di Keychain; aplikasi tidak pernah memegangnya. URL dikirim sebagai argumen terpisah
//! (bukan disisipkan ke skrip), jadi tidak ada injeksi.

use std::ffi::CStr;
use std::path::PathBuf;
use std::process::Command;

use digidaw_finder_core::ServerAddr;

/// Pasangan (sumber mount, titik mount) dari tabel mount sistem. Tidak menyentuh jaringan
/// (`MNT_NOWAIT`), jadi aman walau ada server yang mati.
fn mounts() -> Vec<(String, PathBuf)> {
    // SAFETY: `getfsstat` mengisi buffer milik kita sebanyak `bytes`; panggilan pertama
    // dengan buffer null hanya menghitung jumlah entri.
    unsafe {
        let count = libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT);
        let Ok(len) = usize::try_from(count) else {
            return Vec::new();
        };
        if len == 0 {
            return Vec::new();
        }
        let mut buf: Vec<libc::statfs> = vec![std::mem::zeroed(); len];
        let Ok(bytes) = libc::c_int::try_from(len * std::mem::size_of::<libc::statfs>()) else {
            return Vec::new();
        };
        let filled = libc::getfsstat(buf.as_mut_ptr(), bytes, libc::MNT_NOWAIT);
        let filled = usize::try_from(filled).unwrap_or(0).min(len);
        buf[..filled]
            .iter()
            .map(|m| {
                let text = |raw: &[libc::c_char]| {
                    CStr::from_ptr(raw.as_ptr()).to_string_lossy().into_owned()
                };
                (text(&m.f_mntfromname), PathBuf::from(text(&m.f_mntonname)))
            })
            .collect()
    }
}

fn find_mount(addr: &ServerAddr) -> Option<PathBuf> {
    mounts()
        .into_iter()
        .find(|(from, _)| addr.matches_mount_source(from))
        .map(|(_, to)| to)
}

/// Pastikan share terpasang dan kembalikan folder titik mount-nya. Blok sampai pengguna
/// selesai login; panggil dari thread latar.
pub fn mount_server(addr: &ServerAddr) -> Result<PathBuf, String> {
    if let Some(path) = find_mount(addr) {
        return Ok(path);
    }
    let before: Vec<PathBuf> = mounts().into_iter().map(|(_, to)| to).collect();
    let out = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "mount volume (item 1 of argv)",
            "-e",
            "end run",
        ])
        .arg(addr.url())
        .output()
        .map_err(|e| format!("could not start the mount helper: {e}"))?;
    if !out.status.success() {
        return Err(friendly_error(&String::from_utf8_lossy(&out.stderr)));
    }
    // Nama host di tabel mount bisa beda dari yang diketik (mis. nama Bonjour): bila tidak
    // cocok, ambil mount baru yang muncul.
    find_mount(addr)
        .or_else(|| {
            mounts()
                .into_iter()
                .map(|(_, to)| to)
                .find(|to| !before.contains(to))
        })
        .ok_or_else(|| "it connected, but the folder was not found. Check Locations.".into())
}

/// Ringkas pesan `osascript` (`… (-128)` = dibatalkan pengguna).
fn friendly_error(stderr: &str) -> String {
    let text = stderr.trim();
    if text.contains("(-128)") {
        return "cancelled".into();
    }
    let msg = text.rsplit_once(": ").map_or(text, |(_, tail)| tail).trim();
    // Pesan "… (-NNNN)" di akhir tidak berguna bagi pengguna.
    let msg = msg.rsplit_once(" (-").map_or(msg, |(head, _)| head);
    if msg.is_empty() {
        "the server did not respond".into()
    } else {
        msg.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_messages_are_short() {
        assert_eq!(
            friendly_error("execution error: User canceled. (-128)\n"),
            "cancelled"
        );
        assert_eq!(
            friendly_error("66:96: execution error: The share can't be found. (-36)"),
            "The share can't be found."
        );
        assert_eq!(friendly_error(""), "the server did not respond");
    }

    #[test]
    fn mount_table_is_readable_and_has_root() {
        assert!(
            mounts()
                .iter()
                .any(|(_, to)| to == std::path::Path::new("/"))
        );
    }
}
