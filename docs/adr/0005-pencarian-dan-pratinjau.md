# ADR 0005: Pencarian, pratinjau, thumbnail, dan Home

- Status: Diterima
- Tanggal: 2026-12-03

## Pencarian (Cmd+K)
- **Indeks nama di memori**, dibangun di latar belakang saat start (walk paralel crate `ignore`
  0.4.35) dari Home, **tanpa** `~/Library`, folder tersembunyi, isi bundle (`.app`, …), dan path
  yang di-`.gitignore`. Diukur di Mac pengembang: 110.154 entri dalam 2,15 s (release); query
  3–5 ms. Karena cepat, indeks tidak disimpan ke disk.
- Diperbarui inkremental oleh watcher FSEvents rekursif pada Home (debounce 1 s); > 5000 path
  sekaligus → bangun ulang.
- Peringkat nama: sama persis > nama tanpa ekstensi > awalan > batas kata > substring > fuzzy
  (subsequence). Multi-kata: term tambahan boleh cocok dengan folder induk ("report 2026").
  Hasil dikelompokkan **folder → file → isi**.
- **Isi file** hanya untuk query ≥ 3 karakter dan **hanya di folder panel aktif** (rekursif),
  bukan seluruh disk: file teks ≤ 1 MB, deteksi biner (NUL di 8 KB pertama), maks 3 baris per
  file, 300 baris, 20.000 file. Hasil dialirkan bertahap ke palet.
- Pembatalan: setiap perubahan query menaikkan `generation`, membatalkan `CancelToken`, dan
  membuang task lama; hasil generasi lama diabaikan reducer.

## Peek (Space)
`preview_kind(node)` (core, teruji) memilih:
| Jenis | Cara |
|---|---|
| PNG/JPEG/WebP/GIF/SVG/BMP/TIFF | `img(path)` GPUI (dekoder bawaan gpui 0.2.2) |
| Teks/kode/tanpa ekstensi | 1 MB / 20.000 baris pertama, `uniform_list` monospace + nomor baris |
| PDF | PDFKit `thumbnailOfSize:forBox:` → PNG, halaman ←/→ |
| HEIC/RAW/video/Office/iWork… | Quick Look `QLThumbnailGenerator` 640 pt |
| Folder | jumlah item, lalu ukuran total (rekursif, dibatalkan saat item berganti) |
| iCloud belum diunduh | pesan saja (pratinjau akan memicu unduhan) |

PDFKit dan Quick Look dipanggil di pool `previews` (bukan main thread); callback Quick Look
dijembatani dengan `RcBlock` + `mpsc::sync_channel` dengan timeout 10 s. Diuji otomatis dengan
PDF yang dibuat di test.

## Thumbnail & info folder (design previews)
- Baris file gambar/video/PDF/dokumen menampilkan thumbnail Quick Look 32 pt@2x, maksimal 6
  permintaan berjalan (LIFO agar baris yang baru terlihat didahulukan). Cache memori (≤ 4000) +
  disk `~/Library/Caches/DigidawFinder/thumbs/<hash path+mtime+ukuran>.png`.
- Kolom ukuran untuk folder menampilkan jumlah item (read_dir, murah); ukuran rekursif hanya di
  Peek agar tidak memindai folder besar tanpa diminta.
- Pool terpisah (`Services::previews`) agar Quick Look tidak menahan scan folder.

## Home
View awal. Kolom pencarian (membuka palet), file terbaru (14 hari, Desktop/Documents/Downloads/
iCloud Drive, kedalaman 3), widget penyimpanan (`statvfs`; ruang purgeable APFS tidak dihitung,
disempurnakan di Tahap 4), dan daftar workspace. Klik = tampilkan di folder; klik dua kali = buka.
