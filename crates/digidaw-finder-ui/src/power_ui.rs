//! Halaman Compare (bandingkan & sinkronkan dua panel) dan Rename (rename massal).

use std::ops::Range;
use std::path::Path;

use digidaw_finder_core::{
    Action, CaseChange, CompareEntry, CompareStatus, EntryInfo, RenameRule, SyncAction,
    SyncDirection, View,
};
use digidaw_finder_index::{CancelToken, compare_dirs};
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, Focusable, FontWeight, Hsla, SharedString,
    Stateful, Subscription, Window, div, prelude::*, px, uniform_list,
};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::text_input::TextInput;
use crate::theme::{Theme, metric, mono, size};
use crate::widgets::tip;

/// Lebar kolom tabel Compare.
const SIDE_W: f32 = 170.;
const ACTION_W: f32 = 64.;
const STATUS_W: f32 = 120.;
/// Baris pratinjau rename yang digambar (sisanya diringkas).
const RENAME_ROWS: usize = 1000;

/// Input teks halaman Rename. Dibuat saat halaman dibuka, dibuang saat ditutup.
pub(crate) struct RenameInputs {
    find: Entity<TextInput>,
    replace: Entity<TextInput>,
    template: Entity<TextInput>,
    start: Entity<TextInput>,
    _subs: Vec<Subscription>,
}

/// Token pola nama yang bisa diklik untuk ditambahkan.
const TOKENS: &[(&str, &str)] = &[
    ("{name}", "Current name, after find and replace"),
    ("{n}", "Number"),
    ("{n:3}", "Number padded to 3 digits"),
    ("{date}", "Date modified, YYYY-MM-DD"),
    ("{ext}", "Extension without the dot"),
    ("{folder}", "Name of the enclosing folder"),
];

fn status_color(status: CompareStatus, theme: &Theme) -> Hsla {
    match status {
        CompareStatus::Different | CompareStatus::KindMismatch => theme.danger,
        CompareStatus::Same => theme.text_muted,
        _ => theme.cool,
    }
}

impl MainView {
    // ---- Effect ------------------------------------------------------------------------------

    pub(crate) fn compare_effect(
        &mut self,
        generation: u64,
        left: std::path::PathBuf,
        right: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        // Perbandingan sebelumnya (mis. tombol Refresh ditekan lagi) dibatalkan.
        self.compare_cancel.cancel();
        let cancel = CancelToken::new();
        self.compare_cancel = cancel.clone();
        let rx = self
            .services
            .scanner
            .run(move || compare_dirs(&left, &right, &cancel).map_err(|e| e.to_string()));
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                if result.as_ref().is_err_and(|e| e == "Cancelled") {
                    return;
                }
                let _ = this.update(cx, |this, cx| {
                    this.dispatch(Action::CompareFinished { generation, result }, cx)
                });
            }
        })
        .detach();
    }

    // ---- Komponen kecil ----------------------------------------------------------------------

    fn segmented<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: &[(T, &'static str)],
        current: T,
        to_action: impl Fn(T) -> Action + 'static,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let to_action = std::rc::Rc::new(to_action);
        div()
            .flex()
            .flex_none()
            .p(px(2.))
            .gap(px(2.))
            .rounded(px(metric::RADIUS_CONTROL))
            .border_1()
            .border_color(theme.border)
            .children(options.iter().enumerate().map(|(ix, (value, label))| {
                let on = *value == current;
                let action = to_action(*value);
                div()
                    .id((id, ix))
                    .px_2p5()
                    .h(px(metric::CONTROL - 6.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .text_size(px(size::LABEL))
                    .cursor_pointer()
                    .when(on, |d| {
                        d.bg(theme.accent_soft)
                            .text_color(theme.text)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!on, |d| {
                        d.text_color(theme.text_secondary)
                            .hover(|s| s.bg(theme.hover))
                    })
                    .child(*label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.act(action.clone(), window, cx)
                    }))
            }))
    }

    fn toggle_chip(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        action: Action,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .px_2()
            .h(px(metric::CONTROL))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .rounded(px(metric::RADIUS_CONTROL))
            .border_1()
            .border_color(if on { theme.accent } else { theme.border })
            .when(on, |d| d.bg(theme.accent_soft))
            .cursor_pointer()
            .text_size(px(size::LABEL))
            .text_color(if on { theme.text } else { theme.text_secondary })
            .hover(|s| s.border_color(theme.border_strong))
            .when(on, |d| d.child(icon(Icon::Check, 12., theme.accent)))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.act(action.clone(), window, cx)
            }))
    }

    fn page_header(title: SharedString, subtitle: &'static str, theme: &Theme) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(size::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(680.))
                    .text_size(px(size::BODY))
                    .text_color(theme.text_muted)
                    .child(subtitle),
            )
    }

    // ---- Compare -----------------------------------------------------------------------------

    fn folder_card(path: &Path, side: &'static str, theme: &Theme, cx: &Context<Self>) -> Div {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".into());
        div()
            .flex_1()
            .min_w_0()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_2p5()
            .rounded(px(metric::RADIUS_PANEL))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(icon(Icon::Folder, 18., theme.text_secondary))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_baseline()
                            .child(
                                div()
                                    .text_size(px(size::CAPTION))
                                    .text_color(theme.text_muted)
                                    .child(side),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(name),
                            ),
                    )
                    .child(
                        div()
                            .font_family(mono(cx))
                            .text_size(px(size::CAPTION))
                            .text_color(theme.text_muted)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(path.display().to_string()),
                    ),
            )
    }

    fn side_cell(info: Option<&EntryInfo>, theme: &Theme, cx: &Context<Self>) -> Div {
        let cell = div()
            .w(px(SIDE_W))
            .flex_none()
            .flex()
            .flex_col()
            .items_end()
            .font_family(mono(cx))
            .text_size(px(size::CAPTION));
        match info {
            None => cell.text_color(theme.text_muted).child("--"),
            Some(i) => cell
                .child(div().text_color(theme.text_secondary).child(if i.is_dir {
                    "Folder".to_string()
                } else {
                    format::size(i.size)
                }))
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child(format::date(i.modified)),
                ),
        }
    }

    fn compare_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = Theme::get(cx);
        let Some(c) = &self.state.compare else {
            return Vec::new();
        };
        let visible = c.visible();
        let rows: Vec<(usize, CompareEntry, SyncAction)> = visible
            [range.start.min(visible.len())..range.end.min(visible.len())]
            .iter()
            .map(|&ix| (ix, c.entries[ix].clone(), c.actions[ix]))
            .collect();
        rows.into_iter()
            .map(|(ix, e, action)| {
                let is_dir = e.left.or(e.right).is_some_and(|i| i.is_dir);
                let name = e.rel.to_string_lossy().into_owned();
                let (arrow, arrow_tip) = match action {
                    SyncAction::ToRight => (Some(Icon::ArrowRight), "Copy to the right"),
                    SyncAction::ToLeft => (Some(Icon::ArrowLeft), "Copy to the left"),
                    SyncAction::Skip => (None, "Skip. Click to choose a direction"),
                };
                let clickable = digidaw_finder_core::allowed_actions(&e).len() > 1;
                let replaces = match action {
                    SyncAction::ToRight => e.right.is_some(),
                    SyncAction::ToLeft => e.left.is_some(),
                    SyncAction::Skip => false,
                };
                div()
                    .id(("cmp-row", ix))
                    .w_full()
                    .h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .hover(|s| s.bg(theme.hover))
                    .child(icon(
                        if is_dir { Icon::Folder } else { Icon::File },
                        metric::ICON,
                        theme.text_muted,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .when(e.status == CompareStatus::Same, |d| {
                                d.text_color(theme.text_muted)
                            })
                            .child(name),
                    )
                    .child(Self::side_cell(e.left.as_ref(), &theme, cx))
                    .child(
                        div()
                            .w(px(ACTION_W))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .id(("cmp-act", ix))
                                    .w(px(44.))
                                    .h(px(24.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(metric::RADIUS_CONTROL))
                                    .border_1()
                                    .border_color(match arrow {
                                        Some(_) => theme.accent,
                                        None => theme.border,
                                    })
                                    .when(arrow.is_some(), |d| d.bg(theme.accent_soft))
                                    .when(!clickable, |d| d.opacity(0.35))
                                    .when(clickable, |d| {
                                        d.cursor_pointer()
                                            .hover(|s| s.border_color(theme.border_strong))
                                            .tooltip(tip(if replaces {
                                                format!("{arrow_tip}, replacing the older copy (it goes to the Trash)")
                                            } else {
                                                arrow_tip.to_string()
                                            }))
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, window, cx| {
                                                    this.act(
                                                        Action::CycleSyncAction(ix),
                                                        window,
                                                        cx,
                                                    )
                                                },
                                            ))
                                    })
                                    .child(match arrow {
                                        Some(a) => icon(a, 14., theme.accent).into_any_element(),
                                        None => div()
                                            .text_size(px(size::CAPTION))
                                            .text_color(theme.text_muted)
                                            .child("skip")
                                            .into_any_element(),
                                    }),
                            ),
                    )
                    .child(Self::side_cell(e.right.as_ref(), &theme, cx))
                    .child(
                        div()
                            .w(px(STATUS_W))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(size::LABEL))
                            .text_color(status_color(e.status, &theme))
                            .child(
                                div()
                                    .size(px(6.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(status_color(e.status, &theme)),
                            )
                            .child(e.status.label()),
                    )
                    .into_any_element()
            })
            .collect()
    }

    pub(crate) fn render_compare(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = &self.state.compare else {
            return div().into_any_element();
        };
        let header = Self::page_header(
            "Compare folders".into(),
            "See what differs between the two panes and copy changes across. Nothing is deleted: a file that gets replaced goes to the Trash first, and ⌘Z undoes the whole sync.",
            theme,
        );
        let folders = div()
            .flex()
            .items_center()
            .gap_2()
            .child(Self::folder_card(&c.left, "Left", theme, cx))
            .child(
                div()
                    .id("cmp-swap")
                    .size(px(30.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover).border_color(theme.border_strong))
                    .tooltip(tip("Swap sides"))
                    .child(icon(Icon::Swap, 14., theme.text_secondary))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.act(Action::SwapCompareSides, window, cx)
                    })),
            )
            .child(Self::folder_card(&c.right, "Right", theme, cx));

        let plan = c.plan();
        let replacing = plan.iter().filter(|p| p.replace).count();
        let same = c.count(CompareStatus::Same);
        let directions: Vec<(SyncDirection, &'static str)> =
            SyncDirection::ALL.iter().map(|d| (*d, d.label())).collect();
        let controls = div()
            .flex()
            .items_center()
            .gap_2()
            .child(self.segmented(
                "cmp-dir",
                &directions,
                c.direction,
                Action::SetSyncDirection,
                theme,
                cx,
            ))
            .child(self.toggle_chip(
                "cmp-same",
                "Show identical",
                c.show_same,
                Action::ToggleShowSame,
                theme,
                cx,
            ))
            .child(self.link_button(
                "cmp-refresh",
                "Compare again",
                theme,
                Action::RefreshCompare,
                cx,
            ))
            .child(div().flex_1())
            .child(self.primary_button(
                "cmp-sync",
                match (plan.len(), replacing) {
                    (0, _) => "Nothing to sync".to_string(),
                    (n, 0) => format!("Sync {n} {}", if n == 1 { "item" } else { "items" }),
                    (n, r) => format!(
                        "Sync {n} {} ({r} replaced)",
                        if n == 1 { "item" } else { "items" }
                    ),
                },
                !plan.is_empty() && self.state.busy.is_none() && !c.loading,
                theme,
                Action::RunSync,
                cx,
            ));

        // Ringkasan per status; nilai terukur dalam mono.
        let summary_order = [
            CompareStatus::OnlyLeft,
            CompareStatus::OnlyRight,
            CompareStatus::LeftNewer,
            CompareStatus::RightNewer,
            CompareStatus::Different,
            CompareStatus::KindMismatch,
            CompareStatus::Same,
        ];
        let summary = div().flex().flex_wrap().gap_x_4().gap_y_1().children(
            summary_order
                .into_iter()
                .map(|s| (s, c.count(s)))
                .filter(|(_, n)| *n > 0)
                .map(|(s, n)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(size::LABEL))
                        .child(div().size(px(6.)).rounded_full().bg(status_color(s, theme)))
                        .child(
                            div()
                                .font_family(mono(cx))
                                .text_color(theme.text)
                                .child(n.to_string()),
                        )
                        .child(div().text_color(theme.text_muted).child(s.label()))
                }),
        );

        let visible = c.visible().len();
        let body: AnyElement = if c.loading {
            div()
                .p_6()
                .text_color(theme.text_muted)
                .child("Comparing folders… Files with the same size are checked byte by byte.")
                .into_any_element()
        } else if let Some(err) = &c.error {
            div()
                .p_6()
                .flex()
                .items_center()
                .gap_2()
                .text_color(theme.danger)
                .child(icon(Icon::Warning, 15., theme.danger))
                .child(err.clone())
                .into_any_element()
        } else if visible == 0 {
            div()
                .p_6()
                .flex()
                .items_center()
                .gap_2()
                .text_color(theme.text_secondary)
                .child(icon(Icon::Check, 15., theme.ok))
                .child(if same > 0 {
                    format!("The folders match. {same} identical items.")
                } else {
                    "Both folders are empty.".to_string()
                })
                .into_any_element()
        } else {
            uniform_list(
                "compare-list",
                visible,
                cx.processor(|this, range: Range<usize>, _window, cx| this.compare_rows(range, cx)),
            )
            .flex_1()
            .into_any_element()
        };

        let table_header = div()
            .flex_none()
            .h(px(30.))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.header_bg)
            .text_size(px(size::CAPTION))
            .text_color(theme.text_muted)
            .child(div().w(px(metric::ICON)))
            .child(div().flex_1().child("Name"))
            .child(div().w(px(SIDE_W)).flex().justify_end().child("Left"))
            .child(
                div()
                    .w(px(ACTION_W))
                    .flex()
                    .justify_center()
                    .child("Action"),
            )
            .child(div().w(px(SIDE_W)).flex().justify_end().child("Right"))
            .child(div().w(px(STATUS_W)).child("Status"));

        div()
            .id("compare")
            .size_full()
            .bg(theme.bg)
            .px_8()
            .py_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(folders)
            .child(controls)
            .when(!c.loading && c.error.is_none(), |d| d.child(summary))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .rounded(px(metric::RADIUS_PANEL))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.surface)
                    .overflow_hidden()
                    .when(!c.loading && c.error.is_none() && visible > 0, |d| {
                        d.child(table_header)
                    })
                    .child(body),
            )
            .into_any_element()
    }

    // ---- Rename massal -----------------------------------------------------------------------

    /// Buat input saat halaman Rename dibuka; buang (dan kembalikan fokus) saat ditutup.
    pub(crate) fn sync_rename_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.view != View::BatchRename {
            if self.rename_inputs.take().is_some() {
                window.focus(&self.browser_focus);
            }
            return;
        }
        if self.rename_inputs.is_some() {
            return;
        }
        let rule = self
            .state
            .batch_rename
            .as_ref()
            .map(|r| r.rule.clone())
            .unwrap_or_default();
        let mut make = |text: &str, placeholder: &str| {
            cx.new(|cx| TextInput::new(cx, text, placeholder, 0..0))
        };
        let find = make(&rule.find, "Text to find");
        let replace = make(&rule.replace, "Replace with");
        let template = make(&rule.template, "{name}");
        let start = make(&rule.start.to_string(), "1");
        let subs = [&find, &replace, &template, &start]
            .into_iter()
            .map(|e| cx.observe(e, |this, _, cx| this.push_rename_rule(cx)))
            .collect();
        window.focus(&find.focus_handle(cx));
        self.rename_inputs = Some(RenameInputs {
            find,
            replace,
            template,
            start,
            _subs: subs,
        });
    }

    fn push_rename_rule(&mut self, cx: &mut Context<Self>) {
        let (Some(inputs), Some(state)) = (&self.rename_inputs, &self.state.batch_rename) else {
            return;
        };
        let text = |e: &Entity<TextInput>| e.read(cx).text().to_string();
        let rule = RenameRule {
            find: text(&inputs.find),
            replace: text(&inputs.replace),
            template: text(&inputs.template),
            start: text(&inputs.start).trim().parse().unwrap_or(1),
            ..state.rule.clone()
        };
        if rule != state.rule {
            self.dispatch(Action::SetRenameRule(rule), cx);
        }
    }

    fn rule_with(&self, f: impl FnOnce(&mut RenameRule)) -> Action {
        let mut rule = self
            .state
            .batch_rename
            .as_ref()
            .map(|r| r.rule.clone())
            .unwrap_or_default();
        f(&mut rule);
        Action::SetRenameRule(rule)
    }

    fn field(label: &'static str, input: Option<&Entity<TextInput>>, theme: &Theme) -> Div {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(px(92.))
                    .flex_none()
                    .text_size(px(size::LABEL))
                    .text_color(theme.text_secondary)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().children(input.cloned()))
    }

    pub(crate) fn render_batch_rename(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = &self.state.batch_rename else {
            return div().into_any_element();
        };
        let inputs = self.rename_inputs.as_ref();
        let n = r.items.len();
        let header = Self::page_header(
            format!("Rename {n} items").into(),
            "Change many names at once. Extensions stay as they are. Check the preview, then rename; ⌘Z undoes the whole rename.",
            theme,
        );

        let tokens = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .w(px(92.))
                    .flex_none()
                    .text_size(px(size::CAPTION))
                    .text_color(theme.text_muted)
                    .child("Insert"),
            )
            .children(TOKENS.iter().enumerate().map(|(ix, (token, hint))| {
                let token = *token;
                div()
                    .id(("rn-token", ix))
                    .px_1p5()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(theme.border)
                    .font_family(mono(cx))
                    .text_size(px(size::CAPTION))
                    .text_color(theme.cool)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover).border_color(theme.border_strong))
                    .tooltip(tip(*hint))
                    .child(token)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(inputs) = &this.rename_inputs {
                            let t = inputs.template.clone();
                            t.update(cx, |input, cx| {
                                let mut text = input.text().to_string();
                                if text.trim() == "{name}" && token != "{name}" {
                                    text.push(' ');
                                }
                                text.push_str(token);
                                input.set_text(&text, cx);
                            });
                            window.focus(&t.focus_handle(cx));
                        }
                    }))
            }));

        let cases: Vec<(CaseChange, &'static str)> =
            CaseChange::ALL.iter().map(|c| (*c, c.label())).collect();
        let rule_case = r.rule.case;
        let base_rule = r.rule.clone();
        let case_row = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(px(92.))
                    .flex_none()
                    .text_size(px(size::LABEL))
                    .text_color(theme.text_secondary)
                    .child("Letter case"),
            )
            .child(self.segmented(
                "rn-case",
                &cases,
                rule_case,
                move |c| {
                    Action::SetRenameRule(RenameRule {
                        case: c,
                        ..base_rule.clone()
                    })
                },
                theme,
                cx,
            ));

        let find_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .child(Self::field("Find", inputs.map(|i| &i.find), theme)),
            )
            .child(self.toggle_chip(
                "rn-regex",
                "Regex",
                r.rule.regex,
                self.rule_with(|r| r.regex = !r.regex),
                theme,
                cx,
            ))
            .child(self.toggle_chip(
                "rn-case-match",
                "Match case",
                r.rule.match_case,
                self.rule_with(|r| r.match_case = !r.match_case),
                theme,
                cx,
            ));
        let name_row = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().flex_1().child(Self::field(
                "Name pattern",
                inputs.map(|i| &i.template),
                theme,
            )))
            .child(
                div()
                    .text_size(px(size::LABEL))
                    .text_color(theme.text_secondary)
                    .child("Start at"),
            )
            .child(div().w(px(70.)).children(inputs.map(|i| i.start.clone())));

        let rule_panel = Self::panel(theme, "Rule")
            .gap_3()
            .child(find_row)
            .child(Self::field(
                "Replace with",
                inputs.map(|i| &i.replace),
                theme,
            ))
            .child(name_row)
            .child(tokens)
            .child(case_row);

        let changes = r.changes();
        let problems = r.problems();
        let note = match &r.preview {
            Err(_) => "Pattern error".to_string(),
            Ok(_) if problems > 0 => format!("{changes} change, {problems} need attention"),
            Ok(_) => format!("{changes} of {n} change"),
        };
        let mut preview = Self::panel_with(theme, "Preview", Some(note));
        match &r.preview {
            Err(e) => {
                preview = preview.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_color(theme.danger)
                        .child(icon(Icon::Warning, 14., theme.danger))
                        .child(e.clone()),
                );
            }
            Ok(rows) => {
                preview = preview.children(rows.iter().take(RENAME_ROWS).map(|p| {
                    let changed = p.new != p.old;
                    div()
                        .min_h(px(30.))
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .rounded(px(4.))
                        .when(p.problem.is_some(), |d| d.bg(theme.danger_soft))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_color(theme.text_secondary)
                                .child(p.old.clone()),
                        )
                        .child(icon(
                            Icon::ArrowRight,
                            13.,
                            if changed {
                                theme.accent
                            } else {
                                theme.text_muted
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
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .when(!changed, |d| d.text_color(theme.text_muted))
                                        .when(changed && p.problem.is_none(), |d| {
                                            d.font_weight(FontWeight::MEDIUM)
                                        })
                                        .child(if changed {
                                            p.new.clone()
                                        } else {
                                            "unchanged".to_string()
                                        }),
                                )
                                .children(p.problem.clone().map(|msg| {
                                    div()
                                        .text_size(px(size::CAPTION))
                                        .text_color(theme.danger)
                                        .child(msg)
                                })),
                        )
                }));
                if rows.len() > RENAME_ROWS {
                    preview = preview.child(
                        div()
                            .px_2()
                            .text_size(px(size::LABEL))
                            .text_color(theme.text_muted)
                            .child(format!("and {} more", rows.len() - RENAME_ROWS)),
                    );
                }
            }
        }

        let can_rename =
            changes > 0 && problems == 0 && r.preview.is_ok() && self.state.busy.is_none();
        let actions = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1())
            .child(self.link_button("rn-cancel", "Cancel", theme, Action::CloseModal, cx))
            .child(self.primary_button(
                "rn-go",
                if changes == 1 {
                    "Rename 1 item".to_string()
                } else {
                    format!("Rename {changes} items")
                },
                can_rename,
                theme,
                Action::CommitBatchRename,
                cx,
            ));

        div()
            .id("batch-rename")
            .size_full()
            .overflow_y_scroll()
            .bg(theme.bg)
            .px_8()
            .py_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(rule_panel)
            .child(actions)
            .child(preview)
            .into_any_element()
    }
}
