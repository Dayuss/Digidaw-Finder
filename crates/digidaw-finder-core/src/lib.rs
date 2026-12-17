//! Inti Digidaw Finder: model data, operasi file, undo stack, dan history navigasi.
//!
//! Crate ini tidak bergantung pada UI. Kemampuan platform (Trash) masuk lewat trait [`Trash`].

mod archive;
mod batch_rename;
mod cleanup;
mod compare;
mod config;
mod device_import;
mod error;
mod goto;
mod history;
mod interact;
mod layout;
mod list;
mod network;
mod node;
mod ops;
mod pane;
mod search;
mod sort;
mod state;
mod sys;
mod trash;
mod undo;
mod volumes;
mod workspace;

pub use batch_rename::{
    CaseChange, RenameItem, RenamePreview, RenameRule, preview as rename_preview, split_ext,
};
pub use cleanup::{
    CleanCategory, DownloadCategory, DownloadFile, DownloadFlag, PlanItem, Suggestion, UNUSED_DAYS,
    plan_downloads,
};
pub use compare::{
    CompareEntry, CompareStatus, EntryInfo, MTIME_TOLERANCE, SyncAction, SyncCopy, SyncDirection,
    allowed_actions, classify, default_action, next_action, sync_plan,
};
pub use config::{
    APP_DIR_NAME, Bookmark, BookmarkCollection, Config, LinkPreview, Loaded, OpenTool, SidebarItem,
    normalize_url, url_host,
};
pub use device_import::{
    ImportOptions, ImportStep, MediaItem, MediaKind, SkipReason, import_record, month_folder,
    plan_import,
};
pub use error::{CoreError, Result};
pub use goto::{check as check_goto, resolve as resolve_goto, suggest as suggest_goto};
pub use history::History;
pub use interact::{
    COLUMN_WIDTHS, ColumnKind, FileInfo, ListColumn, Swipe, TypeAhead, band_rows, band_tiles,
    default_columns, drop_mode, file_info, normalize_columns, same_volume,
};
pub use layout::{LayoutKind, MAX_PANES, SavedLayout};
pub use list::{ListOptions, Listing, SkippedEntry, list_dir};
pub use network::{MAX_RECENT_SERVERS, Server, ServerAddr};
pub use node::{CloudStatus, FileKind, FsNode};
pub use ops::{
    ItemError, Outcome, Transfer, batch_rename, copy_items, create_dir, move_items, rename,
    sync_copies, trash_items, unique_child, validate_name,
};
pub use pane::{LoadState, PaneState, SelectMode, ViewMode};
pub use search::{
    CONTENT_MIN_CHARS, ContentMatch, DiskSpace, IndexStatus, PreviewKind, RecentItem, SearchHit,
    SearchItem, SearchState, disk_space, preview_kind,
};
pub use sort::{SortDirection, SortKey, SortSpec, natural_cmp, sort_nodes};
pub use state::{
    Action, AppState, BatchRenameState, CompareState, ContextMenu, DropMode, Effect, FileClipboard,
    FileOp, GoToState, Modal, Notice, NoticeKind, OpResult, TabSet, View, execute, is_markdown,
};
pub use trash::{
    DirTrash, Emptied, Trash, TrashStats, empty_trash, is_trash_dir, trash_stats, user_trash,
};
pub use undo::Step;
pub use undo::{Direction, UndoEntry, UndoRecord, UndoStack, revert};
pub use volumes::{Volume, icloud_drive, list_volumes};
pub use workspace::{ItemStatus, Workspace, WorkspaceItem, item_status};

#[cfg(test)]
mod test_util;
