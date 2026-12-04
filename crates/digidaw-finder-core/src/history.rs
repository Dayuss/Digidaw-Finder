use std::path::{Path, PathBuf};

const DEFAULT_LIMIT: usize = 200;

/// Riwayat navigasi kembali/maju untuk satu panel.
#[derive(Debug, Clone)]
pub struct History {
    back: Vec<PathBuf>,
    current: PathBuf,
    forward: Vec<PathBuf>,
    limit: usize,
}

impl History {
    pub fn new(current: impl Into<PathBuf>) -> Self {
        Self {
            back: Vec::new(),
            current: current.into(),
            forward: Vec::new(),
            limit: DEFAULT_LIMIT,
        }
    }

    pub fn current(&self) -> &Path {
        &self.current
    }

    /// Pindah ke folder baru. Mengembalikan false jika sama dengan folder saat ini.
    pub fn navigate(&mut self, path: impl Into<PathBuf>) -> bool {
        let path = path.into();
        if path == self.current {
            return false;
        }
        let prev = std::mem::replace(&mut self.current, path);
        self.back.push(prev);
        if self.back.len() > self.limit {
            self.back.remove(0);
        }
        self.forward.clear();
        true
    }

    pub fn back(&mut self) -> Option<&Path> {
        let prev = self.back.pop()?;
        let cur = std::mem::replace(&mut self.current, prev);
        self.forward.push(cur);
        Some(&self.current)
    }

    pub fn forward(&mut self) -> Option<&Path> {
        let next = self.forward.pop()?;
        let cur = std::mem::replace(&mut self.current, next);
        self.back.push(cur);
        Some(&self.current)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Perbarui path di seluruh riwayat setelah folder di-rename/dipindah.
    pub fn rebase(&mut self, from: &Path, to: &Path) {
        let fix = |p: &mut PathBuf| {
            if let Ok(rest) = p.strip_prefix(from) {
                *p = to.join(rest);
            }
        };
        self.back.iter_mut().for_each(fix);
        self.forward.iter_mut().for_each(fix);
        fix(&mut self.current);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_forward_and_branching() {
        let mut h = History::new("/a");
        assert!(!h.can_go_back());
        assert!(h.navigate("/b"));
        assert!(h.navigate("/c"));
        assert!(!h.navigate("/c"));

        assert_eq!(h.back(), Some(Path::new("/b")));
        assert_eq!(h.back(), Some(Path::new("/a")));
        assert_eq!(h.back(), None);
        assert_eq!(h.forward(), Some(Path::new("/b")));
        assert!(h.can_go_forward());

        // Navigasi baru menghapus riwayat maju.
        h.navigate("/x");
        assert!(!h.can_go_forward());
        assert_eq!(h.back(), Some(Path::new("/b")));
    }

    #[test]
    fn rebase_after_rename() {
        let mut h = History::new("/p/old");
        h.navigate("/p/old/sub");
        h.navigate("/q");
        h.rebase(Path::new("/p/old"), Path::new("/p/new"));
        assert_eq!(h.back(), Some(Path::new("/p/new/sub")));
        assert_eq!(h.back(), Some(Path::new("/p/new")));
    }
}
