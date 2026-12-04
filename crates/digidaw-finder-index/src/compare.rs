//! Bandingkan isi dua folder secara rekursif.
//!
//! Folder yang ada di kedua sisi ditelusuri; folder yang hanya ada di satu sisi menjadi satu
//! baris (disalin utuh). Symlink tidak diikuti. File dengan ukuran sama tapi waktu berbeda
//! dibandingkan isinya dengan blake3 (paralel), agar salinan yang hanya beda tanggal tidak
//! dianggap berubah.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use digidaw_finder_core::{CompareEntry, CompareStatus, EntryInfo, classify, natural_cmp};
use rayon::prelude::*;

use crate::cancel::CancelToken;
use crate::dupes::full_hash;

/// Batas jumlah item agar perbandingan folder raksasa (mis. seluruh Home) tidak menggantung.
pub const MAX_COMPARE_ITEMS: usize = 200_000;

/// Nama yang selalu dilewati: metadata Finder, bukan isi pengguna.
const IGNORED: &[&str] = &[".DS_Store", ".localized"];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompareError {
    #[error("Could not read {0}")]
    Unreadable(PathBuf),
    #[error("These folders hold more than {MAX_COMPARE_ITEMS} items. Compare smaller folders.")]
    TooLarge,
    #[error("Cancelled")]
    Cancelled,
}

fn info(path: &Path) -> Option<EntryInfo> {
    let m = path.symlink_metadata().ok()?;
    Some(EntryInfo {
        size: if m.is_dir() { 0 } else { m.len() },
        modified: m.modified().ok(),
        is_dir: m.is_dir(),
    })
}

fn children(dir: &Path) -> Result<BTreeMap<OsString, EntryInfo>, CompareError> {
    let rd = std::fs::read_dir(dir).map_err(|_| CompareError::Unreadable(dir.to_path_buf()))?;
    Ok(rd
        .filter_map(|e| e.ok())
        .filter(|e| !IGNORED.iter().any(|n| e.file_name() == *n))
        .filter_map(|e| Some((e.file_name(), info(&e.path())?)))
        .collect())
}

struct Pending {
    rel: PathBuf,
    left: Option<EntryInfo>,
    right: Option<EntryInfo>,
}

/// Bandingkan `left` dan `right`. Hasil diurutkan per path (natural), hanya file/folder;
/// folder yang ada di kedua sisi tidak muncul sendiri (isinya yang dibandingkan).
pub fn compare_dirs(
    left: &Path,
    right: &Path,
    cancel: &CancelToken,
) -> Result<Vec<CompareEntry>, CompareError> {
    let mut pending = Vec::new();
    let mut stack = vec![PathBuf::new()];
    let mut seen = 0usize;
    while let Some(rel) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(CompareError::Cancelled);
        }
        let mut l = children(&left.join(&rel))?;
        let mut r = children(&right.join(&rel))?;
        let mut names: Vec<OsString> = l.keys().chain(r.keys()).cloned().collect();
        names.sort();
        names.dedup();
        seen += names.len();
        if seen > MAX_COMPARE_ITEMS {
            return Err(CompareError::TooLarge);
        }
        for name in names {
            let li = l.remove(&name);
            let ri = r.remove(&name);
            let child = rel.join(&name);
            match (li, ri) {
                (Some(a), Some(b)) if a.is_dir && b.is_dir => stack.push(child),
                (left, right) => pending.push(Pending {
                    rel: child,
                    left,
                    right,
                }),
            }
        }
    }

    let mut entries: Vec<CompareEntry> = pending
        .into_par_iter()
        .map(|p| {
            let status = classify(p.left.as_ref(), p.right.as_ref(), || {
                if cancel.is_cancelled() {
                    return None;
                }
                let a = full_hash(&left.join(&p.rel), cancel)?;
                let b = full_hash(&right.join(&p.rel), cancel)?;
                Some(a == b)
            });
            CompareEntry {
                rel: p.rel,
                status,
                left: p.left,
                right: p.right,
            }
        })
        .collect();
    if cancel.is_cancelled() {
        return Err(CompareError::Cancelled);
    }
    entries.sort_by(|a, b| natural_cmp(&a.rel.to_string_lossy(), &b.rel.to_string_lossy()));
    debug_assert!(
        entries
            .iter()
            .all(|e| e.status != CompareStatus::Same || e.left.is_some())
    );
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, SystemTime};

    fn set_mtime(p: &Path, secs_ago: u64) {
        let t = SystemTime::now() - Duration::from_secs(secs_ago);
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn compares_trees() {
        let tmp = tempfile::tempdir().unwrap();
        let (l, r) = (tmp.path().join("L"), tmp.path().join("R"));
        for d in [&l, &r] {
            fs::create_dir_all(d.join("both/deep")).unwrap();
            fs::write(d.join("same.txt"), "x").unwrap();
            fs::write(d.join(".DS_Store"), d.to_string_lossy().as_bytes()).unwrap();
        }
        fs::create_dir(l.join("only-left-dir")).unwrap();
        fs::write(l.join("only-left-dir/f"), "1").unwrap();
        fs::write(r.join("both/deep/only-right.txt"), "1").unwrap();
        // Isi sama, waktu beda → identik (lewat hash).
        fs::write(l.join("touched.txt"), "same").unwrap();
        fs::write(r.join("touched.txt"), "same").unwrap();
        set_mtime(&r.join("touched.txt"), 3600);
        // Isi beda, kiri lebih baru.
        fs::write(l.join("both/edited.txt"), "new!").unwrap();
        fs::write(r.join("both/edited.txt"), "old!").unwrap();
        set_mtime(&r.join("both/edited.txt"), 3600);
        // File vs folder.
        fs::write(l.join("clash"), "").unwrap();
        fs::create_dir(r.join("clash")).unwrap();

        let got = compare_dirs(&l, &r, &CancelToken::new()).unwrap();
        // Normalisasi pemisah agar assertion sama di semua OS.
        let view: Vec<(String, CompareStatus)> = got
            .iter()
            .map(|e| (e.rel.to_string_lossy().replace('\\', "/"), e.status))
            .collect();
        use CompareStatus as S;
        assert_eq!(
            view,
            vec![
                ("both/deep/only-right.txt".into(), S::OnlyRight),
                ("both/edited.txt".into(), S::LeftNewer),
                ("clash".into(), S::KindMismatch),
                ("only-left-dir".into(), S::OnlyLeft),
                ("same.txt".into(), S::Same),
                ("touched.txt".into(), S::Same),
            ]
        );
    }

    #[test]
    fn cancel_and_unreadable() {
        let tmp = tempfile::tempdir().unwrap();
        let c = CancelToken::new();
        c.cancel();
        assert_eq!(
            compare_dirs(tmp.path(), tmp.path(), &c),
            Err(CompareError::Cancelled)
        );
        let missing = tmp.path().join("nope");
        assert!(matches!(
            compare_dirs(tmp.path(), &missing, &CancelToken::new()),
            Err(CompareError::Unreadable(_))
        ));
    }
}
