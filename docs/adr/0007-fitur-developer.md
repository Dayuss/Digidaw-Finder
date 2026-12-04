# ADR 0007: Fitur developer (git, buka di tool, cache, paket, Markdown, bookmark)

- Status: Diterima
- Tanggal: 2026-12-03

## Git di path bar
`git2::Repository::discover` dari folder panel → branch (atau hash pendek jika detached,
"(no commits)" untuk repo baru) + jumlah entri status (untracked tidak direkursi, ignored dan
submodule tidak dihitung). Dijalankan di pool pratinjau setiap kali panel memindai folder
(navigasi, ⌘R, atau watcher), jadi status ikut berubah saat file berubah. Cache per folder di
`MainView` (data tampilan, tidak lewat reducer): info lama tetap tampil selama dimuat ulang; jika ada
pemindaian baru selama pemuatan, dimuat sekali lagi sesudahnya.
Batasan: watcher hanya mengawasi folder panel, jadi perubahan di subfolder lain repo baru terlihat
setelah navigasi/⌘R.

## Buka di terminal/editor
`config.open_tools`: `program` (path absolut) + `args` terpisah, `{path}` diganti path folder
sebagai **satu** argumen utuh. Dijalankan dengan `Command` tanpa shell (`digidaw_finder_index::launch`):
program yang selesai < 3 s dengan status gagal dilaporkan beserta baris pertama stderr (mis.
`open -a` untuk aplikasi yang tidak ada); program yang terus berjalan dibiarkan dan dipanen di
thread terpisah. Target: folder tunggal yang terpilih, selain itu folder panel aktif; di halaman
Markdown: folder file tersebut.
Shortcut tool (maksimal 4) dibaca dari config saat start dan divalidasi dengan
`Keystroke::parse`; yang tidak valid dilewati dan dilaporkan, bukan panic di `KeyBinding::new`.
Tombol toolbar hanya muncul untuk tool yang aplikasinya ditemukan di `/Applications`,
`/System/Applications`, atau `~/Applications`.

## Cache developer
Daftar tetap (Cargo registry/git, Homebrew, npm, Yarn, pnpm, pip, Go, Gradle, DerivedData,
cache Simulator) + `node_modules`/`target` di proyek yang tidak diubah ≥ 30 hari (dilihat dari
manifest/lockfile/`src`). Ukuran dihitung sebelum tampil. Berbeda dari Smart Clean: **tidak ada yang
dipilih otomatis** dan eksekusi lewat modal konfirmasi (jumlah + ukuran) → `FileOp::Trash` → ⌘Z.
Diukur di Mac pengembang: 5 cache (2,2 GB) dalam 0,4 s (release).

## Paket terpasang
`brew info --json=v2 --installed`, `npm ls -g --json --depth=0` (dijalankan lewat `node` di
folder yang sama), `python3 -m pip list --format=json`. Program dicari di lokasi umum karena
aplikasi GUI tidak mewarisi PATH shell; `/usr/bin/python3` hanya dipakai jika Command Line Tools
ada (jika tidak, ia membuka dialog instalasi). Batas waktu 30 s per perintah, tanpa shell,
`HOMEBREW_NO_AUTO_UPDATE`. Pengelola yang tidak ada/gagal → catatan, bukan error.
Analisis: duplikat lintas pengelola (nama dinormalkan: huruf kecil, `_`→`-`, tanpa scope npm) dan
"tidak dijalankan ≥ 180 hari" dari atime biner (macOS memperbarui atime secara malas → ditampilkan
sebagai petunjuk). Halaman hanya membaca; Digidaw Finder tidak memasang/menghapus paket.
Diukur: 59 paket dalam 2,2 s.

## Markdown
- Parser `pulldown-cmark` (tabel, strikethrough, task list, footnote) → model blok datar
  (`markdown.rs`, teruji tanpa GPUI): heading, paragraf, item daftar dengan kedalaman, kode,
  garis, tabel, gambar; teks inline dengan rentang gaya dan tautan. Render: `StyledText` +
  `InteractiveText` untuk tautan. HTML tidak dirender (tampil sebagai kode; komentar disembunyikan).
- Tautan: http(s)/mailto → browser; path relatif ke `.md` → dibuka di viewer; file lain →
  ditampilkan di panel. Gambar lokal relatif terhadap file; gambar web lewat cache bookmark.
- Editor: `text_area.rs`, multi-baris dengan soft wrap (`shape_text` per paragraf), IME, seleksi
  mouse/keyboard, undo sendiri (ketikan digabung per 0,8 s), Enter meneruskan penanda daftar.
  Hanya baris yang terlihat yang digambar.
- Mode Preview/Edit/Split; ⌘S simpan atomik (file sementara di folder yang sama → rename, izin
  dipertahankan). File > 2 MB atau bukan UTF-8 tidak dibuka.
- Perubahan yang belum disimpan tidak dibuang: meninggalkan halaman memberi pemberitahuan dan buffer
  disimpan; membuka file Markdown lain saat ada perubahan kembali ke dokumen tersebut.
  Batasan: keluar dari aplikasi tidak menanyakan perubahan yang belum disimpan.
- Konteks keyboard `FileBrowser` dimatikan di halaman Markdown agar Space/Tab/Enter menjadi teks.

## Bookmark
- Model di config: koleksi bernama berisi tautan (`url`, `title`, `description`, `image_url`,
  `fetched_at`). URL dinormalkan (`example.com` → `https://example.com`); skema selain http(s)
  ditolak; duplikat dalam satu koleksi ditolak.
- Pratinjau (`digidaw_finder_index::web`, `ureq`): batas waktu 10 s, maks 5 redirect, HTML dibaca maks
  512 KB (cukup untuk `<head>`); og:title/twitter:title → `<title>`, og:description →
  meta description, og:image (URL relatif diselesaikan terhadap URL akhir). Teks dipotong 300
  karakter. Diambil sekali per URL (`fetched_at`), bisa diulang manual (↻). Gagal → data lama tetap.
- Gambar: hanya png/jpeg/gif/webp, maks 5 MB, ke `~/Library/Caches/DigidawFinder/bookmarks/<blake3>`
  (tulis `.part` lalu rename). Tidak ada data pengguna yang dikirim selain permintaan GET ke URL itu.
