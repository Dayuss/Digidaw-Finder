# ADR 0003: Reducer, konteks keybinding, dan operasi file tanpa timpa

- Status: Diterima
- Tanggal: 2026-12-03

## 1. Reducer murni di `digidaw-finder-core`
`AppState::update(Action) -> Vec<Effect>` (modul `state`) tidak melakukan I/O. `Workspace` di
`digidaw-finder-ui` adalah shell: menerjemahkan action GPUI → `Action`, menjalankan `Effect` di pool rayon
milik `Scanner`, lalu mengirim hasilnya kembali sebagai `Action::*Finished`.

Ini menyimpang sedikit dari pembagian awal ("state global di `app/`") agar reducer bisa diuji
tanpa GPUI. `digidaw-finder-app` sekarang hanya berisi wiring: config, layanan (Scanner, MacTrash), menu,
dan jendela.

- Selama operasi file atau undo berjalan (`busy`), operasi lain ditolak dengan pesan. Ini
  mencegah undo stack balapan dengan operasi yang belum selesai.
- Undo async: `UndoStack::take` di thread UI → `revert` di pool → `UndoStack::finish`.
- Hasil scan membawa `generation`; hasil basi diabaikan. Mengganti task scan panel membatalkan
  scan lama (drop `ScanHandle` → `CancelToken`).

## 2. Konteks keybinding
- `FileBrowser`: elemen daftar file yang memegang fokus. Semua shortcut file (Space, Enter, panah,
  F5/F6, ⌘Z, ⌘K, ⌘⌫) hanya aktif di sini.
- `Modal` dan `TextInput`: saat dialog rename/folder baru terbuka, fokus pindah ke input, sehingga
  Space mengetik spasi dan ⌘Z tidak membatalkan operasi file.
- Reducer juga mengabaikan aksi navigasi selama modal teks terbuka (pertahanan kedua).
- Enter = buka (sesuai T1.14). Rename = F2 (bukan Enter seperti Finder).

## 3. Operasi file tidak pernah menimpa atau menghapus permanen
- Rename/move: `renamex_np(RENAME_EXCL)`, atomik dan gagal jika tujuan ada. Volume tanpa dukungan
  RENAME_EXCL jatuh ke cek-lalu-rename.
- Copy file: `copyfile(COPYFILE_CLONE)`: clone APFS (instan), implisit `EXCL | NOFOLLOW_SRC`.
- Konflik nama → "Keep Both" (`a 2.txt`), baik copy maupun move.
- Move lintas volume = salin lalu sumber ke Trash. Salinan parsial yang gagal dibuang ke Trash.
- Undo "New Folder" menolak jika folder sudah berisi; undo "Trash" menolak jika path asal sudah
  dipakai file baru.
- Undo Copy = salinan ke Trash; redo = pulihkan dari Trash (bukan salin ulang).

## 4. Membuka file
`cx.open_with_system` GPUI menjalankan `open <path>` lewat `Command` (bukan shell). Shell hanya
mengirim path absolut sehingga nama berawalan `-` tidak terbaca sebagai opsi.
