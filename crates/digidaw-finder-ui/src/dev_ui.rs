//! Fitur developer: status git di path bar, buka di terminal/editor, cache developer, paket
//! terpasang, dan bookmark. Effect dijalankan di pool I/O; hasilnya kembali lewat reducer atau
//! (untuk data tampilan saja) disimpan langsung di `MainView`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use digidaw_finder_core::{Action, NoticeKind, Suggestion, url_host};
use digidaw_finder_index::{
    CancelToken, GitInfo, InstalledReport, Manager, cached_image, counts, cross_manager_duplicates,
    dev_caches, fetch_image, fetch_link_preview, git_info, launch, rarely_used,
};
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, ObjectFit, SharedString, div, img, prelude::*, px,
};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::Theme;

/// Paket dianggap jarang dipakai setelah sekian hari tanpa akses ke binernya.
const RARELY_USED_DAYS: u64 = 180;

/// Status git satu folder. Info lama tetap tampil selama dimuat ulang (tanpa kedip).
#[derive(Default)]
pub(crate) struct GitSlot {
    pub info: Option<GitInfo>,
    loading: bool,
    /// Ada perubahan selama pemuatan berjalan → muat sekali lagi sesudahnya.
    stale: bool,
}

/// Data halaman yang hanya untuk tampilan (tidak lewat reducer).
#[derive(Default)]
pub(crate) struct DevData {
    pub git: HashMap<PathBuf, GitSlot>,
    pub installed: Option<InstalledReport>,
    pub installed_loading: bool,
    /// Gambar pratinjau bookmark: URL gambar → file cache (`None` = gagal/sedang diambil).
    pub link_images: HashMap<String, Option<PathBuf>>,
    pub fetching: HashSet<String>,
    /// Tool yang aplikasinya ditemukan (sejajar `config.open_tools`).
    pub tools_available: Vec<bool>,
}

fn image_cache_dir() -> Option<PathBuf> {
    std::env::home_dir().map(|h| {
        h.join("Library/Caches")
            .join(digidaw_finder_core::APP_DIR_NAME)
            .join("bookmarks")
    })
}

/// Apakah aplikasi untuk `open -a <App>` ada di lokasi umum. Tool lain dianggap tersedia jika
/// programnya ada.
pub(crate) fn tool_available(tool: &digidaw_finder_core::OpenTool, home: &Path) -> bool {
    match tool.app_name() {
        Some(app) => {
            let bundle = format!("{app}.app");
            [
                PathBuf::from("/Applications"),
                PathBuf::from("/Applications/Utilities"),
                PathBuf::from("/System/Applications"),
                PathBuf::from("/System/Applications/Utilities"),
                home.join("Applications"),
            ]
            .iter()
            .any(|d| d.join(&bundle).exists())
        }
        None => tool.program.is_file(),
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl MainView {
    // ---- Git ----------------------------------------------------------------------------------

    /// Muat (ulang) status git folder `dir`. Dipanggil setiap kali panel memindai folder, jadi
    /// perubahan dari watcher ikut memperbarui status.
    pub(crate) fn refresh_git(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let slot = self.dev.git.entry(dir.clone()).or_default();
        if slot.loading {
            slot.stale = true;
            return;
        }
        slot.loading = true;
        let job = dir.clone();
        let rx = self.services.previews.run(move || git_info(&job));
        cx.spawn(async move |this, cx| {
            let info = rx.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                let again = match this.dev.git.get_mut(&dir) {
                    Some(slot) => {
                        slot.info = info;
                        slot.loading = false;
                        std::mem::take(&mut slot.stale)
                    }
                    None => false,
                };
                if again {
                    this.refresh_git(dir, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn git_for(&self, dir: &Path) -> Option<&GitInfo> {
        self.dev.git.get(dir)?.info.as_ref()
    }

    /// Lencana git untuk path bar: ikon cabang, nama branch, dan jumlah perubahan (nilai
    /// instrumen → warna cool, font mono).
    pub(crate) fn render_git_badge(
        &self,
        dir: &Path,
        theme: &Theme,
        cx: &gpui::App,
    ) -> Option<AnyElement> {
        let info = self.git_for(dir)?;
        let mono = crate::theme::mono(cx);
        let (changes, color) = match info.changes {
            0 => ("clean".to_string(), theme.text_muted),
            1 => ("1 change".to_string(), theme.cool),
            n => (format!("{n} changes"), theme.cool),
        };
        Some(
            div()
                .flex_none()
                .ml_2()
                .pl_2()
                .h(px(20.))
                .flex()
                .items_center()
                .gap_2()
                .border_l_1()
                .border_color(theme.border)
                .text_size(px(crate::theme::size::CAPTION))
                .font_family(mono)
                .child(crate::icons::icon(
                    crate::icons::Icon::GitBranch,
                    12.,
                    theme.cool,
                ))
                .child(
                    div()
                        .text_color(theme.text_secondary)
                        .child(info.branch.clone()),
                )
                .child(div().text_color(color).child(changes))
                .into_any_element(),
        )
    }

    // ---- Buka di terminal/editor ------------------------------------------------------------

    pub(crate) fn launch_effect(
        &mut self,
        name: String,
        program: PathBuf,
        args: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let rx = self.services.previews.run(move || launch(&program, &args));
        cx.spawn(async move |this, cx| {
            let error = match rx.await {
                Ok(Ok(())) => return,
                Ok(Err(e)) => e,
                Err(_) => "interrupted".into(),
            };
            let action = Action::Notify {
                kind: NoticeKind::Error,
                text: format!("Could not open in {name}: {error}"),
            };
            let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
        })
        .detach();
    }

    // ---- Cache developer --------------------------------------------------------------------

    pub(crate) fn scan_dev_caches_effect(&mut self, cx: &mut Context<Self>) {
        let home = self.state.home.clone();
        let rx = self
            .services
            .scanner
            .run(move || dev_caches(&home, SystemTime::now(), &CancelToken::new()));
        cx.spawn(async move |this, cx| {
            let found = rx.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.dispatch(Action::DevCachesScanned(found), cx)
            });
        })
        .detach();
    }

    pub(crate) fn render_dev_caches(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let st = &self.state;
        let page = self.page(
            "dev-caches",
            "Developer Caches",
            "Package caches and build folders that tools recreate on demand. Nothing is selected until you choose; everything goes to the Trash.",
            theme,
        );
        if st.dev_loading && st.dev_caches.is_empty() {
            return page
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child("Measuring caches and looking for inactive projects…"),
                )
                .into_any_element();
        }
        if st.dev_caches.is_empty() {
            return page
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child("No developer caches or inactive project folders found."),
                )
                .into_any_element();
        }
        let row = |s: &Suggestion, cx: &mut Context<Self>| {
            let on = st.dev_selected.contains(&s.id);
            self.suggestion_row(s, on, Action::ToggleDevCache(s.id.clone()), theme, cx)
        };
        let known: Vec<_> = st
            .dev_caches
            .iter()
            .filter(|s| s.category == digidaw_finder_core::CleanCategory::SafeToClear)
            .map(|s| row(s, cx))
            .collect();
        let projects: Vec<_> = st
            .dev_caches
            .iter()
            .filter(|s| s.category == digidaw_finder_core::CleanCategory::YourCall)
            .map(|s| row(s, cx))
            .collect();
        let total: u64 = st.dev_caches.iter().map(|s| s.bytes).sum();
        let selected: Vec<&Suggestion> = st
            .dev_caches
            .iter()
            .filter(|s| st.dev_selected.contains(&s.id))
            .collect();
        let selected_bytes: u64 = selected.iter().map(|s| s.bytes).sum();
        let all = selected.len() == st.dev_caches.len();

        page.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().text_color(theme.text_muted).child(format!(
                    "{} items, {} in total{}",
                    st.dev_caches.len(),
                    format::size(total),
                    if st.dev_loading {
                        ", refreshing…"
                    } else {
                        ""
                    }
                )))
                .child(self.link_button(
                    "dev-all",
                    if all { "Select none" } else { "Select all" },
                    theme,
                    Action::SelectAllDevCaches(!all),
                    cx,
                )),
        )
        .when(!known.is_empty(), |d| {
            d.child(
                Self::panel_with(theme, "Tool caches", Some("Downloaded again when needed"))
                    .children(known),
            )
        })
        .when(!projects.is_empty(), |d| {
            d.child(
                Self::panel_with(
                    theme,
                    "Inactive projects",
                    Some(format!(
                        "Untouched for {}+ days",
                        digidaw_finder_index::INACTIVE_PROJECT_DAYS
                    )),
                )
                .children(projects),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(self.primary_button(
                    "dev-go",
                    format!(
                        "Move {} to Trash ({})…",
                        selected.len(),
                        format::size(selected_bytes)
                    ),
                    !selected.is_empty() && st.busy.is_none(),
                    theme,
                    Action::BeginCleanDevCaches,
                    cx,
                ))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.text_muted)
                        .child("You'll be asked to confirm. ⌘Z puts items back."),
                ),
        )
        .into_any_element()
    }

    // ---- Paket terpasang --------------------------------------------------------------------

    pub(crate) fn load_installed_effect(&mut self, cx: &mut Context<Self>) {
        if self.dev.installed_loading {
            return;
        }
        self.dev.installed_loading = true;
        let home = self.state.home.clone();
        let rx = self
            .services
            .previews
            .run(move || digidaw_finder_index::installed_packages(&home));
        cx.spawn(async move |this, cx| {
            let report = rx.await.ok();
            let _ = this.update(cx, |this, cx| {
                this.dev.installed_loading = false;
                if report.is_some() {
                    this.dev.installed = report;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_installed(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page(
            "installed",
            "Installed Tools",
            "Packages from Homebrew, npm (global), and pip. Read-only: Digidaw Finder does not install or remove packages.",
            theme,
        );
        let Some(report) = &self.dev.installed else {
            return page
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child("Asking Homebrew, npm, and pip… (this can take a few seconds)"),
                )
                .into_any_element();
        };
        let muted = |t: String| {
            div()
                .text_size(px(12.))
                .text_color(theme.text_muted)
                .child(t)
        };

        // Ringkasan.
        let n = counts(&report.packages);
        let mut summary = Self::panel(theme, "Package managers");
        let parts: Vec<String> = [Manager::Homebrew, Manager::Npm, Manager::Pip]
            .into_iter()
            .filter_map(|m| n.get(&m).map(|c| format!("{} {c}", m.label())))
            .collect();
        summary = summary.child(if parts.is_empty() {
            "No packages found".to_string()
        } else {
            parts.join(", ")
        });
        for (m, note) in &report.notes {
            summary = summary.child(muted(format!("{}: {note}", m.label())));
        }
        summary = summary.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.link_button(
                    "installed-refresh",
                    "Refresh",
                    theme,
                    Action::ShowInstalled,
                    cx,
                ))
                .when(self.dev.installed_loading, |d| {
                    d.child(muted("Refreshing…".into()))
                }),
        );

        // Duplikat lintas pengelola.
        let dupes = cross_manager_duplicates(&report.packages);
        let mut dupe_panel = Self::panel(theme, "In more than one manager");
        if dupes.is_empty() {
            dupe_panel =
                dupe_panel.child(muted("None — every package comes from one manager.".into()));
        }
        for (name, managers) in &dupes {
            let labels: Vec<&str> = managers.iter().map(|m| m.label()).collect();
            dupe_panel = dupe_panel.child(
                div()
                    .flex()
                    .gap_3()
                    .child(div().w(px(220.)).flex_none().child(name.clone()))
                    .child(muted(labels.join(", "))),
            );
        }
        dupe_panel = dupe_panel.child(muted(
            "Two copies can shadow each other on PATH; keep the one you actually use.".into(),
        ));

        // Jarang dipakai.
        let rare = rarely_used(&report.packages, SystemTime::now(), RARELY_USED_DAYS);
        let mut rare_panel = Self::panel_with(
            theme,
            format!("Not run in {RARELY_USED_DAYS}+ days"),
            Some("By last access to its programs"),
        );
        if rare.is_empty() {
            rare_panel = rare_panel.child(muted("Nothing stands out.".into()));
        }
        for p in &rare {
            rare_panel = rare_panel.child(
                div()
                    .flex()
                    .gap_3()
                    .child(div().w(px(220.)).flex_none().child(p.name.clone()))
                    .child(
                        div()
                            .w(px(110.))
                            .flex_none()
                            .child(muted(p.manager.label().into())),
                    )
                    .child(muted(format!("last used {}", format::date(p.last_used)))),
            );
        }
        rare_panel = rare_panel.child(muted(
            "macOS updates access times lazily, so treat this as a hint.".into(),
        ));

        // Semua paket.
        let mut all = Self::panel_with(
            theme,
            "All packages",
            Some(report.packages.len().to_string()),
        );
        for p in &report.packages {
            all = all.child(
                div()
                    .flex()
                    .gap_3()
                    .text_size(px(12.))
                    .child(
                        div()
                            .w(px(240.))
                            .flex_none()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_family(crate::theme::mono(cx))
                            .text_color(theme.text_muted)
                            .child(p.version.clone()),
                    )
                    .child(div().text_color(theme.text_muted).child(p.manager.label())),
            );
        }

        page.child(summary)
            .child(dupe_panel)
            .child(rare_panel)
            .child(all)
            .into_any_element()
    }

    // ---- Bookmark -----------------------------------------------------------------------------

    pub(crate) fn fetch_link_preview_effect(&mut self, url: String, cx: &mut Context<Self>) {
        if !self.dev.fetching.insert(url.clone()) {
            return;
        }
        let job = url.clone();
        let rx = self.services.previews.run(move || fetch_link_preview(&job));
        cx.spawn(async move |this, cx| {
            let preview = match rx.await {
                Ok(Ok(p)) => Some(p),
                Ok(Err(e)) => {
                    if std::env::var_os("DIGIDAW_FINDER_TRACE").is_some() {
                        eprintln!("[trace] link preview failed for {url}: {e}");
                    }
                    None
                }
                Err(_) => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.dev.fetching.remove(&url);
                // Gambar lama untuk URL ini mungkin berganti.
                if let Some(img) = preview.as_ref().and_then(|p| p.image_url.as_ref()) {
                    this.dev.link_images.remove(img);
                }
                let action = Action::LinkPreviewFetched {
                    url,
                    preview,
                    now: unix_now(),
                };
                this.dispatch(action, cx);
            });
        })
        .detach();
    }

    /// File cache gambar pratinjau; diunduh sekali di latar belakang bila belum ada.
    pub(crate) fn link_image(&mut self, url: &str, cx: &mut Context<Self>) -> Option<PathBuf> {
        if let Some(v) = self.dev.link_images.get(url) {
            return v.clone();
        }
        let dir = image_cache_dir()?;
        if let Some(p) = cached_image(url, &dir) {
            self.dev
                .link_images
                .insert(url.to_string(), Some(p.clone()));
            return Some(p);
        }
        self.dev.link_images.insert(url.to_string(), None);
        let job = url.to_string();
        let rx = self
            .services
            .previews
            .run(move || fetch_image(&job, &dir).ok());
        let key = url.to_string();
        cx.spawn(async move |this, cx| {
            if let Ok(Some(path)) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.dev.link_images.insert(key, Some(path));
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }

    pub(crate) fn render_bookmarks(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page(
            "bookmarks",
            "Bookmarks",
            "Links grouped in collections. Titles and images are fetched once and kept with your settings.",
            theme,
        );
        let current = self.state.bookmark_collection;

        // Koleksi.
        let chips: Vec<_> = self
            .state
            .config
            .bookmarks
            .iter()
            .enumerate()
            .map(|(ix, c)| {
                let selected = ix == current;
                div()
                    .id(("collection", ix))
                    .group("chip")
                    .px_3()
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_full()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected { theme.accent } else { theme.border })
                    .when(selected, |d| d.bg(theme.accent_soft))
                    .hover(|s| s.bg(theme.hover))
                    .text_size(px(12.))
                    .child(c.name.clone())
                    .child(
                        div()
                            .font_family(crate::theme::mono(cx))
                            .text_size(px(crate::theme::size::CAPTION))
                            .text_color(theme.text_muted)
                            .child(c.items.len().to_string()),
                    )
                    .child(
                        div()
                            .id(("collection-x", ix))
                            .text_color(theme.text_muted)
                            .invisible()
                            .group_hover("chip", |s| s.visible())
                            .child("×")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.act(Action::BeginDeleteCollection(ix), window, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.act(Action::SelectCollection(ix), window, cx)
                    }))
            })
            .collect();
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(chips)
            .child(self.link_button(
                "collection-add",
                "+ New collection",
                theme,
                Action::BeginNewCollection,
                cx,
            ))
            .child(div().flex_1())
            .child(self.primary_button(
                "bookmark-add",
                "Add link…".into(),
                true,
                theme,
                Action::BeginAddBookmark,
                cx,
            ));

        let items: Vec<(usize, digidaw_finder_core::Bookmark)> = self
            .state
            .config
            .bookmarks
            .get(current)
            .map(|c| c.items.iter().cloned().enumerate().collect())
            .unwrap_or_default();
        if items.is_empty() {
            return page
                .child(header)
                .child(
                    div()
                        .py_12()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .rounded(px(crate::theme::metric::RADIUS_PANEL))
                        .border_1()
                        .border_color(theme.border)
                        .child(crate::icons::icon(
                            crate::icons::Icon::Bookmark,
                            22.,
                            theme.border_strong,
                        ))
                        .child("No links in this collection yet")
                        .child(
                            div()
                                .text_size(px(crate::theme::size::LABEL))
                                .text_color(theme.text_muted)
                                .child("Save a page with Add link; its title and image are fetched for you."),
                        ),
                )
                .into_any_element();
        }
        let cards: Vec<_> = items
            .into_iter()
            .map(|(ix, b)| {
                let image = b.image_url.as_deref().and_then(|u| self.link_image(u, cx));
                let loading = self.dev.fetching.contains(&b.url);
                self.bookmark_card(current, ix, &b, image, loading, theme, cx)
            })
            .collect();
        page.child(header)
            .child(div().flex().flex_wrap().gap_3().children(cards))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn bookmark_card(
        &self,
        collection: usize,
        item: usize,
        b: &digidaw_finder_core::Bookmark,
        image: Option<PathBuf>,
        loading: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host = url_host(&b.url).unwrap_or(&b.url).to_string();
        let title = SharedString::from(b.display_title().to_string());
        let small_button =
            |id: (&'static str, usize), glyph: Icon, label: &'static str, action: Action| {
                div()
                    .id(id)
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .child(icon(glyph, 13., theme.text_muted))
                    .tooltip(crate::widgets::tip(label))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.act(action.clone(), window, cx);
                    }))
            };
        div()
            .id(("bookmark", item))
            .w(px(260.))
            .flex()
            .flex_col()
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .cursor_pointer()
            .hover(|s| s.border_color(theme.accent))
            .child(
                div()
                    .h(px(130.))
                    .w_full()
                    .bg(theme.input_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.text_muted)
                    .child(match image {
                        Some(p) => img(p)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element(),
                        None => icon(Icon::Bookmark, 26., theme.border_strong).into_any_element(),
                    }),
            )
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(title),
                    )
                    .children(b.description.clone().map(|d| {
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .line_clamp(3)
                            .child(d)
                    }))
                    .child(
                        div()
                            .pt_1()
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_color(theme.text_muted)
                                    .child(if loading {
                                        format!("{host}, fetching…")
                                    } else {
                                        host.clone()
                                    }),
                            )
                            .child(small_button(
                                ("bm-refresh", item),
                                Icon::Refresh,
                                "Fetch title and image again",
                                Action::RefreshBookmark { collection, item },
                            ))
                            .child(small_button(
                                ("bm-remove", item),
                                Icon::X,
                                "Remove link",
                                Action::RemoveBookmark { collection, item },
                            )),
                    ),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.act(Action::OpenBookmark { collection, item }, window, cx)
            }))
            .into_any_element()
    }
}
