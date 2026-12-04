//! State palet pencarian (Cmd+K) dan pemilihan jenis pratinjau (Peek). Tanpa I/O.

use std::path::PathBuf;
use std::time::SystemTime;

use crate::node::{CloudStatus, FileKind, FsNode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentMatch {
    pub path: PathBuf,
    pub line_no: usize,
    pub line: String,
}

/// Satu baris hasil di palet, urut: folder → file → isi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchItem<'a> {
    Folder(&'a SearchHit),
    File(&'a SearchHit),
    Content(&'a ContentMatch),
}

impl SearchItem<'_> {
    pub fn path(&self) -> &std::path::Path {
        match self {
            Self::Folder(h) | Self::File(h) => &h.path,
            Self::Content(c) => &c.path,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IndexStatus {
    #[default]
    NotStarted,
    Building {
        scanned: usize,
    },
    Ready {
        entries: usize,
    },
}

/// Panjang query minimum sebelum isi file ikut dicari.
pub const CONTENT_MIN_CHARS: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchState {
    pub query: String,
    pub generation: u64,
    /// Folder yang isinya dicari (folder panel aktif saat palet dibuka).
    pub scope: PathBuf,
    pub folders: Vec<SearchHit>,
    pub files: Vec<SearchHit>,
    pub content: Vec<ContentMatch>,
    pub name_total: usize,
    pub names_done: bool,
    pub content_done: bool,
    pub selected: usize,
}

impl SearchState {
    pub fn new(scope: PathBuf) -> Self {
        Self {
            scope,
            names_done: true,
            content_done: true,
            ..Self::default()
        }
    }

    pub fn items(&self) -> Vec<SearchItem<'_>> {
        self.folders
            .iter()
            .map(SearchItem::Folder)
            .chain(self.files.iter().map(SearchItem::File))
            .chain(self.content.iter().map(SearchItem::Content))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.folders.len() + self.files.len() + self.content.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn selected_item(&self) -> Option<SearchItem<'_>> {
        self.items().into_iter().nth(self.selected)
    }

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(len - 1);
    }
}

/// Cara menampilkan pratinjau sebuah item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    /// Didekode langsung oleh GPUI (PNG, JPEG, WebP, GIF, SVG, BMP, TIFF).
    Image,
    Text,
    Pdf,
    Folder,
    /// Lewat thumbnail Quick Look (HEIC, RAW, video, dokumen Office/iWork, …).
    QuickLook,
    /// File iCloud yang belum diunduh; pratinjau akan memicu unduhan, jadi tidak dilakukan.
    NotDownloaded,
}

const NATIVE_IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "svg",
];
const EXTRA_TEXT: &[&str] = &[
    "csv",
    "tsv",
    "ini",
    "cfg",
    "conf",
    "env",
    "gitignore",
    "plist",
];

pub fn preview_kind(node: &FsNode) -> PreviewKind {
    if node.is_dir {
        return PreviewKind::Folder;
    }
    if node.cloud == CloudStatus::NotDownloaded {
        return PreviewKind::NotDownloaded;
    }
    let ext = std::path::Path::new(&node.name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if NATIVE_IMAGES.contains(&ext.as_str()) {
        return PreviewKind::Image;
    }
    match node.kind {
        FileKind::Pdf => PreviewKind::Pdf,
        FileKind::Text | FileKind::Code => PreviewKind::Text,
        _ if EXTRA_TEXT.contains(&ext.as_str()) => PreviewKind::Text,
        // Tanpa ekstensi: kemungkinan teks (README, Makefile, LICENSE); pemuat mengecek biner.
        _ if ext.is_empty() => PreviewKind::Text,
        _ => PreviewKind::QuickLook,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentItem {
    pub path: PathBuf,
    pub modified: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    pub available: u64,
}

/// Ruang disk volume yang memuat `path`. Tidak menghitung ruang "purgeable" APFS.
#[cfg(target_os = "macos")]
pub fn disk_space(path: &std::path::Path) -> Option<DiskSpace> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c` C string valid; `st` diisi oleh statvfs jika berhasil (rc == 0).
    let rc = unsafe { libc::statvfs(c.as_ptr(), st.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: rc == 0 → struktur terisi.
    let st = unsafe { st.assume_init() };
    // Lebar tipe field statvfs berbeda antar platform (macOS: blok u32, ukuran u64).
    let frsize: u64 = st.f_frsize;
    Some(DiskSpace {
        total: u64::from(st.f_blocks) * frsize,
        available: u64::from(st.f_bavail) * frsize,
    })
}

/// Windows: `GetDiskFreeSpaceExW` (jumlah byte, bukan blok).
#[cfg(target_os = "windows")]
pub fn disk_space(path: &std::path::Path) -> Option<DiskSpace> {
    let dir = crate::sys::wpath(path).ok()?;
    let mut free: u64 = 0;
    let mut total: u64 = 0;
    let mut _total_free: u64 = 0;
    // SAFETY: pointer ke variabel u64 valid; string folder valid.
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            &dir,
            Some(&mut free),
            Some(&mut total),
            Some(&mut _total_free),
        )
    }
    .ok()?;
    Some(DiskSpace {
        total,
        available: free,
    })
}

/// Unix selain macOS: statvfs.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn disk_space(path: &std::path::Path) -> Option<DiskSpace> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c` C string valid; `st` diisi oleh statvfs jika berhasil (rc == 0).
    let rc = unsafe { libc::statvfs(c.as_ptr(), st.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: rc == 0 → struktur terisi.
    let st = unsafe { st.assume_init() };
    let frsize: u64 = st.f_frsize;
    Some(DiskSpace {
        total: u64::from(st.f_blocks) * frsize,
        available: u64::from(st.f_bavail) * frsize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, kind: FileKind, is_dir: bool) -> FsNode {
        FsNode {
            path: PathBuf::from("/x").join(name),
            name: name.into(),
            size: 1,
            modified: None,
            kind,
            is_dir,
            is_symlink: false,
            hidden: false,
            cloud: CloudStatus::Local,
        }
    }

    #[test]
    fn preview_kinds() {
        assert_eq!(
            preview_kind(&node("a.PNG", FileKind::Image, false)),
            PreviewKind::Image
        );
        assert_eq!(
            preview_kind(&node("a.heic", FileKind::Image, false)),
            PreviewKind::QuickLook
        );
        assert_eq!(
            preview_kind(&node("a.rs", FileKind::Code, false)),
            PreviewKind::Text
        );
        assert_eq!(
            preview_kind(&node("data.csv", FileKind::Spreadsheet, false)),
            PreviewKind::Text
        );
        assert_eq!(
            preview_kind(&node("Makefile", FileKind::Other, false)),
            PreviewKind::Text
        );
        assert_eq!(
            preview_kind(&node("a.pdf", FileKind::Pdf, false)),
            PreviewKind::Pdf
        );
        assert_eq!(
            preview_kind(&node("a.mov", FileKind::Video, false)),
            PreviewKind::QuickLook
        );
        assert_eq!(
            preview_kind(&node("dir", FileKind::Folder, true)),
            PreviewKind::Folder
        );
        let mut cloud = node("a.pdf", FileKind::Pdf, false);
        cloud.cloud = CloudStatus::NotDownloaded;
        assert_eq!(preview_kind(&cloud), PreviewKind::NotDownloaded);
    }

    #[test]
    fn selection_order_and_bounds() {
        let mut s = SearchState::new("/".into());
        s.folders.push(SearchHit {
            path: "/f".into(),
            is_dir: true,
        });
        s.files.push(SearchHit {
            path: "/a".into(),
            is_dir: false,
        });
        s.content.push(ContentMatch {
            path: "/c".into(),
            line_no: 1,
            line: "x".into(),
        });
        assert!(matches!(s.selected_item(), Some(SearchItem::Folder(_))));
        s.move_selection(5);
        assert!(matches!(s.selected_item(), Some(SearchItem::Content(_))));
        s.move_selection(-1);
        assert!(matches!(s.selected_item(), Some(SearchItem::File(_))));
        s.move_selection(-9);
        assert_eq!(s.selected, 0);
    }

    #[test]
    fn disk_space_of_root() {
        let d = disk_space(std::path::Path::new("/")).unwrap();
        assert!(d.total > 0 && d.available <= d.total);
        assert!(disk_space(std::path::Path::new("/definitely/missing")).is_none());
    }
}
