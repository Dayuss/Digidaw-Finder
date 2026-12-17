//! Menu klik kanan pada panel file: entri disusun dari konteks (item terpilih vs latar
//! panel), dirender memakai pola dropdown yang sama dengan toolbar (`toolbar_menu.rs`).

use digidaw_finder_core::{Action, ContextMenu, FileKind, is_markdown};
use gpui::{AnyElement, ClickEvent, Context, div, prelude::*, px};

use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, size};

enum Entry {
    Item {
        glyph: Option<Icon>,
        label: String,
        action: Action,
    },
    Separator,
    /// Deretan warna tag Finder.
    Tags,
}

fn item(label: impl Into<String>, action: Action) -> Entry {
    Entry::Item {
        glyph: None,
        label: label.into(),
        action,
    }
}

fn with_icon(glyph: Icon, label: impl Into<String>, action: Action) -> Entry {
    Entry::Item {
        glyph: Some(glyph),
        label: label.into(),
        action,
    }
}

impl MainView {
    /// Entri menu, disesuaikan dengan jenis item yang diklik.
    fn context_entries(&self, menu: &ContextMenu) -> Vec<Entry> {
        let pane = &self.state.panes[menu.pane];
        let dir = pane.dir().to_path_buf();
        let other_pane = self.state.panes.len() > 1;
        let node = menu.item.and_then(|ix| pane.nodes().get(ix));
        let Some(node) = node else {
            // Latar panel: aksi untuk folder panel.
            let mut v = Vec::new();
            if digidaw_finder_core::is_trash_dir(&dir) {
                v.push(with_icon(
                    Icon::Trash,
                    "Empty Trash…",
                    Action::BeginEmptyTrash,
                ));
                v.push(Entry::Separator);
            }
            v.extend([
                with_icon(Icon::Plus, "New Folder", Action::BeginNewFolder),
                with_icon(
                    Icon::Sheet,
                    "Paste",
                    Action::Paste {
                        pasteboard: digidaw_finder_platform::read_file_paths(),
                        move_items: false,
                    },
                ),
                item("New File", Action::BeginNewFile),
                item("New Tab", Action::NewTab),
                item("Select All", Action::SelectAll),
                Entry::Separator,
            ]);
            v.extend(self.tool_entries(true));
            v.extend([
                item("Add to Sidebar", Action::SidebarAdd(dir.clone())),
                item("Pin to Drop Shelf", Action::PinToShelf(dir)),
                item("Copy Path", Action::CopyPath),
                Entry::Separator,
                with_icon(Icon::Refresh, "Refresh", Action::Reload { pane: menu.pane }),
            ]);
            return v;
        };

        let count = pane.selection_len();
        let single = count <= 1;
        let path = node.path.clone();
        let mut v = vec![with_icon(Icon::ChevronRight, "Open", Action::OpenCursor)];
        if !single {
            // Seleksi campuran: hanya aksi yang berlaku untuk semuanya.
        } else if node.is_navigable() {
            v.push(item("Open in New Tab", Action::OpenInNewTab(path.clone())));
            if other_pane {
                let pane = (menu.pane + 1) % self.state.panes.len();
                v.push(item(
                    "Open in Other Pane",
                    Action::Navigate {
                        pane,
                        path: path.clone(),
                    },
                ));
            }
            v.extend(self.tool_entries(true));
            v.extend([
                Entry::Separator,
                item("Add to Sidebar", Action::SidebarAdd(path.clone())),
                item("Pin to Drop Shelf", Action::PinToShelf(path.clone())),
            ]);
        } else {
            match node.kind {
                FileKind::Application => v.push(item(
                    "Show Package Contents",
                    Action::NavigateActive(path.clone()),
                )),
                FileKind::Archive => v[0] = item("Extract Here", Action::Extract),
                FileKind::DiskImage => v[0] = item("Mount", Action::OpenCursor),
                FileKind::Installer => v[0] = item("Install", Action::OpenCursor),
                _ => {}
            }
            v.push(item("Open With…", Action::OpenWith));
            v.push(item("Quick Look", Action::TogglePeek));
            if is_markdown(&path) {
                v.push(item("Open as Markdown", Action::OpenMarkdown(path.clone())));
            }
            if matches!(node.kind, FileKind::Text | FileKind::Code) {
                v.extend(self.tool_entries(false));
            }
        }

        v.push(Entry::Separator);
        if other_pane {
            v.push(item("Copy to Other Pane", Action::CopyToOther));
            v.push(item("Move to Other Pane", Action::MoveToOther));
        }
        v.push(item("Copy", Action::CopySelection));
        v.push(item("Cut", Action::CutSelection));
        v.push(item("Copy Path", Action::CopyPath));
        v.push(Entry::Separator);
        v.push(item("Duplicate", Action::Duplicate));
        v.push(item(
            if single {
                "Compress".to_string()
            } else {
                format!("Compress {count} Items")
            },
            Action::Compress,
        ));
        let rename = if single {
            "Rename".to_string()
        } else {
            format!("Rename {count} Items…")
        };
        v.push(item(rename, Action::BeginRename));
        if single {
            v.push(item("Get Info", Action::GetInfo));
        }
        for (ix, ws) in self.state.config.workspaces.iter().enumerate() {
            v.push(item(
                format!("Add to “{}”", ws.name),
                Action::AddSelectionToWorkspace(ix),
            ));
        }
        if digidaw_finder_platform::SUPPORTS_TAGS {
            v.push(Entry::Separator);
            v.push(Entry::Tags);
        }
        v.push(Entry::Separator);
        let trash = if single {
            "Move to Trash".to_string()
        } else {
            format!("Move {count} Items to Trash")
        };
        v.push(with_icon(Icon::Trash, trash, Action::TrashSelected));
        v
    }

    /// "Open in …" untuk tool yang terpasang. Tool membuka folder, atau folder induk file;
    /// `terminal`: sertakan terminal (hanya relevan untuk folder).
    fn tool_entries(&self, terminal: bool) -> Vec<Entry> {
        self.state
            .config
            .open_tools
            .iter()
            .enumerate()
            .filter(|(ix, t)| {
                self.dev.tools_available.get(*ix).copied().unwrap_or(false)
                    && (terminal || !t.name.to_lowercase().contains("terminal"))
            })
            .map(|(ix, t)| item(format!("Open in {}", t.name), Action::OpenWithTool(ix)))
            .collect()
    }

    /// Overlay context menu di atas seluruh window; klik di luar / Esc menutup.
    pub(crate) fn render_context_menu(
        &self,
        menu: &ContextMenu,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut m = div()
            .id("context-menu")
            .w(px(230.))
            .py_1()
            .flex()
            .flex_col()
            .rounded(px(metric::RADIUS_PANEL))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.surface)
            .shadow_lg()
            .text_size(px(size::BODY))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.state.context_menu = None;
                cx.notify();
            }));
        for (ix, e) in self.context_entries(menu).into_iter().enumerate() {
            m = match e {
                Entry::Tags => m.child(self.tag_picker(theme, cx)),
                Entry::Separator => m.child(div().my_1().h(px(1.)).bg(theme.border)),
                Entry::Item {
                    glyph,
                    label,
                    action,
                } => m.child(
                    div()
                        .id(("ctx-item", ix))
                        .mx_1()
                        .px_2()
                        .h(px(metric::CONTROL))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(metric::RADIUS_CONTROL))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .children(glyph.map(|g| icon(g, metric::ICON, theme.text_secondary)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(label),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.state.context_menu = None;
                            window.focus(&this.browser_focus);
                            this.act(action.clone(), window, cx);
                        })),
                ),
            };
        }
        // POLA PENTING: menu dikembalikan sebagai elemen biasa (bukan `deferred()`).
        // Posisi + prioritas ditangani `render_context_overlay` di main_view, yang membungkus
        // hasil ini dengan `deferred` TANPA membuat listener baru di dalamnya.
        m.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use digidaw_finder_core::{Action, Config, DirTrash, ViewMode};
    use digidaw_finder_index::Scanner;
    use gpui::{Modifiers, MouseButton, TestAppContext, point, px};

    use super::Entry;
    use crate::main_view::{MainView, Services};
    use crate::theme::metric;

    /// Klik kanan sungguhan pada baris: menu harus sesuai jenis item, bukan menu latar.
    #[gpui::test]
    fn menu_follows_the_clicked_item(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("files");
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        for name in ["a.md", "b.zip"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let mut config = Config::with_home(tmp.path());
        config.panes = vec![dir.clone(), dir.clone()];
        let services = Services {
            scanner: Scanner::new().unwrap(),
            previews: Scanner::new().unwrap(),
            trash: Arc::new(DirTrash::new(tmp.path().join("trash")).unwrap()),
            config_path: None,
        };
        let (view, cx) =
            cx.add_window_view(|window, cx| MainView::new(config, None, services, window, cx));
        view.update_in(cx, |v, window, cx| {
            v.act(Action::NavigateActive(dir.clone()), window, cx);
            v.act(Action::SetViewMode(ViewMode::List), window, cx);
        });
        for _ in 0..200 {
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.state.active_pane().nodes().len()) == 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let bounds = view.read_with(cx, |v, _| v.scroll[0].0.borrow().base_handle.bounds());
        let mut labels = |row: f32| {
            let at = point(
                bounds.origin.x + px(60.),
                bounds.origin.y + px(row * metric::ROW + 12.),
            );
            cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
            view.update(cx, |v, cx| {
                // Gambar ulang tanpa menu agar tidak menutupi klik berikutnya.
                cx.notify();
                let menu = v.state.context_menu.take().expect("menu terbuka");
                v.context_entries(&menu)
                    .into_iter()
                    .filter_map(|e| match e {
                        Entry::Item { label, .. } => Some(label),
                        Entry::Separator | Entry::Tags => None,
                    })
                    .collect::<Vec<_>>()
            })
        };
        let has = |v: &[String], l: &str| v.iter().any(|x| x == l);
        let folder = labels(0.);
        assert!(has(&folder, "Open in Other Pane") && has(&folder, "Pin to Drop Shelf"));
        let markdown = labels(1.);
        assert!(has(&markdown, "Open as Markdown") && !has(&markdown, "Pin to Drop Shelf"));
        let zip = labels(2.);
        assert!(has(&zip, "Extract Here") && !has(&zip, "Open as Markdown"));
        assert!(has(&zip, "Duplicate") && has(&zip, "Compress") && has(&zip, "Open With…"));
        let background = labels(8.);
        assert!(has(&background, "New File") && !has(&background, "Move to Trash"));
    }
}
