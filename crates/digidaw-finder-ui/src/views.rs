//! Mode tampilan panel selain List: Icons (grid), Columns (gaya Miller), dan Gallery
//! (pratinjau besar dengan filmstrip). Semua memakai state panel yang sama (kursor, seleksi,
//! sort) sehingga keyboard, drag, dan operasi file bekerja sama di setiap mode.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use digidaw_finder_core::{
    Action, FsNode, ListOptions, SelectMode, SortSpec, list_dir, sort_nodes,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, ObjectFit,
    Window, canvas, div, img, prelude::*, px, uniform_list,
};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};

/// Lebar satu ubin di mode Icons (termasuk jarak).
pub(crate) const TILE_W: f32 = 112.;
pub(crate) const TILE_H: f32 = 116.;
const COLUMN_W: f32 = 250.;
/// Baris maksimum di kolom samping (kolom panel sendiri tetap virtual tanpa batas).
const SIDE_COLUMN_LIMIT: usize = 3000;

/// Nama panjang dipendekkan di tengah (seperti Finder): `Screenshot 2026…13.28.44.png`.
pub(crate) fn middle_ellipsis(name: &str, max: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max {
        return name.to_string();
    }
    let tail = (max - 1) / 2;
    let head = max - 1 - tail;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

/// Lebar terakhir tiap panel (diukur saat paint) untuk menghitung jumlah kolom grid.
#[derive(Default)]
pub(crate) struct PaneWidths(pub Vec<Rc<Cell<f32>>>);

impl PaneWidths {
    pub fn new(n: usize) -> Self {
        Self((0..n).map(|_| Rc::new(Cell::new(0.))).collect())
    }

    /// Lebar kolom di mode Columns: sepertiga panel, dalam batas wajar.
    pub fn column_w(&self, pane: usize) -> f32 {
        let w = self.0.get(pane).map_or(0., |c| c.get());
        if w <= 0. {
            COLUMN_W
        } else {
            (w / 3.).clamp(150., COLUMN_W)
        }
    }

    pub fn cols(&self, pane: usize) -> usize {
        let w = self.0.get(pane).map_or(0., |c| c.get());
        (((w - 16.) / TILE_W).floor() as usize).max(1)
    }
}

/// Isi folder untuk kolom samping di mode Columns (`None` = sedang dimuat).
#[derive(Default)]
pub(crate) struct ColumnCache(pub HashMap<PathBuf, Option<Vec<FsNode>>>);

impl MainView {
    /// Elemen tak terlihat yang mencatat lebar panel; render ulang jika berubah.
    pub(crate) fn width_probe(&self, pane: usize) -> AnyElement {
        let cell = self.widths.0[pane].clone();
        canvas(
            move |bounds, window: &mut Window, _: &mut App| {
                let w = f32::from(bounds.size.width);
                if (cell.get() - w).abs() > 0.5 {
                    cell.set(w);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
        .into_any_element()
    }

    /// Lupakan isi kolom yang menyangkut `dir` (dipanggil saat panel memindai folder).
    pub(crate) fn forget_columns(&mut self, dir: &Path) {
        self.columns.0.retain(|p, _| {
            p != dir && p.parent() != Some(dir) && Some(p.as_path()) != dir.parent()
        });
    }

    fn column_listing(&mut self, dir: &Path, cx: &mut Context<Self>) -> Option<Vec<FsNode>> {
        if let Some(v) = self.columns.0.get(dir) {
            return v.clone();
        }
        self.columns.0.insert(dir.to_path_buf(), None);
        let show_hidden = self.state.config.show_hidden;
        let job = dir.to_path_buf();
        let rx = self.services.previews.run(move || {
            let mut nodes = list_dir(&job, &ListOptions { show_hidden })
                .map(|l| l.nodes)
                .unwrap_or_default();
            sort_nodes(&mut nodes, SortSpec::default());
            nodes
        });
        let key = dir.to_path_buf();
        cx.spawn(async move |this, cx| {
            if let Ok(nodes) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.columns.0.insert(key, Some(nodes));
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }

    /// Klik pada item panel (sama dengan mode List): pilih, Shift/⌘ untuk seleksi, klik ganda buka.
    fn on_item_click(
        pane_ix: usize,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, ev: &ClickEvent, window, cx| {
            window.focus(&this.browser_focus);
            if ev.click_count() >= 2 {
                this.act(Action::OpenAt { pane: pane_ix, ix }, window, cx);
                return;
            }
            let m = ev.modifiers();
            let mode = if m.secondary() {
                SelectMode::Toggle
            } else if m.shift {
                SelectMode::Extend
            } else {
                SelectMode::Replace
            };
            this.act(
                Action::Click {
                    pane: pane_ix,
                    ix,
                    mode,
                },
                window,
                cx,
            );
        })
    }

    fn node_visual(
        &mut self,
        node: &FsNode,
        side: f32,
        color: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.thumbnail(node, cx) {
            Some(image) => div()
                .size(px(side))
                .flex()
                .items_center()
                .justify_center()
                .child(img(image).size_full().object_fit(ObjectFit::Contain))
                .into_any_element(),
            None => div()
                .size(px(side))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(format::kind_icon(node.kind), side * 0.62, color))
                .into_any_element(),
        }
    }

    // ---- Icons ----------------------------------------------------------------------------

    pub(crate) fn render_icons(
        &mut self,
        pane_ix: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.state.panes[pane_ix].nodes().len();
        let cols = self.widths.cols(pane_ix);
        let rows = count.div_ceil(cols);
        uniform_list(
            ("pane-icons", pane_ix),
            rows,
            cx.processor(move |this, range: Range<usize>, _window, cx| {
                this.render_icon_rows(pane_ix, cols, range, cx)
            }),
        )
        .track_scroll(self.scroll[pane_ix].clone())
        .flex_1()
        .pt_2()
        .bg(theme.bg)
        .into_any_element()
    }

    fn render_icon_rows(
        &mut self,
        pane_ix: usize,
        cols: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::get(cx);
        let Some(pane) = self.state.panes.get(pane_ix) else {
            return Vec::new();
        };
        let active = pane_ix == self.state.active;
        let cursor = pane.cursor();
        let items: Vec<(usize, FsNode, bool)> = range
            .clone()
            .flat_map(|row| row * cols..(row * cols + cols))
            .filter_map(|ix| {
                pane.nodes()
                    .get(ix)
                    .map(|n| (ix, n.clone(), pane.is_selected(ix)))
            })
            .collect();
        let mut tiles: Vec<(usize, AnyElement)> = Vec::new();
        for (ix, node, selected) in items {
            let visual = self.node_visual(
                &node,
                64.,
                if node.is_dir {
                    theme.text_secondary
                } else {
                    theme.text_muted
                },
                cx,
            );
            let tags = self.file_tags(&node.path, cx);
            let is_cursor = active && cursor == Some(ix) && !selected;
            let folder = node.is_navigable().then(|| node.path.clone());
            let renaming = active && self.inline_rename() == Some(node.path.as_path());
            let tile = div()
                .id(("icon", ix))
                .w(px(TILE_W - 8.))
                .h(px(TILE_H - 8.))
                .p_1()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .rounded(px(metric::RADIUS_PANEL))
                .border_1()
                .border_color(if is_cursor {
                    theme.border_strong
                } else {
                    gpui::transparent_black()
                })
                .when(selected, |d| {
                    d.bg(if active {
                        theme.selection
                    } else {
                        theme.selection_inactive
                    })
                })
                .when(!selected, |d| d.hover(|s| s.bg(theme.hover)))
                .when(node.hidden || self.state.is_cut(&node.path), |d| {
                    d.opacity(0.55)
                })
                .child(visual)
                .child(if renaming {
                    self.rename_field(cx)
                } else {
                    div()
                        .w_full()
                        .text_size(px(size::LABEL))
                        .text_center()
                        .line_clamp(2)
                        .text_color(if selected {
                            theme.selected_text
                        } else {
                            theme.text
                        })
                        .child(middle_ellipsis(&node.name, 26))
                        .into_any_element()
                })
                .children(crate::tags::tag_dots(&tags))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                        this.arm_drag(pane_ix, ix, ev);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.ctx_pos = ev.position;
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
                .on_click(Self::on_item_click(pane_ix, ix, cx));
            let tile = self.drag_source(tile, pane_ix, ix);
            let tile = match folder {
                Some(dest) => self.drop_target(tile, dest, Some(pane_ix), &theme, cx),
                None => tile,
            };
            tiles.push((ix, tile.into_any_element()));
        }
        // Kelompokkan ubin menjadi baris.
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut iter = tiles.into_iter().peekable();
        for row in range {
            let mut line = div()
                .h(px(TILE_H))
                .px_2()
                .flex()
                .items_start()
                .justify_start();
            while let Some((ix, _)) = iter.peek() {
                if *ix / cols != row {
                    break;
                }
                let Some((_, el)) = iter.next() else { break };
                line = line.child(div().w(px(TILE_W)).flex().justify_center().child(el));
            }
            rows.push(line.into_any_element());
        }
        rows
    }

    // ---- Columns --------------------------------------------------------------------------

    fn column_row(
        &self,
        id: (&'static str, usize),
        node: &FsNode,
        selected: bool,
        strong: bool,
        theme: &Theme,
    ) -> gpui::Stateful<gpui::Div> {
        let fg = if selected {
            theme.selected_text
        } else {
            theme.text
        };
        div()
            .id(id)
            .w_full()
            .h(px(metric::ROW))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(metric::RADIUS_CONTROL))
            .text_size(px(size::BODY))
            .text_color(fg)
            .when(selected, |d| {
                d.bg(if strong {
                    theme.selection
                } else {
                    theme.selection_inactive
                })
            })
            .when(!selected, |d| d.hover(|s| s.bg(theme.hover)))
            .when(node.hidden || self.state.is_cut(&node.path), |d| {
                d.opacity(0.55)
            })
            .child(icon(
                format::kind_icon(node.kind),
                metric::ICON,
                if selected && strong {
                    theme.accent
                } else {
                    theme.text_muted
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(node.name.clone()),
            )
            .when(node.is_navigable(), |d| {
                d.child(icon(Icon::ChevronRight, 11., theme.text_muted))
            })
    }

    /// Kolom isi `dir` (dari cache). `highlight`: item yang ditandai (folder yang sedang dibuka).
    #[allow(clippy::too_many_arguments)]
    fn side_column(
        &mut self,
        pane_ix: usize,
        id: &'static str,
        dir: &Path,
        highlight: Option<&Path>,
        child_of_cursor: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let listing = self.column_listing(dir, cx);
        let mut col = div()
            .id(id)
            .w(px(self.widths.column_w(pane_ix)))
            .flex_none()
            .h_full()
            .p_1()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(theme.border);
        let Some(nodes) = listing else {
            return col
                .child(
                    div()
                        .p_3()
                        .text_size(px(size::LABEL))
                        .text_color(theme.text_muted)
                        .child("Reading…"),
                )
                .into_any_element();
        };
        if nodes.is_empty() {
            return col
                .child(
                    div()
                        .p_3()
                        .text_size(px(size::LABEL))
                        .text_color(theme.text_muted)
                        .child("Empty folder"),
                )
                .into_any_element();
        }
        for (ix, node) in nodes.iter().take(SIDE_COLUMN_LIMIT).enumerate() {
            let selected = highlight.is_some_and(|h| h == node.path);
            let path = node.path.clone();
            let navigable = node.is_navigable();
            let row = self
                .column_row((id, ix), node, selected, false, theme)
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    window.focus(&this.browser_focus);
                    this.act(Action::FocusPane(pane_ix), window, cx);
                    let action = if child_of_cursor {
                        // Kolom kanan: masuk ke folder di kursor dan pilih item ini.
                        if ev.click_count() >= 2 && navigable {
                            Action::Navigate {
                                pane: pane_ix,
                                path: path.clone(),
                            }
                        } else if ev.click_count() >= 2 {
                            Action::OpenPath(path.clone())
                        } else {
                            Action::Reveal(path.clone())
                        }
                    } else if navigable {
                        Action::Navigate {
                            pane: pane_ix,
                            path: path.clone(),
                        }
                    } else {
                        Action::Reveal(path.clone())
                    };
                    this.act(action, window, cx);
                }));
            col = col.child(row);
        }
        if nodes.len() > SIDE_COLUMN_LIMIT {
            col = col.child(
                div()
                    .p_2()
                    .text_size(px(size::CAPTION))
                    .text_color(theme.text_muted)
                    .child(format!("and {} more", nodes.len() - SIDE_COLUMN_LIMIT)),
            );
        }
        col.into_any_element()
    }

    fn preview_card(&mut self, node: &FsNode, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono = mono(cx);
        let visual = self.node_visual(node, 96., theme.text_muted, cx);
        let meta = |label: &'static str, value: String| {
            div()
                .flex()
                .gap_3()
                .text_size(px(size::LABEL))
                .child(
                    div()
                        .w(px(70.))
                        .flex_none()
                        .text_color(theme.text_muted)
                        .child(label),
                )
                .child(
                    div()
                        .font_family(mono)
                        .text_color(theme.text_secondary)
                        .child(value),
                )
        };
        div()
            .flex_1()
            .min_w(px(160.))
            .h_full()
            .p_5()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .child(visual)
            .child(
                div()
                    .max_w_full()
                    .text_center()
                    .font_weight(FontWeight::MEDIUM)
                    .line_clamp(3)
                    .child(node.name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(meta("Kind", node.kind.label().to_string()))
                    .child(meta("Size", format::node_size(node)))
                    .child(meta("Modified", format::date(node.modified))),
            )
            .child(
                div()
                    .pt_2()
                    .text_size(px(size::CAPTION))
                    .text_color(theme.text_muted)
                    .child("Space to look inside"),
            )
            .into_any_element()
    }

    pub(crate) fn render_columns(
        &mut self,
        pane_ix: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane = &self.state.panes[pane_ix];
        let dir = pane.dir().to_path_buf();
        let parent = dir.parent().map(Path::to_path_buf);
        let cursor_node = pane.cursor_node().cloned();
        let count = pane.nodes().len();
        let strong = pane_ix == self.state.active;

        let parent_col = parent
            .map(|p| self.side_column(pane_ix, "col-parent", &p, Some(&dir), false, theme, cx));

        let current = uniform_list(
            ("col-current", pane_ix),
            count,
            cx.processor(move |this, range: Range<usize>, _window, cx| {
                let theme = Theme::get(cx);
                let Some(pane) = this.state.panes.get(pane_ix) else {
                    return Vec::new();
                };
                // Tanpa seleksi, baris di kursor tetap ditandai (kolom kanan mengikutinya).
                let cursor = pane.cursor();
                let none_selected = pane.selection_len() == 0;
                let rows: Vec<(usize, FsNode, bool)> = range
                    .filter_map(|ix| {
                        pane.nodes().get(ix).map(|n| {
                            let on = pane.is_selected(ix) || (none_selected && cursor == Some(ix));
                            (ix, n.clone(), on)
                        })
                    })
                    .collect();
                rows.into_iter()
                    .map(|(ix, node, selected)| {
                        let row = this
                            .column_row(("col-item", ix), &node, selected, strong, &theme)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                                    this.arm_drag(pane_ix, ix, ev);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.ctx_pos = ev.position;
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
                            .on_click(Self::on_item_click(pane_ix, ix, cx));
                        let row = this.drag_source(row, pane_ix, ix);
                        match node.is_navigable() {
                            true => {
                                let dest = node.path.clone();
                                this.drop_target(row, dest, Some(pane_ix), &theme, cx)
                            }
                            false => row,
                        }
                        .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(self.scroll[pane_ix].clone())
        .w(px(self.widths.column_w(pane_ix)))
        .flex_none()
        .h_full()
        .p_1()
        .border_r_1()
        .border_color(theme.border);

        let third = match &cursor_node {
            Some(n) if n.is_navigable() => {
                let p = n.path.clone();
                self.side_column(pane_ix, "col-child", &p, None, true, theme, cx)
            }
            Some(n) => self.preview_card(n, theme, cx),
            None => div().flex_1().into_any_element(),
        };

        div()
            .id(("columns", pane_ix))
            .flex_1()
            .min_h_0()
            .flex()
            .overflow_x_scroll()
            .bg(theme.bg)
            .children(parent_col)
            .child(current)
            .child(third)
            .into_any_element()
    }

    // ---- Gallery --------------------------------------------------------------------------

    pub(crate) fn render_gallery(
        &mut self,
        pane_ix: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mono = mono(cx);
        let pane = &self.state.panes[pane_ix];
        let active = pane_ix == self.state.active;
        let cursor = pane.cursor().unwrap_or(0);
        let count = pane.nodes().len();
        let node = pane.nodes().get(cursor).cloned();
        // Jendela filmstrip di sekitar kursor (tidak perlu virtual: ukurannya tetap).
        let start = cursor.saturating_sub(12);
        let end = (start + 28).min(count);
        let strip: Vec<(usize, FsNode, bool)> = (start..end)
            .filter_map(|ix| {
                pane.nodes()
                    .get(ix)
                    .map(|n| (ix, n.clone(), pane.is_selected(ix)))
            })
            .collect();

        // Pratinjau besar: mesin Peek untuk panel aktif; panel lain menampilkan thumbnail.
        let big = match (&node, active) {
            (Some(n), true) if self.peek.as_ref().is_some_and(|p| p.path == n.path) => {
                self.render_peek_body(self.peek.as_ref(), theme)
            }
            (Some(n), _) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.node_visual(n, 160., theme.text_muted, cx))
                .into_any_element(),
            (None, _) => div().into_any_element(),
        };
        let info = node.as_ref().map(|n| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_weight(FontWeight::MEDIUM)
                        .child(n.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(mono)
                        .text_size(px(size::LABEL))
                        .text_color(theme.text_muted)
                        .child(format!(
                            "{}   {}   {}",
                            n.kind.label(),
                            format::node_size(n),
                            format::date(n.modified)
                        )),
                )
        });
        let mut film = div()
            .id(("filmstrip", pane_ix))
            .h(px(96.))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .overflow_x_scroll()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.paper3);
        for (ix, n, selected) in strip {
            let visual = self.node_visual(&n, 56., theme.text_muted, cx);
            let is_cursor = ix == cursor;
            film = film.child(
                div()
                    .id(("film", ix))
                    .size(px(72.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(metric::RADIUS_PANEL))
                    .border_2()
                    .border_color(if is_cursor && active {
                        theme.accent
                    } else if selected {
                        theme.border_strong
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(theme.hover))
                    .child(visual)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                            this.arm_drag(pane_ix, ix, ev);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.ctx_pos = ev.position;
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
                    .on_click(Self::on_item_click(pane_ix, ix, cx)),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .child(div().flex_1().min_h_0().p_4().child(big))
            .children(info)
            .child(film)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::middle_ellipsis;

    #[test]
    fn long_names_keep_start_and_extension() {
        assert_eq!(middle_ellipsis("short.png", 26), "short.png");
        let n = middle_ellipsis("Screenshot 2026-11-25 at 13.28.44.png", 26);
        assert_eq!(n.chars().count(), 26);
        assert!(n.starts_with("Screenshot") && n.ends_with(".png") && n.contains('…'));
        assert_eq!(middle_ellipsis("ééééééééééééééééééééééééééééé", 5), "éé…éé");
    }
}
