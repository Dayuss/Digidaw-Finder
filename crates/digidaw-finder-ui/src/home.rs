//! Layar Home: kolom pencarian, file terbaru, dan widget sederhana.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use digidaw_finder_core::{Action, DiskSpace, IndexStatus, RecentItem, disk_space};
use digidaw_finder_index::{CancelToken, recent_files};
use gpui::{AnyElement, ClickEvent, Context, FontWeight, Hsla, div, prelude::*, px, relative};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};

const RECENT_DAYS: u64 = 14;
const RECENT_LIMIT: usize = 24;

impl MainView {
    /// Muat file terbaru (Desktop, Documents, Downloads, iCloud Drive) & ruang disk.
    pub(crate) fn load_home(&mut self, cx: &mut Context<Self>) {
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let mut roots: Vec<PathBuf> = ["Desktop", "Documents", "Downloads"]
            .iter()
            .map(|d| home.join(d))
            .collect();
        if let Some(icloud) = &self.state.icloud {
            roots.push(icloud.clone());
        }
        let rx = self.services.previews.run(move || {
            let since = SystemTime::now()
                .checked_sub(Duration::from_secs(RECENT_DAYS * 86_400))
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let recent = recent_files(&roots, since, 3, RECENT_LIMIT, &CancelToken::new())
                .into_iter()
                .map(|f| RecentItem {
                    path: f.path,
                    modified: f.modified,
                })
                .collect();
            (
                recent,
                crate::cleanup_ui::disk_with_purgeable(&home).or_else(|| disk_space(&home)),
            )
        });
        cx.spawn(async move |this, cx| {
            if let Ok((recent, disk)) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.dispatch(Action::HomeLoaded { recent, disk }, cx)
                });
            }
        })
        .detach();
    }

    fn render_disk(disk: Option<DiskSpace>, theme: &Theme, mono: &'static str) -> AnyElement {
        let Some(d) = disk else {
            return div()
                .text_color(theme.text_muted)
                .child("Disk information is not available")
                .into_any_element();
        };
        let used = d.total.saturating_sub(d.available);
        let frac = if d.total == 0 {
            0.
        } else {
            used as f32 / d.total as f32
        };
        let bar: Hsla = if frac > 0.9 { theme.danger } else { theme.cool };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_family(mono)
                    .text_size(px(size::READING))
                    .line_height(px(size::READING * 1.1))
                    .text_color(theme.text)
                    .child(format::size(d.available)),
            )
            .child(
                div()
                    .text_size(px(size::LABEL))
                    .text_color(theme.text_muted)
                    .child(format!("free of {}", format::size(d.total))),
            )
            .child(
                div()
                    .mt_1()
                    .h(px(4.))
                    .w_full()
                    .rounded_full()
                    .bg(theme.border)
                    .child(div().h_full().w(relative(frac)).rounded_full().bg(bar)),
            )
            .child(
                div()
                    .text_size(px(size::CAPTION))
                    .text_color(theme.text_muted)
                    .child("Counts space macOS can free on demand."),
            )
            .into_any_element()
    }

    fn render_recent(
        &self,
        recent: &[RecentItem],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mono = mono(cx);
        if recent.is_empty() {
            return div()
                .p_4()
                .text_color(theme.text_muted)
                .child(format!("No files changed in the last {RECENT_DAYS} days."))
                .into_any_element();
        }
        let header = div()
            .h(px(28.))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .text_size(px(size::CAPTION))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_muted)
            .child(div().w(px(16.)).flex_none())
            .child(div().flex_1().child("Recently changed"))
            .child(div().w(px(120.)).flex_none().child("Folder"))
            .child(div().w(px(150.)).flex_none().child("Modified"));
        let rows: Vec<_> = recent
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let name = item
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let parent = item
                    .path
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let kind = item.path.extension().and_then(|e| e.to_str()).map_or(
                    digidaw_finder_core::FileKind::Other,
                    digidaw_finder_core::FileKind::from_extension,
                );
                let reveal = item.path.clone();
                let open = item.path.clone();
                div()
                    .id(("recent", ix))
                    .px_4()
                    .h(px(metric::ROW + 4.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .child(icon(
                        format::kind_icon(kind),
                        metric::ICON,
                        theme.text_muted,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    )
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(size::LABEL))
                            .text_color(theme.text_muted)
                            .child(parent),
                    )
                    .child(
                        div()
                            .w(px(150.))
                            .flex_none()
                            .font_family(mono)
                            .text_size(px(size::LABEL))
                            .text_color(theme.text_muted)
                            .child(format::date(Some(item.modified))),
                    )
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        window.focus(&this.browser_focus);
                        let action = if ev.click_count() >= 2 {
                            Action::OpenPath(open.clone())
                        } else {
                            Action::Reveal(reveal.clone())
                        };
                        this.act(action, window, cx);
                    }))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(div().py_1().children(rows))
            .into_any_element()
    }

    pub(crate) fn render_home(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono = mono(cx);
        let index_note = match self.state.index_status {
            IndexStatus::Ready { entries } => format!("{entries} items indexed"),
            IndexStatus::Building { scanned } => format!("indexing, {scanned} so far"),
            IndexStatus::NotStarted => String::new(),
        };
        let search_box = div()
            .id("home-search")
            .w_full()
            .h(px(48.))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(metric::RADIUS_PANEL))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.input_bg)
            .cursor_text()
            .hover(|s| s.border_color(theme.accent))
            .child(icon(Icon::Search, 17., theme.text_muted))
            .child(
                div()
                    .flex_1()
                    .text_size(px(size::LEAD))
                    .text_color(theme.text_muted)
                    .child("Search folders, files, and text"),
            )
            .child(
                div()
                    .font_family(mono)
                    .text_size(px(size::CAPTION))
                    .text_color(theme.text_muted)
                    .child(index_note),
            )
            .child(crate::widgets::kbd("⌘K", "", cx))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.act(Action::OpenSearch, window, cx)
            }));

        let workspaces: Vec<_> = self
            .state
            .config
            .workspaces
            .iter()
            .enumerate()
            .map(|(ix, ws)| {
                div()
                    .id(("home-ws", ix))
                    .px_2()
                    .h(px(metric::ROW + 2.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(metric::RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .child(icon(Icon::Layers, metric::ICON, theme.text_muted))
                    .child(div().flex_1().min_w_0().child(ws.name.clone()))
                    .child(
                        div()
                            .font_family(mono)
                            .text_size(px(size::CAPTION))
                            .text_color(theme.text_muted)
                            .child(ws.items.len().to_string()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.act(Action::ShowWorkspace(ix), window, cx)
                    }))
            })
            .collect();
        let no_workspaces = workspaces.is_empty();
        let side_block = |title: &'static str| {
            div()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(crate::widgets::section_label(title, theme))
        };

        div()
            .id("home")
            .size_full()
            .overflow_y_scroll()
            .bg(theme.bg)
            .child(
                div()
                    .max_w(px(1120.))
                    .mx_auto()
                    .px_6()
                    .py_6()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(search_box)
                    // Satu permukaan, dibelah garis 1px: file terbaru | penyimpanan + workspace.
                    .child(
                        div()
                            .flex()
                            .rounded(px(metric::RADIUS_PANEL))
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.surface)
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.render_recent(&self.state.recent, theme, cx)),
                            )
                            .child(
                                div()
                                    .w(px(300.))
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .border_l_1()
                                    .border_color(theme.border)
                                    .child(
                                        side_block("Storage")
                                            .child(Self::render_disk(self.state.disk, theme, mono)),
                                    )
                                    .child(
                                        side_block("Workspaces")
                                            .border_t_1()
                                            .border_color(theme.border)
                                            .children(workspaces)
                                            .when(no_workspaces, |d| {
                                                d.child(
                                                    div()
                                                        .text_size(px(size::LABEL))
                                                        .text_color(theme.text_muted)
                                                        .child("None yet. Add one with + in the sidebar."),
                                                )
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
