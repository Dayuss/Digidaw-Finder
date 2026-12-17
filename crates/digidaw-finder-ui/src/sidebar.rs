//! Sidebar: Favorites (bisa diurutkan ulang), Locations, Workspaces, Layouts, alat, Drop Shelf.

use std::path::PathBuf;

use digidaw_finder_core::{Action, View};
use gpui::{
    AnyElement, ClickEvent, Context, Div, ExternalPaths, FontWeight, SharedString, Stateful,
    Window, div, prelude::*, px,
};

use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};
use crate::widgets::tip;

const SIDEBAR_WIDTH: f32 = 224.;

/// Data drag untuk mengurutkan ulang Favorites.
#[derive(Clone)]
pub(crate) struct SidebarDrag {
    ix: usize,
    label: SharedString,
}

impl Render for SidebarDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        div()
            .px_2()
            .py_1()
            .rounded(px(metric::RADIUS_CONTROL))
            .bg(theme.surface)
            .border_1()
            .border_color(theme.accent)
            .text_color(theme.text)
            .text_size(px(size::LABEL))
            .child(self.label.clone())
    }
}

/// Baris sidebar: ikon + label (terpotong) + isi tambahan di kanan.
fn item(
    id: impl Into<gpui::ElementId>,
    glyph: Icon,
    label: impl Into<SharedString>,
    selected: bool,
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .group("side-item")
        .mx_2()
        .px_2()
        .h(px(metric::SIDEBAR_ROW))
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(metric::RADIUS_CONTROL))
        .cursor_pointer()
        .text_color(if selected {
            theme.selection_text
        } else {
            theme.text_secondary
        })
        .when(selected, |d| d.bg(theme.accent))
        .when(!selected, |d| d.hover(|s| s.bg(theme.hover)))
        .child(icon(
            glyph,
            metric::ICON,
            if selected {
                theme.selection_text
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
                .child(label.into()),
        )
}

impl MainView {
    fn remove_button(
        &self,
        id: impl Into<gpui::ElementId>,
        theme: &Theme,
        action: Action,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .invisible()
            .group_hover("side-item", |s| s.visible())
            .hover(|s| s.bg(theme.hover))
            .child(icon(
                Icon::X,
                11.,
                if selected {
                    theme.selection_text
                } else {
                    theme.text_muted
                },
            ))
            .tooltip(tip("Remove from sidebar"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.act(action.clone(), window, cx);
            }))
    }

    /// Judul bagian dengan tombol tambah opsional di kanan.
    fn section(
        &self,
        title: &'static str,
        add: Option<(&'static str, &'static str, Action)>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .mx_2()
            .mt_4()
            .mb_1()
            .px_2()
            .h(px(20.))
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(size::CAPTION))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_muted)
            .child(title)
            .children(add.map(|(id, label, action)| {
                div()
                    .id(id)
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .child(icon(Icon::Plus, 12., theme.text_muted))
                    .tooltip(tip(label))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.act(action.clone(), window, cx);
                    }))
            }))
    }

    fn navigate_item(
        &self,
        el: Stateful<Div>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        el.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            window.focus(&this.browser_focus);
            this.act(Action::NavigateActive(path.clone()), window, cx);
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn tool_item(
        &self,
        id: &'static str,
        glyph: Icon,
        label: &'static str,
        view: View,
        action: Action,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        item(id, glyph, label, self.state.view == view, theme).on_click(cx.listener(
            move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.browser_focus);
                this.act(action.clone(), window, cx);
            },
        ))
    }

    pub(crate) fn render_sidebar(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let in_browser = self.state.view == View::Browser;
        let active_dir = self.state.active_pane().dir().to_path_buf();
        let config = &self.state.config;
        let mono = mono(cx);

        // Favorites ----------------------------------------------------------------------------
        let mut favorites = Vec::new();
        for (ix, fav) in config.sidebar.iter().enumerate() {
            let label = SharedString::from(fav.label.clone());
            let selected = in_browser && fav.path == active_dir;
            let drag = SidebarDrag {
                ix,
                label: label.clone(),
            };
            let accent = theme.accent;
            let glyph = if ix == 0 && fav.label == "Home" {
                Icon::Home
            } else if fav.label == "Downloads" {
                Icon::Download
            } else if fav.label == "Applications" {
                Icon::App
            } else {
                Icon::Folder
            };
            let row = item(("fav", ix), glyph, label, selected, theme)
                .child(self.remove_button(
                    ("fav-x", ix),
                    theme,
                    Action::SidebarRemove(ix),
                    selected,
                    cx,
                ))
                .on_drag(drag, |d: &SidebarDrag, _, _, cx| cx.new(|_| d.clone()))
                .drag_over::<SidebarDrag>(move |s, _, _, _| s.border_t_2().border_color(accent))
                .on_drop(cx.listener(move |this, d: &SidebarDrag, window, cx| {
                    this.act(Action::SidebarMove { from: d.ix, to: ix }, window, cx);
                }));
            favorites.push(self.navigate_item(row, fav.path.clone(), cx));
        }

        // Locations ----------------------------------------------------------------------------
        let mut locations = Vec::new();
        if let Some(icloud) = &self.state.icloud {
            let selected = in_browser && active_dir.starts_with(icloud);
            let row = item("icloud", Icon::Cloud, "iCloud Drive", selected, theme);
            locations.push(self.navigate_item(row, icloud.clone(), cx));
        }
        for (ix, vol) in self.state.volumes.iter().enumerate() {
            let selected = in_browser && active_dir.starts_with(&vol.path);
            let eject_path = vol.path.clone();
            let row = item(("vol", ix), Icon::Drive, vol.name.clone(), selected, theme).child(
                div()
                    .id(("vol-eject", ix))
                    .size(px(20.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .child(icon(
                        Icon::Eject,
                        12.,
                        if selected {
                            theme.selection_text
                        } else {
                            theme.text_muted
                        },
                    ))
                    .tooltip(tip(format!("Eject “{}”", vol.name)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.act(Action::EjectVolume(eject_path.clone()), window, cx);
                    })),
            );
            locations.push(self.navigate_item(row, vol.path.clone(), cx));
        }

        // Network ------------------------------------------------------------------------------
        let mut servers = Vec::new();
        for (ix, srv) in config.servers.iter().enumerate() {
            let url = srv.url.clone();
            let row = item(("srv", ix), Icon::Drive, srv.name.clone(), false, theme)
                .child(self.remove_button(
                    ("srv-x", ix),
                    theme,
                    Action::RemoveServer(ix),
                    false,
                    cx,
                ))
                .tooltip(tip(url.clone()))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    window.focus(&this.browser_focus);
                    this.act(Action::ConnectServer(url.clone()), window, cx);
                }));
            servers.push(row);
        }

        // Workspaces ---------------------------------------------------------------------------
        let mut workspaces = Vec::new();
        for (ix, ws) in config.workspaces.iter().enumerate() {
            let selected = self.state.view == View::Workspace(ix);
            let row = item(("ws", ix), Icon::Layers, ws.name.clone(), selected, theme)
                .child(
                    div()
                        .font_family(mono)
                        .text_size(px(size::CAPTION))
                        .when(!selected, |d| d.text_color(theme.text_muted))
                        .child(ws.items.len().to_string()),
                )
                .child(self.remove_button(
                    ("ws-x", ix),
                    theme,
                    Action::BeginDeleteWorkspace(ix),
                    selected,
                    cx,
                ))
                .drag_over::<ExternalPaths>({
                    let c = theme.accent_soft;
                    move |s, _, _, _| s.bg(c)
                })
                .drag_over::<crate::interact::InternalDrag>({
                    let c = theme.accent_soft;
                    move |s, _, _, _| s.bg(c)
                })
                .on_drop(
                    cx.listener(move |this, _: &crate::interact::InternalDrag, window, cx| {
                        if let Some(drag) = this.pending_drag.take() {
                            let action = Action::AddToWorkspace {
                                workspace: ix,
                                paths: drag.paths,
                            };
                            this.act(action, window, cx);
                        }
                    }),
                )
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                    let action = Action::AddToWorkspace {
                        workspace: ix,
                        paths: paths.paths().to_vec(),
                    };
                    this.act(action, window, cx);
                }))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    window.focus(&this.browser_focus);
                    this.act(Action::ShowWorkspace(ix), window, cx);
                }));
            workspaces.push(row);
        }

        // Layouts ------------------------------------------------------------------------------
        let mut layouts = Vec::new();
        for (ix, saved) in config.layouts.iter().enumerate() {
            let row = item(
                ("layout", ix),
                Icon::LayoutCols2,
                saved.name.clone(),
                false,
                theme,
            )
            .child(self.remove_button(("layout-x", ix), theme, Action::DeleteLayout(ix), false, cx))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.browser_focus);
                this.act(Action::ApplyLayout(ix), window, cx);
            }));
            layouts.push(row);
        }

        let shelf_open = self.state.shelf_open;

        div()
            .id("sidebar")
            .w(px(SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .pt_2()
            .pb_3()
            .bg(theme.sidebar_bg)
            .text_size(px(size::BODY))
            .child(self.tool_item(
                "home",
                Icon::Clock,
                "Home",
                View::Home,
                Action::ShowHome,
                theme,
                cx,
            ))
            .child(self.section(
                "Favorites",
                Some((
                    "fav-add",
                    "Add the current folder",
                    Action::SidebarAdd(active_dir.clone()),
                )),
                theme,
                cx,
            ))
            .children(favorites)
            .when(!locations.is_empty(), |d| {
                d.child(self.section("Locations", None, theme, cx))
                    .children(locations)
            })
            .child(self.section(
                "Network",
                Some((
                    "srv-add",
                    "Connect to server (⇧⌘K)",
                    Action::BeginConnectServer,
                )),
                theme,
                cx,
            ))
            .children(servers)
            .child(self.section(
                "Workspaces",
                Some(("ws-add", "New workspace", Action::BeginNewWorkspace)),
                theme,
                cx,
            ))
            .children(workspaces)
            .child(self.section(
                "Layouts",
                Some((
                    "layout-add",
                    "Save the current layout",
                    Action::BeginSaveLayout,
                )),
                theme,
                cx,
            ))
            .children(layouts)
            .when(digidaw_finder_platform::SUPPORTS_TRASH_FOLDER, |d| {
                let trash = digidaw_finder_core::user_trash(&self.state.home);
                let selected = in_browser && active_dir.starts_with(&trash);
                d.child(
                    item("trash", Icon::Trash, "Trash", selected, theme).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            window.focus(&this.browser_focus);
                            this.act(Action::ShowTrash, window, cx);
                        },
                    )),
                )
            })
            .child(self.section("Clean up", None, theme, cx))
            .child(self.tool_item(
                "tool-dl",
                Icon::Download,
                "Smart Downloads",
                View::SmartDownloads,
                Action::ShowSmartDownloads,
                theme,
                cx,
            ))
            .child(self.tool_item(
                "tool-clean",
                Icon::Gauge,
                "Smart Clean",
                View::SmartClean,
                Action::ShowSmartClean,
                theme,
                cx,
            ))
            .child(self.tool_item(
                "tool-devices",
                Icon::Phone,
                "iPhone & Cameras",
                View::Devices,
                Action::ShowDevices,
                theme,
                cx,
            ))
            .child(self.section("Developer", None, theme, cx))
            .child(self.tool_item(
                "tool-dev-caches",
                Icon::Trash,
                "Developer Caches",
                View::DevCaches,
                Action::ShowDevCaches,
                theme,
                cx,
            ))
            .child(self.tool_item(
                "tool-installed",
                Icon::Box,
                "Installed Tools",
                View::Installed,
                Action::ShowInstalled,
                theme,
                cx,
            ))
            .child(self.tool_item(
                "tool-agents",
                Icon::Nodes,
                "AI Agents",
                View::Agents,
                Action::ShowAgents,
                theme,
                cx,
            ))
            .child(self.tool_item(
                "tool-bookmarks",
                Icon::Bookmark,
                "Bookmarks",
                View::Bookmarks,
                Action::ShowBookmarks,
                theme,
                cx,
            ))
            .child(self.section("System", None, theme, cx))
            .child(self.tool_item(
                "tool-about",
                Icon::Chip,
                "About This Mac",
                View::AboutMac,
                Action::ShowAboutMac,
                theme,
                cx,
            ))
            .child(
                item("shelf", Icon::Inbox, "Drop Shelf", false, theme)
                    .child(
                        div()
                            .text_size(px(size::CAPTION))
                            .text_color(if shelf_open {
                                theme.accent
                            } else {
                                theme.text_muted
                            })
                            .child(if shelf_open { "On" } else { "Off" }),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.act(Action::ToggleShelf, window, cx)
                    })),
            )
            .into_any_element()
    }
}
