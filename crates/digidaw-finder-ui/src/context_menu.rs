//! Menu klik kanan pada panel file: entri disusun dari konteks (item terpilih vs latar
//! panel), dirender memakai pola dropdown yang sama dengan toolbar (`toolbar_menu.rs`).

use digidaw_finder_core::{Action, ContextMenu, FileKind};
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
}

impl MainView {
    /// Entri menu untuk context menu yang terbuka.
    fn context_entries(&self, menu: &ContextMenu) -> Vec<Entry> {
        let pane = &self.state.panes[menu.pane];
        // Latar panel: aksi folder panel, tanpa aksi per-item.
        let Some(_ix) = menu.item else {
            let dir = pane.dir().to_path_buf();
            return vec![
                Entry::Item {
                    glyph: Some(Icon::Plus),
                    label: "New Folder".into(),
                    action: Action::BeginNewFolder,
                },
                Entry::Item {
                    glyph: Some(Icon::Sheet),
                    label: "Paste".into(),
                    action: Action::Paste {
                        pasteboard: digidaw_finder_platform::read_file_paths(),
                        move_items: false,
                    },
                },
                Entry::Separator,
                Entry::Item {
                    glyph: Some(Icon::Refresh),
                    label: "Refresh".into(),
                    action: Action::Reload { pane: menu.pane },
                },
                Entry::Item {
                    glyph: None,
                    label: "Open in Terminal".into(),
                    action: Action::OpenWithTool(0),
                },
                Entry::Item {
                    glyph: None,
                    label: "Add to Sidebar".into(),
                    action: Action::SidebarAdd(dir),
                },
            ];
        };
        let count = pane.selected_paths().len();
        let single = count <= 1;
        let mut v = vec![
            Entry::Item {
                glyph: Some(Icon::ChevronRight),
                label: "Open".into(),
                action: Action::OpenCursor,
            },
            Entry::Item {
                glyph: None,
                label: "Peek".into(),
                action: Action::TogglePeek,
            },
            Entry::Separator,
        ];
        if single {
            v.push(Entry::Item {
                glyph: None,
                label: "Rename".into(),
                action: Action::BeginRename,
            });
        }
        v.extend([
            Entry::Item {
                glyph: None,
                label: "Copy".into(),
                action: Action::CopySelection,
            },
            Entry::Item {
                glyph: None,
                label: "Cut".into(),
                action: Action::CutSelection,
            },
            Entry::Separator,
            Entry::Item {
                glyph: Some(Icon::Trash),
                label: if count > 1 {
                    format!("Move {count} Items to Trash")
                } else {
                    "Move to Trash".into()
                },
                action: Action::TrashSelected,
            },
        ]);
        // Pratinjau cepat untuk file markdown & arsip (W6/W3 akan mengisi aksi penuh).
        if let Some(node) = pane.cursor_node()
            && !node.is_dir
            && matches!(node.kind, FileKind::Text | FileKind::Code)
            && std::path::Path::new(&node.name)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown"))
        {
            v.push(Entry::Separator);
            v.push(Entry::Item {
                glyph: None,
                label: "Open as Markdown".into(),
                action: Action::OpenMarkdown(node.path.clone()),
            });
        }
        v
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
