//! View utama: menjalankan `Effect` dari reducer dan merakit sidebar, toolbar, panel/halaman
//! workspace, modal, dan notifikasi. Rendering per bagian ada di modul saudara.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use digidaw_finder_core::{
    Action, AppState, Config, Effect, ItemStatus, ListOptions, MAX_PANES, Modal, NoticeKind,
    OpResult, Trash, View, execute, icloud_drive, item_status, list_volumes, revert,
};
use std::collections::HashMap;

use digidaw_finder_index::{CancelToken, DirWatcher, NameIndex, ScanError, Scanner, SharedIndex};
use futures::StreamExt;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, MouseButton,
    MouseDownEvent, MouseMoveEvent, NavigationDirection, Pixels, Point, ScrollStrategy,
    Subscription, Task, UniformListScrollHandle, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, deferred, div, point, prelude::*, px, size,
};

use crate::keymap::*;
use crate::previews::{Peek as PeekView, Thumbs};
use crate::shelf::ShelfView;
use crate::text_input::TextInput;
use crate::theme::Theme;

const WATCH_DEBOUNCE: Duration = Duration::from_millis(250);
const VOLUME_POLL: Duration = Duration::from_secs(3);
const DRAG_THRESHOLD: f32 = 6.;
const SHELF_SIZE: (f32, f32) = (230., 420.);

/// Layanan yang disuntikkan oleh `digidaw-finder-app`.
pub struct Services {
    /// Pool I/O utama: scan folder, operasi file, indeks, pencarian.
    pub scanner: Scanner,
    /// Pool terpisah untuk thumbnail & pratinjau agar tidak menahan scan.
    pub previews: Scanner,
    pub trash: Arc<dyn Trash>,
    pub config_path: Option<PathBuf>,
}

pub(crate) struct PaneWatch {
    dir: PathBuf,
    _watcher: DirWatcher,
    _task: Task<()>,
}

/// Tombol mouse ditekan di baris; drag native dimulai setelah melewati ambang.
#[derive(Clone)]
pub(crate) struct PendingDrag {
    pub paths: Vec<PathBuf>,
    pub origin: Point<Pixels>,
}

pub struct MainView {
    pub(crate) state: AppState,
    pub(crate) services: Services,
    pub(crate) browser_focus: FocusHandle,
    pub(crate) modal_focus: FocusHandle,
    pub(crate) modal_focused: bool,
    pub(crate) scroll: Vec<UniformListScrollHandle>,
    pub(crate) scan_tasks: Vec<Option<Task<()>>>,
    pub(crate) watches: Vec<Option<PaneWatch>>,
    pub(crate) input: Option<Entity<TextInput>>,
    pub(crate) pending_drag: Option<PendingDrag>,
    pub(crate) interaction: crate::interact::Interaction,
    pub(crate) reduce_motion: bool,
    pub(crate) shelf: Option<WindowHandle<ShelfView>>,
    pub(crate) thumbs: Thumbs,
    pub(crate) counts: HashMap<PathBuf, Option<usize>>,
    /// Tag Finder per file; `None` = sedang dibaca.
    pub(crate) tags: HashMap<PathBuf, Option<Vec<String>>>,
    /// Ikon aplikasi untuk dialog "Open With".
    pub(crate) app_icons: HashMap<PathBuf, Arc<gpui::Image>>,
    pub(crate) peek: Option<PeekView>,
    pub(crate) index: SharedIndex,
    pub(crate) index_task: Option<Task<()>>,
    pub(crate) index_watch: Option<DirWatcher>,
    pub(crate) index_watch_task: Option<Task<()>>,
    pub(crate) search_cancel: CancelToken,
    pub(crate) search_tasks: Vec<Task<()>>,
    pub(crate) input_sub: Option<Subscription>,
    pub(crate) capacity: Option<digidaw_finder_platform::system::VolumeCapacity>,
    pub(crate) about: Option<crate::cleanup_ui::AboutData>,
    pub(crate) dev: crate::dev_ui::DevData,
    pub(crate) md: Option<crate::markdown_view::MdDoc>,
    /// Fokuskan editor/halaman Markdown pada render berikutnya.
    pub(crate) md_focus_pending: bool,
    pub(crate) agents: Option<digidaw_finder_index::AgentsReport>,
    pub(crate) agents_loading: bool,
    pub(crate) devices: crate::devices_ui::DevicesUi,
    pub(crate) widths: crate::views::PaneWidths,
    pub(crate) columns: crate::views::ColumnCache,
    /// Dropdown toolbar yang sedang terbuka.
    pub(crate) toolbar_menu: Option<crate::toolbar_menu::ToolbarMenu>,
    /// Titik klik kanan terakhir (posisi window) untuk penempatan context menu.
    pub(crate) ctx_pos: gpui::Point<gpui::Pixels>,
    pub(crate) compare_cancel: CancelToken,
    pub(crate) rename_inputs: Option<crate::power_ui::RenameInputs>,
    _volume_poll: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl MainView {
    pub fn new(
        config: Config,
        warning: Option<String>,
        services: Services,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.set_global(Theme::for_appearance(window.appearance()));
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            cx.set_global(Theme::for_appearance(window.appearance()));
            cx.refresh_windows();
        });
        let quit = cx.on_app_quit(|this, _cx| {
            this.state.remember_panes();
            if let Some(path) = &this.services.config_path
                && let Err(e) = this.state.config.save(path)
            {
                eprintln!("Digidaw Finder: could not save settings: {e}");
            }
            async {}
        });

        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        // Mode QA (DIGIDAW_FINDER_VIEW): jangan pernah menulis config pengguna.
        let mut services = services;
        if std::env::var_os("DIGIDAW_FINDER_VIEW").is_some() {
            services.config_path = None;
        }
        let (state, effects) = AppState::new(config, &home);
        let browser_focus = cx.focus_handle();
        window.focus(&browser_focus);
        let volume_poll = Self::poll_locations(&services.scanner, home.clone(), cx);

        let mut this = Self {
            state,
            services,
            browser_focus,
            modal_focus: cx.focus_handle(),
            modal_focused: false,
            scroll: (0..MAX_PANES)
                .map(|_| UniformListScrollHandle::new())
                .collect(),
            scan_tasks: (0..MAX_PANES).map(|_| None).collect(),
            watches: (0..MAX_PANES).map(|_| None).collect(),
            input: None,
            pending_drag: None,
            interaction: Default::default(),
            reduce_motion: digidaw_finder_platform::reduce_motion(),
            shelf: None,
            thumbs: Thumbs::new(),
            counts: HashMap::new(),
            tags: HashMap::new(),
            app_icons: HashMap::new(),
            peek: None,
            index: Arc::new(parking_lot::RwLock::new(NameIndex::default())),
            index_task: None,
            index_watch: None,
            index_watch_task: None,
            search_cancel: CancelToken::new(),
            search_tasks: Vec::new(),
            input_sub: None,
            capacity: None,
            about: None,
            dev: crate::dev_ui::DevData::default(),
            md: None,
            md_focus_pending: false,
            agents: None,
            agents_loading: false,
            devices: crate::devices_ui::DevicesUi::default(),
            widths: crate::views::PaneWidths::new(MAX_PANES),
            columns: crate::views::ColumnCache::default(),
            toolbar_menu: None,
            ctx_pos: gpui::point(px(0.), px(0.)),
            compare_cancel: CancelToken::new(),
            rename_inputs: None,
            _volume_poll: volume_poll,
            _subscriptions: vec![appearance, quit],
        };
        this.dev.tools_available = this
            .state
            .config
            .open_tools
            .iter()
            .map(|t| crate::dev_ui::tool_available(t, &home))
            .collect();
        for effect in effects {
            this.run_effect(effect, cx);
        }
        if let Some(text) = warning {
            let kind = NoticeKind::Error;
            this.dispatch(Action::Notify { kind, text }, cx);
        }
        this.start_index(home, cx);
        this.qa_hook(cx);
        this
    }

    /// Hook pengembangan untuk screenshot/QA. `DIGIDAW_FINDER_VIEW` memilih keadaan awal,
    /// `DIGIDAW_FINDER_DIR` folder panel aktif, `DIGIDAW_FINDER_FILE` file untuk `markdown`. Config tidak
    /// disimpan selama mode ini.
    fn qa_hook(&mut self, cx: &mut Context<Self>) {
        let Ok(view) = std::env::var("DIGIDAW_FINDER_VIEW") else {
            return;
        };
        if let Some(dir) = std::env::var_os("DIGIDAW_FINDER_DIR") {
            self.dispatch(Action::NavigateActive(PathBuf::from(dir)), cx);
        }
        let mode = match std::env::var("DIGIDAW_FINDER_MODE").as_deref() {
            Ok("icons") => Some(digidaw_finder_core::ViewMode::Icons),
            Ok("list") => Some(digidaw_finder_core::ViewMode::List),
            Ok("columns") => Some(digidaw_finder_core::ViewMode::Columns),
            Ok("gallery") => Some(digidaw_finder_core::ViewMode::Gallery),
            _ => None,
        };
        if let Some(m) = mode {
            self.dispatch(Action::ShowBrowser, cx);
            self.dispatch(Action::SetViewMode(m), cx);
        }
        self.toolbar_menu = match std::env::var("DIGIDAW_FINDER_MENU").as_deref() {
            Ok("view") => Some(crate::toolbar_menu::ToolbarMenu::View),
            Ok("layout") => Some(crate::toolbar_menu::ToolbarMenu::Layout),
            _ => None,
        };
        let now: Vec<Action> = match view.as_str() {
            "browser" => vec![Action::ShowBrowser],
            "downloads" => vec![Action::ShowSmartDownloads],
            "clean" => vec![Action::ShowSmartClean],
            "about" => vec![Action::ShowAboutMac],
            "dev" => vec![Action::ShowDevCaches],
            "installed" => vec![Action::ShowInstalled],
            "agents" => vec![Action::ShowAgents],
            "devices" => vec![Action::ShowDevices],
            "bookmarks" => vec![Action::ShowBookmarks],
            "search" => vec![Action::OpenSearch],
            "dual" => vec![
                Action::ShowBrowser,
                Action::SetLayout(digidaw_finder_core::LayoutKind::Columns2),
            ],
            "grid" => vec![
                Action::ShowBrowser,
                Action::SetLayout(digidaw_finder_core::LayoutKind::Grid4),
            ],
            "workspace" => vec![Action::ShowWorkspace(0)],
            // `DIGIDAW_FINDER_DIR` = kiri, `DIGIDAW_FINDER_DIR2` = kanan.
            "compare" => {
                let mut v = vec![
                    Action::ShowBrowser,
                    Action::SetLayout(digidaw_finder_core::LayoutKind::Columns2),
                ];
                if let Some(d) = std::env::var_os("DIGIDAW_FINDER_DIR2") {
                    v.push(Action::Navigate {
                        pane: 1,
                        path: PathBuf::from(d),
                    });
                }
                v.push(Action::ShowCompare);
                v
            }
            "shelf" => vec![Action::ShowBrowser, Action::ToggleShelf],
            "markdown" => std::env::var_os("DIGIDAW_FINDER_FILE")
                .map(|f| vec![Action::OpenMarkdown(PathBuf::from(f))])
                .unwrap_or_default(),
            _ => vec![Action::ShowBrowser],
        };
        for a in now {
            self.dispatch(a, cx);
        }
        // Keadaan yang butuh isi folder: tunggu scan selesai dulu.
        // Tree (mode List): buka folder pada `DIGIDAW_FINDER_CURSOR`, lalu folder pertama di dalamnya.
        if view == "tree" {
            let start: isize = std::env::var("DIGIDAW_FINDER_CURSOR")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let steps = vec![
                vec![
                    Action::MoveCursor {
                        delta: start,
                        extend: false,
                    },
                    Action::MoveHorizontal(1),
                ],
                vec![
                    Action::MoveCursor {
                        delta: 1,
                        extend: false,
                    },
                    Action::MoveHorizontal(1),
                ],
                vec![Action::MoveCursor {
                    delta: 2,
                    extend: false,
                }],
            ];
            cx.spawn(async move |this, cx| {
                for step in steps {
                    cx.background_executor()
                        .timer(Duration::from_millis(900))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        for a in step {
                            this.dispatch(a, cx);
                        }
                    });
                }
            })
            .detach();
            return;
        }
        let later: Vec<Action> = match view.as_str() {
            "peek" => vec![
                Action::MoveCursor {
                    // `DIGIDAW_FINDER_CURSOR`: geser kursor sebanyak ini dari awal (default 1).
                    delta: std::env::var("DIGIDAW_FINDER_CURSOR")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1),
                    extend: false,
                },
                Action::TogglePeek,
            ],
            "select" => vec![
                Action::MoveCursor {
                    delta: 2,
                    extend: false,
                },
                Action::MoveCursor {
                    delta: 2,
                    extend: true,
                },
            ],
            "rename" => vec![
                Action::MoveCursor {
                    delta: 1,
                    extend: false,
                },
                Action::BeginRename,
            ],
            "newfolder" => vec![Action::BeginNewFolder],
            // `DIGIDAW_FINDER_RENAME_FIND` / `_REPLACE` / `_TEMPLATE`: aturan awal untuk screenshot.
            "batchrename" => {
                let env = |k: &str| std::env::var(k).ok();
                let mut rule = digidaw_finder_core::RenameRule::default();
                if let Some(v) = env("DIGIDAW_FINDER_RENAME_FIND") {
                    rule.find = v;
                }
                if let Some(v) = env("DIGIDAW_FINDER_RENAME_REPLACE") {
                    rule.replace = v;
                }
                if let Some(v) = env("DIGIDAW_FINDER_RENAME_TEMPLATE") {
                    rule.template = v;
                }
                vec![
                    Action::SelectAll,
                    Action::BeginRename,
                    Action::SetRenameRule(rule),
                ]
            }
            "confirm" => vec![Action::BeginDeleteWorkspace(0)],
            "notice" => vec![Action::Notify {
                kind: NoticeKind::Error,
                text: "Could not move “report.pdf”: the disk is full".into(),
            }],
            _ => Vec::new(),
        };
        if later.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |this, cx| {
                for a in later {
                    this.dispatch(a, cx);
                }
            });
        })
        .detach();
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    // ---- Dispatch -----------------------------------------------------------------------------

    /// Satu-satunya titik perubahan state.
    pub fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        let was_markdown = self.state.view == View::Markdown;
        let effects = self.state.update(action);
        for effect in effects {
            self.run_effect(effect, cx);
        }
        // Keluar dari Markdown dengan perubahan belum disimpan: buffer tetap ada, beri tahu.
        if was_markdown
            && self.state.view != View::Markdown
            && let Some(doc) = &self.md
            && doc.is_dirty(cx)
        {
            let name = doc
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let text = format!("“{name}” has unsaved changes. Open it again to save.");
            let effects = self.state.update(Action::Notify {
                kind: NoticeKind::Info,
                text,
            });
            for effect in effects {
                self.run_effect(effect, cx);
            }
        }
        cx.notify();
    }

    /// Dispatch dari input pengguna (ada `Window`): sinkronkan fokus modal sesudahnya.
    pub(crate) fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        // Esc menutup dropdown toolbar lebih dulu.
        if action == Action::CloseModal && self.toolbar_menu.take().is_some() {
            cx.notify();
            return;
        }
        // Aksi apa pun selain membuka menu menutup context menu yang terbuka.
        if !matches!(
            action,
            Action::ShowContextMenu { .. } | Action::CloseContextMenu
        ) {
            self.state.context_menu = None;
        }
        self.dispatch(action, cx);
        self.sync_modal_focus(window, cx);
    }

    pub(crate) fn sync_modal_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let modal = self.state.modal.clone();
        match modal {
            Some(m) if m.takes_text() => {
                if self.input.is_none() {
                    let (text, placeholder, select) = input_defaults(&m);
                    let input = cx.new(|cx| TextInput::new(cx, &text, placeholder, select));
                    window.focus(&input.focus_handle(cx));
                    // Palet pencarian: setiap perubahan teks memulai pencarian baru (reducer
                    // mengabaikan teks yang sama, mis. saat hanya kursor yang bergerak).
                    self.input_sub = match m {
                        Modal::Search => Some(cx.observe(&input, |this, input, cx| {
                            let q = input.read(cx).text().to_string();
                            this.dispatch(Action::SearchQuery(q), cx);
                        })),
                        Modal::GoToFolder => Some(cx.observe(&input, |this, input, cx| {
                            let q = input.read(cx).text().to_string();
                            this.dispatch(Action::GoToQuery(q), cx);
                        })),
                        _ => None,
                    };
                    self.input = Some(input);
                }
            }
            Some(m) if m.takes_focus() => {
                self.input = None;
                if !self.modal_focused {
                    window.focus(&self.modal_focus);
                    self.modal_focused = true;
                }
            }
            _ => {
                self.input_sub = None;
                if self.input.take().is_some() || self.modal_focused {
                    self.modal_focused = false;
                    window.focus(&self.browser_focus);
                }
            }
        }
    }

    pub(crate) fn commit_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Enter di input halaman Rename = tombol Rename.
        if self.state.modal.is_none() && self.state.view == View::BatchRename {
            self.act(Action::CommitBatchRename, window, cx);
            return;
        }
        let text = self
            .input
            .as_ref()
            .map(|i| i.read(cx).text().to_string())
            .unwrap_or_default();
        self.act(Action::CommitModal(text), window, cx);
    }

    // ---- Effects ------------------------------------------------------------------------------

    fn run_effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
        match effect {
            Effect::Scan {
                pane,
                generation,
                dir,
                show_hidden,
                sort,
            } => {
                self.tags.retain(|p, _| p.parent() != Some(dir.as_path()));
                self.refresh_git(dir.clone(), cx);
                self.forget_columns(&dir);
                let dir_for_counts = dir.clone();
                let handle = self
                    .services
                    .scanner
                    .scan(dir, ListOptions { show_hidden }, sort);
                // Mengganti task lama = drop handle lama = scan lama dibatalkan.
                let scanned_dir = dir_for_counts;
                let queued_at = std::time::Instant::now();
                self.scan_tasks[pane] = Some(cx.spawn(async move |this, cx| {
                    let result = match handle.result().await {
                        Ok(out) => {
                            if std::env::var_os("DIGIDAW_FINDER_TRACE").is_some() {
                                eprintln!(
                                    "[trace] scan pane={pane} items={} took={:?} total={:?} dir={}",
                                    out.listing.nodes.len(),
                                    out.elapsed,
                                    queued_at.elapsed(),
                                    out.dir.display()
                                );
                            }
                            Ok(out.listing.nodes)
                        }
                        Err(ScanError::Cancelled) => return,
                        Err(e) => Err(e.to_string()),
                    };
                    let action = Action::ScanFinished {
                        pane,
                        generation,
                        result,
                    };
                    let _ = this.update(cx, |this, cx| {
                        this.forget_counts_in(&scanned_dir);
                        this.dispatch(action, cx)
                    });
                }));
            }
            Effect::ScanChildren {
                pane,
                generation,
                dir,
                show_hidden,
                sort: _,
            } => {
                let job = dir.clone();
                let rx = self.services.scanner.run(move || {
                    digidaw_finder_core::list_dir(&job, &ListOptions { show_hidden })
                        .map(|l| l.nodes)
                        .map_err(|e| e.to_string())
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(result) = rx.await {
                        let action = Action::ChildrenScanned {
                            pane,
                            generation,
                            dir,
                            result,
                        };
                        let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                    }
                })
                .detach();
            }
            Effect::Watch { pane, dir } => self.watch(pane, dir, cx),
            Effect::SearchNames { generation, query } => self.search_names(generation, query, cx),
            Effect::SearchContent {
                generation,
                query,
                root,
            } => self.search_content(generation, query, root, cx),
            Effect::CancelSearch => self.cancel_search(),
            Effect::LoadHome => self.load_home(cx),
            Effect::PlanDownloads { dir } => self.plan_downloads_effect(dir, cx),
            Effect::ScanClean => self.scan_clean_effect(cx),
            Effect::ScanUsage => self.scan_usage_effect(cx),
            Effect::OpenUrl(url) => cx.open_url(&url),
            Effect::LoadAbout => self.load_about_effect(cx),
            Effect::Launch {
                name,
                program,
                args,
            } => self.launch_effect(name, program, args, cx),
            Effect::ScanDevCaches => self.scan_dev_caches_effect(cx),
            Effect::LoadInstalled => self.load_installed_effect(cx),
            Effect::LoadAgents => self.load_agents_effect(cx),
            Effect::WatchDevices => self.watch_devices_effect(cx),
            Effect::Eject { path, name } => {
                let job = path.clone();
                let rx = self
                    .services
                    .previews
                    .run(move || digidaw_finder_platform::eject_volume(&job));
                cx.spawn(async move |this, cx| {
                    let error = match rx.await {
                        Ok(Ok(())) => None,
                        Ok(Err(e)) => Some(e),
                        Err(_) => Some("interrupted".into()),
                    };
                    let action = Action::EjectFinished { path, name, error };
                    let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                })
                .detach();
            }
            Effect::TrashStats(dir) => {
                let job = dir.clone();
                let rx = self
                    .services
                    .scanner
                    .run(move || digidaw_finder_core::trash_stats(&job));
                cx.spawn(async move |this, cx| {
                    let result = match rx.await {
                        Ok(r) => r.map_err(|e| e.to_string()),
                        Err(_) => Err("interrupted".into()),
                    };
                    let action = Action::TrashStatsLoaded { dir, result };
                    let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                })
                .detach();
            }
            Effect::EmptyTrash(dir) => {
                let rx = self
                    .services
                    .scanner
                    .run(move || digidaw_finder_core::empty_trash(&dir));
                cx.spawn(async move |this, cx| {
                    let result = match rx.await {
                        Ok(r) => r.map_err(|e| e.to_string()),
                        Err(_) => Err("interrupted".into()),
                    };
                    let _ = this.update(cx, |this, cx| {
                        this.dispatch(Action::TrashEmptied(result), cx)
                    });
                })
                .detach();
            }
            Effect::CompleteGoTo {
                generation,
                text,
                home,
                cwd,
            } => {
                let rx = self
                    .services
                    .previews
                    .run(move || digidaw_finder_core::suggest_goto(&text, &home, &cwd));
                cx.spawn(async move |this, cx| {
                    let items = rx.await.unwrap_or_default();
                    let action = Action::GoToSuggestions { generation, items };
                    let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                })
                .detach();
            }
            Effect::ResolveGoTo { text, home, cwd } => {
                let rx = self.services.previews.run(move || {
                    let path = digidaw_finder_core::resolve_goto(&text, &home, &cwd);
                    digidaw_finder_core::check_goto(&path)
                });
                cx.spawn(async move |this, cx| {
                    let result = rx.await.unwrap_or_else(|_| Err("interrupted".into()));
                    let _ = this.update(cx, |this, cx| {
                        this.dispatch(Action::GoToResolved(result), cx)
                    });
                })
                .detach();
            }
            Effect::MountServer(addr) => {
                let url = addr.url();
                let rx = self
                    .services
                    .previews
                    .run(move || digidaw_finder_platform::mount_server(&addr));
                cx.spawn(async move |this, cx| {
                    let result = rx.await.unwrap_or_else(|_| Err("interrupted".into()));
                    let action = Action::ServerMounted { url, result };
                    let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                })
                .detach();
            }
            Effect::FetchLinkPreview { url } => self.fetch_link_preview_effect(url, cx),
            Effect::LoadMarkdown(path) => self.load_markdown_effect(path, cx),
            Effect::PanesResized { count } => {
                for pane in count..MAX_PANES {
                    self.scan_tasks[pane] = None;
                    self.watches[pane] = None;
                }
            }
            Effect::Run(op) => {
                let trash = self.services.trash.clone();
                let job = op.clone();
                let rx = self.services.scanner.run(move || execute(&job, &*trash));
                cx.spawn(async move |this, cx| {
                    let result = rx.await.unwrap_or_else(|_| OpResult {
                        record: None,
                        errors: vec!["The operation was interrupted".into()],
                    });
                    let action = Action::OpFinished { op, result };
                    let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                })
                .detach();
            }
            Effect::CompareFolders {
                generation,
                left,
                right,
            } => self.compare_effect(generation, left, right, cx),
            Effect::WritePasteboard(paths) => {
                if !digidaw_finder_platform::write_file_paths(&paths) {
                    let msg = "Could not put the items on the clipboard";
                    self.dispatch(
                        Action::Notify {
                            kind: digidaw_finder_core::NoticeKind::Error,
                            text: msg.into(),
                        },
                        cx,
                    );
                }
            }
            Effect::Revert { direction, entry } => {
                let trash = self.services.trash.clone();
                let rx = self.services.scanner.run(move || {
                    let out = revert(&entry.record, &*trash);
                    let errors = out.errors.iter().map(|e| e.error.to_string()).collect();
                    (entry.label, out.record, errors)
                });
                cx.spawn(async move |this, cx| {
                    let action = match rx.await {
                        Ok((label, record, errors)) => Action::RevertFinished {
                            direction,
                            label,
                            record,
                            errors,
                        },
                        Err(_) => Action::Notify {
                            kind: NoticeKind::Error,
                            text: "Undo was interrupted".into(),
                        },
                    };
                    let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                })
                .detach();
            }
            Effect::Open(path) => {
                // Path absolut: `open` tidak akan membaca nama berawalan "-" sebagai opsi.
                if path.is_absolute() {
                    cx.open_with_system(&path);
                }
            }
            Effect::SaveConfig => {
                let Some(path) = self.services.config_path.clone() else {
                    return;
                };
                let config = self.state.config.clone();
                let rx = self.services.scanner.run(move || config.save(&path));
                cx.spawn(async move |this, cx| {
                    if let Ok(Err(e)) = rx.await {
                        let action = Action::Notify {
                            kind: NoticeKind::Error,
                            text: format!("Could not save settings: {e}"),
                        };
                        let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                    }
                })
                .detach();
            }
            Effect::ScrollToCursor { pane } => {
                if let (Some(p), Some(h)) = (self.state.panes.get(pane), self.scroll.get(pane))
                    && let Some(c) = p.cursor()
                {
                    // Mode Icons: daftar virtualnya per baris grid.
                    let item = match p.mode() {
                        digidaw_finder_core::ViewMode::Icons => c / self.widths.cols(pane),
                        _ => c,
                    };
                    h.scroll_to_item(item, ScrollStrategy::Top);
                }
            }
            Effect::DismissLater { id, kind } => {
                let delay = match kind {
                    NoticeKind::Info => Duration::from_secs(3),
                    NoticeKind::Error => Duration::from_secs(8),
                };
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let action = Action::DismissNotice(id);
                    let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                })
                .detach();
            }
            Effect::CheckWorkspace { workspace, paths } => {
                let rx = self.services.scanner.run(move || {
                    let volumes = Path::new("/Volumes");
                    paths
                        .iter()
                        .map(|p| item_status(p, volumes))
                        .collect::<Vec<ItemStatus>>()
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(statuses) = rx.await {
                        let action = Action::WorkspaceChecked {
                            workspace,
                            statuses,
                        };
                        let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                    }
                })
                .detach();
            }
            Effect::ShowShelf(show) => self.show_shelf(show, cx),
            Effect::CopyText(text) => cx.write_to_clipboard(gpui::ClipboardItem::new_string(text)),
            Effect::OpenWith(path) => {
                if digidaw_finder_platform::SUPPORTS_APP_LIST {
                    let apps = digidaw_finder_platform::apps_for(&path);
                    self.load_app_icons(&apps, cx);
                    self.dispatch(Action::AppsListed { path, apps }, cx);
                } else {
                    self.open_with(None, &path, cx);
                }
            }
            Effect::ToggleTag { paths, tag } => self.toggle_tag(paths, tag, cx),
            Effect::LoadInfo(path) => {
                let rx = self
                    .services
                    .scanner
                    .run(move || digidaw_finder_core::file_info(&path).map_err(|e| e.to_string()));
                cx.spawn(async move |this, cx| {
                    if let Ok(info) = rx.await {
                        let action = Action::InfoLoaded(info);
                        let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
                    }
                })
                .detach();
            }
        }
    }

    pub(crate) fn open_with(&mut self, app: Option<&Path>, path: &Path, cx: &mut Context<Self>) {
        let (program, args) = digidaw_finder_platform::open_with_command(app, path);
        self.launch_effect("Open With".into(), program, args, cx);
    }

    fn load_app_icons(&mut self, apps: &[PathBuf], cx: &mut Context<Self>) {
        let missing: Vec<_> = apps
            .iter()
            .filter(|a| !self.app_icons.contains_key(*a))
            .cloned()
            .collect();
        for app in missing {
            let job = app.clone();
            let rx = self
                .services
                .previews
                .run(move || digidaw_finder_platform::app_icon(&job));
            cx.spawn(async move |this, cx| {
                if let Ok(Some(png)) = rx.await {
                    let _ = this.update(cx, |this, cx| {
                        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
                        this.app_icons.insert(app, Arc::new(image));
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    pub(crate) fn file_tags(&mut self, path: &Path, cx: &mut Context<Self>) -> Vec<String> {
        if !digidaw_finder_platform::SUPPORTS_TAGS {
            return Vec::new();
        }
        if let Some(v) = self.tags.get(path) {
            return v.clone().unwrap_or_default();
        }
        self.tags.insert(path.to_path_buf(), None);
        let job = path.to_path_buf();
        let rx = self
            .services
            .previews
            .run(move || digidaw_finder_platform::read_tags(&job));
        let key = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            if let Ok(tags) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.tags.insert(key, Some(tags));
                    cx.notify();
                });
            }
        })
        .detach();
        Vec::new()
    }

    /// Pasang tag ke semua item; bila semuanya sudah punya, lepas.
    fn toggle_tag(&mut self, paths: Vec<PathBuf>, tag: &'static str, cx: &mut Context<Self>) {
        let job = paths.clone();
        let rx = self.services.scanner.run(move || {
            let current: Vec<_> = job
                .iter()
                .map(|p| digidaw_finder_platform::read_tags(p))
                .collect();
            let remove = current.iter().all(|t| t.iter().any(|t| t == tag));
            let mut error = None;
            for (path, mut tags) in job.iter().zip(current) {
                tags.retain(|t| t != tag);
                if !remove {
                    tags.push(tag.to_string());
                }
                if let Err(e) = digidaw_finder_platform::write_tags(path, &tags) {
                    error = Some(e);
                }
            }
            error
        });
        cx.spawn(async move |this, cx| {
            if let Ok(error) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    for path in &paths {
                        this.tags.remove(path);
                    }
                    if let Some(e) = error {
                        let action = Action::Notify {
                            kind: NoticeKind::Error,
                            text: format!("Could not set tag: {e}"),
                        };
                        this.dispatch(action, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn watch(&mut self, pane: usize, dir: PathBuf, cx: &mut Context<Self>) {
        if self.watches[pane].as_ref().is_some_and(|w| w.dir == dir) {
            return;
        }
        self.watches[pane] = None;
        let Ok((watcher, mut rx)) = DirWatcher::watch(&dir, WATCH_DEBOUNCE) else {
            // Tanpa watcher, panel tetap berfungsi (refresh manual dengan Cmd+R).
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                let reload = Action::Reload { pane };
                if this
                    .update(cx, |this, cx| this.dispatch(reload, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        self.watches[pane] = Some(PaneWatch {
            dir,
            _watcher: watcher,
            _task: task,
        });
    }

    /// iCloud Drive dicek sekali; `/Volumes` dibaca ulang tiap beberapa detik (murah: satu
    /// `read_dir` kecil di pool I/O) untuk mendeteksi drive yang dipasang/dilepas.
    fn poll_locations(scanner: &Scanner, home: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        let scanner = scanner.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(icloud) = scanner.run(move || icloud_drive(&home)).await {
                let _ = this.update(cx, |this, cx| this.dispatch(Action::SetICloud(icloud), cx));
            }
            loop {
                let Ok(volumes) = scanner.run(|| list_volumes(Path::new("/Volumes"))).await else {
                    break;
                };
                // Render ulang seluruh jendela hanya bila daftarnya benar-benar berubah.
                let changed = this.update(cx, |this, cx| {
                    if this.state.volumes != volumes {
                        this.dispatch(Action::VolumesChanged(volumes), cx);
                    }
                });
                if changed.is_err() {
                    break;
                }
                cx.background_executor().timer(VOLUME_POLL).await;
            }
        })
    }

    fn show_shelf(&mut self, show: bool, cx: &mut Context<Self>) {
        if !show {
            if let Some(handle) = self.shelf.take() {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
            return;
        }
        if self.shelf.is_some() {
            return;
        }
        let (w, h) = SHELF_SIZE;
        let origin = match cx.primary_display() {
            Some(display) => {
                let b = display.bounds();
                point(
                    b.origin.x + b.size.width - px(w + 12.),
                    b.origin.y + px(120.),
                )
            }
            None => point(px(40.), px(120.)),
        };
        let main = cx.entity().downgrade();
        let pinned = self.state.config.shelf.clone();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin,
                    size: size(px(w), px(h)),
                })),
                titlebar: None,
                focus: false,
                kind: WindowKind::PopUp,
                is_movable: true,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| ShelfView::new(main, pinned, cx)),
        );
        match opened {
            Ok(handle) => self.shelf = Some(handle),
            Err(e) => {
                self.state.shelf_open = false;
                let action = Action::Notify {
                    kind: NoticeKind::Error,
                    text: format!("Could not open the Drop Shelf: {e}"),
                };
                self.dispatch(action, cx);
            }
        }
    }

    // ---- Drag keluar --------------------------------------------------------------------------

    pub(crate) fn arm_drag(&mut self, pane: usize, ix: usize, event: &MouseDownEvent) {
        let Some(p) = self.state.panes.get(pane) else {
            return;
        };
        if self.interaction.is_busy() {
            return;
        }
        let Some(node) = p.nodes().get(ix) else {
            return;
        };
        // Item terpilih → seret seluruh seleksi; selain itu hanya item ini.
        let paths = if p.is_selected(ix) {
            p.selected_paths()
        } else {
            vec![node.path.clone()]
        };
        self.pending_drag = Some(PendingDrag {
            paths,
            origin: event.position,
        });
    }

    pub(crate) fn maybe_start_drag(&mut self, event: &MouseMoveEvent, window: &mut Window) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.pending_drag = None;
            return;
        }
        // Tanpa drag native, GPUI yang menyeret; `pending_drag` harus tetap ada sampai drop.
        if !digidaw_finder_platform::SUPPORTS_DRAG_OUT {
            return;
        }
        let Some(pending) = &self.pending_drag else {
            return;
        };
        let d = event.position - pending.origin;
        let dist = f32::from(d.x).abs() + f32::from(d.y).abs();
        if dist < DRAG_THRESHOLD {
            return;
        }
        let Some(pending) = self.pending_drag.take() else {
            return;
        };
        if let Err(e) = digidaw_finder_platform::start_file_drag(window, &pending.paths) {
            eprintln!("Digidaw Finder: drag failed: {e}");
        }
    }
}

fn input_defaults(modal: &Modal) -> (String, &'static str, std::ops::Range<usize>) {
    match modal {
        Modal::Rename { original, .. } => {
            // Pilih nama tanpa ekstensi, seperti Finder.
            let end = match original.rfind('.') {
                Some(i) if i > 0 => i,
                _ => original.len(),
            };
            (original.clone(), "", 0..end)
        }
        Modal::NewFile { suggested, .. } => {
            let end = suggested.rfind('.').unwrap_or(suggested.len());
            (suggested.clone(), "", 0..end)
        }
        Modal::NewFolder { suggested, .. }
        | Modal::SaveLayout { suggested }
        | Modal::NewWorkspace { suggested } => (suggested.clone(), "", 0..suggested.len()),
        Modal::NewCollection { suggested } => (suggested.clone(), "", 0..suggested.len()),
        Modal::AddBookmark { .. } => (String::new(), "https://example.com", 0..0),
        Modal::ConnectServer => (String::new(), "smb://192.168.1.10/Public", 0..0),
        Modal::GoToFolder => (String::new(), "~/Documents or /Volumes/Backup", 0..0),
        _ => (String::new(), "Search folders and files", 0..0),
    }
}

/// Daftarkan handler action GPUI → `digidaw_finder_core::Action`.
macro_rules! on_actions {
    ($el:expr, $cx:expr, |$this:ident, $page:ident| { $($ty:ty => $action:expr),* $(,)? }) => {
        $el $(
            .on_action($cx.listener(|$this: &mut MainView, _: &$ty, window, cx| {
                #[allow(unused_variables)]
                let $page = $this.page_size();
                let action = $action;
                $this.act(action, window, cx)
            }))
        )*
    };
}

impl MainView {
    /// ↑/↓: satu baris grid di mode Icons, satu item di mode lain.
    fn row_step(&self) -> isize {
        let pane = self.state.active;
        match self.state.panes[pane].mode() {
            digidaw_finder_core::ViewMode::Icons => self.widths.cols(pane) as isize,
            _ => 1,
        }
    }

    /// ←/→: halaman PDF saat Peek terbuka; selain itu menurut mode tampilan.
    fn horizontal(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.modal == Some(Modal::Peek) {
            self.peek_page(delta, cx);
            return;
        }
        self.act(Action::MoveHorizontal(delta), window, cx);
    }

    fn page_size(&self) -> isize {
        // Perkiraan baris yang terlihat; cukup untuk PageUp/PageDown.
        20
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Modal bisa tertutup oleh hasil async; pastikan fokus kembali ke browser.
        self.sync_modal_focus(window, cx);
        self.sync_rename_inputs(window, cx);
        self.sync_peek(cx);
        let theme = Theme::get(cx);
        use digidaw_finder_core::LayoutKind as L;

        let root = div()
            .id("main")
            .key_context("DigidawFinder")
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .bg(theme.bg)
            .text_color(theme.text)
            .text_size(px(13.));

        let root = on_actions!(root, cx, |this, page| {
            MoveUp => Action::MoveCursor { delta: -this.row_step(), extend: false },
            MoveDown => Action::MoveCursor { delta: this.row_step(), extend: false },
            ExtendUp => Action::MoveCursor { delta: -this.row_step(), extend: true },
            ExtendDown => Action::MoveCursor { delta: this.row_step(), extend: true },
            ViewAsIcons => Action::SetViewMode(digidaw_finder_core::ViewMode::Icons),
            ViewAsList => Action::SetViewMode(digidaw_finder_core::ViewMode::List),
            ViewAsColumns => Action::SetViewMode(digidaw_finder_core::ViewMode::Columns),
            ViewAsGallery => Action::SetViewMode(digidaw_finder_core::ViewMode::Gallery),
            MoveHome => Action::CursorEdge { end: false, extend: false },
            MoveEnd => Action::CursorEdge { end: true, extend: false },
            ExtendHome => Action::CursorEdge { end: false, extend: true },
            ExtendEnd => Action::CursorEdge { end: true, extend: true },
            PageUp => Action::MoveCursor { delta: -page, extend: false },
            PageDown => Action::MoveCursor { delta: page, extend: false },
            Open => Action::OpenCursor,
            GoUp => Action::GoUp,
            GoBack => Action::GoBack,
            GoForward => Action::GoForward,
            SwitchPane => Action::FocusOtherPane,
            CopyToOther => Action::CopyToOther,
            MoveToOther => Action::MoveToOther,
            CompareFolders => Action::ShowCompare,
            CopyFiles => Action::CopySelection,
            CutFiles => Action::CutSelection,
            PasteFiles => Action::Paste {
                pasteboard: digidaw_finder_platform::read_file_paths(),
                move_items: false,
            },
            PasteMoveFiles => Action::Paste {
                pasteboard: digidaw_finder_platform::read_file_paths(),
                move_items: true,
            },
            TrashSelected => Action::TrashSelected,
            Rename => Action::BeginRename,
            NewFolder => Action::BeginNewFolder,
            Undo => Action::Undo,
            Redo => Action::Redo,
            Search => Action::OpenSearch,
            Peek => Action::TogglePeek,
            GetInfo => Action::GetInfo,
            NewTab => Action::NewTab,
            CloseTab => Action::CloseActiveTab,
            NextTab => Action::CycleTab(1),
            PrevTab => Action::CycleTab(-1),
            Duplicate => Action::Duplicate,
            SelectAll => Action::SelectAll,
            ToggleHidden => Action::ToggleHidden,
            Reload => Action::Reload { pane: this.state.active },
            AddToSidebar => Action::SidebarAdd(this.state.active_pane().dir().to_path_buf()),
            LayoutSingle => Action::SetLayout(L::Single),
            LayoutColumns2 => Action::SetLayout(L::Columns2),
            LayoutRows2 => Action::SetLayout(L::Rows2),
            LayoutColumns3 => Action::SetLayout(L::Columns3),
            LayoutGrid4 => Action::SetLayout(L::Grid4),
            SaveLayout => Action::BeginSaveLayout,
            ToggleShelf => Action::ToggleShelf,
            PinToShelf => Action::PinToShelf(this.state.active_pane().dir().to_path_buf()),
            NewWorkspace => Action::BeginNewWorkspace,
            ConnectToServer => Action::BeginConnectServer,
            GoToFolder => Action::BeginGoToFolder,
            EmptyTrash => Action::BeginEmptyTrash,
            GoHome => Action::ShowHome,
            OpenTool1 => Action::OpenWithTool(0),
            OpenTool2 => Action::OpenWithTool(1),
            OpenTool3 => Action::OpenWithTool(2),
            OpenTool4 => Action::OpenWithTool(3),
            EditMarkdown => Action::OpenMarkdownCursor,
            ShowDevCaches => Action::ShowDevCaches,
            ShowInstalled => Action::ShowInstalled,
            ShowAgents => Action::ShowAgents,
            ShowDevices => Action::ShowDevices,
            ShowBookmarks => Action::ShowBookmarks,
            SearchUp => Action::SearchMove(-1),
            SearchDown => Action::SearchMove(1),
            ConfirmAlt => Action::SearchActivate { index: None, with_system: true },
            Cancel => Action::CloseModal,
        });
        let root = root
            .on_action(
                cx.listener(|this, _: &PeekPrevPage, window, cx| this.horizontal(-1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PeekNextPage, window, cx| this.horizontal(1, window, cx)),
            );

        let sidebar = self.render_sidebar(&theme, cx);
        let toolbar = self.render_toolbar(&theme, cx);
        let content = match self.state.view {
            View::Home => self.render_home(&theme, cx),
            View::SmartDownloads => self.render_smart_downloads(&theme, cx),
            View::SmartClean => self.render_smart_clean(&theme, cx),
            View::AboutMac => self.render_about(&theme, cx),
            View::DevCaches => self.render_dev_caches(&theme, cx),
            View::Installed => self.render_installed(&theme, cx),
            View::Agents => self.render_agents(&theme, cx),
            View::Devices => self.render_devices(&theme, cx),
            View::Bookmarks => self.render_bookmarks(&theme, cx),
            View::Markdown => self.render_markdown(&theme, window, cx),
            View::Browser => self.render_pane_grid(&theme, cx),
            View::Workspace(ix) => self.render_workspace_page(ix, &theme, cx),
            View::Compare => self.render_compare(&theme, cx),
            View::BatchRename => self.render_batch_rename(&theme, cx),
        };
        let status = self.render_status_bar(&theme, cx);
        let modal = self.render_modal(&theme, cx);
        let notices = self.render_notices(&theme, cx);

        // Tombol samping mouse (dan gestur tiga jari macOS, yang GPUI kirim sebagai tombol ini).
        let root = root
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.act(Action::GoBack, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.act(Action::GoForward, window, cx)),
            );

        root.on_action(cx.listener(|this, _: &Confirm, window, cx| this.commit_modal(window, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                this.pointer_moved(ev, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.pointer_released(cx)),
            )
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(toolbar)
                    .child(
                        div()
                            .id("browser")
                            // Editor Markdown menerima Space/Tab/Enter sebagai teks, jadi
                            // shortcut daftar file tidak berlaku di sana.
                            .when(
                                !matches!(self.state.view, View::Markdown | View::BatchRename)
                                    && self.inline_rename().is_none(),
                                |d| d.key_context("FileBrowser"),
                            )
                            .on_key_down(
                                cx.listener(|this, ev, window, cx| this.type_ahead(ev, window, cx)),
                            )
                            .track_focus(&self.browser_focus)
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(content),
                    )
                    .child(status),
            )
            .children(self.render_context_overlay(&theme, cx))
            .children(self.band_overlay(&theme))
            .children(modal)
            .child(notices)
    }
}

impl MainView {
    /// Context menu mengambang di titik klik kanan; `None` bila tidak terbuka.
    ///
    /// Elemen menu dibangun di luar `deferred()` (listener tidak boleh dibuat selama
    /// deferred drawing — GPUI panic `defer_draw during deferred drawing`).
    fn render_context_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.state.context_menu.as_ref()?.clone();
        let positioned = gpui::anchored()
            .position(self.ctx_pos)
            .snap_to_window()
            .child(self.render_context_menu(&menu, theme, cx));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(deferred(positioned).with_priority(3))
                .into_any_element(),
        )
    }
}

impl Focusable for MainView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.browser_focus.clone()
    }
}
