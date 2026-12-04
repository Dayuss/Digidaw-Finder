//! Recycle Bin via `SHFileOperationW` (`FOF_ALLOWUNDO`) — tidak pernah hapus permanen.
//!
//! Kontrak [`Trash`] butuh lokasi hasil untuk undo, tetapi `SHFileOperationW` tidak
//! melaporkannya. Trik deterministik: snapshot file `$Ixxxxxx.ext` milik pengguna di
//! volume sumber sebelum & sesudah operasi; `$I` baru = lokasi item di Recycle Bin.
//! Item aslinya tetap utuh sebagai `$Rxxxxxx.ext` di folder yang sama, jadi undo cukup
//! memindahkannya kembali (`move_path` lintas volume sudah menangani case ekstrem).
//!
//! Thread: `SHFileOperationW` aman dipanggil dari thread pool (bukan COM apartment API);
//! efek UI memanggil ini di scanner/previews sesuai kontrak `docs/CONTEXT.md` §5.3.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use digidaw_finder_core::{CoreError, Result, Trash};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_RENAMEONCOLLISION, FOF_SILENT,
    SHFILEOPSTRUCTW, SHFileOperationW,
};
use windows::core::PCWSTR;

/// Trash sistem: item masuk Recycle Bin volume sumber, bisa di-undo dari aplikasi.
pub struct WindowsTrash;

impl Trash for WindowsTrash {
    fn trash(&self, path: &Path) -> Result<PathBuf> {
        if !path.exists() && path.symlink_metadata().is_err() {
            return Err(CoreError::Trash {
                path: path.to_path_buf(),
                reason: "item does not exist".into(),
            });
        }
        // `SHFileOperationW` tidak menerima prefix verbatim `\\?\` (DE_INVALIDFILES);
        // strip kembali ke path Win32 biasa.
        let plain = strip_verbatim(path);
        let bin = recycle_bin_for(&plain)?;
        send_to_recycle_bin(&plain).map_err(|reason| CoreError::Trash {
            path: path.to_path_buf(),
            reason,
        })?;
        // Cari `$I` yang **menunjuk path asli ini** (metadata `$I` menyimpan path asli
        // UTF-16). Tahan gangguan: `$I` dari item lain (proses lain, operasi paralel)
        // tidak salah dipilih karena kuncinya path, bukan sekadar "yang baru muncul".
        match find_i_for(&bin, &plain) {
            Some(loc) => Ok(loc),
            // Tidak ketemu (mis. Recycle Bin dimatikan "Don't move ... to Recycle Bin",
            // atau drive jaringan): item sudah hilang dari asal — laporkan jelas.
            _ => Err(CoreError::Trash {
                path: path.to_path_buf(),
                reason: "item was deleted but its Recycle Bin entry could not be located \
                         (undo unavailable)"
                    .into(),
            }),
        }
    }
}

/// `\\?\C:\x` → `C:\x` (dan `\\?\UNC\server\share` → `\\server\share`).
fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.as_os_str().to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest.to_string());
    }
    path.to_path_buf()
}

/// Folder Recycle Bin milik pengguna di volume `path` (`<volume>\$Recycle.Bin`).
fn recycle_bin_for(path: &Path) -> Result<PathBuf> {
    // Ambil komponen drive (`C:`) lalu akarkan ke root volume. Subfolder per-SID dibuat
    // oleh `SHFileOperationW` sendiri; deteksi `$I` baru membandingkan isi rekursif di
    // bawah `$Recycle.Bin`, jadi cukup pakai root-nya.
    let drive = path
        .components()
        .next()
        .and_then(|c| match c {
            std::path::Component::Prefix(p) if matches!(p.kind(), std::path::Prefix::Disk(_)) => {
                Some(p.as_os_str().to_os_string())
            }
            std::path::Component::Prefix(p)
                if matches!(p.kind(), std::path::Prefix::VerbatimDisk(_)) =>
            {
                Some(p.as_os_str().to_os_string())
            }
            _ => None,
        })
        .ok_or_else(|| CoreError::Trash {
            path: path.to_path_buf(),
            reason: "path is not on a drive (Recycle Bin needs a local volume)".into(),
        })?;
    // Komponen prefix `"C:"` tanpa root; gabung dengan root agar menjadi `C:\...`.
    let mut root = PathBuf::from(&drive);
    root.push(r"\");
    let bin = root.join(r"$Recycle.Bin");
    std::fs::create_dir_all(&bin).map_err(|source| CoreError::Io {
        op: "create Recycle Bin",
        path: bin.clone(),
        source,
    })?;
    Ok(bin)
}

/// File `$I` di bawah `bin` yang metadata-nya menunjuk `original` (folder SID lain yang
/// tidak bisa dibaca dilewati — itu milik pengguna/system lain).
fn find_i_for(bin: &Path, original: &Path) -> Option<PathBuf> {
    let want = original.to_string_lossy();
    let want_norm = want.replace('/', r"\");
    let sids = std::fs::read_dir(bin).ok()?;
    for sid in sids.flatten() {
        let Ok(files) = std::fs::read_dir(sid.path()) else {
            continue;
        };
        for f in files.flatten() {
            if !f.file_name().to_string_lossy().starts_with("$I") {
                continue;
            }
            if let Some(recorded) = original_name_of_i(&f.path())
                && recorded.replace('/', r"\").eq_ignore_ascii_case(&want_norm)
            {
                return Some(f.path());
            }
        }
    }
    None
}

/// Kirim satu path ke Recycle Bin (sinkron, tanpa dialog, collision → auto-rename).
fn send_to_recycle_bin(path: &Path) -> std::result::Result<(), String> {
    // pFrom harus double-null-terminated (bisa multi-path dipisah NUL; kita satu saja).
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    if from.contains(&0) {
        return Err("path contains NUL byte".into());
    }
    from.extend_from_slice(&[0, 0]);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: Default::default(),
        // FO_DELETE = 3 (winshell.h); bukan konstanta yang diekspor crate `windows`.
        wFunc: 3,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_SILENT
            | FOF_NOERRORUI
            | FOF_RENAMEONCOLLISION)
            .0 as u16,
        fAnyOperationsAborted: Default::default(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    // SAFETY: struktur lengkap; string WTF-16 double-null-terminated valid selama panggilan.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!("Recycle Bin failed (code {code})"));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err("operation aborted".into());
    }
    Ok(())
}

/// Path asli yang tercatat di metadata `$I` (`$I` memuat path asli UTF-16).
fn original_name_of_i(i_file: &Path) -> Option<String> {
    let bytes = std::fs::read(i_file).ok()?;
    // Format (terverifikasi di Windows 11, versi header 1 & 2 sama di bagian ini):
    // ver u64, ukuran u64, mtime u64, lalu panjang nama u32 (jumlah char UTF-16) @24
    // dan nama UTF-16 @28.
    if bytes.len() < 28 {
        return None;
    }
    let len = u32::from_le_bytes(bytes[24..28].try_into().ok()?) as usize;
    let end = 28usize.saturating_add(len * 2);
    if end > bytes.len() {
        return None;
    }
    let wide: Vec<u16> = bytes[28..end]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let wide = &wide[..wide.iter().position(|&c| c == 0).unwrap_or(wide.len())];
    Some(String::from_utf16_lossy(wide))
}

#[cfg(test)]
mod tests {
    use super::*;
    use digidaw_finder_core::DirTrash;

    /// Test live: item tempdir → Recycle Bin sungguhan → pulihkan.
    /// `#[ignore]` (menulis ke Recycle Bin pengguna); jalankan manual.
    #[test]
    #[ignore]
    fn live_recycle_bin_and_restore() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        std::fs::create_dir(&work).unwrap();
        let f = work.join("digidaw-trash-live.txt");
        std::fs::write(&f, b"live").unwrap();

        let trash = WindowsTrash;
        let loc = trash.trash(&f).unwrap();
        assert!(!f.exists());
        let i_name = loc.file_name().unwrap().to_string_lossy().into_owned();
        assert!(i_name.starts_with("$I"), "got {i_name}");
        // `$I0000001.txt` ↔ `$R0000001.txt`: ganti huruf I → R (nama file, bukan ekstensi).
        let r_name = format!("$R{}", &i_name[2..]);
        let r_path = loc.parent().unwrap().join(r_name);
        assert!(r_path.exists(), "$R file harus ada di sebelah $I");
        // Pulihkan lewat move biasa (jalur yang dipakai undo).
        std::fs::rename(&r_path, &f).unwrap();
        assert!(f.exists(), "item harus bisa dipulihkan dari Recycle Bin");
    }

    /// Kontrak trait tetap dipakai lewat `DirTrash` di test unit lain (tanpa Recycle Bin).
    #[test]
    fn dir_trash_still_works_for_tests() {
        let tmp = tempfile::tempdir().unwrap();
        let trash = DirTrash::new(tmp.path().join("T")).unwrap();
        let f = tmp.path().join("a.txt");
        std::fs::write(&f, b"1").unwrap();
        let loc = trash.trash(&f).unwrap();
        assert!(!f.exists() && loc.exists());
    }

    /// Jalur persis seperti UI Smart Clean/Trash: `execute(FileOp::Trash)` lalu undo
    /// via `revert` — batch dua item dibatalkan sebagai satu langkah.
    /// `#[ignore]` bersama test live lain (menulis ke Recycle Bin pengguna).
    #[test]
    #[ignore]
    fn live_smart_clean_style_trash_and_undo() {
        use digidaw_finder_core::{FileOp, execute, revert};

        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("Downloads");
        std::fs::create_dir(&work).unwrap();
        let f1 = work.join("cache-a.tmp");
        let f2 = work.join("cache-b.tmp");
        std::fs::write(&f1, b"a").unwrap();
        std::fs::write(&f2, b"b").unwrap();

        let trash = WindowsTrash;
        let op = FileOp::Trash {
            paths: vec![f1.clone(), f2.clone()],
        };
        let out = execute(&op, &trash);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert!(!f1.exists() && !f2.exists());
        let record = out.record.expect("record untuk undo");

        // Undo = satu langkah: item kembali ke asal.
        let undo = revert(&record, &trash);
        assert!(undo.errors.is_empty(), "{:?}", undo.errors);
        assert!(f1.exists() && f2.exists(), "undo harus memulihkan item");
    }
}
