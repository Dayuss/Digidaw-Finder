use std::path::{Path, PathBuf};

use crate::error::{IoContext, Result};
use crate::node::FsNode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListOptions {
    pub show_hidden: bool,
}

/// Entri yang dilewati karena tidak bisa dibaca.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedEntry {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct Listing {
    pub nodes: Vec<FsNode>,
    pub skipped: Vec<SkippedEntry>,
}

/// Daftar isi satu folder (tidak rekursif, tidak diurutkan).
///
/// Gagal hanya jika folder itu sendiri tidak bisa dibaca; entri yang rusak dicatat di
/// [`Listing::skipped`].
pub fn list_dir(dir: &Path, opts: &ListOptions) -> Result<Listing> {
    let mut listing = Listing::default();
    for entry in std::fs::read_dir(dir).ctx("read folder", dir)? {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                listing.skipped.push(SkippedEntry {
                    path: dir.to_path_buf(),
                    reason: err.to_string(),
                });
                continue;
            }
        };
        let path = entry.path();
        match FsNode::from_path(&path) {
            Ok(node) if node.hidden && !opts.show_hidden => {}
            Ok(node) => listing.nodes.push(node),
            Err(err) => listing.skipped.push(SkippedEntry {
                path,
                reason: err.to_string(),
            }),
        }
    }
    Ok(listing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(l: &Listing) -> Vec<String> {
        let mut v: Vec<_> = l.nodes.iter().map(|n| n.name.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn lists_files_dirs_links_and_respects_hidden() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::write(p.join("a.txt"), b"a").unwrap();
        fs::create_dir(p.join("sub")).unwrap();
        fs::write(p.join("sub/inner.txt"), b"x").unwrap();
        fs::write(p.join(".hidden"), b"").unwrap();
        std::os::unix::fs::symlink(p.join("sub"), p.join("link")).unwrap();
        std::os::unix::fs::symlink(p.join("nope"), p.join("broken")).unwrap();

        let l = list_dir(p, &ListOptions::default()).unwrap();
        assert_eq!(names(&l), ["a.txt", "broken", "link", "sub"]);
        assert!(l.skipped.is_empty());

        let l = list_dir(p, &ListOptions { show_hidden: true }).unwrap();
        assert_eq!(names(&l), [".hidden", "a.txt", "broken", "link", "sub"]);
    }

    #[test]
    fn missing_folder_is_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(list_dir(&tmp.path().join("missing"), &ListOptions::default()).is_err());
    }
}
