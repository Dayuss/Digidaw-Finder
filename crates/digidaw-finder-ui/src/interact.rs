//! Interaksi gaya Finder (ADR 0013): target drop + spring-loaded, drag internal, rubber-band,
//! typeahead, lebar kolom, rename di tempat, dan animasi ringan. Logika murni ada di core.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use digidaw_finder_core::{
    Action, ColumnKind, Modal, View, ViewMode, band_rows, band_tiles, drop_mode, same_volume,
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Div, DragMoveEvent, ElementId,
    ExternalPaths, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, PathPromptOptions,
    Pixels, Point, Render, ScrollDelta, ScrollWheelEvent, Stateful, Task, TouchPhase, Window, div,
    ease_out_quint, point, prelude::*, px,
};

use crate::main_view::MainView;
use crate::theme::{Theme, metric, size};
use crate::views::{TILE_H, TILE_W};

const FADE: Duration = Duration::from_millis(150);
const SPRING_DELAY: Duration = Duration::from_millis(700);
/// Padding isi grid Icons (`px_2`, `pt_2`).
const GRID_PAD: f32 = 8.;

/// Drag antar panel di platform tanpa drag native. Path-nya ada di `MainView::pending_drag`.
pub(crate) struct InternalDrag;

struct DragPreview(usize);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let n = self.0;
        div()
            .px_2()
            .py_1()
            .rounded(px(metric::RADIUS_CONTROL))
            .bg(theme.surface)
            .border_1()
            .border_color(theme.accent)
            .text_color(theme.text)
            .text_size(px(size::LABEL))
            .child(if n == 1 {
                "1 item".to_string()
            } else {
                format!("{n} items")
            })
    }
}

#[derive(Default)]
pub(crate) struct Interaction {
    band: Option<Band>,
    spring: Option<((usize, PathBuf), Task<()>)>,
    pub(crate) typeahead: digidaw_finder_core::TypeAhead,
    swipe: digidaw_finder_core::Swipe,
    /// (kolom, x awal, lebar awal).
    resizing: Option<(ColumnKind, f32, u32)>,
}

impl Interaction {
    /// Sedang menggambar kotak seleksi: jangan mulai drag file.
    pub(crate) fn is_busy(&self) -> bool {
        self.band.is_some()
    }
}

struct Band {
    pane: usize,
    /// Koordinat isi daftar (ikut scroll).
    from: (f32, f32),
    to: (f32, f32),
    keep: Vec<PathBuf>,
}

impl MainView {
    // ---- Drag & drop ----------------------------------------------------------------------

    /// Pasang drag internal pada item bila platform tidak punya drag native.
    pub(crate) fn drag_source(&self, el: Stateful<Div>, pane: usize, ix: usize) -> Stateful<Div> {
        if digidaw_finder_platform::SUPPORTS_DRAG_OUT {
            return el;
        }
        let p = &self.state.panes[pane];
        let count = if p.is_selected(ix) {
            p.selection_len()
        } else {
            1
        };
        el.on_drag(InternalDrag, move |_, _, _, cx| {
            cx.new(|_| DragPreview(count))
        })
    }

    pub(crate) fn drop_files(
        &mut self,
        paths: Vec<PathBuf>,
        dest: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.interaction.spring = None;
        let Some(first) = paths.first() else {
            return;
        };
        let (copy, moving) = digidaw_finder_platform::drag_keys();
        let mode = drop_mode(same_volume(first, &dest), copy, moving);
        self.act(Action::DropPaths { paths, dest, mode }, window, cx);
    }

    /// `el` menerima file yang dijatuhkan ke folder `dest`. `spring`: panel yang membuka folder
    /// itu bila drag ditahan di atasnya.
    pub(crate) fn drop_target(
        &self,
        el: Stateful<Div>,
        dest: PathBuf,
        spring: Option<usize>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (bg, border) = (theme.accent_soft, theme.accent);
        let external = dest.clone();
        let internal = dest.clone();
        let el = el
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(bg).border_color(border))
            .drag_over::<InternalDrag>(move |s, _, _, _| s.bg(bg).border_color(border))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.drop_files(paths.paths().to_vec(), external.clone(), window, cx);
            }))
            .on_drop(cx.listener(move |this, _: &InternalDrag, window, cx| {
                if let Some(drag) = this.pending_drag.take() {
                    this.drop_files(drag.paths, internal.clone(), window, cx);
                }
            }));
        let Some(pane) = spring else {
            return el;
        };
        let external = dest.clone();
        el.on_drag_move(
            cx.listener(move |this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                let over = ev.bounds.contains(&ev.event.position);
                this.spring_hover(pane, &external, over, cx);
            }),
        )
        .on_drag_move(
            cx.listener(move |this, ev: &DragMoveEvent<InternalDrag>, _, cx| {
                let over = ev.bounds.contains(&ev.event.position);
                this.spring_hover(pane, &dest, over, cx);
            }),
        )
    }

    fn spring_hover(&mut self, pane: usize, dest: &Path, over: bool, cx: &mut Context<Self>) {
        // Per panel: dua panel bisa menampilkan folder yang sama.
        let armed = self
            .interaction
            .spring
            .as_ref()
            .is_some_and(|((p, d), _)| *p == pane && d == dest);
        match (over, armed) {
            (false, true) => self.interaction.spring = None,
            (true, false) => {
                let key = (pane, dest.to_path_buf());
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SPRING_DELAY).await;
                    let _ = this.update(cx, |this, cx| {
                        let Some(((pane, path), _)) = this.interaction.spring.take() else {
                            return;
                        };
                        // Drag sudah dilepas atau keluar jendela: jangan berpindah folder.
                        if cx.has_active_drag() {
                            this.dispatch(Action::Navigate { pane, path }, cx);
                        }
                    });
                });
                self.interaction.spring = Some((key, task));
            }
            _ => {}
        }
    }

    // ---- Rubber-band ----------------------------------------------------------------------

    /// Posisi jendela → koordinat isi daftar panel.
    fn content_point(&self, pane: usize, at: Point<Pixels>) -> (f32, f32) {
        let state = self.scroll[pane].0.borrow();
        let bounds = state.base_handle.bounds();
        let offset = state.base_handle.offset();
        let pad = self.grid_pad(pane);
        (
            f32::from(at.x - bounds.origin.x - offset.x) - pad,
            f32::from(at.y - bounds.origin.y - offset.y) - pad,
        )
    }

    fn grid_pad(&self, pane: usize) -> f32 {
        match self.state.panes[pane].mode() {
            ViewMode::Icons => GRID_PAD,
            _ => 0.,
        }
    }

    pub(crate) fn begin_band(&mut self, pane: usize, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(p) = self.state.panes.get(pane) else {
            return;
        };
        let banded = matches!(p.mode(), ViewMode::Icons | ViewMode::List);
        if !banded || self.pending_drag.is_some() || self.interaction.band.is_some() {
            return;
        }
        let keep = if ev.modifiers.secondary() || ev.modifiers.shift {
            p.selected_paths()
        } else {
            Vec::new()
        };
        let from = self.content_point(pane, ev.position);
        self.interaction.band = Some(Band {
            pane,
            from,
            to: from,
            keep: keep.clone(),
        });
        let indices = Vec::new();
        self.dispatch(
            Action::SelectBand {
                pane,
                indices,
                keep,
            },
            cx,
        );
    }

    pub(crate) fn band_overlay(&self, theme: &Theme) -> Option<AnyElement> {
        let band = self.interaction.band.as_ref()?;
        let state = self.scroll[band.pane].0.borrow();
        let bounds = state.base_handle.bounds();
        let offset = state.base_handle.offset();
        let pad = self.grid_pad(band.pane);
        let origin = point(
            bounds.origin.x + offset.x + px(pad),
            bounds.origin.y + offset.y + px(pad),
        );
        let clamp = |v: Pixels, lo: Pixels, hi: Pixels| v.max(lo).min(hi);
        let x = |v: f32| clamp(origin.x + px(v), bounds.left(), bounds.right());
        let y = |v: f32| clamp(origin.y + px(v), bounds.top(), bounds.bottom());
        let (x0, x1) = (x(band.from.0.min(band.to.0)), x(band.from.0.max(band.to.0)));
        let (y0, y1) = (y(band.from.1.min(band.to.1)), y(band.from.1.max(band.to.1)));
        Some(
            div()
                .absolute()
                .left(x0)
                .top(y0)
                .w(x1 - x0)
                .h(y1 - y0)
                .bg(theme.accent_soft.opacity(0.5))
                .border_1()
                .border_color(theme.accent)
                .into_any_element(),
        )
    }

    // ---- Kolom List -----------------------------------------------------------------------

    pub(crate) fn begin_resize(&mut self, column: ColumnKind, width: u32, x: Pixels) {
        self.interaction.resizing = Some((column, f32::from(x), width));
    }

    // shortcut: kotak seleksi tidak menggulir otomatis di tepi daftar; tambah timer scroll bila
    // memilih melewati satu layar sering dibutuhkan.
    pub(crate) fn pointer_moved(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.pressed_button != Some(MouseButton::Left) {
            self.pointer_released(cx);
        }
        if let Some((column, start, width)) = self.interaction.resizing {
            // Pegangan di tepi kiri kolom: geser ke kiri melebarkan.
            let w = width as f32 + start - f32::from(ev.position.x);
            let width = w.max(0.) as u32;
            self.dispatch(Action::ResizeColumn { column, width }, cx);
            return;
        }
        if let Some(pane) = self.interaction.band.as_ref().map(|b| b.pane) {
            let to = self.content_point(pane, ev.position);
            let cols = self.widths.cols(pane);
            let count = self.state.panes[pane].nodes().len();
            let icons = self.state.panes[pane].mode() == ViewMode::Icons;
            let Some(band) = &mut self.interaction.band else {
                return;
            };
            band.to = to;
            let indices = if icons {
                band_tiles(band.from, to, (TILE_W, TILE_H), cols, count)
            } else {
                band_rows(band.from.1, to.1, metric::ROW, count).collect()
            };
            let keep = band.keep.clone();
            self.dispatch(
                Action::SelectBand {
                    pane,
                    indices,
                    keep,
                },
                cx,
            );
            return;
        }
        self.maybe_start_drag(ev, window);
    }

    pub(crate) fn pointer_released(&mut self, cx: &mut Context<Self>) {
        self.pending_drag = None;
        self.interaction.spring = None;
        if self.interaction.band.take().is_some() {
            cx.notify();
        }
        if self.interaction.resizing.take().is_some() {
            self.dispatch(Action::SaveColumns, cx);
        }
    }

    // ---- Gestur kembali/maju --------------------------------------------------------------

    /// Geser dua jari ke kanan = Back, ke kiri = Forward (seperti Finder/Safari).
    pub(crate) fn swipe_history(
        &mut self,
        pane: usize,
        ev: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev.touch_phase {
            TouchPhase::Started => self.interaction.swipe.start(),
            TouchPhase::Ended => self.interaction.swipe.end(),
            TouchPhase::Moved => {}
        }
        // Roda mouse biasa (delta per baris) bukan gestur.
        let ScrollDelta::Pixels(delta) = ev.delta else {
            return;
        };
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if let Some(back) = self.interaction.swipe.push(dx, dy) {
            self.act(Action::FocusPane(pane), window, cx);
            let action = if back {
                Action::GoBack
            } else {
                Action::GoForward
            };
            self.act(action, window, cx);
        }
    }

    // ---- Open With ------------------------------------------------------------------------

    pub(crate) fn choose_app(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(apps))) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(app) = apps.first() {
                        this.open_with(Some(app), &file, cx);
                    }
                });
            }
        })
        .detach();
    }

    // ---- Typeahead ------------------------------------------------------------------------

    pub(crate) fn type_ahead(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &ev.keystroke;
        let m = key.modifiers;
        if m.platform || m.control || m.alt || m.function {
            return;
        }
        if self.state.view != View::Browser || self.state.modal.is_some() {
            return;
        }
        let Some(text) = key.key_char.as_deref() else {
            return;
        };
        let now = Instant::now();
        // Spasi sendirian tetap Peek.
        let lone_space = text == " " && !self.interaction.typeahead.is_active(now);
        if lone_space || text.chars().any(char::is_control) {
            return;
        }
        let prefix = self.interaction.typeahead.push(text, now);
        cx.stop_propagation();
        self.act(Action::TypeSelect(prefix), window, cx);
    }

    // ---- Animasi --------------------------------------------------------------------------

    /// Muncul halus sekali tiap `id` baru; mati bila sistem meminta "Reduce motion".
    pub(crate) fn fade_in(&self, id: impl Into<ElementId>, el: impl IntoElement) -> AnyElement {
        let wrap = div().flex().flex_col().child(el);
        // Pembungkus harus mewarisi ruang yang tersedia.
        let wrap = wrap.flex_1().min_h_0().min_w_0();
        if self.reduce_motion {
            return wrap.into_any_element();
        }
        let animation = Animation::new(FADE).with_easing(ease_out_quint());
        wrap.with_animation(id, animation, |el, t| el.opacity(t))
            .into_any_element()
    }

    // ---- Rename di tempat -----------------------------------------------------------------

    /// Item yang namanya sedang disunting langsung di daftar (List & Icons).
    pub(crate) fn inline_rename(&self) -> Option<&Path> {
        let Some(Modal::Rename { path, .. }) = &self.state.modal else {
            return None;
        };
        if self.state.view != View::Browser {
            return None;
        }
        let pane = self.state.active_pane();
        let inline = matches!(pane.mode(), ViewMode::Icons | ViewMode::List);
        (inline && pane.nodes().iter().any(|n| &n.path == path)).then_some(path)
    }

    pub(crate) fn rename_field(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("inline-rename")
            .key_context("Modal")
            .w_full()
            .min_w_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx: &mut App| {
                cx.stop_propagation()
            })
            .on_click(|_, _, cx| cx.stop_propagation())
            // Seperti Finder: klik di tempat lain menyimpan nama.
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.commit_modal(window, cx)))
            .children(self.input.clone())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use digidaw_finder_core::{Action, Config, DirTrash, Modal, ViewMode};
    use digidaw_finder_index::Scanner;
    use gpui::{
        Entity, Modifiers, MouseButton, NavigationDirection, ScrollDelta, ScrollWheelEvent,
        TestAppContext, TouchPhase, VisualTestContext, point, px,
    };

    use crate::main_view::{MainView, Services};
    use crate::theme::metric;

    fn selected(view: &Entity<MainView>, cx: &mut VisualTestContext) -> Vec<String> {
        view.read_with(cx, |v, _| {
            v.state
                .active_pane()
                .selected_paths()
                .iter()
                .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .collect()
        })
    }

    /// Ketik, seret kotak, dan rename di tempat lewat event GPUI sungguhan.
    #[gpui::test]
    fn typeahead_band_and_inline_rename(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("files");
        std::fs::create_dir(&dir).unwrap();
        for name in ["apple.txt", "banana.txt", "cherry.txt"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let mut config = Config::with_home(tmp.path());
        config.panes = vec![dir.clone(), dir.clone()];
        let services = Services {
            scanner: Scanner::new().unwrap(),
            previews: Scanner::new().unwrap(),
            trash: Arc::new(DirTrash::new(tmp.path().join("trash")).unwrap()),
            config_path: None,
        };
        cx.update(|cx| {
            crate::bind_keys(cx, &[]);
        });
        let (view, cx) =
            cx.add_window_view(|window, cx| MainView::new(config, None, services, window, cx));
        view.update_in(cx, |v, window, cx| {
            v.act(Action::NavigateActive(dir.clone()), window, cx);
            v.act(Action::SetViewMode(ViewMode::List), window, cx);
        });
        for _ in 0..200 {
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.state.active_pane().nodes().len()) == 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cx.run_until_parked();

        // Typeahead.
        cx.simulate_keystrokes("b");
        assert_eq!(selected(&view, cx), ["banana.txt"]);

        // Rubber-band: dari ruang kosong di bawah baris terakhir ke baris kedua.
        let bounds = view.read_with(cx, |v, _| v.scroll[0].0.borrow().base_handle.bounds());
        let at = |row: f32| {
            point(
                bounds.origin.x + px(60.),
                bounds.origin.y + px(row * metric::ROW + 5.),
            )
        };
        cx.simulate_mouse_down(at(5.), MouseButton::Left, Modifiers::default());
        assert!(
            selected(&view, cx).is_empty(),
            "klik kosong melepas seleksi"
        );
        cx.simulate_mouse_move(at(1.), MouseButton::Left, Modifiers::default());
        assert_eq!(selected(&view, cx), ["banana.txt", "cherry.txt"]);
        cx.simulate_mouse_up(at(1.), MouseButton::Left, Modifiers::default());

        // Rename di tempat: Enter di macOS, F2 di mana saja.
        cx.simulate_keystrokes("a");
        std::thread::sleep(std::time::Duration::from_millis(5));
        let key = if digidaw_finder_platform::RENAME_ON_ENTER {
            "enter"
        } else {
            "f2"
        };
        // Typeahead masih "ba…": pilih ulang lewat klik agar targetnya pasti.
        cx.simulate_click(at(0.), Modifiers::default());
        cx.simulate_keystrokes(key);
        view.read_with(cx, |v, _| {
            assert!(matches!(v.state.modal, Some(Modal::Rename { .. })));
            assert!(v.inline_rename().is_some(), "tanpa dialog");
        });
        cx.simulate_keystrokes("z space y enter");
        for _ in 0..200 {
            cx.run_until_parked();
            if dir.join("z y.txt").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(dir.join("z y.txt").exists(), "nama baru tersimpan");

        // Get Info.
        cx.simulate_keystrokes("secondary-i");
        for _ in 0..200 {
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.state.modal.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        view.read_with(cx, |v, _| {
            assert!(matches!(v.state.modal, Some(Modal::Info(_))));
        });
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |v, _| assert!(v.state.modal.is_none()));
    }

    #[gpui::test]
    fn internal_drag_moves_and_springs(cx: &mut TestAppContext) {
        // Jalur drag internal hanya ada di platform tanpa drag native (Windows).
        if digidaw_finder_platform::SUPPORTS_DRAG_OUT {
            return;
        }
        cx.executor().allow_parking();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("files");
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let mut config = Config::with_home(tmp.path());
        config.panes = vec![dir.clone(), dir.clone()];
        let services = Services {
            scanner: Scanner::new().unwrap(),
            previews: Scanner::new().unwrap(),
            trash: Arc::new(DirTrash::new(tmp.path().join("trash")).unwrap()),
            config_path: None,
        };
        cx.update(|cx| {
            crate::bind_keys(cx, &[]);
        });
        let (view, cx) =
            cx.add_window_view(|window, cx| MainView::new(config, None, services, window, cx));
        view.update_in(cx, |v, window, cx| {
            v.act(Action::NavigateActive(dir.clone()), window, cx);
            v.act(Action::SetViewMode(ViewMode::List), window, cx);
        });
        let wait = |cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            for _ in 0..200 {
                cx.run_until_parked();
                if done(cx) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        wait(cx, &|cx| {
            view.read_with(cx, |v, _| v.state.active_pane().nodes().len()) == 3
        });
        let bounds = view.read_with(cx, |v, _| v.scroll[0].0.borrow().base_handle.bounds());
        let at = |row: f32| {
            point(
                bounds.origin.x + px(60.),
                bounds.origin.y + px(row * metric::ROW + 12.),
            )
        };
        let none = Modifiers::default();
        // Baris 0 = folder, 1 = a.txt, 2 = b.txt. Seret a.txt ke folder.
        cx.simulate_mouse_down(at(1.), MouseButton::Left, none);
        cx.simulate_mouse_move(at(1.) + point(px(30.), px(0.)), MouseButton::Left, none);
        cx.simulate_mouse_move(at(0.), MouseButton::Left, none);
        cx.simulate_mouse_up(at(0.), MouseButton::Left, none);
        wait(cx, &|_| dir.join("folder/a.txt").exists());
        assert!(
            dir.join("folder/a.txt").exists(),
            "pindah dalam volume yang sama"
        );
        assert!(!dir.join("a.txt").exists());

        // Tahan b.txt di atas folder: folder terbuka.
        wait(cx, &|cx| {
            view.read_with(cx, |v, _| {
                v.state.busy.is_none() && v.state.active_pane().nodes().len() == 2
            })
        });
        cx.simulate_mouse_down(at(1.), MouseButton::Left, none);
        cx.simulate_mouse_move(at(1.) + point(px(30.), px(0.)), MouseButton::Left, none);
        cx.simulate_mouse_move(at(0.), MouseButton::Left, none);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(800));
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert_eq!(v.state.active_pane().dir(), dir.join("folder"))
        });
        cx.simulate_mouse_up(at(5.), MouseButton::Left, none);
    }

    /// Gestur trackpad dan tombol samping mouse mengubah history panel.
    #[gpui::test]
    fn swipe_and_side_buttons_go_back(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("files");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let mut config = Config::with_home(tmp.path());
        config.panes = vec![dir.clone(), dir.clone()];
        let services = Services {
            scanner: Scanner::new().unwrap(),
            previews: Scanner::new().unwrap(),
            trash: Arc::new(DirTrash::new(tmp.path().join("trash")).unwrap()),
            config_path: None,
        };
        let (view, cx) =
            cx.add_window_view(|window, cx| MainView::new(config, None, services, window, cx));
        view.update_in(cx, |v, window, cx| {
            v.act(Action::NavigateActive(dir.clone()), window, cx);
            v.act(Action::SetViewMode(ViewMode::List), window, cx);
        });
        // Tunggu daftar tergambar agar posisinya diketahui.
        for _ in 0..200 {
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.state.active_pane().nodes().len()) == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cx.run_until_parked();
        let bounds = view.read_with(cx, |v, _| v.scroll[0].0.borrow().base_handle.bounds());
        view.update_in(cx, |v, window, cx| {
            v.act(Action::NavigateActive(dir.join("sub")), window, cx);
        });
        cx.run_until_parked();
        let current = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, _| v.state.active_pane().dir().to_path_buf())
        };
        // Di folder kosong pun gestur harus jalan.
        let at = point(bounds.origin.x + px(60.), bounds.origin.y + px(40.));
        let swipe = |cx: &mut VisualTestContext, dx: f32| {
            for (touch_phase, x) in [(TouchPhase::Started, 0.), (TouchPhase::Moved, dx)] {
                cx.simulate_event(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(x), px(0.))),
                    modifiers: Modifiers::default(),
                    touch_phase,
                });
            }
        };
        // Hit-test GPUI mengikuti posisi pointer terakhir.
        cx.simulate_mouse_move(at, None, Modifiers::default());
        swipe(cx, 150.);
        assert_eq!(current(cx), dir, "geser ke kanan = back");
        swipe(cx, -150.);
        assert_eq!(current(cx), dir.join("sub"), "geser ke kiri = forward");
        cx.simulate_mouse_down(
            at,
            MouseButton::Navigate(NavigationDirection::Back),
            Modifiers::default(),
        );
        assert_eq!(current(cx), dir, "tombol samping mouse");
    }

    #[gpui::test]
    fn tabs_duplicate_new_file_and_open_with(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("files");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let mut config = Config::with_home(tmp.path());
        config.panes = vec![dir.clone(), dir.clone()];
        let services = Services {
            scanner: Scanner::new().unwrap(),
            previews: Scanner::new().unwrap(),
            trash: Arc::new(DirTrash::new(tmp.path().join("trash")).unwrap()),
            config_path: None,
        };
        cx.update(|cx| {
            crate::bind_keys(cx, &[]);
        });
        let (view, cx) =
            cx.add_window_view(|window, cx| MainView::new(config, None, services, window, cx));
        view.update_in(cx, |v, window, cx| {
            v.act(Action::NavigateActive(dir.clone()), window, cx);
            v.act(Action::SetViewMode(ViewMode::List), window, cx);
        });
        let wait = |cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            for _ in 0..300 {
                cx.run_until_parked();
                if done(cx) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("menunggu terlalu lama");
        };
        let idle = |cx: &mut VisualTestContext, rows: usize| {
            view.read_with(cx, |v, _| {
                v.state.busy.is_none() && v.state.active_pane().nodes().len() == rows
            })
        };
        wait(cx, &|cx| idle(cx, 1));

        cx.simulate_keystrokes("secondary-t");
        view.read_with(cx, |v, _| assert_eq!(v.state.tab_count(0), 2));
        wait(cx, &|cx| idle(cx, 1));
        cx.simulate_keystrokes("ctrl-tab");
        view.read_with(cx, |v, _| assert_eq!(v.state.active_tab(0), 0));
        cx.simulate_keystrokes("secondary-w");
        view.read_with(cx, |v, _| assert_eq!(v.state.tab_count(0), 1));
        wait(cx, &|cx| idle(cx, 1));

        cx.simulate_keystrokes("down secondary-d");
        wait(cx, &|cx| dir.join("a 2.txt").exists() && idle(cx, 2));

        view.update_in(cx, |v, window, cx| v.act(Action::BeginNewFile, window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("n enter");
        wait(cx, &|cx| dir.join("n.txt").exists() && idle(cx, 3));

        cx.simulate_keystrokes("home");
        view.update_in(cx, |v, window, cx| v.act(Action::OpenWith, window, cx));
        cx.run_until_parked();
        if digidaw_finder_platform::SUPPORTS_APP_LIST {
            view.read_with(cx, |v, _| {
                assert!(matches!(v.state.modal, Some(Modal::OpenWith { .. })));
            });
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |v, _| assert!(v.state.modal.is_none()));
        }
    }
}
