//! Bandingkan dua folder dan rencana sinkronisasi (murni; pemindaian ada di `digidaw-finder-index`).
//!
//! Sinkronisasi tidak pernah menghapus permanen: file tujuan yang diganti masuk Trash dulu,
//! dan item yang hanya ada di satu sisi tidak pernah dihapus (hanya disalin ke sisi lain).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Selisih waktu modifikasi yang dianggap sama. FAT/exFAT menyimpan waktu dengan resolusi
/// 2 detik, jadi salinan di flashdisk tidak boleh terlihat "lebih baru".
pub const MTIME_TOLERANCE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryInfo {
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompareStatus {
    OnlyLeft,
    OnlyRight,
    LeftNewer,
    RightNewer,
    /// Isi berbeda tapi waktu modifikasi sama: tidak jelas mana yang benar.
    Different,
    /// File di satu sisi, folder di sisi lain.
    KindMismatch,
    Same,
}

impl CompareStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::OnlyLeft => "Only on left",
            Self::OnlyRight => "Only on right",
            Self::LeftNewer => "Left is newer",
            Self::RightNewer => "Right is newer",
            Self::Different => "Contents differ",
            Self::KindMismatch => "File vs folder",
            Self::Same => "Identical",
        }
    }
}

/// Satu baris hasil perbandingan. `rel` relatif terhadap kedua akar folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareEntry {
    pub rel: PathBuf,
    pub status: CompareStatus,
    pub left: Option<EntryInfo>,
    pub right: Option<EntryInfo>,
}

/// Arah penyalinan untuk satu baris.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncAction {
    #[default]
    Skip,
    ToRight,
    ToLeft,
}

/// Preset arah untuk seluruh daftar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncDirection {
    /// Salin yang hilang dan yang lebih baru ke dua arah.
    #[default]
    Both,
    LeftToRight,
    RightToLeft,
}

impl SyncDirection {
    pub const ALL: [Self; 3] = [Self::Both, Self::LeftToRight, Self::RightToLeft];

    pub fn label(self) -> &'static str {
        match self {
            Self::Both => "Both ways",
            Self::LeftToRight => "Left to right",
            Self::RightToLeft => "Right to left",
        }
    }
}

/// Bandingkan dua file. `same_content` hanya dipanggil bila ukurannya sama tapi waktunya
/// berbeda (hash mahal); `None` = tidak bisa dibaca.
pub fn classify(
    left: Option<&EntryInfo>,
    right: Option<&EntryInfo>,
    same_content: impl FnOnce() -> Option<bool>,
) -> CompareStatus {
    let (l, r) = match (left, right) {
        (Some(l), Some(r)) => (l, r),
        (Some(_), None) => return CompareStatus::OnlyLeft,
        (None, _) => return CompareStatus::OnlyRight,
    };
    if l.is_dir != r.is_dir {
        return CompareStatus::KindMismatch;
    }
    if l.is_dir {
        return CompareStatus::Same;
    }
    let newer = newer_side(l.modified, r.modified);
    if l.size == r.size && (newer.is_none() || same_content() == Some(true)) {
        return CompareStatus::Same;
    }
    match newer {
        Some(SyncAction::ToRight) => CompareStatus::LeftNewer,
        Some(SyncAction::ToLeft) => CompareStatus::RightNewer,
        _ => CompareStatus::Different,
    }
}

/// `ToRight` = kiri lebih baru, `ToLeft` = kanan lebih baru, `None` = sama (dalam toleransi).
fn newer_side(l: Option<SystemTime>, r: Option<SystemTime>) -> Option<SyncAction> {
    let (l, r) = (l?, r?);
    match l.duration_since(r) {
        Ok(d) if d > MTIME_TOLERANCE => Some(SyncAction::ToRight),
        Ok(_) => None,
        Err(e) if e.duration() > MTIME_TOLERANCE => Some(SyncAction::ToLeft),
        Err(_) => None,
    }
}

/// Aksi bawaan untuk sebuah status di bawah preset arah. Satu arah tidak pernah menimpa file
/// yang lebih baru di sisi tujuan; pengguna bisa memilihnya manual per baris.
pub fn default_action(status: CompareStatus, direction: SyncDirection) -> SyncAction {
    use CompareStatus as S;
    use SyncDirection as D;
    match (direction, status) {
        (D::Both | D::LeftToRight, S::OnlyLeft | S::LeftNewer) => SyncAction::ToRight,
        (D::Both | D::RightToLeft, S::OnlyRight | S::RightNewer) => SyncAction::ToLeft,
        _ => SyncAction::Skip,
    }
}

/// Aksi yang masuk akal untuk baris ini (sumber harus ada; identik/beda jenis tidak disalin).
pub fn allowed_actions(entry: &CompareEntry) -> Vec<SyncAction> {
    let mut v = vec![SyncAction::Skip];
    if matches!(
        entry.status,
        CompareStatus::Same | CompareStatus::KindMismatch
    ) {
        return v;
    }
    if entry.left.is_some() {
        v.push(SyncAction::ToRight);
    }
    if entry.right.is_some() {
        v.push(SyncAction::ToLeft);
    }
    v
}

/// Aksi berikutnya saat tombol arah di baris diklik.
pub fn next_action(entry: &CompareEntry, current: SyncAction) -> SyncAction {
    let options = allowed_actions(entry);
    let ix = options.iter().position(|a| *a == current).unwrap_or(0);
    options[(ix + 1) % options.len()]
}

/// Satu penyalinan. `replace`: tujuan sudah ada dan dipindah ke Trash dulu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncCopy {
    pub from: PathBuf,
    pub to: PathBuf,
    pub replace: bool,
}

pub fn sync_plan(
    left_root: &Path,
    right_root: &Path,
    entries: &[CompareEntry],
    actions: &[SyncAction],
) -> Vec<SyncCopy> {
    entries
        .iter()
        .zip(actions)
        .filter_map(|(e, a)| {
            let (src, dst, dst_info) = match a {
                SyncAction::Skip => return None,
                SyncAction::ToRight => (left_root, right_root, e.right),
                SyncAction::ToLeft => (right_root, left_root, e.left),
            };
            if !allowed_actions(e).contains(a) {
                return None;
            }
            Some(SyncCopy {
                from: src.join(&e.rel),
                to: dst.join(&e.rel),
                replace: dst_info.is_some(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: u64, secs: u64) -> EntryInfo {
        EntryInfo {
            size,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
            is_dir: false,
        }
    }

    fn dir() -> EntryInfo {
        EntryInfo {
            size: 0,
            modified: None,
            is_dir: true,
        }
    }

    #[test]
    fn classification() {
        let never = || -> Option<bool> { panic!("hash not needed") };
        use CompareStatus as S;
        assert_eq!(classify(Some(&file(1, 0)), None, never), S::OnlyLeft);
        assert_eq!(classify(None, Some(&file(1, 0)), never), S::OnlyRight);
        assert_eq!(
            classify(Some(&file(1, 0)), Some(&dir()), never),
            S::KindMismatch
        );
        // Sama ukuran & waktu (dalam toleransi FAT 2 detik): tidak di-hash.
        assert_eq!(
            classify(Some(&file(5, 100)), Some(&file(5, 101)), never),
            S::Same
        );
        // Sama ukuran, beda waktu: hash menentukan.
        assert_eq!(
            classify(Some(&file(5, 100)), Some(&file(5, 50)), || Some(true)),
            S::Same
        );
        assert_eq!(
            classify(Some(&file(5, 100)), Some(&file(5, 50)), || Some(false)),
            S::LeftNewer
        );
        // Beda ukuran: tidak perlu hash.
        assert_eq!(
            classify(Some(&file(5, 10)), Some(&file(6, 90)), never),
            S::RightNewer
        );
        assert_eq!(
            classify(Some(&file(5, 10)), Some(&file(6, 11)), never),
            S::Different
        );
    }

    #[test]
    fn presets_and_plan() {
        let e = |rel: &str, status, left, right| CompareEntry {
            rel: rel.into(),
            status,
            left,
            right,
        };
        use CompareStatus as S;
        let entries = vec![
            e("a.txt", S::OnlyLeft, Some(file(1, 0)), None),
            e("b.txt", S::OnlyRight, None, Some(file(1, 0))),
            e("c.txt", S::LeftNewer, Some(file(1, 9)), Some(file(1, 0))),
            e("d.txt", S::RightNewer, Some(file(1, 0)), Some(file(1, 9))),
            e("e.txt", S::Different, Some(file(1, 0)), Some(file(2, 0))),
            e("f.txt", S::Same, Some(file(1, 0)), Some(file(1, 0))),
        ];
        let acts = |d| {
            entries
                .iter()
                .map(|x| default_action(x.status, d))
                .collect::<Vec<_>>()
        };
        use SyncAction::*;
        assert_eq!(
            acts(SyncDirection::Both),
            [ToRight, ToLeft, ToRight, ToLeft, Skip, Skip]
        );
        // Satu arah tidak menimpa file yang lebih baru di tujuan.
        assert_eq!(
            acts(SyncDirection::LeftToRight),
            [ToRight, Skip, ToRight, Skip, Skip, Skip]
        );

        let plan = sync_plan(
            Path::new("/L"),
            Path::new("/R"),
            &entries,
            &acts(SyncDirection::Both),
        );
        assert_eq!(plan.len(), 4);
        assert_eq!(
            plan[0],
            SyncCopy {
                from: "/L/a.txt".into(),
                to: "/R/a.txt".into(),
                replace: false
            }
        );
        assert_eq!(
            plan[3],
            SyncCopy {
                from: "/R/d.txt".into(),
                to: "/L/d.txt".into(),
                replace: true
            }
        );

        // Klik tombol arah: Skip → ToRight → ToLeft → Skip; hanya-kiri tidak bisa ToLeft.
        assert_eq!(next_action(&entries[4], Skip), ToRight);
        assert_eq!(next_action(&entries[4], ToRight), ToLeft);
        assert_eq!(next_action(&entries[4], ToLeft), Skip);
        assert_eq!(next_action(&entries[0], ToRight), Skip);
        assert_eq!(next_action(&entries[5], Skip), Skip);
        // Aksi yang tidak diizinkan diabaikan oleh rencana.
        let bad = sync_plan(Path::new("/L"), Path::new("/R"), &entries[..1], &[ToLeft]);
        assert!(bad.is_empty());
    }
}
