//! Pencarian Cmd+K: indeks nama di latar belakang (diperbarui oleh watcher), effect pencarian,
//! dan render palet hasil (folder → file → isi).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use digidaw_finder_core::{Action, ContentMatch, IndexStatus, SearchHit, SearchItem};
use digidaw_finder_index::{
    CancelToken, ContentLimits, DirWatcher, IndexScope, NameIndex, WatchEvent, search_contents,
};
use futures::StreamExt;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, div, prelude::*, px};

use crate::icons::Icon;
use crate::main_view::MainView;
use crate::theme::Theme;
use crate::widgets::kbd;

const NAME_LIMIT: usize = 40;
const INDEX_WATCH_DEBOUNCE: Duration = Duration::from_secs(1);
/// Lebih dari ini path berubah sekaligus → bangun ulang indeks daripada memproses satu per satu.
const REBUILD_THRESHOLD: usize = 5000;

impl MainView {
    /// Bangun indeks Home di latar belakang, lalu awasi perubahan.
    pub(crate) fn start_index(&mut self, home: PathBuf, cx: &mut Context<Self>) {
        let scope = IndexScope::home(&home);
        let index = self.index.clone();
        let progress = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let (p, d) = (progress.clone(), done.clone());
        let build_scope = scope.clone();
        let rx = self.services.scanner.run(move || {
            let built = NameIndex::build(&build_scope, &CancelToken::new(), &|n| {
                p.store(n, Ordering::Relaxed)
            });
            let len = built.as_ref().map_or(0, NameIndex::len);
            if let Some(b) = built {
                *index.write() = b;
            }
            d.store(true, Ordering::Relaxed);
            len
        });
        self.index_task = Some(cx.spawn(async move |this, cx| {
            while !done.load(Ordering::Relaxed) {
                let scanned = progress.load(Ordering::Relaxed);
                let action = Action::IndexProgress(IndexStatus::Building { scanned });
                if this
                    .update(cx, |this, cx| this.dispatch(action, cx))
                    .is_err()
                {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
            }
            let Ok(entries) = rx.await else { return };
            let action = Action::IndexProgress(IndexStatus::Ready { entries });
            let _ = this.update(cx, |this, cx| {
                this.dispatch(action, cx);
                this.watch_index(home, scope, cx);
            });
        }));
    }

    fn watch_index(&mut self, home: PathBuf, scope: IndexScope, cx: &mut Context<Self>) {
        let Ok((watcher, mut rx)) = DirWatcher::watch_recursive(&home, INDEX_WATCH_DEBOUNCE) else {
            return;
        };
        let index = self.index.clone();
        let pool = self.services.scanner.clone();
        self.index_watch = Some(watcher);
        self.index_watch_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = rx.next().await {
                let (index, scope) = (index.clone(), scope.clone());
                let job = pool.run(move || match event {
                    WatchEvent::Changed(paths) if paths.len() <= REBUILD_THRESHOLD => {
                        index.write().apply_changes(&scope, &paths);
                        index.read().len()
                    }
                    _ => {
                        if let Some(b) = NameIndex::build(&scope, &CancelToken::new(), &|_| {}) {
                            *index.write() = b;
                        }
                        index.read().len()
                    }
                });
                let Ok(entries) = job.await else { break };
                let action = Action::IndexProgress(IndexStatus::Ready { entries });
                if this
                    .update(cx, |this, cx| this.dispatch(action, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub(crate) fn cancel_search(&mut self) {
        self.search_cancel.cancel();
        self.search_cancel = CancelToken::new();
        self.search_tasks.clear();
    }

    pub(crate) fn search_names(&mut self, generation: u64, query: String, cx: &mut Context<Self>) {
        let index = self.index.clone();
        let cancel = self.search_cancel.clone();
        let rx = self
            .services
            .scanner
            .run(move || index.read().query(&query, NAME_LIMIT, &cancel));
        self.search_tasks.push(cx.spawn(async move |this, cx| {
            let Ok(Some(r)) = rx.await else { return };
            let hit = |h: digidaw_finder_index::NameHit| SearchHit {
                path: h.path,
                is_dir: h.is_dir,
            };
            let action = Action::SearchNameResults {
                generation,
                folders: r.folders.into_iter().map(hit).collect(),
                files: r.files.into_iter().map(hit).collect(),
                total: r.total,
            };
            let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
        }));
    }

    pub(crate) fn search_content(
        &mut self,
        generation: u64,
        query: String,
        root: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let cancel = self.search_cancel.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Vec<ContentMatch>>();
        let _job = self.services.scanner.run(move || {
            search_contents(&root, &query, ContentLimits::default(), &cancel, &|hits| {
                let batch = hits
                    .into_iter()
                    .map(|h| ContentMatch {
                        path: h.path,
                        line_no: h.line_no,
                        line: h.line,
                    })
                    .collect();
                tx.unbounded_send(batch).is_ok()
            });
            // `tx` di-drop di sini → aliran berakhir → SearchContentDone.
        });
        self.search_tasks.push(cx.spawn(async move |this, cx| {
            while let Some(hits) = rx.next().await {
                let action = Action::SearchContentResults { generation, hits };
                if this
                    .update(cx, |this, cx| this.dispatch(action, cx))
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.dispatch(Action::SearchContentDone { generation }, cx)
            });
        }));
    }

    pub(crate) fn render_search_results(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.state.search;
        let status = match self.state.index_status {
            IndexStatus::Building { scanned } => format!("Indexing… {scanned} items so far"),
            IndexStatus::Ready { entries } => format!("{entries} items indexed"),
            IndexStatus::NotStarted => "Index not started".into(),
        };
        let scope = s
            .scope
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".into());

        let mut list = div().flex().flex_col().max_h(px(380.)).overflow_hidden();
        let mut last_group = "";
        for (ix, item) in s.items().into_iter().enumerate() {
            let group = match item {
                SearchItem::Folder(_) => "Folders",
                SearchItem::File(_) => "Files",
                SearchItem::Content(_) => "In file contents",
            };
            if group != last_group {
                list = list.child(
                    div()
                        .px_2()
                        .pt_2()
                        .pb_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child(group),
                );
                last_group = group;
            }
            let selected = ix == s.selected;
            let (icon, title, detail) = match item {
                SearchItem::Folder(h) | SearchItem::File(h) => {
                    let name = h.path.file_name().map(|n| n.to_string_lossy().into_owned());
                    let parent = h.path.parent().map(|p| p.display().to_string());
                    let icon = if h.is_dir { Icon::Folder } else { Icon::File };
                    (icon, name.unwrap_or_default(), parent.unwrap_or_default())
                }
                SearchItem::Content(c) => {
                    let name = c.path.file_name().map(|n| n.to_string_lossy().into_owned());
                    (
                        Icon::FileText,
                        format!("{}:{}", name.unwrap_or_default(), c.line_no),
                        c.line.clone(),
                    )
                }
            };
            list = list.child(
                div()
                    .id(("search-hit", ix))
                    .px_2()
                    .py_1()
                    .flex()
                    .gap_2()
                    .items_center()
                    .rounded_md()
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(theme.selection).text_color(theme.selected_text)
                    })
                    .when(!selected, |d| d.hover(|st| st.bg(theme.hover)))
                    .child(crate::icons::icon(
                        icon,
                        crate::theme::metric::ICON,
                        if selected {
                            theme.accent
                        } else {
                            theme.text_muted
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(11.))
                                    .when(!selected, |d| d.text_color(theme.text_muted))
                                    .child(detail),
                            ),
                    )
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        let action = Action::SearchActivate {
                            index: Some(ix),
                            with_system: ev.modifiers().secondary(),
                        };
                        this.act(action, window, cx);
                    })),
            );
        }

        let q = s.query.trim();
        let summary = if q.is_empty() {
            "Type to search folders, then files, then text inside files.".to_string()
        } else if !s.names_done || !s.content_done {
            "Searching…".to_string()
        } else if s.is_empty() {
            format!("No results for “{q}”")
        } else {
            let shown = s.folders.len() + s.files.len();
            format!(
                "{} name matches, showing {shown}; {} lines",
                s.name_total,
                s.content.len()
            )
        };
        let content_note = if q.chars().count() >= digidaw_finder_core::CONTENT_MIN_CHARS {
            format!("Text is searched inside “{scope}”.")
        } else {
            format!(
                "Type {}+ characters to search inside files.",
                digidaw_finder_core::CONTENT_MIN_CHARS
            )
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(list)
            .child(
                div()
                    .pt_2()
                    .flex()
                    .justify_between()
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child(summary)
                    .child(status),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child(content_note)
                    .child(div().flex_1())
                    .child(kbd("↑↓", "select", cx))
                    .child(kbd("Enter", "show", cx))
                    .child(kbd("⌘Enter", "open", cx))
                    .child(kbd("Esc", "close", cx)),
            )
            .into_any_element()
    }
}
