//! State satu panel browser: folder, isi, sort, seleksi, dan history. Tanpa I/O.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::history::History;
use crate::node::FsNode;
use crate::sort::{SortKey, SortSpec, sort_nodes};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectMode {
    /// Klik biasa: hanya item ini.
    Replace,
    /// Cmd+klik: tambah/hapus item ini.
    Toggle,
    /// Shift+klik: rentang dari anchor.
    Extend,
}

/// Cara isi folder ditampilkan (seperti Finder: ⌘1–⌘4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    Icons,
    #[default]
    List,
    Columns,
    Gallery,
}

impl ViewMode {
    pub const ALL: [ViewMode; 4] = [Self::Icons, Self::List, Self::Columns, Self::Gallery];

    pub fn label(self) -> &'static str {
        match self {
            Self::Icons => "as Icons",
            Self::List => "as List",
            Self::Columns => "as Columns",
            Self::Gallery => "as Gallery",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    Loading,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct PaneState {
    history: History,
    nodes: Vec<FsNode>,
    sort: SortSpec,
    selected: HashSet<PathBuf>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    load: LoadState,
    /// Path yang dipilih setelah listing berikutnya tiba (mis. folder asal setelah "Up").
    pending_select: Vec<PathBuf>,
    generation: u64,
    mode: ViewMode,
}

impl PaneState {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            history: History::new(dir),
            nodes: Vec::new(),
            sort: SortSpec::default(),
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            load: LoadState::Loading,
            pending_select: Vec::new(),
            generation: 0,
            mode: ViewMode::default(),
        }
    }

    pub fn mode(&self) -> ViewMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: ViewMode) {
        self.mode = mode;
    }

    pub fn dir(&self) -> &Path {
        self.history.current()
    }
    pub fn nodes(&self) -> &[FsNode] {
        &self.nodes
    }
    pub fn sort(&self) -> SortSpec {
        self.sort
    }
    pub fn load_state(&self) -> &LoadState {
        &self.load
    }
    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn history(&self) -> &History {
        &self.history
    }
    pub fn selection_len(&self) -> usize {
        self.selected.len()
    }

    pub fn is_selected(&self, ix: usize) -> bool {
        self.nodes
            .get(ix)
            .is_some_and(|n| self.selected.contains(&n.path))
    }

    pub fn cursor_node(&self) -> Option<&FsNode> {
        self.cursor.and_then(|ix| self.nodes.get(ix))
    }

    /// Path terpilih sesuai urutan tampilan.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.nodes
            .iter()
            .filter(|n| self.selected.contains(&n.path))
            .map(|n| n.path.clone())
            .collect()
    }

    // ---- Navigasi -------------------------------------------------------------------------

    fn begin_load(&mut self) {
        self.generation += 1;
        self.load = LoadState::Loading;
    }

    fn reset_for_new_dir(&mut self) {
        self.nodes.clear();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.pending_select.clear();
        self.begin_load();
    }

    /// Mengembalikan true jika folder berubah (perlu scan).
    pub fn navigate(&mut self, path: impl Into<PathBuf>) -> bool {
        if self.history.navigate(path) {
            self.reset_for_new_dir();
            true
        } else {
            false
        }
    }

    pub fn go_back(&mut self) -> bool {
        let from = self.dir().to_path_buf();
        if self.history.back().is_some() {
            self.reset_for_new_dir();
            self.pending_select = vec![from];
            true
        } else {
            false
        }
    }

    pub fn go_forward(&mut self) -> bool {
        if self.history.forward().is_some() {
            self.reset_for_new_dir();
            true
        } else {
            false
        }
    }

    pub fn go_up(&mut self) -> bool {
        let from = self.dir().to_path_buf();
        let Some(parent) = from.parent().map(Path::to_path_buf) else {
            return false;
        };
        let changed = self.navigate(parent);
        if changed {
            self.pending_select = vec![from];
        }
        changed
    }

    /// Baca ulang folder yang sama; seleksi dipertahankan berdasarkan path.
    pub fn reload(&mut self) {
        self.begin_load();
    }

    /// Pilih `paths` setelah listing berikutnya tiba.
    pub fn select_after_load(&mut self, paths: Vec<PathBuf>) {
        self.pending_select = paths;
    }

    /// Pasang hasil scan. Diabaikan (false) jika sudah basi.
    pub fn apply_listing(&mut self, generation: u64, mut nodes: Vec<FsNode>) -> bool {
        if generation != self.generation {
            return false;
        }
        let cursor_path = self.cursor_node().map(|n| n.path.clone());
        sort_nodes(&mut nodes, self.sort);
        self.nodes = nodes;
        self.load = LoadState::Ready;

        let pending = std::mem::take(&mut self.pending_select);
        if pending.is_empty() {
            self.selected
                .retain(|p| self.nodes.iter().any(|n| &n.path == p));
            self.cursor = cursor_path
                .and_then(|p| self.index_of(&p))
                .or_else(|| self.selected_first_index());
        } else {
            self.selected = pending
                .iter()
                .filter(|p| self.index_of(p).is_some())
                .cloned()
                .collect();
            self.cursor = pending.iter().find_map(|p| self.index_of(p));
        }
        if self.cursor.is_none() && !self.nodes.is_empty() {
            self.cursor = Some(0);
        }
        self.anchor = self.cursor;
        true
    }

    pub fn fail_listing(&mut self, generation: u64, message: String) -> bool {
        if generation != self.generation {
            return false;
        }
        self.nodes.clear();
        self.selected.clear();
        self.cursor = None;
        self.load = LoadState::Failed(message);
        true
    }

    pub fn rebase(&mut self, from: &Path, to: &Path) {
        self.history.rebase(from, to);
    }

    // ---- Sort & seleksi -------------------------------------------------------------------

    pub fn sort_by(&mut self, key: SortKey) {
        self.set_sort(self.sort.toggled(key));
    }

    pub fn set_sort(&mut self, sort: SortSpec) {
        let cursor_path = self.cursor_node().map(|n| n.path.clone());
        self.sort = sort;
        sort_nodes(&mut self.nodes, sort);
        self.cursor = cursor_path.and_then(|p| self.index_of(&p));
        self.anchor = self.cursor;
    }

    fn index_of(&self, path: &Path) -> Option<usize> {
        self.nodes.iter().position(|n| n.path == path)
    }

    fn selected_first_index(&self) -> Option<usize> {
        self.nodes
            .iter()
            .position(|n| self.selected.contains(&n.path))
    }

    pub fn click(&mut self, ix: usize, mode: SelectMode) {
        let Some(node) = self.nodes.get(ix) else {
            return;
        };
        match mode {
            SelectMode::Replace => {
                self.selected.clear();
                self.selected.insert(node.path.clone());
                self.anchor = Some(ix);
            }
            SelectMode::Toggle => {
                if !self.selected.remove(&node.path) {
                    self.selected.insert(node.path.clone());
                }
                self.anchor = Some(ix);
            }
            SelectMode::Extend => self.select_range_to(ix),
        }
        self.cursor = Some(ix);
    }

    fn select_range_to(&mut self, ix: usize) {
        let anchor = self
            .anchor
            .unwrap_or(ix)
            .min(self.nodes.len().saturating_sub(1));
        let (lo, hi) = if anchor <= ix {
            (anchor, ix)
        } else {
            (ix, anchor)
        };
        self.selected = self.nodes[lo..=hi].iter().map(|n| n.path.clone()).collect();
    }

    /// Gerakkan kursor (↑/↓). `extend` = Shift.
    pub fn move_cursor(&mut self, delta: isize, extend: bool) {
        if self.nodes.is_empty() {
            return;
        }
        let last = self.nodes.len() - 1;
        let next = match self.cursor {
            None if delta >= 0 => 0,
            None => last,
            Some(c) => c.saturating_add_signed(delta).min(last),
        };
        self.jump_to(next, extend);
    }

    /// Home/End.
    pub fn move_to_edge(&mut self, end: bool, extend: bool) {
        if self.nodes.is_empty() {
            return;
        }
        let ix = if end { self.nodes.len() - 1 } else { 0 };
        self.jump_to(ix, extend);
    }

    fn jump_to(&mut self, ix: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = self.cursor.or(Some(ix));
            }
            self.select_range_to(ix);
            self.cursor = Some(ix);
        } else {
            self.click(ix, SelectMode::Replace);
        }
    }

    pub fn select_all(&mut self) {
        self.selected = self.nodes.iter().map(|n| n.path.clone()).collect();
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::FileKind;

    fn n(name: &str, dir: bool) -> FsNode {
        FsNode {
            path: PathBuf::from("/d").join(name),
            name: name.into(),
            size: 0,
            modified: None,
            kind: if dir {
                FileKind::Folder
            } else {
                FileKind::Text
            },
            is_dir: dir,
            is_symlink: false,
            hidden: false,
            cloud: Default::default(),
        }
    }

    fn loaded(names: &[&str]) -> PaneState {
        let mut p = PaneState::new("/d");
        let g = p.generation();
        p.apply_listing(g, names.iter().map(|s| n(s, false)).collect());
        p
    }

    fn sel(p: &PaneState) -> Vec<String> {
        p.selected_paths()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn listing_sorts_and_places_cursor() {
        let p = loaded(&["b", "a", "c"]);
        assert_eq!(p.nodes()[0].name, "a");
        assert_eq!(p.cursor(), Some(0));
        assert_eq!(p.load_state(), &LoadState::Ready);
        assert!(sel(&p).is_empty());
    }

    #[test]
    fn stale_listing_is_ignored() {
        let mut p = PaneState::new("/d");
        let old = p.generation();
        p.reload();
        assert!(!p.apply_listing(old, vec![n("x", false)]));
        assert!(p.nodes().is_empty());
        assert_eq!(p.load_state(), &LoadState::Loading);
    }

    #[test]
    fn click_modes() {
        let mut p = loaded(&["a", "b", "c", "d"]);
        p.click(1, SelectMode::Replace);
        assert_eq!(sel(&p), ["b"]);
        p.click(3, SelectMode::Extend);
        assert_eq!(sel(&p), ["b", "c", "d"]);
        p.click(2, SelectMode::Toggle);
        assert_eq!(sel(&p), ["b", "d"]);
        p.click(0, SelectMode::Extend);
        assert_eq!(sel(&p), ["a", "b", "c"]);
        p.click(0, SelectMode::Replace);
        assert_eq!(sel(&p), ["a"]);
    }

    #[test]
    fn keyboard_moves_and_extends() {
        let mut p = loaded(&["a", "b", "c", "d"]);
        p.move_cursor(1, false);
        assert_eq!((p.cursor(), sel(&p)), (Some(1), vec!["b".to_string()]));
        p.move_cursor(1, true);
        p.move_cursor(1, true);
        assert_eq!(sel(&p), ["b", "c", "d"]);
        p.move_cursor(10, false);
        assert_eq!((p.cursor(), sel(&p)), (Some(3), vec!["d".to_string()]));
        p.move_cursor(-10, false);
        assert_eq!(p.cursor(), Some(0));
        p.move_to_edge(true, true);
        assert_eq!(sel(&p).len(), 4);
        p.select_all();
        assert_eq!(p.selection_len(), 4);
    }

    #[test]
    fn reload_keeps_selection_by_path() {
        let mut p = loaded(&["a", "b", "c"]);
        p.click(1, SelectMode::Replace);
        p.click(2, SelectMode::Toggle);
        p.reload();
        let g = p.generation();
        // "b" hilang, "0" baru di depan.
        p.apply_listing(g, vec![n("0", false), n("a", false), n("c", false)]);
        assert_eq!(sel(&p), ["c"]);
        assert_eq!(p.cursor_node().unwrap().name, "c");
    }

    #[test]
    fn up_selects_child_and_back_forward() {
        let mut p = PaneState::new("/d/sub");
        assert!(p.go_up());
        assert_eq!(p.dir(), Path::new("/d"));
        let g = p.generation();
        p.apply_listing(g, vec![n("a", false), n("sub", true)]);
        assert_eq!(p.cursor_node().unwrap().name, "sub");
        assert_eq!(sel(&p), ["sub"]);

        assert!(p.go_back());
        assert_eq!(p.dir(), Path::new("/d/sub"));
        assert!(p.go_forward());
        assert_eq!(p.dir(), Path::new("/d"));
        assert!(!p.go_forward());
        assert!(!p.navigate("/d"));
    }

    #[test]
    fn sort_keeps_cursor_item() {
        let mut p = loaded(&["a", "b", "c"]);
        p.click(0, SelectMode::Replace);
        p.sort_by(SortKey::Name); // jadi descending
        assert_eq!(p.nodes()[0].name, "c");
        assert_eq!(p.cursor_node().unwrap().name, "a");
    }

    #[test]
    fn failed_listing() {
        let mut p = PaneState::new("/gone");
        let g = p.generation();
        assert!(p.fail_listing(g, "missing".into()));
        assert_eq!(p.load_state(), &LoadState::Failed("missing".into()));
    }
}
