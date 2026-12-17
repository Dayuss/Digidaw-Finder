//! Token desain Digidaw Finder (ADR 0008). Semua warna dan font UI lewat sini.
//!
//! Makna warna (jangan ditukar):
//! - `accent` (biru) = orang: aksi utama, item aktif di sidebar/tab, panel aktif.
//! - `cool` = instrumen: nilai terukur (ukuran, jumlah, status git, waktu).
//! - `ok` / `bad` hanya untuk status dan perbedaan.
//!
//! Permukaan datar bertingkat (sidebar < isi < toolbar < `surface`); dipisah oleh beda terang,
//! garis hanya bila perlu; tanpa gradien.

use gpui::{App, Global, Hsla, WindowAppearance, rgb, rgba};

/// Font isi (sans sistem).
#[cfg(target_os = "macos")]
pub const FONT_BODY: &str = ".SystemUIFont";
#[cfg(target_os = "windows")]
pub const FONT_BODY: &str = "Segoe UI";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const FONT_BODY: &str = "sans-serif";

/// Font untuk nilai terukur (ukuran, tanggal, jumlah, path teknis, kode). Di macOS dimuat
/// dari `/System/Library/Fonts/SFNSMono.ttf` saat start; jika gagal, `FONT_MONO_FALLBACK`.
/// Di Windows DirectWrite menemukan font sistem by name (Consolas sejak Windows 7).
#[cfg(target_os = "macos")]
pub const FONT_MONO: &str = ".SF NS Mono";
#[cfg(target_os = "windows")]
pub const FONT_MONO: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const FONT_MONO: &str = "monospace";

#[cfg(target_os = "macos")]
pub const FONT_MONO_FALLBACK: &str = "Menlo";
#[cfg(target_os = "windows")]
pub const FONT_MONO_FALLBACK: &str = "Segoe UI";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const FONT_MONO_FALLBACK: &str = "monospace";

/// Skala tipe aplikasi (rasio ~1.15, tetap).
pub mod size {
    pub const CAPTION: f32 = 11.;
    pub const LABEL: f32 = 12.;
    pub const BODY: f32 = 13.;
    pub const LEAD: f32 = 15.;
    pub const TITLE: f32 = 20.;
    pub const READING: f32 = 30.;
}

/// Tinggi kontrol dan baris.
pub mod metric {
    pub const CONTROL: f32 = 28.;
    pub const ROW: f32 = 28.;
    pub const SIDEBAR_ROW: f32 = 28.;
    pub const TOOLBAR: f32 = 44.;
    pub const RADIUS_PANEL: f32 = 8.;
    pub const RADIUS_CONTROL: f32 = 4.;
    pub const ICON: f32 = 15.;
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// Dasar area kerja (daftar file, halaman).
    pub bg: Hsla,
    /// Tingkat terdalam: sidebar, sumur input, kode.
    pub paper3: Hsla,
    pub sidebar_bg: Hsla,
    pub toolbar_bg: Hsla,
    pub header_bg: Hsla,
    /// Panel satu tingkat di atas dasar.
    pub surface: Hsla,
    pub input_bg: Hsla,
    /// Garis 1px antar panel.
    pub border: Hsla,
    /// Garis yang lebih tegas: kontrol outline, baris terpilih.
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    /// Teks di atas isian `accent` (tombol utama).
    pub selection_text: Hsla,
    pub accent_soft: Hsla,
    /// Baris terpilih di panel aktif.
    pub selection: Hsla,
    /// Teks baris terpilih.
    pub selected_text: Hsla,
    /// Baris terpilih di panel yang tidak aktif.
    pub selection_inactive: Hsla,
    pub cool: Hsla,
    pub cool_soft: Hsla,
    pub ok: Hsla,
    pub ok_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub hover: Hsla,
    pub focus: Hsla,
    pub backdrop: Hsla,
}

impl Global for Theme {}

impl Theme {
    /// Terang.
    pub fn light() -> Self {
        Self {
            dark: false,
            bg: rgb(0xf2f3fb).into(),
            paper3: rgb(0xffffff).into(),
            sidebar_bg: rgb(0xffffff).into(),
            toolbar_bg: rgb(0xecedf6).into(),
            header_bg: rgb(0xecedf6).into(),
            surface: rgb(0xffffff).into(),
            input_bg: rgb(0xecedf6).into(),
            border: rgb(0xdde0ea).into(),
            border_strong: rgb(0xa9aebb).into(),
            text: rgb(0x191c21).into(),
            text_secondary: rgb(0x414752).into(),
            text_muted: rgb(0x626772).into(),
            accent: rgb(0x004e99).into(),
            selection_text: rgb(0xffffff).into(),
            accent_soft: rgb(0xd6e3ff).into(),
            selection: rgb(0xcfdcee).into(),
            selected_text: rgb(0x191c21).into(),
            selection_inactive: rgb(0xe1e2ea).into(),
            cool: rgb(0x495f83).into(),
            cool_soft: rgb(0xd6e3ff).into(),
            ok: rgb(0x1d7d3e).into(),
            ok_soft: rgb(0xdef1e1).into(),
            danger: rgb(0xba1a1a).into(),
            danger_soft: rgb(0xffdad6).into(),
            hover: rgba(0x191c210f).into(),
            focus: rgb(0x004e99).into(),
            backdrop: rgba(0x191c2140).into(),
        }
    }

    /// Gelap.
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: rgb(0x191c21).into(),
            paper3: rgb(0x0b0e14).into(),
            sidebar_bg: rgb(0x0b0e14).into(),
            toolbar_bg: rgb(0x1d2026).into(),
            header_bg: rgb(0x1d2026).into(),
            surface: rgb(0x272a30).into(),
            input_bg: rgb(0x0b0e14).into(),
            border: rgb(0x2e323a).into(),
            border_strong: rgb(0x5b616d).into(),
            text: rgb(0xe1e2ea).into(),
            text_secondary: rgb(0xc1c6d4).into(),
            text_muted: rgb(0x959ba8).into(),
            accent: rgb(0xa8c8ff).into(),
            selection_text: rgb(0x003062).into(),
            accent_soft: rgb(0x263a58).into(),
            selection: rgb(0x353d4d).into(),
            selected_text: rgb(0xe1e2ea).into(),
            selection_inactive: rgb(0x272a30).into(),
            cool: rgb(0xb1c7f1).into(),
            cool_soft: rgb(0x193152).into(),
            ok: rgb(0x61cb7c).into(),
            ok_soft: rgb(0x162519).into(),
            danger: rgb(0xffb4ab).into(),
            danger_soft: rgb(0x3b1518).into(),
            hover: rgba(0xe1e2ea12).into(),
            focus: rgb(0xa8c8ff).into(),
            backdrop: rgba(0x00000099).into(),
        }
    }

    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        // Hook QA: paksa varian tanpa mengubah pengaturan sistem.
        match std::env::var("DIGIDAW_FINDER_APPEARANCE").as_deref() {
            Ok("light") => return Self::light(),
            Ok("dark") => return Self::dark(),
            _ => {}
        }
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }

    /// Tema aktif (terang jika belum di-set).
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_else(Self::light)
    }
}

/// Muat font mono agar `FONT_MONO` tersedia. Mengembalikan nama family yang dipakai.
pub fn load_fonts(cx: &mut App) -> &'static str {
    #[cfg(target_os = "macos")]
    {
        let path = "/System/Library/Fonts/SFNSMono.ttf";
        let loaded = std::fs::read(path)
            .ok()
            .is_some_and(|bytes| cx.text_system().add_fonts(vec![bytes.into()]).is_ok());
        if loaded {
            FONT_MONO
        } else {
            FONT_MONO_FALLBACK
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Windows: DirectWrite menemukan font sistem by name; tidak ada file yang perlu
        // dimuat. (Jika "Consolas" hilang, family fallback UI menanganinya.)
        let _ = cx;
        FONT_MONO
    }
}

/// Nama font mono yang aktif (di-set sekali saat start).
#[derive(Clone, Copy)]
pub struct MonoFont(pub &'static str);
impl Global for MonoFont {}

pub fn mono(cx: &App) -> &'static str {
    cx.try_global::<MonoFont>()
        .map_or(FONT_MONO_FALLBACK, |m| m.0)
}
