//! Duplicate, New File, kompres ZIP, dan ekstrak. Hasilnya selalu file baru (tidak pernah
//! menimpa) dan bisa di-undo. Arsip memakai `tar` (bsdtar) bawaan macOS dan Windows 10+.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{CoreError, Result};
use crate::ops::{self, Outcome, Transfer, unique_child, validate_name};
use crate::trash::Trash;
use crate::undo::UndoRecord;

/// Catatan undo untuk file yang baru dibuat: undo = ke Trash, redo = pulihkan.
fn created(label: &str, path: PathBuf) -> UndoRecord {
    UndoRecord::Batch {
        label: label.into(),
        steps: vec![UndoRecord::Restored(vec![Transfer {
            from: path.clone(),
            to: path,
        }])],
    }
}

pub fn create_file(dir: &Path, name: &str) -> Result<UndoRecord> {
    validate_name(name)?;
    let path = dir.join(name);
    std::fs::File::create_new(&path).map_err(|source| CoreError::Io {
        op: "create file",
        path: path.clone(),
        source,
    })?;
    Ok(created("New File", path))
}

/// Salin tiap item di sebelah aslinya ("nama 2").
pub fn duplicate(paths: &[PathBuf], trash: &dyn Trash) -> Outcome {
    let mut done = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let Some(parent) = path.parent() else {
            continue;
        };
        let out = ops::copy_items(std::slice::from_ref(path), parent, trash);
        errors.extend(out.errors);
        if let Some(UndoRecord::Copied(v)) = out.record {
            done.extend(v);
        }
    }
    let record = (!done.is_empty()).then_some(UndoRecord::Copied(done));
    Outcome { record, errors }
}

/// Path absolut: `tar` lain di PATH (mis. GNU tar dari Git di Windows) tidak bisa membuat ZIP.
fn tar() -> Command {
    let program = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        PathBuf::from(root).join("System32").join("tar.exe")
    } else {
        PathBuf::from("/usr/bin/tar")
    };
    let mut cmd = Command::new(program);
    // macOS: jangan selipkan file AppleDouble `._*` ke dalam arsip.
    cmd.env("COPYFILE_DISABLE", "1");
    cmd
}

fn run(mut cmd: Command, path: &Path) -> Result<()> {
    let io = |source| CoreError::Io {
        op: "run tar",
        path: path.to_path_buf(),
        source,
    };
    let out = cmd.output().map_err(io)?;
    if out.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&out.stderr);
    let line = message.lines().next().unwrap_or("tar failed").to_string();
    Err(io(std::io::Error::other(line)))
}

fn stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(|| "Archive".into(), |n| n.to_string_lossy().into_owned());
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].trim_end_matches(".tar").to_string(),
        _ => name,
    }
}

/// Kompres `paths` menjadi ZIP di folder item pertama.
pub fn compress(paths: &[PathBuf], trash: &dyn Trash) -> Result<UndoRecord> {
    let first = paths
        .first()
        .ok_or_else(|| CoreError::InvalidName("nothing to compress".into()))?;
    let parent = first
        .parent()
        .ok_or_else(|| CoreError::InvalidName(first.display().to_string()))?;
    let name = match paths {
        [one] if one.is_dir() => one
            .file_name()
            .map_or_else(|| "Archive".into(), |n| n.to_string_lossy().into_owned()),
        [one] => stem(one),
        _ => "Archive".to_string(),
    };
    let zip = unique_child(parent, &format!("{name}.zip"), true);
    let mut cmd = tar();
    cmd.arg("-a").arg("-cf").arg(&zip);
    for path in paths {
        let (Some(dir), Some(file)) = (path.parent(), path.file_name()) else {
            continue;
        };
        // "./" agar nama berawalan "-" tidak dibaca sebagai opsi.
        let mut relative = OsString::from("./");
        relative.push(file);
        cmd.arg("-C").arg(dir).arg(relative);
    }
    if let Err(e) = run(cmd, &zip) {
        if zip.exists() {
            let _ = trash.trash(&zip);
        }
        return Err(e);
    }
    Ok(created("Compress", zip))
}

/// Ekstrak di sebelah arsip. Satu item di dalamnya keluar apa adanya; lebih dari satu masuk
/// folder bernama arsip (seperti Finder).
pub fn extract(archive: &Path, trash: &dyn Trash) -> Result<UndoRecord> {
    let parent = archive
        .parent()
        .ok_or_else(|| CoreError::InvalidName(archive.display().to_string()))?;
    let io = |op, path: &Path| {
        let path = path.to_path_buf();
        move |source| CoreError::Io { op, path, source }
    };
    let temp = unique_child(parent, ".digidaw-extract", false);
    std::fs::create_dir(&temp).map_err(io("create folder", &temp))?;
    let result = (|| {
        let mut cmd = tar();
        cmd.arg("-xf").arg(archive).arg("-C").arg(&temp);
        run(cmd, archive)?;
        let entries: Vec<_> = std::fs::read_dir(&temp)
            .map_err(io("read folder", &temp))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        match entries.as_slice() {
            [] => Err(CoreError::InvalidName("the archive is empty".into())),
            [one] => {
                let name = one.file_name().map(|n| n.to_string_lossy().into_owned());
                let to = unique_child(parent, &name.unwrap_or_default(), !one.is_dir());
                crate::sys::rename_noreplace(one, &to).map_err(io("move", one))?;
                let _ = std::fs::remove_dir(&temp);
                Ok(to)
            }
            _ => {
                let to = unique_child(parent, &stem(archive), false);
                crate::sys::rename_noreplace(&temp, &to).map_err(io("move", &temp))?;
                Ok(to)
            }
        }
    })();
    match result {
        Ok(to) => Ok(created("Extract", to)),
        Err(e) => {
            // Sisa ekstraksi setengah jadi: ke Trash, bukan dihapus permanen.
            let _ = trash.trash(&temp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trash::DirTrash;
    use crate::undo::revert;

    #[test]
    fn new_file_and_duplicate_never_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let trash = DirTrash::new(tmp.path().join("trash")).unwrap();
        let record = create_file(tmp.path(), "a.txt").unwrap();
        assert!(create_file(tmp.path(), "a.txt").is_err());
        let out = duplicate(&[tmp.path().join("a.txt")], &trash);
        assert!(out.errors.is_empty() && tmp.path().join("a 2.txt").exists());
        let redo = revert(&record, &trash).record.unwrap();
        assert!(!tmp.path().join("a.txt").exists());
        assert!(revert(&redo, &trash).errors.is_empty());
        assert!(tmp.path().join("a.txt").exists());
    }

    #[test]
    fn compress_then_extract_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let trash = DirTrash::new(tmp.path().join("trash")).unwrap();
        let folder = tmp.path().join("docs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("x.txt"), "x").unwrap();
        std::fs::write(tmp.path().join("-n.txt"), "n").unwrap();

        compress(std::slice::from_ref(&folder), &trash).unwrap();
        let zip = tmp.path().join("docs.zip");
        extract(&zip, &trash).unwrap();
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("docs 2/x.txt")).unwrap(),
            "x"
        );

        compress(&[folder, tmp.path().join("-n.txt")], &trash).unwrap();
        let record = extract(&tmp.path().join("Archive.zip"), &trash).unwrap();
        assert!(tmp.path().join("Archive/-n.txt").exists());
        assert!(tmp.path().join("Archive/docs/x.txt").exists());
        assert!(!tmp.path().join(".digidaw-extract").exists());
        assert!(revert(&record, &trash).errors.is_empty());
        assert!(!tmp.path().join("Archive").exists());

        std::fs::write(tmp.path().join("bad.zip"), "bukan zip").unwrap();
        assert!(extract(&tmp.path().join("bad.zip"), &trash).is_err());
        assert!(!tmp.path().join(".digidaw-extract").exists());
    }
}
