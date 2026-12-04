//! Dropdown toolbar: "View" (mode tampilan + file tersembunyi) dan "Layout" (susunan panel +
//! layout tersimpan). Menggantikan deretan tombol ikon agar toolbar ringkas.

use digidaw_finder_core::{Action, LayoutKind, ViewMode};
use gpui::{
    AnyElement, ClickEvent, Context, Corner, FontWeight, MouseButton, SharedString, anchored,
    deferred, div, prelude::*, px, relative,
};

use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};
use crate::widgets::tip;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolbarMenu {
    View,
    Layout,
}

enum Entry {
    Heading(&'static str),
    Item {
        glyph: Option<Icon>,
        label: SharedString,
        shortcut: Option<&'static str>,
        checked: bool,
        action: Action,
    },
    Separator,
}

pub(crate) fn view_glyph(m: ViewMode) -> Icon {
    match m {
        ViewMode::Icons => Icon::ViewIcons,
        ViewMode::List => Icon::ViewList,
        ViewMode::Columns => Icon::ViewColumns,
        ViewMode::Gallery => Icon::ViewGallery,
    }
}

pub(crate) fn layout_glyph(kind: LayoutKind) -> (Icon, &'static str, &'static str) {
    match kind {
        LayoutKind::Single => (Icon::LayoutSingle, "One pane", "⌥⌘1"),
        LayoutKind::Columns2 => (Icon::LayoutCols2, "Two panes side by side", "⌥⌘2"),
        LayoutKind::Rows2 => (Icon::LayoutRows2, "Two panes stacked", "⌥⌘3"),
        LayoutKind::Columns3 => (Icon::LayoutCols3, "Three panes", "⌥⌘4"),
        LayoutKind::Grid4 => (Icon::LayoutGrid4, "Four panes", "⌥⌘5"),
    }
}

impl MainView {
    fn menu_entries(&self, which: ToolbarMenu) -> Vec<Entry> {
        match which {
            ToolbarMenu::View => {
                let current = self.state.active_pane().mode();
                let mut v: Vec<Entry> = vec![Entry::Heading("Show items")];
                v.extend(ViewMode::ALL.into_iter().zip(["⌘1", "⌘2", "⌘3", "⌘4"]).map(
                    |(m, key)| Entry::Item {
                        glyph: Some(view_glyph(m)),
                        label: m.label().into(),
                        shortcut: Some(key),
                        checked: m == current,
                        action: Action::SetViewMode(m),
                    },
                ));
                v.push(Entry::Separator);
                v.push(Entry::Item {
                    glyph: Some(if self.state.config.show_hidden {
                        Icon::Eye
                    } else {
                        Icon::EyeOff
                    }),
                    label: "Show hidden files".into(),
                    shortcut: Some("⇧⌘."),
                    checked: self.state.config.show_hidden,
                    action: Action::ToggleHidden,
                });
                v
            }
            ToolbarMenu::Layout => {
                let current = self.state.config.layout;
                let mut v: Vec<Entry> = vec![Entry::Heading("Panes")];
                v.extend(LayoutKind::ALL.into_iter().map(|k| {
                    let (glyph, label, key) = layout_glyph(k);
                    Entry::Item {
                        glyph: Some(glyph),
                        label: label.into(),
                        shortcut: Some(key),
                        checked: k == current,
                        action: Action::SetLayout(k),
                    }
                }));
                if !self.state.config.layouts.is_empty() {
                    v.push(Entry::Separator);
                    v.push(Entry::Heading("Saved layouts"));
                    v.extend(self.state.config.layouts.iter().enumerate().map(|(ix, l)| {
                        Entry::Item {
                            glyph: Some(layout_glyph(l.kind).0),
                            label: l.name.clone().into(),
                            shortcut: None,
                            checked: false,
                            action: Action::ApplyLayout(ix),
                        }
                    }));
                }
                v.push(Entry::Separator);
                v.push(Entry::Item {
                    glyph: Some(Icon::Plus),
                    label: "Save current layout…".into(),
                    shortcut: Some("⌥⌘S"),
                    checked: false,
                    action: Action::BeginSaveLayout,
                });
                v
            }
        }
    }

    fn render_menu(&self, which: ToolbarMenu, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono = mono(cx);
        let mut menu = div()
            .id(match which {
                ToolbarMenu::View => "menu-view",
                ToolbarMenu::Layout => "menu-layout",
            })
            .w(px(250.))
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
            // Klik di luar menu menutupnya.
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.toolbar_menu = None;
                cx.notify();
            }));
        for (ix, e) in self.menu_entries(which).into_iter().enumerate() {
            menu = match e {
                Entry::Heading(t) => menu.child(
                    div()
                        .px_3()
                        .pt_1p5()
                        .pb_1()
                        .text_size(px(size::CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_muted)
                        .child(t),
                ),
                Entry::Separator => menu.child(div().my_1().h(px(1.)).bg(theme.border)),
                Entry::Item {
                    glyph,
                    label,
                    shortcut,
                    checked,
                    action,
                } => menu.child(
                    div()
                        .id(("menu-item", ix))
                        .mx_1()
                        .px_2()
                        .h(px(metric::CONTROL))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(metric::RADIUS_CONTROL))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .child(
                            div()
                                .w(px(14.))
                                .flex_none()
                                .when(checked, |d| d.child(icon(Icon::Check, 13., theme.accent))),
                        )
                        .children(glyph.map(|g| {
                            icon(
                                g,
                                metric::ICON,
                                if checked {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                },
                            )
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(label),
                        )
                        .children(shortcut.map(|k| {
                            div()
                                .flex_none()
                                .font_family(mono)
                                .text_size(px(size::CAPTION))
                                .text_color(theme.text_muted)
                                .child(k)
                        }))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.toolbar_menu = None;
                            window.focus(&this.browser_focus);
                            this.act(action.clone(), window, cx);
                        })),
                ),
            };
        }
        menu.into_any_element()
    }

    /// Tombol dropdown toolbar: ikon pilihan aktif + ▾, menu di bawahnya saat terbuka.
    pub(crate) fn toolbar_dropdown(
        &self,
        which: ToolbarMenu,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.toolbar_menu == Some(which);
        let (glyph, label) = match which {
            ToolbarMenu::View => (
                view_glyph(self.state.active_pane().mode()),
                "Show items as…",
            ),
            ToolbarMenu::Layout => (layout_glyph(self.state.config.layout).0, "Pane layout"),
        };
        let button = div()
            .id(match which {
                ToolbarMenu::View => "dd-view",
                ToolbarMenu::Layout => "dd-layout",
            })
            .h(px(metric::CONTROL))
            .pl_2()
            .pr_1p5()
            .flex()
            .items_center()
            .gap_1()
            .rounded(px(metric::RADIUS_CONTROL))
            .border_1()
            .border_color(if open {
                theme.border_strong
            } else {
                theme.border
            })
            .when(open, |d| d.bg(theme.hover))
            .cursor_pointer()
            .hover(|s| s.bg(theme.hover).border_color(theme.border_strong))
            .child(icon(glyph, metric::ICON + 1., theme.text_secondary))
            .child(icon(Icon::ChevronDown, 11., theme.text_muted))
            .when(!open, |d| d.tooltip(tip(label)))
            // Jangan biarkan mouse-down sampai ke `on_mouse_down_out` menu yang sama.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.toolbar_menu = if this.toolbar_menu == Some(which) {
                    None
                } else {
                    Some(which)
                };
                cx.notify();
            }));
        div()
            .relative()
            .flex_none()
            .child(button)
            .when(open, |d| {
                d.child(
                    // Titik jangkar di pojok kanan bawah tombol; menu terbuka ke bawah-kiri.
                    div().absolute().right_0().top(relative(1.)).child(
                        deferred(
                            anchored()
                                .anchor(Corner::TopRight)
                                .offset(gpui::point(px(0.), px(4.)))
                                .snap_to_window_with_margin(px(8.))
                                .child(self.render_menu(which, theme, cx)),
                        )
                        .with_priority(1),
                    ),
                )
            })
            .into_any_element()
    }
}
