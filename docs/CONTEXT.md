# Digidaw Finder — Konteks Teknis untuk Agen AI

> Dokumen ini adalah peta kerja untuk agen AI dan developer yang akan mengubah
> **Digidaw Finder**. Fokusnya: arsitektur, kontrak antar-lapisan, status platform
> **macOS + Windows**, blocker yang sudah diketahui, dan aturan yang tidak boleh dilanggar.
>
> **Penting:** kode saat ini **hanya berjalan di macOS**. Windows adalah target yang harus
> dibangun, bukan fitur yang sudah ada. Jangan menganggap `cargo build` di Windows sudah lulus.
>
> Dokumen ini hidup. Jika arsitektur berubah, perbarui file ini dan ADR terkait.
> Nomor baris bisa bergeser; utamakan nama file + nama simbol saat mencari.

Terakhir diperbarui: 2026-12-04
Lokasi kanonik: `docs/CONTEXT.md` (detail) + `AGENTS.md` (ringkasan aturan untuk agen).

---

## 0. Cara memakai dokumen ini

Urutan membaca yang disarankan:

1. `AGENTS.md` — aturan keras yang harus dipatuhi.
2. Dokumen ini — arsitektur, kontrak, peta blocker.
3. `docs/adr/0001-arsitektur.md` … `0011-*.md` — keputusan desain per area.
4. `docs/TASKS.md` — status fitur dan milestone.
5. Kode — sumber kebenaran terakhir.

Hierarki kebenaran saat ada konflik:

```
kode + test  >  ADR  >  dokumen ini  >  komentar lama
```

Jika menemukan dokumen yang bertentangan dengan kode, jangan diam-diam mengikuti dokumen;
perbaiki dokumen atau kode secara sadar dan catat di ADR.

---

## 1. Ringkasan produk

**Digidaw Finder** adalah file manager native, dual-pane, untuk macOS dan Windows
(target). Fitur utama:

- Dua panel (hingga 4 panel) dengan navigasi keyboard, history, dan sort.
- Operasi file non-destruktif: copy, move, rename, mkdir, trash/Recycle Bin, undo/redo.
- Mode tampilan Icons / List / Columns / Gallery, tree di mode List.
- Pencarian nama (indeks di memori) dan pencarian isi file teks.
- Pratinjau: gambar, teks, PDF, thumbnail sistem (Quick Look di macOS).
- Perbandingan & sinkronisasi dua folder, rename massal.
- Smart Downloads / Smart Clean, informasi sistem.
- Workspace (kumpulan referensi path), Drop Shelf, drag & drop ke aplikasi lain.
- Halaman developer: Git, cache developer, paket terpasang, Markdown, bookmarks.
- Integrasi iPhone/kamera (macOS; belum diuji dengan perangkat nyata).

Aplikasi adalah GUI native berbasis **GPUI 0.2.2** yang di-pin eksak. Logika domain harus
tetap bisa diuji tanpa GUI.

---

## 2. Status platform (jujur, per fitur)

Legenda: ✅ ada & teruji, ⚠️ ada tapi terbatas/belum teruji, ❌ belum ada.

| Kemampuan | macOS | Windows | Catatan singkat |
|---|---|---|---|
| Build workspace | ✅ | ✅ Fase 0 | check/clippy/test/build hijau di Windows 11 x64 (ADR 0012, 2026-12-04) |
| Trash / Recycle Bin | ✅ | ✅ | Windows `SHFileOperationW(FOF_ALLOWUNDO)` + pelacakan `$I` untuk undo (ADR 0012); satu undo per batch |
| Clipboard file (copy/paste) | ✅ | ❌ | macOS `NSPasteboard`; Windows stub (`CF_HDROP` = Fase 1) |
| Drag file keluar | ✅ | ❌ | macOS `NSDraggingSource`; Windows stub (`IDropSource`/`DoDragDrop` = Fase 1) |
| Drop file masuk | ✅ (GPUI) | ⚠️ | Dukungan drop GPUI di Windows harus diverifikasi |
| Thumbnail | ✅ Quick Look | ❌ | Windows stub (`IShellItemImageFactory`/WIC = Fase 1) |
| Pratinjau PDF | ✅ PDFKit | ❌ | Windows stub (PDFium vs WinRT = keputusan terbuka) |
| Info sistem (About) | ✅ | ⚠️ | Windows live: memori, baterai, kapasitas, monitor, versi OS; keamanan `None` jujur |
| Baterai | ✅ IOKit | ⚠️ | Windows `GetSystemPowerStatus`; health/siklus butuh WMI (Fase 1) |
| Keamanan (SIP/FileVault/Gatekeeper/Firewall) | ✅ | ❌ | Tidak punya padanan semantik; Windows `None` |
| Full Disk Access | ✅ | ❌ | Windows tidak punya konsep; `has_full_disk_access` = `true` (banner disembunyikan) |
| Volume & eject | ✅ `/Volumes` | ❌ | Windows stub (`DeviceIoControl` = Fase 1); daftar volume masih `/Volumes` |
| iCloud Drive | ✅ | ❌ | Windows: OneDrive (opsional) |
| iPhone/kamera | ⚠️ belum uji hardware | ❌ | Windows stub `Unsupported` (WPD = Fase 1, bisa tetap disembunyikan) |
| Config & cache path | ✅ macOS | ❌ | Masih hardcode `~/Library/...` (Fase 1) |
| Font & tema | ✅ SF Pro/SF Mono | ✅ | Segoe UI + Consolas via DirectWrite (ADR 0012) |
| Keybinding | ✅ Cmd | ⚠️ | `cmd-*` dipetakan GPUI ke Ctrl; audit binding Windows penuh = Fase 3 |
| Watcher file | ✅ FSEvents | ⚠️ | `notify` mendukung Windows, belum diuji perilaku penuh |
| Scan/index/cari | ✅ | ✅ | Fase 0 selesai; test hijau di Windows |
| Compare/sync/rename massal | ✅ | ✅ (logic) | Portabel; eksekusi file via sys.rs no-overwrite Windows |
| Markdown viewer/editor | ✅ | ⚠️ | Logic portabel; atomic save + permission digate per OS |
| Git & dev caches | ✅ | ❌ | Banyak konsep/path khusus macOS |

**Kesimpulan status:** Fase 0 Windows **selesai** (2026-12-04):
workspace compile, test hijau, dan aplikasi berjalan di Windows; primitif file no-overwrite
sudah native Win32. Yang belum: fitur platform Windows (Recycle Bin, clipboard, drag,
thumbnail, PDF, eject, WPD), path config/cache per-OS, dan keymap/istilah Windows —
semuanya stub eksplisit yang jujur melaporkan belum didukung. Rencana: ADR 0012.

---

## 3. Peta workspace & crate

Workspace Cargo di root (`Cargo.toml`), `resolver = "3"`, `members = ["crates/*"]`,
edition 2024.

| Crate | Peran | Boleh bergantung pada | Catatan platform |
|---|---|---|---|
| `digidaw-finder-core` | Model domain, operasi file, undo, history, config, reducer state | std, serde, thiserror, chrono, regex, libc | **Tidak boleh** bergantung pada GPUI atau platform. Trait platform (`Trash`) didefinisikan di sini |
| `digidaw-finder-index` | I/O async: scan, watcher, indeks nama, cari isi, duplikat, cleanup scan, compare, dev caches, agents, web preview | core | Tidak boleh bergantung pada GPUI |
| `digidaw-finder-platform` | Integrasi OS: trash, clipboard, drag, eject, preview, info sistem, device | core | Satu-satunya tempat `cfg(target_os)` dan API OS |
| `digidaw-finder-ui` | View GPUI, actions/keymap, theme, halaman fitur, preview cache | core, index, platform, gpui | Saat ini memanggil API platform langsung (lihat §7.2) |
| `digidaw-finder-app` | Wiring: `Application`, config, Scanner, trash, menu, window | semua | Hanya titik masuk, bukan tempat logika |

Aturan arah dependensi:

```
app -> ui -> index -> core
        \-> platform -> core
```

- `core` dan `index` **tidak boleh** tahu macOS/Windows/GPUI.
- `platform` mengimplementasikan trait/kontrak yang dibutuhkan core/UI.
- `ui` seharusnya memanggil **facade platform**, bukan API OS langsung.
- `app` hanya merakit dependensi dan membuka window.

Nama modul Rust memakai underscore: `digidaw_finder_core`, `digidaw_finder_index`,
`digidaw_finder_platform`, `digidaw_finder_ui`. Nama paket memakai hyphen.

Binary: `digidaw-finder` (dari `digidaw-finder-app`).

---

## 4. Stack, versi, dan konfigurasi build

### 4.1 Toolchain & workspace

- Rust stable, edition **2024** (butuh Rust ≥ 1.85; ADR 0001 mencatat versi saat proyek dibuat).
- `rustfmt.toml`: `edition = "2024"`, `max_width = 100`.
- `clippy.toml`: `allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`.
- Lint workspace: `unwrap_used = "warn"`, `expect_used = "warn"`.
- Milestone wajib: `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`, `cargo run`.
- Tidak ada CI di repo saat ini; jika menambah, gunakan matrix macOS + Windows.

### 4.2 Dependensi kunci

Root `Cargo.toml`:

```toml
gpui = { version = "=0.2.2", default-features = false, features = ["font-kit", "runtime_shaders"] }
anyhow = "1"
thiserror = "2"
libc = "0.2"
serde = { version = "1", features = ["derive"] }
toml = "0.9"
tempfile = "3"
```

- GPUI **di-pin eksak**. Jangan bump tanpa membaca diff dan memperbarui ADR 0002.
- `default-features = false` mematikan `windows-manifest` milik GPUI. Untuk Windows,
  fitur itu kemungkinan perlu diaktifkan (lihat §8.6). `runtime_shaders` relevan untuk
  macOS tanpa Xcode; di Windows fitur ini kosong/tidak berbahaya.
- Tidak ada `winit`; GPUI 0.2.2 memakai backend platform sendiri.
- GPUI sudah punya backend Windows (`gpui-0.2.2/src/platform/windows/`) dengan Direct3D 11 /
  DirectComposition. Jadi framework GUI bukan blocker utama; kode aplikasi yang blocker.

Per crate (ringkas):

- `core`: `chrono`, `regex`, `libc`, `serde`, `thiserror`, `toml`; dev `tempfile`.
- `index`: `blake3`, `futures-channel`, `git2`, `ignore`, `notify`, `notify-debouncer-mini`,
  `parking_lot`, `rayon`, `serde`, `serde_json`, `thiserror`, `ureq`; dev `tempfile`.
- `platform`: `core`, `libc`, `raw-window-handle 0.6`, `thiserror`; dev `tempfile`.
  Semua framework Apple ada di `[target.'cfg(target_os = "macos")'.dependencies]`.
- `ui`: `anyhow`, `chrono`, `futures`, `gpui`, `parking_lot`, `pulldown-cmark`,
  `unicode-segmentation`; dev `tempfile`.

### 4.3 Command build/run (macOS/Linux)

Makefile di root:

```bash
make            # build debug
make build      # cargo build -p digidaw-finder-app --bin digidaw-finder
make release    # build release
make run        # build + jalankan
make run-release
make qa         # DIGIDAW_FINDER_VIEW=1 (window tidak merebut fokus)
make test       # cargo test --workspace
make check      # cargo check --workspace --all-targets
make clippy     # cargo clippy --workspace --all-targets -- -D warnings
make fmt
make fmt-check
make clean
```

Di Windows, `make` biasanya tidak tersedia. Gunakan perintah Cargo langsung (PowerShell):

```powershell
cargo build -p digidaw-finder-app --bin digidaw-finder
cargo run   -p digidaw-finder-app --bin digidaw-finder
$env:DIGIDAW_FINDER_VIEW = "1"; cargo run -p digidaw-finder-app --bin digidaw-finder
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Prasyarat Windows: toolchain MSVC (`stable-x86_64-pc-windows-msvc`), Windows SDK,
DirectX/D3D11 (bagian dari Windows), dan Visual Studio Build Tools. Cross-compile dari macOS
tidak didukung untuk GPUI; bangun di mesin/CI Windows.

---

## 5. Alur runtime aplikasi

### 5.1 Startup (`crates/digidaw-finder-app/src/main.rs`)

1. `Application::new().with_assets(digidaw_finder_ui::Assets)` — aset SVG di `ui/assets/icons`.
2. `theme::load_fonts(cx)` + set global `MonoFont`.
3. Buat dua `Scanner` (pool I/O): `scanner` dan `previews`.
4. `Config::default_path()` → `Config::load` (tidak pernah gagal; file rusak → cadangan).
5. `bind_keys(cx, &config.open_tools)`; kumpulkan shortcut tidak valid sebagai warning.
6. `cx.set_menus(...)`.
7. `Services { scanner, previews, trash: Arc::new(MacTrash), config_path }`.
8. Buka window `MainView`, ukuran 1280×780; QA mode memakai `WindowKind::PopUp` dan tidak
   mengambil fokus.
9. Saat window utama ditutup → `cx.quit()`.

`Services` didefinisikan di `ui/src/main_view.rs`:

```rust
pub struct Services {
    pub scanner: Scanner,       // scan, operasi file, indeks, pencarian
    pub previews: Scanner,      // thumbnail & pratinjau (pool terpisah)
    pub trash: Arc<dyn Trash>,  // implementasi platform
    pub config_path: Option<PathBuf>,
}
```

### 5.2 Alur state: Action → reducer → Effect

Satu-satunya jalur perubahan state:

```
input (keymap/menu/click)
  -> Action
  -> AppState::update(Action) -> Vec<Effect>   // murni, di core
  -> UI menjalankan Effect (I/O/async)
  -> hasil async mengirim Action::*Finished
  -> reducer lagi
```

- Reducer ada di `core/src/state.rs` dan **murni** (tanpa disk/UI).
- Efek didefinisikan di `core/src/state.rs` (`enum Effect`), antara lain:
  `Scan`, `ScanChildren`, `Watch`, `Run(FileOp)`, `CompareFolders`, `WritePasteboard`,
  `Revert`, `Open`, `SaveConfig`, `CheckWorkspace`, `SearchNames`, `SearchContent`,
  `LoadHome`, `PlanDownloads`, `ScanClean`, `ScanUsage`, `OpenUrl`, `LoadAbout`, `Launch`,
  `ScanDevCaches`, `LoadInstalled`, `LoadAgents`, `WatchDevices`, `Eject`,
  `FetchLinkPreview`, `LoadMarkdown`, `ShowShelf`, dll.
- Handler efek ada di `ui/src/main_view.rs` (dan modul UI terkait). Jangan menaruh logika
  domain di handler; handler hanya menjalankan I/O dan mengirim Action hasil.
- Efek yang butuh OS harus dipetakan ke facade platform, bukan `cfg` di UI.

### 5.3 Threading & main-thread rules

- UI/GPUI hanya di main thread.
- Scan, operasi file, indeks, compare, cleanup, preview berat → `scanner`/`previews` pool
  (rayon/background executor). **Jangan** baca disk besar di UI thread.
- Wajib main thread (macOS saat ini):
  - `platform::system::displays()` (`NSScreen`).
  - `platform::start_file_drag(...)`.
  - `DeviceBrowser::start(...)`.
- Blocking, panggil dari pool:
  - `pdf_page_count`, `render_pdf_page`, `quicklook_thumbnail` (timeout Quick Look 10 dtk).
  - `system::security_status()` (bisa sampai 5 dtk).
  - `volume_capacity`, `battery`, `memory`, `summary`.
- Windows: clipboard, drag/drop, COM shell, dan enumerasi monitor juga main-thread/STA.
  Dokumentasikan kontrak yang sama agar call site UI tidak berubah.

---

## 6. Model domain & invariant (core)

### 6.1 Tipe penting

- `FsNode` (`core/src/node.rs`): path, nama, ukuran, mtime, `FileKind`, `is_dir`, hidden.
  `FileKind` diturunkan dari ekstensi/UTI sederhana; `.app` dianggap Application (dibuka,
  bukan dimasuki).
- `Trash` (`core/src/trash.rs`): trait `fn trash(&self, path: &Path) -> Result<PathBuf>`
  mengembalikan lokasi setelah dipindahkan (untuk undo). Implementasi palsu dipakai test.
- `FileOp`, `Outcome`, `UndoRecord`, `UndoStack` (`core/src/ops.rs`, `undo.rs`).
- `History` back/forward per panel (`core/src/history.rs`).
- `Config` + `Loaded` (`core/src/config.rs`).
- `Volume`, `list_volumes`, `icloud_drive` (`core/src/volumes.rs`).
- `AppState`, `Action`, `Effect`, `FileClipboard` (`core/src/state.rs`).

### 6.2 Semantik operasi file yang WAJIB dipertahankan

Dari ADR 0003 dan ADR 0011:

1. **Tidak pernah menimpa file yang sudah ada.** Konflik nama → "Keep Both" (`unique_child`).
2. **Tidak pernah menghapus permanen.** Semua penghapusan lewat Trash/Recycle Bin dan bisa
   di-undo.
3. **Satu operasi logis = satu `UndoRecord`.** Batch (rename massal, sync, import) harus
   bisa dibatalkan sebagai satu langkah.
4. **Move lintas volume** = copy lalu trash sumber; kegagalan parsial dibersihkan.
5. **Undo copy** = trash salinan. **Undo trash** = pulihkan dari lokasi trash.
6. **Undo mkdir** menolak folder tidak kosong.
7. **Tidak ada shell.** Program dijalankan dengan path absolut + argumen terpisah; `{path}`
   diganti sebagai satu argumen utuh.
8. **Tidak ada overwrite saat rename/copy**: macOS memakai `renamex_np(RENAME_EXCL)` dan
   `copyfile(COPYFILE_CLONE)`; Windows wajib memakai API yang setara (lihat §8.4).

### 6.3 Pencarian & indeks

- Indeks nama di memori dari root (Home), mengecualikan `~/Library`/bundle; update dari
  watcher.
- Pencarian isi hanya file teks, deteksi biner, batas ukuran, hasil streaming, bisa dibatalkan.
- Watcher: `notify` (FSEvents di macOS, `ReadDirectoryChangesW` di Windows).
- Duplikat: ukuran → hash parsial → blake3 penuh, paralel, bisa dibatalkan.

---

## 7. Kontrak platform saat ini (macOS)

### 7.1 API yang diekspor (`crates/digidaw-finder-platform/src/lib.rs`)

Seluruh item digerbang `#[cfg(target_os = "macos")]`; di Windows crate ini **kosong**.

```rust
pub mod macos;

pub use macos::drag::{DragError, start_file_drag};
pub use macos::eject::eject_volume;
pub use macos::iphone::{DeviceBrowser, DeviceError, DeviceEvent};
pub use macos::pasteboard::{read_file_paths, write_file_paths};
pub use macos::preview::{PreviewError, pdf_page_count, quicklook_thumbnail, render_pdf_page};
pub use macos::system; // modul
pub use macos::trash::MacTrash;
```

Signature publik:

```rust
// drag.rs
pub enum DragError { NotMainThread, NoView, NoMouseEvent, Empty }
pub fn start_file_drag(window: &impl HasWindowHandle, paths: &[PathBuf]) -> Result<(), DragError>;

// eject.rs
pub fn eject_volume(path: &Path) -> Result<(), String>;

// pasteboard.rs
pub fn write_file_paths(paths: &[PathBuf]) -> bool;
pub fn read_file_paths() -> Vec<PathBuf>;

// preview.rs
pub enum PreviewError { InvalidPath, Unreadable, NoSuchPage(usize), Encode, Unavailable(String), Timeout }
pub fn pdf_page_count(path: &Path) -> Result<usize, PreviewError>;
pub fn render_pdf_page(path: &Path, index: usize, max_side: f64) -> Result<Vec<u8>, PreviewError>;
pub fn quicklook_thumbnail(path: &Path, side: f64, scale: f64) -> Result<Vec<u8>, PreviewError>;

// trash.rs
pub struct MacTrash;
impl Trash for MacTrash { fn trash(&self, path: &Path) -> Result<PathBuf>; }

// iphone.rs
pub enum DeviceError { NotMainThread, Gone, NoSuchItem }
pub enum DeviceEvent {
    Added { id: u64, name: String },
    Removed { id: u64 },
    SessionFailed { id: u64, message: String },
    CatalogReady { id: u64, items: Vec<MediaItem> },
    Downloaded { id: u64, index: usize, result: Result<PathBuf, String> },
}
pub struct DeviceBrowser;
impl DeviceBrowser {
    pub fn start(on_event: impl Fn(DeviceEvent) + 'static) -> Result<Self, DeviceError>;
    pub fn download(&self, id: u64, index: usize, dir: &Path, file_name: &str) -> Result<(), DeviceError>;
    pub fn connected(&self) -> usize;
}
```

Modul `system` mengekspor:

```rust
pub struct MacSummary { pub model: Option<String>, pub chip: Option<String>, pub os_version: Option<String> }
pub struct MemoryInfo { pub total: Option<u64>, pub used: Option<u64> }
pub struct BatteryInfo {
    pub charge_percent: Option<u32>, pub cycle_count: Option<u32>, pub health_percent: Option<u32>,
    pub charging: Option<bool>, pub on_power_adapter: Option<bool>,
}
pub struct VolumeCapacity {
    pub total: Option<u64>, pub available: Option<u64>,
    pub available_for_important_usage: Option<u64>,
}
pub struct DisplayInfo { pub name: String, pub width: f64, pub height: f64, pub scale: f64 }
pub struct SecurityStatus {
    pub sip: Option<bool>, pub filevault: Option<bool>,
    pub gatekeeper: Option<bool>, pub firewall: Option<bool>,
}

pub fn summary() -> MacSummary;
pub fn memory() -> MemoryInfo;
pub fn battery() -> Option<BatteryInfo>;
pub fn volume_capacity(path: &Path) -> Option<VolumeCapacity>;
pub fn displays() -> Vec<DisplayInfo>;               // main thread (NSScreen)
pub fn parse_on_off(output: &str) -> Option<bool>;
pub fn security_status() -> SecurityStatus;          // blocking ≤ 5 dtk
pub fn has_full_disk_access(home: &Path) -> bool;
pub const FULL_DISK_ACCESS_SETTINGS: &str;
pub fn last_used_date(path: &Path) -> Option<SystemTime>;
```

Framework yang dipakai: `objc2` + `objc2-app-kit`, `objc2-foundation`,
`objc2-core-foundation`, `objc2-core-graphics`, `objc2-pdf-kit`,
`objc2-quick-look-thumbnailing`, `objc2-image-capture-core`, `objc2-io-kit`, `block2`,
`libc`, `raw-window-handle`.

### 7.2 Call site di luar crate platform (tanpa `cfg`)

Semua ini harus tetap compile di Windows. Jika facade Windows tidak menyediakan nama yang
sama, build Windows gagal.

| File | Simbol | Kegunaan |
|---|---|---|
| `app/src/main.rs` | `MacTrash` | `Services.trash` |
| `ui/src/main_view.rs` | `system::VolumeCapacity` | field kapasitas disk |
| `ui/src/main_view.rs` | `eject_volume` | `Effect::Eject` di pool previews |
| `ui/src/main_view.rs` | `write_file_paths` | `Effect::WritePasteboard` |
| `ui/src/main_view.rs` | `start_file_drag` | drag keluar dari panel |
| `ui/src/main_view.rs` | `read_file_paths` | Paste / PasteMove |
| `ui/src/cleanup_ui.rs` | `system::{MacSummary, MemoryInfo, BatteryInfo, VolumeCapacity, DisplayInfo, SecurityStatus}` | About This Mac |
| `ui/src/cleanup_ui.rs` | `system::volume_capacity`, `last_used_date`, `has_full_disk_access`, `displays`, `summary`, `memory`, `battery`, `security_status` | Smart Clean / Downloads / About |
| `ui/src/devices_ui.rs` | `DeviceBrowser`, `DeviceEvent` | halaman iPhone/kamera |
| `ui/src/devices_ui.rs` | `DeviceBrowser::start`, `download` | impor perangkat |
| `ui/src/previews.rs` | `quicklook_thumbnail`, `pdf_page_count`, `render_pdf_page`, `PreviewError` | thumbnail & Peek |

Kesimpulan: **kompatibilitas facade wajib**, kecuali seluruh call site direfaktor ke trait.
Refaktor trait lebih bersih jangka panjang, tetapi lebih besar; lihat rekomendasi §8.3.

### 7.3 Gotcha macOS yang sudah diketahui

- `platform::lib.rs` punya atribut `#[cfg(target_os = "macos")]` ganda (harmless).
- `start_file_drag` hanya menerima `RawWindowHandle::AppKit`; handle lain → `DragError::NoView`.
- `eject_volume` menolak path di luar `/Volumes`.
- `security_status` menjalankan empat perintah absolut (`csrutil`, `fdesetup`, `spctl`,
  `socketfilterfw`) tanpa shell, timeout 5 dtk.
- `has_full_disk_access` mengecek `~/Library/Application Support/com.apple.TCC/TCC.db`.
- Quick Look memakai callback `RcBlock` + channel; timeout 10 dtk.
- `DeviceBrowser` memakai ImageCaptureCore; delegate yang kurang bisa **crash** saat
  perangkat dicolok. Jangan mengubah delegate tanpa membaca ADR 0010.

---

## 8. Rencana dukungan Windows

### 8.1 Prinsip desain

1. **Satu facade platform, dua implementasi.** UI/core tidak boleh penuh `cfg(windows)`.
2. **Trait untuk kemampuan yang dipakai core/UI.** `Trash` sudah jadi contoh. Perluas pola
   ini untuk clipboard, preview, system info, device, drag/eject bila memungkinkan.
3. **Pertahankan kontrak Action/Effect.** Implementasi Windows mengirim Action hasil yang
   sama; jangan menaruh logika domain di platform.
4. **Pertahankan semantik non-destruktif.** No overwrite, Recycle Bin, undo per operasi.
5. **Jangan ubah pin GPUI tanpa ADR.** Perubahan fitur `windows-manifest` harus tercatat.
6. **Main thread & COM.** Clipboard, shell, drag/drop, dan enumerasi monitor membutuhkan
   STA/main thread. Dokumentasikan dan hormati.

### 8.2 Fase 0 — membuat Windows bisa compile

Ini pekerjaan pertama dan wajib. Daftar blocker konkret:

#### a. Platform crate kosong di Windows

`crates/digidaw-finder-platform/src/lib.rs` hanya mengekspor modul macOS. Tambahkan:

```rust
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub use macos::...;
#[cfg(target_os = "windows")]
pub use windows::...;
```

Facade `windows` harus mengekspor nama/tipe yang sama (lihat §7.1), atau ubah nama menjadi
netral lalu update call site (§8.3).

#### b. Asumsi Unix di production code

| File | Masalah | Tindakan |
|---|---|---|
| `core/src/ops.rs` (`same_file`) | `std::os::unix::fs::MetadataExt` (`dev()`/`ino()`) | Windows: `GetFileInformationByHandle` (volume serial + file index) atau `std::fs::canonicalize` sebagai fallback |
| `core/src/search.rs` (`disk_space`) | `std::os::unix::ffi::OsStrExt` + `libc::statvfs` | Windows: `GetDiskFreeSpaceExW` |
| `core/src/sys.rs` (`copy_noreplace`) | fallback non-macOS memakai `std::os::unix::fs::symlink` | Pisahkan `cfg(unix)` dan `cfg(windows)`; Windows: `CopyFileW(..., TRUE)` + symlink handling |
| `core/src/sys.rs` (`cpath`) | `OsStrExt` (Unix) | Windows: pakai `OsStr::encode_wide` / `CreateFileW` |
| `index/src/clean.rs` | `use std::os::unix::fs::MetadataExt` | Ganti dengan abstraksi atime/size atau cfg |
| `index/src/dupes.rs` | `use std::os::unix::fs::MetadataExt` | Hardlink/inode: Windows `GetFileInformationByHandle` (nNumberOfLinks, file index) |
| `index/src/dev.rs` | `use std::os::unix::fs::MetadataExt` | atime; Windows `metadata.accessed()` |

Catatan penting: **`std::fs::rename` di Windows menimpa tujuan** (memakai
`MoveFileExW` + `MOVEFILE_REPLACE_EXISTING`), berbeda dari ekspektasi "no overwrite".
Untuk Windows:

- `rename_noreplace`: pakai `MoveFileW` / `MoveFileExW` **tanpa** `MOVEFILE_REPLACE_EXISTING`,
  tangani `ERROR_ALREADY_EXISTS` dan `ERROR_NOT_SAME_DEVICE`.
- `copy_noreplace`: `CopyFileW(from, to, TRUE)` (`bFailIfExists = TRUE`).
- Atomic save config: `ReplaceFileW` atau `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)`;
  `std::fs::rename` bisa dipakai untuk replace, tetapi eksplisit lebih aman.

#### c. Test yang memakai API Unix

Perbaiki atau gate dengan `#[cfg(unix)]` / `#[cfg(windows)]`:

- `core/src/ops.rs:571`, `core/src/sys.rs:109`, `core/src/volumes.rs:48`,
  `core/src/node.rs:259,264`, `core/src/list.rs:73-74`
- `ui/src/markdown_view.rs:731` (`PermissionsExt`)
- `core/src/test_util.rs` (catatan canonicalize `/var` → `/private/var`)

Buat helper test portabel untuk symlink:

```rust
#[cfg(unix)] std::os::unix::fs::symlink(target, link)
#[cfg(windows)] std::os::windows::fs::symlink_file/symlink_dir(target, link)
```

#### d. GPUI `windows-manifest`

`Cargo.toml` root memakai `default-features = false`, sehingga `windows-manifest` mati.
Aktifkan fitur itu (fitur bersifat aditif; dependency build `embed-resource` hanya untuk
Windows) atau deklarasikan dependency GPUI terpisah per target jika memungkinkan. Setelah
perubahan, update ADR 0002.

#### e. Dependency Windows

Belum ada `[target.'cfg(target_os = "windows")'.dependencies]`. Kandidat:

- `windows` (crate resmi Microsoft) dengan fitur Win32 yang dibutuhkan:
  `Win32_Foundation`, `Win32_UI_Shell`, `Win32_UI_WindowsAndMessaging`,
  `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_DataExchange`,
  `Win32_System_IO`, `Win32_Storage_FileSystem`, `Win32_Graphics_Gdi`,
  `Win32_Graphics_Imaging`, `Win32_Graphics_Dwm`, `Win32_System_SystemInformation`,
  `Win32_System_Power`, `Win32_System_Threading`, `Win32_Security`, dll.
- `raw-window-handle` sudah ada; untuk drag-out ambil `RawWindowHandle::Win32 { hwnd, .. }`.
- `libc` tidak diperlukan untuk Windows; pertimbangkan memindahkannya ke
  `[target.'cfg(unix)'.dependencies]`.

### 8.3 Fase 1 — rapikan facade

Rekomendasi nama netral (pilih satu strategi dan konsisten):

**Strategi A — facade nama sama (perubahan paling kecil):**

```
platform/src/lib.rs
  #[cfg(macos)] pub mod macos;
  #[cfg(windows)] pub mod windows;
  #[cfg(macos)] pub use macos::trash::MacTrash;
  #[cfg(windows)] pub use windows::trash::WindowsTrash;
```

Kekurangan: `MacTrash`/`MacSummary` adalah nama macOS yang bocor ke UI.

**Strategi B — nama netral + alias kompatibilitas (disarankan):**

```rust
// platform/src/lib.rs
#[cfg(target_os = "macos")]
pub use macos::trash::MacTrash as SystemTrash;
#[cfg(target_os = "windows")]
pub use windows::trash::WindowsTrash as SystemTrash;

#[cfg(target_os = "macos")]
pub use macos::system::MacSummary as SystemSummary;
#[cfg(target_os = "windows")]
pub use windows::system::SystemSummary;
// alias lama bila test macOS masih memakainya:
#[cfg(target_os = "macos")]
pub use macos::system::MacSummary;
```

Update `app/src/main.rs` ke `SystemTrash`. Untuk `system`, pertahankan alias `MacSummary`
sementara agar test lama tidak pecah, lalu migrasikan.

Lebih ideal jangka panjang: definisikan trait di core untuk **semua** kemampuan platform
(`FileClipboard`, `PreviewEngine`, `SystemInfo`, `VolumeManager`, `DeviceBrowser`), sehingga
UI hanya bergantung pada trait dan platform menjadi implementasi. Ini lebih banyak kerja,
tetapi menghilangkan seluruh `cfg` dari UI dan memudahkan test palsu.

### 8.4 Fase 2 — pemetaan implementasi Windows

Tabel ini adalah kontrak minimum. Sesuaikan detail dengan ADR baru khusus Windows.

| Kemampuan | macOS (sekarang) | Windows (target) | Catatan penting |
|---|---|---|---|
| Trash | `NSFileManager.trashItemAtURL` | `IFileOperation` (COM) atau `SHFileOperationW` + `FOF_ALLOWUNDO` | Undo butuh path hasil. Recycle Bin tidak selalu memberi path stabil; pertimbangkan trash internal aplikasi untuk undo deterministik |
| Clipboard tulis | `NSPasteboard` + `NSURL` | `CF_HDROP` (`DROPFILES` + `GlobalAlloc`/`SetClipboardData`) | Main thread; retry jika clipboard dikunci |
| Clipboard baca | `NSPasteboard` `readObjectsForClasses` | `IsClipboardFormatAvailable(CF_HDROP)` + `DragQueryFileW` | Filter path yang masih ada |
| Drag keluar | `NSDraggingSource` + `NSView` | `IDropSource` + `IDataObject` (CF_HDROP) + `DoDragDrop` | Hanya `DROPEFFECT_COPY`; `OleInitialize` di thread UI |
| Drop masuk | GPUI/AppKit `NSFilenamesPboardType` | Verifikasi dukungan GPUI Windows; jika tidak ada: `RegisterDragDrop` + `IDropTarget` | Bisa konflik dengan handler GPUI; uji |
| Eject | `NSWorkspace.unmountAndEjectDeviceAtURL` | `GetLogicalDrives`/`GetDriveTypeW`, `CreateFileW("\\.\X:")`, `DeviceIoControl(IOCTL_STORAGE_EJECT_MEDIA)` | Guard hanya drive removable/CD; tangani `ERROR_NOT_READY`, file sedang dipakai |
| Thumbnail | Quick Look Thumbnailing | `IShellItemImageFactory::GetImage` + WIC untuk PNG; atau WinRT `Storage.FileProperties` | Cache key sama (path+size+mtime) |
| PDF | PDFKit | WinRT `Windows.Data.Pdf.PdfDocument` **atau** PDFium | WinRT async + COM; PDFium perlu distribusi DLL. Pilih satu di ADR |
| Ringkasan sistem | `NSProcessInfo`, sysctl | `RtlGetVersion`/`GetVersionExW`, registry CPU/BIOS | Model: `SystemProductName`, chip: `ProcessorNameString` |
| Memori | `host_statistics64` | `GlobalMemoryStatusEx` | |
| Baterai | IOKit `AppleSmartBattery` | `GetSystemPowerStatus` + WMI `Win32_Battery` | Health/cycle count bisa `None` |
| Kapasitas volume | `statfs`/`NSURL` volume keys | `GetDiskFreeSpaceExW` | `available_for_important_usage` bisa = `available` |
| Display | `NSScreen` | `EnumDisplayMonitors` + `GetMonitorInfoW` + `GetDpiForMonitor`/`GetDpiForWindow` | Main thread |
| Keamanan | `csrutil`, `fdesetup`, `spctl`, firewall | BitLocker (WMI/COM), Defender/SmartScreen (registry/WMI), Firewall (`NetFirewallProfile`) | `sip` tidak ada padanan → `None`; jangan pura-pura ada |
| Full Disk Access | TCC.db + URL Settings | Tidak ada padanan; `has_full_disk_access` → `true`, URL bisa `ms-settings:privacy` | Sembunyikan banner FDA di Windows |
| Last used | Spotlight `kMDItemLastUsedDate` | `metadata.accessed()` / `GetFileTime` | Windows bisa mematikan update atime; fallback mtime |
| Volume list | `read_dir("/Volumes")` | `GetLogicalDrives` + `GetDriveTypeW` + `GetVolumeInformationW` | Path root `C:\`, bukan `/Volumes` |
| iCloud | `~/Library/Mobile Documents/...` | OneDrive: `%OneDrive%` / `%USERPROFILE%\OneDrive` | Opsional; jangan klaim iCloud di Windows |
| iPhone/kamera | ImageCaptureCore | WPD/MTP (`IPortableDeviceManager`) | iPhone butuh driver Apple. Untuk awal: `DeviceError::Unsupported` + UI menyembunyikan fitur |
| Open with | `/usr/bin/open -a` | `ShellExecuteW` atau `explorer.exe`/`Command::new` | Tanpa shell; hindari `cmd /c start` |
| Watcher | FSEvents | `ReadDirectoryChangesW` via `notify` | Uji rename/atomic save |
| Font UI | SF Pro / SF Mono | Segoe UI Variable / Segoe UI | Jangan load path font macOS |
| Font mono | SF Mono / Menlo | Cascadia Mono / Consolas | Fallback berlapis |
| Window always-on-top | `NSPanel` level 101 | `SetWindowPos(HWND_TOPMOST)` | QA/Drop Shelf |
| Path config | `~/Library/Application Support/DigidawFinder` | `%APPDATA%\DigidawFinder` | Gunakan `dirs`/`directories` atau env |
| Cache | `~/Library/Caches/DigidawFinder` | `%LOCALAPPDATA%\DigidawFinder\Cache` | |
| Symbolic link | `std::os::unix::fs::symlink` | `std::os::windows::fs::symlink_file/dir` | Butuh privilege/Developer Mode untuk symlink |

Catatan implementasi Windows yang mudah salah:

- **COM apartment:** panggil `CoInitializeEx(COINIT_APARTMENTTHREADED)` di UI thread untuk
  shell/clipboard/drag; `CoUninitialize` saat shutdown. Jangan inisialisasi berulang tanpa
  pasangan.
- **Clipboard:** `OpenClipboard` bisa gagal sementara; retry singkat dengan backoff.
  `GlobalAlloc(GMEM_MOVEABLE)`, isi `DROPFILES`, `SetClipboardData(CF_HDROP, hglobal)`;
  setelah `SetClipboardData` berhasil, jangan `GlobalFree` (ownership pindah ke sistem).
- **Drag:** `DoDragDrop` memblokir sampai drop selesai; panggil di main thread. Jangan
  menghancurkan `IDataObject`/`IDropSource` sebelum selesai.
- **Recycle Bin:** `SHFileOperationW` bersifat sinkron dan bisa memunculkan UI jika flag
  tidak lengkap; gunakan `FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_ALLOWUNDO`.
  `IFileOperation` lebih modern tetapi COM dan bisa butuh `IFileOperationProgressSink`.
- **Eject:** buka handle volume dengan `GENERIC_READ|GENERIC_WRITE`,
  `FILE_SHARE_READ|FILE_SHARE_WRITE`, lalu `FSCTL_LOCK_VOLUME`,
  `FSCTL_DISMOUNT_VOLUME`, `IOCTL_STORAGE_EJECT_MEDIA`. Jika gagal karena file dipakai,
  terjemahkan ke pesan yang bisa ditindaklanjuti.
- **Path:** selalu `PathBuf`; jangan menggabung string dengan `/`. Bandingkan path dengan
  `Path::eq` setelah normalisasi, bukan string case-sensitive.
- **Nama file:** Windows case-insensitive dan melarang karakter `<>:"/\|?*`; validasi nama
  di `ops.rs` harus mengikuti aturan target. `CON`, `PRN`, `AUX`, `NUL`, `COM1`… juga reserved.
- **Panjang path:** dukung path panjang (`\\?\`) atau tangani error dengan jelas.
- **File lock:** Windows menolak rename/hapus file yang sedang dibuka; tampilkan error yang
  jelas, jangan retry tanpa batas.

### 8.5 Fase 3 — UI/UX & keymap lintas platform

Keymap saat ini (`ui/src/keymap.rs`) didominasi `cmd-*`, dengan Ctrl hanya untuk
copy/cut/paste. Di Windows, `cmd` tidak setara Ctrl. Rencana:

- Tambahkan binding `ctrl-*` untuk semua aksi utama (bukan hanya copy/cut/paste), atau
  pilih daftar binding berdasarkan `cfg!(target_os)`.
- Pemetaan yang disarankan:

| Aksi | macOS | Windows |
|---|---|---|
| Copy / Cut / Paste | ⌘C / ⌘X / ⌘V | Ctrl+C / Ctrl+X / Ctrl+V |
| Paste move | ⌥⌘V | Ctrl+Shift+V (atau Shift+Delete? pilih konsisten) |
| Undo / Redo | ⌘Z / ⇧⌘Z | Ctrl+Z / Ctrl+Y |
| New folder | ⇧⌘N | Ctrl+Shift+N |
| Rename | F2 / Enter | F2 |
| Trash | ⌘⌫ | Delete |
| Back / Forward | ⌘[ / ⌘] | Alt+Left / Alt+Right |
| Parent folder | ⌘↑ | Alt+Up |
| Search | ⌘K | Ctrl+K |
| Toggle hidden | ⇧⌘. | Ctrl+H |
| Reload | ⌘R | F5 (bentrok dengan copy-to-other; pilih) |
| View modes | ⌘1–4 | Ctrl+1–4 |
| Quit | ⌘Q | Alt+F4 |

- Menu & label: ganti istilah macOS-spesifik di UI:
  - "Finder" → "File Explorer"
  - "Trash" → "Recycle Bin"
  - "About This Mac" → "About"
  - "Macintosh HD" → "Local Disk" / drive label
  - "Full Disk Access" → tidak ditampilkan di Windows
  - "Purgeable" → tidak ada; jangan tampilkan
  - "iCloud Drive" → "OneDrive" (jika diimplementasikan)
- Default sidebar (`Config::with_home`): jangan hardcode `/Applications`; gunakan
  `%ProgramFiles%` atau daftar drive. Home = `%USERPROFILE%`.
- `OpenTool::app`: default macOS memakai `/usr/bin/open -a`; Windows pakai
  `explorer.exe`/`ShellExecuteW` atau program spesifik (`wt.exe`, `code`, `zed`).
- Theme/font: `theme.rs` memuat `/System/Library/Fonts/SFNSMono.ttf`; di Windows jangan
  lakukan itu. Gunakan font sistem via font-kit dan fallback `Consolas`/`Cascadia Mono`.
- Appearance terang/gelap: `window.appearance()` GPUI; verifikasi di Windows dan tangani
  perubahan mode sistem.
- Window `WindowKind::PopUp` (Drop Shelf/QA): pastikan menjadi topmost di Windows tanpa
  merebut fokus; implementasi bisa butuh `SetWindowPos`.
- Ikon `.app` / bundle: deteksi `.exe`, shortcut `.lnk`, dan folder instalasi; jangan
  memakai daftar `/Applications`.

### 8.6 Fase 4 — build, CI, packaging

- CI matrix minimal:

```yaml
strategy:
  matrix:
    os: [macos-latest, windows-latest]
steps:
  - cargo fmt --all -- --check
  - cargo clippy --workspace --all-targets -- -D warnings
  - cargo test --workspace
  - cargo build -p digidaw-finder-app --bin digidaw-finder
```

- Di Windows, `cargo test --workspace` saat ini akan gagal compile karena test Unix.
  Selesaikan Fase 0 sebelum mengaktifkan matrix.
- Live/hardware/network tests tetap `#[ignore]`; jangan dijalankan di CI biasa.
- Packaging belum ada. macOS: `.app` + codesign/notarize. Windows: MSIX atau installer
  (WiX/NSIS) + code signing. Buat ADR sebelum memilih.
- Arsitektur target: x64 dulu; arm64 Windows bisa menyusul. Tentukan di ADR.

---

## 9. Matriks path, config, dan environment

| Hal | macOS | Windows | Lokasi kode |
|---|---|---|---|
| Home | `~` | `%USERPROFILE%` | `core/config.rs`, `ui/main_view.rs` |
| Config | `~/Library/Application Support/DigidawFinder/config.toml` | `%APPDATA%\DigidawFinder\config.toml` | `core/config.rs` |
| Cache thumbnail | `~/Library/Caches/DigidawFinder/thumbs-64` | `%LOCALAPPDATA%\DigidawFinder\Cache\thumbs-64` | `ui/previews.rs` |
| Cache bookmark | `~/Library/Caches/DigidawFinder/bookmarks` | `%LOCALAPPDATA%\DigidawFinder\Cache\bookmarks` | `ui/dev_ui.rs`, `index/web.rs` |
| Temp staging | Sebelah tujuan (`.digidaw-finder-*`) | Sama; rename replace butuh API khusus | `core/ops.rs`, `ui/markdown_view.rs` |
| Volume root | `/Volumes` | `C:\`, `D:\`, … | `core/volumes.rs`, `ui/main_view.rs` |
| iCloud/OneDrive | `~/Library/Mobile Documents/com~apple~CloudDocs` | `%OneDrive%` | `core/volumes.rs` |
| Program default | `/usr/bin/open -a` | `ShellExecuteW` / `explorer.exe` | `core/config.rs`, `ui/main_view.rs` |
| Font mono | `/System/Library/Fonts/SFNSMono.ttf` / Menlo | Cascadia Mono / Consolas | `ui/theme.rs` |
| FDA settings | `x-apple.systempreferences:...` | tidak ada / `ms-settings:privacy` | `core/state.rs`, `platform/system.rs` |
| Security commands | `/usr/bin/csrutil`, `/usr/bin/fdesetup`, `/usr/sbin/spctl`, `/usr/libexec/...` | WMI/COM/registry | `platform/macos/system.rs` |

Environment variable yang dipakai:

- `DIGIDAW_FINDER_VIEW` — mode QA (window pop-up, tidak merebut fokus, tidak menyimpan config).
- `DIGIDAW_FINDER_DIR`, `DIGIDAW_FINDER_DIR2` — folder awal panel.
- `DIGIDAW_FINDER_MODE`, `DIGIDAW_FINDER_MENU`, `DIGIDAW_FINDER_FILE`, `DIGIDAW_FINDER_CURSOR`
  — hook screenshot/QA.
- `DIGIDAW_FINDER_RENAME_FIND`, `_RENAME_REPLACE`, `_RENAME_TEMPLATE` — isi modal rename.
- `DIGIDAW_FINDER_TRACE` — tracing.
- `DIGIDAW_FINDER_APPEARANCE` — paksa tema terang/gelap.
- `DIGIDAW_FINDER_EJECT` — path volume untuk test eject live.
- `HOMEBREW_NO_AUTO_UPDATE`, `HOMEBREW_NO_ANALYTICS` — saat memanggil Homebrew.

QA hooks saat ini berorientasi macOS/screenshot. Saat menambah Windows, buat hook tetap
netral OS dan dokumentasikan cara pakainya.

**Catatan migrasi config:** rename `FileOS` → `Digidaw Finder` mengubah folder config dari
`FileOS` ke `DigidawFinder`. Pengguna lama tidak otomatis termigrasi. Jika perlu, tambahkan
migrasi satu kali (copy config lama → baru) dan catat di ADR.

---

## 10. Peta blocker Windows (ringkas, per file)

Gunakan tabel ini sebagai checklist Fase 0–2.

| File | Blocker | Perbaikan |
|---|---|---|
| `platform/src/lib.rs` | Semua ekspor `cfg(macos)`; crate kosong di Windows | Tambah modul `windows` + ekspor paralel |
| `platform/Cargo.toml` | Tidak ada dependency Windows | Tambah `[target.'cfg(windows)'.dependencies]` |
| `platform/macos/*` | API Apple | Implementasi paralel di `platform/windows/*` |
| `core/src/sys.rs` | `copy_noreplace` fallback Unix; `cpath` Unix | `cfg(unix)`/`cfg(windows)`, `CopyFileW`/`MoveFileW` |
| `core/src/ops.rs` | `same_file` dev/ino | `GetFileInformationByHandle` |
| `core/src/search.rs` | `statvfs` | `GetDiskFreeSpaceExW` |
| `core/src/volumes.rs` | `/Volumes`, iCloud path | Abstraksi `VolumeRoot` per OS |
| `core/src/config.rs` | `~/Library/Application Support`, `/Applications`, `/usr/bin/open` | Path per OS + default tool per OS |
| `core/src/state.rs` | URL Settings macOS | URL per OS |
| `index/src/clean.rs` | `MetadataExt`, `~/Library` | cfg + path per OS |
| `index/src/dupes.rs` | `MetadataExt` | hardlink/inode Windows |
| `index/src/dev.rs` | `MetadataExt`, Homebrew/Library | cfg + sumber data Windows |
| `index/src/agents.rs` | `lsof`, `~/Library` | `GetExtendedTcpTable`/API Windows, path config |
| `index/src/names.rs` | exclude `~/Library` | exclude `%APPDATA%`/cache Windows |
| `index/src/web.rs` | UA `(Macintosh)` | UA per OS |
| `index/src/compare.rs` | ignore `.DS_Store` | tambah `Thumbs.db`, `desktop.ini` |
| `ui/src/main_view.rs` | `/Volumes`, fallback home `/`, volume poll | abstraksi volume |
| `ui/src/previews.rs` | cache `~/Library/Caches` | cache per OS |
| `ui/src/dev_ui.rs` | cache + deteksi `.app` `/Applications` | cache per OS + deteksi `.exe`/`.lnk` |
| `ui/src/theme.rs` | font path macOS | font per OS |
| `ui/src/keymap.rs` | dominan `cmd-*` | binding Ctrl/Windows |
| `ui/src/panes.rs` | label "Macintosh HD" | label volume dinamis |
| `ui/src/cleanup_ui.rs` | istilah/UX macOS | string & banner per OS |
| `Makefile` | komentar "macOS" | dokumentasikan perintah Windows |
| tests | symlink/`PermissionsExt`/Unix | helper portabel + `#[cfg]` |

---

## 11. Aturan keras untuk agen AI

### Lakukan

1. **Baca ADR 0001–0011** sebelum mengubah arsitektur.
2. **Jaga `core` dan `index` bebas GPUI.** Model domain harus bisa diuji tanpa window.
3. **Taruh kode OS hanya di `platform`.** UI memanggil facade; jangan menyebar
   `#[cfg(target_os = ...)]` ke UI.
4. **Pertahankan Action → reducer → Effect.** Hasil async kembali sebagai Action.
5. **Pertahankan no-overwrite dan no-permanent-delete.** Gunakan Trash/Recycle Bin + undo.
6. **Satu operasi = satu UndoRecord.** Batch harus undoable sebagai satu langkah.
7. **Jangan pakai shell** untuk input pengguna. Path absolut + argumen terpisah.
8. **Hormati main-thread & COM.** Clipboard/drag/shell/monitor di main thread STA.
9. **Gunakan `PathBuf`.** Jangan hardcode `/` atau `\`.
10. **Setiap fungsi platform harus punya implementasi macOS dan Windows**, atau
    `Unsupported` yang eksplisit dan ditangani UI.
11. **Uji di kedua target** sebelum menutup milestone. Perbarui `docs/TASKS.md`.
12. **Jalankan `fmt`, `clippy -D warnings`, `test`** setiap selesai.
13. **Perbarui ADR/dokumen** saat keputusan platform berubah.
14. **Pertahankan bahasa:** komentar/dokumen Indonesia; string UI saat ini Inggris—
    ikuti pola yang ada di file yang disentuh.
15. **Untuk test**, gunakan `tempfile`; jangan menyentuh data pengguna. Test live/hardware
    diberi `#[ignore]`.

### Jangan

1. Jangan menambah dependency berat atau mengubah pin GPUI tanpa ADR.
2. Jangan memanggil API Apple dari crate selain `platform`.
3. Jangan menaruh logika bisnis di `app` atau handler UI.
4. Jangan membaca file besar / menjalankan proses berat di UI thread.
5. Jangan membuat `unwrap`/`expect` di kode produksi (lint akan gagal).
6. Jangan menganggap `std::fs::rename` di Windows tidak menimpa—**itu menimpa**.
7. Jangan mengklaim fitur Windows selesai hanya karena compile; uji perilaku.
8. Jangan menghapus file pengguna secara permanen sebagai "optimasi".
9. Jangan menambah `cfg(windows)` acak di `ui`; refaktor ke facade/trait.
10. Jangan menyalin path/config macOS ke Windows tanpa padanan yang jelas.

---

## 12. Checklist menambah fitur lintas platform

Saat menambah kemampuan baru (mis. "kompres folder"):

1. **Domain dulu:** definisikan tipe/aksi/efek di `core`, tulis test murni.
2. **Tentukan kontrak platform:** apakah butuh OS? Jika ya, definisikan trait/fungsi di
   `platform` (nama netral) dan perilaku `Unsupported`.
3. **Implementasi macOS** di `platform/macos/...`; tambahkan test bila memungkinkan.
4. **Implementasi Windows** di `platform/windows/...`; tangani error & path.
5. **Wiring UI:** tambah Action, Effect, handler, dan UI; jangan panggil OS langsung.
6. **Keymap:** tambah binding macOS + Windows.
7. **Path/config:** pastikan tidak hardcode path OS.
8. **Test:** unit (core), platform (masing-masing OS), UI/logic.
9. **Dokumentasi:** update ADR + dokumen ini + `TASKS.md`.
10. **Verifikasi:** `fmt`, `clippy`, `test`, `build` di macOS **dan** Windows.

---

## 13. Peta file penting

| Path | Isi |
|---|---|
| `Cargo.toml` | Workspace, dependency global, lint, profil |
| `Makefile` | Target build/run/test (Unix) |
| `docs/TASKS.md` | Status fitur & milestone |
| `docs/adr/0001-arsitektur.md` | Arah dependensi, error, state |
| `docs/adr/0002-gpui.md` | Pin GPUI, fitur, jembatan window |
| `docs/adr/0003-state-dan-operasi-file.md` | Reducer, no-overwrite, undo, clone APFS |
| `docs/adr/0004-layout-workspace-drop-shelf.md` | Layout, workspace, drop shelf, volume |
| `docs/adr/0005-pencarian-dan-pratinjau.md` | Indeks, FSEvents, PDFKit/Quick Look |
| `docs/adr/0006-pembersihan-dan-info-sistem.md` | Smart Clean, FDA, About This Mac |
| `docs/adr/0007-fitur-developer.md` | Open tools, dev caches, installed, bookmarks |
| `docs/adr/0008-sistem-desain.md` | Tema, font, QA hooks |
| `docs/adr/0009-ai-agents.md` | Halaman agen, MCP |
| `docs/adr/0010-iphone-import.md` | ImageCaptureCore, impor |
| `docs/adr/0011-bandingkan-dan-rename-massal.md` | Compare/sync, batch rename |
| `crates/digidaw-finder-core/src/state.rs` | `Action`, `Effect`, reducer |
| `crates/digidaw-finder-core/src/ops.rs` | Copy/move/rename/mkdir/trash |
| `crates/digidaw-finder-core/src/sys.rs` | Primitif rename/copy no-overwrite |
| `crates/digidaw-finder-core/src/config.rs` | Config path, default sidebar/tools |
| `crates/digidaw-finder-platform/src/lib.rs` | Facade platform |
| `crates/digidaw-finder-platform/src/macos/` | Implementasi macOS |
| `crates/digidaw-finder-ui/src/main_view.rs` | Handler Effect, window, drag |
| `crates/digidaw-finder-ui/src/keymap.rs` | Actions & keybindings |
| `crates/digidaw-finder-ui/src/previews.rs` | Thumbnail & preview |
| `crates/digidaw-finder-ui/src/theme.rs` | Font & token desain |
| `crates/digidaw-finder-index/src/scan.rs` | Scan async |
| `crates/digidaw-finder-index/src/watch.rs` | Watcher |
| `crates/digidaw-finder-index/src/names.rs` | Indeks nama |
| `crates/digidaw-finder-index/src/dupes.rs` | Duplikat |

---

## 14. Keputusan terbuka (harus dijawab sebelum Windows dianggap selesai)

1. **Trash:** Recycle Bin asli vs trash internal aplikasi untuk undo deterministik?
2. **PDF:** WinRT `Windows.Data.Pdf` vs PDFium? Bagaimana distribusi runtime?
3. **Device/iPhone:** implementasi WPD penuh, atau `Unsupported` + UI menyembunyikan?
4. **Trait refactor:** perluas trait core untuk clipboard/preview/system, atau cukup facade?
5. **Path API:** pakai crate `dirs`/`directories`, atau helper env sendiri?
6. **OneDrive:** perlu padanan iCloud atau cukup fitur macOS-only?
7. **Dukungan Windows:** minimum Windows 10 atau 11? x64 saja atau arm64 juga?
8. **Packaging:** MSIX vs WiX vs NSIS; code signing?
9. **Keymap:** Ctrl-only atau dukung keduanya (Cmd + Ctrl) di semua OS?
10. **Migrasi config lama:** perlu migrasi `FileOS` → `DigidawFinder` otomatis?

Jawaban atas pertanyaan ini harus menjadi ADR baru (mis. `docs/adr/0012-windows.md`)
sebelum implementasi besar.

---

## 15. Ringkasan satu paragraf untuk agen baru

Digidaw Finder adalah file manager Rust + GPUI 0.2.2 yang saat ini macOS-only. Domain
(core) sudah memisahkan operasi file, undo, dan state reducer; lapisan `platform` membungkus
API Apple; UI memanggil facade platform langsung. Untuk mendukung Windows, jangan menaruh
`cfg(windows)` di UI: selesaikan dulu asumsi Unix di core/index, buat modul `platform/windows`
dengan kontrak nama yang sama (atau trait netral), implementasikan trash/Recycle Bin,
clipboard `CF_HDROP`, drag/drop, preview, info sistem, volume/eject, path config, font, dan
keymap secara bertahap. Pertahankan semantik no-overwrite, no-permanent-delete, satu undo per
operasi, tanpa shell, dan I/O di luar UI thread. Uji di macOS dan Windows sebelum menutup
milestone.
