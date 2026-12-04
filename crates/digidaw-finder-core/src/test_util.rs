use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::DirTrash;

/// (tempdir, folder kerja, trash) dengan trash di luar folder kerja.
pub(crate) fn setup() -> (tempfile::TempDir, PathBuf, DirTrash) {
    let tmp = tempfile::tempdir().unwrap();
    // canonicalize: /var → /private/var di macOS.
    let root = tmp.path().canonicalize().unwrap();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let trash = DirTrash::new(root.join("Trash")).unwrap();
    (tmp, work, trash)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Dir,
    File(Vec<u8>),
    Link(PathBuf),
}

/// Snapshot rekursif isi folder: path relatif → isi.
pub(crate) fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Entry> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Entry>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(root).unwrap().to_path_buf();
            let m = p.symlink_metadata().unwrap();
            if m.file_type().is_symlink() {
                let target = fs::read_link(&p).unwrap();
                out.insert(rel, Entry::Link(target));
            } else if m.is_dir() {
                out.insert(rel, Entry::Dir);
                walk(root, &p, out);
            } else {
                out.insert(rel, Entry::File(fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

pub(crate) fn dir_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}
