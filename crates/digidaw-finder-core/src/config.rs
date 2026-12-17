//! Konfigurasi aplikasi: TOML di `~/Library/Application Support/DigidawFinder/config.toml`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, IoContext, Result};
use crate::layout::{LayoutKind, SavedLayout};
use crate::ops::unique_child;
use crate::pane::ViewMode;
use crate::workspace::Workspace;

pub const APP_DIR_NAME: &str = "DigidawFinder";
const FILE_NAME: &str = "config.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarItem {
    pub label: String,
    pub path: PathBuf,
}

impl SidebarItem {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self { label, path }
    }
}

/// Program untuk membuka folder (terminal/editor). Dijalankan tanpa shell: `program` + `args`,
/// dengan argumen `{path}` diganti path folder (selalu absolut, sebagai satu argumen utuh).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTool {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Shortcut GPUI, mis. "cmd-alt-t". Maksimal 4 tool yang mendapat shortcut.
    pub shortcut: Option<String>,
}

impl OpenTool {
    /// Tool untuk membuka aplikasi: `open -a` di macOS; di Windows program dijalankan
    /// langsung (path absolut, tanpa shell) — `open -a` tidak ada di sana.
    fn app(name: &str, app: &str, shortcut: &str) -> Self {
        #[cfg(target_os = "macos")]
        {
            Self {
                name: name.into(),
                program: "/usr/bin/open".into(),
                args: vec!["-a".into(), app.into(), "{path}".into()],
                shortcut: Some(shortcut.into()),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = app;
            // Windows tidak punya `open -a`. Default: buka folder di Explorer via path
            // absolut dari `%WINDIR%` (aturan repo: program dijalankan dengan path absolut).
            let windir = std::env::var_os("WINDIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            Self {
                name: name.into(),
                program: windir.join("explorer.exe"),
                args: vec!["{path}".into()],
                shortcut: Some(shortcut.into()),
            }
        }
    }

    /// Argumen akhir untuk `path` (tanpa shell, tanpa interpolasi ke string perintah).
    pub fn args_for(&self, path: &Path) -> Vec<String> {
        let p = path.to_string_lossy();
        self.args.iter().map(|a| a.replace("{path}", &p)).collect()
    }

    /// Nama aplikasi jika tool memakai `open -a <App>` (untuk mengecek apakah terpasang).
    pub fn app_name(&self) -> Option<&str> {
        let i = self.args.iter().position(|a| a == "-a")?;
        self.args.get(i + 1).map(String::as_str)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    /// Detik Unix saat pratinjau terakhir diambil (berhasil atau tidak). `None` = belum.
    #[serde(default)]
    pub fetched_at: Option<u64>,
}

impl Bookmark {
    pub fn new(url: String) -> Self {
        Self {
            url,
            ..Self::default()
        }
    }

    /// Judul untuk ditampilkan: judul halaman, atau host dari URL.
    pub fn display_title(&self) -> &str {
        match self.title.as_deref() {
            Some(t) if !t.trim().is_empty() => t,
            _ => url_host(&self.url).unwrap_or(&self.url),
        }
    }
}

/// Host dari URL http(s) (tanpa port/userinfo), mis. `example.com`.
pub fn url_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = match host.rfind(':') {
        // Jangan potong IPv6 seperti [::1].
        Some(i) if !host.ends_with(']') => &host[..i],
        _ => host,
    };
    (!host.is_empty()).then_some(host)
}

/// Normalisasi masukan pengguna menjadi URL http(s). Tanpa skema → `https://`.
/// Skema lain (file:, javascript:, …) ditolak.
pub fn normalize_url(input: &str) -> std::result::Result<String, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("Enter a link".into());
    }
    if s.chars().any(char::is_whitespace) {
        return Err("A link cannot contain spaces".into());
    }
    let lower = s.to_ascii_lowercase();
    let url = if lower.starts_with("http://") || lower.starts_with("https://") {
        // Skema ditulis kecil agar perbandingan duplikat konsisten.
        let i = s.find("://").unwrap_or(0);
        format!("{}{}", &lower[..i], &s[i..])
    } else if s.contains("://") || lower.starts_with("javascript:") || lower.starts_with("file:") {
        return Err("Only http and https links are supported".into());
    } else {
        format!("https://{s}")
    };
    match url_host(&url) {
        Some(h) if h.contains('.') || h == "localhost" || h.starts_with('[') => Ok(url),
        _ => Err(format!("“{s}” does not look like a web address")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkCollection {
    pub name: String,
    #[serde(default)]
    pub items: Vec<Bookmark>,
}

impl BookmarkCollection {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            items: Vec::new(),
        }
    }

    /// Tambah tautan (sudah dinormalkan). `false` jika sudah ada.
    pub fn add(&mut self, url: String) -> bool {
        if self.items.iter().any(|b| b.url == url) {
            return false;
        }
        self.items.push(Bookmark::new(url));
        true
    }

    pub fn remove(&mut self, ix: usize) -> Option<Bookmark> {
        (ix < self.items.len()).then(|| self.items.remove(ix))
    }
}

/// Hasil pengambilan pratinjau tautan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkPreview {
    pub title: Option<String>,
    pub description: Option<String>,
    pub image_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub show_hidden: bool,
    pub sidebar: Vec<SidebarItem>,
    /// Folder terakhir yang dibuka per panel.
    pub panes: Vec<PathBuf>,
    /// Mode tampilan per panel (sejajar `panes`).
    pub pane_modes: Vec<ViewMode>,
    pub layout: LayoutKind,
    pub layouts: Vec<SavedLayout>,
    pub workspaces: Vec<Workspace>,
    /// Folder yang di-pin di Drop Shelf.
    pub shelf: Vec<PathBuf>,
    pub open_tools: Vec<OpenTool>,
    pub bookmarks: Vec<BookmarkCollection>,
    /// Semua tab per panel (urutan sama dengan `panes`); kosong bila panel hanya punya satu tab.
    pub tabs: Vec<Vec<PathBuf>>,
    /// Tab yang aktif per panel (sejajar `tabs`).
    pub active_tabs: Vec<usize>,
    /// Server jaringan favorit (sidebar).
    pub servers: Vec<crate::network::Server>,
    /// Alamat server terakhir yang disambungkan, terbaru di depan.
    pub recent_servers: Vec<String>,
    /// Urutan dan lebar kolom mode List.
    pub list_columns: Vec<crate::interact::ListColumn>,
}

impl Default for Config {
    fn default() -> Self {
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        Self::with_home(&home)
    }
}

/// Hasil load: config yang dipakai dan peringatan untuk ditampilkan (mis. file rusak).
#[derive(Debug)]
pub struct Loaded {
    pub config: Config,
    pub warning: Option<String>,
}

impl Config {
    pub fn with_home(home: &Path) -> Self {
        let mut sidebar = vec![SidebarItem {
            label: "Home".into(),
            path: home.to_path_buf(),
        }];
        sidebar.extend(
            ["Desktop", "Documents", "Downloads"]
                .iter()
                .map(|d| SidebarItem::new(home.join(d))),
        );
        sidebar.push(SidebarItem::new("/Applications"));
        Self {
            show_hidden: false,
            sidebar,
            panes: vec![home.to_path_buf(), home.join("Downloads")],
            pane_modes: Vec::new(),
            layout: LayoutKind::default(),
            layouts: Vec::new(),
            workspaces: Vec::new(),
            shelf: vec![home.join("Desktop"), home.join("Downloads")],
            open_tools: {
                let mut tools = vec![
                    OpenTool::app("Terminal", "Terminal", "cmd-alt-t"),
                    OpenTool::app("Visual Studio Code", "Visual Studio Code", "cmd-alt-e"),
                    OpenTool::app("Zed", "Zed", "cmd-alt-z"),
                ];
                // Hanya macOS: lokasi pasang OpenIDEA di Windows belum diketahui.
                if cfg!(target_os = "macos") {
                    tools.push(OpenTool::app("OpenIDEA", "OpenIDEA", "cmd-alt-i"));
                }
                tools
            },
            list_columns: crate::interact::default_columns(),
            tabs: Vec::new(),
            active_tabs: Vec::new(),
            servers: Vec::new(),
            recent_servers: Vec::new(),
            bookmarks: vec![BookmarkCollection {
                name: "Reading list".into(),
                items: Vec::new(),
            }],
        }
    }

    /// `~/Library/Application Support/DigidawFinder`.
    pub fn default_dir() -> Option<PathBuf> {
        std::env::home_dir().map(|h| h.join("Library/Application Support").join(APP_DIR_NAME))
    }

    pub fn default_path() -> Option<PathBuf> {
        Self::default_dir().map(|d| d.join(FILE_NAME))
    }

    /// Muat config. File tidak ada → default. File rusak → disimpan sebagai cadangan, pakai
    /// default, dan laporkan peringatan. Tidak pernah gagal.
    pub fn load(path: &Path) -> Loaded {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Loaded {
                    config: Self::default(),
                    warning: None,
                };
            }
            Err(e) => {
                return Loaded {
                    config: Self::default(),
                    warning: Some(format!("Could not read settings: {e}")),
                };
            }
        };
        match toml::from_str(&text) {
            Ok(config) => Loaded {
                config,
                warning: None,
            },
            Err(e) => {
                let backup = path
                    .parent()
                    .map(|dir| unique_child(dir, "config.corrupt.toml", true));
                let kept = backup
                    .as_ref()
                    .is_some_and(|b| std::fs::rename(path, b).is_ok());
                let where_ = match (&backup, kept) {
                    (Some(b), true) => format!(" The old file was kept as {}.", b.display()),
                    _ => String::new(),
                };
                Loaded {
                    config: Self::default(),
                    warning: Some(format!(
                        "Settings file was invalid and has been reset.{where_} ({})",
                        e.message()
                    )),
                }
            }
        }
    }

    /// Simpan secara atomik (tulis file sementara lalu rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| CoreError::Io {
            op: "serialize settings",
            path: path.to_path_buf(),
            source: std::io::Error::other(e),
        })?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ctx("create settings folder", dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp).ctx("write settings", &tmp)?;
            f.write_all(text.as_bytes()).ctx("write settings", &tmp)?;
            f.sync_all().ctx("write settings", &tmp)?;
        }
        std::fs::rename(&tmp, path).ctx("save settings", path)
    }

    /// Pindahkan item sidebar dari `from` ke posisi `to` (drag untuk mengurutkan ulang).
    pub fn move_sidebar_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.sidebar.len() || to >= self.sidebar.len() {
            return false;
        }
        let item = self.sidebar.remove(from);
        self.sidebar.insert(to, item);
        true
    }

    /// Tambah folder ke sidebar; abaikan jika sudah ada.
    pub fn add_sidebar_item(&mut self, path: &Path) -> bool {
        if self.sidebar.iter().any(|i| i.path == path) {
            return false;
        }
        self.sidebar.push(SidebarItem::new(path));
        true
    }

    pub fn remove_sidebar_item(&mut self, index: usize) -> Option<SidebarItem> {
        (index < self.sidebar.len()).then(|| self.sidebar.remove(index))
    }

    /// Simpan pratinjau ke setiap bookmark dengan URL ini. `preview = None` = gagal diambil
    /// (data lama dipertahankan, tapi dicatat sudah dicoba agar tidak diulang terus).
    pub fn apply_link_preview(
        &mut self,
        url: &str,
        preview: Option<LinkPreview>,
        now: u64,
    ) -> bool {
        let mut changed = false;
        for b in self
            .bookmarks
            .iter_mut()
            .flat_map(|c| c.items.iter_mut())
            .filter(|b| b.url == url)
        {
            if let Some(p) = &preview {
                b.title = p.title.clone().or(b.title.take());
                b.description = p.description.clone().or(b.description.take());
                b.image_url = p.image_url.clone().or(b.image_url.take());
            }
            b.fetched_at = Some(now);
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested/config.toml");
        let mut c = Config::with_home(Path::new("/Users/me"));
        c.show_hidden = true;
        c.add_sidebar_item(Path::new("/Volumes/Data/Projects"));
        c.layout = LayoutKind::Grid4;
        c.layouts.push(SavedLayout {
            name: "Photos".into(),
            kind: LayoutKind::Rows2,
            panes: vec!["/a".into(), "/b".into()],
        });
        let mut ws = Workspace::new("Thesis");
        ws.add(vec!["/Volumes/USB/draft.docx".into()]);
        c.workspaces.push(ws);
        c.save(&path).unwrap();
        let loaded = Config::load(&path);
        assert!(loaded.warning.is_none());
        assert_eq!(loaded.config, c);
        assert!(!path.with_extension("toml.tmp").exists());
    }

    #[test]
    fn missing_file_gives_default_without_warning() {
        let tmp = tempfile::tempdir().unwrap();
        let l = Config::load(&tmp.path().join("config.toml"));
        assert!(l.warning.is_none());
        assert_eq!(l.config, Config::default());
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        fs::write(&path, "show_hidden = [[[").unwrap();
        let l = Config::load(&path);
        assert!(l.warning.is_some());
        assert_eq!(l.config, Config::default());
        assert_eq!(
            fs::read_to_string(tmp.path().join("config.corrupt.toml")).unwrap(),
            "show_hidden = [[["
        );
    }

    #[test]
    fn unknown_and_missing_fields_are_tolerated() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        fs::write(&path, "show_hidden = true\nfuture_option = 1\n").unwrap();
        let l = Config::load(&path);
        assert!(l.warning.is_none());
        assert!(l.config.show_hidden);
        assert!(!l.config.sidebar.is_empty());
    }

    #[test]
    fn open_tool_arguments_are_separate() {
        let t = OpenTool::app("Terminal", "Terminal", "cmd-alt-t");
        let args = t.args_for(Path::new("/Users/me/my project; rm -rf"));
        if cfg!(target_os = "macos") {
            assert_eq!(args, ["-a", "Terminal", "/Users/me/my project; rm -rf"]);
            assert_eq!(t.app_name(), Some("Terminal"));
        } else {
            // Tanpa shell: path pengguna menjadi satu argumen utuh.
            assert_eq!(args, ["/Users/me/my project; rm -rf"]);
            assert!(t.program.is_absolute(), "program must be absolute");
            assert_eq!(t.program.file_name().unwrap(), "explorer.exe");
            assert_eq!(t.app_name(), None);
        }
    }

    #[test]
    fn url_normalization() {
        assert_eq!(
            normalize_url(" example.com/a ").unwrap(),
            "https://example.com/a"
        );
        assert_eq!(
            normalize_url("HTTP://Example.com").unwrap(),
            "http://Example.com"
        );
        assert_eq!(
            normalize_url("localhost:3000").unwrap(),
            "https://localhost:3000"
        );
        assert!(normalize_url("").is_err());
        assert!(normalize_url("not a url").is_err());
        assert!(normalize_url("javascript:alert(1)").is_err());
        assert!(normalize_url("file:///etc/passwd").is_err());
        assert!(normalize_url("ftp://example.com").is_err());
        assert!(normalize_url("word").is_err());
        assert_eq!(url_host("https://u:p@docs.rs:443/x?y"), Some("docs.rs"));
        assert_eq!(url_host("ftp://x"), None);
    }

    #[test]
    fn bookmark_collections_and_previews() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        let mut c = Config::with_home(Path::new("/h"));
        let url = normalize_url("rust-lang.org").unwrap();
        assert!(c.bookmarks[0].add(url.clone()));
        assert!(!c.bookmarks[0].add(url.clone()), "duplicate");
        let mut other = BookmarkCollection::new("Work");
        other.add(url.clone());
        other.add("https://docs.rs".into());
        c.bookmarks.push(other);
        assert_eq!(c.bookmarks[0].items[0].display_title(), "rust-lang.org");

        let preview = LinkPreview {
            title: Some("Rust".into()),
            description: None,
            image_url: Some("https://rust-lang.org/og.png".into()),
        };
        assert!(c.apply_link_preview(&url, Some(preview), 100));
        for col in &c.bookmarks[..2] {
            let b = &col.items[0];
            assert_eq!((b.display_title(), b.fetched_at), ("Rust", Some(100)));
        }
        // Gagal mengambil ulang: data lama tetap, waktu percobaan diperbarui.
        assert!(c.apply_link_preview(&url, None, 200));
        assert_eq!(c.bookmarks[0].items[0].title.as_deref(), Some("Rust"));
        assert_eq!(c.bookmarks[0].items[0].fetched_at, Some(200));
        assert!(!c.apply_link_preview("https://nowhere.example", None, 1));

        assert_eq!(c.bookmarks[1].remove(1).unwrap().url, "https://docs.rs");
        assert!(c.bookmarks[1].remove(5).is_none());

        c.save(&path).unwrap();
        assert_eq!(Config::load(&path).config, c);
    }

    #[test]
    fn sidebar_editing() {
        let mut c = Config::with_home(Path::new("/h"));
        let labels = |c: &Config| {
            c.sidebar
                .iter()
                .map(|i| i.label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&c),
            ["Home", "Desktop", "Documents", "Downloads", "Applications"]
        );
        assert!(c.move_sidebar_item(3, 0));
        assert!(!c.move_sidebar_item(9, 0));
        assert!(!c.add_sidebar_item(Path::new("/h/Desktop")));
        assert!(c.add_sidebar_item(Path::new("/h/Code")));
        c.remove_sidebar_item(1);
        assert_eq!(
            labels(&c),
            ["Downloads", "Desktop", "Documents", "Applications", "Code"]
        );
    }
}
