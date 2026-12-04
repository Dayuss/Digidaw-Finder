//! Model Smart Downloads & Smart Clean (data murni; pengumpulan data ada di `digidaw-finder-index`).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::node::FileKind;

pub const UNUSED_DAYS: u64 = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DownloadCategory {
    Images,
    Documents,
    Archives,
    Installers,
    Audio,
    Video,
    Code,
    Other,
}

impl DownloadCategory {
    pub fn folder_name(self) -> &'static str {
        match self {
            Self::Images => "Images",
            Self::Documents => "Documents",
            Self::Archives => "Archives",
            Self::Installers => "Installers",
            Self::Audio => "Audio",
            Self::Video => "Video",
            Self::Code => "Code",
            Self::Other => "Other",
        }
    }

    pub fn for_kind(kind: FileKind) -> Self {
        match kind {
            FileKind::Image => Self::Images,
            FileKind::Pdf
            | FileKind::Document
            | FileKind::Spreadsheet
            | FileKind::Presentation
            | FileKind::Text => Self::Documents,
            FileKind::Archive => Self::Archives,
            FileKind::DiskImage | FileKind::Installer => Self::Installers,
            FileKind::Audio => Self::Audio,
            FileKind::Video => Self::Video,
            FileKind::Code => Self::Code,
            _ => Self::Other,
        }
    }
}

/// Input planner: satu file di level teratas Downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadFile {
    pub path: PathBuf,
    pub kind: FileKind,
    pub size: u64,
    /// `kMDItemLastUsedDate` jika ada, selain itu waktu akses (atime).
    pub last_used: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadFlag {
    Installer,
    Duplicate { of: PathBuf },
    Unused { days: u64 },
}

impl DownloadFlag {
    pub fn describe(&self) -> String {
        match self {
            Self::Installer => "Installer: usually not needed once the app is installed".into(),
            Self::Duplicate { of } => format!(
                "Same content as “{}”",
                of.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ),
            Self::Unused { days } => format!("Not opened in {days} days"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    pub path: PathBuf,
    pub size: u64,
    pub category: DownloadCategory,
    pub dest_dir: PathBuf,
    pub flags: Vec<DownloadFlag>,
    pub selected: bool,
}

/// Ekstensi unduhan yang belum selesai; tidak pernah dipindah.
const PARTIAL_DOWNLOADS: &[&str] = &["crdownload", "download", "part", "partial", "opdownload"];

/// Susun rencana: tiap file ke subfolder jenisnya + tanda (installer, duplikat, tak terpakai).
/// `duplicates`: kelompok path identik, elemen pertama dianggap asli.
pub fn plan_downloads(
    root: &Path,
    files: Vec<DownloadFile>,
    duplicates: &[Vec<PathBuf>],
    now: SystemTime,
) -> Vec<PlanItem> {
    let unused_after = Duration::from_secs(UNUSED_DAYS * 86_400);
    let mut items: Vec<PlanItem> = files
        .into_iter()
        .filter(|f| {
            let name = f
                .path
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            let ext = f
                .path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            !name.starts_with('.') && !PARTIAL_DOWNLOADS.contains(&ext.as_str())
        })
        .map(|f| {
            let category = DownloadCategory::for_kind(f.kind);
            let mut flags = Vec::new();
            if category == DownloadCategory::Installers {
                flags.push(DownloadFlag::Installer);
            }
            if let Some(group) = duplicates.iter().find(|g| g.contains(&f.path))
                && let Some(original) = group.first().filter(|o| **o != f.path)
            {
                flags.push(DownloadFlag::Duplicate {
                    of: original.clone(),
                });
            }
            if let Some(age) = f.last_used.and_then(|t| now.duration_since(t).ok())
                && age >= unused_after
            {
                flags.push(DownloadFlag::Unused {
                    days: age.as_secs() / 86_400,
                });
            }
            PlanItem {
                dest_dir: root.join(category.folder_name()),
                path: f.path,
                size: f.size,
                category,
                flags,
                selected: true,
            }
        })
        .collect();
    items.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| a.path.cmp(&b.path))
    });
    items
}

// ---- Smart Clean --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CleanCategory {
    /// Aman: dibuat ulang otomatis oleh aplikasi/sistem.
    SafeToClear,
    /// Keputusan pengguna: mungkin masih dibutuhkan.
    YourCall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Stabil antar-scan (untuk seleksi).
    pub id: String,
    pub category: CleanCategory,
    pub title: String,
    /// Wajib: alasan yang ditampilkan ke pengguna.
    pub reason: String,
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
    /// Lokasi dilindungi macOS; isi tidak terbaca tanpa Full Disk Access.
    pub needs_full_disk_access: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(
        name: &str,
        kind: FileKind,
        last_used_days_ago: Option<u64>,
        now: SystemTime,
    ) -> DownloadFile {
        DownloadFile {
            path: PathBuf::from("/D").join(name),
            kind,
            size: 10,
            last_used: last_used_days_ago.map(|d| now - Duration::from_secs(d * 86_400)),
        }
    }

    #[test]
    fn plans_categories_and_flags() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(400 * 86_400);
        let files = vec![
            file("photo.jpg", FileKind::Image, Some(1), now),
            file("setup.dmg", FileKind::DiskImage, Some(200), now),
            file("tool.pkg", FileKind::Installer, None, now),
            file("report.pdf", FileKind::Pdf, None, now),
            file("report (1).pdf", FileKind::Pdf, None, now),
            file("movie.mp4.crdownload", FileKind::Other, None, now),
            file(".DS_Store", FileKind::Other, None, now),
        ];
        let dupes = vec![vec![
            PathBuf::from("/D/report.pdf"),
            PathBuf::from("/D/report (1).pdf"),
        ]];
        let plan = plan_downloads(Path::new("/D"), files, &dupes, now);
        let get = |n: &str| plan.iter().find(|p| p.path.ends_with(n)).unwrap();

        assert_eq!(
            plan.len(),
            5,
            "partial downloads and hidden files are skipped"
        );
        assert_eq!(get("photo.jpg").dest_dir, PathBuf::from("/D/Images"));
        assert!(get("photo.jpg").flags.is_empty());
        assert_eq!(
            get("setup.dmg").flags,
            vec![DownloadFlag::Installer, DownloadFlag::Unused { days: 200 }]
        );
        assert_eq!(get("tool.pkg").category, DownloadCategory::Installers);
        assert!(
            get("report.pdf").flags.is_empty(),
            "the original is not flagged"
        );
        assert_eq!(
            get("report (1).pdf").flags,
            vec![DownloadFlag::Duplicate {
                of: "/D/report.pdf".into()
            }]
        );
        assert!(plan.iter().all(|p| p.selected));
        assert!(get("setup.dmg").flags[1].describe().contains("200 days"));
    }
}
