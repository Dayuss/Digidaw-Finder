use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::error::{IoContext, Result};

/// Jenis file kasar untuk kolom "Kind", sort, dan ikon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FileKind {
    Folder,
    Application,
    Image,
    Video,
    Audio,
    Pdf,
    Document,
    Spreadsheet,
    Presentation,
    Text,
    Code,
    Archive,
    DiskImage,
    Installer,
    /// Symlink yang targetnya tidak bisa dibaca.
    BrokenLink,
    Other,
}

impl FileKind {
    /// Tebak jenis file dari ekstensi (tanpa titik, case-insensitive).
    pub fn from_extension(ext: &str) -> Self {
        let ext = ext.to_ascii_lowercase();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp"
            | "svg" | "ico" | "icns" | "raw" | "cr2" | "nef" | "dng" | "psd" => Self::Image,
            "mp4" | "mov" | "m4v" | "mkv" | "avi" | "webm" | "wmv" | "flv" => Self::Video,
            "mp3" | "m4a" | "aac" | "wav" | "flac" | "aiff" | "aif" | "ogg" | "opus" => Self::Audio,
            "pdf" => Self::Pdf,
            "doc" | "docx" | "pages" | "rtf" | "odt" | "epub" => Self::Document,
            "xls" | "xlsx" | "numbers" | "csv" | "tsv" | "ods" => Self::Spreadsheet,
            "ppt" | "pptx" | "key" | "odp" => Self::Presentation,
            "txt" | "md" | "markdown" | "log" | "rst" | "org" => Self::Text,
            "rs" | "toml" | "json" | "yaml" | "yml" | "xml" | "html" | "htm" | "css" | "scss"
            | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "py" | "rb" | "go" | "java" | "kt"
            | "swift" | "c" | "h" | "cc" | "cpp" | "hpp" | "m" | "mm" | "sh" | "zsh" | "bash"
            | "fish" | "sql" | "lua" | "php" | "cs" | "zig" | "ex" | "exs" | "lock" => Self::Code,
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" => Self::Archive,
            "dmg" | "iso" | "img" | "sparseimage" | "sparsebundle" => Self::DiskImage,
            "pkg" | "mpkg" => Self::Installer,
            "app" => Self::Application,
            _ => Self::Other,
        }
    }

    /// Label untuk kolom "Kind".
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Application => "Application",
            Self::Image => "Image",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Pdf => "PDF Document",
            Self::Document => "Document",
            Self::Spreadsheet => "Spreadsheet",
            Self::Presentation => "Presentation",
            Self::Text => "Text",
            Self::Code => "Source Code",
            Self::Archive => "Archive",
            Self::DiskImage => "Disk Image",
            Self::Installer => "Installer Package",
            Self::BrokenLink => "Broken Alias",
            Self::Other => "Document",
        }
    }
}

/// Status file iCloud Drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CloudStatus {
    #[default]
    Local,
    /// Ada di iCloud tetapi isinya belum diunduh (file "dataless" atau placeholder `.icloud`).
    NotDownloaded,
}

/// `SF_DATALESS` dari `<sys/stat.h>` (belum ada di crate `libc` 0.2.191).
const SF_DATALESS: u32 = 0x4000_0000;

/// Bit hidden OS (UF_HIDDEN di macOS); tidak ada padanan bit di Windows — hidden di sana
/// ditentukan atribut file, yang Fase 0 belum dibaca.
#[cfg(target_os = "macos")]
#[inline]
fn os_hidden(meta: &Metadata) -> bool {
    flags(meta) & libc::UF_HIDDEN != 0
}

#[cfg(not(target_os = "macos"))]
#[inline]
fn os_hidden(_meta: &Metadata) -> bool {
    false
}

/// Satu entri sistem file seperti yang ditampilkan di daftar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsNode {
    pub path: PathBuf,
    pub name: String,
    /// Ukuran dalam byte. Untuk folder bernilai 0 (dihitung terpisah oleh `digidaw-finder-index`).
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub kind: FileKind,
    /// True jika entri (atau target symlink-nya) adalah direktori.
    pub is_dir: bool,
    pub is_symlink: bool,
    pub hidden: bool,
    pub cloud: CloudStatus,
}

impl FsNode {
    /// Baca entri dari disk tanpa mengikuti symlink untuk entri itu sendiri.
    pub fn from_path(path: &Path) -> Result<Self> {
        let meta = path.symlink_metadata().ctx("read metadata", path)?;
        let target = if meta.file_type().is_symlink() {
            std::fs::metadata(path).ok()
        } else {
            None
        };
        Ok(Self::from_metadata(
            path.to_path_buf(),
            &meta,
            target.as_ref(),
        ))
    }

    /// Bangun node dari metadata. `target` adalah metadata target jika `meta` adalah symlink.
    pub fn from_metadata(path: PathBuf, meta: &Metadata, target: Option<&Metadata>) -> Self {
        let raw_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        // Placeholder iCloud lama: ".Laporan.pdf.icloud" mewakili "Laporan.pdf".
        let placeholder = legacy_icloud_name(&raw_name);
        let name = placeholder.clone().unwrap_or(raw_name);
        let is_symlink = meta.file_type().is_symlink();
        let effective = if is_symlink { target } else { Some(meta) };
        let is_dir = effective.is_some_and(Metadata::is_dir);
        let cloud = if placeholder.is_some() || flags(meta) & SF_DATALESS != 0 {
            CloudStatus::NotDownloaded
        } else {
            CloudStatus::Local
        };
        let ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().into_owned());

        let kind = match effective {
            None => FileKind::BrokenLink,
            Some(_) if is_dir => match ext.as_deref() {
                Some(e) if e.eq_ignore_ascii_case("app") => FileKind::Application,
                _ => FileKind::Folder,
            },
            Some(_) => ext
                .as_deref()
                .map_or(FileKind::Other, FileKind::from_extension),
        };

        let size = match effective {
            Some(_) if placeholder.is_some() => 0,
            Some(m) if !is_dir => m.len(),
            _ => 0,
        };

        Self {
            hidden: name.starts_with('.') || os_hidden(meta),
            cloud,
            modified: meta.modified().ok(),
            path,
            name,
            size,
            kind,
            is_dir,
            is_symlink,
        }
    }

    /// Folder yang bisa dimasuki (bundle `.app` dibuka, bukan dimasuki).
    pub fn is_navigable(&self) -> bool {
        self.is_dir && self.kind != FileKind::Application
    }
}

fn legacy_icloud_name(name: &str) -> Option<String> {
    let inner = name.strip_prefix('.')?.strip_suffix(".icloud")?;
    (!inner.is_empty()).then(|| inner.to_string())
}

#[cfg(target_os = "macos")]
fn flags(meta: &Metadata) -> u32 {
    use std::os::macos::fs::MetadataExt;
    meta.st_flags()
}

#[cfg(not(target_os = "macos"))]
fn flags(_meta: &Metadata) -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Buat symlink di temp yang mendukungnya; test dilewati (bukan gagal) jika tidak.
    #[allow(unused)]
    fn symlink(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        {
            if std::os::unix::fs::symlink(target, link).is_err() {
                eprintln!("skipped: cannot create symlink");
                return false;
            }
            true
        }
        #[cfg(windows)]
        {
            let ok = if target.is_dir() {
                std::os::windows::fs::symlink_dir(target, link)
            } else {
                std::os::windows::fs::symlink_file(target, link)
            };
            if ok.is_err() {
                eprintln!("skipped: cannot create symlink (need Developer Mode)");
                return false;
            }
            true
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (target, link);
            false
        }
    }

    #[test]
    fn kind_from_extension_is_case_insensitive() {
        assert_eq!(FileKind::from_extension("PNG"), FileKind::Image);
        assert_eq!(FileKind::from_extension("dmg"), FileKind::DiskImage);
        assert_eq!(FileKind::from_extension("pkg"), FileKind::Installer);
        assert_eq!(FileKind::from_extension("weird"), FileKind::Other);
    }

    #[test]
    fn node_from_file_and_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("notes.md");
        fs::write(&file, b"hello").unwrap();
        let dir = tmp.path().join("Folder.v2");
        fs::create_dir(&dir).unwrap();
        let app = tmp.path().join("Tool.app");
        fs::create_dir(&app).unwrap();

        let n = FsNode::from_path(&file).unwrap();
        assert_eq!(n.name, "notes.md");
        assert_eq!(n.size, 5);
        assert_eq!(n.kind, FileKind::Text);
        assert!(!n.is_dir && !n.hidden && !n.is_symlink);
        assert!(n.modified.is_some());

        let d = FsNode::from_path(&dir).unwrap();
        assert!(d.is_dir && d.is_navigable());
        assert_eq!((d.kind, d.size), (FileKind::Folder, 0));

        let a = FsNode::from_path(&app).unwrap();
        assert_eq!(a.kind, FileKind::Application);
        assert!(!a.is_navigable());
    }

    #[test]
    fn legacy_icloud_placeholder_shows_real_name() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join(".Report.pdf.icloud");
        fs::write(&p, b"plist placeholder").unwrap();
        let n = FsNode::from_path(&p).unwrap();
        assert_eq!(n.name, "Report.pdf");
        assert_eq!(n.kind, FileKind::Pdf);
        assert_eq!(n.cloud, CloudStatus::NotDownloaded);
        assert!(!n.hidden);
        assert_eq!(n.size, 0);
        assert_eq!(legacy_icloud_name(".icloud"), None);
        assert_eq!(legacy_icloud_name(".x.icloud").as_deref(), Some("x"));
    }

    #[test]
    fn node_hidden_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let hidden = tmp.path().join(".secret");
        fs::write(&hidden, b"").unwrap();
        assert!(FsNode::from_path(&hidden).unwrap().hidden);

        let target = tmp.path().join("dir");
        fs::create_dir(&target).unwrap();
        let link = tmp.path().join("link");
        if !symlink(&target, &link) {
            return; // butuh privilege symlink; kasus dasar sudah dicek di atas
        }
        let l = FsNode::from_path(&link).unwrap();
        assert!(l.is_symlink && l.is_dir);

        let broken = tmp.path().join("broken");
        symlink(&tmp.path().join("missing"), &broken);
        let b = FsNode::from_path(&broken).unwrap();
        assert!(b.is_symlink && !b.is_dir);
        assert_eq!(b.kind, FileKind::BrokenLink);
    }
}
