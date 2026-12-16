//! Drop Shelf: jendela kecil selalu-di-atas (`WindowKind::PopUp`, level NSPopUpWindowLevel,
//! ikut di semua Space) berisi folder yang di-pin. File dari aplikasi lain bisa dijatuhkan ke
//! folder di sini; operasinya lewat state utama sehingga bisa di-undo.

use std::path::PathBuf;

use digidaw_finder_core::{Action, drop_mode, same_volume};
use gpui::{
    ClickEvent, Context, ExternalPaths, FontWeight, MouseButton, Subscription, WeakEntity, Window,
    div, prelude::*, px,
};

use crate::main_view::MainView;
use crate::theme::Theme;

pub struct ShelfView {
    main: WeakEntity<MainView>,
    /// Salinan folder yang di-pin. Render tidak boleh membaca `MainView`: jendela ini dibuka
    /// dari dalam update `MainView`, dan GPUI menolak membaca entitas yang sedang di-update.
    pinned: Vec<PathBuf>,
    _observe: Option<Subscription>,
}

impl ShelfView {
    pub fn new(main: WeakEntity<MainView>, pinned: Vec<PathBuf>, cx: &mut Context<Self>) -> Self {
        // Callback observe berjalan setelah update `MainView` selesai, jadi aman membacanya.
        let observe = main.upgrade().map(|entity| {
            cx.observe(&entity, |this: &mut Self, main, cx| {
                let pinned = main.read(cx).state().config.shelf.clone();
                if pinned != this.pinned {
                    this.pinned = pinned;
                }
                cx.notify();
            })
        });
        Self {
            main,
            pinned,
            _observe: observe,
        }
    }

    fn send(&self, action: Action, cx: &mut Context<Self>) {
        let _ = self.main.update(cx, |main, cx| main.dispatch(action, cx));
    }
}

impl Render for ShelfView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let pinned = self.pinned.clone();
        let _ = window;

        let rows: Vec<_> = pinned
            .iter()
            .enumerate()
            .map(|(ix, path)| {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                let dest = path.clone();
                let open = path.clone();
                div()
                    .id(("shelf-item", ix))
                    .group("shelf-row")
                    .mx_2()
                    .px_2()
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.surface)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .drag_over::<ExternalPaths>({
                        let (bg, border) = (theme.accent_soft, theme.accent);
                        move |s, _, _, _| s.bg(bg).border_color(border)
                    })
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                        let (copy, moving) = digidaw_finder_platform::drag_keys();
                        let same = paths.paths().first().is_some_and(|p| same_volume(p, &dest));
                        let mode = drop_mode(same, copy, moving);
                        let action = Action::DropPaths {
                            paths: paths.paths().to_vec(),
                            dest: dest.clone(),
                            mode,
                        };
                        this.send(action, cx);
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.send(Action::NavigateActive(open.clone()), cx);
                        cx.activate(true);
                    }))
                    .child(crate::icons::icon(
                        crate::icons::Icon::Folder,
                        15.,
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
                            .id(("shelf-x", ix))
                            .px_1()
                            .rounded_sm()
                            .text_color(theme.text_muted)
                            .invisible()
                            .group_hover("shelf-row", |s| s.visible())
                            .hover(|s| s.bg(theme.hover))
                            .child(crate::icons::icon(
                                crate::icons::Icon::X,
                                12.,
                                theme.text_muted,
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.send(Action::UnpinShelf(ix), cx);
                            })),
                    )
            })
            .collect();

        div()
            .id("shelf")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.sidebar_bg)
            .text_color(theme.text)
            .text_size(px(13.))
            // Jatuhkan folder ke area kosong untuk mem-pin-nya.
            .drag_over::<ExternalPaths>({
                let c = theme.accent_soft;
                move |s, _, _, _| s.bg(c)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                for path in paths.paths().iter().filter(|p| p.is_dir()) {
                    this.send(Action::PinToShelf(path.clone()), cx);
                }
            }))
            .child(
                div()
                    .id("shelf-header")
                    .h(px(38.))
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border)
                    // Jendela tanpa titlebar: header dipakai untuk menggeser.
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .child("Drop Shelf"),
                    )
                    .child(
                        div()
                            .id("shelf-close")
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(theme.text_muted)
                            .hover(|s| s.bg(theme.hover))
                            .child(crate::icons::icon(crate::icons::Icon::X, 12., theme.text_muted))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.send(Action::ToggleShelf, cx);
                            })),
                    ),
            )
            .child(div().pt_3().flex().flex_col().gap_2().children(rows))
            .child(
                div()
                    .mt_auto()
                    .p_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child("Drop files on a folder to copy them there (hold ⌘ to move). Drop a folder here to pin it."),
            )
    }
}
