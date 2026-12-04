//! Thumbnail baris (Quick Look + cache disk), jumlah item folder, dan pemuat Peek.
//! Semua pekerjaan berat berjalan di pool `Services::previews`.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use digidaw_finder_core::{CloudStatus, FileKind, FsNode, PreviewKind, preview_kind};
use digidaw_finder_index::{CancelToken, FolderSize, count_items, folder_size, is_binary};
use gpui::{Context, Image, ImageFormat, SharedString, Task, UniformListScrollHandle};

use crate::main_view::MainView;

/// Cukup tajam untuk ikon 64pt (mode Icons/Gallery) di layar Retina.
const THUMB_POINTS: f64 = 64.;
const MAX_IN_FLIGHT: usize = 6;
const MAX_CACHED: usize = 2000;
const TEXT_LIMIT: u64 = 1024 * 1024;
const TEXT_MAX_LINES: usize = 20_000;
const PDF_RENDER_SIDE: f64 = 1600.;
const QL_PREVIEW_SIDE: f64 = 640.;

// ---- Thumbnail ------------------------------------------------------------------------------

enum ThumbEntry {
    Pending(u64),
    Ready(u64, Arc<Image>),
    Failed(u64),
}

#[derive(Default)]
pub(crate) struct Thumbs {
    map: HashMap<PathBuf, ThumbEntry>,
    queue: VecDeque<(PathBuf, u64)>,
    in_flight: usize,
    cache_dir: Option<PathBuf>,
}

impl Thumbs {
    pub fn new() -> Self {
        let cache_dir = std::env::home_dir().map(|h| {
            h.join("Library/Caches")
                .join(digidaw_finder_core::APP_DIR_NAME)
                // Subfolder per ukuran: thumbnail lama yang lebih kecil tidak dipakai ulang.
                .join(format!("thumbs-{}", THUMB_POINTS as u32))
        });
        Self {
            cache_dir,
            ..Self::default()
        }
    }
}

/// Jenis yang thumbnail-nya lebih informatif daripada ikon.
fn wants_thumbnail(node: &FsNode) -> bool {
    !node.is_dir
        && node.cloud == CloudStatus::Local
        && matches!(
            node.kind,
            FileKind::Image
                | FileKind::Video
                | FileKind::Pdf
                | FileKind::Presentation
                | FileKind::Document
                | FileKind::Spreadsheet
        )
}

/// Kunci cache: path + waktu ubah + ukuran (thumbnail usang otomatis diganti).
fn thumb_key(node: &FsNode) -> u64 {
    let mut h = DefaultHasher::new();
    node.path.hash(&mut h);
    node.size.hash(&mut h);
    node.modified
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .hash(&mut h);
    h.finish()
}

fn load_or_generate(path: &Path, key: u64, cache_dir: Option<&Path>) -> Option<Vec<u8>> {
    let cached = cache_dir.map(|d| d.join(format!("{key:016x}.png")));
    if let Some(c) = &cached
        && let Ok(bytes) = std::fs::read(c)
    {
        return Some(bytes);
    }
    let bytes = digidaw_finder_platform::quicklook_thumbnail(path, THUMB_POINTS, 2.0).ok()?;
    if let Some(c) = &cached {
        // Cache disk bersifat opsional; kegagalan menulis diabaikan.
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(c, &bytes);
    }
    Some(bytes)
}

impl MainView {
    /// Thumbnail untuk `node` jika sudah siap; jika belum, dijadwalkan.
    pub(crate) fn thumbnail(
        &mut self,
        node: &FsNode,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Image>> {
        if !wants_thumbnail(node) {
            return None;
        }
        let key = thumb_key(node);
        match self.thumbs.map.get(&node.path) {
            Some(ThumbEntry::Ready(k, img)) if *k == key => return Some(img.clone()),
            Some(ThumbEntry::Pending(k) | ThumbEntry::Failed(k)) if *k == key => return None,
            _ => {}
        }
        if self.thumbs.map.len() > MAX_CACHED {
            self.thumbs.map.clear();
        }
        self.thumbs
            .map
            .insert(node.path.clone(), ThumbEntry::Pending(key));
        self.thumbs.queue.push_back((node.path.clone(), key));
        self.pump_thumbs(cx);
        None
    }

    fn pump_thumbs(&mut self, cx: &mut Context<Self>) {
        while self.thumbs.in_flight < MAX_IN_FLIGHT {
            let Some((path, key)) = self.thumbs.queue.pop_back() else {
                return;
            };
            self.thumbs.in_flight += 1;
            let cache_dir = self.thumbs.cache_dir.clone();
            let job_path = path.clone();
            let rx = self
                .services
                .previews
                .run(move || load_or_generate(&job_path, key, cache_dir.as_deref()));
            cx.spawn(async move |this, cx| {
                let bytes = rx.await.ok().flatten();
                let _ = this.update(cx, |this, cx| {
                    this.thumbs.in_flight -= 1;
                    let entry = match bytes {
                        Some(b) => {
                            ThumbEntry::Ready(key, Arc::new(Image::from_bytes(ImageFormat::Png, b)))
                        }
                        None => ThumbEntry::Failed(key),
                    };
                    this.thumbs.map.insert(path, entry);
                    this.pump_thumbs(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Jumlah item folder (dihitung sekali lalu disimpan).
    pub(crate) fn folder_count(&mut self, path: &Path, cx: &mut Context<Self>) -> Option<usize> {
        if let Some(v) = self.counts.get(path) {
            return *v;
        }
        self.counts.insert(path.to_path_buf(), None);
        let job = path.to_path_buf();
        let rx = self.services.previews.run(move || count_items(&job).ok());
        let key = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            if let Ok(Some(n)) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.counts.insert(key, Some(n));
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }

    /// Lupakan jumlah item anak `dir` (dipanggil setelah folder dimuat ulang).
    pub(crate) fn forget_counts_in(&mut self, dir: &Path) {
        self.counts.retain(|p, _| p.parent() != Some(dir));
    }
}

// ---- Peek -----------------------------------------------------------------------------------

pub(crate) enum PeekContent {
    Loading,
    /// Gambar yang didekode langsung oleh GPUI dari path.
    Image(PathBuf),
    /// Bitmap PNG (halaman PDF atau thumbnail Quick Look).
    Bitmap(Arc<Image>),
    Text {
        lines: Arc<Vec<SharedString>>,
        truncated: bool,
    },
    Folder {
        items: Option<usize>,
        size: Option<FolderSize>,
    },
    Message(SharedString),
}

pub(crate) struct Peek {
    pub path: PathBuf,
    pub kind: PreviewKind,
    pub content: PeekContent,
    pub page: usize,
    pub pages: usize,
    pub text_scroll: UniformListScrollHandle,
    cancel: CancelToken,
    _tasks: Vec<Task<()>>,
}

impl Drop for Peek {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn load_text(path: &Path) -> Result<(Vec<SharedString>, bool), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = Vec::new();
    file.take(TEXT_LIMIT)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if is_binary(&buf) {
        return Err("This file is not text".into());
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<SharedString> = text
        .lines()
        .take(TEXT_MAX_LINES)
        .map(|l| SharedString::from(l.replace('\t', "    ")))
        .collect();
    if lines.is_empty() {
        lines.push("(empty file)".into());
    }
    let truncated = total > TEXT_LIMIT || text.lines().count() > TEXT_MAX_LINES;
    Ok((lines, truncated))
}

impl MainView {
    /// Panggil saat render: muat pratinjau untuk item di bawah kursor jika Peek terbuka.
    pub(crate) fn sync_peek(&mut self, cx: &mut Context<Self>) {
        // Mode Gallery memakai mesin yang sama untuk pratinjau besar panel aktif.
        let gallery = self.state.view == digidaw_finder_core::View::Browser
            && self.state.modal.is_none()
            && self.state.active_pane().mode() == digidaw_finder_core::ViewMode::Gallery;
        if self.state.modal != Some(digidaw_finder_core::Modal::Peek) && !gallery {
            self.peek = None;
            return;
        }
        let Some(node) = self.state.active_pane().cursor_node().cloned() else {
            self.peek = None;
            return;
        };
        if self.peek.as_ref().is_some_and(|p| p.path == node.path) {
            return;
        }
        self.start_peek(node, 0, cx);
    }

    /// Ganti halaman PDF.
    pub(crate) fn peek_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(peek) = &self.peek else { return };
        if peek.kind != PreviewKind::Pdf || peek.pages == 0 {
            return;
        }
        let page = peek.page.saturating_add_signed(delta).min(peek.pages - 1);
        if page == peek.page {
            return;
        }
        if let Some(node) = self.state.active_pane().cursor_node().cloned() {
            self.start_peek(node, page, cx);
        }
    }

    fn start_peek(&mut self, node: FsNode, page: usize, cx: &mut Context<Self>) {
        let kind = preview_kind(&node);
        let path = node.path.clone();
        let cancel = CancelToken::new();
        let mut peek = Peek {
            path: path.clone(),
            kind,
            content: PeekContent::Loading,
            page,
            pages: self
                .peek
                .as_ref()
                .filter(|p| p.path == path)
                .map_or(0, |p| p.pages),
            text_scroll: UniformListScrollHandle::new(),
            cancel: cancel.clone(),
            _tasks: Vec::new(),
        };
        let pool = self.services.previews.clone();

        match kind {
            PreviewKind::Image => peek.content = PeekContent::Image(path),
            PreviewKind::NotDownloaded => {
                peek.content = PeekContent::Message(
                    "This file is in iCloud and not downloaded yet. Open it to download.".into(),
                )
            }
            PreviewKind::Text => {
                let rx = pool.run(move || load_text(&path));
                peek._tasks.push(cx.spawn(async move |this, cx| {
                    let content = match rx.await {
                        Ok(Ok((lines, truncated))) => PeekContent::Text {
                            lines: Arc::new(lines),
                            truncated,
                        },
                        Ok(Err(e)) => PeekContent::Message(e.into()),
                        Err(_) => return,
                    };
                    let _ = this.update(cx, |this, cx| this.set_peek(content, None, cx));
                }));
            }
            PreviewKind::Pdf => {
                let rx = pool.run(move || {
                    let pages = digidaw_finder_platform::pdf_page_count(&path)?;
                    let png =
                        digidaw_finder_platform::render_pdf_page(&path, page, PDF_RENDER_SIDE)?;
                    Ok::<_, digidaw_finder_platform::PreviewError>((pages, png))
                });
                peek._tasks.push(cx.spawn(async move |this, cx| {
                    let (content, pages) = match rx.await {
                        Ok(Ok((pages, png))) => (
                            PeekContent::Bitmap(Arc::new(Image::from_bytes(ImageFormat::Png, png))),
                            Some(pages),
                        ),
                        Ok(Err(e)) => (PeekContent::Message(e.to_string().into()), None),
                        Err(_) => return,
                    };
                    let _ = this.update(cx, |this, cx| this.set_peek(content, pages, cx));
                }));
            }
            PreviewKind::QuickLook => {
                let rx = pool.run(move || {
                    digidaw_finder_platform::quicklook_thumbnail(&path, QL_PREVIEW_SIDE, 2.0)
                });
                peek._tasks.push(cx.spawn(async move |this, cx| {
                    let content = match rx.await {
                        Ok(Ok(png)) => {
                            PeekContent::Bitmap(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
                        }
                        Ok(Err(e)) => PeekContent::Message(e.to_string().into()),
                        Err(_) => return,
                    };
                    let _ = this.update(cx, |this, cx| this.set_peek(content, None, cx));
                }));
            }
            PreviewKind::Folder => {
                peek.content = PeekContent::Folder {
                    items: None,
                    size: None,
                };
                let count_path = path.clone();
                let rx_count = pool.run(move || count_items(&count_path).ok());
                let size_cancel = cancel.clone();
                let rx_size = pool.run(move || folder_size(&path, &size_cancel));
                peek._tasks.push(cx.spawn(async move |this, cx| {
                    if let Ok(items) = rx_count.await {
                        let _ = this.update(cx, |this, cx| this.set_folder_info(items, None, cx));
                    }
                    if let Ok(Some(size)) = rx_size.await {
                        let _ =
                            this.update(cx, |this, cx| this.set_folder_info(None, Some(size), cx));
                    }
                }));
            }
        }
        self.peek = Some(peek);
        cx.notify();
    }

    fn set_peek(&mut self, content: PeekContent, pages: Option<usize>, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.peek {
            p.content = content;
            if let Some(n) = pages {
                p.pages = n;
            }
            cx.notify();
        }
    }

    fn set_folder_info(
        &mut self,
        items: Option<usize>,
        size: Option<FolderSize>,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = &mut self.peek
            && let PeekContent::Folder {
                items: cur_items,
                size: cur_size,
            } = &mut p.content
        {
            if items.is_some() {
                *cur_items = items;
            }
            if size.is_some() {
                *cur_size = size;
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_loader_limits_and_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().join("a.txt");
        std::fs::write(&t, "one\n\ttwo\n").unwrap();
        let (lines, truncated) = load_text(&t).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].as_ref(), "    two");
        assert!(!truncated);

        let b = tmp.path().join("b.bin");
        std::fs::write(&b, b"\0\x01\x02").unwrap();
        assert!(load_text(&b).is_err());

        let big = tmp.path().join("big.txt");
        std::fs::write(&big, "x\n".repeat(30_000)).unwrap();
        let (lines, truncated) = load_text(&big).unwrap();
        assert_eq!(lines.len(), TEXT_MAX_LINES);
        assert!(truncated);
    }

    #[test]
    fn thumbnail_key_changes_with_content() {
        let mut node = FsNode::from_path(Path::new("/")).unwrap();
        let a = thumb_key(&node);
        node.size += 1;
        assert_ne!(a, thumb_key(&node));
    }
}
