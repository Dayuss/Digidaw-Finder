//! Aksi Tahap 5: buka di terminal/editor, cache developer, paket terpasang, bookmark, markdown.

use std::collections::HashSet;
use std::path::PathBuf;

use super::{Action, AppState, Effect, FileOp, Modal, NoticeKind, View};
use crate::config::{BookmarkCollection, normalize_url};

impl AppState {
    /// `Err` = bukan aksi Tahap 5.
    pub(super) fn update_dev(&mut self, action: Action) -> Result<Vec<Effect>, Box<Action>> {
        use Action as A;
        let fx = match action {
            A::OpenWithTool(ix) => self.open_with_tool(ix),
            // ---- cache developer ----
            A::ShowDevCaches => {
                self.view = View::DevCaches;
                self.scan_dev_caches()
            }
            A::DevCachesScanned(found) => {
                // Pertahankan pilihan; saran baru "Safe to clear" tidak dipilih otomatis di
                // sini karena cache developer dibuang lewat konfirmasi eksplisit.
                self.dev_selected
                    .retain(|id| found.iter().any(|s| &s.id == id));
                self.dev_caches = found;
                self.dev_loading = false;
                Vec::new()
            }
            A::ToggleDevCache(id) => {
                if !self.dev_selected.remove(&id) {
                    self.dev_selected.insert(id);
                }
                Vec::new()
            }
            A::SelectAllDevCaches(on) => {
                self.dev_selected = if on {
                    self.dev_caches.iter().map(|s| s.id.clone()).collect()
                } else {
                    HashSet::new()
                };
                Vec::new()
            }
            A::BeginCleanDevCaches => {
                let paths = self.selected_dev_paths();
                if paths.is_empty() {
                    return Ok(vec![self.notice(NoticeKind::Info, "Nothing selected")]);
                }
                let bytes = self
                    .dev_caches
                    .iter()
                    .filter(|s| self.dev_selected.contains(&s.id))
                    .map(|s| s.bytes)
                    .sum();
                self.modal = Some(Modal::ConfirmCleanDevCaches {
                    count: paths.len(),
                    bytes,
                });
                Vec::new()
            }
            // ---- paket terpasang ----
            A::ShowInstalled => {
                self.view = View::Installed;
                vec![Effect::LoadInstalled]
            }
            A::ShowDevices => {
                self.view = View::Devices;
                vec![Effect::WatchDevices]
            }
            A::BeginImport { label } => {
                if let Some(busy) = &self.busy {
                    let msg = format!("Please wait: {busy}");
                    return Ok(vec![self.notice(NoticeKind::Info, msg)]);
                }
                self.busy = Some(label);
                Vec::new()
            }
            A::ImportFinished {
                record,
                imported,
                skipped,
                errors,
            } => {
                self.busy = None;
                let mut fx = Vec::new();
                if let Some(record) = record {
                    self.select_results(&record);
                    self.undo.push(record);
                }
                let mut msg = match imported {
                    1 => "Imported 1 item".to_string(),
                    n => format!("Imported {n} items"),
                };
                if skipped > 0 {
                    msg.push_str(&format!(", skipped {skipped} already imported"));
                }
                if imported > 0 {
                    msg.push_str(". ⌘Z moves them to the Trash.");
                }
                fx.push(self.notice(NoticeKind::Info, msg));
                fx.extend(self.error_notices(&errors));
                fx.extend(self.reload_all());
                fx
            }
            A::ShowAgents => {
                self.view = View::Agents;
                vec![Effect::LoadAgents]
            }
            // ---- bookmark ----
            A::ShowBookmarks => {
                self.view = View::Bookmarks;
                self.bookmark_collection = self
                    .bookmark_collection
                    .min(self.config.bookmarks.len().saturating_sub(1));
                self.fetch_missing_previews()
            }
            A::SelectCollection(ix) => {
                if ix < self.config.bookmarks.len() {
                    self.bookmark_collection = ix;
                }
                Vec::new()
            }
            A::BeginNewCollection => {
                let n = self.config.bookmarks.len() + 1;
                self.modal = Some(Modal::NewCollection {
                    suggested: format!("Collection {n}"),
                });
                Vec::new()
            }
            A::BeginDeleteCollection(ix) => {
                if let Some(c) = self.config.bookmarks.get(ix) {
                    self.modal = Some(Modal::ConfirmDeleteCollection {
                        index: ix,
                        name: c.name.clone(),
                    });
                }
                Vec::new()
            }
            A::BeginAddBookmark => {
                if self.config.bookmarks.is_empty() {
                    self.config
                        .bookmarks
                        .push(BookmarkCollection::new("Reading list"));
                    self.bookmark_collection = 0;
                }
                self.modal = Some(Modal::AddBookmark {
                    collection: self.bookmark_collection,
                });
                Vec::new()
            }
            A::RemoveBookmark { collection, item } => {
                match self
                    .config
                    .bookmarks
                    .get_mut(collection)
                    .and_then(|c| c.remove(item))
                {
                    Some(_) => vec![Effect::SaveConfig],
                    None => Vec::new(),
                }
            }
            A::OpenBookmark { collection, item } => match self.bookmark(collection, item) {
                Some(url) => vec![Effect::OpenUrl(url)],
                None => Vec::new(),
            },
            A::RefreshBookmark { collection, item } => match self.bookmark(collection, item) {
                Some(url) => vec![Effect::FetchLinkPreview { url }],
                None => Vec::new(),
            },
            A::LinkPreviewFetched { url, preview, now } => {
                if self.config.apply_link_preview(&url, preview, now) {
                    vec![Effect::SaveConfig]
                } else {
                    Vec::new()
                }
            }
            // ---- markdown ----
            A::OpenMarkdown(path) => {
                self.view = View::Markdown;
                self.markdown = Some(path.clone());
                vec![Effect::LoadMarkdown(path)]
            }
            A::OpenMarkdownCursor => {
                let target = self
                    .active_pane()
                    .cursor_node()
                    .filter(|n| !n.is_dir && is_markdown(&n.path))
                    .map(|n| n.path.clone());
                match target {
                    Some(path) => return self.update_dev(A::OpenMarkdown(path)),
                    None => vec![self.notice(NoticeKind::Info, "Select a Markdown file (.md)")],
                }
            }
            other => return Err(Box::new(other)),
        };
        Ok(fx)
    }

    /// Folder untuk tool: folder tunggal yang terpilih, atau folder panel aktif.
    /// Di halaman Markdown: folder file yang sedang dibuka.
    pub fn tool_target(&self) -> PathBuf {
        if self.view == View::Markdown
            && let Some(parent) = self.markdown.as_ref().and_then(|p| p.parent())
        {
            return parent.to_path_buf();
        }
        let pane = self.active_pane();
        if self.view == View::Browser
            && let [one] = pane.selected_paths().as_slice()
            && pane.nodes().iter().any(|n| &n.path == one && n.is_dir)
        {
            return one.clone();
        }
        pane.dir().to_path_buf()
    }

    fn open_with_tool(&mut self, ix: usize) -> Vec<Effect> {
        let Some(tool) = self.config.open_tools.get(ix).cloned() else {
            return Vec::new();
        };
        let target = self.tool_target();
        if !target.is_absolute() {
            return Vec::new();
        }
        vec![Effect::Launch {
            name: tool.name.clone(),
            program: tool.program.clone(),
            args: tool.args_for(&target),
        }]
    }

    pub(super) fn scan_dev_caches(&mut self) -> Vec<Effect> {
        self.dev_loading = true;
        vec![Effect::ScanDevCaches]
    }

    pub(super) fn selected_dev_paths(&self) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        self.dev_caches
            .iter()
            .filter(|s| self.dev_selected.contains(&s.id))
            .flat_map(|s| s.paths.iter().cloned())
            .filter(|p| seen.insert(p.clone()))
            .collect()
    }

    /// Konfirmasi buang cache developer → Trash (bisa di-undo).
    pub(super) fn commit_clean_dev_caches(&mut self) -> Vec<Effect> {
        self.modal = None;
        let paths = self.selected_dev_paths();
        if paths.is_empty() {
            return Vec::new();
        }
        self.start_op(FileOp::Trash { paths })
    }

    pub(super) fn commit_add_bookmark(&mut self, collection: usize, text: &str) -> Vec<Effect> {
        let url = match normalize_url(text) {
            Ok(u) => u,
            Err(e) => return vec![self.notice(NoticeKind::Error, e)],
        };
        let Some(col) = self.config.bookmarks.get_mut(collection) else {
            self.modal = None;
            return Vec::new();
        };
        self.modal = None;
        if !col.add(url.clone()) {
            let msg = format!("Already in “{}”", col.name);
            return vec![self.notice(NoticeKind::Info, msg)];
        }
        // Pratinjau yang sudah ada (tautan sama di koleksi lain) dipakai ulang.
        let known = self
            .config
            .bookmarks
            .iter()
            .flat_map(|c| &c.items)
            .find(|b| b.url == url && b.fetched_at.is_some())
            .cloned();
        let mut fx = vec![Effect::SaveConfig];
        match known {
            Some(k) => {
                if let Some(b) = self.config.bookmarks[collection].items.last_mut() {
                    *b = k;
                }
            }
            None => fx.push(Effect::FetchLinkPreview { url }),
        }
        fx
    }

    pub(super) fn commit_new_collection(&mut self, text: &str) -> Vec<Effect> {
        let name = text.trim();
        if name.is_empty() {
            return vec![self.notice(NoticeKind::Error, "Give the collection a name")];
        }
        self.modal = None;
        self.config.bookmarks.push(BookmarkCollection::new(name));
        self.bookmark_collection = self.config.bookmarks.len() - 1;
        vec![Effect::SaveConfig]
    }

    pub(super) fn commit_delete_collection(&mut self, index: usize) -> Vec<Effect> {
        self.modal = None;
        if index >= self.config.bookmarks.len() {
            return Vec::new();
        }
        let removed = self.config.bookmarks.remove(index);
        if self.bookmark_collection >= index && self.bookmark_collection > 0 {
            self.bookmark_collection -= 1;
        }
        let msg = format!("Removed collection “{}”", removed.name);
        vec![Effect::SaveConfig, self.notice(NoticeKind::Info, msg)]
    }

    fn bookmark(&self, collection: usize, item: usize) -> Option<String> {
        self.config
            .bookmarks
            .get(collection)?
            .items
            .get(item)
            .map(|b| b.url.clone())
    }

    /// Ambil pratinjau untuk tautan yang belum pernah dicoba (sekali per URL).
    fn fetch_missing_previews(&self) -> Vec<Effect> {
        let mut seen = HashSet::new();
        self.config
            .bookmarks
            .iter()
            .flat_map(|c| &c.items)
            .filter(|b| b.fetched_at.is_none() && seen.insert(b.url.clone()))
            .map(|b| Effect::FetchLinkPreview { url: b.url.clone() })
            .collect()
    }
}

pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "mdown" | "mkd"
        )
    })
}
