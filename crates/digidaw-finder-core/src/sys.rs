//! Primitif sistem file yang tidak pernah menimpa tujuan.
//!
//! macOS: `renamex_np(RENAME_EXCL)` dan `copyfile(COPYFILE_CLONE)` (clone APFS, implisit
//! `COPYFILE_EXCL | COPYFILE_NOFOLLOW_SRC`). Signature dicek dari `libc` 0.2.191 dan
//! `man renamex_np` / `man copyfile`.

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
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    std::fs::rename(from, to)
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
    #[cfg(not(target_os = "macos"))]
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rename_never_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        fs::write(&a, b"A").unwrap();
        fs::write(&b, b"B").unwrap();
        let err = rename_noreplace(&a, &b).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&b).unwrap(), b"B");
        fs::remove_file(&b).unwrap();
        rename_noreplace(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"A");
    }

    #[test]
    fn copy_never_overwrites_and_keeps_symlinks() {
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

        let link = tmp.path().join("link");
        std::os::unix::fs::symlink("a", &link).unwrap();
        let link2 = tmp.path().join("link2");
        copy_noreplace(&link, &link2).unwrap();
        assert!(link2.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(fs::read_link(&link2).unwrap(), Path::new("a"));
    }
}
