# ADR 0004: Layout, Workspace, lokasi, Drop Shelf, dan drag antar-aplikasi

- Status: Diterima
- Tanggal: 2026-12-03

## Hasil spike (T2.8, T2.10), dicek dari source gpui 0.2.2
| Pertanyaan | Temuan | Sumber |
|---|---|---|
| Jendela selalu di atas? | `WindowKind::PopUp` → `NSPanel` non-activating, level `NSPopUpWindowLevel` (101), `CanJoinAllSpaces \| FullScreenAuxiliary`. `WindowKind::Floating` ternyata level **normal**, jadi tidak dipakai. | `src/platform/mac/window.rs` ±L620, ±L779–810 |
| Terima drop dari aplikasi lain? | Ya. Semua jendela `registerForDraggedTypes: NSFilenamesPboardType`; tersedia sebagai `on_drop::<ExternalPaths>` + `drag_over::<ExternalPaths>`. | window.rs ±L672, `src/interactive.rs` `ExternalPaths` |
| Drop ke elemen bertingkat? | Elemen ter-hover terdalam menang (`active_drag.take()` + `stop_propagation` di fase bubble). Baris folder > panel. | `src/elements/div.rs` ±L2085 |
| Drag file keluar ke aplikasi lain? | **Tidak** ada di GPUI. Dibuat di `digidaw-finder-platform::macos::drag` dengan `NSView::beginDraggingSessionWithItems:event:source:` pada NSView dari `raw-window-handle` 0.6 dan sumber `NSDraggingSource` buatan sendiri (`define_class!`). | objc2-app-kit 0.3.2 `NSView.rs`, `NSDraggingItem.rs` |
| Drag dari Digidaw Finder diterima Digidaw Finder sendiri? | Ya: item `NSURL` di pasteboard terbaca sebagai `NSFilenamesPboardType` (diuji otomatis: `file_urls_are_readable_as_filenames`). Satu mekanisme untuk drag internal & eksternal. | test di `drag.rs` |

## Keputusan
- **Layout**: `LayoutKind` {Single, Columns2, Rows2, Columns3, Grid4}, maksimal 4 panel. Panel baru
  membuka folder panel aktif. "Panel lain" untuk F5/F6 = panel berikutnya (melingkar); dengan 1 panel,
  F5/F6 memberi petunjuk alih-alih menyalin ke folder yang sama. Layout bernama disimpan di config
  (jenis + folder tiap panel); nama sama menimpa.
- **Workspace**: hanya menyimpan path di config (`[[workspaces]]`). Status dicek di pool I/O:
  `Available`, `VolumeMissing(nama)` (path di `/Volumes/<nama>` yang tidak terpasang), `Missing`.
  Menghapus workspace butuh konfirmasi dan tidak menyentuh file.
- **iCloud Drive**: `~/Library/Mobile Documents/com~apple~CloudDocs` (jalur pengguna; API
  `URLForUbiquityContainerIdentifier` hanya untuk container milik app ber-entitlement). File belum
  diunduh dideteksi dari `st_flags & SF_DATALESS` (File Provider, macOS 14+) atau placeholder lama
  `.Nama.icloud`. Hanya `stat`, tidak membaca isi, sehingga tidak memicu unduhan.
- **Volume**: `/Volumes` dibaca ulang tiap 3 detik di pool I/O (satu `read_dir` kecil). Lebih
  sederhana dan andal daripada observer `NSWorkspaceDidMountNotification`; latensi 3 detik dapat
  diterima. Panel yang menampilkan volume yang dilepas dimuat ulang (menampilkan error yang jelas).
- **Drop**: default **Copy**, tahan ⌘ untuk **Move**. Sumber drag Digidaw Finder hanya menawarkan
  Copy/Generic ke aplikasi lain, sehingga aplikasi lain tidak bisa memindahkan (menghapus) file asli
  diam-diam. Semua drop lewat `FileOp` sehingga bisa di-undo.
- **Drop Shelf**: jendela `PopUp` 230×420 di tepi kanan layar utama, tanpa titlebar (header untuk
  menggeser via `window.start_window_move()`). Menampilkan `config.shelf`; drop ke folder = copy/move,
  drop folder ke area kosong = pin. Aplikasi keluar saat jendela utama ditutup walau shelf terbuka.

## Risiko yang tersisa
- `beginDraggingSession` dimulai dari handler mouse-move GPUI; event mouse-up dikonsumsi sesi drag
  AppKit sehingga GPUI tidak melihatnya. Diuji tidak merusak state kita (drag pending dibersihkan
  saat drag dimulai), tetapi perlu dicek manual.
- Drop dari aplikasi yang hanya menyediakan *file promise* (mis. lampiran Mail, gambar dari browser)
  tidak didukung GPUI 0.2.2 (hanya `NSFilenamesPboardType`).
