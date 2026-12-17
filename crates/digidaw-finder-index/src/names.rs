//! Indeks nama folder & file di memori + query berperingkat.
//!
//! Dibangun sekali di latar belakang (walk paralel dengan crate `ignore`), lalu diperbarui
//! inkremental dari event watcher. Query hanya membaca memori, tidak menyentuh disk.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ignore::{WalkBuilder, WalkState};
use parking_lot::Mutex;
use rayon::prelude::*;

use crate::cancel::CancelToken;

#[derive(Debug, Clone)]
struct Entry {
    path: Box<str>,
    /// Nama (huruf kecil) untuk pencocokan.
    lower: Box<str>,
    is_dir: bool,
}

impl Entry {
    fn new(path: &Path, is_dir: bool) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        Some(Self {
            path: path.to_str()?.into(),
            lower: name.to_lowercase().into(),
            is_dir,
        })
    }
}

/// Aturan apa yang diindeks.
#[derive(Debug, Clone)]
pub struct IndexScope {
    pub roots: Vec<PathBuf>,
    /// Folder yang dilewati seluruhnya (mis. `~/Library`).
    pub exclude: Vec<PathBuf>,
    pub max_entries: usize,
}

impl IndexScope {
    /// Home pengguna tanpa `~/Library` (data aplikasi, sangat besar, jarang dicari).
    pub fn home(home: &Path) -> Self {
        Self {
            roots: vec![home.to_path_buf()],
            exclude: vec![home.join("Library")],
            max_entries: 3_000_000,
        }
    }

    fn allows(&self, path: &Path) -> bool {
        // Komponen tersembunyi hanya dicek di bawah root (root sendiri boleh berada di mana saja).
        let visible_under = |root: &PathBuf| {
            path.strip_prefix(root).is_ok_and(|rest| {
                !rest
                    .components()
                    .any(|c| c.as_os_str().to_str().is_some_and(|s| s.starts_with('.')))
            })
        };
        self.roots.iter().any(visible_under) && !self.exclude.iter().any(|e| path.starts_with(e))
    }
}

/// `.gitignore` per folder untuk satu kali `apply_changes` (dibaca sekali per folder).
#[derive(Default)]
struct IgnoreCache(std::collections::HashMap<PathBuf, Option<ignore::gitignore::Gitignore>>);

impl IgnoreCache {
    /// Aturan dari root indeks turun ke folder induk; aturan yang lebih dalam menang
    /// (termasuk `!pengecualian`), seperti `WalkBuilder` saat build.
    fn is_ignored(&mut self, scope: &IndexScope, path: &Path, is_dir: bool) -> bool {
        let Some(root) = scope.roots.iter().find(|r| path.starts_with(r)) else {
            return false;
        };
        let mut dirs: Vec<&Path> = path
            .ancestors()
            .skip(1)
            .take_while(|d| d.starts_with(root))
            .collect();
        dirs.reverse();
        let mut ignored = false;
        for dir in dirs {
            let rules = self.0.entry(dir.to_path_buf()).or_insert_with(|| {
                let file = dir.join(".gitignore");
                file.is_file()
                    .then(|| ignore::gitignore::Gitignore::new(&file).0)
            });
            if let Some(rules) = rules {
                let m = rules.matched_path_or_any_parents(path, is_dir);
                if m.is_ignore() {
                    ignored = true;
                } else if m.is_whitelist() {
                    ignored = false;
                }
            }
        }
        ignored
    }
}

/// Bundle (mis. `.app`) diindeks sebagai satu item; isinya tidak.
fn is_bundle(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e,
            "app" | "framework" | "bundle" | "photoslibrary" | "xcassets"
        )
    })
}

/// Buffer per-thread walker; sisa isinya disetor saat walker selesai (closure di-drop).
struct Flush<'a> {
    local: Vec<Entry>,
    collected: &'a Mutex<Vec<Entry>>,
}

impl Flush<'_> {
    fn flush(&mut self) {
        self.collected.lock().append(&mut self.local);
    }
}

impl Drop for Flush<'_> {
    fn drop(&mut self) {
        self.flush();
    }
}

#[derive(Debug, Default)]
pub struct NameIndex {
    entries: Vec<Entry>,
}

impl NameIndex {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Bangun indeks. `progress` dipanggil berkala dengan jumlah entri sejauh ini.
    /// Mengembalikan `None` jika dibatalkan.
    pub fn build(
        scope: &IndexScope,
        cancel: &CancelToken,
        progress: &(dyn Fn(usize) + Sync),
    ) -> Option<Self> {
        let collected = Mutex::new(Vec::<Entry>::new());
        let count = AtomicUsize::new(0);
        for root in &scope.roots {
            let exclude = scope.exclude.clone();
            let mut builder = WalkBuilder::new(root);
            builder
                .hidden(true)
                .git_ignore(true)
                .require_git(false)
                .follow_links(false)
                .filter_entry(move |e| !exclude.iter().any(|x| e.path().starts_with(x)));
            builder.build_parallel().run(|| {
                let count = &count;
                let mut buf = Flush {
                    local: Vec::with_capacity(1024),
                    collected: &collected,
                };
                Box::new(move |result| {
                    if cancel.is_cancelled() {
                        return WalkState::Quit;
                    }
                    let Ok(entry) = result else {
                        return WalkState::Continue;
                    };
                    if entry.depth() == 0 {
                        return WalkState::Continue;
                    }
                    let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
                    if let Some(e) = Entry::new(entry.path(), is_dir) {
                        buf.local.push(e);
                    }
                    if buf.local.len() >= 1024 {
                        let added = buf.local.len();
                        let n = count.fetch_add(added, Ordering::Relaxed) + added;
                        buf.flush();
                        progress(n);
                        if n >= scope.max_entries {
                            return WalkState::Quit;
                        }
                    }
                    if is_dir && is_bundle(entry.path()) {
                        return WalkState::Skip;
                    }
                    WalkState::Continue
                })
            });
        }
        if cancel.is_cancelled() {
            return None;
        }
        let entries = collected.into_inner();
        progress(entries.len());
        Some(Self { entries })
    }

    /// Terapkan perubahan dari watcher: path yang ada dimasukkan/diperbarui, yang hilang
    /// (beserta isinya) dihapus.
    pub fn apply_changes(&mut self, scope: &IndexScope, changed: &[PathBuf]) {
        // Path di luar lingkup tidak pernah ada di indeks (watcher ribut di Library, target/, dll.):
        // dilewati. Sisanya diproses dengan satu lintasan atas indeks, bukan satu per path.
        let relevant: Vec<&PathBuf> = changed.iter().filter(|p| scope.allows(p)).collect();
        let touched: HashSet<&str> = relevant.iter().filter_map(|p| p.to_str()).collect();
        self.entries.retain(|e| !touched.contains(&*e.path));
        let mut removed: HashSet<&Path> = HashSet::new();
        let mut ignores = IgnoreCache::default();
        for path in relevant {
            match std::fs::symlink_metadata(path) {
                // Build awal menghormati .gitignore (target/, node_modules/, ...): watcher juga.
                Ok(meta) if ignores.is_ignored(scope, path, meta.is_dir()) => {}
                Ok(meta) => {
                    if let Some(e) = Entry::new(path, meta.is_dir()) {
                        self.entries.push(e);
                    }
                }
                Err(_) => {
                    removed.insert(path);
                }
            }
        }
        if !removed.is_empty() {
            self.entries
                .retain(|e| !Path::new(&*e.path).ancestors().any(|a| removed.contains(a)));
        }
    }

    /// Cari nama. Folder dan file diperingkat terpisah. `None` jika dibatalkan.
    pub fn query(&self, query: &str, limit: usize, cancel: &CancelToken) -> Option<NameResults> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if terms.is_empty() {
            return Some(NameResults::default());
        }
        let scored: Vec<(i32, usize)> = self
            .entries
            .par_chunks(8192)
            .enumerate()
            .flat_map_iter(|(chunk_ix, chunk)| {
                let cancelled = cancel.is_cancelled();
                let terms = &terms;
                chunk.iter().enumerate().filter_map(move |(i, e)| {
                    if cancelled {
                        return None;
                    }
                    score_entry(e, terms).map(|s| (s, chunk_ix * 8192 + i))
                })
            })
            .collect();
        if cancel.is_cancelled() {
            return None;
        }
        let mut folders: Vec<_> = scored
            .iter()
            .filter(|(_, i)| self.entries[*i].is_dir)
            .collect();
        let mut files: Vec<_> = scored
            .iter()
            .filter(|(_, i)| !self.entries[*i].is_dir)
            .collect();
        let order = |a: &&(i32, usize), b: &&(i32, usize)| {
            b.0.cmp(&a.0).then_with(|| {
                self.entries[a.1]
                    .path
                    .len()
                    .cmp(&self.entries[b.1].path.len())
            })
        };
        folders.sort_unstable_by(order);
        files.sort_unstable_by(order);
        let hit = |&&(_, i): &&(i32, usize)| NameHit {
            path: PathBuf::from(&*self.entries[i].path),
            is_dir: self.entries[i].is_dir,
        };
        Some(NameResults {
            total: scored.len(),
            folders: folders.iter().take(limit).map(hit).collect(),
            files: files.iter().take(limit).map(hit).collect(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameHit {
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameResults {
    pub folders: Vec<NameHit>,
    pub files: Vec<NameHit>,
    /// Jumlah semua kecocokan (sebelum dibatasi).
    pub total: usize,
}

/// Semua term harus cocok dengan nama (atau path untuk term tambahan). Skor lebih tinggi =
/// lebih relevan; path pendek menang saat seri.
fn score_entry(e: &Entry, terms: &[String]) -> Option<i32> {
    let mut total = 0;
    for (i, term) in terms.iter().enumerate() {
        let s = match score_name(&e.lower, term) {
            Some(s) => s,
            // Term selain yang pertama boleh cocok dengan folder induk ("proj readme").
            None if i > 0 && e.path.to_lowercase().contains(term.as_str()) => 50,
            None => return None,
        };
        total += s;
    }
    Some(total)
}

pub(crate) fn score_name(name: &str, q: &str) -> Option<i32> {
    if name == q {
        return Some(1000);
    }
    // Nama tanpa ekstensi sama persis ("readme" untuk README.md).
    if name.rsplit_once('.').is_some_and(|(stem, _)| stem == q) {
        return Some(900);
    }
    if name.starts_with(q) {
        return Some(800 - (name.len() as i32 - q.len() as i32).min(200));
    }
    if let Some(pos) = name.find(q) {
        let boundary = name[..pos]
            .chars()
            .last()
            .is_some_and(|c| matches!(c, ' ' | '_' | '-' | '.' | '(' | '['));
        let base = if boundary { 600 } else { 400 };
        return Some(base - (pos as i32).min(100));
    }
    fuzzy(name, q)
}

/// Subsequence: semua karakter query muncul berurutan. Karakter beruntun diberi bonus.
fn fuzzy(name: &str, q: &str) -> Option<i32> {
    let mut score = 100;
    let mut chars = name.char_indices();
    let mut last: Option<usize> = None;
    for qc in q.chars() {
        let (i, _) = chars.find(|&(_, c)| c == qc)?;
        match last {
            Some(l) if i == l + qc.len_utf8() => score += 10,
            Some(l) => score -= ((i - l) as i32).min(20),
            None => score -= (i as i32).min(30),
        }
        last = Some(i);
    }
    Some(score.max(1))
}

/// Indeks bersama yang bisa dibaca query sambil diperbarui watcher.
pub type SharedIndex = Arc<parking_lot::RwLock<NameIndex>>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn build(dir: &Path) -> NameIndex {
        let scope = IndexScope {
            roots: vec![dir.to_path_buf()],
            exclude: vec![dir.join("Library")],
            max_entries: 1_000_000,
        };
        NameIndex::build(&scope, &CancelToken::new(), &|_| {}).unwrap()
    }

    fn names(hits: &[NameHit]) -> Vec<String> {
        hits.iter()
            .map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn fixture() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::create_dir_all(p.join("Projects/report-2026")).unwrap();
        fs::create_dir_all(p.join("Library/Caches/report")).unwrap();
        fs::create_dir_all(p.join(".hidden/report")).unwrap();
        fs::create_dir_all(p.join("Tool.app/Contents/report")).unwrap();
        fs::write(p.join("Projects/report-2026/Report.pdf"), "x").unwrap();
        fs::write(p.join("Projects/annual report.docx"), "x").unwrap();
        fs::write(p.join("Projects/r_e_p_o_r_t.txt"), "x").unwrap();
        fs::write(p.join("notes.md"), "x").unwrap();
        tmp
    }

    #[test]
    fn builds_with_exclusions() {
        let tmp = fixture();
        let idx = build(tmp.path());
        let all = idx.query("report", 100, &CancelToken::new()).unwrap();
        let mut found = names(&all.folders);
        found.extend(names(&all.files));
        assert!(found.contains(&"report-2026".to_string()));
        assert!(found.contains(&"Report.pdf".to_string()));
        // Library, folder tersembunyi, dan isi bundle .app tidak diindeks.
        assert!(
            !all.folders
                .iter()
                .any(|h| h.path.to_string_lossy().contains("Library"))
        );
        assert!(
            !all.folders
                .iter()
                .any(|h| h.path.to_string_lossy().contains(".hidden"))
        );
        assert!(
            !all.folders
                .iter()
                .any(|h| h.path.to_string_lossy().contains("Contents"))
        );
        assert!(
            idx.query("tool", 10, &CancelToken::new())
                .unwrap()
                .folders
                .len()
                == 1
        );
    }

    #[test]
    fn ranking_folders_then_files() {
        let tmp = fixture();
        let idx = build(tmp.path());
        let r = idx.query("report", 10, &CancelToken::new()).unwrap();
        assert_eq!(names(&r.folders), ["report-2026"]);
        // Nama-tanpa-ekstensi persis > batas kata > fuzzy.
        assert_eq!(
            names(&r.files),
            ["Report.pdf", "annual report.docx", "r_e_p_o_r_t.txt"]
        );
        // Dua term: nama + folder induk.
        let r = idx.query("report 2026", 10, &CancelToken::new()).unwrap();
        assert_eq!(names(&r.files), ["Report.pdf"]);
    }

    #[test]
    fn scoring_basics() {
        assert!(score_name("readme.md", "readme") > score_name("readme-old.md", "readme"));
        assert!(score_name("my notes", "notes") > score_name("mynotes", "notes"));
        assert!(score_name("abc", "xyz").is_none());
        assert!(fuzzy("filemanager", "fmgr").is_some());
    }

    #[test]
    fn cancelled_query_returns_none() {
        let tmp = fixture();
        let idx = build(tmp.path());
        let c = CancelToken::new();
        c.cancel();
        assert!(idx.query("report", 10, &c).is_none());
        let scope = IndexScope::home(tmp.path());
        assert!(NameIndex::build(&scope, &c, &|_| {}).is_none());
    }

    #[test]
    fn incremental_changes() {
        let tmp = fixture();
        let p = tmp.path();
        let scope = IndexScope {
            roots: vec![p.to_path_buf()],
            exclude: vec![p.join("Library")],
            max_entries: 1000,
        };
        let mut idx = build(p);
        let before = idx.len();
        fs::write(p.join("fresh-idea.txt"), "x").unwrap();
        fs::write(p.join("Library/ignored.txt"), "x").unwrap();
        idx.apply_changes(
            &scope,
            &[p.join("fresh-idea.txt"), p.join("Library/ignored.txt")],
        );
        assert_eq!(idx.len(), before + 1);
        let r = idx.query("fresh", 10, &CancelToken::new()).unwrap();
        assert_eq!(names(&r.files), ["fresh-idea.txt"]);

        // File di folder yang di-gitignore tidak masuk indeks lewat watcher (sama seperti build).
        fs::write(p.join(".gitignore"), "build/\n*.o\n!keep.o\n").unwrap();
        fs::create_dir_all(p.join("Projects/build")).unwrap();
        for f in [
            "Projects/build/out.txt",
            "Projects/obj.o",
            "Projects/keep.o",
            "Projects/src-new.txt",
        ] {
            fs::write(p.join(f), "x").unwrap();
        }
        idx.apply_changes(
            &scope,
            &[
                p.join("Projects/build"),
                p.join("Projects/build/out.txt"),
                p.join("Projects/obj.o"),
                p.join("Projects/keep.o"),
                p.join("Projects/src-new.txt"),
            ],
        );
        let found = |q: &str| {
            !idx.query(q, 10, &CancelToken::new())
                .unwrap()
                .files
                .is_empty()
        };
        assert!(
            !found("out.txt") && !found("obj.o"),
            "ignored paths stay out"
        );
        assert!(
            found("keep.o") && found("src-new"),
            "whitelisted and normal paths come in"
        );

        // Folder dihapus → isinya ikut keluar dari indeks; path ribut di luar lingkup diabaikan.
        fs::remove_dir_all(p.join("Projects")).unwrap();
        let noise: Vec<_> = (0..50).map(|i| p.join(format!("Library/n{i}"))).collect();
        idx.apply_changes(&scope, &noise);
        idx.apply_changes(&scope, &[p.join("Projects")]);
        assert!(
            idx.query("report", 10, &CancelToken::new())
                .unwrap()
                .files
                .is_empty()
        );
    }

    /// Ukur di Home sungguhan: `cargo test -p digidaw-finder-index --release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_home_index() {
        let home = std::env::home_dir().unwrap();
        let t = std::time::Instant::now();
        let idx = NameIndex::build(&IndexScope::home(&home), &CancelToken::new(), &|_| {}).unwrap();
        eprintln!("index: {} entries in {:?}", idx.len(), t.elapsed());
        for q in ["readme", "invoice 2026", "cargo", "zzzqqq"] {
            let t = std::time::Instant::now();
            let r = idx.query(q, 30, &CancelToken::new()).unwrap();
            eprintln!("query {q:?}: {} matches in {:?}", r.total, t.elapsed());
        }
    }
}
