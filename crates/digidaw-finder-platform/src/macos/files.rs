//! "Open With" dan tag Finder.

use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL, NSURLTagNamesKey};

/// Daftar aplikasi ditampilkan sendiri (bukan dialog sistem).
pub const SUPPORTS_APP_LIST: bool = true;
pub const SUPPORTS_TAGS: bool = true;
/// Trash pengguna berupa folder biasa (`~/.Trash`) yang bisa dibuka di panel.
pub const SUPPORTS_TRASH_FOLDER: bool = true;

/// Aplikasi yang bisa membuka `path`; yang bawaan di urutan pertama.
pub fn apps_for(path: &Path) -> Vec<PathBuf> {
    let Some(url) = NSURL::from_file_path(path) else {
        return Vec::new();
    };
    let apps = NSWorkspace::sharedWorkspace().URLsForApplicationsToOpenURL(&url);
    apps.iter().filter_map(|u| u.to_file_path()).collect()
}

/// Perintah (program, argumen) untuk membuka `path` dengan `app`.
pub fn open_with_command(app: Option<&Path>, path: &Path) -> (PathBuf, Vec<String>) {
    let mut args = Vec::new();
    if let Some(app) = app {
        args.push("-a".to_string());
        args.push(app.to_string_lossy().into_owned());
    }
    args.push(path.to_string_lossy().into_owned());
    (PathBuf::from("/usr/bin/open"), args)
}

/// Ikon aplikasi sebagai PNG ±64 px. Boleh dipanggil dari thread latar.
pub fn app_icon(app: &Path) -> Option<Vec<u8>> {
    let path = NSString::from_str(&app.to_string_lossy());
    let tiff = NSWorkspace::sharedWorkspace()
        .iconForFile(&path)
        .TIFFRepresentation()?;
    // Ikon berisi banyak ukuran; ambil yang terkecil yang masih tajam di Retina.
    let rep = NSBitmapImageRep::imageRepsWithData(&tiff)
        .iter()
        .filter_map(|r| r.downcast::<NSBitmapImageRep>().ok())
        .min_by_key(|r| {
            let width = r.pixelsWide();
            (width < 64, width.abs_diff(64))
        })?;
    let props = NSDictionary::new();
    // SAFETY: kamus properti kosong bertipe benar untuk representationUsingType.
    let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) };
    png.map(|d| d.to_vec())
}

pub fn read_tags(path: &Path) -> Vec<String> {
    let Some(url) = NSURL::from_file_path(path) else {
        return Vec::new();
    };
    let mut value: Option<Retained<AnyObject>> = None;
    // SAFETY: konstanta Foundation; nilai untuk NSURLTagNamesKey adalah NSArray<NSString>.
    let read = unsafe { url.getResourceValue_forKey_error(&mut value, NSURLTagNamesKey) };
    let Some(list) = read
        .ok()
        .and(value)
        .and_then(|v| v.downcast::<NSArray>().ok())
    else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|v| v.downcast::<NSString>().ok())
        .map(|s| s.to_string())
        .collect()
}

pub fn write_tags(path: &Path, tags: &[String]) -> Result<(), String> {
    let url = NSURL::from_file_path(path).ok_or("invalid path")?;
    let strings: Vec<_> = tags.iter().map(|t| NSString::from_str(t)).collect();
    let array = NSArray::from_retained_slice(&strings);
    // SAFETY: NSURLTagNamesKey menerima NSArray<NSString>.
    unsafe { url.setResourceValue_forKey_error(Some(&array), NSURLTagNamesKey) }
        .map_err(|e| e.localizedDescription().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_is_a_small_png() {
        let png = app_icon(Path::new("/System/Applications/TextEdit.app")).expect("ikon");
        assert!(png.starts_with(b"\x89PNG") && png.len() < 64 * 1024);
    }

    #[test]
    fn tags_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(read_tags(&file).is_empty());
        write_tags(&file, &["Red".into()]).unwrap();
        assert_eq!(read_tags(&file), ["Red"]);
        write_tags(&file, &[]).unwrap();
        assert!(read_tags(&file).is_empty());
    }
}
