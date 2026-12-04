//! Rename massal: aturan (cari/ganti, pola nama dengan token, huruf besar/kecil) → pratinjau
//! per item, termasuk nama bentrok. Eksekusi ada di [`crate::ops::batch_rename`].
//!
//! Ekstensi selalu dipertahankan; aturan hanya mengubah bagian nama sebelum ekstensi
//! (folder: seluruh nama).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::ops::validate_name;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseChange {
    #[default]
    Keep,
    Lower,
    Upper,
    Title,
}

impl CaseChange {
    pub const ALL: [Self; 4] = [Self::Keep, Self::Lower, Self::Upper, Self::Title];

    pub fn label(self) -> &'static str {
        match self {
            Self::Keep => "Keep",
            Self::Lower => "lowercase",
            Self::Upper => "UPPERCASE",
            Self::Title => "Title Case",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRule {
    pub find: String,
    pub replace: String,
    /// `find` adalah regex; `replace` boleh memakai `$1`, `${name}`.
    pub regex: bool,
    pub match_case: bool,
    /// Pola nama. Token: `{name}`, `{n}` / `{n:3}` (nomor, lebar 3), `{date}` (tanggal
    /// modifikasi, YYYY-MM-DD), `{ext}`, `{folder}` (nama folder induk).
    pub template: String,
    pub start: u64,
    pub case: CaseChange,
}

impl Default for RenameRule {
    fn default() -> Self {
        Self {
            find: String::new(),
            replace: String::new(),
            regex: false,
            match_case: false,
            template: "{name}".into(),
            start: 1,
            case: CaseChange::Keep,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameItem {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamePreview {
    pub path: PathBuf,
    pub old: String,
    pub new: String,
    /// Alasan item ini tidak bisa diganti namanya.
    pub problem: Option<String>,
}

impl RenamePreview {
    pub fn changes(&self) -> bool {
        self.problem.is_none() && self.new != self.old
    }
}

/// Pisahkan nama menjadi (stem, ".ext"). Folder dan file berawalan titik tanpa ekstensi lain
/// (`.env`) tidak punya ekstensi.
pub fn split_ext(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

enum Matcher {
    None,
    Literal { needle: String, match_case: bool },
    Regex(regex::Regex),
}

impl Matcher {
    fn new(rule: &RenameRule) -> Result<Self, String> {
        if rule.find.is_empty() {
            return Ok(Self::None);
        }
        if rule.regex {
            regex::RegexBuilder::new(&rule.find)
                .case_insensitive(!rule.match_case)
                .size_limit(1 << 20)
                .build()
                .map(Self::Regex)
                .map_err(|e| format!("Pattern is not valid: {e}"))
        } else {
            Ok(Self::Literal {
                needle: rule.find.clone(),
                match_case: rule.match_case,
            })
        }
    }

    fn apply(&self, text: &str, replace: &str) -> String {
        match self {
            Self::None => text.to_string(),
            Self::Regex(re) => re.replace_all(text, replace).into_owned(),
            Self::Literal { needle, match_case } => {
                if *match_case {
                    return text.replace(needle.as_str(), replace);
                }
                // Cari tanpa membedakan huruf, tapi pertahankan teks asli di luar kecocokan.
                let hay = text.to_lowercase();
                let pat = needle.to_lowercase();
                if hay.len() != text.len() || pat.is_empty() {
                    // Huruf yang panjang byte-nya berubah saat lowercase: jatuh ke regex literal.
                    let re = regex::RegexBuilder::new(&regex::escape(needle))
                        .case_insensitive(true)
                        .build();
                    return match re {
                        Ok(re) => re.replace_all(text, regex::NoExpand(replace)).into_owned(),
                        Err(_) => text.to_string(),
                    };
                }
                let mut out = String::with_capacity(text.len());
                let mut last = 0;
                for (i, _) in hay.match_indices(&pat) {
                    out.push_str(&text[last..i]);
                    out.push_str(replace);
                    last = i + pat.len();
                }
                out.push_str(&text[last..]);
                out
            }
        }
    }
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if start {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            start = false;
        } else {
            out.push(c);
            start = true;
        }
    }
    out
}

fn format_date(t: Option<SystemTime>) -> String {
    let Some(t) = t else {
        return String::new();
    };
    let dt: chrono::DateTime<chrono::Local> = t.into();
    dt.format("%Y-%m-%d").to_string()
}

/// Ganti token di pola. Token tak dikenal dibiarkan apa adanya.
fn expand(template: &str, item: &RenameItem, stem: &str, ext: &str, n: u64) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let token = &after[..close];
        let value = match token.split_once(':') {
            Some(("n", width)) => width
                .trim_start_matches('0')
                .parse::<usize>()
                .ok()
                .or_else(|| width.chars().all(|c| c == '0').then_some(1))
                .map(|w| format!("{n:0w$}", w = w.min(12))),
            None => match token {
                "name" => Some(stem.to_string()),
                "n" => Some(n.to_string()),
                "date" => Some(format_date(item.modified)),
                "ext" => Some(ext.trim_start_matches('.').to_string()),
                "folder" => Some(
                    item.path
                        .parent()
                        .and_then(|p| p.file_name())
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
                _ => None,
            },
            _ => None,
        };
        match value {
            Some(v) => out.push_str(&v),
            None => {
                out.push('{');
                out.push_str(token);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// Nama baru untuk tiap item (urutan = urutan nomor). `existing` = path lain yang ada di
/// folder item (item bisa berasal dari beberapa folder, mis. di tree); nama milik item batch
/// sendiri boleh dipakai ulang (mis. tukar nama a ↔ b). Bentrok hanya dihitung per folder.
///
/// `Err` = pola regex tidak valid.
pub fn preview(
    items: &[RenameItem],
    rule: &RenameRule,
    existing: &[PathBuf],
) -> Result<Vec<RenamePreview>, String> {
    let matcher = Matcher::new(rule)?;
    let template = if rule.template.trim().is_empty() {
        "{name}"
    } else {
        rule.template.as_str()
    };
    let mut out: Vec<RenamePreview> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let (stem, ext) = split_ext(&item.name, item.is_dir);
            let replaced = matcher.apply(stem, &rule.replace);
            let mut stem = expand(template, item, &replaced, ext, rule.start + i as u64);
            stem = match rule.case {
                CaseChange::Keep => stem,
                CaseChange::Lower => stem.to_lowercase(),
                CaseChange::Upper => stem.to_uppercase(),
                CaseChange::Title => title_case(&stem),
            };
            let new = format!("{}{ext}", stem.trim());
            let problem = validate_name(&new)
                .err()
                .map(|_| "Name is not valid".to_string());
            RenamePreview {
                path: item.path.clone(),
                old: item.name.clone(),
                new,
                problem,
            }
        })
        .collect();

    // APFS bawaan tidak membedakan huruf besar/kecil: bandingkan dalam huruf kecil, per folder.
    let key = |path: &Path, name: &str| (path.parent().map(Path::to_path_buf), name.to_lowercase());
    let name_of = |p: &PathBuf| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut count: HashMap<(Option<PathBuf>, String), usize> = HashMap::new();
    for p in &out {
        *count.entry(key(&p.path, &p.new)).or_default() += 1;
    }
    let batch: HashSet<_> = items.iter().map(|i| key(&i.path, &i.name)).collect();
    let others: HashSet<_> = existing.iter().map(|e| key(e, &name_of(e))).collect();
    for p in &mut out {
        if p.problem.is_some() || p.new == p.old {
            continue;
        }
        let k = key(&p.path, &p.new);
        if count.get(&k).copied().unwrap_or(0) > 1 {
            p.problem = Some("Same name as another item".into());
        } else if k != key(&p.path, &p.old) && !batch.contains(&k) && others.contains(&k) {
            p.problem = Some("A file with this name already exists".into());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> RenameItem {
        RenameItem {
            path: PathBuf::from("/photos").join(name),
            name: name.into(),
            is_dir: false,
            modified: None,
        }
    }

    fn names(items: &[RenameItem], rule: &RenameRule) -> Vec<String> {
        preview(items, rule, &[])
            .unwrap()
            .into_iter()
            .map(|p| p.new)
            .collect()
    }

    #[test]
    fn find_replace_keeps_extension() {
        let items = [
            item("IMG_001.JPG"),
            item("img_002.jpg"),
            item("notes.img.txt"),
        ];
        let rule = RenameRule {
            find: "img_".into(),
            replace: "Bali ".into(),
            ..Default::default()
        };
        assert_eq!(
            names(&items, &rule),
            ["Bali 001.JPG", "Bali 002.jpg", "notes.img.txt"]
        );
        // Match case: hanya huruf yang sama persis.
        let rule = RenameRule {
            match_case: true,
            ..rule
        };
        assert_eq!(names(&items, &rule)[0], "IMG_001.JPG");
    }

    #[test]
    fn regex_template_and_case() {
        let items = [item("Report final v2.pdf"), item("report draft v10.pdf")];
        let rule = RenameRule {
            find: r"^report (\w+) v(\d+)$".into(),
            replace: "$2-$1".into(),
            regex: true,
            template: "{n:03} {name} ({folder})".into(),
            start: 9,
            case: CaseChange::Upper,
            ..Default::default()
        };
        assert_eq!(
            names(&items, &rule),
            ["009 2-FINAL (PHOTOS).pdf", "010 10-DRAFT (PHOTOS).pdf"]
        );
        let bad = RenameRule {
            find: "(".into(),
            regex: true,
            ..Default::default()
        };
        assert!(preview(&items, &bad, &[]).is_err());

        let rule = RenameRule {
            case: CaseChange::Title,
            template: "{name} {unknown} {n}".into(),
            ..Default::default()
        };
        assert_eq!(
            names(&items[..1], &rule),
            ["Report Final V2 {Unknown} 1.pdf"]
        );
    }

    #[test]
    fn conflicts_are_reported() {
        let items = [item("a.txt"), item("b.txt"), item("c.txt")];
        // Semua jadi "x.txt" → bentrok satu sama lain.
        let rule = RenameRule {
            template: "x".into(),
            ..Default::default()
        };
        let p = preview(&items, &rule, &[]).unwrap();
        assert!(p.iter().all(|p| p.problem.is_some()));

        // Bentrok dengan file lain di folder (tidak membedakan huruf), tapi nama milik batch
        // sendiri boleh dipakai (tukar a ↔ b).
        let rule = RenameRule {
            find: "c".into(),
            replace: "D".into(),
            ..Default::default()
        };
        let existing = vec![
            PathBuf::from("/photos/d.TXT"),
            PathBuf::from("/elsewhere/c.txt"),
        ];
        let p = preview(&items, &rule, &existing).unwrap();
        assert!(p[2].problem.is_some());
        let swap = RenameRule {
            regex: true,
            find: "^a$|^b$".into(),
            replace: "".into(),
            template: "{name}".into(),
            ..Default::default()
        };
        // Nama kosong tidak valid.
        let p = preview(&items, &swap, &[]).unwrap();
        assert!(p[0].problem.is_some() && p[2].problem.is_none());
        assert!(!p[2].changes());

        // Hanya mengubah huruf besar/kecil diperbolehkan.
        let rule = RenameRule {
            case: CaseChange::Upper,
            ..Default::default()
        };
        let p = preview(&items, &rule, &[PathBuf::from("/photos/x.txt")]).unwrap();
        assert!(p.iter().all(RenamePreview::changes));
    }

    #[test]
    fn conflicts_are_per_folder() {
        // Dari tree: dua "readme.md" di folder berbeda boleh mendapat nama baru yang sama,
        // dan file bernama sama di folder lain tidak dianggap bentrok.
        let mut a = item("readme.md");
        a.path = PathBuf::from("/p/one/readme.md");
        let mut b = item("readme.md");
        b.path = PathBuf::from("/p/two/readme.md");
        let rule = RenameRule {
            template: "README".into(),
            ..Default::default()
        };
        let existing = vec![PathBuf::from("/p/README.md")];
        let p = preview(&[a, b.clone()], &rule, &existing).unwrap();
        assert!(p.iter().all(RenamePreview::changes), "{p:?}");
        // Bentrok nyata di folder yang sama tetap terdeteksi.
        let notes = RenameRule {
            template: "notes".into(),
            ..Default::default()
        };
        let p = preview(&[b], &notes, &[PathBuf::from("/p/two/Notes.md")]).unwrap();
        assert!(p[0].problem.is_some());
    }

    #[test]
    fn folders_have_no_extension() {
        let mut f = item("v1.2");
        f.is_dir = true;
        let rule = RenameRule {
            template: "{name} backup".into(),
            ..Default::default()
        };
        assert_eq!(names(&[f], &rule), ["v1.2 backup"]);
        assert_eq!(split_ext(".env", false), (".env", ""));
    }
}
