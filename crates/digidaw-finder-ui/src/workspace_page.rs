//! Halaman workspace: kumpulan referensi folder/file dari berbagai lokasi.

use digidaw_finder_core::{Action, ItemStatus, NoticeKind};
use gpui::{
    AnyElement, ClickEvent, Context, Div, ExternalPaths, FontWeight, PathPromptOptions, Stateful,
    div, prelude::*, px,
};

use crate::icons::Icon;
use crate::main_view::MainView;
use crate::theme::Theme;

impl MainView {
    fn page_button(
        &self,
        id: &'static str,
        label: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut MainView, &mut gpui::Window, &mut Context<MainView>) + 'static,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .px_3()
            .h(px(28.))
            .flex()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .cursor_pointer()
            .hover(|s| s.bg(theme.hover))
            .text_size(px(12.))
            .child(label)
            .on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| on_click(this, window, cx)),
            )
    }

    /// Dialog pilih file/folder bawaan macOS.
    fn choose_items(&mut self, workspace: usize, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Add to Workspace".into()),
        });
        cx.spawn(async move |this, cx| {
            let action = match rx.await {
                Ok(Ok(Some(paths))) => Action::AddToWorkspace { workspace, paths },
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(e)) => Action::Notify {
                    kind: NoticeKind::Error,
                    text: format!("Could not open the file picker: {e}"),
                },
            };
            let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
        })
        .detach();
    }

    pub(crate) fn render_workspace_page(
        &self,
        ix: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ws) = self.state.config.workspaces.get(ix) else {
            return div().into_any_element();
        };
        let statuses = &self.state.workspace_status;

        let rows: Vec<_> = ws
            .items
            .iter()
            .enumerate()
            .map(|(item_ix, entry)| {
                let status = statuses.get(item_ix);
                let (icon, note, available) = match status {
                    Some(ItemStatus::Available { is_dir: true }) => {
                        (Icon::Folder, String::new(), true)
                    }
                    Some(ItemStatus::Available { is_dir: false }) => {
                        (Icon::File, String::new(), true)
                    }
                    Some(ItemStatus::VolumeMissing(v)) => {
                        (Icon::Drive, format!("“{v}” is not connected"), false)
                    }
                    Some(ItemStatus::Missing) => {
                        (Icon::Warning, "Not found at this location".into(), false)
                    }
                    None => (Icon::Clock, "Checking…".into(), true),
                };
                let parent = entry
                    .path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                div()
                    .id(("ws-item", item_ix))
                    .group("ws-row")
                    .h(px(44.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .when(!available, |d| d.opacity(0.55))
                    .child(crate::icons::icon(
                        icon,
                        17.,
                        if available {
                            theme.text_muted
                        } else {
                            theme.danger
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(entry.name()),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(11.))
                                    .text_color(if available {
                                        theme.text_muted
                                    } else {
                                        theme.danger
                                    })
                                    .child(if note.is_empty() { parent } else { note }),
                            ),
                    )
                    .child(
                        div()
                            .id(("ws-item-x", item_ix))
                            .px_2()
                            .rounded_sm()
                            .text_color(theme.text_muted)
                            .invisible()
                            .group_hover("ws-row", |s| s.visible())
                            .hover(|s| s.bg(theme.hover))
                            .child("Remove")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                let action = Action::RemoveWorkspaceItem {
                                    workspace: ix,
                                    item: item_ix,
                                };
                                this.act(action, window, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        window.focus(&this.browser_focus);
                        let action = Action::OpenWorkspaceItem {
                            workspace: ix,
                            item: item_ix,
                        };
                        this.act(action, window, cx);
                    }))
            })
            .collect();

        let empty = ws.items.is_empty();
        div()
            .id("workspace-page")
            .size_full()
            .flex()
            .flex_col()
            .p_5()
            .gap_4()
            .overflow_y_scroll()
            .drag_over::<ExternalPaths>({
                let c = theme.accent_soft;
                move |s, _, _, _| s.bg(c)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                let action = Action::AddToWorkspace {
                    workspace: ix,
                    paths: paths.paths().to_vec(),
                };
                this.act(action, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ws.name.clone()),
                    )
                    .child(self.page_button("ws-choose", "Add files…", theme, cx, move |this, _, cx| {
                        this.choose_items(ix, cx)
                    }))
                    .child(self.page_button(
                        "ws-add-sel",
                        "Add selection from pane",
                        theme,
                        cx,
                        move |this, window, cx| this.act(Action::AddSelectionToWorkspace(ix), window, cx),
                    ))
                    .child(self.page_button("ws-back", "Back to files", theme, cx, |this, window, cx| {
                        this.act(Action::ShowBrowser, window, cx)
                    })),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.text_muted)
                    .child("Links to folders and files anywhere: this Mac, iCloud Drive, or external drives. Nothing is moved or copied."),
            )
            .when(empty, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_h(px(160.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_lg()
                        .border_2()
                        .border_dashed()
                        .border_color(theme.border)
                        .text_color(theme.text_muted)
                        .child("Drag folders or files here, or use “Add files…”"),
                )
            })
            .children(rows)
            .into_any_element()
    }
}
