//! Titik warna tag Finder (hanya macOS; platform lain tidak pernah punya tag).

use digidaw_finder_core::Action;
use gpui::{AnyElement, ClickEvent, Context, Hsla, div, prelude::*, px, rgb};

use crate::main_view::MainView;
use crate::theme::Theme;

/// Nama tag standar Finder dan warnanya.
const COLORS: [(&str, u32); 7] = [
    ("Red", 0xff5f57),
    ("Orange", 0xf7a135),
    ("Yellow", 0xf5ce47),
    ("Green", 0x62c655),
    ("Blue", 0x3a99fc),
    ("Purple", 0xb67fd8),
    ("Gray", 0x98989d),
];

fn color(name: &str) -> Option<Hsla> {
    COLORS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| rgb(*c).into())
}

/// Titik untuk tag berwarna; `None` bila tidak ada.
pub(crate) fn tag_dots(tags: &[String]) -> Option<AnyElement> {
    let colors: Vec<Hsla> = tags.iter().filter_map(|t| color(t)).collect();
    (!colors.is_empty()).then(|| {
        div()
            .flex()
            .flex_none()
            .justify_center()
            .gap_0p5()
            .children(
                colors
                    .into_iter()
                    .map(|c| div().size(px(8.)).rounded_full().bg(c)),
            )
            .into_any_element()
    })
}

impl MainView {
    /// Baris pemilih warna di menu klik kanan.
    pub(crate) fn tag_picker(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .mx_1()
            .px_2()
            .h(px(24.))
            .flex()
            .items_center()
            .justify_between()
            .children(COLORS.iter().enumerate().map(|(ix, &(name, c))| {
                div()
                    .id(("tag", ix))
                    .size(px(16.))
                    .rounded_full()
                    .bg(rgb(c))
                    .cursor_pointer()
                    .border_2()
                    .border_color(theme.surface)
                    .hover(|s| s.border_color(theme.text))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.state.context_menu = None;
                        window.focus(&this.browser_focus);
                        this.act(Action::ToggleTag(name), window, cx);
                    }))
            }))
            .into_any_element()
    }
}
