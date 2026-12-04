# ADR 0001: Arsitektur workspace

- Status: Diterima
- Tanggal: 2026-12-03

## Konteks
Digidaw Finder adalah file manager native macOS dengan Rust + GPUI. Logika operasi file harus bisa diuji tanpa UI, dan integrasi Cocoa harus terisolasi.

## Keputusan
**Toolchain:** Rust stable 1.100.1 (rustc 20ddd0171, 2026-11-25), cargo 1.100.1, clippy 0.1.100, rustfmt 1.11.0. Edition 2024 (spesifikasi: 2021 atau lebih baru).

**Crate** (Cargo workspace, `crates/*`):

| Crate | Isi | Boleh bergantung pada |
|---|---|---|
| `digidaw-finder-core` | model (FsNode, Folder, Workspace), operasi file, undo stack, history, config | std, serde, thiserror |
| `digidaw-finder-index` | scan async, ukuran folder, duplikat, indeks pencarian | core |
| `digidaw-finder-platform` | wrapper Cocoa (Trash, iCloud, FDA, PDFKit, QuickLook) | core (mengimplementasikan trait-nya) |
| `digidaw-finder-ui` | komponen GPUI | core, index, gpui |
| `digidaw-finder-app` | binary `digidaw-finder`: state global, wiring, keymap | semua |

Aturan: `core` dan `index` tidak bergantung pada GPUI. Kemampuan platform dimasukkan lewat trait yang didefinisikan di `core` (mis. `Trash`), sehingga test core memakai implementasi palsu.

**Model state:** perubahan state melalui enum action eksplisit yang di-dispatch ke satu reducer. Action GPUI (`actions!`) hanya menerjemahkan input keyboard/mouse ke action domain ini. Setiap operasi file menghasilkan `UndoRecord`.

**Error:** `thiserror` di crate library, `anyhow` di `digidaw-finder-app`. `clippy::unwrap_used`/`expect_used` aktif sebagai warning di seluruh workspace (jadi error di `clippy -D warnings`); test boleh `#[allow]`.

**I/O berat:** dijalankan di thread pool (rayon) atau `background_executor` GPUI, dengan hasil dikirim ke UI; UI thread tidak pernah membaca disk secara sinkron untuk folder besar.

## Konsekuensi
- Core bisa diuji cepat tanpa build GPUI.
- Ada sedikit boilerplate untuk menerjemahkan action GPUI ke action domain.
