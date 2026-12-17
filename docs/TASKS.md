# Digidaw Finder — Daftar Task

Format: `[ID] Judul` — deskripsi singkat. **Selesai jika:** kriteria yang bisa dicek. `dep:` = task yang harus selesai dulu.
Setiap tahap ditutup dengan task "Milestone": `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`, `cargo run`, dan ringkasan status.

---

## Tahap 0: Fondasi

- [x] **T0.1 Verifikasi toolchain** — `rustc`/`cargo` stable terpasang; catat versinya di ADR 0001.
  **Selesai jika:** `cargo --version` jalan.
- [x] **T0.2 Cek versi & API GPUI** — `cargo info gpui`, baca `examples/` di source crate (hello_world, uniform_list, input, window). Tulis temuan API (App, Window, Entity, Render, actions!, KeyBinding, uniform_list, appearance) di `docs/adr/0002-gpui.md`.
  **Selesai jika:** versi di-pin eksak dan catatan API ada. dep: T0.1
- [x] **T0.3 Workspace Cargo** — root `Cargo.toml` (workspace, edition 2024, `[workspace.dependencies]`), 5 crate: `digidaw-finder-core`, `digidaw-finder-index`, `digidaw-finder-platform`, `digidaw-finder-ui`, `digidaw-finder-app`. `rustfmt.toml`, `.gitignore`.
  **Selesai jika:** `cargo build` lulus untuk crate kosong. dep: T0.1
- [x] **T0.4 Hello window GPUI** — `digidaw-finder-app` membuka satu jendela kosong dengan `runtime_shaders` (tanpa Xcode).
  **Selesai jika:** `cargo run` menampilkan jendela. dep: T0.2, T0.3
- [x] **T0.5 ADR 0001 arsitektur** — struktur crate, aturan dependensi (core tanpa UI), model action/message, strategi error (`thiserror` di lib, `anyhow` di app).
  **Selesai jika:** file ADR ada.

## Tahap 1: Inti file manager

### Core (`digidaw-finder-core`)
- [x] **T1.1 Model data** — `FsNode` (path, nama, ukuran, mtime, kind, is_dir, hidden), `FileKind` dari ekstensi/UTI sederhana, tipe error `CoreError`.
  **Selesai jika:** unit test konstruksi dari `std::fs::Metadata`.
- [x] **T1.2 Listing folder** — `list_dir(path) -> Vec<FsNode>`, abaikan entri rusak (catat, jangan panic), opsi tampilkan file tersembunyi.
  **Selesai jika:** test di tempdir (file, folder, symlink, hidden). dep: T1.1
- [x] **T1.3 Sort** — sort per kolom (nama natural/case-insensitive, ukuran, tanggal, jenis), asc/desc, folder di atas.
  **Selesai jika:** unit test tiap kolom. dep: T1.1
- [x] **T1.4 Abstraksi Trash** — trait `Trash { fn trash(&self, p) -> Result<PathBuf /*lokasi di Trash*/> }` di core; implementasi palsu untuk test.
  **Selesai jika:** trait + fake impl teruji.
- [x] **T1.5 Operasi file** — copy (file & rekursif), move (rename, fallback copy+trash lintas volume), rename, mkdir, trash. Penanganan konflik nama ("file 2.txt"). Tanpa shell.
  **Selesai jika:** test tiap operasi di tempdir, termasuk konflik & lintas-folder. dep: T1.4
- [x] **T1.6 Undo stack** — tiap operasi menghasilkan `UndoRecord` yang bisa dibalik: copy→trash salinan, move→move balik, rename→rename balik, mkdir→trash folder (jika kosong), trash→pulihkan dari lokasi Trash. Juga redo.
  **Selesai jika:** test "lakukan lalu undo → kondisi awal" untuk semua operasi. dep: T1.5
- [x] **T1.7 Navigasi history** — `History` back/forward per panel.
  **Selesai jika:** unit test.

### Platform (`digidaw-finder-platform`)
- [x] **T1.8 Trash macOS** — `NSFileManager trashItemAtURL:resultingItemURL:error:` via `objc2-foundation`; mengembalikan URL hasil untuk undo.
  **Selesai jika:** test (macOS-only) memindahkan file tempdir ke Trash lalu memulihkannya. dep: T1.4

### Index (`digidaw-finder-index`)
- [x] **T1.9 Scan async** — listing folder di thread pool (rayon), hasil dikirim ke UI via channel; mendukung pembatalan (generation id).
  **Selesai jika:** test listing 10.000 file < target waktu; pembatalan teruji. dep: T1.2
- [x] **T1.10 Watcher** — `notify` (FSEvents) untuk folder aktif, debounce, memicu refresh panel.
  **Selesai jika:** test manual: buat file dari Terminal → muncul di panel. dep: T1.9

### UI (`digidaw-finder-ui`) & App (`digidaw-finder-app`)
- [x] **T1.11 State & action** — `AppState`, enum action (Navigate, Copy, Move, Rename, Mkdir, Trash, Undo, Redo, Sort, FocusPane…), satu titik dispatch.
  **Selesai jika:** reducer teruji tanpa UI. dep: T1.6
- [ ] **T1.12 Tema** — palet terang/gelap, ikut `window.appearance()` sistem dan bereaksi saat berubah. _(kedua varian diverifikasi lewat screenshot dengan `DIGIDAW_FINDER_APPEARANCE`; tinggal cek reaksi saat mode diganti di System Settings)_
  **Selesai jika:** ganti mode di System Settings → app ikut. dep: T0.4
- [x] **T1.13 File list view** — `uniform_list` virtual, kolom nama/ukuran/tanggal/jenis, header bisa diklik untuk sort, seleksi (klik, Shift, Cmd).
  **Selesai jika:** folder 10.000 file scroll mulus (diukur). dep: T1.9, T1.3
- [x] **T1.14 Navigasi keyboard** — ↑/↓, Enter buka, Cmd+↑ parent, Cmd+[ / Cmd+] back/forward, Tab pindah panel.
  **Selesai jika:** semua bisa tanpa mouse. dep: T1.13, T1.7
- [x] **T1.15 Dual pane** — dua panel berdampingan, panel aktif ditandai. dep: T1.13
- [x] **T1.16 Toolbar & path bar** — tombol back/forward/up, path bar yang bisa diklik per segmen. dep: T1.15
- [x] **T1.17 Sidebar** — lokasi default (Home, Desktop, Documents, Downloads, Applications, volume), item bisa ditambah/dihapus/diurut ulang (drag), tersimpan di config. dep: T1.20
- [x] **T1.18 Modal & input** — komponen modal: rename (inline/modal), folder baru, konfirmasi, toast error/undo. dep: T0.2
- [x] **T1.19 Shortcut operasi** — F5 copy ke panel lain, F6 move ke panel lain, Cmd+Backspace trash, Enter/F2 rename, Cmd+Shift+N folder baru, Cmd+Z / Cmd+Shift+Z.
  **Selesai jika:** tiap shortcut menjalankan action + bisa di-undo. dep: T1.11, T1.18
- [x] **T1.20 Config** — serde + TOML di `~/Library/Application Support/DigidawFinder/config.toml`; load/save aman (atomic write, default jika rusak).
  **Selesai jika:** test round-trip & file rusak.
- [x] **T1.21 Stub Cmd+K & Space** — pasang keybinding dan modal placeholder (fitur penuh di Tahap 3).
- [ ] **T1.22 Uji performa** — script membuat folder 10.000 & 50.000 file; ukur waktu listing dan cek scroll; catat hasil. _(scan terukur: 10k = 76 ms, 50k = 370 ms, release; folder 50k tampil + seleksi multi-baris terverifikasi lewat screenshot; kehalusan scroll belum bisa diukur dari screenshot)_
- [x] **T1.23 Mode tampilan** — per panel, seperti Finder: Icons ⌘1 (grid thumbnail, virtual per baris, nama dipendekkan di tengah), List ⌘2, Columns ⌘3 (induk · folder · isi folder terpilih atau pratinjau file; ← naik, → masuk), Gallery ⌘4 (pratinjau besar via mesin Peek + filmstrip); tombol toolbar & menu View; disimpan di config (`pane_modes`). Thumbnail dinaikkan ke 64pt. _(teruji: reducer & mode tersimpan; screenshot keempat mode)_
- [x] **T1.24 Copy, Cut, Paste** — ⌘C / ⌘X / ⌘V (juga Ctrl+C / Ctrl+X / Ctrl+V) di daftar file; ⌥⌘V = pindahkan ke sini. Salinan ditulis ke clipboard sistem sebagai URL file, jadi bisa ditempel di Finder dan file yang disalin di Finder bisa ditempel di Digidaw Finder. Cut memindahkan saat ditempel (item yang di-cut tampil redup), tempel di folder yang sama ditolak; semuanya lewat operasi biasa, jadi bisa di-undo. Juga ada di menu Edit. _(teruji: reducer, round-trip NSPasteboard pada pasteboard terpisah)_
- [x] **T1.25 Bandingkan & sinkronkan folder** — ⇧⌘C / tombol toolbar: bandingkan dua panel secara rekursif (hanya kiri/kanan, lebih baru, isi berbeda via blake3, file vs folder, identik; toleransi waktu 2 detik). Preset arah (dua arah, kiri→kanan, kanan→kiri) dan arah per baris; sinkronisasi menyalin, file yang diganti masuk Trash, satu langkah undo. Lihat ADR 0011. _(teruji: klasifikasi, rencana, walk di tempdir, sync + undo di tempdir, reducer; screenshot halaman Compare)_
- [x] **T1.26 Rename massal** — F2/Enter dengan banyak item: cari/ganti (teks/regex, match case), pola `{name}` `{n:3}` `{date}` `{ext}` `{folder}`, nomor awal, huruf besar/kecil; pratinjau langsung dengan deteksi bentrok; eksekusi dua tahap (aman untuk tukar nama), satu langkah undo. Lihat ADR 0011. _(teruji: aturan & bentrok, tukar nama + undo di tempdir, target sudah ada → kembali ke nama asli, reducer; screenshot pratinjau dan bentrok)_
- [x] **T1.27 Tree di mode List** — seperti Finder: segitiga di setiap folder membuka isinya langsung di daftar (menjorok per level, sampai 32 level), → buka / masuk ke anak pertama, ← tutup / kembali ke induk; klik segitiga tidak mengubah seleksi. Isi folder dibaca async dan ikut dibaca ulang saat panel di-refresh; folder yang dibuka tetap diingat saat induknya ditutup, ikut pindah saat di-rename, dan dilupakan saat pindah folder. Sort berlaku per level; mode lain hanya menampilkan isi folder panel. Bentrok rename massal kini dihitung per folder (item bisa dari beberapa folder di tree). _(teruji: model tree, reducer keyboard & scan ulang, rename per folder; screenshot tree 2 level)_
- [ ] **T1.M Milestone Tahap 1** — fmt/clippy/test/run lulus; ringkasan apa yang jalan & belum.

## Tahap 2: Organisasi dan layout

- [x] **T2.1 Model layout** — 1–4 panel (1, 2 kiri-kanan, 2 atas-bawah, 2×2); state per panel.
- [x] **T2.2 Render layout** — grid panel dinamis + shortcut ganti layout; "panel lain" untuk F5/F6 = panel berikutnya. dep: T2.1
- [x] **T2.3 Simpan/buka layout** — layout bernama di config; menu pilih layout. dep: T2.2, T1.20
- [x] **T2.4 iCloud Drive** — deteksi path `~/Library/Mobile Documents/com~apple~CloudDocs`, status file belum diunduh (placeholder), tampil di sidebar.
- [x] **T2.5 Volume eksternal** — daftar `/Volumes`, deteksi mount/unmount, tampil di sidebar.
- [x] **T2.6 Model Workspace** — proyek berisi referensi path (folder/file) dari mana saja; disimpan di config, tidak menyalin file. Tangani path yang hilang (volume dilepas).
  **Selesai jika:** test CRUD + path hilang.
- [x] **T2.7 Halaman Workspace** — UI: daftar workspace, tambah item (dialog pilih/drag), buka item di panel. dep: T2.6
- [x] **T2.8 Spike Drop Shelf** — cek apakah GPUI bisa membuat window kecil always-on-top (level floating) dan menerima drop eksternal; jika tidak, akses NSWindow via objc2. Tulis hasil di ADR.
- [x] **T2.9 Drop Shelf** — window tepi layar berisi folder yang di-pin; drop file dari app lain → copy/move ke folder (undo-able). dep: T2.8
- [x] **T2.10 Drag keluar ke aplikasi lain** — drag file dari panel ke Finder/app lain (NSPasteboard/NSDraggingSource via objc2).
- [x] **T2.11 Eject volume** — tombol ⏏ di setiap volume sidebar (disk image, drive eksternal) via `NSWorkspace unmountAndEjectDeviceAtURL:error:` di thread latar; panel yang membuka volume pindah ke Home dulu; error "sedang dipakai" (OSStatus -47) diterjemahkan. _(teruji: reducer, eject disk image uji sungguhan, jalur gagal saat volume dipakai, screenshot sidebar)_
- [ ] **T2.M Milestone Tahap 2** _(fmt/clippy/test lulus; terverifikasi: layout 2 panel, Drop Shelf — termasuk perbaikan crash saat dibuka; tinggal: drag keluar/masuk, badge iCloud)_

## Tahap 3: Pencarian dan pratinjau

- [x] **T3.1 Indeks nama** — walk dengan `ignore` dari root terpilih (Home), indeks nama folder & file di memori, update inkremental dari watcher.
- [x] **T3.2 Mesin query** — fuzzy/substring; urutan hasil: folder → file → isi. Pembatalan via token saat query berubah; hasil dikirim bertahap.
  **Selesai jika:** test pembatalan & urutan. dep: T3.1
- [x] **T3.3 Pencarian isi** — hanya file teks (deteksi biner, batas ukuran), streaming baris cocok + nomor baris, dibatalkan saat query berubah. dep: T3.2
- [x] **T3.4 UI Cmd+K** — palette dengan grup hasil, navigasi keyboard, Enter buka/reveal. dep: T3.2
- [x] **T3.5 Peek: kerangka** — Space buka/tutup panel pratinjau untuk item terseleksi, ↑/↓ ganti item.
- [x] **T3.6 Peek gambar** — img GPUI (png/jpg/gif/webp/heic jika didukung). dep: T3.5
- [x] **T3.7 Peek teks** — baca terbatas (mis. 1 MB pertama), monospace. dep: T3.5
- [x] **T3.8 Peek PDF** — PDFKit via objc2: render halaman ke bitmap → tampilkan; navigasi halaman. dep: T3.5
- [x] **T3.9 Thumbnail Quick Look** — QLThumbnailGenerator via FFI, cache thumbnail (memori + disk), dipakai di tampilan grid/list.
- [x] **T3.10 Ukuran folder & jumlah item** — hitung async di rayon, cache, tampilkan di kolom ukuran/inspector.
- [x] **T3.11 Home** — kolom pencarian, file terbaru (mtime/atime dari lokasi umum), widget sederhana (ruang disk, workspace).
- [x] **T3.M Milestone Tahap 3** _(fmt/clippy/test lulus; terverifikasi lewat screenshot: palet ⌘K, Peek gambar/teks/PDF, thumbnail, Home)_

## Tahap 4: Pembersihan dan informasi sistem

- [x] **T4.1 Deteksi duplikat** — bertahap: kelompok ukuran → hash parsial (awal+akhir) → hash penuh (blake3), paralel, bisa dibatalkan.
  **Selesai jika:** unit test kasus sama ukuran beda isi, sama isi, file kosong, file besar.
- [x] **T4.2 Klasifikasi Downloads** — aturan jenis → subfolder (Images, Documents, Archives, Installers, …); tandai installer (.dmg/.pkg), duplikat (T4.1), tidak diakses ≥90 hari (atime + `kMDItemLastUsedDate` jika tersedia).
- [x] **T4.3 UI Smart Downloads** — pratinjau rencana (dari → ke, alasan), pilih/hapus centang, eksekusi sebagai satu batch undo. dep: T4.2
- [x] **T4.4 Penggunaan disk** — total/terpakai/tersedia volume, folder terbesar di Home.
- [x] **T4.5 Aturan Smart Clean** — daftar aturan terdefinisi; tiap saran punya kategori ("Safe to clear"/"Your call"), ukuran, dan alasan. Lokasi yang butuh Full Disk Access ditandai.
  **Selesai jika:** test aturan di tempdir palsu.
- [x] **T4.6 UI Smart Clean** — dua kategori, total ukuran, eksekusi via Trash + undo. dep: T4.5
- [x] **T4.7 Full Disk Access** — deteksi (coba baca lokasi terlindungi), penjelasan singkat, tombol buka System Settings. Hanya muncul saat fitur butuh.
- [x] **T4.8 About This Mac: data** — baterai (IOKit/IOPowerSources), memori, penyimpanan, display (NSScreen), keamanan (SIP, FileVault, Gatekeeper, firewall) — tiap nilai `Option`, "tidak tersedia" jika gagal. Tanpa shell dari input pengguna.
- [x] **T4.9 About This Mac: UI** dep: T4.8
- [ ] **T4.M Milestone Tahap 4** _(fmt/clippy/test lulus; terverifikasi: Smart Downloads, Smart Clean, About This Mac; tinggal: eksekusi + undo, banner FDA)_

## Tahap 5: Fitur developer

- [x] **T5.1 Git di path bar** — `git2`: branch + jumlah perubahan, async, di-cache per repo, refresh saat watcher berubah.
- [x] **T5.2 Buka di terminal/editor** — perintah di config (app bundle id / path biner + argumen terpisah), dijalankan via `Command` tanpa shell; shortcut bisa dikonfigurasi.
- [x] **T5.3 Cache developer: deteksi** — daftar terdefinisi (node_modules tidak aktif ≥N hari, `~/.cargo/registry`, cache Homebrew, dll.), ukuran dihitung dulu.
- [x] **T5.4 Cache developer: UI** — tampilkan ukuran, konfirmasi, Trash + undo. dep: T5.3
- [x] **T5.5 Installed: sumber data** — Homebrew (`brew info --json=v2 --installed`), npm global (`npm ls -g --json`), pip (`pip list --format=json`); argumen tetap, async, timeout, toleran jika tool tidak ada.
- [x] **T5.6 Installed: analisis & UI** — duplikat lintas manager (nama sama), jarang dijalankan (atime biner). dep: T5.5
- [x] **T5.7 Markdown viewer** — parser (`pulldown-cmark`) → elemen GPUI; mode Preview, Edit, Split; simpan file.
- [x] **T5.8 Bookmarks: model** — koleksi tautan, disimpan di config.
- [x] **T5.9 Bookmarks: pratinjau** — ambil judul/deskripsi/og:image secara async (HTTP, timeout, batas ukuran), cache. dep: T5.8
- [x] **T5.10 Bookmarks: UI** dep: T5.9
- [ ] **T5.M Milestone Tahap 5** _(fmt/clippy/test lulus; terverifikasi: badge git di repo, tombol Open in, Developer Caches, Installed Tools, Markdown Preview, Bookmarks kosong; tinggal: konfirmasi + undo, mengetik di editor (IME, ⌘S), bookmark dengan pratinjau)_

## Tahap 7: Paritas interaksi Finder macOS (ADR 0013)

Kode selesai 2026-12-14. Centang = teruji otomatis; sisanya menunggu uji manual.

- [ ] **A1 Drag & aturan salin/pindah** — aturan teruji; drag native macOS dan seluruh jalur Windows belum dicoba dengan tangan.
- [ ] **A2 Umpan balik drop** — sorot target ada; teks "Salin ke/Pindah ke" belum.
- [ ] **A3 Spring-loaded folder** — 0,7 s; teruji headless (jalur drag internal).
- [x] **A4 Rubber-band selection** — Icons & List; tanpa auto-scroll.
- [ ] **A.M Milestone Fase A** — uji manual macOS + Windows.
- [x] **B1 Typeahead**
- [x] **B2 Rename inline** — List & Icons; klik lambat belum.
- [x] **B3 Enter** — macOS rename, Windows buka.
- [x] **B4 Get Info** — Cmd/Ctrl+I.
- [ ] **B.M Milestone Fase B** — build & test di Windows.
- [ ] **C1 Animasi hover & seleksi** — sengaja dilewati (Finder juga instan).
- [ ] **C2 Fade Peek & mode tampilan** — kode ada; belum dicek di layar.
- [ ] **C3 Lebar & urutan kolom List** — kode ada; belum dicoba dengan tangan.
- [ ] **C.M Milestone Fase C** — ukur di folder 10.000 file (T1.22).

- [x] **Menu klik kanan per jenis item** (2026-12-16) — folder, file, arsip, disk image, installer, app, multi-seleksi, latar panel; Copy Path. Memperbaiki klik kanan item yang tertimpa menu latar. _(teruji headless di List)_

- [x] **Gestur back/forward** (2026-12-16) — geser dua jari di List & Icons, tombol samping mouse. _(teruji headless; rasa di trackpad belum dicoba)_

- [x] **Tab per panel** (2026-12-16) — ⌘T, ⌘W, Ctrl+Tab, "Open in New Tab". Disimpan saat keluar dan dipulihkan saat start (2026-12-17). _(teruji reducer & headless)_
- [x] **Duplicate (⌘D) & New File** — tidak menimpa, bisa di-undo. _(teruji)_
- [x] **Compress ZIP & Extract** — lewat `tar` (bsdtar) bawaan, tanpa dependensi; bisa di-undo. _(teruji macOS; Windows belum)_
- [ ] **Open With** — macOS daftar aplikasi + "Other…"; Windows dialog sistem. Peluncuran belum dicoba.
- [ ] **Tag warna (macOS)** — menu klik kanan, titik di List & Icons. _(baca/tulis teruji; tampilan belum dicek)_

- [x] **Connect to Server (SMB/AFP/NFS)** (2026-12-17) — ⇧⌘K / "+" di bagian Network sidebar; terima IP, nama host, `smb://`, `\\host\share`. Favorit (sidebar) dan 8 alamat terakhir tersimpan di config; kata sandi tidak pernah disimpan (macOS: dialog + Keychain via `osascript mount volume`; Windows: `WNetAddConnection2W`). _(parser, favorit, recent, tabel mount teruji; mount sungguhan ke server belum dicoba)_

- [x] **Go to Folder (⇧⌘G / Ctrl+Shift+G)** (2026-12-17) — ketik `~/…`, path mutlak/relatif, `file://`, path dari terminal (`\ `); saran folder saat mengetik (↑/↓ pilih, Enter buka); file → buka folder induknya. _(resolusi, saran, dan alurnya teruji; tampilan dialog belum dilihat)_

- [x] **Trash (macOS)** (2026-12-17) — item "Trash" di sidebar membuka `~/.Trash` di panel; **Empty Trash** (⇧⌘⌫ atau klik kanan di latar Trash) lewat dialog konfirmasi berisi jumlah dan ukuran. Hanya folder bernama `.Trash`/di `.Trashes` yang bisa dikosongkan. _(teruji; butuh Full Disk Access untuk membaca `~/.Trash`; Put Back, Delete Immediately per item, Trash per volume, dan Windows belum)_

## Desain

- [x] **D1 Redesign UI (Hallmark · tema Console)** — token warna/font di `theme.rs` (graphite/paper), 52 ikon garis menggantikan emoji, nilai terukur dalam SF Mono, panel bergaris tipis, chip tombol keyboard; perbaikan kolom daftar file yang tidak sejajar. Lihat ADR 0008. _(diverifikasi lewat screenshot: semua halaman, mode terang, dua panel, Peek, Drop Shelf, modal rename/konfirmasi, pratinjau Markdown; hook QA `DIGIDAW_FINDER_VIEW`/`DIGIDAW_FINDER_DIR`/`DIGIDAW_FINDER_FILE` tidak menyimpan config)_
- [x] **D2 Toolbar ringkas** — 9 tombol ikon (4 mode tampilan + 5 layout) dan tombol file tersembunyi digabung menjadi dua dropdown: **View** (as Icons/List/Columns/Gallery + Show hidden files) dan **Layout** (5 susunan panel + layout tersimpan + Save current layout…); tiap item punya ikon, shortcut, dan ✓ pilihan aktif; klik di luar atau Esc menutup. _(screenshot: tertutup, menu View, menu Layout)_

## Windows (ADR 0012) — Fase 0 selesai 2026-12-04

- [x] **W0 Compile di Windows** — `cargo check/test/clippy/fmt/build` semua hijau di
  Windows 11 x64 (rustc 1.99.1 MSVC): asumsi Unix di core/index diluruskan (`MoveFileW`/
  `CopyFileW` no-overwrite, `GetDiskFreeSpaceExW`, `same_file` via canonicalize, atime
  portabel), modul `platform/windows` stub eksplisit (system Win32 berfungsi: memori,
  baterai, kapasitas, monitor, registry), alias netral `SystemTrash`/`SystemSummary`,
  GPUI `windows-manifest` aktif (ADR 0002), font Segoe UI/Consolas, `OpenTool` per-OS,
  test digate per-OS. Smoke run: window terbuka & render.
- [x] **W0.1 Recycle Bin Windows** — `WindowsTrash` live: `SHFileOperationW(FOF_ALLOWUNDO)`,
  lokasi undo dicari dari metadata `$I` (path asli UTF-16) → undo satu langkah via `revert`.
  Terverifikasi test live end-to-end (trash 2 file → undo → kembali). Gotcha `\\?\` dan
  root `$Recycle.Bin` terdokumentasi di ADR 0012. Smart Clean/Downloads/Trash berfungsi.
- [ ] **W1 Fase 1 platform** — clipboard `CF_HDROP`,
  drag-out `IDropSource`, thumbnail `IShellItemImageFactory`+WIC, PDF (WinRT vs PDFium),
  path config/cache per-OS, atribut hidden Windows, `file_index` untuk dedup hardlink.
  dep: W0
- [ ] **W2 Keymap & istilah Windows** — binding `ctrl-*` eksplisit (Alt+Left/Right,
  Delete, Ctrl+H…), label "Recycle Bin"/"File Explorer", banner FDA disembunyikan.
  dep: W1
- [ ] **W3 CI matrix macOS+Windows + packaging** (MSIX/WiX/NSIS + code signing; ADR).
  dep: W1

## Tahap 6: Opsional (tunda sampai diminta)

- [ ] **T6.1 Spike iPhone** — ImageCaptureCore via objc2: deteksi perangkat, daftar media. _(kode selesai, ADR 0010; delegate terdaftar & jalur tanpa perangkat terverifikasi; tinggal uji dengan iPhone tersambung)_
- [ ] **T6.2 Impor iPhone** — impor foto/video ke folder tujuan dengan progres. _(kode selesai: rencana per bulan, lewati yang sudah ada, progres, Stop, satu langkah undo — teruji unit; tinggal uji dengan iPhone tersambung)_
- [x] **T6.3 AI Agents** — deteksi proyek dengan konfigurasi agent/MCP, baca konfigurasi MCP server, penggunaan token (jika tercatat lokal), local server yang berjalan (port listening). _(ADR 0009; terverifikasi lewat screenshot dengan server dev nyata)_

---

## Risiko yang perlu spike lebih awal
| Risiko | Task terkait | Mitigasi |
|---|---|---|
| API GPUI berubah / minim dokumentasi | T0.2 | pin versi, ikuti `examples/` |
| Tidak ada Xcode (shader Metal) | T0.4 | fitur `runtime_shaders` |
| Window always-on-top & drag eksternal | T2.8, T2.10 | akses NSWindow via objc2 |
| PDFKit & QuickLook async callback | T3.8, T3.9 | jembatani callback ke channel → executor GPUI |
| Full Disk Access tidak bisa di-prompt | T4.7 | deteksi + buka System Settings |
