//! Token desain Digidaw Finder (Hallmark · tema Console). Semua warna dan font UI lewat sini.
//!
//! Hallmark · theme: console (graphite gelap, paper terang) · shape: app screen · scope: app ·
//! redesign: full · fonts: sistem (SF Pro + SF Mono) · deal: 2/3, seed native-macos-dual-pane-file-5df9
//!
//! Makna warna (jangan ditukar):
//! - `accent` (amber) = orang: aksi utama, seleksi, item yang sedang aktif.
//! - `cool` (biru) = instrumen: nilai terukur (ukuran, jumlah, status git, waktu).
//! - `ok` / `bad` hanya untuk status dan perbedaan.
//!
//! Permukaan: tiga tingkat terang (`paper3` < `bg` < `surface`), dipisah garis 1px `border`;
//! tanpa bayangan dan tanpa gradien.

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
    pub const ROW: f32 = 26.;
    pub const SIDEBAR_ROW: f32 = 26.;
    pub const TOOLBAR: f32 = 44.;
    pub const RADIUS_PANEL: f32 = 8.;
    pub const RADIUS_CONTROL: f32 = 6.;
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
    /// Console · paper.
    pub fn light() -> Self {
        Self {
            dark: false,
            bg: rgb(0xfaf8f4).into(),
            paper3: rgb(0xf2f0eb).into(),
            sidebar_bg: rgb(0xf2f0eb).into(),
            toolbar_bg: rgb(0xfaf8f4).into(),
            header_bg: rgb(0xf2f0eb).into(),
            surface: rgb(0xffffff).into(),
            input_bg: rgb(0xf2f0eb).into(),
            border: rgb(0xdad7d2).into(),
            border_strong: rgb(0xbab7b0).into(),
            text: rgb(0x17130f).into(),
            text_secondary: rgb(0x37322e).into(),
            text_muted: rgb(0x625c58).into(),
            accent: rgb(0xa15c00).into(),
            selection_text: rgb(0xfffbf4).into(),
            accent_soft: rgb(0xf6e2c0).into(),
            selection: rgb(0xf6e2c0).into(),
            selected_text: rgb(0x17130f).into(),
            selection_inactive: rgb(0xe6e3dd).into(),
            cool: rgb(0x116bb5).into(),
            cool_soft: rgb(0xd9eafc).into(),
            ok: rgb(0x1d7d3e).into(),
            ok_soft: rgb(0xdef1e1).into(),
            danger: rgb(0xb63132).into(),
            danger_soft: rgb(0xffe4e1).into(),
            hover: rgba(0x17130f0d).into(),
            focus: rgb(0xa15c00).into(),
            backdrop: rgba(0x17130f40).into(),
        }
    }

    /// Console · graphite.
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: rgb(0x0d1013).into(),
            paper3: rgb(0x06080b).into(),
            sidebar_bg: rgb(0x080a0d).into(),
            toolbar_bg: rgb(0x0d1013).into(),
            header_bg: rgb(0x15191c).into(),
            surface: rgb(0x15191c).into(),
            input_bg: rgb(0x06080b).into(),
            border: rgb(0x2d3135).into(),
            border_strong: rgb(0x484e54).into(),
            text: rgb(0xeceff2).into(),
            text_secondary: rgb(0xc3c8cc).into(),
            text_muted: rgb(0x9da2a8).into(),
            accent: rgb(0xf7b83d).into(),
            selection_text: rgb(0x1c0e00).into(),
            accent_soft: rgb(0x38280a).into(),
            selection: rgb(0x38280a).into(),
            selected_text: rgb(0xeceff2).into(),
            selection_inactive: rgb(0x22272b).into(),
            cool: rgb(0x6ebcfc).into(),
            cool_soft: rgb(0x142e43).into(),
            ok: rgb(0x61cb7c).into(),
            ok_soft: rgb(0x162519).into(),
            danger: rgb(0xf66d67).into(),
            danger_soft: rgb(0x2f1a18).into(),
            hover: rgba(0xeceff20f).into(),
            focus: rgb(0xf7b83d).into(),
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
