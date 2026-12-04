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
    vec![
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
        KeyBinding::new("enter", Open, b),
        KeyBinding::new("cmd-down", Open, b),
        KeyBinding::new("cmd-up", GoUp, b),
        KeyBinding::new("cmd-[", GoBack, b),
        KeyBinding::new("cmd-]", GoForward, b),
        KeyBinding::new("tab", SwitchPane, b),
        KeyBinding::new("f5", CopyToOther, b),
        KeyBinding::new("f6", MoveToOther, b),
        // Standar macOS (⌘) plus Ctrl untuk kebiasaan dari Windows/Linux.
        KeyBinding::new("cmd-shift-c", CompareFolders, b),
        KeyBinding::new("cmd-c", CopyFiles, b),
        KeyBinding::new("cmd-x", CutFiles, b),
        KeyBinding::new("cmd-v", PasteFiles, b),
        KeyBinding::new("cmd-alt-v", PasteMoveFiles, b),
        KeyBinding::new("ctrl-c", CopyFiles, b),
        KeyBinding::new("ctrl-x", CutFiles, b),
        KeyBinding::new("ctrl-v", PasteFiles, b),
        KeyBinding::new("cmd-backspace", TrashSelected, b),
        KeyBinding::new("f2", Rename, b),
        KeyBinding::new("cmd-shift-n", NewFolder, b),
        KeyBinding::new("cmd-z", Undo, b),
        KeyBinding::new("cmd-shift-z", Redo, b),
        KeyBinding::new("cmd-k", Search, b),
        KeyBinding::new("space", Peek, b),
        KeyBinding::new("escape", Cancel, b),
        KeyBinding::new("cmd-a", SelectAll, b),
        KeyBinding::new("cmd-shift-.", ToggleHidden, b),
        KeyBinding::new("cmd-r", Reload, b),
        KeyBinding::new("cmd-ctrl-t", AddToSidebar, b),
        KeyBinding::new("cmd-alt-1", LayoutSingle, b),
        KeyBinding::new("cmd-alt-2", LayoutColumns2, b),
        KeyBinding::new("cmd-alt-3", LayoutRows2, b),
        KeyBinding::new("cmd-alt-4", LayoutColumns3, b),
        KeyBinding::new("cmd-alt-5", LayoutGrid4, b),
        KeyBinding::new("cmd-alt-s", SaveLayout, b),
        KeyBinding::new("cmd-alt-d", ToggleShelf, b),
        KeyBinding::new("cmd-alt-p", PinToShelf, b),
        KeyBinding::new("cmd-shift-h", GoHome, b),
        KeyBinding::new("left", PeekPrevPage, b),
        KeyBinding::new("right", PeekNextPage, b),
        KeyBinding::new("enter", Confirm, m),
        KeyBinding::new("cmd-enter", ConfirmAlt, m),
        KeyBinding::new("up", SearchUp, m),
        KeyBinding::new("down", SearchDown, m),
        KeyBinding::new("escape", Cancel, m),
        KeyBinding::new("cmd-shift-m", EditMarkdown, b),
        KeyBinding::new("cmd-1", ViewAsIcons, b),
        KeyBinding::new("cmd-2", ViewAsList, b),
        KeyBinding::new("cmd-3", ViewAsColumns, b),
        KeyBinding::new("cmd-4", ViewAsGallery, b),
        KeyBinding::new("cmd-s", SaveDocument, Some("MarkdownView")),
        KeyBinding::new("escape", Cancel, Some("MarkdownView")),
        KeyBinding::new("cmd-q", Quit, None),
    ]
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
        assert_eq!(super::tool_bindings(&tools).0.len(), 3);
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
