//! iPhone & kamera: daftar media dan impor ke folder panel aktif.
//!
//! Pencari perangkat (`digidaw_finder_platform::DeviceBrowser`) dinyalakan saat halaman pertama kali
//! dibuka lalu tetap aktif. Impor berjalan sebagai antrean (maks. [`IN_FLIGHT`] unduhan
//! bersamaan); hasilnya satu langkah undo. File di perangkat tidak pernah dihapus.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use digidaw_finder_core::{
    Action, ImportOptions, ImportStep, MediaItem, MediaKind, NoticeKind, import_record,
    month_folder, plan_import,
};
use digidaw_finder_platform::{DeviceBrowser, DeviceEvent};
use futures::StreamExt;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, Task, div, prelude::*, px};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};

/// Unduhan yang berjalan bersamaan.
const IN_FLIGHT: usize = 4;

pub(crate) struct CamInfo {
    pub id: u64,
    pub name: String,
    pub items: Option<Vec<MediaItem>>,
    pub error: Option<String>,
}

pub(crate) struct ImportJob {
    device: u64,
    device_name: String,
    queue: VecDeque<ImportStep>,
    in_flight: HashSet<usize>,
    total: usize,
    total_bytes: u64,
    done: usize,
    done_bytes: u64,
    skipped: usize,
    imported: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
    errors: Vec<String>,
    cancelled: bool,
    /// Ukuran per indeks untuk menghitung progres byte.
    sizes: std::collections::HashMap<usize, (u64, String)>,
}

pub(crate) struct DevicesUi {
    browser: Option<DeviceBrowser>,
    pub error: Option<String>,
    pub cams: Vec<CamInfo>,
    pub by_month: bool,
    pub skip_existing: bool,
    pub job: Option<ImportJob>,
    _events: Option<Task<()>>,
}

impl Default for DevicesUi {
    fn default() -> Self {
        Self {
            browser: None,
            error: None,
            cams: Vec::new(),
            by_month: true,
            skip_existing: true,
            job: None,
            _events: None,
        }
    }
}

fn counts(items: &[MediaItem]) -> (usize, usize, u64) {
    let photos = items.iter().filter(|i| i.kind == MediaKind::Photo).count();
    let videos = items.iter().filter(|i| i.kind == MediaKind::Video).count();
    let bytes = items.iter().map(|i| i.size).sum();
    (photos, videos, bytes)
}

impl MainView {
    /// Nyalakan pencari perangkat (sekali).
    pub(crate) fn watch_devices_effect(&mut self, cx: &mut Context<Self>) {
        if self.devices.browser.is_some() {
            return;
        }
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<DeviceEvent>();
        match DeviceBrowser::start(move |e| {
            let _ = tx.unbounded_send(e);
        }) {
            Ok(b) => {
                self.devices.browser = Some(b);
                self.devices.error = None;
            }
            Err(e) => {
                self.devices.error = Some(e.to_string());
                return;
            }
        }
        self.devices._events = Some(cx.spawn(async move |this, cx| {
            while let Some(e) = rx.next().await {
                if this
                    .update(cx, |this, cx| this.on_device_event(e, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn on_device_event(&mut self, e: DeviceEvent, cx: &mut Context<Self>) {
        let d = &mut self.devices;
        match e {
            DeviceEvent::Added { id, name } => d.cams.push(CamInfo {
                id,
                name,
                items: None,
                error: None,
            }),
            DeviceEvent::Removed { id } => {
                d.cams.retain(|c| c.id != id);
                // Impor dari perangkat yang dicabut: unduhan yang tertunda tidak akan selesai.
                if let Some(job) = &mut d.job
                    && job.device == id
                {
                    let lost = job.queue.len() + job.in_flight.len();
                    job.queue.clear();
                    job.in_flight.clear();
                    if lost > 0 {
                        job.errors.push(format!(
                            "{lost} items were not imported: the device was disconnected"
                        ));
                    }
                    self.finish_import_if_done(cx);
                }
            }
            DeviceEvent::SessionFailed { id, message } => {
                if let Some(c) = d.cams.iter_mut().find(|c| c.id == id) {
                    c.error = Some(message);
                }
            }
            DeviceEvent::CatalogReady { id, items } => {
                if let Some(c) = d.cams.iter_mut().find(|c| c.id == id) {
                    c.items = Some(items);
                    c.error = None;
                }
            }
            DeviceEvent::Downloaded { id, index, result } => {
                if let Some(job) = &mut d.job
                    && job.device == id
                    && job.in_flight.remove(&index)
                {
                    let (bytes, name) = job.sizes.get(&index).cloned().unwrap_or_default();
                    job.done += 1;
                    job.done_bytes += bytes;
                    match result {
                        Ok(path) => job.imported.push(path),
                        Err(msg) => job.errors.push(format!("{name}: {msg}")),
                    }
                    self.pump_import();
                    self.finish_import_if_done(cx);
                }
            }
        }
        cx.notify();
    }

    /// Mulai impor semua media perangkat `id` ke folder panel aktif.
    fn start_import(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.devices.job.is_some() {
            return;
        }
        if let Some(busy) = &self.state.busy {
            let text = format!("Please wait: {busy}");
            self.dispatch(
                Action::Notify {
                    kind: NoticeKind::Info,
                    text,
                },
                cx,
            );
            return;
        }
        let Some(cam) = self.devices.cams.iter().find(|c| c.id == id) else {
            return;
        };
        let Some(items) = cam.items.clone() else {
            return;
        };
        let device_name = cam.name.clone();
        let dest = self.state.active_pane().dir().to_path_buf();
        let opts = ImportOptions {
            dest: dest.clone(),
            by_month: self.devices.by_month,
            skip_existing: self.devices.skip_existing,
        };
        let exists = |p: &Path| std::fs::metadata(p).ok().map(|m| m.len());
        let plan = plan_import(&items, &opts, &exists);
        let skipped = plan.iter().filter(|s| s.skip.is_some()).count();
        let todo: VecDeque<ImportStep> = plan.into_iter().filter(|s| s.skip.is_none()).collect();

        // Buat folder tujuan (catat yang baru dibuat untuk undo).
        let mut created_dirs = Vec::new();
        let mut errors = Vec::new();
        let dirs: Vec<PathBuf> = todo
            .iter()
            .map(|s| s.dir.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        for dir in dirs {
            if dir.is_dir() {
                continue;
            }
            match std::fs::create_dir_all(&dir) {
                Ok(()) => created_dirs.push(dir),
                Err(e) => errors.push(format!("{}: {e}", dir.display())),
            }
        }
        let todo: VecDeque<ImportStep> = todo.into_iter().filter(|s| s.dir.is_dir()).collect();
        let total_bytes = todo.iter().map(|s| s.size).sum();
        let sizes = todo
            .iter()
            .map(|s| (s.index, (s.size, s.file_name.clone())))
            .collect();
        let label = format!("Importing {} items from {device_name}…", todo.len());
        self.devices.job = Some(ImportJob {
            device: id,
            device_name,
            total: todo.len(),
            queue: todo,
            in_flight: HashSet::new(),
            total_bytes,
            done: 0,
            done_bytes: 0,
            skipped,
            imported: Vec::new(),
            created_dirs,
            errors,
            cancelled: false,
            sizes,
        });
        self.dispatch(Action::BeginImport { label }, cx);
        self.pump_import();
        self.finish_import_if_done(cx);
    }

    /// Isi slot unduhan yang kosong.
    fn pump_import(&mut self) {
        let d = &mut self.devices;
        let (Some(job), Some(browser)) = (&mut d.job, &d.browser) else {
            return;
        };
        while job.in_flight.len() < IN_FLIGHT {
            let Some(step) = job.queue.pop_front() else {
                break;
            };
            match browser.download(job.device, step.index, &step.dir, &step.file_name) {
                Ok(()) => {
                    job.in_flight.insert(step.index);
                }
                Err(e) => {
                    job.done += 1;
                    job.errors.push(format!("{}: {e}", step.file_name));
                }
            }
        }
    }

    fn finish_import_if_done(&mut self, cx: &mut Context<Self>) {
        let done = self
            .devices
            .job
            .as_ref()
            .is_some_and(|j| j.queue.is_empty() && j.in_flight.is_empty());
        if !done {
            return;
        }
        let Some(job) = self.devices.job.take() else {
            return;
        };
        let mut errors = job.errors;
        if job.cancelled {
            errors.insert(0, "Import stopped; files already copied were kept".into());
        }
        let imported = job.imported.len();
        // Folder yang dibuat tapi tetap kosong dibuang dari catatan (undo tidak perlu menyentuhnya).
        let created: Vec<PathBuf> = job
            .created_dirs
            .into_iter()
            .filter(|d| job.imported.iter().any(|p| p.parent() == Some(d.as_path())))
            .collect();
        let record = import_record(created, job.imported, &job.device_name);
        self.dispatch(
            Action::ImportFinished {
                record,
                imported,
                skipped: job.skipped,
                errors,
            },
            cx,
        );
    }

    fn cancel_import(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &mut self.devices.job {
            job.queue.clear();
            job.cancelled = true;
        }
        self.finish_import_if_done(cx);
        cx.notify();
    }

    // ---- Render ---------------------------------------------------------------------------

    fn toggle_row(
        &self,
        id: &'static str,
        on: bool,
        label: String,
        theme: &Theme,
        cx: &mut Context<Self>,
        f: fn(&mut MainView),
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .child(Self::checkbox(on, true, theme))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                f(this);
                cx.notify();
            }))
    }

    pub(crate) fn render_devices(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono = mono(cx);
        let page = self.page(
            "devices",
            "iPhone & Cameras",
            "Copy photos and videos into the folder open in the browser. Nothing on the device is changed or deleted. ⌘Z moves an import to the Trash.",
            theme,
        );
        let muted = |t: String| {
            div()
                .text_size(px(size::LABEL))
                .text_color(theme.text_muted)
                .child(t)
        };
        if let Some(err) = &self.devices.error {
            return page
                .child(
                    div()
                        .text_color(theme.danger)
                        .child(format!("Could not look for devices: {err}")),
                )
                .into_any_element();
        }
        if self.devices.cams.is_empty() {
            return page
                .child(
                    div()
                        .py_12()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .rounded(px(metric::RADIUS_PANEL))
                        .border_1()
                        .border_color(theme.border)
                        .child(icon(Icon::Phone, 26., theme.border_strong))
                        .child("No iPhone or camera connected")
                        .child(muted(
                            "Connect it with a cable and unlock it. If the iPhone asks, tap Trust."
                                .into(),
                        )),
                )
                .into_any_element();
        }

        let dest = self.state.active_pane().dir().to_path_buf();
        let mut page = page;
        for cam in &self.devices.cams {
            let mut panel = Self::panel_with(theme, cam.name.clone(), None::<String>);
            if let Some(err) = &cam.error {
                panel = panel
                    .child(div().text_color(theme.danger).child(err.clone()))
                    .child(muted(
                        "Unlock the iPhone and tap Trust, then disconnect and reconnect it.".into(),
                    ));
                page = page.child(panel);
                continue;
            }
            let Some(items) = &cam.items else {
                panel = panel.child(muted(
                    "Reading the photo library… keep the device unlocked.".into(),
                ));
                page = page.child(panel);
                continue;
            };
            let (photos, videos, bytes) = counts(items);
            let dates: Vec<_> = items.iter().filter_map(|i| i.created).collect();
            let range = match (dates.iter().min(), dates.iter().max()) {
                (Some(a), Some(b)) if month_folder(*a) == month_folder(*b) => month_folder(*a),
                (Some(a), Some(b)) => format!("{} to {}", month_folder(*a), month_folder(*b)),
                _ => "No dates".into(),
            };
            let figure = |value: String, label: &'static str| {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_family(mono)
                            .text_size(px(size::TITLE + 2.))
                            .child(value),
                    )
                    .child(muted(label.into()))
            };
            panel = panel.child(
                div()
                    .flex()
                    .gap_4()
                    .pb_2()
                    .child(figure(photos.to_string(), "Photos"))
                    .child(figure(videos.to_string(), "Videos"))
                    .child(figure(format::size(bytes), "In total"))
                    .child(figure(range, "Taken")),
            );

            let id = cam.id;
            match self.devices.job.as_ref().filter(|j| j.device == id) {
                Some(job) => {
                    let frac = if job.total_bytes > 0 {
                        job.done_bytes as f32 / job.total_bytes as f32
                    } else if job.total > 0 {
                        job.done as f32 / job.total as f32
                    } else {
                        1.
                    };
                    panel = panel.child(Self::bar(frac, theme.cool, theme)).child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .font_family(mono)
                                    .text_size(px(size::LABEL))
                                    .child(format!(
                                        "{} of {} items, {} of {}",
                                        job.done,
                                        job.total,
                                        format::size(job.done_bytes),
                                        format::size(job.total_bytes)
                                    )),
                            )
                            .child(
                                div()
                                    .id("import-cancel")
                                    .px_3()
                                    .h(px(metric::CONTROL))
                                    .flex()
                                    .items_center()
                                    .rounded(px(metric::RADIUS_CONTROL))
                                    .border_1()
                                    .border_color(theme.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme.hover))
                                    .child(if job.cancelled { "Stopping…" } else { "Stop" })
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.cancel_import(cx)
                                    })),
                            ),
                    );
                }
                None => {
                    let example = if self.devices.by_month {
                        "Group into monthly folders, like 2024-02".to_string()
                    } else {
                        "Group into monthly folders".to_string()
                    };
                    let busy = self.state.busy.is_some() || self.devices.job.is_some();
                    panel = panel
                        .child(
                            div()
                                .pt_2()
                                .border_t_1()
                                .border_color(theme.border)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(muted("Copy to".into()))
                                        .child(icon(Icon::Folder, 13., theme.text_muted))
                                        .child(
                                            div()
                                                .font_family(mono)
                                                .text_size(px(size::LABEL))
                                                .child(dest.display().to_string()),
                                        ),
                                )
                                .child(muted(
                                    "To copy somewhere else, open that folder in the browser first."
                                        .into(),
                                ))
                                .child(self.toggle_row(
                                    "import-by-month",
                                    self.devices.by_month,
                                    example,
                                    theme,
                                    cx,
                                    |this| this.devices.by_month = !this.devices.by_month,
                                ))
                                .child(self.toggle_row(
                                    "import-skip",
                                    self.devices.skip_existing,
                                    "Skip files already imported (same name and size)".into(),
                                    theme,
                                    cx,
                                    |this| this.devices.skip_existing = !this.devices.skip_existing,
                                )),
                        )
                        .child(
                            div().pt_2().child(
                                div()
                                    .id(("import-go", id as usize))
                                    .px_4()
                                    .h(px(metric::CONTROL + 4.))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .rounded(px(metric::RADIUS_CONTROL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .border_1()
                                    .when(!busy && !items.is_empty(), |d| {
                                        d.bg(theme.accent)
                                            .border_color(theme.accent)
                                            .text_color(theme.selection_text)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                                this.start_import(id, cx)
                                            }))
                                    })
                                    .when(busy || items.is_empty(), |d| {
                                        d.border_color(theme.border).text_color(theme.text_muted)
                                    })
                                    .child(format!(
                                        "Import {} items to {}",
                                        items.len(),
                                        dest.file_name()
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| "/".into())
                                    )),
                            ),
                        );
                }
            }
            page = page.child(panel);
        }
        page.into_any_element()
    }
}
