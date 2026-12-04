//! Smart Downloads, Smart Clean, dan About This Mac: effect (di pool I/O) dan halaman.

use std::path::Path;
use std::time::SystemTime;

use digidaw_finder_core::{Action, CleanCategory, DiskSpace, Suggestion, plan_downloads};
use digidaw_finder_index::{
    CancelToken, CleanThresholds, collect_downloads, evaluate_clean, largest_folders,
};
use digidaw_finder_platform::SystemSummary;
use digidaw_finder_platform::system::{
    self, BatteryInfo, DisplayInfo, MemoryInfo, SecurityStatus, VolumeCapacity,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, Hsla, SharedString, Stateful, div,
    prelude::*, px, relative,
};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};

const USAGE_ROWS: usize = 12;

/// Data About This Mac (tampilan saja, tidak lewat reducer).
#[derive(Debug, Clone, Default)]
pub(crate) struct AboutData {
    pub summary: SystemSummary,
    pub memory: MemoryInfo,
    pub storage: Option<VolumeCapacity>,
    pub battery: Option<BatteryInfo>,
    pub security: SecurityStatus,
    pub displays: Vec<DisplayInfo>,
}

/// Ruang disk termasuk ruang purgeable APFS (seperti Finder).
pub(crate) fn disk_with_purgeable(path: &Path) -> Option<DiskSpace> {
    let v = system::volume_capacity(path)?;
    Some(DiskSpace {
        total: v.total?,
        available: v.available_for_important_usage.or(v.available)?,
    })
}

impl MainView {
    // ---- Effects ----------------------------------------------------------------------------

    pub(crate) fn plan_downloads_effect(
        &mut self,
        dir: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        let rx = self.services.scanner.run(move || {
            let last_used = |p: &Path| system::last_used_date(p);
            let (files, dupes) = collect_downloads(&dir, &last_used, &CancelToken::new())?;
            Some(plan_downloads(&dir, files, &dupes, SystemTime::now()))
        });
        cx.spawn(async move |this, cx| {
            let plan = rx.await.ok().flatten().unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.dispatch(Action::DownloadsPlanned(plan), cx)
            });
        })
        .detach();
    }

    pub(crate) fn scan_clean_effect(&mut self, cx: &mut Context<Self>) {
        let home = self.state.home.clone();
        let rx = self.services.scanner.run(move || {
            let fda = system::has_full_disk_access(&home);
            let last_used = |p: &Path| system::last_used_date(p);
            let suggestions = evaluate_clean(
                &home,
                SystemTime::now(),
                fda,
                &last_used,
                CleanThresholds::default(),
                &CancelToken::new(),
            );
            (suggestions, fda)
        });
        cx.spawn(async move |this, cx| {
            if let Ok((suggestions, full_disk_access)) = rx.await {
                let action = Action::CleanScanned {
                    suggestions,
                    full_disk_access,
                };
                let _ = this.update(cx, |this, cx| this.dispatch(action, cx));
            }
        })
        .detach();
    }

    pub(crate) fn scan_usage_effect(&mut self, cx: &mut Context<Self>) {
        let home = self.state.home.clone();
        let rx = self.services.previews.run(move || {
            let capacity = system::volume_capacity(&home);
            (
                largest_folders(&home, USAGE_ROWS, &CancelToken::new()),
                capacity,
            )
        });
        cx.spawn(async move |this, cx| {
            if let Ok((usage, capacity)) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.capacity = capacity;
                    this.dispatch(Action::UsageScanned(usage), cx)
                });
            }
        })
        .detach();
    }

    pub(crate) fn load_about_effect(&mut self, cx: &mut Context<Self>) {
        // NSScreen hanya boleh dari main thread; sisanya di pool (perintah keamanan bisa lambat).
        let displays = system::displays();
        let rx = self.services.previews.run(|| AboutData {
            summary: system::summary(),
            memory: system::memory(),
            storage: system::volume_capacity(Path::new("/")),
            battery: system::battery(),
            security: system::security_status(),
            displays: Vec::new(),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(mut data) = rx.await {
                data.displays = displays;
                let _ = this.update(cx, |this, cx| {
                    this.about = Some(data);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ---- Komponen bersama --------------------------------------------------------------------

    pub(crate) fn page(
        &self,
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        theme: &Theme,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .bg(theme.bg)
            .px_8()
            .py_6()
            .flex()
            .flex_col()
            .gap_5()
            .child(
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
                            .max_w(px(640.))
                            .text_size(px(size::BODY))
                            .text_color(theme.text_muted)
                            .child(subtitle),
                    ),
            )
    }

    /// Panel bergaris tipis: judul (huruf biasa) dan catatan opsional di kanan.
    pub(crate) fn panel(theme: &Theme, title: impl Into<SharedString>) -> Div {
        Self::panel_with(theme, title, None::<SharedString>)
    }

    pub(crate) fn panel_with(
        theme: &Theme,
        title: impl Into<SharedString>,
        note: Option<impl Into<SharedString>>,
    ) -> Div {
        div()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(metric::RADIUS_PANEL))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(
                div()
                    .pb_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(size::LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(title.into()),
                    )
                    .children(note.map(|n| {
                        div()
                            .text_size(px(size::CAPTION))
                            .text_color(theme.text_muted)
                            .child(n.into())
                    })),
            )
    }

    pub(crate) fn primary_button(
        &self,
        id: &'static str,
        label: String,
        enabled: bool,
        theme: &Theme,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .px_4()
            .h(px(metric::CONTROL + 4.))
            .flex()
            .flex_none()
            .items_center()
            .rounded(px(metric::RADIUS_CONTROL))
            .text_size(px(size::BODY))
            .font_weight(FontWeight::MEDIUM)
            .border_1()
            .when(enabled, |d| {
                d.bg(theme.accent)
                    .border_color(theme.accent)
                    .text_color(theme.selection_text)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.act(action.clone(), window, cx)
                    }))
            })
            .when(!enabled, |d| {
                d.border_color(theme.border).text_color(theme.text_muted)
            })
            .child(label)
    }

    pub(crate) fn link_button(
        &self,
        id: &'static str,
        label: &'static str,
        theme: &Theme,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .px_2()
            .h(px(metric::CONTROL))
            .flex()
            .flex_none()
            .items_center()
            .rounded(px(metric::RADIUS_CONTROL))
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .text_size(px(size::LABEL))
            .text_color(theme.text_secondary)
            .hover(|s| s.bg(theme.hover).border_color(theme.border_strong))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.act(action.clone(), window, cx)
            }))
    }

    pub(crate) fn bar(frac: f32, color: Hsla, theme: &Theme) -> Div {
        div()
            .h(px(4.))
            .w_full()
            .rounded_full()
            .bg(theme.border)
            .child(
                div()
                    .h_full()
                    .w(relative(frac.clamp(0., 1.)))
                    .rounded_full()
                    .bg(color),
            )
    }

    pub(crate) fn checkbox(on: bool, enabled: bool, theme: &Theme) -> Div {
        div()
            .size(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .border_1()
            .border_color(if on {
                theme.accent
            } else {
                theme.border_strong
            })
            .when(on, |d| d.bg(theme.accent))
            .when(!enabled, |d| d.opacity(0.4))
            .when(on, |d| {
                d.child(icon(Icon::Check, 12., theme.selection_text))
            })
    }

    // ---- Smart Downloads --------------------------------------------------------------------

    pub(crate) fn render_smart_downloads(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.page(
            "smart-downloads",
            "Smart Downloads",
            "Sort the files in Downloads into folders by type. Review the plan first; ⌘Z undoes the whole move.",
            theme,
        );
        if self.state.downloads_loading && self.state.downloads.is_empty() {
            return page
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child("Looking at your Downloads folder…"),
                )
                .into_any_element();
        }
        let items = &self.state.downloads;
        if items.is_empty() {
            return page
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child("Downloads has no loose files to organize."),
                )
                .into_any_element();
        }
        let selected = items.iter().filter(|i| i.selected).count();
        let selected_bytes: u64 = items.iter().filter(|i| i.selected).map(|i| i.size).sum();
        let flagged = items.iter().filter(|i| !i.flags.is_empty()).count();
        let mut folders: Vec<&str> = items
            .iter()
            .filter(|i| i.selected)
            .map(|i| i.category.folder_name())
            .collect();
        folders.dedup();

        let rows: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let name = item
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let chips: Vec<_> = item
                    .flags
                    .iter()
                    .map(|f| {
                        div()
                            .px_1p5()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.accent_soft)
                            .text_size(px(size::CAPTION))
                            .text_color(theme.text_secondary)
                            .child(f.describe())
                    })
                    .collect();
                div()
                    .id(("dl-row", ix))
                    .px_2()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .child(Self::checkbox(item.selected, true, theme))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(name),
                            )
                            .when(!chips.is_empty(), |d| {
                                d.child(div().flex().flex_wrap().gap_1().children(chips))
                            }),
                    )
                    .child(
                        div()
                            .w(px(130.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(size::LABEL))
                            .text_color(theme.text_secondary)
                            .child(icon(Icon::Folder, 13., theme.text_muted))
                            .child(item.category.folder_name()),
                    )
                    .child(
                        div()
                            .w(px(80.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .font_family(mono(cx))
                            .text_size(px(size::LABEL))
                            .text_color(theme.text_muted)
                            .child(format::size(item.size)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.act(Action::ToggleDownload(ix), window, cx)
                    }))
            })
            .collect();

        page.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(format!(
                    "{} files, {} flagged for review, {} selected",
                    items.len(),
                    flagged,
                    selected
                ))
                .child(
                    div()
                        .text_size(px(size::LABEL))
                        .text_color(theme.text_muted)
                        .child(if folders.is_empty() {
                            "Nothing selected yet.".to_string()
                        } else {
                            format!("Into {}", folders.join(", "))
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.link_button("dl-all", "Select all", theme, Action::SelectAllDownloads(true), cx))
                .child(self.link_button("dl-none", "Select none", theme, Action::SelectAllDownloads(false), cx))
                .child(self.primary_button(
                    "dl-go",
                    format!("Organize {selected} files ({})", format::size(selected_bytes)),
                    selected > 0 && self.state.busy.is_none(),
                    theme,
                    Action::OrganizeDownloads,
                    cx,
                ))
                .child(div().flex_1()),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(theme.text_muted)
                .child("Flags are for review only: nothing is deleted. Unfinished downloads and folders stay where they are."),
        )
        .child(Self::panel(theme, "Plan").children(rows))
        .into_any_element()
    }

    // ---- Smart Clean ------------------------------------------------------------------------

    /// Baris saran dengan kotak centang. `on`: terpilih; `toggle`: aksi saat diklik.
    pub(crate) fn suggestion_row(
        &self,
        s: &Suggestion,
        on: bool,
        toggle: Action,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selectable = !s.paths.is_empty();
        let on = selectable && on;
        let size_text = if s.needs_full_disk_access && !selectable {
            "Needs access".to_string()
        } else {
            format::size(s.bytes)
        };
        div()
            .id(SharedString::from(format!("clean-{}", s.id)))
            .px_2()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .rounded_md()
            .when(selectable, |d| {
                d.cursor_pointer().hover(|st| st.bg(theme.hover))
            })
            .child(Self::checkbox(on, selectable, theme))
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
                            .child(s.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme.text_muted)
                            .child(s.reason.clone()),
                    ),
            )
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .font_family(mono(cx))
                    .text_size(px(size::LABEL))
                    .text_color(theme.text_secondary)
                    .child(size_text),
            )
            .when(selectable, |d| {
                d.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.act(toggle.clone(), window, cx)
                }))
            })
    }

    pub(crate) fn render_smart_clean(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let st = &self.state;
        let page = self.page(
            "smart-clean",
            "Smart Clean",
            "Suggestions to free up space. Everything goes to the Trash and can be undone with ⌘Z.",
            theme,
        );

        // Penggunaan disk.
        let mut usage = Self::panel(theme, "Disk usage");
        match self.capacity {
            Some(VolumeCapacity {
                total: Some(total),
                available,
                available_for_important_usage,
            }) => {
                let avail = available_for_important_usage.or(available).unwrap_or(0);
                let used = total.saturating_sub(avail);
                usage = usage
                    .child(format!(
                        "{} used, {} available of {}, counting purgeable space",
                        format::size(used),
                        format::size(avail),
                        format::size(total)
                    ))
                    .child(Self::bar(
                        used as f32 / total.max(1) as f32,
                        theme.cool,
                        theme,
                    ));
            }
            _ if st.usage_loading => {
                usage = usage.child(div().text_color(theme.text_muted).child("Measuring…"))
            }
            _ => {
                usage = usage.child(
                    div()
                        .text_color(theme.text_muted)
                        .child("Disk information is not available"),
                )
            }
        }
        if st.usage_loading {
            usage = usage.child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child("Measuring the largest folders in your home folder…"),
            );
        } else if let Some(max) = st.usage.first().map(|(_, b)| *b) {
            let rows: Vec<_> = st
                .usage
                .iter()
                .enumerate()
                .map(|(ix, (path, bytes))| {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let nav = path.clone();
                    div()
                        .id(("usage", ix))
                        .flex()
                        .items_center()
                        .gap_3()
                        .cursor_pointer()
                        .rounded_md()
                        .hover(|s| s.bg(theme.hover))
                        .child(
                            div()
                                .w(px(150.))
                                .flex_none()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(name),
                        )
                        .child(div().flex_1().child(Self::bar(
                            *bytes as f32 / max.max(1) as f32,
                            theme.cool,
                            theme,
                        )))
                        .child(
                            div()
                                .w(px(80.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .font_family(mono(cx))
                                .text_size(px(size::LABEL))
                                .text_color(theme.text_muted)
                                .child(format::size(*bytes)),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.act(Action::NavigateActive(nav.clone()), window, cx)
                        }))
                })
                .collect();
            usage = usage
                .child(div().pt_2().text_size(px(11.)).text_color(theme.text_muted).child("Largest folders in your home folder (protected locations are not counted)"))
                .children(rows);
        }

        // Banner Full Disk Access: hanya jika ada saran yang membutuhkannya.
        let needs_fda = st.full_disk_access == Some(false)
            && st
                .clean
                .iter()
                .any(|s| s.needs_full_disk_access && s.paths.is_empty());
        let banner = needs_fda.then(|| {
            div()
                .p_3()
                .flex()
                .items_center()
                .gap_3()
                .rounded_lg()
                .border_1()
                .border_color(theme.accent)
                .bg(theme.accent_soft)
                .child(
                    div().flex_1().text_size(px(12.)).child(
                        "Some locations (device backups, Mail attachments) are protected by macOS. \
                         To check them, allow Full Disk Access in System Settings. Everything else works without it.",
                    ),
                )
                .child(self.link_button("fda", "Open Settings", theme, Action::OpenFullDiskAccessSettings, cx))
        });

        let safe: Vec<_> = st
            .clean
            .iter()
            .filter(|s| s.category == CleanCategory::SafeToClear)
            .map(|s| {
                let on = st.clean_selected.contains(&s.id);
                self.suggestion_row(s, on, Action::ToggleSuggestion(s.id.clone()), theme, cx)
            })
            .collect();
        let yours: Vec<_> = st
            .clean
            .iter()
            .filter(|s| s.category == CleanCategory::YourCall)
            .map(|s| {
                let on = st.clean_selected.contains(&s.id);
                self.suggestion_row(s, on, Action::ToggleSuggestion(s.id.clone()), theme, cx)
            })
            .collect();
        let selected: Vec<&Suggestion> = st
            .clean
            .iter()
            .filter(|s| st.clean_selected.contains(&s.id) && !s.paths.is_empty())
            .collect();
        let selected_bytes: u64 = selected.iter().map(|s| s.bytes).sum();
        let empty_note = |d: Div, empty: bool, text: &'static str| {
            d.when(empty, |d| {
                d.child(div().text_color(theme.text_muted).child(text))
            })
        };

        let suggestions = if st.clean_loading && st.clean.is_empty() {
            div()
                .text_color(theme.text_muted)
                .child("Looking for things to clean…")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(empty_note(
                    Self::panel_with(theme, "Safe to clear", Some("Rebuilt automatically"))
                        .children(safe),
                    st.clean
                        .iter()
                        .all(|s| s.category != CleanCategory::SafeToClear),
                    "Nothing large enough to suggest.",
                ))
                .child(empty_note(
                    Self::panel_with(theme, "Your call", Some("May still be useful"))
                        .children(yours),
                    st.clean
                        .iter()
                        .all(|s| s.category != CleanCategory::YourCall),
                    "Nothing to review.",
                ))
                .into_any_element()
        };

        page.child(usage)
            .children(banner)
            .child(suggestions)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.primary_button(
                        "clean-go",
                        format!(
                            "Move {} to Trash ({})",
                            selected.len(),
                            format::size(selected_bytes)
                        ),
                        !selected.is_empty() && st.busy.is_none(),
                        theme,
                        Action::CleanSelected,
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme.text_muted)
                            .child("Space is freed when you empty the Trash. ⌘Z puts items back."),
                    ),
            )
            .into_any_element()
    }

    // ---- About This Mac ---------------------------------------------------------------------

    pub(crate) fn render_about(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page(
            "about-mac",
            "About This Mac",
            "Read from macOS. Values that macOS does not report are shown as “Not available”.",
            theme,
        );
        let Some(a) = &self.about else {
            return page
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child("Reading system information…"),
                )
                .into_any_element();
        };
        let na = || "Not available".to_string();
        let mono = crate::theme::mono(cx);
        let row = |k: &'static str, v: String| {
            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .w(px(130.))
                        .flex_none()
                        .text_color(theme.text_muted)
                        .child(k),
                )
                .child(div().flex_1().min_w_0().font_family(mono).child(v))
        };
        let status = |k: &'static str, v: Option<bool>, off_is_bad: bool| {
            let (text, color) = match v {
                Some(true) => ("On", theme.ok),
                Some(false) if off_is_bad => ("Off", theme.danger),
                Some(false) => ("Off", theme.text_muted),
                None => ("Not available", theme.text_muted),
            };
            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .w(px(130.))
                        .flex_none()
                        .text_color(theme.text_muted)
                        .child(k),
                )
                .child(div().text_color(color).child(text))
        };

        let mac = Self::panel(theme, "This Mac")
            .child(row("Model", a.summary.model.clone().unwrap_or_else(na)))
            .child(row("Chip", a.summary.chip.clone().unwrap_or_else(na)))
            .child(row(
                "macOS",
                a.summary.os_version.clone().unwrap_or_else(na),
            ));

        let mut memory = Self::panel(theme, "Memory");
        match (a.memory.total, a.memory.used) {
            (Some(total), used) => {
                memory = memory.child(row("Installed", format::size(total)));
                memory = match used {
                    Some(u) => memory
                        .child(row(
                            "In use",
                            format!("{} (apps, wired, compressed)", format::size(u)),
                        ))
                        .child(Self::bar(u as f32 / total.max(1) as f32, theme.cool, theme)),
                    None => memory.child(row("In use", na())),
                };
            }
            (None, _) => memory = memory.child(row("Installed", na())),
        }

        let mut storage = Self::panel_with(theme, "Storage", Some("Startup disk"));
        match a.storage {
            Some(v) => {
                storage = storage
                    .child(row("Capacity", v.total.map_or_else(na, format::size)))
                    .child(row(
                        "Available",
                        v.available_for_important_usage
                            .or(v.available)
                            .map_or_else(na, |b| {
                                format!("{} (including purgeable)", format::size(b))
                            }),
                    ));
            }
            None => storage = storage.child(row("Capacity", na())),
        }

        let mut battery = Self::panel(theme, "Battery");
        match a.battery {
            Some(b) => {
                battery = battery
                    .child(row(
                        "Charge",
                        b.charge_percent.map_or_else(na, |p| format!("{p}%")),
                    ))
                    .child(row(
                        "Maximum capacity",
                        b.health_percent
                            .map_or_else(na, |p| format!("{p}% of original")),
                    ))
                    .child(row(
                        "Cycle count",
                        b.cycle_count.map_or_else(na, |c| c.to_string()),
                    ))
                    .child(row(
                        "Power",
                        match (b.on_power_adapter, b.charging) {
                            (Some(true), Some(true)) => "Power adapter, charging".into(),
                            (Some(true), _) => "Power adapter".into(),
                            (Some(false), _) => "Battery".into(),
                            _ => na(),
                        },
                    ));
            }
            None => {
                battery = battery.child(
                    div()
                        .text_color(theme.text_muted)
                        .child("No battery found (or not reported by macOS)"),
                )
            }
        }

        let mut displays = Self::panel(theme, "Displays");
        if a.displays.is_empty() {
            displays = displays.child(row("Displays", na()));
        }
        for d in &a.displays {
            displays = displays.child(row(
                "Display",
                format!(
                    "{}, {:.0} × {:.0} pt at {}x",
                    d.name, d.width, d.height, d.scale
                ),
            ));
        }

        let s = a.security;
        let security = Self::panel(theme, "Security")
            .child(status("System Integrity", s.sip, true))
            .child(status("FileVault", s.filevault, true))
            .child(status("Gatekeeper", s.gatekeeper, true))
            .child(status("Firewall", s.firewall, false));

        page.child(
            div()
                .flex()
                .gap_4()
                .items_start()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(mac)
                        .child(memory)
                        .child(storage),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(battery)
                        .child(displays)
                        .child(security),
                ),
        )
        .into_any_element()
    }
}
