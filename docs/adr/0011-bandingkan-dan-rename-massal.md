# ADR 0011: Bandingkan & sinkronkan folder, rename massal

- Status: Diterima
- Tanggal: 2026-12-04

## Bandingkan & sinkronkan (⇧⌘C, tombol di toolbar saat ≥ 2 panel)
- Panel kiri dibandingkan dengan panel kanan (indeks panel lebih kecil = kiri); tombol ⇄ menukar sisi. Folder yang sama atau bersarang (satu di dalam yang lain) ditolak.
- `digidaw_finder_index::compare_dirs`: walk rekursif kedua sisi sekaligus. Folder yang ada di kedua sisi ditelusuri; folder yang hanya ada di satu sisi menjadi satu baris dan disalin utuh. Symlink tidak diikuti; `.DS_Store`/`.localized` dilewati. Batas 200.000 item; dibatalkan saat perbandingan baru dimulai.
- Status (`digidaw_finder_core::classify`): hanya di kiri/kanan, kiri/kanan lebih baru, isi berbeda (waktu sama), file vs folder, identik. Toleransi waktu 2 detik (resolusi FAT/exFAT). Ukuran sama tapi waktu beda → blake3 penuh, paralel, agar salinan yang hanya beda tanggal tidak dianggap berubah.
- Preset arah: *Both ways* (yang hilang + yang lebih baru ke dua arah), *Left to right*, *Right to left*. Satu arah **tidak** menimpa file yang lebih baru di tujuan; "isi berbeda" dan "file vs folder" tidak pernah dipilih otomatis. Tiap baris bisa diubah dengan klik (skip → kanan → kiri).
- Eksekusi `FileOp::Sync` → `ops::sync_copies`: tujuan yang sudah ada dipindah ke **Trash** dulu, lalu disalin (clone APFS, metadata ikut); jika penyalinan gagal, file lama dipulihkan. Item yang hanya ada di satu sisi tidak pernah dihapus. Seluruh sinkronisasi = satu langkah undo (`UndoRecord::Batch`). Setelah selesai, perbandingan diulang otomatis.

## Rename massal (F2/Enter dengan > 1 item terpilih)
- Aturan: cari/ganti (teks atau regex, opsi match case; regex dibatasi 1 MB DFA), pola nama dengan token `{name}` `{n}` `{n:3}` `{date}` `{ext}` `{folder}`, nomor awal, huruf (tetap/kecil/BESAR/Judul). Ekstensi selalu dipertahankan; folder tidak punya ekstensi.
- Pratinjau dihitung ulang di reducer setiap aturan berubah. Masalah per baris: nama tidak valid, bentrok sesama item, bentrok dengan file lain di folder. Perbandingan nama tidak membedakan huruf besar/kecil (APFS bawaan). Tombol Rename nonaktif selama ada masalah.
- Eksekusi `FileOp::BatchRename` → `ops::batch_rename` dua tahap: semua item ke nama sementara `.digidaw-finder-rename-<pid>-<i>`, lalu ke nama akhir. Ini membuat tukar nama (a ↔ b) dan perubahan huruf saja aman. Item yang gagal di tahap kedua dikembalikan ke nama asli. Satu langkah undo; pembalikan berjalan mundur lewat nama sementara yang sama.

## Batasan
- Perbandingan hanya memakai nama, ukuran, waktu, dan isi; izin file dan atribut tambahan tidak dibandingkan.
- Tidak ada mode "mirror" (menghapus item yang hanya ada di tujuan) — sengaja, agar sinkronisasi tidak pernah membuang data.
- Daftar nama yang dicek bentrok berasal dari isi panel; file tersembunyi yang tidak ditampilkan tetap dilindungi oleh rename tanpa-timpa di tahap eksekusi.
