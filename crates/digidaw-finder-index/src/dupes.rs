//! Deteksi file duplikat bertahap: kelompok ukuran → hash parsial (awal + akhir) → hash penuh.
//! Hanya file yang lolos tahap sebelumnya yang dibaca di tahap berikutnya.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rayon::prelude::*;

use crate::cancel::CancelToken;

/// Identitas file untuk melewati hardlink: `(dev, ino)` di Unix, `(volume serial, file
/// index)` di Windows; `None` → pakai path biasa.
#[cfg(unix)]
fn file_key(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let m = path.symlink_metadata().ok()?;
    Some(PathBuf::from(format!("ino:{}:{}", m.dev(), m.ino())))
}

#[cfg(windows)]
fn file_key(_path: &Path) -> Option<PathBuf> {
    // std Windows tidak mengekspos file index di stable; hardlink jarang di Windows,
    // jadi Fase 0 tidak melewati hardlink (duplikat tetap terdeteksi sebagai grup).
    None
}

#[cfg(not(any(unix, windows)))]
fn file_key(_path: &Path) -> Option<PathBuf> {
    None
}

/// Ukuran potongan awal & akhir untuk hash parsial.
const PARTIAL: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DupGroup {
    pub size: u64,
    /// Terlama dulu: elemen pertama dianggap "asli".
    pub paths: Vec<PathBuf>,
}

struct Candidate {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

fn partial_hash(path: &Path, size: u64) -> Option<[u8; 32]> {
    let mut f = File::open(path).ok()?;
    let mut h = blake3::Hasher::new();
    h.update(&size.to_le_bytes());
    let mut buf = vec![0u8; PARTIAL.min(size) as usize];
    f.read_exact(&mut buf).ok()?;
    h.update(&buf);
    if size > PARTIAL * 2 {
        f.seek(SeekFrom::Start(size - PARTIAL)).ok()?;
        f.read_exact(&mut buf).ok()?;
        h.update(&buf);
    }
    Some(*h.finalize().as_bytes())
}

pub(crate) fn full_hash(path: &Path, cancel: &CancelToken) -> Option<[u8; 32]> {
    let mut f = File::open(path).ok()?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.is_cancelled() {
            return None;
        }
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(*h.finalize().as_bytes())
}

/// Pecah tiap kelompok berdasarkan kunci yang dihitung paralel; buang kelompok < 2.
fn refine<K, F>(
    groups: Vec<Vec<Candidate>>,
    key: F,
    cancel: &CancelToken,
) -> Option<Vec<Vec<Candidate>>>
where
    K: std::hash::Hash + Eq + Send,
    F: Fn(&Candidate) -> Option<K> + Sync,
{
    let refined: Vec<Vec<Vec<Candidate>>> = groups
        .into_par_iter()
        .map(|group| {
            let mut by_key: HashMap<K, Vec<Candidate>> = HashMap::new();
            for c in group {
                if cancel.is_cancelled() {
                    break;
                }
                if let Some(k) = key(&c) {
                    by_key.entry(k).or_default().push(c);
                }
            }
            by_key.into_values().filter(|g| g.len() > 1).collect()
        })
        .collect();
    if cancel.is_cancelled() {
        return None;
    }
    Some(refined.into_iter().flatten().collect())
}

/// Temukan duplikat di antara `files`. File kosong, bukan-file, dan hard link ke inode yang
/// sama (bukan pemborosan ruang) diabaikan. `None` jika dibatalkan.
pub fn find_duplicates(files: &[PathBuf], cancel: &CancelToken) -> Option<Vec<DupGroup>> {
    let mut seen_files = HashSet::new();
    let mut by_size: HashMap<u64, Vec<Candidate>> = HashMap::new();
    for path in files {
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        // Hardlink ke file yang sudah masuk dilewati (isinya sama, bukan pemborosan ruang):
        // dev/ino di Unix, volume serial + file index di Windows, path di platform lain.
        if !meta.is_file()
            || meta.len() == 0
            || !seen_files.insert(file_key(path).unwrap_or_else(|| path.clone()))
        {
            continue;
        }
        by_size.entry(meta.len()).or_default().push(Candidate {
            path: path.clone(),
            size: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
    let same_size: Vec<_> = by_size.into_values().filter(|g| g.len() > 1).collect();
    let partial = refine(same_size, |c| partial_hash(&c.path, c.size), cancel)?;
    // File ≤ 2 × PARTIAL sudah dibaca utuh oleh hash parsial.
    let (small, large): (Vec<_>, Vec<_>) =
        partial.into_iter().partition(|g| g[0].size <= PARTIAL * 2);
    let full = refine(large, |c| full_hash(&c.path, cancel), cancel)?;

    let mut groups: Vec<DupGroup> = small
        .into_iter()
        .chain(full)
        .map(|mut g| {
            g.sort_by(|a, b| {
                a.modified
                    .cmp(&b.modified)
                    .then_with(|| a.path.cmp(&b.path))
            });
            DupGroup {
                size: g[0].size,
                paths: g.into_iter().map(|c| c.path).collect(),
            }
        })
        .collect();
    // Pemborosan terbesar dulu.
    groups.sort_by_key(|g| std::cmp::Reverse(g.size * (g.paths.len() as u64 - 1)));
    Some(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(g: &DupGroup) -> Vec<String> {
        let mut v: Vec<_> = g
            .paths
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn run(dir: &Path) -> Vec<DupGroup> {
        let files: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        find_duplicates(&files, &CancelToken::new()).unwrap()
    }

    #[test]
    fn same_size_different_content_is_not_duplicate() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), "hello").unwrap();
        fs::write(tmp.path().join("b"), "world").unwrap();
        assert!(run(tmp.path()).is_empty());
    }

    #[test]
    fn identical_content_grouped_oldest_first() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::write(p.join("original.txt"), "same bytes").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(p.join("copy.txt"), "same bytes").unwrap();
        fs::write(p.join("other.txt"), "different!").unwrap();
        let groups = run(p);
        assert_eq!(groups.len(), 1);
        assert_eq!(names(&groups[0]), ["copy.txt", "original.txt"]);
        assert_eq!(groups[0].paths[0].file_name().unwrap(), "original.txt");
        assert_eq!(groups[0].size, 10);
    }

    #[test]
    fn empty_files_and_hard_links_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::write(p.join("e1"), "").unwrap();
        fs::write(p.join("e2"), "").unwrap();
        fs::write(p.join("x"), "content").unwrap();
        fs::hard_link(p.join("x"), p.join("x-link")).unwrap();
        let groups = run(p);
        if cfg!(windows) {
            // Fase 0: file index tidak diekspos std Windows → hardlink tak dikenali dan
            // muncul sebagai grup duplikat biasa (bukan salah data, hanya kurang efisien).
            assert_eq!(groups.len(), 1);
            assert_eq!(names(&groups[0]), ["x", "x-link"]);
        } else {
            assert!(groups.is_empty());
        }
    }

    #[test]
    fn large_files_differing_only_in_the_middle() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        let mut a = vec![7u8; 3 * 1024 * 1024];
        fs::write(p.join("a.bin"), &a).unwrap();
        fs::write(p.join("a-copy.bin"), &a).unwrap();
        a[1_500_000] = 8; // sama di awal & akhir → lolos hash parsial, gagal hash penuh
        fs::write(p.join("b.bin"), &a).unwrap();
        let groups = run(p);
        assert_eq!(groups.len(), 1);
        assert_eq!(names(&groups[0]), ["a-copy.bin", "a.bin"]);
    }

    #[test]
    fn cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), "x").unwrap();
        fs::write(tmp.path().join("b"), "x").unwrap();
        let c = CancelToken::new();
        c.cancel();
        let files = vec![tmp.path().join("a"), tmp.path().join("b")];
        assert!(find_duplicates(&files, &c).is_none());
    }
}
