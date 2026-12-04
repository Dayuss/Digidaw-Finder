use std::path::PathBuf;

use crate::error::CoreError;
use crate::ops::{ItemError, Outcome, Transfer, exists, move_path, rename_path};
use crate::trash::Trash;

/// Catatan operasi yang sudah terjadi dan cara membaliknya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoRecord {
    /// Salinan dibuat di `to`.
    Copied(Vec<Transfer>),
    Moved(Vec<Transfer>),
    Renamed(Transfer),
    CreatedDir(PathBuf),
    /// `from` = lokasi asli, `to` = lokasi di Trash.
    Trashed(Vec<Transfer>),
    /// Dipulihkan dari Trash: `from` = lokasi di Trash, `to` = lokasi asli.
    Restored(Vec<Transfer>),
    /// Beberapa operasi sebagai satu langkah undo (mis. Smart Downloads). Urutan = urutan
    /// eksekusi; pembalikan berjalan dari belakang.
    Batch {
        label: String,
        steps: Vec<UndoRecord>,
    },
}

impl UndoRecord {
    /// Label untuk menu "Undo …".
    pub fn label(&self) -> String {
        let n = |v: &Vec<Transfer>| {
            if v.len() == 1 {
                String::from("1 item")
            } else {
                format!("{} items", v.len())
            }
        };
        match self {
            Self::Copied(v) => format!("Copy {}", n(v)),
            Self::Moved(v) => format!("Move {}", n(v)),
            Self::Renamed(_) => "Rename".into(),
            Self::CreatedDir(_) => "New Folder".into(),
            Self::Trashed(v) => format!("Move {} to Trash", n(v)),
            Self::Restored(v) => format!("Put Back {}", n(v)),
            Self::Batch { label, .. } => label.clone(),
        }
    }

    /// Semua path yang terdampak (untuk me-refresh panel).
    pub fn touched_paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Copied(v) | Self::Moved(v) | Self::Trashed(v) | Self::Restored(v) => v
                .iter()
                .flat_map(|t| [t.from.clone(), t.to.clone()])
                .collect(),
            Self::Renamed(t) => vec![t.from.clone(), t.to.clone()],
            Self::CreatedDir(p) => vec![p.clone()],
            Self::Batch { steps, .. } => steps.iter().flat_map(Self::touched_paths).collect(),
        }
    }
}

/// Balik `record`. `Outcome::record` berisi catatan untuk membalik pembalikan ini (redo).
pub fn revert(record: &UndoRecord, trash: &dyn Trash) -> Outcome {
    let mut done = Vec::new();
    let mut errors = Vec::new();
    let mut fail = |path: &PathBuf, error| {
        errors.push(ItemError {
            path: path.clone(),
            error,
        })
    };

    match record {
        UndoRecord::Batch { label, steps } => {
            let mut inverses = Vec::new();
            for step in steps.iter().rev() {
                let out = revert(step, trash);
                errors.extend(out.errors);
                inverses.extend(out.record);
            }
            let record = (!inverses.is_empty()).then(|| UndoRecord::Batch {
                label: label.clone(),
                steps: inverses,
            });
            Outcome { record, errors }
        }
        UndoRecord::Copied(items) | UndoRecord::Restored(items) => {
            for t in items {
                match trash.trash(&t.to) {
                    Ok(loc) => done.push(Transfer {
                        from: t.to.clone(),
                        to: loc,
                    }),
                    Err(e) => fail(&t.to, e),
                }
            }
            Outcome::from_parts(done, errors, UndoRecord::Trashed)
        }
        UndoRecord::Moved(items) => {
            for t in items.iter().rev() {
                match move_path(&t.to, &t.from, trash) {
                    Ok(()) => done.push(Transfer {
                        from: t.to.clone(),
                        to: t.from.clone(),
                    }),
                    Err(e) => fail(&t.to, e),
                }
            }
            done.reverse();
            Outcome::from_parts(done, errors, UndoRecord::Moved)
        }
        UndoRecord::Renamed(t) => match rename_path(&t.to, &t.from) {
            Ok(()) => Outcome {
                record: Some(UndoRecord::Renamed(Transfer {
                    from: t.to.clone(),
                    to: t.from.clone(),
                })),
                errors,
            },
            Err(e) => {
                fail(&t.to, e);
                Outcome {
                    record: None,
                    errors,
                }
            }
        },
        UndoRecord::CreatedDir(path) => {
            let empty = std::fs::read_dir(path).map(|mut d| d.next().is_none());
            match empty {
                Ok(true) => match trash.trash(path) {
                    Ok(loc) => done.push(Transfer {
                        from: path.clone(),
                        to: loc,
                    }),
                    Err(e) => fail(path, e),
                },
                Ok(false) => fail(path, CoreError::NotEmpty(path.clone())),
                Err(source) => fail(
                    path,
                    CoreError::Io {
                        op: "read folder",
                        path: path.clone(),
                        source,
                    },
                ),
            }
            Outcome::from_parts(done, errors, UndoRecord::Trashed)
        }
        UndoRecord::Trashed(items) => {
            for t in items {
                let result = (|| {
                    if exists(&t.from) {
                        return Err(CoreError::AlreadyExists(t.from.clone()));
                    }
                    if let Some(parent) = t.from.parent() {
                        std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                            op: "create folder",
                            path: parent.to_path_buf(),
                            source,
                        })?;
                    }
                    move_path(&t.to, &t.from, trash)
                })();
                match result {
                    Ok(()) => done.push(Transfer {
                        from: t.to.clone(),
                        to: t.from.clone(),
                    }),
                    Err(e) => fail(&t.from, e),
                }
            }
            Outcome::from_parts(done, errors, UndoRecord::Restored)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Undo,
    Redo,
}

#[derive(Debug, Clone)]
pub struct UndoEntry {
    /// Label operasi asli; tetap sama saat bolak-balik undo/redo.
    pub label: String,
    pub record: UndoRecord,
}

/// Hasil satu langkah undo/redo.
#[derive(Debug)]
pub struct Step {
    pub label: String,
    /// Path terdampak (untuk refresh UI).
    pub touched: Vec<PathBuf>,
    pub errors: Vec<ItemError>,
}

#[derive(Debug)]
pub struct UndoStack {
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    limit: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(100)
    }
}

impl UndoStack {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    /// Catat operasi baru. Menghapus riwayat redo.
    pub fn push(&mut self, record: UndoRecord) {
        self.undo.push(UndoEntry {
            label: record.label(),
            record,
        });
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, trash: &dyn Trash) -> Option<Step> {
        let entry = self.take(Direction::Undo)?;
        Some(self.run(entry, Direction::Undo, trash))
    }

    pub fn redo(&mut self, trash: &dyn Trash) -> Option<Step> {
        let entry = self.take(Direction::Redo)?;
        Some(self.run(entry, Direction::Redo, trash))
    }

    fn run(&mut self, entry: UndoEntry, direction: Direction, trash: &dyn Trash) -> Step {
        let touched = entry.record.touched_paths();
        let out = revert(&entry.record, trash);
        self.finish(direction, entry.label.clone(), out.record);
        Step {
            label: entry.label,
            touched,
            errors: out.errors,
        }
    }

    /// Ambil entri teratas untuk dibalik di thread lain. Panggil [`UndoStack::finish`]
    /// dengan hasil [`revert`] setelah selesai.
    pub fn take(&mut self, direction: Direction) -> Option<UndoEntry> {
        match direction {
            Direction::Undo => self.undo.pop(),
            Direction::Redo => self.redo.pop(),
        }
    }

    /// Catat hasil pembalikan. Jika semuanya gagal (`record == None`), entri dibuang agar
    /// tidak memblokir undo yang lebih lama; error dilaporkan oleh pemanggil.
    pub fn finish(&mut self, direction: Direction, label: String, record: Option<UndoRecord>) {
        let Some(record) = record else { return };
        let target = match direction {
            Direction::Undo => &mut self.redo,
            Direction::Redo => &mut self.undo,
        };
        target.push(UndoEntry { label, record });
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|e| e.label.as_str())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::*;
    use crate::test_util::*;
    use std::fs;

    /// Lakukan `op`, undo → harus kembali ke snapshot awal; redo → kembali ke snapshot setelah op.
    fn roundtrip(w: &std::path::Path, trash: &crate::DirTrash, op: impl FnOnce() -> UndoRecord) {
        let before = snapshot(w);
        let mut stack = UndoStack::default();
        stack.push(op());
        let after = snapshot(w);
        assert_ne!(before, after, "operation changed nothing");

        let step = stack.undo(trash).unwrap();
        assert!(step.errors.is_empty(), "{:?}", step.errors);
        assert_eq!(snapshot(w), before, "undo did not restore state");

        let step = stack.redo(trash).unwrap();
        assert!(step.errors.is_empty(), "{:?}", step.errors);
        assert_eq!(snapshot(w), after, "redo did not reapply");

        stack.undo(trash).unwrap();
        assert_eq!(snapshot(w), before, "second undo did not restore state");
    }

    fn fixture(w: &std::path::Path) {
        fs::write(w.join("a.txt"), "A").unwrap();
        fs::create_dir_all(w.join("dir/sub")).unwrap();
        fs::write(w.join("dir/sub/x"), "X").unwrap();
        fs::create_dir(w.join("dest")).unwrap();
        fs::write(w.join("dest/a.txt"), "existing").unwrap();
    }

    #[test]
    fn undo_copy() {
        let (_t, w, trash) = setup();
        fixture(&w);
        roundtrip(&w, &trash, || {
            let out = copy_items(&[w.join("a.txt"), w.join("dir")], &w.join("dest"), &trash);
            assert!(out.is_ok());
            out.record.unwrap()
        });
    }

    #[test]
    fn undo_move() {
        let (_t, w, trash) = setup();
        fixture(&w);
        roundtrip(&w, &trash, || {
            let out = move_items(&[w.join("a.txt"), w.join("dir")], &w.join("dest"), &trash);
            assert!(out.is_ok());
            out.record.unwrap()
        });
    }

    #[test]
    fn undo_rename() {
        let (_t, w, trash) = setup();
        fixture(&w);
        roundtrip(&w, &trash, || {
            rename(&w.join("dir"), "renamed").unwrap().unwrap()
        });
    }

    #[test]
    fn undo_mkdir() {
        let (_t, w, trash) = setup();
        fixture(&w);
        roundtrip(&w, &trash, || create_dir(&w, "New Folder").unwrap());
    }

    #[test]
    fn undo_trash() {
        let (_t, w, trash) = setup();
        fixture(&w);
        roundtrip(&w, &trash, || {
            let out = trash_items(&[w.join("a.txt"), w.join("dir")], &trash);
            assert!(out.is_ok());
            out.record.unwrap()
        });
    }

    #[test]
    fn undo_mkdir_refuses_non_empty_folder() {
        let (_t, w, trash) = setup();
        let mut stack = UndoStack::default();
        stack.push(create_dir(&w, "New").unwrap());
        fs::write(w.join("New/file"), "keep me").unwrap();
        let step = stack.undo(&trash).unwrap();
        assert!(matches!(step.errors[0].error, CoreError::NotEmpty(_)));
        assert_eq!(fs::read_to_string(w.join("New/file")).unwrap(), "keep me");
        assert!(!stack.can_undo() && !stack.can_redo());
    }

    #[test]
    fn undo_trash_never_overwrites_new_file() {
        let (_t, w, trash) = setup();
        fs::write(w.join("a.txt"), "old").unwrap();
        let mut stack = UndoStack::default();
        stack.push(trash_items(&[w.join("a.txt")], &trash).record.unwrap());
        fs::write(w.join("a.txt"), "new").unwrap();
        let step = stack.undo(&trash).unwrap();
        assert!(matches!(step.errors[0].error, CoreError::AlreadyExists(_)));
        assert_eq!(fs::read_to_string(w.join("a.txt")).unwrap(), "new");
    }

    #[test]
    fn stack_labels_limit_and_redo_clearing() {
        let (_t, w, trash) = setup();
        let mut stack = UndoStack::new(2);
        stack.push(create_dir(&w, "1").unwrap());
        stack.push(create_dir(&w, "2").unwrap());
        stack.push(rename(&w.join("2"), "two").unwrap().unwrap());
        assert_eq!(stack.undo_label(), Some("Rename"));

        stack.undo(&trash).unwrap();
        assert_eq!(stack.redo_label(), Some("Rename"));
        stack.undo(&trash).unwrap();
        // Limit 2: "New Folder 1" sudah terbuang.
        assert!(stack.undo(&trash).is_none());
        assert!(w.join("1").exists());

        stack.push(create_dir(&w, "3").unwrap());
        assert!(!stack.can_redo());

        let label = trash_items(&[w.join("1"), w.join("3")], &trash)
            .record
            .unwrap()
            .label();
        assert_eq!(label, "Move 2 items to Trash");
    }

    #[test]
    fn undo_batch_of_mkdir_and_moves() {
        let (_t, w, trash) = setup();
        fixture(&w);
        roundtrip(&w, &trash, || {
            let mut steps = vec![create_dir(&w, "Docs").unwrap()];
            steps.push(
                move_items(&[w.join("a.txt")], &w.join("Docs"), &trash)
                    .record
                    .unwrap(),
            );
            steps.push(
                move_items(&[w.join("dir")], &w.join("dest"), &trash)
                    .record
                    .unwrap(),
            );
            UndoRecord::Batch {
                label: "Organize".into(),
                steps,
            }
        });
    }
}
