# AGENTS.md — Panduan Agen AI untuk Digidaw Finder

> File ini adalah instruksi kerja utama untuk agen AI di repo ini.
> Dokumen teknis lengkap ada di **`docs/CONTEXT.md`**; file ini merangkum aturan,
> arsitektur, status platform, dan langkah kerja yang wajib diikuti.
>
> **Status penting:** aplikasi saat ini **hanya berjalan di macOS**. Windows adalah target
> yang harus dibangun. Jangan mengklaim dukungan Windows selesai tanpa build + test di
> Windows yang sebenarnya.

Terakhir diperbarui: 2026-12-04

---

## 1. Snapshot proyek

| Hal | Nilai |
|---|---|
| Produk | Digidaw Finder — file manager native, dual-pane |
| Bahasa | Rust, edition 2024, workspace `resolver = "3"` |
| GUI | GPUI `=0.2.2` (pin eksak, jangan di-bump tanpa ADR) |
| Binary | `digidaw-finder` (crate `digidaw-finder-app`) |
| Platform saat ini | macOS-only |
| Target platform | **macOS + Windows** |
| Build | `cargo`; helper Unix di `Makefile` |
| Test | `cargo test --workspace`; live/hardware test `#[ignore]` |
| Lint | `clippy -D warnings`, `unwrap/expect` dilarang di produksi |
| Format | `rustfmt`, `max_width = 100`, edition 2024 |
| Bahasa kode | Komentar/dokumen Indonesia; string UI yang ada Inggris—ikuti file |

Fitur utama: dua panel (hingga 4), operasi file non-destruktif + undo, Icons/List/Columns/
Gallery, pencarian nama & isi, thumbnail/PDF preview, compare & sync, rename massal,
Smart Clean, workspace, Drop Shelf, halaman developer, integrasi iPhone (macOS, belum uji
hardware).

---

## 2. Urutan membaca & hierarki kebenaran

1. `AGENTS.md` (file ini) — aturan kerja.
2. `docs/CONTEXT.md` — arsitektur, kontrak API, peta blocker, rencana Windows.
3. `docs/adr/0001-arsitektur.md` … `0011-*.md` — keputusan desain per area.
4. `docs/TASKS.md` — status fitur & milestone.
5. Kode + test — sumber kebenaran terakhir.

Saat ada konflik:

```
kode + test  >  ADR  >  docs/CONTEXT.md  >  komentar lama
```

Jangan diam-diam mengikuti dokumen yang sudah usang. Perbaiki kode/dokumen secara sadar dan
catat keputusan di ADR.

---

## 3. Perintah cepat

### macOS / Linux

```bash
make build       # build debug
make run         # build + jalankan
make run-release
make qa          # DIGIDAW_FINDER_VIEW=1 (window tidak merebut fokus)
make test        # cargo test --workspace
make check       # cargo check --workspace --all-targets
make clippy      # cargo clippy --workspace --all-targets -- -D warnings
make fmt
make fmt-check
make clean
```

### Windows (PowerShell)

```powershell
cargo build -p digidaw-finder-app --bin digidaw-finder
cargo run   -p digidaw-finder-app --bin digidaw-finder
$env:DIGIDAW_FINDER_VIEW = "1"; cargo run -p digidaw-finder-app --bin digidaw-finder
cargo test --workspace
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Prasyarat Windows: toolchain MSVC (`stable-x86_64-pc-windows-msvc`), Windows SDK,
Visual Studio Build Tools, DirectX/D3D11. Jangan cross-compile GPUI dari macOS.

### QA / screenshot hooks

- `DIGIDAW_FINDER_VIEW=1` — window pop-up, tidak merebut fokus, tidak menyimpan config.
- `DIGIDAW_FINDER_DIR`, `DIGIDAW_FINDER_DIR2` — folder awal panel.
- `DIGIDAW_FINDER_MODE`, `_MENU`, `_FILE`, `_CURSOR` — hook tampilan/screenshot.
- `DIGIDAW_FINDER_RENAME_FIND`, `_RENAME_REPLACE`, `_RENAME_TEMPLATE` — isi modal rename.
- `DIGIDAW_FINDER_TRACE` — tracing.
- `DIGIDAW_FINDER_APPEARANCE` — paksa tema terang/gelap.
- `DIGIDAW_FINDER_EJECT` — volume untuk test eject live.

---

## 4. Arsitektur & aturan dependensi

| Crate | Peran | Catatan |
|---|---|---|
| `digidaw-finder-core` | Domain, operasi file, undo, history, config, reducer | **Tidak boleh** GPUI/API OS |
| `digidaw-finder-index` | Scan, watcher, indeks nama, cari isi, dupes, compare, dev/agents, web preview | Tidak boleh GPUI |
| `digidaw-finder-platform` | Trash, clipboard, drag, eject, preview, system info, device | **Satu-satunya** tempat `cfg(target_os)` dan API OS |
| `digidaw-finder-ui` | GPUI views, actions/keymap, theme, halaman fitur | Memanggil facade platform |
| `digidaw-finder-app` | Wiring `Application`, config, Scanner, trash, menu, window | Tanpa logika domain |

Arah dependensi:

```
app -> ui -> index -> core
        \-> platform -> core
```

Aturan:

1. `core` & `index` bebas GPUI dan bebas OS.
2. API OS hanya di `platform`.
3. UI memanggil facade platform; jangan menyebar `cfg(windows)` ke UI.
4. `app` hanya merakit; jangan menaruh logika bisnis di sana.
5. Modul Rust memakai underscore (`digidaw_finder_core`), paket memakai hyphen.

### Alur state

```
input (keymap/menu/click)
  -> Action
  -> AppState::update(Action) -> Vec<Effect>   // murni, di core
  -> UI menjalankan Effect (I/O/async)
  -> hasil async mengirim Action::*Finished
  -> reducer lagi
```

- Reducer: `crates/digidaw-finder-core/src/state.rs`.
- Handler Effect: `crates/digidaw-finder-ui/src/main_view.rs` dan modul UI terkait.
- Jangan menaruh logika domain di handler; handler hanya I/O lalu kirim Action.
- Efek platform dipetakan ke facade, bukan `cfg` di UI.

### Threading

- UI/GPUI hanya di main thread.
- Scan, operasi file, indeks, compare, cleanup, preview berat → pool `scanner`/`previews`.
- Wajib main thread (macOS): `system::displays()`, `start_file_drag`, `DeviceBrowser::start`.
- Blocking, panggil dari pool: `pdf_page_count`, `render_pdf_page`, `quicklook_thumbnail`,
  `system::security_status`, `volume_capacity`, `battery`, `memory`, `summary`.
- Windows: clipboard, drag/drop, shell/COM, enumerasi monitor juga main-thread/STA.

---

## 5. Invariant yang tidak boleh dilanggar

1. **Tidak pernah menimpa file.** Konflik nama → "Keep Both" (`unique_child`).
2. **Tidak pernah menghapus permanen.** Lewat Trash/Recycle Bin, harus bisa di-undo. Satu-satunya
   pengecualian: **Empty Trash** (ADR 0014), hanya isi folder Trash (`is_trash_dir`), selalu lewat
   dialog konfirmasi, dan dilabeli tidak bisa di-undo.
3. **Satu operasi logis = satu `UndoRecord`.** Batch (rename massal, sync, import) harus
   bisa dibatalkan sebagai satu langkah.
4. **Move lintas volume** = copy lalu trash sumber; kegagalan parsial dibersihkan.
5. **Undo copy** = trash salinan; **undo trash** = pulihkan dari lokasi trash.
6. **Undo mkdir** menolak folder tidak kosong.
7. **Tanpa shell.** Path absolut + argumen terpisah; `{path}` diganti sebagai satu argumen.
8. **No-overwrite rename/copy.** macOS: `renamex_np(RENAME_EXCL)` / `copyfile(COPYFILE_CLONE)`.
   Windows: `MoveFileW` tanpa replace / `CopyFileW(..., TRUE)` (lihat §6.3).
9. **Gunakan `PathBuf`**, jangan hardcode `/` atau `\`.
10. **I/O berat di luar UI thread.**

---

## 6. Status platform & prioritas Windows

### 6.1 Ringkasan status

| Kemampuan | macOS | Windows |
|---|---|---|
| Build workspace | ✅ | ❌ |
| Trash / Recycle Bin | ✅ | ❌ |
| Clipboard file | ✅ | ❌ |
| Drag keluar / drop masuk | ✅ / ✅ | ❌ / ⚠️ |
| Thumbnail & PDF | ✅ | ❌ |
| Info sistem / baterai / keamanan | ✅ | ❌ |
| Volume & eject | ✅ | ❌ |
| Config/cache/font/keymap | ✅ macOS | ❌ |
| Watcher / scan / compare | ✅ | ⚠️ (portabel, belum diuji) |

Detail per fitur dan per file ada di `docs/CONTEXT.md` §2 dan §10.

### 6.2 Prioritas: Fase 0 — buat Windows compile

Kerjakan ini dulu, sebelum fitur:

1. **Platform crate**: tambah `pub mod windows` + ekspor paralel di `platform/src/lib.rs`.
2. **Asumsi Unix**:
   - `core/src/ops.rs` — `same_file` (`dev`/`ino`).
   - `core/src/search.rs` — `disk_space` (`statvfs`).
   - `core/src/sys.rs` — `copy_noreplace` fallback symlink Unix; `cpath`.
   - `index/src/clean.rs`, `dupes.rs`, `dev.rs` — `std::os::unix`.
3. **Test Unix**: gate/portable helper untuk symlink & `PermissionsExt`
   (`core/ops.rs`, `core/sys.rs`, `core/volumes.rs`, `core/node.rs`, `core/list.rs`,
   `ui/markdown_view.rs`).
4. **GPUI**: aktifkan fitur `windows-manifest` (saat ini mati karena
   `default-features = false`), lalu update ADR 0002.
5. **Dependency Windows**: tambah `[target.'cfg(target_os = "windows")'.dependencies]`
   (crate `windows` + fitur Win32 yang dibutuhkan).
6. **Pastikan** `cargo check --workspace --all-targets` lulus di Windows.

### 6.3 Jebakan Windows yang wajib diingat

- **`std::fs::rename` di Windows menimpa tujuan.** Untuk no-overwrite pakai `MoveFileW` /
  `MoveFileExW` tanpa `MOVEFILE_REPLACE_EXISTING`; tangani `ERROR_ALREADY_EXISTS` dan
  `ERROR_NOT_SAME_DEVICE`.
- **`CopyFileW(from, to, TRUE)`** untuk copy no-overwrite.
- **Atomic save config** butuh `ReplaceFileW` / `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`.
- **Symlink** Windows butuh `symlink_file`/`symlink_dir` + privilege/Developer Mode.
- **Nama file** case-insensitive; karakter terlarang `<>:"/\|?*`; nama reserved
  `CON`, `PRN`, `AUX`, `NUL`, `COM1`… harus ditolak.
- **Path** bisa panjang; tangani `\\?\` atau error dengan jelas.
- **File lock**: rename/hapus file yang sedang dibuka akan gagal; tampilkan error jelas.
- **COM apartment**: `CoInitializeEx(COINIT_APARTMENTTHREADED)` untuk clipboard/drag/shell.
- **Clipboard**: `CF_HDROP` via `DROPFILES` + `SetClipboardData`; retry jika dikunci.
- **Drag**: `IDropSource` + `IDataObject` + `DoDragDrop`; hanya `DROPEFFECT_COPY`.
- **Eject**: `DeviceIoControl(IOCTL_STORAGE_EJECT_MEDIA)` setelah lock/dismount volume.
- **Font**: jangan load `/System/Library/Fonts/SFNSMono.ttf`; pakai Segoe UI/Cascadia Mono.
- **Keymap**: `cmd-*` tidak otomatis Ctrl di Windows; tambah binding `ctrl-*` untuk semua
  aksi utama (lihat `docs/CONTEXT.md` §8.5).

### 6.4 Pemetaan singkat macOS → Windows

| Kemampuan | macOS | Windows |
|---|---|---|
| Trash | `NSFileManager` | `IFileOperation` / `SHFileOperationW` + `FOF_ALLOWUNDO` |
| Clipboard | `NSPasteboard` | `CF_HDROP` |
| Drag | `NSDraggingSource` | `IDropSource` + `DoDragDrop` |
| Thumbnail | Quick Look | `IShellItemImageFactory` / WIC |
| PDF | PDFKit | WinRT `PdfDocument` / PDFium |
| Volume | `/Volumes` | `GetLogicalDrives` + `GetDriveTypeW` |
| Kapasitas | `statfs` | `GetDiskFreeSpaceExW` |
| Memori | `host_statistics64` | `GlobalMemoryStatusEx` |
| Baterai | IOKit | `GetSystemPowerStatus` + WMI |
| Display | `NSScreen` | `EnumDisplayMonitors` + DPI API |
| Device | ImageCaptureCore | WPD/MTP atau `Unsupported` |
| Open with | `/usr/bin/open -a` | `ShellExecuteW` / `explorer.exe` |
| Config | `~/Library/Application Support` | `%APPDATA%` |
| Cache | `~/Library/Caches` | `%LOCALAPPDATA%\DigidawFinder\Cache` |

Tabel lengkap + catatan implementasi: `docs/CONTEXT.md` §8.4.

---

## 7. Konvensi kode & test

- Format: `cargo fmt --all`; `max_width = 100`; edition 2024.
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`.
- `unwrap`/`expect` hanya boleh di test (`clippy.toml` mengizinkan).
- Error library: `thiserror`; error aplikasi: `anyhow`.
- Test memakai `tempfile`; jangan menyentuh data pengguna.
- Test live/hardware/network diberi `#[ignore]` dan didokumentasikan.
- Test platform macOS digerbang oleh modul `macos`; tambahkan test Windows terpisah.
- Jangan menambah dependency berat tanpa alasan dan catatan ADR.
- Jangan mengubah pin GPUI tanpa membaca diff + update ADR 0002.
- Komentar/dokumen Indonesia; string UI ikuti bahasa file yang disentuh (saat ini Inggris).

Test `#[ignore]` yang ada: `live_eject`, `bench_home_index`, `live_link_preview`,
`live_agents_report`, `live_home_report`, `live_dev_report`.

---

## 8. Alur kerja agen

### Sebelum mengubah kode

1. Baca `docs/CONTEXT.md` bagian yang relevan + ADR terkait.
2. Cari implementasi & test yang ada (`grep`/`rg`) sebelum menambah file.
3. Tentukan lapisan: core? index? platform? ui? jangan mencampur.
4. Jika menyentuh OS: tentukan perilaku macOS **dan** Windows sejak awal.

### Saat mengubah kode

1. Mulai dari domain (core) + test murni.
2. Tambah kontrak platform (trait/fungsi) dengan nama netral.
3. Implementasi macOS dan Windows di `platform`, atau `Unsupported` eksplisit.
4. Wiring UI lewat Action/Effect; jangan panggil OS langsung.
5. Tambah keybinding macOS + Windows.
6. Jaga perubahan tetap kecil dan konsisten dengan pola sekitar.

### Setelah selesai

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`
4. `cargo build -p digidaw-finder-app --bin digidaw-finder`
5. Untuk perubahan platform: build/test juga di Windows.
6. Update `docs/TASKS.md` dan dokumen/ADR terkait.

**Definition of done:** kode + test lulus di target yang relevan, tidak melanggar invariant,
dokumentasi diperbarui, dan tidak ada klaim platform yang belum diverifikasi.

---

## 9. Do / Don't

### Lakukan

- Baca ADR sebelum mengubah arsitektur.
- Jaga `core`/`index` bebas GPUI & OS.
- Taruh kode OS hanya di `platform`.
- Pertahankan Action → reducer → Effect.
- Pertahankan no-overwrite, no-permanent-delete, satu undo per operasi.
- Gunakan `PathBuf`, API tanpa shell, dan I/O di luar UI thread.
- Hormati main-thread/STA untuk clipboard, drag, shell, monitor.
- Uji macOS + Windows; perbarui dokumentasi.

### Jangan

- Jangan menambah `cfg(windows)` acak di `ui`/`core`.
- Jangan memanggil API Apple di luar `platform`.
- Jangan menaruh logika bisnis di `app`/handler UI.
- Jangan membaca file besar atau menjalankan proses berat di UI thread.
- Jangan memakai `unwrap`/`expect` di produksi.
- Jangan menganggap `std::fs::rename` Windows tidak menimpa.
- Jangan menghapus file pengguna permanen (kecuali Empty Trash, ADR 0014).
- Jangan menyalin path/config macOS ke Windows tanpa padanan.
- Jangan mengklaim fitur Windows selesai hanya karena compile.

---

## 10. Peta file penting

| Path | Isi |
|---|---|
| `docs/CONTEXT.md` | Konteks teknis lengkap, kontrak platform, rencana Windows |
| `docs/TASKS.md` | Status fitur & milestone |
| `docs/adr/0001-arsitektur.md` | Arah dependensi, error, state |
| `docs/adr/0002-gpui.md` | Pin GPUI, fitur, jembatan window |
| `docs/adr/0003-state-dan-operasi-file.md` | Reducer, no-overwrite, undo |
| `docs/adr/0004-layout-workspace-drop-shelf.md` | Layout, workspace, drop shelf, volume |
| `docs/adr/0005-pencarian-dan-pratinjau.md` | Indeks, watcher, preview |
| `docs/adr/0006-pembersihan-dan-info-sistem.md` | Smart Clean, FDA, info sistem |
| `docs/adr/0007-fitur-developer.md` | Open tools, dev caches, bookmarks |
| `docs/adr/0008-sistem-desain.md` | Tema, font, QA hooks |
| `docs/adr/0009-ai-agents.md` | Halaman agen/MCP |
| `docs/adr/0010-iphone-import.md` | ImageCaptureCore, impor |
| `docs/adr/0011-bandingkan-dan-rename-massal.md` | Compare/sync, batch rename |
| `core/src/state.rs` | `Action`, `Effect`, reducer |
| `core/src/ops.rs` | Copy/move/rename/mkdir/trash |
| `core/src/sys.rs` | Primitif rename/copy no-overwrite |
| `core/src/config.rs` | Path config, sidebar/tool default |
| `platform/src/lib.rs` | Facade platform |
| `platform/src/macos/` | Implementasi macOS |
| `ui/src/main_view.rs` | Handler Effect, window, drag |
| `ui/src/keymap.rs` | Actions & keybindings |
| `ui/src/previews.rs` | Thumbnail & preview |
| `ui/src/theme.rs` | Font & token desain |
| `index/src/scan.rs` | Scan async |
| `index/src/watch.rs` | Watcher |
| `index/src/names.rs` | Indeks nama |
| `index/src/dupes.rs` | Duplikat |

---

## 11. Keputusan terbuka

Sebelum implementasi besar Windows, jawab dan catat di ADR baru
(`docs/adr/0012-windows.md`):

1. Trash: Recycle Bin asli vs trash internal untuk undo deterministik?
2. PDF: WinRT `PdfDocument` vs PDFium?
3. Device/iPhone: WPD penuh vs `Unsupported` + UI menyembunyikan?
4. Trait core untuk clipboard/preview/system, atau cukup facade?
5. `dirs`/`directories` vs helper env sendiri?
6. OneDrive: padanan iCloud atau fitur macOS-only?
7. Minimum Windows 10/11; x64 saja atau arm64?
8. Packaging: MSIX vs WiX vs NSIS; code signing?
9. Keymap: Ctrl-only atau dukung Cmd + Ctrl?
10. Migrasi config lama `FileOS` → `DigidawFinder`?

---

## 12. Ringkasan satu paragraf

Digidaw Finder adalah file manager Rust + GPUI 0.2.2 yang saat ini macOS-only. Domain di
`core` memisahkan operasi file, undo, dan reducer; `platform` membungkus API Apple; `ui`
memanggil facade platform. Untuk Windows, jangan menaruh `cfg(windows)` di UI: selesaikan
asumsi Unix di `core`/`index`, buat `platform/windows` dengan kontrak yang sama (atau trait
netral), lalu implementasikan trash/Recycle Bin, clipboard `CF_HDROP`, drag/drop, preview,
info sistem, volume/eject, path config, font, dan keymap secara bertahap. Pertahankan
semantik no-overwrite, no-permanent-delete, satu undo per operasi, tanpa shell, dan I/O di
luar UI thread. Uji di macOS **dan** Windows sebelum menutup milestone.

> Detail lebih dalam selalu ada di **`docs/CONTEXT.md`**.
