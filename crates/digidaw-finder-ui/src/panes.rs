//! Toolbar, grid panel, path bar, header kolom, baris file, dan status bar.
//!
//! Daftar file adalah instrumen: nama dalam font isi, nilai terukur (ukuran, jumlah, tanggal) dalam
//! font mono tabular, dan kolom yang sejajar persis dengan header.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use digidaw_finder_core::{
    Action, CloudStatus, FsNode, LoadState, SelectMode, SortDirection, SortKey, View, ViewMode,
};
use gpui::{
    AnyElement, ClickEvent, Context, ExternalPaths, FontWeight, Hsla, Image, MouseButton,
    MouseDownEvent, ObjectFit, SharedString, Stateful, div, img, prelude::*, px, uniform_list,
};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};
use crate::toolbar_menu::ToolbarMenu;
use crate::widgets::{kbd, tip};

const SIZE_COL: f32 = 96.;
/// Lebar kolom segitiga tree dan indentasi per level (mode List).
const DISCLOSURE: f32 = 16.;
const INDENT: f32 = 16.;
const DATE_COL: f32 = 156.;
const KIND_COL: f32 = 128.;

impl MainView {
    /// Panel berdampingan (lebih dari satu per baris): kolom Kind disembunyikan agar nama muat.
    fn compact_panes(&self) -> bool {
        self.state.config.layout.rows().iter().any(|r| r.len() > 1)
    }

    /// Tombol ikon toolbar dengan tooltip. `on`: sedang aktif (mis. layout yang dipakai).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn icon_button(
        &self,
        id: impl Into<SharedString>,
        glyph: Icon,
        label: &'static str,
        enabled: bool,
        on: bool,
        theme: &Theme,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let color = if !enabled {
            theme.border_strong
        } else if on {
            theme.accent
        } else {
            theme.text_secondary
        };
        div()
            .id(gpui::ElementId::Name(id.into()))
            .size(px(metric::CONTROL))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(metric::RADIUS_CONTROL))
            .when(on, |d| d.bg(theme.accent_soft))
            .child(icon(glyph, metric::ICON + 1., color))
            .tooltip(tip(label))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        window.focus(&this.browser_focus);
                        this.act(action.clone(), window, cx);
                    }))
            })
    }

    /// Tombol teks kecil berbingkai (aksi sekunder di toolbar).
    pub(crate) fn outline_button(
        &self,
        id: impl Into<SharedString>,
        glyph: Option<Icon>,
        label: impl Into<SharedString>,
        theme: &Theme,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let label: SharedString = label.into();
        div()
            .id(gpui::ElementId::Name(id.into()))
            .h(px(metric::CONTROL))
            .px_2()
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .rounded(px(metric::RADIUS_CONTROL))
            .border_1()
            .border_color(theme.border)
            .text_size(px(size::LABEL))
            .text_color(theme.text_secondary)
            .cursor_pointer()
            .hover(|s| s.bg(theme.hover).border_color(theme.border_strong))
            .children(glyph.map(|g| icon(g, 13., theme.text_muted)))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.browser_focus);
                this.act(action.clone(), window, cx);
            }))
    }

    pub(crate) fn render_toolbar(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let in_browser = self.state.view == View::Browser;
        let pane = self.state.active_pane();
        let history = pane.history();
        let title = match self.state.view {
            View::Workspace(ix) => self
                .state
                .config
                .workspaces
                .get(ix)
                .map(|w| w.name.clone())
                .unwrap_or_default(),
            View::Home => "Home".to_string(),
            View::SmartDownloads => "Smart Downloads".to_string(),
            View::SmartClean => "Smart Clean".to_string(),
            View::AboutMac => "About This Mac".to_string(),
            View::DevCaches => "Developer Caches".to_string(),
            View::Installed => "Installed Tools".to_string(),
            View::Agents => "AI Agents".to_string(),
            View::Devices => "iPhone & Cameras".to_string(),
            View::Bookmarks => "Bookmarks".to_string(),
            View::Markdown => "Markdown".to_string(),
            View::Compare => "Compare Folders".to_string(),
            View::BatchRename => "Rename Items".to_string(),
            View::Browser => pane
                .dir()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "/".into()),
        };

        // "Buka di …": hanya tool yang aplikasinya ditemukan.
        let show_tools = in_browser || self.state.view == View::Markdown;
        let tool_buttons: Vec<_> = self
            .state
            .config
            .open_tools
            .iter()
            .enumerate()
            .filter(|(ix, _)| self.dev.tools_available.get(*ix).copied().unwrap_or(false))
            .map(|(ix, t)| {
                let glyph = if t.name.to_lowercase().contains("terminal") {
                    Icon::Terminal
                } else {
                    Icon::Code
                };
                self.outline_button(
                    format!("tool-{ix}"),
                    Some(glyph),
                    t.name.clone(),
                    theme,
                    Action::OpenWithTool(ix),
                    cx,
                )
            })
            .collect();

        let separator = || div().w(px(1.)).h(px(18.)).mx_1().bg(theme.border);

        div()
            .h(px(metric::TOOLBAR))
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .bg(theme.toolbar_bg)
            .border_b_1()
            .border_color(theme.border)
            .child(self.icon_button(
                "back",
                Icon::ChevronLeft,
                "Back",
                in_browser && history.can_go_back(),
                false,
                theme,
                Action::GoBack,
                cx,
            ))
            .child(self.icon_button(
                "forward",
                Icon::ChevronRight,
                "Forward",
                in_browser && history.can_go_forward(),
                false,
                theme,
                Action::GoForward,
                cx,
            ))
            .child(self.icon_button(
                "up",
                Icon::ArrowUp,
                "Enclosing folder",
                in_browser && pane.dir().parent().is_some(),
                false,
                theme,
                Action::GoUp,
                cx,
            ))
            .child(
                div()
                    .pl_2()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(size::LEAD))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .when(show_tools, |d| d.children(tool_buttons))
            .when(in_browser, |d| {
                d.child(separator())
                    .child(self.toolbar_dropdown(ToolbarMenu::View, theme, cx))
                    .child(self.toolbar_dropdown(ToolbarMenu::Layout, theme, cx))
                    .child(separator())
                    .when(self.state.panes.len() > 1, |d| {
                        d.child(self.icon_button(
                            "compare",
                            Icon::Compare,
                            "Compare and sync the two panes  ⇧⌘C",
                            true,
                            false,
                            theme,
                            Action::ShowCompare,
                            cx,
                        ))
                    })
                    .child(self.icon_button(
                        "new-folder",
                        Icon::FolderPlus,
                        "New folder",
                        true,
                        false,
                        theme,
                        Action::BeginNewFolder,
                        cx,
                    ))
                    .child(self.icon_button(
                        "pin",
                        Icon::Pin,
                        "Pin folder to the Drop Shelf",
                        true,
                        false,
                        theme,
                        Action::PinToShelf(pane.dir().to_path_buf()),
                        cx,
                    ))
            })
            .into_any_element()
    }

    /// Grid panel sesuai layout aktif.
    pub(crate) fn render_pane_grid(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.state.config.layout.rows();
        let mut grid = div().size_full().flex().flex_col().bg(theme.bg);
        for (r, row) in rows.into_iter().enumerate() {
            let mut line = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_row()
                .when(r > 0, |d| d.border_t_1().border_color(theme.border));
            for (c, pane) in row.into_iter().enumerate() {
                if pane < self.state.panes.len() {
                    line = line.child(self.render_pane(pane, c > 0, theme, cx));
                }
            }
            grid = grid.child(line);
        }
        grid.into_any_element()
    }

    fn render_path_bar(&self, pane_ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.state.panes[pane_ix];
        let active = pane_ix == self.state.active && self.state.panes.len() > 1;
        let mut crumbs: Vec<&Path> = pane.dir().ancestors().collect();
        crumbs.reverse();
        let count = crumbs.len();
        let segments = crumbs.into_iter().enumerate().map(|(i, p)| {
            let label = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Macintosh HD".into());
            let path = p.to_path_buf();
            let last = i + 1 == count;
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .when(i > 0, |d| {
                    d.child(icon(Icon::ChevronRight, 11., theme.border_strong))
                })
                .child(
                    div()
                        .id(("crumb", i))
                        .px_1p5()
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .when(last, |d| {
                            d.text_color(theme.text).font_weight(FontWeight::MEDIUM)
                        })
                        .when(!last, |d| d.text_color(theme.text_muted))
                        .child(label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            window.focus(&this.browser_focus);
                            let action = Action::Navigate {
                                pane: pane_ix,
                                path: path.clone(),
                            };
                            this.act(action, window, cx);
                        })),
                )
        });
        div()
            .id(("pathbar", pane_ix))
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .px_2()
            .overflow_x_scroll()
            .text_size(px(size::LABEL))
            .bg(theme.bg)
            .border_b_1()
            .border_color(theme.border)
            // Panel aktif: garis amber 2px di atas path bar.
            .border_t_2()
            .border_color(if active { theme.accent } else { theme.border })
            .children(segments)
            .child(div().flex_1())
            .children(self.render_git_badge(pane.dir(), theme, cx))
            .into_any_element()
    }

    fn render_header(&self, pane_ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let sort = self.state.panes[pane_ix].sort();
        let compact = self.compact_panes();
        let column = |key: SortKey, label: &'static str, width: Option<f32>, right: bool| {
            let sorted = sort.key == key;
            let arrow = match sort.direction {
                SortDirection::Ascending => Icon::ArrowUp,
                SortDirection::Descending => Icon::ArrowDown,
            };
            div()
                .id(SharedString::from(format!("hdr-{pane_ix}-{label}")))
                .px_2()
                .h_full()
                .flex()
                .items_center()
                .gap_1()
                .when(right, |d| d.justify_end())
                .cursor_pointer()
                .hover(|s| s.text_color(theme.text))
                .when(sorted, |d| d.text_color(theme.text))
                .map(|d| match width {
                    Some(w) => d.w(px(w)).flex_none(),
                    None => d.flex_1().min_w_0(),
                })
                .child(label)
                .when(sorted, |d| d.child(icon(arrow, 10., theme.accent)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.act(Action::SortBy { pane: pane_ix, key }, window, cx);
                }))
        };
        div()
            .h(px(26.))
            .w_full()
            .flex_none()
            .flex()
            .flex_row()
            .px_1()
            .bg(theme.bg)
            .border_b_1()
            .border_color(theme.border)
            .text_size(px(size::CAPTION))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_muted)
            .child(div().w(px(DISCLOSURE + 22.)).flex_none())
            .child(column(SortKey::Name, "Name", None, false))
            .child(column(SortKey::Size, "Size", Some(SIZE_COL), true))
            .child(column(SortKey::Modified, "Modified", Some(DATE_COL), false))
            .when(!compact, |d| {
                d.child(column(SortKey::Kind, "Kind", Some(KIND_COL), false))
            })
            .into_any_element()
    }

    pub(crate) fn render_rows(
        &mut self,
        pane_ix: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::get(cx);
        let mono = mono(cx);
        // Thumbnail & jumlah item butuh `&mut self`, jadi ambil dulu untuk baris yang terlihat.
        let visible: Vec<(usize, FsNode)> = match self.state.panes.get(pane_ix) {
            Some(p) => range
                .filter_map(|ix| p.nodes().get(ix).map(|n| (ix, n.clone())))
                .collect(),
            None => return Vec::new(),
        };
        let extras: Vec<(Option<Arc<Image>>, Option<usize>)> = visible
            .iter()
            .map(|(_, n)| {
                let thumb = self.thumbnail(n, cx);
                let count = if n.is_navigable() {
                    self.folder_count(&n.path, cx)
                } else {
                    None
                };
                (thumb, count)
            })
            .collect();
        let Some(pane) = self.state.panes.get(pane_ix) else {
            return Vec::new();
        };
        let active = pane_ix == self.state.active;
        let cursor = pane.cursor();
        let compact = self.compact_panes();
        visible
            .iter()
            .zip(extras)
            .map(|((ix, node), (thumb, count))| {
                let ix = *ix;
                let selected = pane.is_selected(ix);
                let (bg, fg): (Option<Hsla>, Hsla) = match (selected, active) {
                    (true, true) => (Some(theme.selection), theme.selected_text),
                    (true, false) => (Some(theme.selection_inactive), theme.text),
                    _ => (None, theme.text),
                };
                let muted = theme.text_muted;
                let icon_color = match (selected && active, node.is_dir) {
                    (true, _) => theme.accent,
                    (false, true) => theme.text_secondary,
                    (false, false) => theme.text_muted,
                };
                let is_cursor = active && cursor == Some(ix) && !selected;
                let folder = node.is_navigable().then(|| node.path.clone());
                let in_cloud = node.cloud == CloudStatus::NotDownloaded;
                let size_text = if in_cloud {
                    "iCloud".to_string()
                } else {
                    match count {
                        Some(1) => "1 item".to_string(),
                        Some(n) => format!("{n} items"),
                        None => format::node_size(node),
                    }
                };
                div()
                    .id(("row", ix))
                    .w_full()
                    .h(px(metric::ROW))
                    .flex()
                    .flex_row()
                    .items_center()
                    .px_1()
                    .text_size(px(size::BODY))
                    .text_color(fg)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when_some(bg, |d, bg| d.bg(bg))
                    .when(bg.is_none(), |d| d.hover(|s| s.bg(theme.hover)))
                    .when(is_cursor, |d| d.border_color(theme.border_strong))
                    .when(node.hidden || self.state.is_cut(&node.path), |d| {
                        d.opacity(0.55)
                    })
                    // Folder menerima drop langsung (masuk ke folder itu).
                    .when_some(folder, |d, dest| {
                        d.drag_over::<gpui::ExternalPaths>(move |s, _, _, _| {
                            s.bg(theme.accent_soft).border_color(theme.accent)
                        })
                        .on_drop(cx.listener(
                            move |this, paths: &ExternalPaths, window, cx| {
                                let action = Action::DropPaths {
                                    paths: paths.paths().to_vec(),
                                    dest: dest.clone(),
                                    mode: MainView::drop_mode(window),
                                };
                                this.act(action, window, cx);
                            },
                        ))
                    })
                    // Tree: indentasi per level + segitiga untuk folder.
                    .child({
                        let depth = pane.depth(ix);
                        let open = pane.is_expanded(&node.path);
                        let chevron = if selected && active {
                            theme.selected_text
                        } else {
                            muted
                        };
                        div()
                            .w(px(DISCLOSURE + depth as f32 * INDENT))
                            .h_full()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_end()
                            .when(node.is_navigable(), |d| {
                                d.child(
                                    div()
                                        .id(("disclose", ix))
                                        .size(px(DISCLOSURE))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(3.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(theme.hover))
                                        .child(icon(
                                            if open {
                                                Icon::ChevronDown
                                            } else {
                                                Icon::ChevronRight
                                            },
                                            11.,
                                            chevron,
                                        ))
                                        // Tidak mengubah seleksi baris (seperti Finder).
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                window.focus(&this.browser_focus);
                                                let action =
                                                    Action::ToggleExpand { pane: pane_ix, ix };
                                                this.act(action, window, cx);
                                            },
                                        )),
                                )
                            })
                    })
                    .child(
                        div()
                            .w(px(22.))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .child(match thumb {
                                Some(image) => div()
                                    .size(px(16.))
                                    .child(img(image).size_full().object_fit(ObjectFit::Contain))
                                    .into_any_element(),
                                None => {
                                    icon(format::kind_icon(node.kind), metric::ICON, icon_color)
                                        .into_any_element()
                                }
                            }),
                    )
                    .child(
                        div()
                            .px_2()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(node.name.clone()),
                            )
                            .when(in_cloud, |d| d.child(icon(Icon::Cloud, 13., theme.cool))),
                    )
                    .child(
                        div()
                            .w(px(SIZE_COL))
                            .flex_none()
                            .px_2()
                            .flex()
                            .justify_end()
                            .whitespace_nowrap()
                            .font_family(mono)
                            .text_size(px(size::LABEL))
                            .text_color(muted)
                            .child(size_text),
                    )
                    .child(
                        div()
                            .w(px(DATE_COL))
                            .flex_none()
                            .px_2()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .font_family(mono)
                            .text_size(px(size::LABEL))
                            .text_color(muted)
                            .child(format::date(node.modified)),
                    )
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .w(px(KIND_COL))
                                .flex_none()
                                .px_2()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(size::LABEL))
                                .text_color(muted)
                                .child(node.kind.label()),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                            this.arm_drag(pane_ix, ix, ev);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.ctx_pos = ev.position;
                            window.focus(&this.browser_focus);
                            this.act(
                                Action::ShowContextMenu {
                                    pane: pane_ix,
                                    item: Some(ix),
                                },
                                window,
                                cx,
                            );
                        }),
                    )
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        window.focus(&this.browser_focus);
                        if ev.click_count() >= 2 {
                            this.act(Action::OpenAt { pane: pane_ix, ix }, window, cx);
                        } else {
                            let m = ev.modifiers();
                            let mode = if m.platform {
                                SelectMode::Toggle
                            } else if m.shift {
                                SelectMode::Extend
                            } else {
                                SelectMode::Replace
                            };
                            let action = Action::Click {
                                pane: pane_ix,
                                ix,
                                mode,
                            };
                            this.act(action, window, cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn render_pane(
        &mut self,
        pane_ix: usize,
        left_border: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane = &self.state.panes[pane_ix];
        let count = pane.nodes().len();
        let dir = pane.dir().to_path_buf();
        let message = |glyph: Icon, title: String, detail: &'static str, color: Hsla| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .child(icon(glyph, 22., theme.border_strong))
                .child(div().text_color(color).child(title))
                .child(
                    div()
                        .text_size(px(size::LABEL))
                        .text_color(theme.text_muted)
                        .child(detail),
                )
                .into_any_element()
        };
        let load = pane.load_state().clone();
        let mode = pane.mode();
        let selected = pane.selection_len();
        let selected_bytes: u64 = if selected > 0 {
            pane.nodes()
                .iter()
                .enumerate()
                .filter(|(i, n)| pane.is_selected(*i) && !n.is_dir)
                .map(|(_, n)| n.size)
                .sum()
        } else {
            0
        };
        let status = if selected > 0 {
            let bytes = if selected_bytes > 0 {
                format!(", {}", format::size(selected_bytes))
            } else {
                String::new()
            };
            format!("{selected} of {count} selected{bytes}")
        } else if count == 1 {
            "1 item".to_string()
        } else {
            format!("{count} items")
        };
        let body: AnyElement = match &load {
            LoadState::Failed(msg) => message(
                Icon::Warning,
                format!("Cannot open this folder: {msg}"),
                "Check that it still exists and that Digidaw Finder may read it. ⌘R tries again.",
                theme.danger,
            ),
            LoadState::Loading if count == 0 => {
                message(Icon::Clock, "Reading folder…".into(), "", theme.text_muted)
            }
            _ if count == 0 => message(
                Icon::Folder,
                "This folder is empty".into(),
                "Drop files here, or press ⇧⌘N for a new folder.",
                theme.text_secondary,
            ),
            _ if mode == ViewMode::Icons => self.render_icons(pane_ix, theme, cx),
            _ if mode == ViewMode::Columns => self.render_columns(pane_ix, theme, cx),
            _ if mode == ViewMode::Gallery => self.render_gallery(pane_ix, theme, cx),
            _ => uniform_list(
                ("pane-list", pane_ix),
                count,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    this.render_rows(pane_ix, range, cx)
                }),
            )
            .track_scroll(self.scroll[pane_ix].clone())
            .flex_1()
            .into_any_element(),
        };
        div()
            .id(("pane", pane_ix))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .when(left_border, |d| d.border_l_1().border_color(theme.border))
            .drag_over::<ExternalPaths>({
                let c = theme.accent_soft;
                move |s, _, _, _| s.bg(c)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                let action = Action::DropPaths {
                    paths: paths.paths().to_vec(),
                    dest: dir.clone(),
                    mode: MainView::drop_mode(window),
                };
                this.act(action, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.focus(&this.browser_focus);
                    if this.state.active != pane_ix {
                        this.act(Action::FocusPane(pane_ix), window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.ctx_pos = ev.position;
                    window.focus(&this.browser_focus);
                    if this.state.active != pane_ix {
                        this.act(Action::FocusPane(pane_ix), window, cx);
                    }
                    // Klik di latar: menu untuk folder panel (tanpa item).
                    this.act(
                        Action::ShowContextMenu {
                            pane: pane_ix,
                            item: None,
                        },
                        window,
                        cx,
                    );
                }),
            )
            .relative()
            .child(self.width_probe(pane_ix))
            .child(self.render_path_bar(pane_ix, theme, cx))
            .when(mode == ViewMode::List, |d| {
                d.child(self.render_header(pane_ix, theme, cx))
            })
            .child(body)
            .child(
                div()
                    .h(px(24.))
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(theme.border)
                    .font_family(mono(cx))
                    .text_size(px(size::CAPTION))
                    .text_color(theme.text_muted)
                    .child(status),
            )
            .into_any_element()
    }

    pub(crate) fn render_status_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let right: Option<(Icon, String, Hsla)> =
            match (&self.state.busy, self.state.undo.undo_label()) {
                (Some(busy), _) => Some((Icon::Refresh, busy.clone(), theme.cool)),
                (None, Some(label)) => Some((
                    Icon::ChevronLeft,
                    format!("⌘Z undoes {label}"),
                    theme.text_muted,
                )),
                (None, None) => None,
            };
        let in_browser = self.state.view == View::Browser;
        div()
            .h(px(26.))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .bg(theme.sidebar_bg)
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(size::CAPTION))
            .text_color(theme.text_muted)
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when(in_browser, |d| {
                        d.child(kbd("F5", "copy", cx))
                            .child(kbd("F6", "move", cx))
                            .child(kbd("⌘C ⌘V", "clipboard", cx))
                            .child(kbd("F2", "rename", cx))
                            .child(kbd("⌘⌫", "trash", cx))
                            .child(kbd("Tab", "other pane", cx))
                            .child(kbd("Space", "peek", cx))
                    })
                    .child(kbd("⌘K", "search", cx)),
            )
            .children(right.map(|(glyph, text, color)| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(color)
                    .child(icon(glyph, 12., color))
                    .child(text)
            }))
            .into_any_element()
    }
}
