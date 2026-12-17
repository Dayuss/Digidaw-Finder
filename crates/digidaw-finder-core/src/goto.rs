//! Go to Folder (⇧⌘G): terjemahkan teks yang diketik jadi path, dan sarankan folder.
//! Fungsi I/O di sini dipanggil dari thread latar lewat `Effect`, bukan dari reducer.

use std::path::{Component, Path, PathBuf};

/// Jumlah saran maksimum.
pub const MAX_SUGGESTIONS: usize = 8;

/// `~`, `~/x`, `file:///x`, path relatif (terhadap `cwd`), tanda kutip, dan spasi ber-escape
/// dari terminal (`\ `, hanya di Unix) menjadi path mutlak yang sudah dirapikan (`.`/`..`).
pub fn resolve(text: &str, home: &Path, cwd: &Path) -> PathBuf {
    let mut t = text.trim().trim_matches(['"', '\'']).to_string();
    if let Some(rest) = t.strip_prefix("file://") {
        t = rest.to_string();
    }
    if cfg!(unix) {
        t = t.replace("\\ ", " ");
    }
    let path = match t.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => cwd.join(&t),
    };
    normalize(&path)
}

/// Rapikan `.` dan `..` secara leksikal (tanpa menyentuh disk, jadi symlink tidak diikuti).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Tujuan akhir: folder itu sendiri, atau folder induk bila yang diketik sebuah file.
pub fn check(path: &Path) -> Result<PathBuf, String> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => Ok(path.to_path_buf()),
        Ok(_) => path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "that is not a folder".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("“{}” does not exist", path.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Err("you don't have permission to open that folder".to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Folder yang namanya diawali bagian terakhir dari `text` (tanpa membedakan huruf besar).
/// Berkas tersembunyi hanya muncul bila awalan diketik dengan titik.
pub fn suggest(text: &str, home: &Path, cwd: &Path) -> Vec<PathBuf> {
    let text = text.trim();
    if text.is_empty() || text == "~" {
        return Vec::new();
    }
    let split = text.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let (dir_part, prefix) = text.split_at(split);
    let base = if dir_part.is_empty() {
        cwd.to_path_buf()
    } else {
        resolve(dir_part, home, cwd)
    };
    let prefix = prefix.to_lowercase();
    let Ok(entries) = std::fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            name.starts_with(&prefix) && (prefix.starts_with('.') || !name.starts_with('.'))
        })
        .map(|e| e.path())
        .collect();
    found.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    found.truncate(MAX_SUGGESTIONS);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_home_relative_and_dots() {
        let (home, cwd) = (Path::new("/Users/me"), Path::new("/work/proj"));
        assert_eq!(resolve("~", home, cwd), Path::new("/Users/me"));
        assert_eq!(
            resolve("~/Documents/", home, cwd),
            Path::new("/Users/me/Documents")
        );
        assert_eq!(
            resolve("/etc/../usr/./bin", home, cwd),
            Path::new("/usr/bin")
        );
        assert_eq!(resolve("src", home, cwd), Path::new("/work/proj/src"));
        assert_eq!(resolve("../other", home, cwd), Path::new("/work/other"));
        assert_eq!(resolve("  \"/tmp/x\" ", home, cwd), Path::new("/tmp/x"));
        assert_eq!(resolve("file:///tmp/x", home, cwd), Path::new("/tmp/x"));
        assert_eq!(resolve("/../..", home, cwd), Path::new("/"));
        #[cfg(unix)]
        assert_eq!(
            resolve(r"/tmp/My\ Folder", home, cwd),
            Path::new("/tmp/My Folder")
        );
    }

    #[test]
    fn check_and_suggest_on_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for d in ["Documents", "Downloads", ".dot", "other"] {
            std::fs::create_dir(root.join(d)).unwrap();
        }
        std::fs::write(root.join("Dock.txt"), "x").unwrap();
        assert_eq!(check(root).unwrap(), root);
        assert_eq!(
            check(&root.join("Dock.txt")).unwrap(),
            root,
            "file → parent"
        );
        assert!(
            check(&root.join("nope"))
                .unwrap_err()
                .contains("does not exist")
        );

        let base = format!("{}/", root.display());
        let names = |t: &str| -> Vec<String> {
            suggest(t, root, root)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names(&format!("{base}do")), ["Documents", "Downloads"]);
        assert_eq!(
            names(&format!("{base}DOW")),
            ["Downloads"],
            "case-insensitive"
        );
        assert_eq!(names("oth"), ["other"], "relative to cwd");
        assert_eq!(names(&format!("{base}.")), [".dot"]);
        assert!(
            names(&base).iter().all(|n| n != ".dot"),
            "hidden stay hidden"
        );
        assert!(names("").is_empty());
    }
}
