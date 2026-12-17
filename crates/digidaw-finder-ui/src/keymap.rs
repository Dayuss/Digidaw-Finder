//! Action GPUI dan keybinding. Action ini hanya menerjemahkan input menjadi
//! `digidaw_finder_core::Action` di `Workspace`.

use digidaw_finder_core::OpenTool;
use gpui::{App, KeyBinding, Keystroke, actions};

actions!(
    digidaw_finder,
    [
        MoveUp,
        MoveDown,
        ExtendUp,
        ExtendDown,
        MoveHome,
        MoveEnd,
        ExtendHome,
        ExtendEnd,
        PageUp,
        PageDown,
        Open,
        GoUp,
        GoBack,
        GoForward,
        SwitchPane,
        CopyToOther,
        MoveToOther,
        CompareFolders,
        CopyFiles,
        CutFiles,
        PasteFiles,
        PasteMoveFiles,
        TrashSelected,
        Rename,
        NewFolder,
        Undo,
        Redo,
        Search,
        Peek,
        GetInfo,
        NewTab,
        CloseTab,
        NextTab,
        PrevTab,
        Duplicate,
        SelectAll,
        ToggleHidden,
        Reload,
        AddToSidebar,
        LayoutSingle,
        LayoutColumns2,
        LayoutRows2,
        LayoutColumns3,
        LayoutGrid4,
        SaveLayout,
        ToggleShelf,
        PinToShelf,
        NewWorkspace,
        ConnectToServer,
        GoToFolder,
        EmptyTrash,
        GoHome,
        SearchUp,
        SearchDown,
        PeekPrevPage,
        PeekNextPage,
        Confirm,
        ConfirmAlt,
        Cancel,
        Quit,
        OpenTool1,
        OpenTool2,
        OpenTool3,
        OpenTool4,
        EditMarkdown,
        SaveDocument,
        ShowDevCaches,
        ShowInstalled,
        ShowAgents,
        ShowDevices,
        ShowBookmarks,
        ViewAsIcons,
        ViewAsList,
        ViewAsColumns,
        ViewAsGallery,
    ]
);

/// Jumlah tool di `config.open_tools` yang bisa mendapat shortcut.
pub const MAX_TOOL_SHORTCUTS: usize = 4;

/// Konteks: `FileBrowser` aktif saat daftar file fokus; `Modal` saat dialog terbuka.
/// Memisahkan konteks mencegah Space/Cmd+Z memicu aksi file saat mengetik nama.
pub fn bindings() -> Vec<KeyBinding> {
    let b = Some("FileBrowser");
    let m = Some("Modal");
    let mac = digidaw_finder_platform::RENAME_ON_ENTER;
    let sidebar_key = if mac { "cmd-ctrl-t" } else { "ctrl-d" };
    let mut keys = vec![
        KeyBinding::new("up", MoveUp, b),
        KeyBinding::new("down", MoveDown, b),
        KeyBinding::new("shift-up", ExtendUp, b),
        KeyBinding::new("shift-down", ExtendDown, b),
        KeyBinding::new("home", MoveHome, b),
        KeyBinding::new("end", MoveEnd, b),
        KeyBinding::new("alt-up", MoveHome, b),
        KeyBinding::new("alt-down", MoveEnd, b),
        KeyBinding::new("shift-home", ExtendHome, b),
        KeyBinding::new("shift-end", ExtendEnd, b),
        KeyBinding::new("pageup", PageUp, b),
        KeyBinding::new("pagedown", PageDown, b),
        KeyBinding::new("secondary-i", GetInfo, b),
        KeyBinding::new("secondary-t", NewTab, b),
        KeyBinding::new("secondary-w", CloseTab, b),
        KeyBinding::new("ctrl-tab", NextTab, b),
        KeyBinding::new("ctrl-shift-tab", PrevTab, b),
        KeyBinding::new("secondary-d", Duplicate, b),
        KeyBinding::new("secondary-down", Open, b),
        KeyBinding::new("secondary-up", GoUp, b),
        KeyBinding::new("secondary-[", GoBack, b),
        KeyBinding::new("secondary-]", GoForward, b),
        KeyBinding::new("tab", SwitchPane, b),
        KeyBinding::new("f5", CopyToOther, b),
        KeyBinding::new("f6", MoveToOther, b),
        // Standar macOS (⌘) plus Ctrl untuk kebiasaan dari Windows/Linux.
        KeyBinding::new("secondary-shift-c", CompareFolders, b),
        KeyBinding::new("secondary-c", CopyFiles, b),
        KeyBinding::new("secondary-x", CutFiles, b),
        KeyBinding::new("secondary-v", PasteFiles, b),
        KeyBinding::new("secondary-alt-v", PasteMoveFiles, b),
        KeyBinding::new("ctrl-c", CopyFiles, b),
        KeyBinding::new("ctrl-x", CutFiles, b),
        KeyBinding::new("ctrl-v", PasteFiles, b),
        KeyBinding::new("secondary-backspace", TrashSelected, b),
        KeyBinding::new("f2", Rename, b),
        KeyBinding::new("secondary-shift-n", NewFolder, b),
        KeyBinding::new("secondary-z", Undo, b),
        KeyBinding::new("secondary-shift-z", Redo, b),
        KeyBinding::new("secondary-k", Search, b),
        KeyBinding::new("secondary-shift-k", ConnectToServer, b),
        KeyBinding::new("secondary-shift-g", GoToFolder, b),
        KeyBinding::new("secondary-shift-backspace", EmptyTrash, b),
        KeyBinding::new("space", Peek, b),
        KeyBinding::new("escape", Cancel, b),
        KeyBinding::new("secondary-a", SelectAll, b),
        KeyBinding::new("secondary-shift-.", ToggleHidden, b),
        KeyBinding::new("secondary-r", Reload, b),
        KeyBinding::new(sidebar_key, AddToSidebar, b),
        KeyBinding::new("secondary-alt-1", LayoutSingle, b),
        KeyBinding::new("secondary-alt-2", LayoutColumns2, b),
        KeyBinding::new("secondary-alt-3", LayoutRows2, b),
        KeyBinding::new("secondary-alt-4", LayoutColumns3, b),
        KeyBinding::new("secondary-alt-5", LayoutGrid4, b),
        KeyBinding::new("secondary-alt-s", SaveLayout, b),
        KeyBinding::new("secondary-alt-d", ToggleShelf, b),
        KeyBinding::new("secondary-alt-p", PinToShelf, b),
        KeyBinding::new("secondary-shift-h", GoHome, b),
        KeyBinding::new("left", PeekPrevPage, b),
        KeyBinding::new("right", PeekNextPage, b),
        KeyBinding::new("enter", Confirm, m),
        KeyBinding::new("secondary-enter", ConfirmAlt, m),
        KeyBinding::new("up", SearchUp, m),
        KeyBinding::new("down", SearchDown, m),
        KeyBinding::new("escape", Cancel, m),
        KeyBinding::new("secondary-shift-m", EditMarkdown, b),
        KeyBinding::new("secondary-1", ViewAsIcons, b),
        KeyBinding::new("secondary-2", ViewAsList, b),
        KeyBinding::new("secondary-3", ViewAsColumns, b),
        KeyBinding::new("secondary-4", ViewAsGallery, b),
        KeyBinding::new("secondary-s", SaveDocument, Some("MarkdownView")),
        KeyBinding::new("escape", Cancel, Some("MarkdownView")),
        KeyBinding::new("secondary-q", Quit, None),
    ];
    if mac {
        keys.push(KeyBinding::new("enter", Rename, b));
    } else {
        // Kebiasaan Explorer.
        keys.extend([
            KeyBinding::new("enter", Open, b),
            KeyBinding::new("alt-left", GoBack, b),
            KeyBinding::new("alt-right", GoForward, b),
            KeyBinding::new("backspace", GoUp, b),
            KeyBinding::new("delete", TrashSelected, b),
            KeyBinding::new("alt-enter", GetInfo, b),
        ]);
    }
    keys
}

/// Shortcut tool dari config (mis. "cmd-alt-t"). Shortcut yang tidak valid dilewati (dan
/// dilaporkan), bukan membuat aplikasi panic.
pub fn tool_bindings(tools: &[OpenTool]) -> (Vec<KeyBinding>, Vec<String>) {
    let mut out = Vec::new();
    let mut invalid = Vec::new();
    for (ix, tool) in tools.iter().enumerate().take(MAX_TOOL_SHORTCUTS) {
        let Some(keys) = tool.shortcut.as_deref().map(str::trim) else {
            continue;
        };
        if keys.is_empty() {
            continue;
        }
        if keys
            .split_whitespace()
            .any(|k| Keystroke::parse(k).is_err())
        {
            invalid.push(format!("{} (“{keys}”)", tool.name));
            continue;
        }
        let ctx = Some("DigidawFinder");
        out.push(match ix {
            0 => KeyBinding::new(keys, OpenTool1, ctx),
            1 => KeyBinding::new(keys, OpenTool2, ctx),
            2 => KeyBinding::new(keys, OpenTool3, ctx),
            _ => KeyBinding::new(keys, OpenTool4, ctx),
        });
    }
    (out, invalid)
}

/// Pasang semua keybinding. Mengembalikan shortcut tool yang tidak valid (untuk ditampilkan).
pub fn bind_keys(cx: &mut App, tools: &[OpenTool]) -> Vec<String> {
    cx.bind_keys(bindings());
    cx.bind_keys(crate::text_input::bindings());
    cx.bind_keys(crate::text_area::bindings());
    let (tool_keys, invalid) = tool_bindings(tools);
    cx.bind_keys(tool_keys);
    invalid
}

#[cfg(test)]
mod tests {
    /// `KeyBinding::new` panic jika string tidak valid; pastikan semuanya bisa di-parse.
    #[test]
    fn all_bindings_parse() {
        assert!(super::bindings().len() > 40);
        assert!(!crate::text_input::bindings().is_empty());
        assert!(!crate::text_area::bindings().is_empty());
    }

    #[test]
    fn tool_shortcuts_from_config_are_validated() {
        use digidaw_finder_core::{Config, OpenTool};
        let mut tools = Config::with_home(std::path::Path::new("/h")).open_tools;
        let defaults = tools.len();
        assert_eq!(super::tool_bindings(&tools).0.len(), defaults);
        tools.truncate(3);
        tools.push(OpenTool {
            name: "Bad".into(),
            program: "/usr/bin/open".into(),
            args: vec![],
            shortcut: Some("cmd-foo-t".into()),
        });
        tools[0].shortcut = None;
        let (ok, bad) = super::tool_bindings(&tools);
        assert_eq!(ok.len(), 2);
        assert_eq!(bad.len(), 1);
        assert!(bad[0].starts_with("Bad"));
    }
}
