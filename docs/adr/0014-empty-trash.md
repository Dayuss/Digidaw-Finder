# ADR 0014: Empty Trash sebagai satu-satunya penghapusan permanen

- Status: Diterima
- Tanggal: 2026-12-17

## Konteks
Invarian proyek: file pengguna tidak pernah dihapus permanen; semua lewat Trash dan bisa di-undo.
Untuk menggantikan Finder, pengguna perlu mengosongkan Trash. Itu secara definisi penghapusan
permanen, jadi invarian perlu pengecualian yang sempit dan eksplisit.

## Keputusan
- Pengecualian hanya **Empty Trash**: hapus isi `~/.Trash` (macOS).
- `core::trash::{trash_stats, empty_trash}` menolak path yang bukan folder bernama `.Trash` atau
  anak `.Trashes` (`is_trash_dir`), sehingga salah path tidak bisa menghapus folder biasa.
  Symlink dihapus sebagai link, tidak diikuti. `.DS_Store` dibiarkan.
- Alur: aksi → hitung isi (thread latar) → dialog konfirmasi berisi jumlah dan ukuran, berlabel
  tidak bisa di-undo → hapus (thread latar) → notice; item yang gagal dilaporkan, sisanya lanjut.
  Tidak masuk undo stack.
- Belum ada: Delete Immediately per item, Put Back, Trash per volume, Windows (Recycle Bin bukan
  folder biasa; tombol disembunyikan lewat `SUPPORTS_TRASH_FOLDER`).

## Konsekuensi
Membaca `~/.Trash` butuh Full Disk Access; tanpanya pengguna melihat pesan yang menjelaskannya.
