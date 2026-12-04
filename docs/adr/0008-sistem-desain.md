# ADR 0008: Sistem desain (Hallmark · tema Console)

- Status: Diterima
- Tanggal: 2026-12-04

## Konteks
UI Tahap 1–5 memakai palet bawaan (biru/abu macOS), ikon emoji, label berhuruf kapital, dan
string bertitik tengah. Daftar file juga punya bug: baris `uniform_list` tidak `w_full`, sehingga
kolom ukuran/tanggal/jenis bergeser mengikuti panjang nama dan tidak sejajar dengan header.

## Keputusan
Redesign penuh (app scope) dengan tema **Console** dari Hallmark: alat yang dipakai orang teliti,
bukan dashboard berkilau.

- **Token** di `digidaw-finder-ui/src/theme.rs` (satu-satunya tempat warna/font). Gelap = *graphite*,
  terang = *paper*; mengikuti tampilan sistem. Override QA: `DIGIDAW_FINDER_APPEARANCE=light|dark`.
- **Makna warna**: amber = orang (aksi utama, seleksi, item aktif); cool/biru = instrumen (ukuran,
  status git, batang penggunaan); ok/bad hanya untuk status. Tidak boleh ditukar.
- **Permukaan**: tiga tingkat terang (sidebar/sumur < dasar < panel) dipisah garis 1px; tanpa
  bayangan, tanpa gradien; satu permukaan dibelah garis, bukan kartu di dalam kartu.
- **Tipe**: SF Pro sistem untuk teks; SF Mono (`/System/Library/Fonts/SFNSMono.ttf`, dibaca saat
  start, fallback Menlo) hanya untuk nilai terukur: ukuran, jumlah, tanggal, versi, branch.
  Skala tetap 11/12/13/15/20/30. Label huruf biasa, tanpa huruf kapital berspasi.
- **Ikon**: 52 ikon garis digambar khusus (`assets/icons`, grid 24, garis 1,6), disematkan lewat
  `AssetSource` dan diwarnai via token. Tidak ada emoji. Tombol ikon selalu punya tooltip.
- **Kontrol**: tinggi 28px, radius 6 (panel 8); tombol utama isian amber, sekunder bergaris.
- **Kunci keyboard** ditampilkan sebagai chip (`widgets::kbd`), bukan teks bertitik tengah.

## Hook pengembangan
`DIGIDAW_FINDER_VIEW=browser|downloads|clean|about|dev|installed|bookmarks|search` membuka halaman itu
saat start, untuk screenshot/QA. Tidak mengubah config.

## Belum dicakup
Varian high-contrast; Drop Shelf, Peek, dan modal hanya diperbarui token/ikonnya dan belum
diverifikasi lewat screenshot karena butuh interaksi.
