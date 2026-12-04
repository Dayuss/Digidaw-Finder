//! Ikon garis Digidaw Finder (digambar khusus untuk Digidaw Finder, grid 24px, garis 1,6px) dan sumber aset GPUI.
//!
//! Ikon dirender sebagai mask dan diwarnai dengan `text_color`, jadi warna tetap lewat token tema.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, SharedString, Svg, prelude::*, px, svg};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    App,
    Archive,
    ArrowDown,
    ArrowUp,
    Rename,
    Compare,
    Swap,
    ArrowRight,
    ArrowLeft,
    Bookmark,
    Box,
    Broadcast,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Chip,
    Clock,
    Cloud,
    Code,
    Disk,
    Download,
    Drive,
    Eject,
    External,
    Eye,
    EyeOff,
    File,
    FileCode,
    FileText,
    Film,
    Folder,
    FolderPlus,
    Gauge,
    GitBranch,
    Grip,
    Home,
    Image,
    Inbox,
    Info,
    Layers,
    LayoutCols2,
    LayoutCols3,
    LayoutGrid4,
    LayoutRows2,
    LayoutSingle,
    LinkBroken,
    Music,
    Nodes,
    Package,
    Pdf,
    Phone,
    Pin,
    Plus,
    Refresh,
    Search,
    Sheet,
    Slides,
    Terminal,
    Trash,
    ViewColumns,
    ViewGallery,
    ViewIcons,
    ViewList,
    Warning,
    X,
}

impl Icon {
    pub fn path(self) -> &'static str {
        match self {
            Icon::App => "icons/app.svg",
            Icon::Archive => "icons/archive.svg",
            Icon::ArrowDown => "icons/arrow-down.svg",
            Icon::ArrowUp => "icons/arrow-up.svg",
            Icon::Rename => "icons/rename.svg",
            Icon::Compare => "icons/compare.svg",
            Icon::Swap => "icons/swap.svg",
            Icon::ArrowRight => "icons/arrow-right.svg",
            Icon::ArrowLeft => "icons/arrow-left.svg",
            Icon::Bookmark => "icons/bookmark.svg",
            Icon::Box => "icons/box.svg",
            Icon::Broadcast => "icons/broadcast.svg",
            Icon::Check => "icons/check.svg",
            Icon::ChevronDown => "icons/chevron-down.svg",
            Icon::ChevronLeft => "icons/chevron-left.svg",
            Icon::ChevronRight => "icons/chevron-right.svg",
            Icon::Chip => "icons/chip.svg",
            Icon::Clock => "icons/clock.svg",
            Icon::Cloud => "icons/cloud.svg",
            Icon::Code => "icons/code.svg",
            Icon::Disk => "icons/disk.svg",
            Icon::Download => "icons/download.svg",
            Icon::Drive => "icons/drive.svg",
            Icon::Eject => "icons/eject.svg",
            Icon::External => "icons/external.svg",
            Icon::Eye => "icons/eye.svg",
            Icon::EyeOff => "icons/eye-off.svg",
            Icon::File => "icons/file.svg",
            Icon::FileCode => "icons/file-code.svg",
            Icon::FileText => "icons/file-text.svg",
            Icon::Film => "icons/film.svg",
            Icon::Folder => "icons/folder.svg",
            Icon::FolderPlus => "icons/folder-plus.svg",
            Icon::Gauge => "icons/gauge.svg",
            Icon::GitBranch => "icons/git-branch.svg",
            Icon::Grip => "icons/grip.svg",
            Icon::Home => "icons/home.svg",
            Icon::Image => "icons/image.svg",
            Icon::Inbox => "icons/inbox.svg",
            Icon::Info => "icons/info.svg",
            Icon::Layers => "icons/layers.svg",
            Icon::LayoutCols2 => "icons/layout-cols2.svg",
            Icon::LayoutCols3 => "icons/layout-cols3.svg",
            Icon::LayoutGrid4 => "icons/layout-grid4.svg",
            Icon::LayoutRows2 => "icons/layout-rows2.svg",
            Icon::LayoutSingle => "icons/layout-single.svg",
            Icon::LinkBroken => "icons/link-broken.svg",
            Icon::Music => "icons/music.svg",
            Icon::Nodes => "icons/nodes.svg",
            Icon::Package => "icons/package.svg",
            Icon::Pdf => "icons/pdf.svg",
            Icon::Phone => "icons/phone.svg",
            Icon::Pin => "icons/pin.svg",
            Icon::Plus => "icons/plus.svg",
            Icon::Refresh => "icons/refresh.svg",
            Icon::Search => "icons/search.svg",
            Icon::Sheet => "icons/sheet.svg",
            Icon::Slides => "icons/slides.svg",
            Icon::Terminal => "icons/terminal.svg",
            Icon::Trash => "icons/trash.svg",
            Icon::ViewColumns => "icons/view-columns.svg",
            Icon::ViewGallery => "icons/view-gallery.svg",
            Icon::ViewIcons => "icons/view-icons.svg",
            Icon::ViewList => "icons/view-list.svg",
            Icon::Warning => "icons/warning.svg",
            Icon::X => "icons/x.svg",
        }
    }
}

/// Ikon berukuran `size` px dengan warna `color`.
pub fn icon(icon: Icon, size: f32, color: Hsla) -> Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// Aset yang disematkan ke binary.
pub struct Assets;

fn embedded(path: &str) -> Option<&'static [u8]> {
    Some(match path {
        "icons/app.svg" => include_bytes!("../assets/icons/app.svg"),
        "icons/archive.svg" => include_bytes!("../assets/icons/archive.svg"),
        "icons/arrow-down.svg" => include_bytes!("../assets/icons/arrow-down.svg"),
        "icons/arrow-up.svg" => include_bytes!("../assets/icons/arrow-up.svg"),
        "icons/rename.svg" => include_bytes!("../assets/icons/rename.svg"),
        "icons/compare.svg" => include_bytes!("../assets/icons/compare.svg"),
        "icons/swap.svg" => include_bytes!("../assets/icons/swap.svg"),
        "icons/arrow-right.svg" => include_bytes!("../assets/icons/arrow-right.svg"),
        "icons/arrow-left.svg" => include_bytes!("../assets/icons/arrow-left.svg"),
        "icons/bookmark.svg" => include_bytes!("../assets/icons/bookmark.svg"),
        "icons/box.svg" => include_bytes!("../assets/icons/box.svg"),
        "icons/broadcast.svg" => include_bytes!("../assets/icons/broadcast.svg"),
        "icons/check.svg" => include_bytes!("../assets/icons/check.svg"),
        "icons/chevron-down.svg" => include_bytes!("../assets/icons/chevron-down.svg"),
        "icons/chevron-left.svg" => include_bytes!("../assets/icons/chevron-left.svg"),
        "icons/chevron-right.svg" => include_bytes!("../assets/icons/chevron-right.svg"),
        "icons/chip.svg" => include_bytes!("../assets/icons/chip.svg"),
        "icons/clock.svg" => include_bytes!("../assets/icons/clock.svg"),
        "icons/cloud.svg" => include_bytes!("../assets/icons/cloud.svg"),
        "icons/code.svg" => include_bytes!("../assets/icons/code.svg"),
        "icons/disk.svg" => include_bytes!("../assets/icons/disk.svg"),
        "icons/download.svg" => include_bytes!("../assets/icons/download.svg"),
        "icons/drive.svg" => include_bytes!("../assets/icons/drive.svg"),
        "icons/eject.svg" => include_bytes!("../assets/icons/eject.svg"),
        "icons/external.svg" => include_bytes!("../assets/icons/external.svg"),
        "icons/eye.svg" => include_bytes!("../assets/icons/eye.svg"),
        "icons/eye-off.svg" => include_bytes!("../assets/icons/eye-off.svg"),
        "icons/file.svg" => include_bytes!("../assets/icons/file.svg"),
        "icons/file-code.svg" => include_bytes!("../assets/icons/file-code.svg"),
        "icons/file-text.svg" => include_bytes!("../assets/icons/file-text.svg"),
        "icons/film.svg" => include_bytes!("../assets/icons/film.svg"),
        "icons/folder.svg" => include_bytes!("../assets/icons/folder.svg"),
        "icons/folder-plus.svg" => include_bytes!("../assets/icons/folder-plus.svg"),
        "icons/gauge.svg" => include_bytes!("../assets/icons/gauge.svg"),
        "icons/git-branch.svg" => include_bytes!("../assets/icons/git-branch.svg"),
        "icons/grip.svg" => include_bytes!("../assets/icons/grip.svg"),
        "icons/home.svg" => include_bytes!("../assets/icons/home.svg"),
        "icons/image.svg" => include_bytes!("../assets/icons/image.svg"),
        "icons/inbox.svg" => include_bytes!("../assets/icons/inbox.svg"),
        "icons/info.svg" => include_bytes!("../assets/icons/info.svg"),
        "icons/layers.svg" => include_bytes!("../assets/icons/layers.svg"),
        "icons/layout-cols2.svg" => include_bytes!("../assets/icons/layout-cols2.svg"),
        "icons/layout-cols3.svg" => include_bytes!("../assets/icons/layout-cols3.svg"),
        "icons/layout-grid4.svg" => include_bytes!("../assets/icons/layout-grid4.svg"),
        "icons/layout-rows2.svg" => include_bytes!("../assets/icons/layout-rows2.svg"),
        "icons/layout-single.svg" => include_bytes!("../assets/icons/layout-single.svg"),
        "icons/link-broken.svg" => include_bytes!("../assets/icons/link-broken.svg"),
        "icons/music.svg" => include_bytes!("../assets/icons/music.svg"),
        "icons/nodes.svg" => include_bytes!("../assets/icons/nodes.svg"),
        "icons/package.svg" => include_bytes!("../assets/icons/package.svg"),
        "icons/pdf.svg" => include_bytes!("../assets/icons/pdf.svg"),
        "icons/phone.svg" => include_bytes!("../assets/icons/phone.svg"),
        "icons/pin.svg" => include_bytes!("../assets/icons/pin.svg"),
        "icons/plus.svg" => include_bytes!("../assets/icons/plus.svg"),
        "icons/refresh.svg" => include_bytes!("../assets/icons/refresh.svg"),
        "icons/search.svg" => include_bytes!("../assets/icons/search.svg"),
        "icons/sheet.svg" => include_bytes!("../assets/icons/sheet.svg"),
        "icons/slides.svg" => include_bytes!("../assets/icons/slides.svg"),
        "icons/terminal.svg" => include_bytes!("../assets/icons/terminal.svg"),
        "icons/trash.svg" => include_bytes!("../assets/icons/trash.svg"),
        "icons/view-columns.svg" => include_bytes!("../assets/icons/view-columns.svg"),
        "icons/view-gallery.svg" => include_bytes!("../assets/icons/view-gallery.svg"),
        "icons/view-icons.svg" => include_bytes!("../assets/icons/view-icons.svg"),
        "icons/view-list.svg" => include_bytes!("../assets/icons/view-list.svg"),
        "icons/warning.svg" => include_bytes!("../assets/icons/warning.svg"),
        "icons/x.svg" => include_bytes!("../assets/icons/x.svg"),
        _ => return None,
    })
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(embedded(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ALL
            .iter()
            .map(|i| i.path())
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

pub const ALL: &[Icon] = &[
    Icon::App,
    Icon::Archive,
    Icon::ArrowDown,
    Icon::ArrowUp,
    Icon::Rename,
    Icon::Compare,
    Icon::Swap,
    Icon::ArrowRight,
    Icon::ArrowLeft,
    Icon::Bookmark,
    Icon::Box,
    Icon::Broadcast,
    Icon::Check,
    Icon::ChevronDown,
    Icon::ChevronLeft,
    Icon::ChevronRight,
    Icon::Chip,
    Icon::Clock,
    Icon::Cloud,
    Icon::Code,
    Icon::Disk,
    Icon::Download,
    Icon::Drive,
    Icon::Eject,
    Icon::External,
    Icon::Eye,
    Icon::EyeOff,
    Icon::File,
    Icon::FileCode,
    Icon::FileText,
    Icon::Film,
    Icon::Folder,
    Icon::FolderPlus,
    Icon::Gauge,
    Icon::GitBranch,
    Icon::Grip,
    Icon::Home,
    Icon::Image,
    Icon::Inbox,
    Icon::Info,
    Icon::Layers,
    Icon::LayoutCols2,
    Icon::LayoutCols3,
    Icon::LayoutGrid4,
    Icon::LayoutRows2,
    Icon::LayoutSingle,
    Icon::LinkBroken,
    Icon::Music,
    Icon::Nodes,
    Icon::Package,
    Icon::Pdf,
    Icon::Phone,
    Icon::Pin,
    Icon::Plus,
    Icon::Refresh,
    Icon::Search,
    Icon::Sheet,
    Icon::Slides,
    Icon::Terminal,
    Icon::Trash,
    Icon::ViewColumns,
    Icon::ViewGallery,
    Icon::ViewIcons,
    Icon::ViewList,
    Icon::Warning,
    Icon::X,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_embedded_and_valid_svg() {
        for i in ALL {
            let bytes = embedded(i.path()).unwrap_or_else(|| panic!("{:?} missing", i));
            let text = std::str::from_utf8(bytes).unwrap();
            assert!(
                text.starts_with("<svg") && text.trim_end().ends_with("</svg>"),
                "{:?}",
                i
            );
        }
        assert!(Assets.list("icons/").unwrap().len() == ALL.len());
    }
}
