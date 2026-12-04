# ADR 0012: Dukungan Windows — Fase 0 (compile + run di Windows)

- Status: Diterima (Fase 0)
- Tanggal: 2026-12-04

## Konteks

Aplikasi sebelumnya macOS-only. Target mandatori adalah macOS + Windows. Fase 0 didefinisikan
di `docs/CONTEXT.md` §8.2: membuat `cargo check/test/build` lulus di Windows tanpa mengubah
arsitektur (tanpa `cfg(windows)` di `ui`, tanpa melanggar invariant no-overwrite/undo).

## Keputusan Fase 0 (2026-12-04)

1. **Primitif no-overwrite di Windows tanpa TOCTOU** (`core/src/sys.rs`):
   - `rename_noreplace` = `MoveFileW` (tanpa `MOVEFILE_REPLACE_EXISTING`). Kernel menolak
     tujuan yang sudah ada; `ERROR_ALREADY_EXISTS` → `ErrorKind::AlreadyExists`,
     `ERROR_NOT_SAME_DEVICE` → `CrossesDevices` (diterjemahkan `move_path` menjadi copy +
     trash seperti macOS).
   - `copy_noreplace` = `CopyFileW(bFailIfExists = TRUE)`.
   - **Perbedaan semantik yang diterima**: Windows mengikuti symlink sumber (yang disalin
     isinya), Unix mempertahankan link. Terdokumentasi di kode dan test.
   - Fallback cek-then-rename tetap ada hanya untuk Unix non-macOS.
2. **`same_file` portabel** (`core/src/ops.rs`): `canonicalize()` kedua path (menyelesaikan
   symlink/junction/case). `volume_serial_number`/`file_index` std Windows masih unstable
   (`windows_by_handle`), jadi tidak dipakai. Guard "jangan pindah ke dirinya sendiri" tetap
   benar; deteksi hardlink lintas-path di Windows diserahkan Fase lanjutan.
3. **Deduplikasi hardlink** (`index/src/dupes.rs`): helper `file_key()` — `(dev, ino)` di
   Unix; di Windows Fase 0 `None` (hardlink diperlakukan sebagai dua file identik → tetap
   terdeteksi sebagai grup duplikat, hanya tidak dihemas). Alternatif `GetFileInformationByHandle`
   ditunda sampai dependency `windows` masuk ke `index` (keputusan Fase 1).
4. **`disk_space` Windows** = `GetDiskFreeSpaceExW` (`core/src/search.rs`); tidak ada
   purgeable (`available_for_important_usage` = `available`).
5. **`UF_HIDDEN`** hanya di macOS (`os_hidden()` helper). Hidden Windows (atribut file)
   belum dibaca — tindak lanjut Fase 1 (ATTRIBUTE_HIDDEN via `windows` crate).
6. **Facade platform satu nama, dua implementasi** (`platform/src/lib.rs`): ekspor paralel
   `cfg(macos)`/`cfg(windows)`; alias netral `SystemTrash` (`MacTrash`/`WindowsTrash`) dan
   `SystemSummary` (alias lama `MacSummary` dipertahankan di kedua OS agar test tidak pecah).
   Call site `app` dan `ui` dipindah ke nama netral; **tidak ada `cfg` baru di UI**.
7. **Implementasi Windows Fase 0**: hanya `system` yang berfungsi penuh via crate `windows`
   0.62 (`GlobalMemoryStatusEx`, `GetSystemPowerStatus`, `GetDiskFreeSpaceExW`,
   `EnumDisplayMonitors`, registry untuk CPU & versi OS). Modul `trash`, `pasteboard`,
   `drag`, `eject`, `preview`, `iphone` adalah **stub eksplisit** dengan tipe/enum yang sama
   (varian `Unsupported` ditambah) sehingga UI compile dan menampilkan pesan jujur.
   Recycle Bin, `CF_HDROP`, drag-out, thumbnail, PDF, WPD = Fase 1+.
8. **GPUI `windows-manifest` diaktifkan** (ADR 0002 dicatat): build.rs GPUI hanya memakainya
   di Windows; build macOS tidak berubah. Pin `=0.2.2` tidak berubah.
9. **Font Windows** (`ui/theme.rs`): `FONT_BODY = "Segoe UI"`, `FONT_MONO = "Consolas"`
   (DirectWrite menemukan font sistem by name; tidak ada load file seperti SFNSMono).
10. **OpenTool default per-OS** (`core/src/config.rs`): macOS tetap `/usr/bin/open -a App`;
    Windows `%WINDIR%\explorer.exe {path}` (path absolut, tanpa shell — sesuai invariant,
    karena `dev::launch` menolak program relatif).
11. **Keymap**: `cmd-*` tidak diubah pada Fase 0. GPUI memetakan `cmd` ke `Ctrl` di Windows
    untuk binding umum; audit binding per aksi (`ctrl-*` eksplisit, Alt+Left/Right, Delete)
    = Fase 3 sesuai rencana §8.5.
12. **Test portabel**: helper `symlink()` per modul test (skip jika tidak ada privilege),
    test display-string diganti komponen path, test launch dev pakai program per-OS,
    assertion symlink/permission digate `#[cfg(unix)]`.

## Hasil verifikasi (Windows 11 x64, rustc 1.99.1 MSVC)

- `cargo check --workspace --all-targets` ✅
- `cargo clippy --workspace --all-targets -- -D warnings` ✅
- `cargo fmt --all -- --check` ✅
- `cargo test --workspace` ✅ (core 107, index 39+5 ignored, lainnya kecil)
- `cargo build -p digidaw-finder-app --bin digidaw-finder` ✅
- Smoke run: window terbuka, Home menampilkan file nyata (recent files), sidebar render.

## Tambahan 2026-12-04 (lanjutan): Recycle Bin Windows live
- `WindowsTrash` bukan stub lagi: `SHFileOperationW(FO_DELETE, FOF_ALLOWUNDO | FOF_SILENT |
  FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_RENAMEONCOLLISION)` — item masuk Recycle Bin asli.
- Kontrak `Trash` butuh lokasi hasil untuk undo. `SHFileOperationW` tidak melaporkannya, jadi
  lokasi dicari lewat metadata `$I` di `<drive>\$Recycle.Bin\<SID>` yang memuat **path asli
  UTF-16** (format terverifikasi Windows 11: ver u64, size u64, mtime u64, len u32 @24, nama
  @28, diakhiri NUL). Pencocokan per path asli → tahan operasi paralel (bukan sekadar
  "file `$I` yang baru muncul").
- Gotcha yang ditemukan & diuji: `SHFileOperationW` **menolak prefix verbatim `\\?\`**
  (`DE_INVALIDFILES`, code 124) → path di-strip dulu; komponen prefix `"C:"` harus digabung
  dengan root (`C:\` + `$Recycle.Bin`), bukan `join` langsung (menghasilkan `C:$Recycle.Bin`).
- Undo aplikasi tetap satu langkah: `$R` (isi asli) dipindah balik via `move_path`; sudah
  diuji end-to-end `execute(FileOp::Trash)` + `revert` (test live `#[ignore]` lulus, termasuk
  batch 2 item sekaligus).
- Smart Clean, Smart Downloads, Trash (Cmd/Ctrl+Delete), dan dev caches kini berfungsi di
  Windows. Test live tetap `#[ignore]` (menulis ke Recycle Bin pengguna).

## Yang TIDAK diklaim selesai di Windows (jujur)

~~Trash/Recycle Bin~~ (selesai — lihat tambahan di atas), clipboard file, drag keluar, drop
masuk, thumbnail, PDF, info keamanan, eject, iPhone/WPD, iCloud/OneDrive, keymap Windows
penuh, path config per-OS (masih `~/Library/...` di `Config::default_dir` — diperbaiki di
Fase 1), cache path, istilah UI. Stub tersisa mengembalikan error eksplisit, bukan perilaku
palsu.

## Tindak lanjut Fase 1 (urutan disarankan)

1. `Config::default_dir` + cache path per-OS (`%APPDATA%`/`%LOCALAPPDATA%`).
2. ~~Recycle Bin via `IFileOperation` + keputusan undo deterministik~~ — selesai via
   `SHFileOperationW` + pelacakan `$I` (lihat tambahan di atas).
3. Clipboard `CF_HDROP` + drag-out `IDropSource` (COM STA main thread).
4. Thumbnail `IShellItemImageFactory` + WIC; PDF: pilih WinRT vs PDFium (keputusan terbuka #2).
5. Atribut hidden Windows, `file_index` untuk dedup, keymap `ctrl-*` lengkap, istilah UI.
