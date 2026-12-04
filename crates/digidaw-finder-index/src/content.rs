//! Pencarian isi file teks secara bertahap (streaming), bisa dibatalkan.
//!
//! Lingkupnya satu folder (biasanya folder panel aktif) agar tidak membaca seluruh disk di setiap
//! query. File biner, file > `MAX_FILE`, folder tersembunyi, dan yang di-.gitignore dilewati.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ignore::{WalkBuilder, WalkState};

use crate::cancel::CancelToken;

pub const MAX_FILE: u64 = 1024 * 1024;
const MAX_HITS_PER_FILE: usize = 3;
const MAX_LINE_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHit {
    pub path: PathBuf,
    /// Mulai dari 1.
    pub line_no: usize,
    pub line: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ContentLimits {
    pub max_hits: usize,
    pub max_files: usize,
}

impl Default for ContentLimits {
    fn default() -> Self {
        Self {
            max_hits: 300,
            max_files: 20_000,
        }
    }
}

/// Cari `query` (tanpa membedakan huruf besar/kecil) di file teks di bawah `root`.
/// `on_hits` menerima hasil per file; kembalikan `false` untuk berhenti.
pub fn search_contents(
    root: &Path,
    query: &str,
    limits: ContentLimits,
    cancel: &CancelToken,
    on_hits: &(dyn Fn(Vec<ContentHit>) -> bool + Sync),
) {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return;
    }
    let hits = AtomicUsize::new(0);
    let files = AtomicUsize::new(0);
    WalkBuilder::new(root)
        .hidden(true)
        .git_ignore(true)
        .require_git(false)
        .follow_links(false)
        .max_filesize(Some(MAX_FILE))
        .build_parallel()
        .run(|| {
            let needle = &needle;
            let (hits, files) = (&hits, &files);
            Box::new(move |result| {
                if cancel.is_cancelled() {
                    return WalkState::Quit;
                }
                let Ok(entry) = result else {
                    return WalkState::Continue;
                };
                if !entry.file_type().is_some_and(|t| t.is_file()) {
                    return WalkState::Continue;
                }
                if files.fetch_add(1, Ordering::Relaxed) >= limits.max_files {
                    return WalkState::Quit;
                }
                let found = search_file(entry.path(), needle);
                if found.is_empty() {
                    return WalkState::Continue;
                }
                let total = hits.fetch_add(found.len(), Ordering::Relaxed) + found.len();
                if cancel.is_cancelled() || !on_hits(found) || total >= limits.max_hits {
                    return WalkState::Quit;
                }
                WalkState::Continue
            })
        });
}

/// Baris yang cocok dalam satu file; kosong jika file biner atau tidak terbaca.
pub fn search_file(path: &Path, needle_lower: &str) -> Vec<ContentHit> {
    let mut buf = Vec::new();
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    if file.take(MAX_FILE).read_to_end(&mut buf).is_err() || is_binary(&buf) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.to_lowercase().contains(needle_lower) {
            out.push(ContentHit {
                path: path.to_path_buf(),
                line_no: i + 1,
                line: snippet(line, needle_lower),
            });
            if out.len() >= MAX_HITS_PER_FILE {
                break;
            }
        }
    }
    out
}

/// Heuristik umum: byte NUL di 8 KB pertama = biner.
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8192).any(|&b| b == 0)
}

/// Potong baris panjang di sekitar kecocokan.
fn snippet(line: &str, needle_lower: &str) -> String {
    let line = line.trim();
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= MAX_LINE_CHARS {
        return line.to_string();
    }
    let lower = line.to_lowercase();
    let byte_pos = lower.find(needle_lower).unwrap_or(0);
    let char_pos = lower[..byte_pos].chars().count().min(chars.len());
    let start = char_pos.saturating_sub(MAX_LINE_CHARS / 3);
    let end = (start + MAX_LINE_CHARS).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;

    fn run(root: &Path, q: &str, limits: ContentLimits) -> Vec<ContentHit> {
        let all = Mutex::new(Vec::new());
        search_contents(root, q, limits, &CancelToken::new(), &|hits| {
            all.lock().unwrap().extend(hits);
            true
        });
        let mut v = all.into_inner().unwrap();
        v.sort_by(|a, b| a.path.cmp(&b.path).then(a.line_no.cmp(&b.line_no)));
        v
    }

    #[test]
    fn finds_lines_case_insensitive_and_skips_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::write(p.join("a.md"), "intro\nThe Budget is final\nbudget again\n").unwrap();
        fs::write(p.join("bin.dat"), b"budget\0\0\0").unwrap();
        fs::create_dir(p.join(".git")).unwrap();
        fs::write(p.join(".git/x"), "budget").unwrap();
        fs::write(p.join("big.txt"), "budget ".repeat(200_000)).unwrap(); // > 1 MB
        let hits = run(p, "BUDGET", ContentLimits::default());
        assert_eq!(hits.len(), 2);
        assert_eq!(
            (hits[0].line_no, hits[0].line.as_str()),
            (2, "The Budget is final")
        );
        assert_eq!(hits[1].line_no, 3);
    }

    #[test]
    fn limits_and_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..50 {
            fs::write(
                tmp.path().join(format!("{i}.txt")),
                "match\nmatch\nmatch\nmatch\n",
            )
            .unwrap();
        }
        let hits = run(
            tmp.path(),
            "match",
            ContentLimits {
                max_hits: 10,
                max_files: 1000,
            },
        );
        // Berhenti tak lama setelah batas (walker paralel bisa sedikit melewati).
        assert!(hits.len() >= 10 && hits.len() < 40, "{}", hits.len());
        assert!(hits.iter().all(|h| h.line_no <= MAX_HITS_PER_FILE));

        let c = CancelToken::new();
        c.cancel();
        let called = Mutex::new(false);
        search_contents(tmp.path(), "match", ContentLimits::default(), &c, &|_| {
            *called.lock().unwrap() = true;
            true
        });
        assert!(!*called.lock().unwrap());
    }

    #[test]
    fn long_lines_are_trimmed_around_match() {
        let line = format!("{}needle{}", "a".repeat(500), "b".repeat(500));
        let s = snippet(&line, "needle");
        assert!(s.contains("needle") && s.starts_with('…') && s.ends_with('…'));
        assert!(s.chars().count() <= MAX_LINE_CHARS + 2);
    }
}
