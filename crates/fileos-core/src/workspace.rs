//! Workspace: halaman proyek berisi referensi ke folder/file dari mana saja (Mac, iCloud Drive,
//! drive eksternal). Hanya path yang disimpan; file asli tidak pernah disalin atau dipindah.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceItem {
    pub path: PathBuf,
}

impl WorkspaceItem {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub name: String,
    #[serde(default)]
    pub items: Vec<WorkspaceItem>,
}

impl Workspace {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            items: Vec::new(),
        }
    }

    /// Tambah referensi; path yang sudah ada diabaikan. Mengembalikan jumlah yang ditambahkan.
    pub fn add<I: IntoIterator<Item = PathBuf>>(&mut self, paths: I) -> usize {
        let mut added = 0;
        for path in paths {
            if !self.items.iter().any(|i| i.path == path) {
                self.items.push(WorkspaceItem { path });
                added += 1;
            }
        }
        added
    }

    pub fn remove(&mut self, index: usize) -> Option<WorkspaceItem> {
        (index < self.items.len()).then(|| self.items.remove(index))
    }
}

/// Ketersediaan sebuah referensi saat ini.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemStatus {
    Available {
        is_dir: bool,
    },
    /// Path ada di volume yang sedang tidak terpasang.
    VolumeMissing(String),
    Missing,
}

/// Periksa status `path`. `volumes_root` biasanya `/Volumes` (parameter untuk test).
pub fn item_status(path: &Path, volumes_root: &Path) -> ItemStatus {
    if let Ok(meta) = std::fs::metadata(path) {
        return ItemStatus::Available {
            is_dir: meta.is_dir(),
        };
    }
    if let Ok(rest) = path.strip_prefix(volumes_root)
        && let Some(Component::Normal(volume)) = rest.components().next()
        && !volumes_root.join(volume).exists()
    {
        return ItemStatus::VolumeMissing(volume.to_string_lossy().into_owned());
    }
    ItemStatus::Missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn add_dedupes_and_remove() {
        let mut w = Workspace::new("Thesis");
        assert_eq!(w.add(vec!["/a".into(), "/b".into(), "/a".into()]), 2);
        assert_eq!(w.add(vec!["/b".into()]), 0);
        assert_eq!(w.remove(0).map(|i| i.path), Some(PathBuf::from("/a")));
        assert!(w.remove(5).is_none());
        assert_eq!(w.items.len(), 1);
        assert_eq!(w.items[0].name(), "b");
    }

    #[test]
    fn status_available_missing_and_unmounted_volume() {
        let tmp = tempfile::tempdir().unwrap();
        let vols = tmp.path().join("Volumes");
        fs::create_dir_all(vols.join("Backup/Projects")).unwrap();
        let file = tmp.path().join("notes.txt");
        fs::write(&file, "x").unwrap();

        assert_eq!(
            item_status(&file, &vols),
            ItemStatus::Available { is_dir: false }
        );
        assert_eq!(
            item_status(&vols.join("Backup/Projects"), &vols),
            ItemStatus::Available { is_dir: true }
        );
        // Volume terpasang tapi folder sudah tidak ada.
        assert_eq!(
            item_status(&vols.join("Backup/Gone"), &vols),
            ItemStatus::Missing
        );
        // Volume tidak terpasang.
        assert_eq!(
            item_status(&vols.join("Travel SSD/Photos"), &vols),
            ItemStatus::VolumeMissing("Travel SSD".into())
        );
        assert_eq!(
            item_status(&tmp.path().join("nope"), &vols),
            ItemStatus::Missing
        );
    }
}
