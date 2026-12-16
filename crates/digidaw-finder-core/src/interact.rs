//! Logika interaksi gaya Finder (ADR 0013): aturan drop, rubber-band, typeahead, kolom List,
//! dan data Get Info.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::state::DropMode;

/// Aturan Finder/Explorer: tombol salin/pindah menang; tanpa tombol, pindah dalam satu volume
/// dan salin lintas volume.
pub fn drop_mode(same_volume: bool, copy_key: bool, move_key: bool) -> DropMode {
    if copy_key {
        DropMode::Copy
    } else if move_key || same_volume {
        DropMode::Move
    } else {
        DropMode::Copy
    }
}

/// `false` bila tidak bisa dipastikan (hasilnya salin: tidak merusak sumber).
pub fn same_volume(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::symlink_metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => false,
        }
    }
    // shortcut: membandingkan huruf drive/share saja; volume yang di-mount ke folder NTFS
    // dianggap satu volume. Pakai GetVolumePathNameW bila itu jadi masalah.
    #[cfg(not(unix))]
    {
        let prefix = |p: &Path| match p.components().next() {
            Some(std::path::Component::Prefix(x)) => {
                Some(x.as_os_str().to_string_lossy().to_ascii_lowercase())
            }
            _ => None,
        };
        prefix(a).is_some() && prefix(a) == prefix(b)
    }
}

/// Baris List yang terkena kotak seleksi; `y0`/`y1` dalam koordinat isi daftar.
pub fn band_rows(y0: f32, y1: f32, row_h: f32, count: usize) -> Range<usize> {
    let (lo, hi) = (y0.min(y1), y0.max(y1));
    if hi < 0. || row_h <= 0. {
        return 0..0;
    }
    let first = ((lo.max(0.) / row_h) as usize).min(count);
    let last = ((hi / row_h) as usize + 1).min(count);
    first..last
}

/// Ubin Icons yang terkena kotak seleksi (koordinat isi grid, asal di ubin pertama).
pub fn band_tiles(
    from: (f32, f32),
    to: (f32, f32),
    tile: (f32, f32),
    cols: usize,
    count: usize,
) -> Vec<usize> {
    let right = from.0.max(to.0);
    let left = from.0.min(to.0);
    band_rows(from.1, to.1, tile.1, count.div_ceil(cols.max(1)))
        .flat_map(|row| (0..cols).map(move |col| (row, col)))
        .filter(|(_, col)| {
            let x = *col as f32 * tile.0;
            right >= x && left < x + tile.0
        })
        .map(|(row, col)| row * cols + col)
        .filter(|ix| *ix < count)
        .collect()
}

/// Jarak geser horizontal (px) sebelum dianggap gestur.
const SWIPE_DISTANCE: f32 = 90.;

/// Geser dua jari di trackpad → kembali/maju. Hanya satu aksi per gestur; event momentum
/// setelah jari diangkat diabaikan karena tidak didahului `start`.
#[derive(Debug, Default)]
pub struct Swipe {
    total: Option<(f32, f32)>,
}

impl Swipe {
    pub fn start(&mut self) {
        self.total = Some((0., 0.));
    }

    pub fn end(&mut self) {
        self.total = None;
    }

    /// `Some(true)` = kembali (jari ke kanan), `Some(false)` = maju.
    pub fn push(&mut self, dx: f32, dy: f32) -> Option<bool> {
        let (x, y) = self.total.as_mut()?;
        *x += dx;
        *y += dy.abs();
        // Gerakan dominan vertikal adalah scroll biasa.
        if x.abs() < SWIPE_DISTANCE || x.abs() < *y * 2. {
            return None;
        }
        let back = *x > 0.;
        self.total = None;
        Some(back)
    }
}

/// Jeda ketik yang memulai kata baru.
const TYPEAHEAD_RESET: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct TypeAhead {
    buffer: String,
    last: Option<Instant>,
}

impl TypeAhead {
    pub fn is_active(&self, now: Instant) -> bool {
        self.last
            .is_some_and(|t| now.duration_since(t) < TYPEAHEAD_RESET)
    }

    pub fn push(&mut self, text: &str, now: Instant) -> String {
        if !self.is_active(now) {
            self.buffer.clear();
        }
        self.buffer.push_str(text);
        self.last = Some(now);
        self.buffer.clone()
    }
}

/// Kolom List selain Name (Name selalu pertama, seperti Finder).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnKind {
    Size,
    Modified,
    Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListColumn {
    pub kind: ColumnKind,
    pub width: u32,
}

pub const COLUMN_WIDTHS: std::ops::RangeInclusive<u32> = 64..=360;

pub fn default_columns() -> Vec<ListColumn> {
    [
        (ColumnKind::Size, 96),
        (ColumnKind::Modified, 156),
        (ColumnKind::Kind, 128),
    ]
    .map(|(kind, width)| ListColumn { kind, width })
    .to_vec()
}

/// Kolom dari config yang diedit tangan: buang duplikat, lengkapi yang hilang, batasi lebar.
pub fn normalize_columns(columns: &[ListColumn]) -> Vec<ListColumn> {
    let mut out: Vec<ListColumn> = Vec::new();
    for c in columns.iter().copied().chain(default_columns()) {
        if !out.iter().any(|o| o.kind == c.kind) {
            let width = c.width.clamp(*COLUMN_WIDTHS.start(), *COLUMN_WIDTHS.end());
            out.push(ListColumn { width, ..c });
        }
    }
    out
}

/// Isi panel Get Info.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub path: PathBuf,
    pub is_dir: bool,
    /// Ukuran file; `None` untuk folder.
    pub size: Option<u64>,
    /// Jumlah item langsung di dalam folder.
    pub items: Option<usize>,
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
    pub readonly: bool,
}

/// I/O: panggil dari pool, bukan reducer.
pub fn file_info(path: &Path) -> std::io::Result<FileInfo> {
    let meta = std::fs::symlink_metadata(path)?;
    let is_dir = meta.is_dir();
    Ok(FileInfo {
        path: path.to_path_buf(),
        is_dir,
        size: (!is_dir).then_some(meta.len()),
        items: is_dir
            .then(|| std::fs::read_dir(path).ok().map(Iterator::count))
            .flatten(),
        created: meta.created().ok(),
        modified: meta.modified().ok(),
        readonly: meta.permissions().readonly(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_defaults_follow_volume_and_keys_win() {
        assert_eq!(drop_mode(true, false, false), DropMode::Move);
        assert_eq!(drop_mode(false, false, false), DropMode::Copy);
        assert_eq!(drop_mode(true, true, false), DropMode::Copy);
        assert_eq!(drop_mode(false, false, true), DropMode::Move);
        let tmp = tempfile::tempdir().unwrap();
        assert!(same_volume(tmp.path(), tmp.path()) || cfg!(windows));
        assert!(!same_volume(&tmp.path().join("missing"), tmp.path()));
    }

    #[test]
    fn band_geometry() {
        assert_eq!(band_rows(25., 5., 10., 10), 0..3);
        assert_eq!(band_rows(95., 500., 10., 10), 9..10);
        assert_eq!(band_rows(150., 160., 10., 10), 10..10);
        assert_eq!(band_rows(-20., -5., 10., 10), 0..0);
        // 3 kolom, 7 item: kotak menutupi kolom 1–2 di dua baris pertama.
        assert_eq!(
            band_tiles((110., 5.), (250., 150.), (100., 100.), 3, 7),
            [1, 2, 4, 5]
        );
        assert_eq!(
            band_tiles((0., 210.), (290., 220.), (100., 100.), 3, 7),
            [6]
        );
    }

    #[test]
    fn swipe_fires_once_and_ignores_scrolling() {
        let mut s = Swipe::default();
        assert_eq!(s.push(500., 0.), None, "momentum tanpa start");
        s.start();
        assert_eq!(s.push(50., 2.), None);
        assert_eq!(s.push(50., 2.), Some(true));
        assert_eq!(s.push(200., 0.), None);
        s.start();
        assert_eq!(s.push(-100., 0.), Some(false));
        s.start();
        assert_eq!(s.push(100., 300.), None, "scroll vertikal");
    }

    #[test]
    fn typeahead_resets_after_pause() {
        let mut t = TypeAhead::default();
        let now = Instant::now();
        assert_eq!(t.push("d", now), "d");
        assert_eq!(t.push("o", now + Duration::from_millis(500)), "do");
        assert_eq!(t.push("x", now + Duration::from_secs(3)), "x");
    }

    #[test]
    fn columns_are_normalized() {
        let c = |kind, width| ListColumn { kind, width };
        let out = normalize_columns(&[c(ColumnKind::Kind, 9999), c(ColumnKind::Kind, 1)]);
        assert_eq!(
            out.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [ColumnKind::Kind, ColumnKind::Size, ColumnKind::Modified]
        );
        assert_eq!(out[0].width, 360);
    }

    #[test]
    fn info_for_file_and_folder() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a"), "abc").unwrap();
        let dir = file_info(tmp.path()).unwrap();
        assert_eq!((dir.size, dir.items), (None, Some(1)));
        assert_eq!(file_info(&tmp.path().join("a")).unwrap().size, Some(3));
    }
}
