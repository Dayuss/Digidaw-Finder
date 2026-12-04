# ADR 0006: Duplikat, Smart Downloads, Smart Clean, About This Mac

- Status: Diterima
- Tanggal: 2026-12-03

## Duplikat (`digidaw-finder-index::dupes`)
Bertahap agar hanya kandidat yang dibaca: kelompok ukuran → hash parsial blake3 (ukuran + 64 KB
awal + 64 KB akhir) → hash penuh (hanya file > 128 KB; yang lebih kecil sudah terbaca utuh).
File kosong dan hard link ke inode yang sama diabaikan (bukan pemborosan ruang). Elemen pertama
tiap kelompok = file terlama = "asli". Paralel (rayon) dan bisa dibatalkan.

## Smart Downloads
- Hanya file di level teratas `~/Downloads`; folder, file tersembunyi, dan unduhan belum selesai
  (`.crdownload`, `.download`, `.part`, …) tidak disentuh.
- Kategori dari `FileKind` → `Images/Documents/Archives/Installers/Audio/Video/Code/Other`.
- Tanda (hanya informasi): installer (`.dmg/.pkg`), duplikat (bukan yang terlama), tidak dibuka
  ≥ 90 hari (`kMDItemLastUsedDate` via `NSMetadataItem`, fallback atime).
- Eksekusi = `FileOp::Organize` → **satu** `UndoRecord::Batch` (buat folder + pindah). Undo
  membalik dari belakang: file kembali, lalu folder kategori yang kosong ke Trash.

## Smart Clean
- **Safe to clear**: cache aplikasi di `~/Library/Caches` (≥ 20 MB, kecuali `com.apple.*` yang
  dikelola sistem), `~/Library/Logs`, Xcode DerivedData. Dipilih otomatis.
- **Your call**: installer, duplikat, dan file tak dibuka 90 hari di Downloads; 10 file terbesar
  (≥ 1 GB) di Home di luar Library; backup iPhone/iPad dan lampiran Mail (lokasi TCC).
  Tidak dipilih otomatis.
- Setiap saran wajib punya `reason`. Path yang muncul di dua saran hanya dibuang sekali.
- Semua lewat `FileOp::Trash` → bisa di-undo; UI menjelaskan ruang baru kosong setelah Trash
  dikosongkan. Digidaw Finder tidak pernah mengosongkan Trash.
- Diukur di Mac pengembang: 12 saran dalam 4,8 s, folder terbesar dalam 8 s (release, pool I/O).

## Full Disk Access
Tidak ada API untuk meminta izin ini. Deteksi = mencoba membuka
`~/Library/Application Support/com.apple.TCC/TCC.db`. Tanpa izin, saran di lokasi terlindungi
tampil dengan `paths` kosong (tidak bisa dipilih) dan banner berisi tombol ke
`x-apple.systempreferences:…Privacy_AllFiles`. Banner hanya muncul di Smart Clean dan hanya jika ada
saran yang membutuhkannya. Catatan: saat dijalankan dari Terminal (`cargo run`), izin berlaku
untuk aplikasi Terminal, bukan Digidaw Finder.

## About This Mac (`digidaw-finder-platform::system`)
| Data | Sumber |
|---|---|
| Model, chip | `sysctlbyname("hw.model" / "machdep.cpu.brand_string")` |
| macOS | `NSProcessInfo.operatingSystemVersionString` |
| Memori | `hw.memsize`; terpakai = (internal − purgeable + wired + compressed) × `hw.pagesize` via `host_statistics64` |
| Penyimpanan | `NSURL` `volumeTotalCapacity` / `volumeAvailableCapacityForImportantUsage` (termasuk purgeable) |
| Baterai | registry IOKit `AppleSmartBattery`: `CurrentCapacity`, `CycleCount`, `AppleRawMaxCapacity / DesignCapacity`, `IsCharging`, `ExternalConnected` |
| Layar | `NSScreen` (main thread) |
| SIP / FileVault / Gatekeeper / Firewall | tidak ada API publik → `/usr/bin/csrutil status`, `/usr/bin/fdesetup status`, `/usr/sbin/spctl --status`, `/usr/libexec/ApplicationFirewall/socketfilterfw --getglobalstate`: path absolut, argumen tetap, tanpa shell, batas waktu 5 s |

Setiap nilai `Option`; `None` ditampilkan "Not available". Home juga beralih ke kapasitas
"important usage" (Finder menampilkan angka yang sama), menggantikan `statvfs` dari ADR 0005.
