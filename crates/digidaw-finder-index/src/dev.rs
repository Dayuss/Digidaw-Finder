//! Fitur developer: status git, cache developer, dan paket terpasang (Homebrew, npm, pip).

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use digidaw_finder_core::{CleanCategory, Suggestion};
use ignore::{WalkBuilder, WalkState};
use parking_lot::Mutex;
use rayon::prelude::*;

use crate::cancel::CancelToken;
use crate::folders::folder_size;

// ---- Git --------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitInfo {
    pub root: PathBuf,
    /// Nama branch, atau hash pendek jika HEAD terlepas (detached).
    pub branch: String,
    /// File yang berubah/baru/terhapus (belum di-commit), tidak termasuk yang di-ignore.
    pub changes: usize,
}

/// Status git untuk folder `dir` (mencari repo ke atas). `None` jika bukan di dalam repo.
pub fn git_info(dir: &Path) -> Option<GitInfo> {
    let repo = git2::Repository::discover(dir).ok()?;
    let root = repo.workdir()?.to_path_buf();
    let branch = match repo.head() {
        Ok(head) if head.is_branch() => head.shorthand().unwrap_or("HEAD").to_string(),
        Ok(head) => head
            .target()
            .map(|oid| oid.to_string().chars().take(7).collect())
            .unwrap_or_else(|| "HEAD".into()),
        // Repo baru tanpa commit.
        Err(_) => "(no commits)".into(),
    };
    let mut opts = git2::StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(false)
        .exclude_submodules(true)
        .include_ignored(false);
    let changes = repo.statuses(Some(&mut opts)).map(|s| s.len()).unwrap_or(0);
    Some(GitInfo {
        root,
        branch,
        changes,
    })
}

// ---- Buka di terminal/editor -----------------------------------------------------------------

const LAUNCH_WAIT: Duration = Duration::from_secs(3);

/// Jalankan program (path absolut, argumen terpisah, tanpa shell). Program yang selesai cepat
/// dengan status gagal (mis. `open -a` untuk aplikasi yang tidak terpasang) dilaporkan sebagai
/// error beserta pesannya; program yang terus berjalan dibiarkan.
pub fn launch(program: &Path, args: &[String]) -> Result<(), String> {
    if !program.is_absolute() {
        return Err(format!("“{}” must be an absolute path", program.display()));
    }
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", program.display()))?;
    let deadline = Instant::now() + LAUNCH_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let mut err = String::new();
                if let Some(mut e) = child.stderr.take() {
                    let _ = e.read_to_string(&mut err);
                }
                let err = err.trim();
                return Err(if err.is_empty() {
                    format!("exited with {status}")
                } else {
                    err.lines().next().unwrap_or(err).to_string()
                });
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(30)),
            Ok(None) => {
                // Masih berjalan (mis. editor terminal): jangan tunggu, tapi tetap dipanen.
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

// ---- Cache developer --------------------------------------------------------------------------

pub const INACTIVE_PROJECT_DAYS: u64 = 30;

fn dir_size(p: &Path, cancel: &CancelToken) -> u64 {
    folder_size(p, cancel).map_or(0, |s| s.bytes)
}

/// Waktu terakhir proyek diubah: file manifest/lock atau folder proyek itu sendiri.
fn project_activity(project: &Path) -> Option<SystemTime> {
    [
        "package.json",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "Cargo.toml",
        "Cargo.lock",
        "src",
        ".",
    ]
    .iter()
    .filter_map(|f| project.join(f).metadata().ok()?.modified().ok())
    .max()
}

/// Folder build/dependensi di proyek yang tidak aktif: `node_modules` (dengan package.json)
/// dan `target` (dengan Cargo.toml). Tidak masuk ke dalam folder yang ditemukan.
fn inactive_project_dirs(
    home: &Path,
    now: SystemTime,
    cancel: &CancelToken,
) -> Vec<(PathBuf, &'static str, u64)> {
    let found = Mutex::new(Vec::new());
    let lib = home.join("Library");
    WalkBuilder::new(home)
        .hidden(true)
        .git_ignore(false)
        .follow_links(false)
        .max_depth(Some(7))
        .filter_entry(move |e| !e.path().starts_with(&lib))
        .build_parallel()
        .run(|| {
            let found = &found;
            Box::new(move |res| {
                if cancel.is_cancelled() {
                    return WalkState::Quit;
                }
                let Ok(e) = res else {
                    return WalkState::Continue;
                };
                if !e.file_type().is_some_and(|t| t.is_dir()) {
                    return WalkState::Continue;
                }
                let name = e.file_name().to_string_lossy();
                let Some(project) = e.path().parent() else {
                    return WalkState::Continue;
                };
                let kind = match name.as_ref() {
                    "node_modules" if project.join("package.json").exists() => Some("node_modules"),
                    "target" if project.join("Cargo.toml").exists() => Some("target"),
                    _ => None,
                };
                let Some(kind) = kind else {
                    return WalkState::Continue;
                };
                let idle = project_activity(project)
                    .and_then(|t| now.duration_since(t).ok())
                    .map_or(0, |d| d.as_secs() / 86_400);
                if idle >= INACTIVE_PROJECT_DAYS {
                    found.lock().push((e.path().to_path_buf(), kind, idle));
                }
                // Jangan telusuri isi node_modules/target.
                WalkState::Skip
            })
        });
    found.into_inner()
}

/// Cache developer dari daftar terdefinisi + folder dependensi proyek yang tidak aktif.
/// Ukuran dihitung sebelum ditampilkan.
pub fn dev_caches(home: &Path, now: SystemTime, cancel: &CancelToken) -> Vec<Suggestion> {
    let lib = home.join("Library");
    let known: Vec<(&str, &str, PathBuf, &str)> = vec![
        (
            "cargo-registry",
            "Cargo registry cache",
            home.join(".cargo/registry"),
            "Downloaded crate sources; Cargo fetches them again when a project builds.",
        ),
        (
            "cargo-git",
            "Cargo git checkouts",
            home.join(".cargo/git"),
            "Git dependencies checked out by Cargo; fetched again on the next build.",
        ),
        (
            "homebrew",
            "Homebrew downloads",
            lib.join("Caches/Homebrew"),
            "Bottles and source archives Homebrew already installed. Same as `brew cleanup` would remove.",
        ),
        (
            "npm",
            "npm cache",
            home.join(".npm/_cacache"),
            "npm's package cache; packages are downloaded again when needed.",
        ),
        (
            "yarn",
            "Yarn cache",
            lib.join("Caches/Yarn"),
            "Yarn's package cache; refilled on the next install.",
        ),
        (
            "pnpm",
            "pnpm store",
            lib.join("pnpm/store"),
            "pnpm's content store; projects re-link packages on the next install.",
        ),
        (
            "pip",
            "pip cache",
            lib.join("Caches/pip"),
            "Wheels pip downloaded; fetched again when needed.",
        ),
        (
            "go-build",
            "Go build cache",
            lib.join("Caches/go-build"),
            "Compiled Go packages; rebuilt automatically.",
        ),
        (
            "gradle",
            "Gradle caches",
            home.join(".gradle/caches"),
            "Gradle dependencies and build outputs; downloaded again on the next build.",
        ),
        (
            "xcode-derived-data",
            "Xcode DerivedData",
            lib.join("Developer/Xcode/DerivedData"),
            "Build products and indexes; Xcode recreates them.",
        ),
        (
            "simulator-caches",
            "Simulator caches",
            lib.join("Developer/CoreSimulator/Caches"),
            "Simulator dyld and runtime caches; rebuilt when a simulator boots.",
        ),
    ];
    let mut out: Vec<Suggestion> = known
        .into_par_iter()
        .filter(|(_, _, p, _)| p.is_dir())
        .map(|(id, title, path, reason)| Suggestion {
            id: format!("dev:{id}"),
            category: CleanCategory::SafeToClear,
            title: title.into(),
            reason: reason.into(),
            bytes: dir_size(&path, cancel),
            paths: vec![path],
            needs_full_disk_access: false,
        })
        .filter(|s| s.bytes > 0)
        .collect();

    let mut projects: Vec<Suggestion> = inactive_project_dirs(home, now, cancel)
        .into_par_iter()
        .map(|(path, kind, idle)| {
            let project = path
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let how = if kind == "node_modules" {
                "Run your package manager's install to get them back."
            } else {
                "Cargo rebuilds it on the next build."
            };
            Suggestion {
                id: format!("dev:{}", path.display()),
                category: CleanCategory::YourCall,
                title: format!("{kind} in {project}"),
                reason: format!("Project untouched for {idle} days. {how}"),
                bytes: dir_size(&path, cancel),
                paths: vec![path],
                needs_full_disk_access: false,
            }
        })
        .filter(|s| s.bytes > 0)
        .collect();
    projects.sort_by_key(|s| std::cmp::Reverse(s.bytes));
    out.sort_by_key(|s| std::cmp::Reverse(s.bytes));
    out.extend(projects);
    out
}

// ---- Paket terpasang --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Manager {
    Homebrew,
    Npm,
    Pip,
}

impl Manager {
    pub fn label(self) -> &'static str {
        match self {
            Self::Homebrew => "Homebrew",
            Self::Npm => "npm (global)",
            Self::Pip => "pip",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub manager: Manager,
    pub name: String,
    pub version: String,
    /// Program yang dipasang paket ini (untuk memperkirakan kapan terakhir dipakai).
    pub binaries: Vec<PathBuf>,
    /// Waktu akses terbaru dari biner-binernya (perkiraan; macOS memperbarui atime secara malas).
    pub last_used: Option<SystemTime>,
}

#[derive(Debug, Clone, Default)]
pub struct InstalledReport {
    pub packages: Vec<Package>,
    /// Pesan per pengelola yang tidak tersedia/gagal (ditampilkan apa adanya).
    pub notes: Vec<(Manager, String)>,
}

const PKG_TIMEOUT: Duration = Duration::from_secs(30);

/// Jalankan program (path absolut, argumen tetap, tanpa shell) dengan batas waktu.
fn run(program: &Path, args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Hindari prompt interaktif / update otomatis Homebrew.
    cmd.env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("HOMEBREW_NO_ANALYTICS", "1");
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    // Baca di thread lain agar pipa tidak penuh saat menunggu.
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + PKG_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out".into());
            }
        }
    }
    reader
        .join()
        .map_err(|_| "could not read output".to_string())
}

fn first_existing(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.is_file()).cloned()
}

fn latest_atime(paths: &[PathBuf]) -> Option<SystemTime> {
    paths
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok()?.accessed().ok())
        .max()
}

fn bins_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

pub fn parse_brew(json: &str, prefix: &Path) -> Result<Vec<Package>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for f in v["formulae"].as_array().into_iter().flatten() {
        let Some(name) = f["name"].as_str() else {
            continue;
        };
        let version = f["installed"][0]["version"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let binaries = bins_in(&prefix.join("opt").join(name).join("bin"));
        out.push(Package {
            manager: Manager::Homebrew,
            name: name.into(),
            version,
            last_used: latest_atime(&binaries),
            binaries,
        });
    }
    for c in v["casks"].as_array().into_iter().flatten() {
        let Some(name) = c["token"].as_str() else {
            continue;
        };
        out.push(Package {
            manager: Manager::Homebrew,
            name: name.into(),
            version: c["installed"].as_str().unwrap_or("").to_string(),
            binaries: Vec::new(),
            last_used: None,
        });
    }
    Ok(out)
}

pub fn parse_npm(json: &str, root: Option<&Path>) -> Result<Vec<Package>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let deps = v["dependencies"].as_object().cloned().unwrap_or_default();
    Ok(deps
        .into_iter()
        .map(|(name, info)| {
            // Biner paket: field "bin" di package.json-nya, ditautkan ke <prefix>/bin.
            let binaries: Vec<PathBuf> = root
                .map(|r| r.join(&name).join("package.json"))
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .map(|pkg| match &pkg["bin"] {
                    serde_json::Value::String(s) => vec![s.clone()],
                    serde_json::Value::Object(m) => m
                        .values()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect(),
                    _ => Vec::new(),
                })
                .unwrap_or_default()
                .into_iter()
                .filter_map(|rel| root.map(|r| r.join(&name).join(rel)))
                .collect();
            Package {
                manager: Manager::Npm,
                version: info["version"].as_str().unwrap_or("").to_string(),
                last_used: latest_atime(&binaries),
                name,
                binaries,
            }
        })
        .collect())
}

pub fn parse_pip(json: &str) -> Result<Vec<Package>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some(Package {
                manager: Manager::Pip,
                name: p["name"].as_str()?.to_string(),
                version: p["version"].as_str().unwrap_or("").to_string(),
                binaries: Vec::new(),
                last_used: None,
            })
        })
        .collect())
}

/// Kumpulkan paket dari Homebrew, npm global, dan pip. Aplikasi GUI tidak mewarisi PATH shell,
/// jadi program dicari di lokasi umum. Pengelola yang tidak ada dilaporkan di `notes`.
pub fn installed_packages(home: &Path) -> InstalledReport {
    let mut report = InstalledReport::default();
    let mut note = |m: Manager, s: String| report_note(&mut report.notes, m, s);

    // Homebrew
    let brew = first_existing(&[
        PathBuf::from("/opt/homebrew/bin/brew"),
        PathBuf::from("/usr/local/bin/brew"),
    ]);
    let mut packages = Vec::new();
    match &brew {
        Some(b) => {
            let prefix = b
                .parent()
                .and_then(Path::parent)
                .unwrap_or(Path::new("/opt/homebrew"));
            match run(b, &["info", "--json=v2", "--installed"], None)
                .and_then(|j| parse_brew(&j, prefix))
            {
                Ok(p) => packages.extend(p),
                Err(e) => note(
                    Manager::Homebrew,
                    format!("Could not read Homebrew packages: {e}"),
                ),
            }
        }
        None => note(Manager::Homebrew, "Homebrew is not installed".into()),
    }

    // npm: Homebrew, installer resmi, atau nvm (versi terbaru).
    let mut npm_candidates = vec![
        PathBuf::from("/opt/homebrew/bin/npm"),
        PathBuf::from("/usr/local/bin/npm"),
        home.join(".volta/bin/npm"),
    ];
    let nvm = home.join(".nvm/versions/node");
    let mut nvm_versions = bins_in(&nvm);
    nvm_versions.sort();
    npm_candidates.extend(nvm_versions.into_iter().rev().map(|v| v.join("bin/npm")));
    match first_existing(&npm_candidates) {
        Some(npm) => {
            // npm adalah skrip node; jalankan dengan node di folder yang sama.
            let node = npm.with_file_name("node");
            let (prog, mut args): (&Path, Vec<&str>) = if node.is_file() {
                (&node, vec![npm.to_str().unwrap_or_default()])
            } else {
                (&npm, vec![])
            };
            let root = {
                let mut a = args.clone();
                a.extend(["root", "-g"]);
                run(prog, &a, None).ok().map(|s| PathBuf::from(s.trim()))
            };
            args.extend(["ls", "-g", "--json", "--depth=0"]);
            match run(prog, &args, None).and_then(|j| parse_npm(&j, root.as_deref())) {
                Ok(p) => packages.extend(p),
                Err(e) => note(Manager::Npm, format!("Could not read npm packages: {e}")),
            }
        }
        None => note(Manager::Npm, "npm was not found".into()),
    }

    // pip: hanya python3 yang pasti ada; /usr/bin/python3 dipakai hanya jika Command Line Tools
    // terpasang (jika tidak, ia membuka dialog instalasi).
    let mut py = vec![
        PathBuf::from("/opt/homebrew/bin/python3"),
        PathBuf::from("/usr/local/bin/python3"),
    ];
    if Path::new("/Library/Developer/CommandLineTools/usr/bin/python3").is_file() {
        py.push(PathBuf::from(
            "/Library/Developer/CommandLineTools/usr/bin/python3",
        ));
    }
    match first_existing(&py) {
        Some(python) => {
            match run(
                &python,
                &[
                    "-m",
                    "pip",
                    "list",
                    "--format=json",
                    "--disable-pip-version-check",
                ],
                None,
            )
            .and_then(|j| parse_pip(&j))
            {
                Ok(p) => packages.extend(p),
                Err(e) => note(Manager::Pip, format!("Could not read pip packages: {e}")),
            }
        }
        None => note(Manager::Pip, "Python 3 was not found".into()),
    }

    packages.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.manager.cmp(&b.manager))
    });
    report.packages = packages;
    report
}

fn report_note(notes: &mut Vec<(Manager, String)>, m: Manager, s: String) {
    notes.push((m, s));
}

/// Nama dinormalkan untuk mencocokkan lintas pengelola (`Foo_Bar` = `foo-bar`).
fn normalize(name: &str) -> String {
    name.trim_start_matches('@')
        .rsplit('/')
        .next()
        .unwrap_or(name)
        .to_lowercase()
        .replace('_', "-")
}

/// Paket dengan nama sama di lebih dari satu pengelola (mis. `node` lewat Homebrew & nvm).
pub fn cross_manager_duplicates(packages: &[Package]) -> Vec<(String, Vec<Manager>)> {
    let mut by: BTreeMap<String, Vec<Manager>> = BTreeMap::new();
    for p in packages {
        let e = by.entry(normalize(&p.name)).or_default();
        if !e.contains(&p.manager) {
            e.push(p.manager);
        }
    }
    by.into_iter().filter(|(_, m)| m.len() > 1).collect()
}

/// Paket dengan biner yang tidak dipakai ≥ `days` (paket tanpa info waktu tidak dihitung).
pub fn rarely_used(packages: &[Package], now: SystemTime, days: u64) -> Vec<&Package> {
    let limit = Duration::from_secs(days * 86_400);
    packages
        .iter()
        .filter(|p| {
            p.last_used
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|d| d >= limit)
        })
        .collect()
}

/// Ringkasan jumlah paket per pengelola.
pub fn counts(packages: &[Package]) -> HashMap<Manager, usize> {
    let mut m = HashMap::new();
    for p in packages {
        *m.entry(p.manager).or_insert(0) += 1;
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn git_info_reports_branch_and_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        assert!(git_info(p).is_none());
        let repo = git2::Repository::init(p).unwrap();
        fs::write(p.join("a.txt"), "x").unwrap();
        fs::create_dir(p.join("sub")).unwrap();
        let info = git_info(&p.join("sub")).unwrap();
        assert_eq!(info.branch, "(no commits)");
        assert_eq!(info.changes, 1);

        // Commit pertama → nama branch terbaca, perubahan nol.
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("a.txt")).unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let sig = git2::Signature::now("t", "t@example.com").unwrap();
        repo.commit(Some("HEAD"), &sig, &sig, "init", &tree, &[])
            .unwrap();
        let info = git_info(p).unwrap();
        assert!(!info.branch.is_empty() && info.branch != "(no commits)");
        assert_eq!(info.changes, 0);
        fs::write(p.join("a.txt"), "changed").unwrap();
        assert_eq!(git_info(p).unwrap().changes, 1);
    }

    #[test]
    fn launch_reports_failures_without_shell() {
        // Program absolut yang keluar sukses tanpa argumen.
        #[cfg(unix)]
        assert!(launch(Path::new("/usr/bin/true"), &[]).is_ok());
        #[cfg(windows)]
        {
            let cmd = PathBuf::from(std::env::var_os("ComSpec").unwrap_or("cmd.exe".into()));
            assert!(launch(&cmd, &["/c".into(), "exit 0".into()]).is_ok());
        }
        assert!(launch(Path::new("true"), &[]).is_err(), "relative path");
        // Argumen dengan karakter shell diteruskan apa adanya, tidak ditafsirkan.
        // Program absolut yang pasti menerima argumen nama file.
        let ls = if cfg!(windows) {
            PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into()))
                .join("System32\\where.exe")
        } else {
            PathBuf::from("/bin/ls")
        };
        let err = launch(
            &ls,
            &[
                "/nonexistent; touch /tmp/digidaw-finder-pwned".into(),
                "/definitely-not-exists-xyzzy".into(),
            ],
        )
        .unwrap_err();
        assert!(err.contains("nonexistent"), "{err}");
        assert!(!Path::new("/tmp/digidaw-finder-pwned").exists());
        assert!(launch(Path::new("/nonexistent/bin"), &[]).is_err());
    }

    #[test]
    fn dev_caches_known_and_inactive_projects() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        fs::create_dir_all(h.join(".cargo/registry/cache")).unwrap();
        fs::write(h.join(".cargo/registry/cache/crate.tar"), vec![0u8; 500]).unwrap();
        fs::create_dir_all(h.join("code/web/node_modules/lib")).unwrap();
        fs::write(h.join("code/web/package.json"), "{}").unwrap();
        fs::write(h.join("code/web/node_modules/lib/index.js"), vec![0u8; 300]).unwrap();
        // Proyek aktif (baru diubah) tidak disarankan.
        fs::create_dir_all(h.join("code/fresh/node_modules")).unwrap();
        fs::write(h.join("code/fresh/package.json"), "{}").unwrap();
        fs::write(h.join("code/fresh/node_modules/x"), vec![0u8; 300]).unwrap();

        let later = SystemTime::now() + Duration::from_secs(40 * 86_400);
        let s = dev_caches(h, later, &CancelToken::new());
        let reg = s.iter().find(|x| x.id == "dev:cargo-registry").unwrap();
        assert_eq!((reg.bytes, reg.category), (500, CleanCategory::SafeToClear));
        let nm: Vec<_> = s
            .iter()
            .filter(|x| x.title.starts_with("node_modules"))
            .collect();
        assert_eq!(nm.len(), 2, "both are idle 40 days from 'now'");
        assert!(nm[0].reason.contains("untouched for 40 days"));

        let today = dev_caches(h, SystemTime::now(), &CancelToken::new());
        assert!(
            today.iter().all(|x| !x.title.starts_with("node_modules")),
            "active projects are kept"
        );
    }

    #[test]
    fn parses_package_manager_json() {
        let brew = r#"{"formulae":[{"name":"ripgrep","installed":[{"version":"14.1.0"}]}],
                       "casks":[{"token":"firefox","installed":"130.0"}]}"#;
        let p = parse_brew(brew, Path::new("/nonexistent")).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].name.as_str(), p[0].version.as_str()),
            ("ripgrep", "14.1.0")
        );
        assert_eq!(p[1].name, "firefox");

        let npm =
            r#"{"dependencies":{"typescript":{"version":"5.6.2"},"@vue/cli":{"version":"5.0.8"}}}"#;
        let p = parse_npm(npm, None).unwrap();
        assert_eq!(p.len(), 2);

        let pip = r#"[{"name":"requests","version":"2.32.3"},{"name":"black","version":"24.8.0"}]"#;
        assert_eq!(parse_pip(pip).unwrap().len(), 2);
        assert!(parse_pip("not json").is_err());
    }

    #[test]
    fn duplicates_and_rarely_used() {
        let pkg = |m, n: &str, used: Option<u64>| Package {
            manager: m,
            name: n.into(),
            version: "1".into(),
            binaries: vec![],
            last_used: used.map(|d| SystemTime::now() - Duration::from_secs(d * 86_400)),
        };
        let list = vec![
            pkg(Manager::Homebrew, "black", Some(400)),
            pkg(Manager::Pip, "Black", None),
            pkg(Manager::Homebrew, "ripgrep", Some(2)),
            pkg(Manager::Npm, "@scope/ripgrep", None),
            pkg(Manager::Pip, "python_dateutil", None),
        ];
        let d = cross_manager_duplicates(&list);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].0, "black");
        let r = rarely_used(&list, SystemTime::now(), 180);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "black");
        assert_eq!(counts(&list)[&Manager::Pip], 2);
    }

    /// Hanya membaca: `cargo test -p digidaw-finder-index --release live_dev -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_dev_report() {
        let home = std::env::home_dir().unwrap();
        let t = Instant::now();
        let r = installed_packages(&home);
        eprintln!(
            "installed: {:?} in {:?}; notes {:?}",
            counts(&r.packages),
            t.elapsed(),
            r.notes
        );
        eprintln!("dupes: {:?}", cross_manager_duplicates(&r.packages));
        eprintln!(
            "rarely used (180d): {}",
            rarely_used(&r.packages, SystemTime::now(), 180).len()
        );
        let t = Instant::now();
        let c = dev_caches(&home, SystemTime::now(), &CancelToken::new());
        eprintln!("dev caches: {} in {:?}", c.len(), t.elapsed());
        for x in c.iter().take(8) {
            eprintln!("  {} — {} MB", x.title, x.bytes / 1_000_000);
        }
        eprintln!("git: {:?}", git_info(Path::new(env!("CARGO_MANIFEST_DIR"))));
    }
}
