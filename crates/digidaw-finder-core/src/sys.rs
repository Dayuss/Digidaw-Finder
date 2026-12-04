//! Primitif sistem file yang tidak pernah menimpa tujuan.
//!
//! macOS: `renamex_np(RENAME_EXCL)` dan `copyfile(COPYFILE_CLONE)` (clone APFS, implisit
//! `COPYFILE_EXCL | COPYFILE_NOFOLLOW_SRC`). Signature dicek dari `libc` 0.2.191 dan
//! `man renamex_np` / `man copyfile`.
//!
//! Windows: `MoveFileW` (tanpa `MOVEFILE_REPLACE_EXISTING`) dan `CopyFileW(bFailIfExists =
//! TRUE)` keduanya menolak tujuan yang sudah ada di level kernel, jadi tidak ada celah
//! cek-then-rename. `CopyFileW` mengikuti symlink sumber (menyalin isi), bukan mempertahankan
//! link; mempertahankan symlink adalah perilaku khusus macOS.
//!
//! Unix lain: cek `symlink_metadata` lalu `fs::rename`/`fs::copy`. Ada jeda kecil antara cek
//! dan rename (TOCTOU); diterima karena platform target utama adalah macOS dan Windows.

use std::io;
use std::path::Path;

/// Rename atomik yang gagal dengan `ErrorKind::AlreadyExists` jika `to` sudah ada.
pub(crate) fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let f = cpath(from)?;
        let t = cpath(to)?;
        // SAFETY: `f` dan `t` adalah C string valid yang hidup selama pemanggilan.
        let rc = unsafe { libc::renamex_np(f.as_ptr(), t.as_ptr(), libc::RENAME_EXCL) };
        if rc == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        // Volume yang tidak mendukung RENAME_EXCL (mis. sebagian SMB/FAT) → fallback di bawah.
        if !matches!(err.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::EINVAL)) {
            return Err(err);
        }
    }
    #[cfg(target_os = "windows")]
    {
        let f = wpath(from)?;
        let t = wpath(to)?;
        // SAFETY: `f` dan `t` adalah string WTF-16 valid yang hidup selama pemanggilan.
        // MoveFileW tanpa MOVEFILE_REPLACE_EXISTING tidak pernah menimpa tujuan.
        unsafe { windows::Win32::Storage::FileSystem::MoveFileW(&f, &t) }.map_err(|_| {
            // ERROR_ALREADY_EXISTS → AlreadyExists; ERROR_NOT_SAME_DEVICE → CrossesDevices
            // (diterjemahkan oleh `std::io::Error::last_os_error`).
            io::Error::last_os_error()
        })
    }
    // Fallback macOS (RENAME_EXCL tidak didukung volume) dan Unix lain: cek-then-rename.
    #[cfg(not(target_os = "windows"))]
    {
        if to.symlink_metadata().is_ok() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        std::fs::rename(from, to)
    }
}

/// Salin satu file atau symlink (bukan folder). Gagal jika `to` sudah ada.
pub(crate) fn copy_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let f = cpath(from)?;
        let t = cpath(to)?;
        // SAFETY: C string valid; state null diperbolehkan oleh copyfile(3).
        let rc = unsafe {
            libc::copyfile(
                f.as_ptr(),
                t.as_ptr(),
                std::ptr::null_mut(),
                libc::COPYFILE_CLONE,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(target_os = "windows")]
    {
        let f = wpath(from)?;
        let t = wpath(to)?;
        // SAFETY: string WTF-16 valid. bFailIfExists = TRUE → tidak pernah menimpa.
        // Catatan: symlink sumber diikuti (isi yang disalin), bukan linknya.
        if unsafe { windows::Win32::Storage::FileSystem::CopyFileW(&f, &t, true) }.is_err() {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if to.symlink_metadata().is_ok() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        let meta = from.symlink_metadata()?;
        if meta.file_type().is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
        } else {
            std::fs::copy(from, to).map(|_| ())
        }
    }
}

#[cfg(target_os = "macos")]
fn cpath(p: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL byte"))
}

/// Windows: path → `HSTRING` (WTF-16, tanpa NUL di dalamnya) untuk API `*W`.
#[cfg(target_os = "windows")]
pub(crate) fn wpath(p: &Path) -> io::Result<windows::core::HSTRING> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = p.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains NUL byte",
        ));
    }
    Ok(windows::core::HSTRING::from_wide(&wide))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn refuses_existing_target() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        fs::write(&a, b"A").unwrap();
        fs::write(&b, b"B").unwrap();
        assert_eq!(
            copy_noreplace(&a, &b).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&b).unwrap(), b"B");

        // Mempertahankan symlink hanya dijamin di Unix (Windows menyalin isinya).
        #[cfg(unix)]
        {
            let link = tmp.path().join("link");
            std::os::unix::fs::symlink("a", &link).unwrap();
            let link2 = tmp.path().join("link2");
            copy_noreplace(&link, &link2).unwrap();
            assert!(link2.symlink_metadata().unwrap().file_type().is_symlink());
            assert_eq!(fs::read_link(&link2).unwrap(), Path::new("a"));
        }
    }
}
