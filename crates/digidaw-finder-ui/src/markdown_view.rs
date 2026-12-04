//! Penampil & penyunting Markdown: Preview, Edit, Split; simpan dengan ⌘S.

use std::path::{Path, PathBuf};

use digidaw_finder_core::{Action, NoticeKind, is_markdown};
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, Focusable, FontStyle, FontWeight,
    HighlightStyle, InteractiveText, ObjectFit, StrikethroughStyle, StyledText, Subscription,
    UnderlineStyle, Window, div, img, prelude::*, px,
};

use crate::main_view::MainView;
use crate::markdown::{Block, BlockKind, Inline, parse};
use crate::text_area::{TextArea, TextAreaEvent};
use crate::theme::Theme;

/// File lebih besar dari ini tidak dibuka di editor.
pub const MAX_MARKDOWN: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MdMode {
    Preview,
    Edit,
    Split,
}

pub(crate) struct MdDoc {
    pub path: PathBuf,
    pub editor: Entity<TextArea>,
    /// Isi terakhir yang tersimpan di disk.
    pub saved: String,
    pub blocks: Vec<Block>,
    pub mode: MdMode,
    pub saving: bool,
    pub error: Option<String>,
    pub focus: FocusHandle,
    _sub: Subscription,
}

impl MdDoc {
    pub fn is_dirty(&self, cx: &gpui::App) -> bool {
        self.editor.read(cx).text() != self.saved
    }
}

/// Tulis atomik (file sementara di folder yang sama lalu rename), izin file dipertahankan.
fn save_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("file has no folder"))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.digidaw-finder-save"));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn read_markdown(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_MARKDOWN {
        return Err(format!(
            "The file is larger than {} MB; open it in another editor",
            MAX_MARKDOWN / 1024 / 1024
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "The file is not UTF-8 text".to_string())
}

impl MainView {
    pub(crate) fn load_markdown_effect(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(doc) = &self.md {
            if doc.path == path {
                return;
            }
            if doc.is_dirty(cx) {
                // Jangan buang perubahan: kembali ke dokumen yang belum disimpan.
                let old = doc.path.clone();
                let name = old
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.dispatch(Action::OpenMarkdown(old), cx);
                let text = format!("Save or revert “{name}” before opening another file");
                self.dispatch(
                    Action::Notify {
                        kind: NoticeKind::Info,
                        text,
                    },
                    cx,
                );
                return;
            }
        }
        let job = path.clone();
        let rx = self.services.previews.run(move || read_markdown(&job));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("interrupted".into()));
            let _ = this.update(cx, |this, cx| {
                // Pengguna mungkin sudah pindah ke file lain.
                if this.state.markdown.as_ref() != Some(&path) {
                    return;
                }
                let (text, error) = match result {
                    Ok(t) => (t, None),
                    Err(e) => (String::new(), Some(e)),
                };
                this.open_doc(path, text, error, cx);
            });
        })
        .detach();
    }

    fn open_doc(
        &mut self,
        path: PathBuf,
        text: String,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let editor = cx.new(|cx| TextArea::new(cx, &text, "Start writing Markdown…"));
        let sub = cx.subscribe(&editor, |this, editor, ev: &TextAreaEvent, cx| match ev {
            TextAreaEvent::Changed => {
                if let Some(doc) = &mut this.md
                    && doc.mode != MdMode::Edit
                {
                    doc.blocks = parse(editor.read(cx).text());
                }
                cx.notify();
            }
            TextAreaEvent::Save => this.save_markdown(cx),
            TextAreaEvent::Close => this.dispatch(Action::ShowBrowser, cx),
        });
        // File kosong langsung dibuka untuk disunting.
        let mode = if text.trim().is_empty() && error.is_none() {
            MdMode::Edit
        } else {
            self.md.as_ref().map_or(MdMode::Preview, |d| d.mode)
        };
        self.md = Some(MdDoc {
            path,
            blocks: parse(&text),
            saved: text,
            editor,
            mode,
            saving: false,
            error,
            focus: cx.focus_handle(),
            _sub: sub,
        });
        self.md_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn set_md_mode(
        &mut self,
        mode: MdMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = &mut self.md else {
            return;
        };
        doc.mode = mode;
        if mode != MdMode::Edit {
            doc.blocks = parse(doc.editor.read(cx).text());
        }
        self.focus_md(window, cx);
        cx.notify();
    }

    /// Fokus ke editor (Edit/Split) atau ke halaman (Preview) agar ⌘S/Esc bekerja.
    pub(crate) fn focus_md(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.md_focus_pending = false;
        let Some(doc) = &self.md else {
            return;
        };
        if doc.mode == MdMode::Preview {
            window.focus(&doc.focus);
        } else {
            let h = doc.editor.read(cx).focus_handle(cx);
            window.focus(&h);
        }
    }

    pub(crate) fn save_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &mut self.md else {
            return;
        };
        if doc.saving || doc.error.is_some() {
            return;
        }
        let text = doc.editor.read(cx).text().to_string();
        if text == doc.saved {
            return;
        }
        doc.saving = true;
        let path = doc.path.clone();
        let job = (path.clone(), text.clone());
        let rx = self
            .services
            .scanner
            .run(move || save_atomic(&job.0, &job.1).map_err(|e| e.to_string()));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("interrupted".into()));
            let _ = this.update(cx, |this, cx| {
                if let Some(doc) = &mut this.md
                    && doc.path == path
                {
                    doc.saving = false;
                    if result.is_ok() {
                        doc.saved = text;
                    }
                }
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let action = match result {
                    Ok(()) => Action::Notify {
                        kind: NoticeKind::Info,
                        text: format!("Saved “{name}”"),
                    },
                    Err(e) => Action::Notify {
                        kind: NoticeKind::Error,
                        text: format!("Could not save “{name}”: {e}"),
                    },
                };
                this.dispatch(action, cx);
            });
        })
        .detach();
    }

    /// Kembalikan isi editor ke versi tersimpan.
    pub(crate) fn revert_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &mut self.md else {
            return;
        };
        let saved = doc.saved.clone();
        doc.editor.update(cx, |e, cx| e.set_text(&saved, cx));
        doc.blocks = parse(&saved);
        cx.notify();
    }

    /// Klik tautan di pratinjau.
    fn follow_link(&mut self, href: &str, cx: &mut Context<Self>) {
        let lower = href.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:")
        {
            self.dispatch(
                Action::Notify {
                    kind: NoticeKind::Info,
                    text: format!("Opening {href}"),
                },
                cx,
            );
            cx.open_url(href);
            return;
        }
        if href.starts_with('#') {
            return;
        }
        let Some(base) = self
            .md
            .as_ref()
            .and_then(|d| d.path.parent().map(Path::to_path_buf))
        else {
            return;
        };
        let rel = href.split('#').next().unwrap_or(href);
        let target = base.join(rel);
        if !target.exists() {
            self.dispatch(
                Action::Notify {
                    kind: NoticeKind::Error,
                    text: format!("“{rel}” was not found"),
                },
                cx,
            );
        } else if is_markdown(&target) {
            self.dispatch(Action::OpenMarkdown(target), cx);
        } else {
            self.dispatch(Action::Reveal(target), cx);
        }
    }

    // ---- Render ---------------------------------------------------------------------------

    pub(crate) fn render_markdown(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.md_focus_pending {
            self.focus_md(window, cx);
        }
        let Some(doc) = &self.md else {
            return div()
                .p_6()
                .text_color(theme.text_muted)
                .child("Opening…")
                .into_any_element();
        };
        let name = doc
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dirty = doc.is_dirty(cx);
        let mode = doc.mode;
        let mode_button =
            |id: &'static str, label: &'static str, m: MdMode, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .px_3()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .rounded_md()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .when(mode == m, |d| d.bg(theme.accent_soft))
                    .hover(|s| s.bg(theme.hover))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.set_md_mode(m, window, cx)
                    }))
            };
        let can_save = dirty && !doc.saving && doc.error.is_none();
        let bar = div()
            .h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name)
                    .when(dirty, |d| {
                        d.child(
                            div()
                                .ml_2()
                                .text_size(px(crate::theme::size::CAPTION))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(theme.accent)
                                .child("Edited"),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .child(mode_button("md-preview", "Preview", MdMode::Preview, cx))
                    .child(mode_button("md-edit", "Edit", MdMode::Edit, cx))
                    .child(mode_button("md-split", "Split", MdMode::Split, cx)),
            )
            .when(dirty, |d| {
                d.child(
                    div()
                        .id("md-revert")
                        .px_2()
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .rounded_md()
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .hover(|s| s.bg(theme.hover))
                        .child("Revert")
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.revert_markdown(cx)),
                        ),
                )
            })
            .child(
                div()
                    .id("md-save")
                    .px_3()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .rounded_md()
                    .text_size(px(12.))
                    .when(can_save, |d| {
                        d.bg(theme.accent)
                            .text_color(theme.selection_text)
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.save_markdown(cx)),
                            )
                    })
                    .when(!can_save, |d| {
                        d.bg(theme.input_bg).text_color(theme.text_muted)
                    })
                    .child(if doc.saving { "Saving…" } else { "Save ⌘S" }),
            );

        if let Some(err) = &doc.error {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(bar)
                .child(div().p_6().text_color(theme.danger).child(err.clone()))
                .into_any_element();
        }

        let editor = doc.editor.clone();
        let base = doc.path.parent().map(Path::to_path_buf);
        let blocks = doc.blocks.clone();
        let focus = doc.focus.clone();
        let preview = |this: &mut Self, cx: &mut Context<Self>| {
            let rendered: Vec<AnyElement> = blocks
                .iter()
                .enumerate()
                .map(|(ix, b)| this.render_block(ix, b, base.as_deref(), theme, cx))
                .collect();
            div()
                .id("md-preview-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .child(
                    div()
                        .max_w(px(780.))
                        .mx_auto()
                        .px_6()
                        .py_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .when(rendered.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_color(theme.text_muted)
                                    .child("This file is empty."),
                            )
                        })
                        .children(rendered),
                )
        };
        let body = match mode {
            MdMode::Preview => div().size_full().flex().child(preview(self, cx)),
            MdMode::Edit => div().size_full().child(editor),
            MdMode::Split => div()
                .size_full()
                .flex()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .border_r_1()
                        .border_color(theme.border)
                        .child(editor),
                )
                .child(preview(self, cx)),
        };
        div()
            .id("markdown")
            .key_context("MarkdownView")
            .track_focus(&focus)
            .size_full()
            .flex()
            .flex_col()
            .on_action(
                cx.listener(|this, _: &crate::keymap::SaveDocument, _, cx| this.save_markdown(cx)),
            )
            .child(bar)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn styled_inline(
        &self,
        id: (&'static str, usize),
        inline: &Inline,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let highlights: Vec<_> = inline
            .spans
            .iter()
            .map(|(r, s)| {
                let style = HighlightStyle {
                    font_weight: s.bold.then_some(FontWeight::BOLD),
                    font_style: s.italic.then_some(FontStyle::Italic),
                    background_color: s.code.then_some(theme.input_bg),
                    color: if s.link {
                        Some(theme.accent)
                    } else if s.code {
                        Some(theme.text)
                    } else {
                        None
                    },
                    underline: s.link.then_some(UnderlineStyle {
                        color: Some(theme.accent),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    strikethrough: s.strike.then_some(StrikethroughStyle {
                        color: Some(theme.text_muted),
                        thickness: px(1.),
                    }),
                    ..Default::default()
                };
                (r.clone(), style)
            })
            .collect();
        let text = StyledText::new(inline.text.clone()).with_highlights(highlights);
        if inline.links.is_empty() {
            return text.into_any_element();
        }
        let ranges: Vec<_> = inline.links.iter().map(|(r, _)| r.clone()).collect();
        let urls: Vec<String> = inline.links.iter().map(|(_, u)| u.clone()).collect();
        let view = cx.entity().downgrade();
        InteractiveText::new(id, text)
            .on_click(ranges, move |ix, _, cx| {
                if let Some(url) = urls.get(ix).cloned() {
                    let _ = view.update(cx, |this, cx| this.follow_link(&url, cx));
                }
            })
            .into_any_element()
    }

    fn render_block(
        &mut self,
        ix: usize,
        b: &Block,
        base: Option<&Path>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let indent = px(20. * b.depth.saturating_sub(1) as f32);
        let el: AnyElement = match &b.kind {
            BlockKind::Heading(level) => {
                let size = match level {
                    1 => 26.,
                    2 => 21.,
                    3 => 17.,
                    4 => 15.,
                    _ => 14.,
                };
                div()
                    .pt(px(if *level <= 2 { 8. } else { 4. }))
                    .text_size(px(size))
                    .line_height(px(size * 1.35))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(*level <= 2, |d| {
                        d.pb_1().border_b_1().border_color(theme.border)
                    })
                    .child(self.styled_inline(("md-h", ix), &b.inline, theme, cx))
                    .into_any_element()
            }
            BlockKind::Paragraph => div()
                .pl(if b.depth > 0 {
                    indent + px(22.)
                } else {
                    px(0.)
                })
                .child(self.styled_inline(("md-p", ix), &b.inline, theme, cx))
                .into_any_element(),
            BlockKind::ListItem { marker } => div()
                .pl(indent)
                .flex()
                .child(
                    div()
                        .w(px(22.))
                        .flex_none()
                        .text_color(theme.text_muted)
                        .child(marker.clone()),
                )
                .child(div().flex_1().min_w_0().child(self.styled_inline(
                    ("md-li", ix),
                    &b.inline,
                    theme,
                    cx,
                )))
                .into_any_element(),
            BlockKind::Code { lang } => div()
                .ml(indent)
                .p_3()
                .rounded_md()
                .bg(theme.input_bg)
                .font_family("Menlo")
                .text_size(px(12.))
                .line_height(px(18.))
                .flex()
                .flex_col()
                .gap_1()
                .children(lang.clone().map(|l| {
                    div()
                        .text_size(px(10.))
                        .text_color(theme.text_muted)
                        .child(l)
                }))
                .child(b.inline.text.clone())
                .into_any_element(),
            BlockKind::Rule => div()
                .my_2()
                .h(px(1.))
                .w_full()
                .bg(theme.border)
                .into_any_element(),
            BlockKind::Table { rows, header } => {
                let rendered: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .map(|(r, row)| {
                        let is_head = *header && r == 0;
                        div()
                            .flex()
                            .when(r > 0, |d| d.border_t_1().border_color(theme.border))
                            .when(is_head, |d| {
                                d.bg(theme.input_bg).font_weight(FontWeight::SEMIBOLD)
                            })
                            .children(row.iter().enumerate().map(|(c, cell)| {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px_2()
                                    .py_1()
                                    .when(c > 0, |d| d.border_l_1().border_color(theme.border))
                                    .child(self.styled_inline(
                                        ("md-cell", ix * 1000 + r * 50 + c),
                                        cell,
                                        theme,
                                        cx,
                                    ))
                            }))
                    })
                    .collect();
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(13.))
                    .overflow_hidden()
                    .children(rendered)
                    .into_any_element()
            }
            BlockKind::Image { url, alt } => {
                let lower = url.to_ascii_lowercase();
                let source = if lower.starts_with("http://") || lower.starts_with("https://") {
                    self.link_image(url, cx)
                } else {
                    base.map(|b| b.join(url.split('#').next().unwrap_or(url)))
                        .filter(|p| p.is_file())
                };
                match source {
                    Some(p) => div()
                        .max_h(px(480.))
                        .child(
                            img(p)
                                .max_w_full()
                                .max_h(px(480.))
                                .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element(),
                    None => div()
                        .text_color(theme.text_muted)
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(crate::icons::icon(
                            crate::icons::Icon::Image,
                            15.,
                            theme.text_muted,
                        ))
                        .child(if alt.is_empty() {
                            url.clone()
                        } else {
                            alt.clone()
                        })
                        .into_any_element(),
                }
            }
        };
        if b.quote {
            div()
                .pl_3()
                .border_l_2()
                .border_color(theme.border)
                .text_color(theme.text_muted)
                .child(el)
                .into_any_element()
        } else {
            el
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_is_atomic() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("notes.md");
        std::fs::write(&p, "old").unwrap();
        save_atomic(&p, "# new\n").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "# new\n");
        // Tidak ada file sementara yang tertinggal.
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn save_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("notes.md");
        std::fs::write(&p, "old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        save_atomic(&p, "# new\n").unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn read_limits() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("bin.md");
        std::fs::write(&p, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_markdown(&p).unwrap_err().contains("UTF-8"));
        assert!(read_markdown(&tmp.path().join("missing.md")).is_err());
        std::fs::write(&p, "ok").unwrap();
        assert_eq!(read_markdown(&p).unwrap(), "ok");
    }
}
