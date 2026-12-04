//! Impor foto/video dari iPhone/kamera: rencana tujuan (murni, teruji) dan catatan undo.
//!
//! Pengambilan file dari perangkat ada di `digidaw-finder-platform`; modul ini memutuskan ke mana tiap
//! file disimpan, mana yang dilewati, dan bagaimana impor dibatalkan (⌘Z membuang hasil impor ke
//! Trash; file di perangkat tidak pernah dihapus).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ops::Transfer;
use crate::undo::UndoRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Photo,
    Video,
    Other,
}

impl MediaKind {
    /// Dari ekstensi nama file (UTI tidak selalu tersedia).
    pub fn from_name(name: &str) -> Self {
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "heic" | "heif" | "jpg" | "jpeg" | "png" | "dng" | "raw" | "tif" | "tiff" | "gif"
            | "webp" => Self::Photo,
            "mov" | "mp4" | "m4v" | "hevc" | "avi" => Self::Video,
            _ => Self::Other,
        }
    }
}

/// Satu file di perangkat. `index` = posisinya di daftar media perangkat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaItem {
    pub index: usize,
    pub name: String,
    pub size: u64,
    pub created: Option<SystemTime>,
    pub kind: MediaKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOptions {
    pub dest: PathBuf,
    /// Simpan di subfolder `YYYY-MM` dari tanggal pengambilan.
    pub by_month: bool,
    /// Lewati file yang sudah ada di tujuan dengan nama dan ukuran sama.
    pub skip_existing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    AlreadyImported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportStep {
    pub index: usize,
    pub dir: PathBuf,
    pub file_name: String,
    pub size: u64,
    pub skip: Option<SkipReason>,
}

impl ImportStep {
    pub fn target(&self) -> PathBuf {
        self.dir.join(&self.file_name)
    }
}

/// `YYYY-MM` (UTC) untuk waktu `t`.
pub fn month_folder(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    // Algoritma civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
}

/// Nama file yang aman untuk disimpan (nama dari perangkat bisa berisi `/` atau kosong).
fn safe_name(name: &str, index: usize) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == ':' || c == '\0' {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    if cleaned.is_empty() {
        format!("item-{index}")
    } else {
        cleaned
    }
}

/// `IMG_1.HEIC` → `IMG_1 2.HEIC`, `IMG_1 3.HEIC`, … (seperti Finder).
fn numbered(name: &str, n: usize) -> String {
    let p = Path::new(name);
    match (p.file_stem(), p.extension()) {
        (Some(stem), Some(ext)) => {
            format!("{} {n}.{}", stem.to_string_lossy(), ext.to_string_lossy())
        }
        _ => format!("{name} {n}"),
    }
}

/// Rencanakan impor. `existing_size(path)` = ukuran file yang sudah ada di `path` (atau `None`).
/// Nama yang bentrok dengan file lain (atau dengan item lain di rencana ini) diberi nomor.
pub fn plan_import(
    items: &[MediaItem],
    opts: &ImportOptions,
    existing_size: &dyn Fn(&Path) -> Option<u64>,
) -> Vec<ImportStep> {
    let mut taken: HashSet<PathBuf> = HashSet::new();
    items
        .iter()
        .map(|item| {
            let dir = match (opts.by_month, item.created) {
                (true, Some(t)) => opts.dest.join(month_folder(t)),
                (true, None) => opts.dest.join("Undated"),
                (false, _) => opts.dest.clone(),
            };
            let base = safe_name(&item.name, item.index);
            let first = dir.join(&base);
            if opts.skip_existing
                && !taken.contains(&first)
                && existing_size(&first) == Some(item.size)
            {
                return ImportStep {
                    index: item.index,
                    dir,
                    file_name: base,
                    size: item.size,
                    skip: Some(SkipReason::AlreadyImported),
                };
            }
            let mut name = base.clone();
            let mut n = 2;
            while taken.contains(&dir.join(&name)) || existing_size(&dir.join(&name)).is_some() {
                name = numbered(&base, n);
                n += 1;
            }
            taken.insert(dir.join(&name));
            ImportStep {
                index: item.index,
                dir,
                file_name: name,
                size: item.size,
                skip: None,
            }
        })
        .collect()
}

/// Catatan undo untuk impor: folder yang dibuat, lalu file yang disalin. Undo membuang file ke
/// Trash lalu folder yang kosong. `source` = label asal (mis. nama perangkat) untuk `from`.
pub fn import_record(
    created_dirs: Vec<PathBuf>,
    imported: Vec<PathBuf>,
    source: &str,
) -> Option<UndoRecord> {
    if imported.is_empty() && created_dirs.is_empty() {
        return None;
    }
    let n = imported.len();
    let mut steps: Vec<UndoRecord> = created_dirs
        .into_iter()
        .map(UndoRecord::CreatedDir)
        .collect();
    if !imported.is_empty() {
        steps.push(UndoRecord::Copied(
            imported
                .into_iter()
                .map(|to| Transfer {
                    from: PathBuf::from(format!("/{source}"))
                        .join(to.file_name().unwrap_or_default()),
                    to,
                })
                .collect(),
        ));
    }
    Some(UndoRecord::Batch {
        label: if n == 1 {
            format!("Import 1 item from {source}")
        } else {
            format!("Import {n} items from {source}")
        },
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::time::Duration;

    fn item(index: usize, name: &str, size: u64, day: Option<u64>) -> MediaItem {
        MediaItem {
            index,
            name: name.into(),
            size,
            created: day.map(|d| UNIX_EPOCH + Duration::from_secs(d * 86_400)),
            kind: MediaKind::from_name(name),
        }
    }

    #[test]
    fn month_folders() {
        assert_eq!(month_folder(UNIX_EPOCH), "1970-01");
        // 2024-02-29 = hari ke-19782.
        assert_eq!(
            month_folder(UNIX_EPOCH + Duration::from_secs(19_782 * 86_400)),
            "2024-02"
        );
        assert_eq!(
            month_folder(UNIX_EPOCH + Duration::from_secs(19_783 * 86_400)),
            "2024-03"
        );
        // 2026-12-04.
        assert_eq!(
            month_folder(UNIX_EPOCH + Duration::from_secs(20_791 * 86_400)),
            "2026-12"
        );
    }

    #[test]
    fn kinds_from_names() {
        assert_eq!(MediaKind::from_name("IMG_0001.HEIC"), MediaKind::Photo);
        assert_eq!(MediaKind::from_name("IMG_0002.MOV"), MediaKind::Video);
        assert_eq!(MediaKind::from_name("IMG_0003.AAE"), MediaKind::Other);
    }

    #[test]
    fn plan_groups_by_month_skips_existing_and_numbers_conflicts() {
        let dest = PathBuf::from("/p");
        let existing: HashMap<PathBuf, u64> = HashMap::from([
            // Sudah diimpor sebelumnya (nama + ukuran sama) → dilewati.
            (PathBuf::from("/p/2024-02/IMG_1.HEIC"), 100),
            // Nama sama tapi isi lain → diberi nomor.
            (PathBuf::from("/p/2024-02/IMG_2.HEIC"), 5),
        ]);
        let exists = |p: &Path| existing.get(p).copied();
        let items = vec![
            item(0, "IMG_1.HEIC", 100, Some(19_782)),
            item(1, "IMG_2.HEIC", 200, Some(19_782)),
            item(2, "IMG_3.MOV", 300, None),
            // Dua item dengan nama sama di bulan yang sama.
            item(3, "IMG_4.JPG", 1, Some(19_783)),
            item(4, "IMG_4.JPG", 2, Some(19_783)),
            item(5, "../evil:name", 3, Some(19_783)),
        ];
        let opts = ImportOptions {
            dest: dest.clone(),
            by_month: true,
            skip_existing: true,
        };
        let plan = plan_import(&items, &opts, &exists);
        // Bandingkan komponen, bukan display string (pemisah berbeda antar OS).
        let got: Vec<(String, bool)> = plan
            .iter()
            .map(|s| {
                let t = s.target();
                (
                    format!(
                        "{}/{}",
                        // /p vs \p normalisasi sederhana: pakai komponen terakhir & folder.
                        t.parent().unwrap().file_name().unwrap().to_string_lossy(),
                        t.file_name().unwrap().to_string_lossy()
                    ),
                    s.skip.is_some(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("2024-02/IMG_1.HEIC".to_string(), true),
                ("2024-02/IMG_2 2.HEIC".to_string(), false),
                ("Undated/IMG_3.MOV".to_string(), false),
                ("2024-03/IMG_4.JPG".to_string(), false),
                ("2024-03/IMG_4 2.JPG".to_string(), false),
                ("2024-03/_evil_name".to_string(), false),
            ]
        );

        // Tanpa pengelompokan dan tanpa melewati: semua ke tujuan, file lama tidak ditimpa.
        let flat = ImportOptions {
            by_month: false,
            skip_existing: false,
            ..opts
        };
        let exists_flat = |p: &Path| (p == dest.join("IMG_1.HEIC")).then_some(100);
        let plan = plan_import(&items[..1], &flat, &exists_flat);
        assert_eq!(plan[0].target(), dest.join("IMG_1 2.HEIC"));
        assert!(plan[0].skip.is_none());
    }

    #[test]
    fn import_is_undone_as_one_step() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let trash = crate::DirTrash::new(root.join("Trash")).unwrap();
        let month = root.join("Photos/2024-02");
        std::fs::create_dir_all(&month).unwrap();
        let a = month.join("IMG_1.HEIC");
        let b = month.join("IMG_2.HEIC");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();

        let record =
            import_record(vec![month.clone()], vec![a.clone(), b.clone()], "iPhone").unwrap();
        assert_eq!(record.label(), "Import 2 items from iPhone");
        let mut stack = crate::UndoStack::default();
        stack.push(record);
        assert!(stack.undo(&trash).unwrap().errors.is_empty());
        assert!(
            !a.exists() && !b.exists() && !month.exists(),
            "files then empty folder go"
        );
        // Redo memulihkan dari Trash (sumber perangkat tidak dibutuhkan).
        assert!(stack.redo(&trash).unwrap().errors.is_empty());
        assert!(a.exists() && b.exists());

        assert!(import_record(vec![], vec![], "iPhone").is_none());
    }
}
