//! Format tampilan: ukuran, tanggal, ikon jenis file.

use std::time::SystemTime;

use chrono::{DateTime, Local};
use fileos_core::{FileKind, FsNode};

use crate::icons::Icon;

/// Ukuran dengan satuan desimal (1 KB = 1000 B), seperti Finder.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for u in UNITS {
        if value < 1000.0 {
            break;
        }
        value /= 1000.0;
        unit = u;
    }
    if value < 10.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

pub fn node_size(node: &FsNode) -> String {
    if node.is_dir {
        "--".into()
    } else {
        size(node.size)
    }
}

pub fn date(time: Option<SystemTime>) -> String {
    let Some(t) = time else {
        return "--".into();
    };
    let t: DateTime<Local> = t.into();
    let now = Local::now();
    if t.date_naive() == now.date_naive() {
        format!("Today, {}", t.format("%H:%M"))
    } else if Some(t.date_naive()) == now.date_naive().pred_opt() {
        format!("Yesterday, {}", t.format("%H:%M"))
    } else {
        t.format("%-d %b %Y, %H:%M").to_string()
    }
}

/// Ikon per jenis file.
pub fn kind_icon(kind: FileKind) -> Icon {
    match kind {
        FileKind::Folder => Icon::Folder,
        FileKind::Application => Icon::App,
        FileKind::Image => Icon::Image,
        FileKind::Video => Icon::Film,
        FileKind::Audio => Icon::Music,
        FileKind::Pdf => Icon::Pdf,
        FileKind::Document | FileKind::Other => Icon::File,
        FileKind::Spreadsheet => Icon::Sheet,
        FileKind::Presentation => Icon::Slides,
        FileKind::Text => Icon::FileText,
        FileKind::Code => Icon::FileCode,
        FileKind::Archive => Icon::Archive,
        FileKind::DiskImage => Icon::Disk,
        FileKind::Installer => Icon::Package,
        FileKind::BrokenLink => Icon::LinkBroken,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size(0), "0 bytes");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(1000), "1.0 KB");
        assert_eq!(size(1_534), "1.5 KB");
        assert_eq!(size(12_345_678), "12 MB");
        assert_eq!(size(3_200_000_000), "3.2 GB");
    }

    #[test]
    fn missing_date() {
        assert_eq!(date(None), "--");
        assert!(date(Some(SystemTime::now())).starts_with("Today"));
    }
}
