# ADR 0013 — Paritas interaksi dengan Finder macOS

Status: **Diterima, diimplementasikan** (2026-12-14); uji manual macOS & Windows belum.
Terkait: ADR 0008 (sistem desain), ADR 0002 (GPUI), T1.13–T1.27, Tahap 7 di `docs/TASKS.md`.

## Konteks

Fitur inti sudah ada: dua–empat panel, mode Icons/List/Columns/Gallery, Peek, tree di List,
Cut/Copy/Paste lewat clipboard sistem, menu konteks, dan Drop Shelf. Namun dibandingkan
Finder, interaksinya terasa kaku. Penyebabnya bukan fitur yang hilang, melainkan perilaku
kecil yang tidak sesuai harapan pengguna Mac:

| # | Perilaku Finder | Kondisi sekarang | Dampak |
|---|---|---|---|
| 1 | Drag antar panel/folder: pindah dalam satu volume, salin lintas volume | macOS: drag native sudah jalan, tetapi default selalu salin. Windows: drag dari panel tidak jalan (`IDropSource` stub) | Aturan terbalik; Windows tidak bisa drag |
| 2 | Spring-loaded folder: tahan drag di atas folder, folder terbuka | Belum ada | Drag jarak jauh tidak praktis |
| 3 | Rubber-band selection (seret kotak untuk memilih) di Icons dan List | Belum ada | Pemilihan banyak item harus klik-Shift satu per satu |
| 4 | Typeahead: ketik huruf, seleksi pindah ke nama yang cocok | Belum ada | Mencari file di folder besar lambat |
| 5 | Rename di tempat (inline) dengan Enter atau klik lambat | F2 membuka modal rename | Terasa berat untuk satu nama |
| 6 | Enter = rename, Cmd+↓ = buka | Enter = buka (`keymap.rs:100`), F2 = rename | Kebiasaan Mac tidak cocok |
| 7 | Animasi halus: hover, seleksi, buka/tutup Peek, pindah mode tampilan | Tidak ada animasi | Setiap perubahan langsung loncat |
| 8 | Umpan balik drop: sorot target, kursor copy/move | Sorot target sudah ada; kursor/teks salin-pindah belum | Hasil drop baru terlihat setelah dilepas |
| 9 | Get Info (Cmd+I) | Belum ada | Info file hanya lewat Peek |
| 10 | Lebar kolom List bisa diseret, urutan kolom bisa diubah | Belum ada | Kolom tidak bisa disesuaikan |

## Keputusan

1. **Acuan macOS adalah Finder; di Windows ikut Explorer** untuk tombol dan shortcut.
2. **Drop:** pindah dalam satu volume, salin lintas volume. macOS: Option = salin, Cmd =
   pindah. Windows: Ctrl = salin, Shift = pindah. Berlaku juga untuk drop dari aplikasi lain
   dan Drop Shelf; semua lewat `ops.rs` sehingga bisa di-undo.
3. **Drag:** macOS tetap drag native; platform tanpa drag native (`SUPPORTS_DRAG_OUT =
   false`, Windows) memakai `on_drag` GPUI antar panel. Drag keluar Windows tetap tugas W1.
4. **Enter:** macOS = rename (Cmd+↓ buka); Windows = buka (F2 rename).
5. **Shortcut** memakai `secondary-` GPUI (Cmd di macOS, Ctrl di Windows). Tambahan Windows:
   Alt+←/→, Backspace, Delete, Alt+Enter. "Tambah ke sidebar" di Windows = Ctrl+D.
6. **Animasi:** fade 150 ms untuk Peek dan pindah mode; mati bila "Reduce motion" aktif
   (dibaca saat app dibuka). Hover tetap instan seperti Finder.
7. **Logika murni** (aturan drop, rubber-band, typeahead, kolom) di `core/interact.rs`;
   wiring GPUI di `ui/interact.rs`; API OS di `platform/*/input.rs`. Tanpa dependensi baru.

## Batasan yang diketahui

- Rubber-band tidak auto-scroll; di List dimulai dari ruang kosong atau kolom data.
- Rename di tempat hanya List dan Icons; Columns/Gallery tetap dialog. Klik lambat belum ada.
- Drag internal Windows tidak bisa menuju jendela Drop Shelf.
- Belum ada teks "Salin ke…/Pindah ke…" saat drag.
- Teks bantuan di UI masih memakai simbol ⌘ di Windows (W2).

## Verifikasi

- `cargo test`: logika core dan test GPUI headless (typeahead, rubber-band, rename, Get Info).
  Test drag internal/spring hanya berjalan di platform tanpa drag native; dijalankan sekali di
  macOS dengan flag dipaksa, lulus.
- `platform` dan `core` lolos `cargo check --target x86_64-pc-windows-msvc`. Crate `ui`,
  `index`, dan `app` **belum** di-build di Windows.
- Tampilan dan rasa drag/animasi **belum** dicek di layar.
