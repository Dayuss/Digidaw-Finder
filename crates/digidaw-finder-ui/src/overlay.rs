//! Modal (rename, folder baru, cari, peek, layout, workspace, konfirmasi) dan notifikasi.

use digidaw_finder_core::{Action, Modal, NoticeKind};
use gpui::{AnyElement, ClickEvent, Context, FontWeight, MouseButton, div, prelude::*, px};

use std::ops::Range;

use gpui::{ObjectFit, img, uniform_list};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::previews::{Peek, PeekContent};
use crate::theme::Theme;

/// Baris chip tombol keyboard untuk kaki modal.
fn keys(items: &[(&'static str, &'static str)], cx: &gpui::App) -> impl IntoElement + use<> {
    let theme = Theme::get(cx);
    div()
        .flex()
        .flex_wrap()
        .gap_3()
        .text_size(px(11.))
        .text_color(theme.text_muted)
        .children(items.iter().map(|(k, l)| crate::widgets::kbd(k, l, cx)))
}

impl MainView {
    pub(crate) fn render_modal(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let modal = self.state.modal.as_ref()?;
        // Nama disunting langsung di daftar: tidak perlu dialog.
        if self.inline_rename().is_some() {
            return None;
        }
        let card = div()
            .w(px(440.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .shadow_lg()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.text);
        let title = |t: String| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(14.))
                .child(t)
        };
        let hint = |t: &'static str| {
            div()
                .text_size(px(11.))
                .text_color(theme.text_muted)
                .child(t)
        };
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .px_3()
                .h(px(28.))
                .flex()
                .items_center()
                .rounded_md()
                .cursor_pointer()
                .text_size(px(12.))
                .when(primary, |d| {
                    d.bg(theme.danger).text_color(theme.selection_text)
                })
                .when(!primary, |d| {
                    d.border_1()
                        .border_color(theme.border)
                        .hover(|s| s.bg(theme.hover))
                })
                .child(label)
        };

        let confirm_row = |ok: &'static str, cx: &mut Context<Self>| {
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button("confirm-cancel", "Cancel", false).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.act(Action::CloseModal, window, cx),
                    )),
                )
                .child(button("confirm-ok", ok, true).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.commit_modal(window, cx)),
                ))
        };

        let card = match modal {
            Modal::Rename { original, .. } => card
                .child(title(format!("Rename “{original}”")))
                .children(self.input.clone())
                .child(keys(&[("Enter", "rename"), ("Esc", "cancel"), ("⌘Z", "undo later")], cx)),
            Modal::NewFile { dir, .. } => card
                .child(title(format!(
                    "New file in “{}”",
                    dir.file_name().map_or("/".into(), |n| n.to_string_lossy())
                )))
                .children(self.input.clone())
                .child(keys(&[("Enter", "create"), ("Esc", "cancel")], cx)),
            Modal::OpenWith { path, apps } => {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let row = |ix: usize, lead: AnyElement, label: String| {
                    div()
                        .id(("app", ix))
                        .px_2()
                        .h(px(34.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2p5()
                        .rounded_md()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .hover(|s| s.bg(theme.hover))
                        .child(
                            div()
                                .size(px(22.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .child(lead),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(label),
                        )
                };
                let line = || div().my_1().h(px(1.)).flex_none().bg(theme.border);
                let mut list = div()
                    .id("app-list")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col();
                // Aplikasi bawaan ada di urutan pertama.
                for (ix, app) in apps.iter().enumerate() {
                    let label = app
                        .file_stem()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    let lead = match self.app_icons.get(app) {
                        Some(image) => img(image.clone()).size(px(22.)).into_any_element(),
                        None => icon(Icon::App, 16., theme.text_muted).into_any_element(),
                    };
                    let (app, path) = (app.clone(), path.clone());
                    let entry = row(ix, lead, label)
                        .when(ix == 0, |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme.text_muted)
                                    .child("Default"),
                            )
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.act(Action::CloseModal, window, cx);
                            this.open_with(Some(&app), &path, cx);
                        }));
                    list = list.child(entry);
                    if ix == 0 && apps.len() > 1 {
                        list = list.child(line());
                    }
                }
                let target = path.clone();
                let lead = icon(Icon::Folder, 16., theme.text_muted).into_any_element();
                let other = row(apps.len(), lead, "Other…".into()).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| {
                        this.act(Action::CloseModal, window, cx);
                        this.choose_app(target.clone(), cx);
                    },
                ));
                card.w(px(360.))
                    .gap_2()
                    .track_focus(&self.modal_focus)
                    .child(title("Open with".to_string()))
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(11.))
                            .text_color(theme.text_muted)
                            .child(name),
                    )
                    .when(!apps.is_empty(), |d| d.child(list).child(line()))
                    .child(other)
                    .child(keys(&[("Esc", "cancel")], cx))
            }
            Modal::NewFolder { dir, .. } => card
                .child(title(format!(
                    "New folder in “{}”",
                    dir.file_name().map_or("/".into(), |n| n.to_string_lossy())
                )))
                .children(self.input.clone())
                .child(keys(&[("Enter", "create"), ("Esc", "cancel")], cx)),
            Modal::Search => card
                .w(px(620.))
                .children(self.input.clone())
                .child(self.render_search_results(theme, cx)),
            Modal::SaveLayout { .. } => card
                .child(title(format!(
                    "Save layout ({} panes)",
                    self.state.config.layout.pane_count()
                )))
                .children(self.input.clone())
                .child(hint(
                    "Saves the arrangement and the folder open in each pane",
                )),
            Modal::NewWorkspace { .. } => card
                .child(title("New workspace".into()))
                .children(self.input.clone())
                .child(hint(
                    "A workspace links folders and files without moving them",
                )),
            Modal::GoToFolder => {
                let goto = &self.state.goto;
                let rows: Vec<_> = goto
                    .items
                    .iter()
                    .enumerate()
                    .map(|(ix, path)| {
                        let selected = goto.selected == Some(ix);
                        let target = path.clone();
                        let shown = path.display().to_string();
                        div()
                            .id(("goto", ix))
                            .px_2()
                            .h(px(28.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap_2()
                            .rounded_md()
                            .cursor_pointer()
                            .text_size(px(13.))
                            .when(selected, |d| d.bg(theme.selection))
                            .hover(|s| s.bg(theme.hover))
                            .child(icon(Icon::Folder, 15., theme.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(shown),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.act(Action::CloseModal, window, cx);
                                this.act(Action::NavigateActive(target.clone()), window, cx);
                            }))
                    })
                    .collect();
                card.w(px(520.))
                    .child(title("Go to folder".into()))
                    .children(self.input.clone())
                    .children(rows)
                    .child(keys(
                        &[("↑↓", "pick"), ("Enter", "go"), ("Esc", "cancel")],
                        cx,
                    ))
            }
            Modal::ConnectServer => {
                let servers = &self.state.config.servers;
                let recent = &self.state.config.recent_servers;
                let favorite = |url: &str| servers.iter().any(|s| s.url == url);
                let entry = |id: &'static str, ix: usize, url: String, label: String| {
                    let starred = favorite(&url);
                    let (go, star) = (url.clone(), url);
                    div()
                        .id((id, ix))
                        .px_2()
                        .h(px(30.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .rounded_md()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .hover(|s| s.bg(theme.hover))
                        .child(icon(Icon::Drive, 15., theme.text_muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(label),
                        )
                        .child(
                            div()
                                .id((id, ix + 1000))
                                .size(px(22.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .hover(|s| s.bg(theme.hover))
                                .child(icon(
                                    Icon::Pin,
                                    13.,
                                    if starred { theme.accent } else { theme.text_muted },
                                ))
                                .tooltip(crate::widgets::tip(if starred {
                                    "Remove from the sidebar"
                                } else {
                                    "Keep in the sidebar"
                                }))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    cx.stop_propagation();
                                    let action = Action::ToggleServerFavorite(star.clone());
                                    this.act(action, window, cx);
                                })),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.act(Action::CloseModal, window, cx);
                            this.act(Action::ConnectServer(go.clone()), window, cx);
                        }))
                };
                let group = |name: &'static str| {
                    div()
                        .px_2()
                        .pt_1()
                        .text_size(px(11.))
                        .text_color(theme.text_muted)
                        .child(name)
                };
                // Favorit dulu; alamat terakhir yang sudah jadi favorit tidak diulang.
                let favs: Vec<_> = servers
                    .iter()
                    .enumerate()
                    .map(|(ix, s)| entry("srv-fav", ix, s.url.clone(), s.name.clone()))
                    .collect();
                let recents: Vec<_> = recent
                    .iter()
                    .filter(|u| !favorite(u))
                    .enumerate()
                    .map(|(ix, u)| {
                        let label = digidaw_finder_core::ServerAddr::parse(u)
                            .map_or_else(|_| u.clone(), |a| a.label());
                        entry("srv-recent", ix, u.clone(), label)
                    })
                    .collect();
                card.w(px(460.))
                    .child(title("Connect to server".into()))
                    .children(self.input.clone())
                    .child(hint(
                        "An IP or name plus the share, e.g. 192.168.1.10/Public or smb://nas/Media. macOS or Windows asks for the password.",
                    ))
                    .when(!favs.is_empty(), |d| {
                        d.child(group("Favorites")).children(favs)
                    })
                    .when(!recents.is_empty(), |d| {
                        d.child(group("Recent")).children(recents)
                    })
                    .child(keys(&[("Enter", "connect"), ("Esc", "cancel")], cx))
            }
            Modal::ConfirmDeleteWorkspace { name, .. } => card
                .track_focus(&self.modal_focus)
                .child(title(format!("Remove workspace “{name}”?")))
                .child(hint(
                    "Only the workspace and its links are removed. Your files are not touched.",
                ))
                .child(confirm_row("Remove", cx)),
            Modal::ConfirmEmptyTrash { count, bytes, .. } => card
                .track_focus(&self.modal_focus)
                .child(title(format!(
                    "Permanently delete {} ({})?",
                    if *count == 1 {
                        "1 item".to_string()
                    } else {
                        format!("{count} items")
                    },
                    format::size(*bytes)
                )))
                .child(hint(
                    "Everything in the Trash is removed from this Mac for good. This cannot be undone, and ⌘Z will not bring it back.",
                ))
                .child(confirm_row("Empty Trash", cx)),
            Modal::ConfirmCleanDevCaches { count, bytes } => card
                .track_focus(&self.modal_focus)
                .child(title(format!(
                    "Move {} to the Trash ({})?",
                    if *count == 1 {
                        "1 folder".to_string()
                    } else {
                        format!("{count} folders")
                    },
                    format::size(*bytes)
                )))
                .child(hint(
                    "Tools download or rebuild these when needed, which can take a while on the next build or install. ⌘Z puts them back.",
                ))
                .child(confirm_row("Move to Trash", cx)),
            Modal::AddBookmark { collection } => card
                .child(title(format!(
                    "Add link to “{}”",
                    self.state
                        .config
                        .bookmarks
                        .get(*collection)
                        .map_or("", |c| c.name.as_str())
                )))
                .children(self.input.clone())
                .child(hint("The page title and image are fetched in the background."))
                .child(keys(&[("Enter", "add"), ("Esc", "cancel")], cx)),
            Modal::NewCollection { .. } => card
                .child(title("New collection".into()))
                .children(self.input.clone())
                .child(keys(&[("Enter", "create"), ("Esc", "cancel")], cx)),
            Modal::ConfirmDeleteCollection { name, .. } => card
                .track_focus(&self.modal_focus)
                .child(title(format!("Remove collection “{name}”?")))
                .child(hint("The collection and its links are removed from Digidaw Finder."))
                .child(confirm_row("Remove", cx)),
            Modal::Info(info) => {
                let name = info.path.file_name().map_or_else(
                    || info.path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let date = |t: Option<std::time::SystemTime>| format::date(t);
                let size = match (info.size, info.items) {
                    (Some(bytes), _) => format::size(bytes),
                    (None, Some(1)) => "1 item".to_string(),
                    (None, Some(n)) => format!("{n} items"),
                    (None, None) => "—".to_string(),
                };
                let location = info
                    .path
                    .parent()
                    .map_or_else(String::new, |p| p.display().to_string());
                let access = if info.readonly {
                    "Read only"
                } else {
                    "Read & write"
                };
                let rows = [
                    ("Kind", if info.is_dir { "Folder" } else { "File" }.to_string()),
                    ("Size", size),
                    ("Where", location),
                    ("Created", date(info.created)),
                    ("Modified", date(info.modified)),
                    ("Access", access.to_string()),
                ];
                card.track_focus(&self.modal_focus)
                    .child(title(format!("“{name}” Info")))
                    .children(rows.map(|(label, value)| {
                        div()
                            .flex()
                            .gap_3()
                            .text_size(px(12.))
                            .child(
                                div()
                                    .w(px(72.))
                                    .flex_none()
                                    .text_color(theme.text_muted)
                                    .child(label),
                            )
                            .child(div().flex_1().min_w_0().child(value))
                    }))
                    .child(keys(&[("Esc", "close")], cx))
            }
            Modal::Peek => {
                let node = self.state.active_pane().cursor_node()?;
                let peek = self.peek.as_ref().filter(|p| p.path == node.path);
                let mut meta = vec![node.kind.label().to_string(), format::date(node.modified)];
                if !node.is_dir {
                    meta.insert(1, format::node_size(node));
                }
                let mut footer: Vec<(&'static str, &'static str)> =
                    vec![("↑↓", "next item"), ("Space", "close")];
                if let Some(p) = peek
                    && p.kind == digidaw_finder_core::PreviewKind::Pdf
                    && p.pages > 0
                {
                    meta.push(format!("Page {} of {}", p.page + 1, p.pages));
                    footer.push(("←→", "page"));
                }
                card.w(px(760.))
                    .child(title(node.name.clone()))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme.text_muted)
                            .child(meta.join(", ")),
                    )
                    .child(
                        div()
                            .h(px(460.))
                            .w_full()
                            .rounded_md()
                            .overflow_hidden()
                            .bg(theme.input_bg)
                            .child(self.render_peek_body(peek, theme)),
                    )
                    .child(keys(&footer, cx))
            }
        };

        let card = match modal {
            Modal::Peek => self.fade_in("peek-fade", card),
            _ => card.into_any_element(),
        };
        Some(
            div()
                .id("modal-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(110.))
                .bg(theme.backdrop)
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.act(Action::CloseModal, window, cx)),
                )
                .child(
                    div()
                        .key_context("Modal")
                        // Klik di dalam kartu tidak menutup modal.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(card),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn render_peek_body(&self, peek: Option<&Peek>, theme: &Theme) -> AnyElement {
        let centered = |child: AnyElement| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(child)
                .into_any_element()
        };
        let muted = |t: String| {
            div()
                .text_color(theme.text_muted)
                .child(t)
                .into_any_element()
        };
        let Some(peek) = peek else {
            return centered(muted("Loading…".into()));
        };
        match &peek.content {
            PeekContent::Loading => centered(muted("Loading…".into())),
            PeekContent::Message(m) => centered(muted(m.to_string())),
            PeekContent::Image(path) => div()
                .size_full()
                .p_2()
                .child(
                    img(path.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(|| {
                            div().child("Cannot display this image").into_any_element()
                        }),
                )
                .into_any_element(),
            PeekContent::Bitmap(image) => div()
                .size_full()
                .p_2()
                .child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element(),
            PeekContent::Folder { items, size } => {
                let items = items.map_or("Counting…".to_string(), |n| format!("{n} items"));
                let size = size.map_or("Calculating size…".to_string(), |s| {
                    format!("{} in {} files", format::size(s.bytes), s.files)
                });
                centered(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(crate::icons::icon(
                            crate::icons::Icon::Folder,
                            44.,
                            theme.text_muted,
                        ))
                        .child(items)
                        .child(muted(size))
                        .into_any_element(),
                )
            }
            PeekContent::Text { lines, truncated } => {
                let lines = lines.clone();
                let count = lines.len();
                let digits = count.to_string().len();
                let text_color = theme.text;
                let num_color = theme.text_muted;
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        uniform_list("peek-text", count, move |range: Range<usize>, _, _| {
                            range
                                .map(|i| {
                                    div()
                                        .flex()
                                        .gap_3()
                                        .px_2()
                                        .whitespace_nowrap()
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_color(num_color)
                                                .child(format!("{:>digits$}", i + 1)),
                                        )
                                        .child(div().text_color(text_color).child(lines[i].clone()))
                                })
                                .collect()
                        })
                        .track_scroll(peek.text_scroll.clone())
                        .flex_1()
                        .font_family("Menlo")
                        .text_size(px(12.)),
                    )
                    .when(*truncated, |d| {
                        d.child(
                            div()
                                .px_2()
                                .py_1()
                                .text_size(px(11.))
                                .text_color(theme.text_muted)
                                .child("Showing the first 1 MB / 20,000 lines"),
                        )
                    })
                    .into_any_element()
            }
        }
    }

    pub(crate) fn render_notices(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .bottom(px(36.))
            .right(px(16.))
            .flex()
            .flex_col()
            .gap_2()
            .children(self.state.notices.iter().map(|n| {
                let id = n.id;
                let color = match n.kind {
                    NoticeKind::Info => theme.border,
                    NoticeKind::Error => theme.danger,
                };
                div()
                    .id(("notice", id as usize))
                    .max_w(px(420.))
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .shadow_md()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(color)
                    .text_size(px(12.))
                    .text_color(theme.text)
                    .cursor_pointer()
                    .child(n.text.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.dispatch(Action::DismissNotice(id), cx);
                    }))
            }))
            .into_any_element()
    }
}
