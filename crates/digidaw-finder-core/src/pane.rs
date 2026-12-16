//! State satu panel browser: folder, isi, sort, seleksi, dan history. Tanpa I/O.

use std::collections::{HashMap, HashSet};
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

/// Batas kedalaman tree (pengaman terhadap symlink yang melingkar).
pub const MAX_TREE_DEPTH: usize = 32;

#[derive(Debug, Clone)]
pub struct PaneState {
    history: History,
    /// Baris yang ditampilkan. Mode List: tree yang diratakan (root + isi folder yang terbuka);
    /// mode lain: sama dengan `roots`.
    nodes: Vec<FsNode>,
    /// Kedalaman tiap baris di `nodes` (0 = langsung di folder panel).
    depths: Vec<u16>,
    /// Isi folder panel (hasil scan, sudah diurutkan).
    roots: Vec<FsNode>,
    /// Folder yang dibuka di tree (mode List). Tetap diingat saat induknya ditutup.
    expanded: HashSet<PathBuf>,
    /// Isi folder yang sudah dibaca untuk tree.
    children: HashMap<PathBuf, Vec<FsNode>>,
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
            depths: Vec::new(),
            roots: Vec::new(),
            expanded: HashSet::new(),
            children: HashMap::new(),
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
        if self.mode != mode {
            self.mode = mode;
            self.rebuild();
        }
    }

    /// Kedalaman baris `ix` di tree (0 di luar mode List).
    pub fn depth(&self, ix: usize) -> usize {
        self.depths.get(ix).copied().unwrap_or(0) as usize
    }

    pub fn is_expanded(&self, path: &Path) -> bool {
        self.mode == ViewMode::List && self.expanded.contains(path)
    }

    /// Isi folder panel saja (tanpa isi folder yang dibuka di tree).
    pub fn listing(&self) -> &[FsNode] {
        &self.roots
    }

    /// Folder terbuka yang isinya perlu dibaca (ulang), terurut agar induk lebih dulu.
    pub fn expanded_dirs(&self) -> Vec<PathBuf> {
        if self.mode != ViewMode::List {
            return Vec::new();
        }
        let mut v: Vec<PathBuf> = self.expanded.iter().cloned().collect();
        v.sort();
        v
    }

    /// Buka folder di baris `ix`. Mengembalikan folder yang isinya perlu dibaca.
    pub fn expand(&mut self, ix: usize) -> Option<PathBuf> {
        let node = self.nodes.get(ix)?;
        if self.mode != ViewMode::List
            || !node.is_navigable()
            || self.depth(ix) + 1 >= MAX_TREE_DEPTH
        {
            return None;
        }
        let path = node.path.clone();
        if !self.expanded.insert(path.clone()) {
            return None;
        }
        self.rebuild();
        // Selalu baca ulang: isi yang diingat mungkin sudah berubah.
        Some(path)
    }

    /// Tutup folder di baris `ix`. Jika baris bukan folder terbuka, kursor pindah ke induknya
    /// (seperti ← di tree). Mengembalikan true jika ada yang berubah.
    pub fn collapse(&mut self, ix: usize) -> bool {
        let Some(node) = self.nodes.get(ix) else {
            return false;
        };
        let path = node.path.clone();
        if self.mode == ViewMode::List && self.expanded.remove(&path) {
            self.rebuild();
            return true;
        }
        let depth = self.depth(ix);
        if depth == 0 {
            return false;
        }
        match (0..ix).rev().find(|&i| self.depth(i) < depth) {
            Some(parent) => {
                self.click(parent, SelectMode::Replace);
                true
            }
            None => false,
        }
    }

    /// Buka/tutup (klik segitiga). Mengembalikan folder yang perlu dibaca.
    pub fn toggle_expanded(&mut self, ix: usize) -> Option<PathBuf> {
        let path = self.nodes.get(ix)?.path.clone();
        if self.expanded.contains(&path) {
            self.collapse(ix);
            None
        } else {
            self.expand(ix)
        }
    }

    /// Pasang isi folder `dir` untuk tree. Diabaikan jika basi atau folder sudah ditutup.
    pub fn apply_children(
        &mut self,
        generation: u64,
        dir: &Path,
        result: Result<Vec<FsNode>, String>,
    ) -> bool {
        if generation != self.generation || !self.expanded.contains(dir) {
            return false;
        }
        match result {
            Ok(mut nodes) => {
                sort_nodes(&mut nodes, self.sort);
                self.children.insert(dir.to_path_buf(), nodes);
            }
            // Tidak bisa dibaca (mis. izin): tutup lagi.
            Err(_) => {
                self.expanded.remove(dir);
                self.children.remove(dir);
            }
        }
        self.rebuild();
        true
    }

    /// Susun ulang `nodes` dari `roots` + folder terbuka; kursor & seleksi dipertahankan
    /// berdasarkan path. Kursor yang tersembunyi (induknya ditutup) pindah ke induk itu.
    fn rebuild(&mut self) {
        let cursor_path = self.cursor_node().map(|n| n.path.clone());
        let mut nodes = Vec::with_capacity(self.roots.len());
        let mut depths = Vec::with_capacity(self.roots.len());
        if self.mode == ViewMode::List && !self.expanded.is_empty() {
            self.flatten(&self.roots, 0, &mut nodes, &mut depths);
        } else {
            nodes = self.roots.clone();
            depths = vec![0; nodes.len()];
        }
        self.nodes = nodes;
        self.depths = depths;
        self.selected
            .retain(|p| self.nodes.iter().any(|n| &n.path == p));
        self.cursor = cursor_path.and_then(|p| {
            self.index_of(&p).or_else(|| {
                // Leluhur terdekat yang masih terlihat.
                p.ancestors().skip(1).find_map(|a| self.index_of(a))
            })
        });
        if self.cursor.is_none() && !self.nodes.is_empty() && self.load == LoadState::Ready {
            self.cursor = Some(0);
        }
        self.anchor = self.cursor;
    }

    fn flatten(&self, level: &[FsNode], depth: u16, out: &mut Vec<FsNode>, depths: &mut Vec<u16>) {
        for n in level {
            out.push(n.clone());
            depths.push(depth);
            if (depth as usize) + 1 < MAX_TREE_DEPTH
                && self.expanded.contains(&n.path)
                && let Some(kids) = self.children.get(&n.path)
            {
                self.flatten(kids, depth + 1, out, depths);
            }
        }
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
        self.depths.clear();
        self.roots.clear();
        self.expanded.clear();
        self.children.clear();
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
        // Folder terbuka yang sudah tidak ada lagi dilupakan.
        let gone: Vec<PathBuf> = self
            .expanded
            .iter()
            .filter(|p| p.parent() == Some(self.dir()) && !nodes.iter().any(|n| &n.path == *p))
            .cloned()
            .collect();
        for p in gone {
            self.expanded.retain(|e| !e.starts_with(&p));
            self.children.retain(|e, _| !e.starts_with(&p));
        }
        self.roots = nodes;
        self.load = LoadState::Ready;
        self.cursor = None;
        self.rebuild();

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
        self.depths.clear();
        self.roots.clear();
        self.selected.clear();
        self.cursor = None;
        self.load = LoadState::Failed(message);
        true
    }

    pub fn rebase(&mut self, from: &Path, to: &Path) {
        self.history.rebase(from, to);
        // Folder terbuka yang di-rename/dipindah tetap terbuka di lokasi barunya.
        let moved = |p: &PathBuf| match p.strip_prefix(from) {
            Ok(rest) => to.join(rest),
            Err(_) => p.clone(),
        };
        self.expanded = self.expanded.iter().map(moved).collect();
        self.children = std::mem::take(&mut self.children)
            .into_iter()
            .map(|(k, v)| (moved(&k), v))
            .collect();
    }

    // ---- Sort & seleksi -------------------------------------------------------------------

    pub fn sort_by(&mut self, key: SortKey) {
        self.set_sort(self.sort.toggled(key));
    }

    pub fn set_sort(&mut self, sort: SortSpec) {
        self.sort = sort;
        sort_nodes(&mut self.roots, sort);
        for kids in self.children.values_mut() {
            sort_nodes(kids, sort);
        }
        self.rebuild();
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

    /// Typeahead: nama pertama berawalan `prefix`, atau yang terdekat secara abjad.
    pub fn type_select(&mut self, prefix: &str) -> bool {
        let want = prefix.to_lowercase();
        let names = || self.nodes.iter().map(|n| n.name.to_lowercase()).enumerate();
        let hit = names()
            .find(|(_, n)| n.starts_with(&want))
            .or_else(|| {
                names()
                    .filter(|(_, n)| *n > want)
                    .min_by(|a, b| a.1.cmp(&b.1))
            })
            .map(|(ix, _)| ix);
        match hit {
            Some(ix) => {
                self.click(ix, SelectMode::Replace);
                true
            }
            None => false,
        }
    }

    /// Rubber-band: seleksi = `keep` ditambah item di `indices`.
    pub fn select_band(&mut self, indices: &[usize], keep: &[PathBuf]) {
        self.selected = keep.iter().cloned().collect();
        for &ix in indices {
            if let Some(n) = self.nodes.get(ix) {
                self.selected.insert(n.path.clone());
            }
        }
        if let (Some(&first), Some(&last)) = (indices.first(), indices.last())
            && last < self.nodes.len()
        {
            self.anchor = Some(first);
            self.cursor = Some(last);
        }
    }

    /// Pindahkan kursor tanpa mengubah seleksi.
    pub fn set_cursor(&mut self, ix: usize) {
        if ix < self.nodes.len() {
            self.cursor = Some(ix);
        }
    }

    /// Dipakai saat ganti tab: generasi harus tetap naik agar hasil scan tab lama ditolak.
    pub fn continue_generation(&mut self, after: u64) {
        self.generation = after;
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

    fn child(parent: &str, name: &str, dir: bool) -> FsNode {
        let mut node = n(name, dir);
        node.path = PathBuf::from(parent).join(name);
        node
    }

    fn rows(p: &PaneState) -> Vec<String> {
        (0..p.nodes().len())
            .map(|i| format!("{}{}", "  ".repeat(p.depth(i)), p.nodes()[i].name))
            .collect()
    }

    #[test]
    fn tree_expand_collapse() {
        let mut p = PaneState::new("/d");
        let g = p.generation();
        p.apply_listing(g, vec![n("b.txt", false), n("a", true)]);
        assert_eq!(rows(&p), ["a", "b.txt"]);
        // File tidak bisa dibuka; folder meminta scan isinya.
        assert_eq!(p.expand(1), None);
        assert_eq!(p.expand(0), Some(PathBuf::from("/d/a")));
        assert!(p.is_expanded(Path::new("/d/a")));
        assert_eq!(rows(&p), ["a", "b.txt"], "children not loaded yet");
        // Hasil basi diabaikan.
        assert!(!p.apply_children(g + 9, Path::new("/d/a"), Ok(vec![])));
        p.apply_children(
            g,
            Path::new("/d/a"),
            Ok(vec![
                child("/d/a", "y.txt", false),
                child("/d/a", "x.txt", false),
                child("/d/a", "sub", true),
            ]),
        );
        assert_eq!(rows(&p), ["a", "  sub", "  x.txt", "  y.txt", "b.txt"]);

        // Nested: buka sub.
        assert_eq!(p.expand(1), Some(PathBuf::from("/d/a/sub")));
        p.apply_children(
            g,
            Path::new("/d/a/sub"),
            Ok(vec![child("/d/a/sub", "deep.md", false)]),
        );
        assert_eq!(
            rows(&p),
            ["a", "  sub", "    deep.md", "  x.txt", "  y.txt", "b.txt"]
        );

        // ← pada anak: kursor ke induk. ← pada folder terbuka: ditutup; seleksi anak hilang.
        p.click(2, SelectMode::Replace);
        assert!(p.collapse(2));
        assert_eq!(p.cursor_node().unwrap().name, "sub");
        p.click(2, SelectMode::Toggle);
        p.click(0, SelectMode::Replace);
        p.click(3, SelectMode::Toggle);
        assert!(p.collapse(0));
        assert_eq!(rows(&p), ["a", "b.txt"]);
        assert_eq!(sel(&p), ["a"], "hidden children are deselected");

        // Dibuka lagi: isi dan sub yang terbuka diingat.
        p.toggle_expanded(0);
        assert_eq!(rows(&p).len(), 6);

        // Sort berlaku di setiap level (folder tetap di atas).
        p.sort_by(SortKey::Name);
        assert_eq!(
            rows(&p),
            ["a", "  sub", "    deep.md", "  y.txt", "  x.txt", "b.txt"]
        );
        p.sort_by(SortKey::Name);

        // Mode lain menampilkan folder panel saja; kembali ke List memulihkan tree.
        p.set_mode(ViewMode::Icons);
        assert_eq!(rows(&p), ["a", "b.txt"]);
        assert!(p.expanded_dirs().is_empty());
        p.set_mode(ViewMode::List);
        assert_eq!(rows(&p).len(), 6);
        assert_eq!(p.listing().len(), 2);

        // Rename folder terbuka: tetap terbuka di path baru.
        p.rebase(Path::new("/d/a"), Path::new("/d/z"));
        assert!(p.is_expanded(Path::new("/d/z")) && p.is_expanded(Path::new("/d/z/sub")));

        // Pindah folder: tree dikosongkan.
        p.navigate("/e");
        assert!(p.expanded_dirs().is_empty());
    }

    #[test]
    fn tree_forgets_deleted_folders_and_unreadable() {
        let mut p = PaneState::new("/d");
        let g = p.generation();
        p.apply_listing(g, vec![n("a", true), n("b", true)]);
        p.expand(0);
        p.apply_children(g, Path::new("/d/a"), Ok(vec![child("/d/a", "x", false)]));
        // Folder tak terbaca ditutup lagi.
        let b = p.nodes().iter().position(|x| x.name == "b").unwrap();
        p.expand(b);
        p.apply_children(g, Path::new("/d/b"), Err("denied".into()));
        assert!(!p.is_expanded(Path::new("/d/b")));
        // Scan ulang tanpa "a": folder terbuka itu dilupakan.
        p.reload();
        let g = p.generation();
        p.apply_listing(g, vec![n("b", true)]);
        assert!(p.expanded_dirs().is_empty());
        assert_eq!(rows(&p), ["b"]);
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
    fn typeahead_and_band() {
        let mut p = loaded(&["apple", "banana", "cherry", "date"]);
        assert!(p.type_select("CH"));
        assert_eq!(sel(&p), ["cherry"]);
        assert!(p.type_select("bz"), "closest name after the prefix");
        assert_eq!(sel(&p), ["cherry"]);
        assert!(!p.type_select("zz"));
        let keep = p.selected_paths();
        p.select_band(&[0, 1], &keep);
        assert_eq!(sel(&p), ["apple", "banana", "cherry"]);
        p.select_band(&[], &[]);
        assert!(sel(&p).is_empty());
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
