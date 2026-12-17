# ADR 0008: Sistem desain (Hallmark · tema Console)

- Status: Diterima
- Tanggal: 2026-12-04, direvisi 2026-12-16 (desain datar dari Google Stitch)

## Konteks
UI Tahap 1–5 memakai palet bawaan (biru/abu macOS), ikon emoji, label berhuruf kapital, dan
string bertitik tengah. Daftar file juga punya bug: baris `uniform_list` tidak `w_full`, sehingga
kolom ukuran/tanggal/jenis bergeser mengikuti panjang nama dan tidak sejajar dengan header.

## Keputusan
Redesign penuh (app scope) dengan tata letak app screen dari Hallmark: alat yang dipakai orang teliti,
bukan dashboard berkilau.

- **Token** di `digidaw-finder-ui/src/theme.rs` (satu-satunya tempat warna/font). Gelap = *graphite*,
  terang = *paper*; mengikuti tampilan sistem. Override QA: `DIGIDAW_FINDER_APPEARANCE=light|dark`.
- **Makna warna**: aksen biru = orang (aksi utama, item aktif di sidebar/tab, panel aktif);
  baris terpilih bertint lembut; cool = instrumen (ukuran, status git, batang penggunaan); ok/bad
  hanya untuk status.
- **Permukaan**: datar bertingkat (sidebar < isi < toolbar < panel) dibedakan lewat terang, garis
  hanya bila perlu; tanpa gradien. Acuan: ekspor Stitch, font-nya (Mona Sans, Commissioner,
  Red Hat Mono) sengaja tidak dibundel, tetap font sistem.
- **Tipe**: SF Pro sistem untuk teks; SF Mono (`/System/Library/Fonts/SFNSMono.ttf`, dibaca saat
  start, fallback Menlo) hanya untuk nilai terukur: ukuran, jumlah, tanggal, versi, branch.
  Skala tetap 11/12/13/15/20/30. Label huruf biasa, tanpa huruf kapital berspasi.
- **Ikon**: 52 ikon garis digambar khusus (`assets/icons`, grid 24, garis 1,6), disematkan lewat
  `AssetSource` dan diwarnai via token. Tidak ada emoji. Tombol ikon selalu punya tooltip.
- **Kontrol**: tinggi 28px (baris juga 28), radius 4 (panel 8); tombol utama isian aksen, sekunder isian halus.
- **Kunci keyboard** ditampilkan sebagai chip (`widgets::kbd`), bukan teks bertitik tengah.

## Hook pengembangan
`DIGIDAW_FINDER_VIEW=browser|downloads|clean|about|dev|installed|bookmarks|search` membuka halaman itu
saat start, untuk screenshot/QA. Tidak mengubah config.

## Belum dicakup
Varian high-contrast; Drop Shelf, Peek, dan modal hanya diperbarui token/ikonnya dan belum
diverifikasi lewat screenshot karena butuh interaksi.
