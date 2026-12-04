//! Lepas (unmount + eject) volume lewat `NSWorkspace`, seperti tombol eject di Finder.

use std::path::Path;

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

/// Lepas volume di `path` (mis. `/Volumes/Rustman`). Bisa memakan waktu beberapa detik;
/// panggil dari thread latar. Pesan error dari macOS diteruskan apa adanya (mis. volume
/// sedang dipakai aplikasi lain).
pub fn eject_volume(path: &Path) -> Result<(), String> {
    if !path.starts_with("/Volumes") || path == Path::new("/Volumes") {
        return Err("only volumes in /Volumes can be ejected".into());
    }
    let url =
        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&path.to_string_lossy()), true);
    NSWorkspace::sharedWorkspace()
        .unmountAndEjectDeviceAtURL_error(&url)
        .map_err(|e| friendly_error(e.code(), &e.localizedDescription().to_string()))
}

/// Pesan yang bisa ditindaklanjuti untuk kode OSStatus yang umum.
fn friendly_error(code: isize, fallback: &str) -> String {
    match code {
        // fBsyErr: ada file/folder di volume yang sedang dibuka.
        -47 => "it is in use. Quit the apps or close the files using it, then try again.".into(),
        // permErr / wrPermErr / afpAccessDenied.
        -54 | -61 | -5000 => "you don't have permission to eject it.".into(),
        _ => fallback.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_paths_outside_volumes() {
        assert!(eject_volume(Path::new("/")).is_err());
        assert!(eject_volume(Path::new("/Users")).is_err());
        assert!(eject_volume(Path::new("/Volumes")).is_err());
    }

    #[test]
    fn busy_volume_message_is_actionable() {
        assert!(friendly_error(-47, "OSStatus error -47").contains("in use"));
        assert_eq!(friendly_error(-1, "raw"), "raw");
    }
}

#[cfg(test)]
mod live {
    /// Melepas volume yang disebut `DIGIDAW_FINDER_EJECT` (mis. disk image uji):
    /// `DIGIDAW_FINDER_EJECT=/Volumes/DigidawFinderTest cargo test -p digidaw-finder-platform live_eject -- --ignored`
    #[test]
    #[ignore]
    fn live_eject() {
        let Some(path) = std::env::var_os("DIGIDAW_FINDER_EJECT") else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        super::eject_volume(&path).unwrap();
        assert!(!path.exists(), "volume is gone after eject");
    }
}
