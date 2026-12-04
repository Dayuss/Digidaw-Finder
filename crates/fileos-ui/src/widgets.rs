//! Komponen kecil bersama: tooltip, chip tombol keyboard, label bagian.

use gpui::{AnyView, App, Context, Div, IntoElement, SharedString, Window, div, prelude::*, px};

use crate::theme::{Theme, metric, mono, size};

/// Tooltip teks (dipakai tombol ikon agar tetap punya nama).
pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        div()
            .px_2()
            .py_1()
            .rounded(px(metric::RADIUS_CONTROL))
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border_strong)
            .text_size(px(size::LABEL))
            .text_color(theme.text)
            .child(self.0.clone())
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// Chip tombol keyboard: `F5` copy.
pub fn kbd(key: &'static str, label: &'static str, cx: &App) -> Div {
    let theme = Theme::get(cx);
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .px(px(5.))
                .h(px(16.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .font_family(mono(cx))
                .text_size(px(10.))
                .text_color(theme.text_secondary)
                .child(key),
        )
        .child(label)
}

/// Judul bagian: font isi, satu tingkat lebih kecil, huruf biasa, warna redup.
pub fn section_label(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .text_size(px(size::LABEL))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme.text_muted)
        .child(text.into())
}
