use std::cmp::Ordering;

use crate::node::FsNode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SortSpec {
    pub key: SortKey,
    pub direction: SortDirection,
}

impl SortSpec {
    /// Klik header kolom: kolom sama membalik arah, kolom lain mulai ascending.
    pub fn toggled(self, key: SortKey) -> Self {
        if self.key == key {
            let direction = match self.direction {
                SortDirection::Ascending => SortDirection::Descending,
                SortDirection::Descending => SortDirection::Ascending,
            };
            Self { key, direction }
        } else {
            Self {
                key,
                direction: SortDirection::Ascending,
            }
        }
    }
}

/// Urutkan node: folder selalu di atas, lalu menurut `spec`, dengan nama sebagai tiebreak.
pub fn sort_nodes(nodes: &mut [FsNode], spec: SortSpec) {
    nodes.sort_by(|a, b| {
        let folders_first = b.is_navigable().cmp(&a.is_navigable());
        let by_key = match spec.key {
            SortKey::Name => Ordering::Equal,
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Modified => a.modified.cmp(&b.modified),
            SortKey::Kind => a.kind.label().cmp(b.kind.label()),
        };
        let ord = by_key.then_with(|| natural_cmp(&a.name, &b.name));
        let ord = match spec.direction {
            SortDirection::Ascending => ord,
            SortDirection::Descending => ord.reverse(),
        };
        folders_first.then(ord)
    });
}

/// Perbandingan "natural" case-insensitive: `file2` < `file10`, `a` == `A` (lalu tiebreak stabil).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        let (ca, cb) = match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => (ca, cb),
        };
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let na = take_digits(&mut ai);
            let nb = take_digits(&mut bi);
            let ta = na.trim_start_matches('0');
            let tb = nb.trim_start_matches('0');
            let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let ord = ca.to_lowercase().cmp(cb.to_lowercase());
            if ord != Ordering::Equal {
                return ord;
            }
            ai.next();
            bi.next();
        }
    }
}

fn take_digits(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut s = String::new();
    while let Some(c) = it.next_if(char::is_ascii_digit) {
        s.push(c);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::FileKind;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    fn node(name: &str, is_dir: bool, size: u64, age_secs: u64) -> FsNode {
        FsNode {
            path: PathBuf::from(name),
            name: name.into(),
            size,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - age_secs)),
            kind: if is_dir {
                FileKind::Folder
            } else {
                std::path::Path::new(name)
                    .extension()
                    .map_or(FileKind::Other, |e| {
                        FileKind::from_extension(&e.to_string_lossy())
                    })
            },
            is_dir,
            is_symlink: false,
            hidden: false,
            cloud: Default::default(),
        }
    }

    fn sorted(mut v: Vec<FsNode>, key: SortKey, direction: SortDirection) -> Vec<String> {
        sort_nodes(&mut v, SortSpec { key, direction });
        v.into_iter().map(|n| n.name).collect()
    }

    fn sample() -> Vec<FsNode> {
        vec![
            node("file10.txt", false, 30, 1),
            node("Zeta", true, 0, 5),
            node("file2.txt", false, 10, 3),
            node("alpha.png", false, 20, 2),
            node("beta", true, 0, 4),
        ]
    }

    #[test]
    fn natural_order() {
        assert_eq!(natural_cmp("file2", "file10"), Ordering::Less);
        assert_eq!(natural_cmp("File2", "file10"), Ordering::Less);
        assert_eq!(natural_cmp("a", "B"), Ordering::Less);
        assert_eq!(natural_cmp("v1.9", "v1.10"), Ordering::Less);
        assert_eq!(natural_cmp("x", "x"), Ordering::Equal);
        assert_ne!(natural_cmp("a", "A"), Ordering::Equal);
    }

    #[test]
    fn by_name_folders_first() {
        use SortDirection::*;
        assert_eq!(
            sorted(sample(), SortKey::Name, Ascending),
            ["beta", "Zeta", "alpha.png", "file2.txt", "file10.txt"]
        );
        assert_eq!(
            sorted(sample(), SortKey::Name, Descending),
            ["Zeta", "beta", "file10.txt", "file2.txt", "alpha.png"]
        );
    }

    #[test]
    fn by_size_modified_kind() {
        use SortDirection::*;
        assert_eq!(
            sorted(sample(), SortKey::Size, Descending),
            ["Zeta", "beta", "file10.txt", "alpha.png", "file2.txt"]
        );
        // Lebih tua (age besar) = lebih awal.
        assert_eq!(
            sorted(sample(), SortKey::Modified, Ascending),
            ["Zeta", "beta", "file2.txt", "alpha.png", "file10.txt"]
        );
        assert_eq!(
            sorted(sample(), SortKey::Kind, Ascending),
            ["beta", "Zeta", "alpha.png", "file2.txt", "file10.txt"]
        );
    }

    #[test]
    fn toggle() {
        let s = SortSpec::default().toggled(SortKey::Name);
        assert_eq!(s.direction, SortDirection::Descending);
        let s = s.toggled(SortKey::Size);
        assert_eq!(
            (s.key, s.direction),
            (SortKey::Size, SortDirection::Ascending)
        );
    }
}
