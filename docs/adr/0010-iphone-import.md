# ADR 0010: Impor iPhone & kamera (ImageCaptureCore)

- Status: Diterima (belum diuji dengan perangkat sungguhan)
- Tanggal: 2026-12-04

## Keputusan
- **Platform** (`digidaw-finder-platform::macos::iphone`): `ICDeviceBrowser` (kamera lokal) + satu kelas
  delegate `DigidawFinderDeviceDelegate` (`define_class!`) yang mengimplementasikan semua metode *wajib*
  ICDeviceBrowserDelegate, ICDeviceDelegate, dan ICCameraDeviceDelegate; metode wajib yang hilang
  membuat aplikasi crash saat perangkat dicolok. Thumbnail & metadata dimatikan
  (`shouldGet… → false`). Unduhan lewat
  `requestDownloadFile:options:downloadDelegate:didDownloadSelector:contextInfo:` dengan
  `ICDownloadsDirectoryURL` + `ICSaveAsFilename`; `contextInfo` = id perangkat (32 bit atas) +
  indeks file. Semua callback di main thread → closure → channel → `MainView`.
- **Core** (`digidaw_finder_core::device_import`, teruji): rencana tujuan (subfolder `YYYY-MM` dari tanggal
  pengambilan, `Undated` jika tidak ada), lewati file yang sudah diimpor (nama + ukuran sama), nama
  bentrok diberi nomor seperti Finder, nama dari perangkat disanitasi (tanpa `/`, `:`, titik di
  depan). Catatan undo = `Batch` (folder yang dibuat + `Copied`); undo membuang hasil ke Trash,
  redo memulihkan dari Trash (perangkat tidak dibutuhkan lagi).
- **UI**: halaman "iPhone & Cameras". Pencari dinyalakan saat halaman pertama kali dibuka lalu tetap
  aktif. Tujuan = folder panel aktif. Antrean maks. 4 unduhan bersamaan, progres per byte, tombol
  Stop (file yang sudah tersalin tetap). Selama impor, operasi file lain ditolak (`busy`). Perangkat
  dicabut di tengah impor → sisa dihitung gagal dan impor ditutup.
- File di perangkat tidak pernah dihapus atau diubah (`ICDeleteAfterSuccessfulDownload` tidak dipakai).

## Terverifikasi
Tes unit (rencana, tanggal, sanitasi, undo/redo), pendaftaran kelas delegate saat runtime (objc2
memeriksa tanda tangan metode), dan jalur "tidak ada perangkat" lewat screenshot.

## Belum
Perangkat sungguhan: izin/"Trust", katalog besar (ribuan item), unduhan, dan pencabutan di tengah
impor. Live Photos (pasangan HEIC + MOV) diimpor sebagai dua file terpisah.
