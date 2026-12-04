//! Digidaw Finder: file manager native untuk macOS.

use std::sync::Arc;

use digidaw_finder_core::Config;
use digidaw_finder_core::OpenTool;
use digidaw_finder_index::Scanner;
use digidaw_finder_platform::SystemTrash;
use digidaw_finder_ui::keymap::{
    CompareFolders, CopyFiles, CutFiles, EditMarkdown, GoBack, GoForward, GoUp, LayoutColumns2,
    LayoutColumns3, LayoutGrid4, LayoutRows2, LayoutSingle, MAX_TOOL_SHORTCUTS, MoveToOther,
    NewFolder, NewWorkspace, OpenTool1, OpenTool2, OpenTool3, OpenTool4, PasteFiles,
    PasteMoveFiles, PinToShelf, Quit, Redo, Rename, SaveLayout, Search, ShowAgents, ShowBookmarks,
    ShowDevCaches, ShowDevices, ShowInstalled, ToggleHidden, ToggleShelf, TrashSelected, Undo,
    ViewAsColumns, ViewAsGallery, ViewAsIcons, ViewAsList,
};
use digidaw_finder_ui::{MainView, Services};
use gpui::{
    App, AppContext, Application, Bounds, Menu, MenuItem, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};

fn menus(tools: &[OpenTool]) -> Vec<Menu> {
    let mut open_in: Vec<MenuItem> = tools
        .iter()
        .take(MAX_TOOL_SHORTCUTS)
        .enumerate()
        .map(|(ix, t)| {
            let label = format!("Open in {}", t.name);
            match ix {
                0 => MenuItem::action(label, OpenTool1),
                1 => MenuItem::action(label, OpenTool2),
                2 => MenuItem::action(label, OpenTool3),
                _ => MenuItem::action(label, OpenTool4),
            }
        })
        .collect();
    open_in.push(MenuItem::separator());
    open_in.push(MenuItem::action("Edit Markdown", EditMarkdown));
    vec![
        Menu {
            name: "Digidaw Finder".into(),
            items: vec![MenuItem::action("Quit Digidaw Finder", Quit)],
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New Folder", NewFolder),
                MenuItem::action("Rename…", Rename),
                MenuItem::action("Move to Other Pane", MoveToOther),
                MenuItem::action("Compare Folders", CompareFolders),
                MenuItem::separator(),
                MenuItem::action("Move to Trash", TrashSelected),
            ],
        },
        Menu {
            name: "Developer".into(),
            items: open_in
                .into_iter()
                .chain([
                    MenuItem::separator(),
                    MenuItem::action("Developer Caches", ShowDevCaches),
                    MenuItem::action("Installed Tools", ShowInstalled),
                    MenuItem::action("AI Agents", ShowAgents),
                    MenuItem::action("Bookmarks", ShowBookmarks),
                ])
                .collect(),
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::action("Undo", Undo),
                MenuItem::action("Redo", Redo),
                MenuItem::separator(),
                MenuItem::action("Cut", CutFiles),
                MenuItem::action("Copy", CopyFiles),
                MenuItem::action("Paste", PasteFiles),
                MenuItem::action("Move Item Here", PasteMoveFiles),
                MenuItem::separator(),
                MenuItem::action("Search…", Search),
            ],
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("as Icons", ViewAsIcons),
                MenuItem::action("as List", ViewAsList),
                MenuItem::action("as Columns", ViewAsColumns),
                MenuItem::action("as Gallery", ViewAsGallery),
                MenuItem::separator(),
                MenuItem::action("Single Pane", LayoutSingle),
                MenuItem::action("Two Panes Side by Side", LayoutColumns2),
                MenuItem::action("Two Panes Stacked", LayoutRows2),
                MenuItem::action("Three Panes", LayoutColumns3),
                MenuItem::action("Four Panes", LayoutGrid4),
                MenuItem::action("Save Layout…", SaveLayout),
                MenuItem::separator(),
                MenuItem::action("Toggle Hidden Files", ToggleHidden),
            ],
        },
        Menu {
            name: "Window".into(),
            items: vec![
                MenuItem::action("Show/Hide Drop Shelf", ToggleShelf),
                MenuItem::action("Pin Folder to Shelf", PinToShelf),
                MenuItem::separator(),
                MenuItem::action("New Workspace…", NewWorkspace),
                MenuItem::separator(),
                MenuItem::action("iPhone & Cameras", ShowDevices),
            ],
        },
        Menu {
            name: "Go".into(),
            items: vec![
                MenuItem::action("Back", GoBack),
                MenuItem::action("Forward", GoForward),
                MenuItem::action("Enclosing Folder", GoUp),
            ],
        },
    ]
}

fn main() {
    Application::new()
        .with_assets(digidaw_finder_ui::Assets)
        .run(|cx: &mut App| {
            let mono = digidaw_finder_ui::theme::load_fonts(cx);
            cx.set_global(digidaw_finder_ui::theme::MonoFont(mono));
            let (scanner, previews) = match (Scanner::new(), Scanner::new()) {
                (Ok(s), Ok(p)) => (s, p),
                (Err(e), _) | (_, Err(e)) => {
                    eprintln!("Digidaw Finder: could not start I/O thread pool: {e}");
                    cx.quit();
                    return;
                }
            };
            let config_path = Config::default_path();
            let loaded = match &config_path {
                Some(path) => Config::load(path),
                None => digidaw_finder_core::Loaded {
                    config: Config::default(),
                    warning: Some("Home folder not found; settings will not be saved".into()),
                },
            };
            let invalid_keys = digidaw_finder_ui::bind_keys(cx, &loaded.config.open_tools);
            let mut warning = loaded.warning;
            if !invalid_keys.is_empty() {
                let msg = format!(
                    "Some shortcuts in settings are not valid and were ignored: {}",
                    invalid_keys.join(", ")
                );
                warning = Some(match warning {
                    Some(w) => format!("{w} {msg}"),
                    None => msg,
                });
            }
            cx.set_menus(menus(&loaded.config.open_tools));
            let config = loaded.config;
            let services = Services {
                scanner,
                previews,
                trash: Arc::new(SystemTrash),
                config_path,
            };

            cx.on_action(|_: &Quit, cx| cx.quit());
            // Keluar saat jendela utama ditutup (Drop Shelf saja tidak menahan aplikasi).
            cx.on_window_closed(|cx| {
                let main_open = cx
                    .windows()
                    .iter()
                    .any(|w| w.downcast::<MainView>().is_some());
                if !main_open {
                    cx.quit();
                }
            })
            .detach();

            let qa = std::env::var_os("DIGIDAW_FINDER_VIEW").is_some();
            let bounds = Bounds::centered(None, size(px(1280.), px(780.)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Digidaw Finder".into()),
                        ..Default::default()
                    }),
                    // Mode QA: di atas jendela lain (agar tetap digambar) tanpa merebut fokus.
                    focus: !qa,
                    kind: if qa {
                        gpui::WindowKind::PopUp
                    } else {
                        gpui::WindowKind::Normal
                    },
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| MainView::new(config, warning, services, window, cx)),
            );
            if let Err(e) = opened {
                eprintln!("Digidaw Finder: could not open window: {e:#}");
                cx.quit();
                return;
            }
            // Mode QA (screenshot otomatis): jangan merebut fokus dari aplikasi yang sedang dipakai.
            if std::env::var_os("DIGIDAW_FINDER_VIEW").is_none() {
                cx.activate(true);
            }
        });
}
