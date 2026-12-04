//! Pengumpul data Smart Downloads & aturan Smart Clean.
//!
//! Setiap saran punya kategori dan alasan. Lokasi yang dilindungi TCC tanpa Full Disk Access
//! dilaporkan dengan `paths` kosong (tidak bisa dipilih) agar pengguna tahu apa yang terlewat.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use digidaw_finder_core::{CleanCategory, DownloadFile, FileKind, FsNode, Suggestion, UNUSED_DAYS};
use ignore::WalkBuilder;
use rayon::prelude::*;

use crate::cancel::CancelToken;
use crate::dupes::find_duplicates;
use crate::folders::folder_size;

/// Sumber "terakhir dibuka" (Spotlight di produksi; palsu di test).
pub type LastUsed<'a> = &'a (dyn Fn(&Path) -> Option<SystemTime> + Sync);

#[derive(Debug, Clone, Copy)]
pub struct CleanThresholds {
    pub min_cache: u64,
    pub large_file: u64,
    pub max_large_files: usize,
}

impl Default for CleanThresholds {
    fn default() -> Self {
        Self {
            min_cache: 20 * 1_000_000,
            large_file: 1_000_000_000,
            max_large_files: 10,
        }
    }
}

/// Waktu akses terakhir via `metadata.accessed()` (portabel; atime bisa dimatikan di
/// sebagian sistem — pemanggil sudah punya fallback `last_used`).
fn atime(meta: &std::fs::Metadata) -> Option<SystemTime> {
    meta.accessed().ok()
}

/// File di level teratas `dir` (bukan folder) beserta kelompok duplikatnya.
pub fn collect_downloads(
    dir: &Path,
    last_used: LastUsed<'_>,
    cancel: &CancelToken,
) -> Option<(Vec<DownloadFile>, Vec<Vec<PathBuf>>)> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    let files: Vec<DownloadFile> = entries
        .par_iter()
        .filter_map(|p| {
            let meta = p.symlink_metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let node = FsNode::from_path(p).ok()?;
            Some(DownloadFile {
                path: p.clone(),
                kind: node.kind,
                size: meta.len(),
                last_used: last_used(p).or_else(|| atime(&meta)),
            })
        })
        .collect();
    if cancel.is_cancelled() {
        return None;
    }
    let paths: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    let dupes = find_duplicates(&paths, cancel)?
        .into_iter()
        .map(|g| g.paths)
        .collect();
    Some((files, dupes))
}

fn children(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn size_of(path: &Path, cancel: &CancelToken) -> u64 {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => folder_size(path, cancel).map_or(0, |s| s.bytes),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn total(paths: &[PathBuf], cancel: &CancelToken) -> u64 {
    paths.par_iter().map(|p| size_of(p, cancel)).sum()
}

/// Lokasi dilindungi: tanpa Full Disk Access, laporkan sebagai saran yang tidak bisa dipilih.
fn protected(
    id: &str,
    title: &str,
    reason: &str,
    dir: &Path,
    has_fda: bool,
    cancel: &CancelToken,
) -> Option<Suggestion> {
    if dir.symlink_metadata().is_err() {
        return None;
    }
    let (paths, bytes) = if has_fda {
        let kids = children(dir);
        let bytes = total(&kids, cancel);
        if bytes == 0 {
            return None;
        }
        (kids, bytes)
    } else {
        (Vec::new(), 0)
    };
    Some(Suggestion {
        id: id.into(),
        category: CleanCategory::YourCall,
        title: title.into(),
        reason: reason.into(),
        paths,
        bytes,
        needs_full_disk_access: true,
    })
}

/// Evaluasi semua aturan untuk `home`. Memblokir (bisa beberapa detik); panggil di pool.
pub fn evaluate_clean(
    home: &Path,
    now: SystemTime,
    has_fda: bool,
    last_used: LastUsed<'_>,
    limits: CleanThresholds,
    cancel: &CancelToken,
) -> Vec<Suggestion> {
    let mut out = Vec::new();
    let lib = home.join("Library");

    // --- Safe to clear --------------------------------------------------------------------
    let mut caches: Vec<(PathBuf, u64)> = children(&lib.join("Caches"))
        .into_par_iter()
        // Cache milik macOS dikelola sistem; sebagian juga dilindungi.
        .filter(|p| !name(p).starts_with("com.apple.") && p.is_dir())
        .map(|p| {
            let b = size_of(&p, cancel);
            (p, b)
        })
        .filter(|(_, b)| *b >= limits.min_cache)
        .collect();
    caches.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
    for (path, bytes) in caches {
        out.push(Suggestion {
            id: format!("cache:{}", name(&path)),
            category: CleanCategory::SafeToClear,
            title: format!("Cache: {}", name(&path)),
            reason: "Apps rebuild their caches automatically when they need them.".into(),
            paths: vec![path],
            bytes,
            needs_full_disk_access: false,
        });
    }

    for (id, title, dir, reason) in [
        (
            "logs",
            "Log files",
            lib.join("Logs"),
            "Logs are only used for troubleshooting; apps start new ones as needed.",
        ),
        (
            "xcode-derived-data",
            "Xcode build data (DerivedData)",
            lib.join("Developer/Xcode/DerivedData"),
            "Xcode recreates these build products the next time you build.",
        ),
    ] {
        let kids = children(&dir);
        let bytes = total(&kids, cancel);
        if bytes >= 1_000_000 {
            out.push(Suggestion {
                id: id.into(),
                category: CleanCategory::SafeToClear,
                title: title.into(),
                reason: reason.into(),
                paths: kids,
                bytes,
                needs_full_disk_access: false,
            });
        }
    }

    // --- Your call ------------------------------------------------------------------------
    let downloads = home.join("Downloads");
    if let Some((files, dupes)) = collect_downloads(&downloads, last_used, cancel) {
        let unused_after = Duration::from_secs(UNUSED_DAYS * 86_400);
        let dup_copies: Vec<PathBuf> = dupes
            .iter()
            .flat_map(|g| g.iter().skip(1).cloned())
            .collect();
        let installers: Vec<&DownloadFile> = files
            .iter()
            .filter(|f| matches!(f.kind, FileKind::DiskImage | FileKind::Installer))
            .collect();
        let unused: Vec<&DownloadFile> = files
            .iter()
            .filter(|f| {
                !installers.iter().any(|i| i.path == f.path) && !dup_copies.contains(&f.path)
            })
            .filter(|f| {
                f.last_used
                    .and_then(|t| now.duration_since(t).ok())
                    .is_some_and(|age| age >= unused_after)
            })
            .collect();
        let mut push = |id: &str, title: String, reason: String, paths: Vec<PathBuf>| {
            if paths.is_empty() {
                return;
            }
            let bytes = files
                .iter()
                .filter(|f| paths.contains(&f.path))
                .map(|f| f.size)
                .sum();
            out.push(Suggestion {
                id: id.into(),
                category: CleanCategory::YourCall,
                title,
                reason,
                paths,
                bytes,
                needs_full_disk_access: false,
            });
        };
        push(
            "downloads-installers",
            format!("Installers in Downloads ({})", installers.len()),
            "Disk images and installer packages are rarely needed after the app is installed."
                .into(),
            installers.iter().map(|f| f.path.clone()).collect(),
        );
        push(
            "downloads-duplicates",
            format!("Duplicate downloads ({})", dup_copies.len()),
            "Identical copies of files that are also in Downloads; the oldest copy is kept.".into(),
            dup_copies.clone(),
        );
        push(
            "downloads-unused",
            format!(
                "Downloads not opened in {UNUSED_DAYS} days ({})",
                unused.len()
            ),
            format!("You have not opened these in at least {UNUSED_DAYS} days."),
            unused.iter().map(|f| f.path.clone()).collect(),
        );
    }

    // File besar di luar Library dan folder tersembunyi.
    let mut large: Vec<(PathBuf, u64)> = WalkBuilder::new(home)
        .hidden(true)
        .git_ignore(false)
        .follow_links(false)
        .filter_entry({
            let lib = lib.clone();
            move |e| !e.path().starts_with(&lib)
        })
        .build()
        .flatten()
        .take_while(|_| !cancel.is_cancelled())
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| {
            let len = e.metadata().ok()?.len();
            (len >= limits.large_file).then(|| (e.into_path(), len))
        })
        .collect();
    large.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
    for (path, bytes) in large.into_iter().take(limits.max_large_files) {
        let opened = last_used(&path)
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| format!(" Last opened {} days ago.", d.as_secs() / 86_400))
            .unwrap_or_default();
        out.push(Suggestion {
            id: format!("large:{}", path.display()),
            category: CleanCategory::YourCall,
            title: format!("Large file: {}", name(&path)),
            reason: format!("One of the largest files in your home folder.{opened}"),
            paths: vec![path],
            bytes,
            needs_full_disk_access: false,
        });
    }

    out.extend(protected(
        "device-backups",
        "iPhone & iPad backups",
        "Local device backups. Keep the newest one if you rely on it instead of iCloud Backup.",
        &lib.join("Application Support/MobileSync/Backup"),
        has_fda,
        cancel,
    ));
    out.extend(protected(
        "mail-downloads",
        "Mail attachments you opened",
        "Copies of attachments saved when you opened them; the originals stay in Mail.",
        &lib.join("Containers/com.apple.mail/Data/Library/Mail Downloads"),
        has_fda,
        cancel,
    ));
    out
}

/// Folder terbesar langsung di bawah `home` (perkiraan; lokasi terlindungi tidak terhitung).
pub fn largest_folders(home: &Path, limit: usize, cancel: &CancelToken) -> Vec<(PathBuf, u64)> {
    let mut sizes: Vec<(PathBuf, u64)> = children(home)
        .into_par_iter()
        .filter(|p| !name(p).starts_with('.') && p.is_dir())
        .map(|p| {
            let b = size_of(&p, cancel);
            (p, b)
        })
        .collect();
    sizes.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
    sizes.truncate(limit);
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(p: &Path, bytes: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![1u8; bytes]).unwrap();
    }

    fn limits() -> CleanThresholds {
        CleanThresholds {
            min_cache: 1000,
            large_file: 50_000,
            max_large_files: 5,
        }
    }

    #[test]
    fn rules_produce_categories_reasons_and_sizes() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        write(&h.join("Library/Caches/com.example.app/blob"), 5000);
        write(&h.join("Library/Caches/com.apple.Safari/x"), 5000);
        write(&h.join("Library/Caches/tiny.app/x"), 10);
        write(&h.join("Library/Logs/a.log"), 2_000_000);
        write(&h.join("Downloads/Tool.dmg"), 100);
        write(&h.join("Downloads/old.pdf"), 200);
        write(&h.join("Downloads/new.pdf"), 300);
        write(&h.join("Downloads/photo.jpg"), 400);
        std::thread::sleep(Duration::from_millis(20));
        write(&h.join("Downloads/photo copy.jpg"), 400);
        write(&h.join("Movies/big.mov"), 60_000);
        write(&h.join("Library/huge-internal.bin"), 60_000);

        let now = SystemTime::now();
        let old = now - Duration::from_secs(120 * 86_400);
        let last_used = move |p: &Path| (p.file_name()? == "old.pdf").then_some(old);
        let s = evaluate_clean(h, now, false, &last_used, limits(), &CancelToken::new());
        let get = |id: &str| s.iter().find(|x| x.id == id);

        let cache = get("cache:com.example.app").unwrap();
        assert_eq!(
            (cache.category, cache.bytes),
            (CleanCategory::SafeToClear, 5000)
        );
        assert!(
            get("cache:com.apple.Safari").is_none(),
            "Apple caches are left alone"
        );
        assert!(get("cache:tiny.app").is_none(), "below threshold");
        assert_eq!(get("logs").unwrap().bytes, 2_000_000);

        let inst = get("downloads-installers").unwrap();
        assert_eq!(inst.category, CleanCategory::YourCall);
        assert_eq!(inst.paths, vec![h.join("Downloads/Tool.dmg")]);
        assert_eq!(
            get("downloads-duplicates").unwrap().paths,
            vec![h.join("Downloads/photo copy.jpg")]
        );
        assert_eq!(
            get("downloads-unused").unwrap().paths,
            vec![h.join("Downloads/old.pdf")]
        );

        let large: Vec<_> = s.iter().filter(|x| x.id.starts_with("large:")).collect();
        assert_eq!(
            large.len(),
            1,
            "files inside Library are not listed as large files"
        );
        assert!(large[0].title.contains("big.mov"));

        assert!(s.iter().all(|x| !x.reason.is_empty()));
    }

    #[test]
    fn protected_locations_need_full_disk_access() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        write(
            &h.join("Library/Application Support/MobileSync/Backup/ABC/Manifest.db"),
            5000,
        );
        let none = |_: &Path| None;
        let s = evaluate_clean(
            h,
            SystemTime::now(),
            false,
            &none,
            limits(),
            &CancelToken::new(),
        );
        let b = s.iter().find(|x| x.id == "device-backups").unwrap();
        assert!(b.needs_full_disk_access && b.paths.is_empty() && b.bytes == 0);

        let s = evaluate_clean(
            h,
            SystemTime::now(),
            true,
            &none,
            limits(),
            &CancelToken::new(),
        );
        let b = s.iter().find(|x| x.id == "device-backups").unwrap();
        assert_eq!((b.paths.len(), b.bytes), (1, 5000));
        assert!(
            s.iter().all(|x| x.id != "mail-downloads"),
            "missing folders are skipped"
        );
    }

    #[test]
    fn largest_folders_sorted() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        write(&h.join("A/x"), 10);
        write(&h.join("B/y"), 1000);
        write(&h.join(".hidden/z"), 99_999);
        let r = largest_folders(h, 5, &CancelToken::new());
        let names: Vec<_> = r.iter().map(|(p, _)| name(p)).collect();
        assert_eq!(names, ["B", "A"]);
    }

    /// Hanya membaca. `cargo test -p digidaw-finder-index --release live_home -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_home_report() {
        let home = std::env::home_dir().unwrap();
        let none = |_: &Path| None;
        let t = std::time::Instant::now();
        let s = evaluate_clean(
            &home,
            SystemTime::now(),
            false,
            &none,
            CleanThresholds::default(),
            &CancelToken::new(),
        );
        eprintln!(
            "evaluate_clean: {} suggestions in {:?}",
            s.len(),
            t.elapsed()
        );
        for x in &s {
            eprintln!(
                "  [{:?}] {} — {} bytes, {} paths, fda={}",
                x.category,
                x.title,
                x.bytes,
                x.paths.len(),
                x.needs_full_disk_access
            );
        }
        let t = std::time::Instant::now();
        let u = largest_folders(&home, 5, &CancelToken::new());
        eprintln!(
            "largest_folders in {:?}: {:?}",
            t.elapsed(),
            u.iter()
                .map(|(p, b)| (name(p), *b / 1_000_000))
                .collect::<Vec<_>>()
        );
        let t = std::time::Instant::now();
        let (files, dupes) =
            collect_downloads(&home.join("Downloads"), &none, &CancelToken::new()).unwrap();
        eprintln!(
            "downloads: {} files, {} duplicate groups in {:?}",
            files.len(),
            dupes.len(),
            t.elapsed()
        );
    }
}
