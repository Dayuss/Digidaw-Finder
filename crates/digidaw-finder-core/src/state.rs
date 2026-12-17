//! State global + reducer dengan model action/effect eksplisit.
//!
//! `AppState::update(Action) -> Vec<Effect>` murni (tanpa I/O). Shell UI menjalankan setiap
//! [`Effect`] (scan, operasi file, undo) di thread pool lalu mengirim hasilnya kembali sebagai
//! [`Action`]. Dengan begitu seluruh logika bisa diuji tanpa UI.

use std::path::{Path, PathBuf};

use std::collections::HashSet;

use crate::archive;
use crate::batch_rename::RenameRule;
use crate::cleanup::{CleanCategory, PlanItem, Suggestion};
use crate::compare::{CompareEntry, SyncCopy, SyncDirection};
use crate::config::{Config, LinkPreview};
use crate::interact::{COLUMN_WIDTHS, ColumnKind, FileInfo, ListColumn, normalize_columns};
use crate::layout::MAX_PANES;
use crate::layout::{LayoutKind, SavedLayout};
use crate::network::{MAX_RECENT_SERVERS, Server, ServerAddr};
use crate::node::FileKind;
use crate::node::FsNode;
use crate::ops::{self, validate_name};
use crate::pane::{PaneState, SelectMode, ViewMode};
use crate::search::{
    CONTENT_MIN_CHARS, ContentMatch, DiskSpace, IndexStatus, RecentItem, SearchHit, SearchItem,
    SearchState,
};
use crate::sort::{SortKey, SortSpec};
use crate::trash::Trash;
use crate::trash::{Emptied, TrashStats, user_trash};
use crate::undo::{Direction, UndoEntry, UndoRecord, UndoStack};
use crate::volumes::Volume;
use crate::workspace::{ItemStatus, Workspace};

mod dev;
mod power;
pub use dev::is_markdown;
pub use power::{BatchRenameState, CompareState};

const UNTITLED_FOLDER: &str = "untitled folder";

/// Menu klik kanan yang terbuka. `item` = indeks item yang diklik (`None` = latar panel,
/// menu untuk folder panel itu sendiri). Posisi layar dihitung UI, tidak masuk state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextMenu {
    pub pane: usize,
    pub item: Option<usize>,
}

impl ContextMenu {
    /// Aksi bawaan item yang diklik (Enter): buka folder/file, atau pilih item yang bukan
    /// bagian dari seleksi sebelum menampilkan menu.
    pub fn select_before_show(&self, s: &mut AppState) {
        let Some(ix) = self.item else { return };
        let Some(pane) = s.panes.get(self.pane) else {
            return;
        };
        if pane.is_selected(ix) {
            s.panes[self.pane].set_cursor(ix);
        } else {
            s.update(Action::Click {
                pane: self.pane,
                ix,
                mode: SelectMode::Replace,
            });
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    Rename {
        path: PathBuf,
        original: String,
    },
    NewFolder {
        dir: PathBuf,
        suggested: String,
    },
    NewFile {
        dir: PathBuf,
        suggested: String,
    },
    /// Pilih aplikasi untuk membuka `path`.
    OpenWith {
        path: PathBuf,
        apps: Vec<PathBuf>,
    },
    Search,
    Peek,
    SaveLayout {
        suggested: String,
    },
    NewWorkspace {
        suggested: String,
    },
    ConfirmDeleteWorkspace {
        index: usize,
        name: String,
    },
    /// Go to Folder (⇧⌘G).
    GoToFolder,
    /// Konfirmasi mengosongkan Trash (hapus permanen, tanpa undo).
    ConfirmEmptyTrash {
        dir: PathBuf,
        count: usize,
        bytes: u64,
    },
    /// Connect to Server: alamat diketik, favorit dan terakhir dipilih dari daftar.
    ConnectServer,
    ConfirmCleanDevCaches {
        count: usize,
        bytes: u64,
    },
    AddBookmark {
        collection: usize,
    },
    NewCollection {
        suggested: String,
    },
    ConfirmDeleteCollection {
        index: usize,
        name: String,
    },
    /// Panel Get Info (⌘I).
    Info(FileInfo),
}

impl Modal {
    /// Modal dengan input teks.
    pub fn takes_text(&self) -> bool {
        matches!(
            self,
            Modal::Rename { .. }
                | Modal::NewFolder { .. }
                | Modal::NewFile { .. }
                | Modal::Search
                | Modal::SaveLayout { .. }
                | Modal::NewWorkspace { .. }
                | Modal::ConnectServer
                | Modal::GoToFolder
                | Modal::AddBookmark { .. }
                | Modal::NewCollection { .. }
        )
    }

    /// Modal yang mengambil fokus keyboard (memblokir navigasi browser). Peek tidak.
    pub fn takes_focus(&self) -> bool {
        !matches!(self, Modal::Peek)
    }
}

/// Saran folder untuk dialog Go to Folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoToState {
    pub text: String,
    pub generation: u64,
    pub items: Vec<PathBuf>,
    /// Saran yang dipilih dengan ↑/↓; `None` = Enter membuka teks yang diketik.
    pub selected: Option<usize>,
}

impl GoToState {
    fn step(&mut self, delta: isize) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        self.selected = match (self.selected, delta.signum()) {
            (None, 1) => Some(0),
            (None, _) => Some(n - 1),
            (Some(i), 1) => Some((i + 1).min(n - 1)),
            (Some(0), _) => None,
            (Some(i), _) => Some(i - 1),
        };
    }
}

/// Isi area utama.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// Layar awal: pencarian, file terbaru, widget.
    #[default]
    Home,
    Browser,
    Workspace(usize),
    SmartDownloads,
    SmartClean,
    AboutMac,
    DevCaches,
    Installed,
    Bookmarks,
    /// Penampil/penyunting Markdown untuk `AppState::markdown`.
    Markdown,
    /// Proyek dengan konfigurasi agent, server MCP, pemakaian token, server lokal.
    Agents,
    /// iPhone & kamera: daftar media dan impor.
    Devices,
    /// Bandingkan & sinkronkan dua panel (`AppState::compare`).
    Compare,
    /// Rename massal (`AppState::batch_rename`).
    BatchRename,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropMode {
    Copy,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: u64,
    pub kind: NoticeKind,
    pub text: String,
}

/// Operasi file yang dijalankan shell di thread pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOp {
    Copy {
        srcs: Vec<PathBuf>,
        dest: PathBuf,
    },
    Move {
        srcs: Vec<PathBuf>,
        dest: PathBuf,
    },
    Trash {
        paths: Vec<PathBuf>,
    },
    Rename {
        path: PathBuf,
        name: String,
    },
    NewFolder {
        dir: PathBuf,
        name: String,
    },
    NewFile {
        dir: PathBuf,
        name: String,
    },
    Duplicate {
        paths: Vec<PathBuf>,
    },
    Compress {
        paths: Vec<PathBuf>,
    },
    Extract {
        archive: PathBuf,
    },
    /// Pindahkan tiap file ke folder tujuannya (folder dibuat bila perlu). Satu langkah undo.
    Organize {
        moves: Vec<(PathBuf, PathBuf)>,
    },
    /// Salin sesuai rencana sinkronisasi; tujuan lama ke Trash. Satu langkah undo.
    Sync {
        copies: Vec<SyncCopy>,
    },
    /// Ganti nama banyak item (path, nama baru). Satu langkah undo.
    BatchRename {
        renames: Vec<(PathBuf, String)>,
    },
}

impl FileOp {
    pub fn progress_label(&self) -> String {
        let n = |v: &Vec<PathBuf>| match v.len() {
            1 => "1 item".to_string(),
            k => format!("{k} items"),
        };
        match self {
            Self::Copy { srcs, .. } => format!("Copying {}…", n(srcs)),
            Self::Move { srcs, .. } => format!("Moving {}…", n(srcs)),
            Self::Trash { paths } => format!("Moving {} to Trash…", n(paths)),
            Self::Rename { .. } => "Renaming…".into(),
            Self::NewFolder { .. } => "Creating folder…".into(),
            Self::NewFile { .. } => "Creating file…".into(),
            Self::Duplicate { paths } => format!("Duplicating {}…", n(paths)),
            Self::Compress { paths } => format!("Compressing {}…", n(paths)),
            Self::Extract { .. } => "Extracting…".into(),
            Self::Organize { moves } => format!("Organizing {} files…", moves.len()),
            Self::Sync { copies } => format!("Syncing {} items…", copies.len()),
            Self::BatchRename { renames } => format!("Renaming {} items…", renames.len()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpResult {
    pub record: Option<UndoRecord>,
    pub errors: Vec<String>,
}

/// Jalankan operasi (blocking). Dipanggil shell dari thread pool I/O.
pub fn execute(op: &FileOp, trash: &dyn Trash) -> OpResult {
    let from_outcome = |o: ops::Outcome| OpResult {
        record: o.record,
        errors: o.errors.into_iter().map(|e| e.error.to_string()).collect(),
    };
    let from_result = |r: crate::Result<Option<UndoRecord>>| match r {
        Ok(record) => OpResult {
            record,
            errors: Vec::new(),
        },
        Err(e) => OpResult {
            record: None,
            errors: vec![e.to_string()],
        },
    };
    match op {
        FileOp::Copy { srcs, dest } => from_outcome(ops::copy_items(srcs, dest, trash)),
        FileOp::Move { srcs, dest } => from_outcome(ops::move_items(srcs, dest, trash)),
        FileOp::Trash { paths } => from_outcome(ops::trash_items(paths, trash)),
        FileOp::Rename { path, name } => from_result(ops::rename(path, name)),
        FileOp::NewFolder { dir, name } => from_result(ops::create_dir(dir, name).map(Some)),
        FileOp::NewFile { dir, name } => from_result(archive::create_file(dir, name).map(Some)),
        FileOp::Duplicate { paths } => from_outcome(archive::duplicate(paths, trash)),
        FileOp::Compress { paths } => from_result(archive::compress(paths, trash).map(Some)),
        FileOp::Extract { archive } => from_result(archive::extract(archive, trash).map(Some)),
        FileOp::Organize { moves } => organize(moves, trash),
        FileOp::Sync { copies } => from_outcome(ops::sync_copies(copies, trash)),
        FileOp::BatchRename { renames } => from_outcome(ops::batch_rename(renames)),
    }
}

fn organize(moves: &[(PathBuf, PathBuf)], trash: &dyn Trash) -> OpResult {
    let mut steps = Vec::new();
    let mut errors = Vec::new();
    let mut dests: Vec<&PathBuf> = Vec::new();
    for (_, d) in moves {
        if !dests.contains(&d) {
            dests.push(d);
        }
    }
    for dest in dests {
        if !dest.exists() {
            let (Some(parent), Some(name)) = (dest.parent(), dest.file_name()) else {
                continue;
            };
            match ops::create_dir(parent, &name.to_string_lossy()) {
                Ok(r) => steps.push(r),
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            }
        }
        let srcs: Vec<PathBuf> = moves
            .iter()
            .filter(|(_, d)| d == dest)
            .map(|(s, _)| s.clone())
            .collect();
        let out = ops::move_items(&srcs, dest, trash);
        errors.extend(out.errors.into_iter().map(|e| e.error.to_string()));
        steps.extend(out.record);
    }
    let moved: usize = steps
        .iter()
        .map(|r| match r {
            UndoRecord::Moved(v) => v.len(),
            _ => 0,
        })
        .sum();
    let record = (!steps.is_empty()).then(|| UndoRecord::Batch {
        label: format!("Organize {moved} files"),
        steps,
    });
    OpResult { record, errors }
}

/// Perpindahan yang bisa mengubah path folder yang sedang dibuka panel.
fn moved_transfers(record: &UndoRecord) -> Vec<crate::ops::Transfer> {
    match record {
        UndoRecord::Moved(v) | UndoRecord::Restored(v) => v.clone(),
        UndoRecord::Renamed(t) => vec![t.clone()],
        UndoRecord::Batch { steps, .. } => steps.iter().flat_map(moved_transfers).collect(),
        _ => Vec::new(),
    }
}

/// Path baru yang dihasilkan operasi (untuk dipilih setelah muat ulang).
fn result_paths(record: &UndoRecord) -> Vec<PathBuf> {
    match record {
        UndoRecord::Copied(v) | UndoRecord::Moved(v) | UndoRecord::Restored(v) => {
            v.iter().map(|t| t.to.clone()).collect()
        }
        UndoRecord::Renamed(t) => vec![t.to.clone()],
        UndoRecord::CreatedDir(p) => vec![p.clone()],
        UndoRecord::Trashed(_) => Vec::new(),
        UndoRecord::Batch { steps, .. } => steps.iter().flat_map(result_paths).collect(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    FocusPane(usize),
    FocusOtherPane,
    Navigate {
        pane: usize,
        path: PathBuf,
    },
    NavigateActive(PathBuf),
    OpenCursor,
    OpenAt {
        pane: usize,
        ix: usize,
    },
    GoUp,
    GoBack,
    GoForward,
    Reload {
        pane: usize,
    },
    MoveCursor {
        delta: isize,
        extend: bool,
    },
    CursorEdge {
        end: bool,
        extend: bool,
    },
    Click {
        pane: usize,
        ix: usize,
        mode: SelectMode,
    },
    SelectAll,
    /// Ganti mode tampilan panel aktif (⌘1–⌘4).
    SetViewMode(ViewMode),
    /// ←/→: arti tergantung mode (Icons/Gallery: item sebelah; Columns: naik / masuk folder;
    /// List: tutup / buka folder di tree).
    MoveHorizontal(isize),
    /// Klik segitiga folder di mode List.
    ToggleExpand {
        pane: usize,
        ix: usize,
    },
    /// Isi folder yang dibuka di tree.
    ChildrenScanned {
        pane: usize,
        generation: u64,
        dir: PathBuf,
        result: Result<Vec<FsNode>, String>,
    },
    SortBy {
        pane: usize,
        key: SortKey,
    },
    CopyToOther,
    MoveToOther,
    // --- bandingkan & sinkronkan ---
    /// Bandingkan folder panel aktif dengan panel lain.
    ShowCompare,
    RefreshCompare,
    SwapCompareSides,
    CompareFinished {
        generation: u64,
        result: Result<Vec<CompareEntry>, String>,
    },
    SetSyncDirection(SyncDirection),
    /// Klik tombol arah di baris `entries[ix]`.
    CycleSyncAction(usize),
    ToggleShowSame,
    RunSync,
    // --- rename massal ---
    SetRenameRule(RenameRule),
    CommitBatchRename,
    /// ⌘C: salin seleksi ke clipboard (Digidaw Finder + clipboard sistem).
    CopySelection,
    /// Salin path lengkap item terpilih (atau folder panel) sebagai teks.
    CopyPath,
    /// ⌘X: tandai seleksi untuk dipindah saat ⌘V.
    CutSelection,
    /// ⌘V ke folder panel aktif. `pasteboard` = file di clipboard sistem (dibaca UI), agar
    /// file yang disalin dari Finder juga bisa ditempel. `move_items` = ⌥⌘V (pindahkan).
    Paste {
        pasteboard: Vec<PathBuf>,
        move_items: bool,
    },
    TrashSelected,
    BeginRename,
    BeginNewFolder,
    BeginNewFile,
    Duplicate,
    Compress,
    /// Ekstrak arsip di kursor.
    Extract,
    /// Buka item di kursor dengan aplikasi pilihan.
    OpenWith,
    AppsListed {
        path: PathBuf,
        apps: Vec<PathBuf>,
    },
    /// Pasang/lepas tag warna pada seleksi.
    ToggleTag(&'static str),
    NewTab,
    OpenInNewTab(PathBuf),
    SelectTab {
        pane: usize,
        tab: usize,
    },
    CloseTab {
        pane: usize,
        tab: usize,
    },
    CloseActiveTab,
    CycleTab(isize),
    /// Konfirmasi modal dengan teks dari input.
    CommitModal(String),
    CloseModal,
    /// Klik kanan pada item `item` (atau latar panel bila `None`) di `pane`.
    ShowContextMenu {
        pane: usize,
        item: Option<usize>,
    },
    /// Menu klik kanan ditutup (klik di luar / Esc / pilih aksi).
    CloseContextMenu,
    OpenSearch,
    TogglePeek,
    /// Get Info untuk item di kursor.
    GetInfo,
    InfoLoaded(Result<FileInfo, String>),
    /// Typeahead: lompat ke nama berawalan teks ini.
    TypeSelect(String),
    /// Rubber-band di `pane`; `keep` = seleksi sebelum kotak dimulai (⌘/⇧).
    SelectBand {
        pane: usize,
        indices: Vec<usize>,
        keep: Vec<PathBuf>,
    },
    ResizeColumn {
        column: ColumnKind,
        width: u32,
    },
    /// Pindahkan kolom `column` ke posisi kolom `before`.
    ReorderColumn {
        column: ColumnKind,
        before: ColumnKind,
    },
    SaveColumns,
    Undo,
    Redo,
    ToggleHidden,
    SidebarAdd(PathBuf),
    SidebarRemove(usize),
    SidebarMove {
        from: usize,
        to: usize,
    },
    DismissNotice(u64),
    // --- layout ---
    SetLayout(LayoutKind),
    BeginSaveLayout,
    ApplyLayout(usize),
    DeleteLayout(usize),
    // --- workspace ---
    ShowBrowser,
    ShowWorkspace(usize),
    BeginNewWorkspace,
    BeginDeleteWorkspace(usize),
    AddToWorkspace {
        workspace: usize,
        paths: Vec<PathBuf>,
    },
    AddSelectionToWorkspace(usize),
    RemoveWorkspaceItem {
        workspace: usize,
        item: usize,
    },
    OpenWorkspaceItem {
        workspace: usize,
        item: usize,
    },
    // --- lokasi & drop shelf ---
    VolumesChanged(Vec<Volume>),
    /// Lepas (eject) volume di `path`.
    EjectVolume(PathBuf),
    /// Buka Trash pengguna di panel aktif.
    ShowTrash,
    /// Minta konfirmasi untuk mengosongkan Trash.
    BeginEmptyTrash,
    TrashStatsLoaded {
        dir: PathBuf,
        result: std::result::Result<TrashStats, String>,
    },
    TrashEmptied(std::result::Result<Emptied, String>),
    /// Buka dialog Go to Folder.
    BeginGoToFolder,
    /// Teks Go to Folder berubah: minta saran folder.
    GoToQuery(String),
    GoToSuggestions {
        generation: u64,
        items: Vec<PathBuf>,
    },
    /// Hasil memeriksa path yang diketik: folder tujuan, atau alasan gagal.
    GoToResolved(std::result::Result<PathBuf, String>),
    /// Buka dialog Connect to Server.
    BeginConnectServer,
    /// Sambungkan (mount) alamat server lalu buka di panel aktif.
    ConnectServer(String),
    ServerMounted {
        url: String,
        result: std::result::Result<PathBuf, String>,
    },
    /// Tambah ke / hapus dari favorit sidebar.
    ToggleServerFavorite(String),
    RemoveServer(usize),
    EjectFinished {
        path: PathBuf,
        name: String,
        error: Option<String>,
    },
    SetICloud(Option<PathBuf>),
    PinToShelf(PathBuf),
    UnpinShelf(usize),
    ToggleShelf,
    /// File dijatuhkan (drag & drop) ke folder `dest`.
    DropPaths {
        paths: Vec<PathBuf>,
        dest: PathBuf,
        mode: DropMode,
    },
    // --- pencarian & home ---
    SearchQuery(String),
    SearchNameResults {
        generation: u64,
        folders: Vec<SearchHit>,
        files: Vec<SearchHit>,
        total: usize,
    },
    SearchContentResults {
        generation: u64,
        hits: Vec<ContentMatch>,
    },
    SearchContentDone {
        generation: u64,
    },
    SearchMove(isize),
    /// Buka hasil `index` (atau yang terpilih). `with_system`: buka file dengan app bawaan.
    SearchActivate {
        index: Option<usize>,
        with_system: bool,
    },
    IndexProgress(IndexStatus),
    ShowHome,
    /// Tampilkan item di folder induknya (terpilih) di panel aktif.
    Reveal(PathBuf),
    /// Buka file dengan aplikasi bawaan.
    OpenPath(PathBuf),
    HomeLoaded {
        recent: Vec<RecentItem>,
        disk: Option<DiskSpace>,
    },
    // --- pembersihan ---
    ShowSmartDownloads,
    DownloadsPlanned(Vec<PlanItem>),
    ToggleDownload(usize),
    SelectAllDownloads(bool),
    OrganizeDownloads,
    ShowSmartClean,
    CleanScanned {
        suggestions: Vec<Suggestion>,
        full_disk_access: bool,
    },
    UsageScanned(Vec<(PathBuf, u64)>),
    ToggleSuggestion(String),
    CleanSelected,
    OpenFullDiskAccessSettings,
    ShowAboutMac,
    // --- fitur developer ---
    /// Buka folder target di tool ke-`n` dari `config.open_tools`.
    OpenWithTool(usize),
    ShowDevCaches,
    DevCachesScanned(Vec<Suggestion>),
    ToggleDevCache(String),
    SelectAllDevCaches(bool),
    BeginCleanDevCaches,
    ShowInstalled,
    ShowAgents,
    ShowDevices,
    /// Impor dari perangkat dimulai (operasi lain ditolak sampai selesai).
    BeginImport {
        label: String,
    },
    ImportFinished {
        record: Option<UndoRecord>,
        imported: usize,
        skipped: usize,
        errors: Vec<String>,
    },
    ShowBookmarks,
    SelectCollection(usize),
    BeginNewCollection,
    BeginDeleteCollection(usize),
    BeginAddBookmark,
    RemoveBookmark {
        collection: usize,
        item: usize,
    },
    OpenBookmark {
        collection: usize,
        item: usize,
    },
    RefreshBookmark {
        collection: usize,
        item: usize,
    },
    LinkPreviewFetched {
        url: String,
        preview: Option<LinkPreview>,
        /// Detik Unix.
        now: u64,
    },
    OpenMarkdown(PathBuf),
    /// Buka file Markdown di kursor panel aktif.
    OpenMarkdownCursor,
    /// Tampilkan pesan (mis. error dari effect).
    Notify {
        kind: NoticeKind,
        text: String,
    },
    // --- hasil effect ---
    ScanFinished {
        pane: usize,
        generation: u64,
        result: Result<Vec<FsNode>, String>,
    },
    OpFinished {
        op: FileOp,
        result: OpResult,
    },
    RevertFinished {
        direction: Direction,
        label: String,
        record: Option<UndoRecord>,
        errors: Vec<String>,
    },
    WorkspaceChecked {
        workspace: usize,
        statuses: Vec<ItemStatus>,
    },
}

#[derive(Debug, Clone)]
pub enum Effect {
    Scan {
        pane: usize,
        generation: u64,
        dir: PathBuf,
        show_hidden: bool,
        sort: SortSpec,
    },
    /// Baca isi folder yang dibuka di tree → `Action::ChildrenScanned`.
    ScanChildren {
        pane: usize,
        generation: u64,
        dir: PathBuf,
        show_hidden: bool,
        sort: SortSpec,
    },
    /// Awasi folder panel (ganti watcher lama).
    Watch {
        pane: usize,
        dir: PathBuf,
    },
    Run(FileOp),
    /// Bandingkan dua folder di pool I/O → `Action::CompareFinished`.
    CompareFolders {
        generation: u64,
        left: PathBuf,
        right: PathBuf,
    },
    /// Tulis path ke clipboard sistem sebagai URL file.
    WritePasteboard(Vec<PathBuf>),
    /// Tulis teks ke clipboard sistem.
    CopyText(String),
    Revert {
        direction: Direction,
        entry: UndoEntry,
    },
    Open(PathBuf),
    SaveConfig,
    ScrollToCursor {
        pane: usize,
    },
    DismissLater {
        id: u64,
        kind: NoticeKind,
    },
    /// Jumlah panel berubah; panel >= `count` tidak lagi dipakai.
    PanesResized {
        count: usize,
    },
    /// Periksa ketersediaan item workspace (I/O).
    CheckWorkspace {
        workspace: usize,
        paths: Vec<PathBuf>,
    },
    ShowShelf(bool),
    SearchNames {
        generation: u64,
        query: String,
    },
    SearchContent {
        generation: u64,
        query: String,
        root: PathBuf,
    },
    /// Hentikan pencarian yang sedang berjalan.
    CancelSearch,
    /// Muat file terbaru & info disk untuk Home.
    LoadHome,
    PlanDownloads {
        dir: PathBuf,
    },
    ScanClean,
    ScanUsage,
    OpenUrl(String),
    LoadAbout,
    /// Jalankan program tanpa shell (argumen terpisah).
    Launch {
        name: String,
        program: PathBuf,
        args: Vec<String>,
    },
    ScanDevCaches,
    LoadInstalled,
    LoadAgents,
    /// Mulai mencari iPhone/kamera (sekali; tetap aktif setelahnya).
    WatchDevices,
    /// Lepas volume (unmount + eject) di thread latar.
    Eject {
        path: PathBuf,
        name: String,
    },
    /// Hitung isi Trash untuk dialog konfirmasi (thread latar).
    TrashStats(PathBuf),
    /// Hapus permanen isi Trash (thread latar); hasilnya `Action::TrashEmptied`.
    EmptyTrash(PathBuf),
    /// Cari saran folder untuk teks Go to Folder (thread latar).
    CompleteGoTo {
        generation: u64,
        text: String,
        home: PathBuf,
        cwd: PathBuf,
    },
    /// Periksa path Go to Folder (thread latar); hasilnya `Action::GoToResolved`.
    ResolveGoTo {
        text: String,
        home: PathBuf,
        cwd: PathBuf,
    },
    /// Mount share jaringan di thread latar; hasilnya `Action::ServerMounted`.
    MountServer(crate::network::ServerAddr),
    FetchLinkPreview {
        url: String,
    },
    LoadMarkdown(PathBuf),
    /// Baca metadata → `Action::InfoLoaded`.
    LoadInfo(PathBuf),
    OpenWith(PathBuf),
    ToggleTag {
        paths: Vec<PathBuf>,
        tag: &'static str,
    },
}

/// Isi clipboard file milik Digidaw Finder. `cut` = dipindah (bukan disalin) saat ditempel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileClipboard {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

/// Kosong = satu tab. Selain itu `stash` sejajar dengan strip tab; slot `current` hanya
/// tempat titipan (isinya ada di `AppState::panes`).
#[derive(Debug, Default)]
pub struct TabSet {
    pub stash: Vec<PaneState>,
    pub current: usize,
}

#[derive(Debug)]
pub struct AppState {
    pub panes: Vec<PaneState>,
    pub active: usize,
    /// Tab per panel; isi tab yang aktif ada di `panes`.
    pub tabs: Vec<TabSet>,
    pub undo: UndoStack,
    pub config: Config,
    /// Label operasi yang sedang berjalan. Operasi lain ditolak selama ini `Some`.
    pub busy: Option<String>,
    pub notices: Vec<Notice>,
    pub modal: Option<Modal>,
    /// Menu klik kanan yang sedang terbuka. `item` = indeks item di panel; `None` =
    /// klik di latar panel (menu untuk folder itu sendiri).
    pub context_menu: Option<ContextMenu>,
    pub view: View,
    pub volumes: Vec<Volume>,
    pub icloud: Option<PathBuf>,
    /// Status item workspace yang sedang ditampilkan (indeks sejajar `items`).
    pub workspace_status: Vec<ItemStatus>,
    pub shelf_open: bool,
    pub search: SearchState,
    pub goto: GoToState,
    pub index_status: IndexStatus,
    pub recent: Vec<RecentItem>,
    pub disk: Option<DiskSpace>,
    pub home: PathBuf,
    pub downloads: Vec<PlanItem>,
    pub downloads_loading: bool,
    pub clean: Vec<Suggestion>,
    pub clean_selected: HashSet<String>,
    pub clean_loading: bool,
    /// `None` = belum dicek.
    pub full_disk_access: Option<bool>,
    pub usage: Vec<(PathBuf, u64)>,
    pub usage_loading: bool,
    pub dev_caches: Vec<Suggestion>,
    pub dev_selected: HashSet<String>,
    pub dev_loading: bool,
    /// Koleksi bookmark yang ditampilkan.
    pub bookmark_collection: usize,
    /// File Markdown yang dibuka di `View::Markdown`.
    pub markdown: Option<PathBuf>,
    pub clipboard: Option<FileClipboard>,
    pub compare: Option<CompareState>,
    pub batch_rename: Option<BatchRenameState>,
    next_notice: u64,
}

impl AppState {
    /// State awal + effect untuk memuat panel.
    pub fn new(config: Config, home: &Path) -> (Self, Vec<Effect>) {
        let count = config.layout.pane_count();
        let panes = (0..count)
            .map(|i| {
                let dir = config.panes.get(i).cloned().unwrap_or_else(|| home.into());
                let mut p = PaneState::new(dir);
                if let Some(m) = config.pane_modes.get(i) {
                    p.set_mode(*m);
                }
                p
            })
            .collect();
        let mut panes: Vec<PaneState> = panes;
        let mut tabs: Vec<TabSet> = std::iter::repeat_with(TabSet::default)
            .take(MAX_PANES)
            .collect();
        // Pulihkan tab: slot tab aktif diisi placeholder, panel hidup memegang tab itu.
        for (i, dirs) in config.tabs.iter().enumerate().take(count) {
            if dirs.len() < 2 {
                continue;
            }
            let current = config
                .active_tabs
                .get(i)
                .copied()
                .unwrap_or(0)
                .min(dirs.len() - 1);
            let mode = panes[i].mode();
            let stash = dirs
                .iter()
                .enumerate()
                .map(|(t, d)| {
                    if t == current {
                        PaneState::new(PathBuf::new())
                    } else {
                        let mut p = PaneState::new(d.clone());
                        p.set_mode(mode);
                        p
                    }
                })
                .collect();
            let mut live = PaneState::new(dirs[current].clone());
            live.set_mode(mode);
            panes[i] = live;
            tabs[i] = TabSet { stash, current };
        }
        let state = Self {
            panes,
            active: 0,
            tabs,
            undo: UndoStack::default(),
            config,
            busy: None,
            notices: Vec::new(),
            modal: None,
            context_menu: None,
            view: View::Home,
            volumes: Vec::new(),
            icloud: None,
            workspace_status: Vec::new(),
            shelf_open: false,
            search: SearchState::default(),
            goto: GoToState::default(),
            index_status: IndexStatus::NotStarted,
            recent: Vec::new(),
            disk: None,
            home: home.to_path_buf(),
            downloads: Vec::new(),
            downloads_loading: false,
            clean: Vec::new(),
            clean_selected: HashSet::new(),
            clean_loading: false,
            full_disk_access: None,
            usage: Vec::new(),
            usage_loading: false,
            dev_caches: Vec::new(),
            dev_selected: HashSet::new(),
            dev_loading: false,
            bookmark_collection: 0,
            markdown: None,
            clipboard: None,
            compare: None,
            batch_rename: None,
            next_notice: 1,
        };
        let mut effects = vec![Effect::LoadHome];
        for pane in 0..count {
            effects.push(state.scan_effect(pane));
            effects.push(Effect::Watch {
                pane,
                dir: state.panes[pane].dir().to_path_buf(),
            });
        }
        (state, effects)
    }

    pub fn active_pane(&self) -> &PaneState {
        &self.panes[self.active]
    }

    pub fn other(&self) -> usize {
        (self.active + 1) % self.panes.len()
    }

    /// Simpan folder panel saat ini ke config (dipanggil saat keluar).
    pub fn remember_panes(&mut self) {
        self.config.panes = self.panes.iter().map(|p| p.dir().to_path_buf()).collect();
        self.config.pane_modes = self.panes.iter().map(PaneState::mode).collect();
        let multi = |p: usize| self.tab_count(p) > 1;
        self.config.tabs = (0..self.panes.len())
            .map(|p| {
                if multi(p) {
                    self.tab_dirs(p)
                } else {
                    Vec::new()
                }
            })
            .collect();
        self.config.active_tabs = (0..self.panes.len()).map(|p| self.active_tab(p)).collect();
    }

    fn scan_effect(&self, pane: usize) -> Effect {
        let p = &self.panes[pane];
        Effect::Scan {
            pane,
            generation: p.generation(),
            dir: p.dir().to_path_buf(),
            show_hidden: self.config.show_hidden,
            sort: p.sort(),
        }
    }

    fn children_scan(&self, pane: usize, dir: PathBuf) -> Effect {
        let p = &self.panes[pane];
        Effect::ScanChildren {
            pane,
            generation: p.generation(),
            dir,
            show_hidden: self.config.show_hidden,
            sort: p.sort(),
        }
    }

    pub fn tab_count(&self, pane: usize) -> usize {
        self.tabs[pane].stash.len().max(1)
    }

    pub fn active_tab(&self, pane: usize) -> usize {
        self.tabs[pane].current
    }

    /// Folder tiap tab, untuk judul strip tab.
    pub fn tab_dirs(&self, pane: usize) -> Vec<PathBuf> {
        let set = &self.tabs[pane];
        (0..self.tab_count(pane))
            .map(|i| match set.stash.get(i) {
                Some(p) if i != set.current => p.dir().to_path_buf(),
                _ => self.panes[pane].dir().to_path_buf(),
            })
            .collect()
    }

    fn open_tab(&mut self, dir: PathBuf) -> Vec<Effect> {
        let pane = self.active;
        let mut fresh = PaneState::new(dir);
        fresh.set_mode(self.panes[pane].mode());
        let set = &mut self.tabs[pane];
        if set.stash.is_empty() {
            set.stash.push(PaneState::new(PathBuf::new()));
        }
        let at = set.current + 1;
        set.stash.insert(at, fresh);
        self.select_tab(pane, at)
    }

    fn select_tab(&mut self, pane: usize, tab: usize) -> Vec<Effect> {
        if pane >= self.panes.len() {
            return Vec::new();
        }
        self.active = pane;
        let set = &mut self.tabs[pane];
        if tab == set.current || tab >= set.stash.len() {
            return Vec::new();
        }
        let generation = self.panes[pane].generation();
        std::mem::swap(&mut self.panes[pane], &mut set.stash[set.current]);
        std::mem::swap(&mut self.panes[pane], &mut set.stash[tab]);
        set.current = tab;
        self.panes[pane].continue_generation(generation);
        self.show_tab(pane)
    }

    fn close_tab(&mut self, pane: usize, tab: usize) -> Vec<Effect> {
        if pane >= self.panes.len() || tab >= self.tabs[pane].stash.len() {
            return Vec::new();
        }
        let mut fx = Vec::new();
        if tab == self.tabs[pane].current {
            let next = if tab == 0 { 1 } else { tab - 1 };
            fx = self.select_tab(pane, next);
        }
        let set = &mut self.tabs[pane];
        set.stash.remove(tab);
        if tab < set.current {
            set.current -= 1;
        }
        if set.stash.len() == 1 {
            set.stash.clear();
            set.current = 0;
        }
        fx
    }

    fn show_tab(&mut self, pane: usize) -> Vec<Effect> {
        let scan = self.reload(pane);
        let dir = self.panes[pane].dir().to_path_buf();
        vec![
            scan,
            Effect::Watch { pane, dir },
            Effect::ScrollToCursor { pane },
        ]
    }

    fn after_navigation(&self, pane: usize, changed: bool) -> Vec<Effect> {
        if !changed {
            return Vec::new();
        }
        vec![
            self.scan_effect(pane),
            Effect::Watch {
                pane,
                dir: self.panes[pane].dir().to_path_buf(),
            },
        ]
    }

    fn reload(&mut self, pane: usize) -> Effect {
        self.panes[pane].reload();
        self.scan_effect(pane)
    }

    fn reload_all(&mut self) -> Vec<Effect> {
        (0..self.panes.len()).map(|p| self.reload(p)).collect()
    }

    /// Validasi alamat; efek mount, atau notice error bila alamatnya tidak sah.
    fn connect_server(&mut self, text: &str) -> Vec<Effect> {
        match ServerAddr::parse(text) {
            Ok(addr) => {
                let msg = format!("Connecting to {}…", addr.label());
                vec![
                    self.notice(NoticeKind::Info, msg),
                    Effect::MountServer(addr),
                ]
            }
            Err(e) => vec![self.notice(NoticeKind::Error, e)],
        }
    }

    fn notice(&mut self, kind: NoticeKind, text: impl Into<String>) -> Effect {
        let id = self.next_notice;
        self.next_notice += 1;
        self.notices.push(Notice {
            id,
            kind,
            text: text.into(),
        });
        Effect::DismissLater { id, kind }
    }

    fn error_notices(&mut self, errors: &[String]) -> Vec<Effect> {
        const MAX: usize = 3;
        let mut fx: Vec<_> = errors
            .iter()
            .take(MAX)
            .map(|e| self.notice(NoticeKind::Error, e.clone()))
            .collect();
        if errors.len() > MAX {
            let more = format!("…and {} more errors", errors.len() - MAX);
            fx.push(self.notice(NoticeKind::Error, more));
        }
        fx
    }

    fn focus_modal_open(&self) -> bool {
        self.modal.as_ref().is_some_and(Modal::takes_focus)
    }

    fn start_op(&mut self, op: FileOp) -> Vec<Effect> {
        if let Some(busy) = &self.busy {
            let msg = format!("Please wait: {busy}");
            return vec![self.notice(NoticeKind::Info, msg)];
        }
        self.busy = Some(op.progress_label());
        vec![Effect::Run(op)]
    }

    /// Item ini sedang di-cut (ditampilkan redup sampai ditempel).
    pub fn is_cut(&self, path: &Path) -> bool {
        self.clipboard
            .as_ref()
            .is_some_and(|c| c.cut && c.paths.iter().any(|p| p == path))
    }

    /// Tempel ke folder panel aktif. Clipboard Digidaw Finder dipakai jika clipboard sistem masih
    /// berisi file yang sama (atau kosong); jika berisi file lain (mis. disalin di Finder),
    /// file itu yang disalin.
    fn paste(&mut self, pasteboard: Vec<PathBuf>, move_items: bool) -> Vec<Effect> {
        let ours = self
            .clipboard
            .as_ref()
            .filter(|c| pasteboard.is_empty() || c.paths == pasteboard)
            .cloned();
        let (srcs, cut) = match ours {
            Some(c) => (c.paths, c.cut),
            None if !pasteboard.is_empty() => (pasteboard, false),
            None => return vec![self.notice(NoticeKind::Info, "Nothing to paste")],
        };
        let dest = self.active_pane().dir().to_path_buf();
        if !(cut || move_items) {
            return self.start_op(FileOp::Copy { srcs, dest });
        }
        if srcs.iter().all(|p| p.parent() == Some(dest.as_path())) {
            let msg = "The items are already in this folder";
            return vec![self.notice(NoticeKind::Info, msg)];
        }
        let fx = self.start_op(FileOp::Move { srcs, dest });
        // Seperti Finder: setelah dipindah, isi clipboard tidak bisa ditempel lagi.
        if matches!(fx.first(), Some(Effect::Run(_))) {
            self.clipboard = None;
        }
        fx
    }

    fn selection_or_notice(&mut self) -> Result<Vec<PathBuf>, Vec<Effect>> {
        let paths = self.active_pane().selected_paths();
        if paths.is_empty() {
            Err(vec![self.notice(NoticeKind::Info, "Nothing selected")])
        } else {
            Ok(paths)
        }
    }

    /// Terapkan rename/move folder ke history semua panel.
    fn rebase_panes(&mut self, record: &UndoRecord) {
        for t in moved_transfers(record) {
            for p in self
                .panes
                .iter_mut()
                .chain(self.tabs.iter_mut().flat_map(|s| &mut s.stash))
            {
                p.rebase(&t.from, &t.to);
            }
        }
    }

    /// Pilih item hasil operasi di panel yang menampilkan folder induknya.
    fn select_results(&mut self, record: &UndoRecord) {
        let results = result_paths(record);
        for pane in &mut self.panes {
            let mine: Vec<_> = results
                .iter()
                .filter(|r| r.parent() == Some(pane.dir()))
                .cloned()
                .collect();
            if !mine.is_empty() {
                pane.select_after_load(mine);
            }
        }
    }

    pub fn update(&mut self, action: Action) -> Vec<Effect> {
        use Action as A;

        // Saat modal teks terbuka, hanya aksi modal & hasil effect yang diproses.
        let modal_safe = matches!(
            action,
            A::CommitModal(_)
                | A::CloseModal
                | A::DismissNotice(_)
                | A::Notify { .. }
                | A::ScanFinished { .. }
                | A::ChildrenScanned { .. }
                | A::OpFinished { .. }
                | A::RevertFinished { .. }
                | A::Reload { .. }
                | A::VolumesChanged(_)
                | A::EjectFinished { .. }
                | A::ServerMounted { .. }
                | A::GoToQuery(_)
                | A::TrashStatsLoaded { .. }
                | A::TrashEmptied(_)
                | A::GoToSuggestions { .. }
                | A::GoToResolved(_)
                | A::ToggleServerFavorite(_)
                | A::SetICloud(_)
                | A::WorkspaceChecked { .. }
                | A::DropPaths { .. }
                | A::SearchQuery(_)
                | A::SearchNameResults { .. }
                | A::SearchContentResults { .. }
                | A::SearchContentDone { .. }
                | A::SearchMove(_)
                | A::SearchActivate { .. }
                | A::IndexProgress(_)
                | A::HomeLoaded { .. }
                | A::DownloadsPlanned(_)
                | A::CleanScanned { .. }
                | A::UsageScanned(_)
                | A::DevCachesScanned(_)
                | A::ImportFinished { .. }
                | A::LinkPreviewFetched { .. }
                | A::CompareFinished { .. }
                | A::InfoLoaded(_)
                | A::AppsListed { .. }
        );
        if self.focus_modal_open() && !modal_safe {
            return Vec::new();
        }
        if self.view != View::Browser && action == A::OpenMarkdownCursor {
            return Vec::new();
        }
        let action = match self.update_organize(action) {
            Ok(effects) => return effects,
            Err(action) => *action,
        };
        let action = match self.update_dev(action) {
            Ok(effects) => return effects,
            Err(action) => *action,
        };
        let action = match self.update_power(action) {
            Ok(effects) => return effects,
            Err(action) => *action,
        };
        // Di halaman workspace, aksi yang bekerja pada panel tidak berlaku.
        let pane_local = matches!(
            action,
            A::MoveCursor { .. }
                | A::CursorEdge { .. }
                | A::OpenCursor
                | A::SelectAll
                | A::SetViewMode(_)
                | A::MoveHorizontal(_)
                | A::ToggleExpand { .. }
                | A::GoUp
                | A::GoBack
                | A::GoForward
                | A::CopyToOther
                | A::MoveToOther
                | A::CopySelection
                | A::CopyPath
                | A::CutSelection
                | A::Paste { .. }
                | A::TrashSelected
                | A::BeginRename
                | A::BeginNewFolder
                | A::BeginNewFile
                | A::Duplicate
                | A::Compress
                | A::Extract
                | A::OpenWith
                | A::ToggleTag(_)
                | A::NewTab
                | A::OpenInNewTab(_)
                | A::CloseActiveTab
                | A::CycleTab(_)
                | A::TogglePeek
                | A::GetInfo
                | A::TypeSelect(_)
                | A::SelectBand { .. }
                | A::FocusOtherPane
        );
        if self.view != View::Browser && pane_local {
            return Vec::new();
        }

        match action {
            A::FocusPane(p) if p < self.panes.len() => {
                self.active = p;
                Vec::new()
            }
            A::FocusPane(_) => Vec::new(),
            A::GetInfo => match self.active_pane().cursor_node() {
                Some(n) => vec![Effect::LoadInfo(n.path.clone())],
                None => vec![self.notice(NoticeKind::Info, "Select an item first")],
            },
            A::InfoLoaded(Ok(info)) => {
                if self.modal.is_none() {
                    self.modal = Some(Modal::Info(info));
                }
                Vec::new()
            }
            A::InfoLoaded(Err(e)) => {
                vec![self.notice(NoticeKind::Error, format!("Cannot read info: {e}"))]
            }
            A::TypeSelect(text) => {
                let pane = self.active;
                if self.panes[pane].type_select(&text) {
                    vec![Effect::ScrollToCursor { pane }]
                } else {
                    Vec::new()
                }
            }
            A::SelectBand {
                pane,
                indices,
                keep,
            } => {
                if pane < self.panes.len() {
                    self.active = pane;
                    self.panes[pane].select_band(&indices, &keep);
                }
                Vec::new()
            }
            A::ResizeColumn { column, width } => {
                let width = width.clamp(*COLUMN_WIDTHS.start(), *COLUMN_WIDTHS.end());
                for c in &mut self.config.list_columns {
                    if c.kind == column {
                        c.width = width;
                    }
                }
                Vec::new()
            }
            A::ReorderColumn { column, before } => {
                let mut cols = normalize_columns(&self.config.list_columns);
                let at = |c: &[ListColumn], k| c.iter().position(|x| x.kind == k);
                let (Some(from), Some(to)) = (at(&cols, column), at(&cols, before)) else {
                    return Vec::new();
                };
                let moved = cols.remove(from);
                cols.insert(to, moved);
                self.config.list_columns = cols;
                vec![Effect::SaveConfig]
            }
            A::SaveColumns => vec![Effect::SaveConfig],
            A::FocusOtherPane => {
                self.active = self.other();
                Vec::new()
            }
            A::Navigate { pane, path } => {
                if pane >= self.panes.len() {
                    return Vec::new();
                }
                self.view = View::Browser;
                self.active = pane;
                let changed = self.panes[pane].navigate(path);
                self.after_navigation(pane, changed)
            }
            A::NavigateActive(path) => self.update(A::Navigate {
                pane: self.active,
                path,
            }),
            A::OpenCursor => {
                let Some(node) = self.active_pane().cursor_node().cloned() else {
                    return Vec::new();
                };
                if node.is_navigable() {
                    let pane = self.active;
                    let changed = self.panes[pane].navigate(node.path);
                    self.after_navigation(pane, changed)
                } else {
                    vec![Effect::Open(node.path)]
                }
            }
            A::OpenAt { pane, ix } => {
                if pane >= self.panes.len() {
                    return Vec::new();
                }
                self.active = pane;
                self.panes[pane].click(ix, SelectMode::Replace);
                self.update(A::OpenCursor)
            }
            A::GoUp => {
                let pane = self.active;
                let changed = self.panes[pane].go_up();
                self.after_navigation(pane, changed)
            }
            A::GoBack => {
                let pane = self.active;
                let changed = self.panes[pane].go_back();
                self.after_navigation(pane, changed)
            }
            A::GoForward => {
                let pane = self.active;
                let changed = self.panes[pane].go_forward();
                self.after_navigation(pane, changed)
            }
            A::Reload { pane } if pane < self.panes.len() => vec![self.reload(pane)],
            A::Reload { .. } => Vec::new(),
            A::MoveCursor { delta, extend } => {
                let pane = self.active;
                self.panes[pane].move_cursor(delta, extend);
                vec![Effect::ScrollToCursor { pane }]
            }
            A::CursorEdge { end, extend } => {
                let pane = self.active;
                self.panes[pane].move_to_edge(end, extend);
                vec![Effect::ScrollToCursor { pane }]
            }
            A::Click { pane, ix, mode } => {
                if pane < self.panes.len() {
                    self.active = pane;
                    self.panes[pane].click(ix, mode);
                }
                Vec::new()
            }
            A::SetViewMode(mode) => {
                let pane = self.active;
                self.panes[pane].set_mode(mode);
                self.remember_panes();
                vec![Effect::SaveConfig, Effect::ScrollToCursor { pane }]
            }
            A::MoveHorizontal(delta) => {
                let pane = self.active;
                match self.panes[pane].mode() {
                    ViewMode::List => {
                        let p = &mut self.panes[pane];
                        let Some(ix) = p.cursor() else {
                            return Vec::new();
                        };
                        if delta < 0 {
                            p.collapse(ix);
                            return vec![Effect::ScrollToCursor { pane }];
                        }
                        let is_dir = p.cursor_node().is_some_and(|n| n.is_dir);
                        let open = p.cursor_node().is_some_and(|n| p.is_expanded(&n.path));
                        if open {
                            // Sudah terbuka: masuk ke anak pertama.
                            if p.depth(ix + 1) > p.depth(ix) {
                                p.move_cursor(1, false);
                            }
                            vec![Effect::ScrollToCursor { pane }]
                        } else if is_dir {
                            match p.expand(ix) {
                                Some(dir) => vec![self.children_scan(pane, dir)],
                                None => Vec::new(),
                            }
                        } else {
                            Vec::new()
                        }
                    }
                    ViewMode::Icons | ViewMode::Gallery => {
                        self.panes[pane].move_cursor(delta, false);
                        vec![Effect::ScrollToCursor { pane }]
                    }
                    ViewMode::Columns if delta < 0 => {
                        let changed = self.panes[pane].go_up();
                        self.after_navigation(pane, changed)
                    }
                    ViewMode::Columns => match self.active_pane().cursor_node() {
                        Some(n) if n.is_navigable() => {
                            let path = n.path.clone();
                            let changed = self.panes[pane].navigate(path);
                            self.after_navigation(pane, changed)
                        }
                        _ => Vec::new(),
                    },
                }
            }
            A::SelectAll => {
                let pane = self.active;
                self.panes[pane].select_all();
                Vec::new()
            }
            A::SortBy { pane, key } => {
                if pane < self.panes.len() {
                    self.panes[pane].sort_by(key);
                    return vec![Effect::ScrollToCursor { pane }];
                }
                Vec::new()
            }
            A::CopyToOther | A::MoveToOther => {
                if self.panes.len() < 2 {
                    let msg = "Open a second pane to copy or move between panes";
                    return vec![self.notice(NoticeKind::Info, msg)];
                }
                let srcs = match self.selection_or_notice() {
                    Ok(s) => s,
                    Err(fx) => return fx,
                };
                let dest = self.panes[self.other()].dir().to_path_buf();
                if matches!(action, A::MoveToOther) {
                    if dest == self.active_pane().dir() {
                        let msg = "Both panes show the same folder";
                        return vec![self.notice(NoticeKind::Info, msg)];
                    }
                    self.start_op(FileOp::Move { srcs, dest })
                } else {
                    self.start_op(FileOp::Copy { srcs, dest })
                }
            }
            A::CopyPath => {
                let pane = self.active_pane();
                let mut paths = pane.selected_paths();
                if paths.is_empty() {
                    paths.push(pane.dir().to_path_buf());
                }
                let text: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
                vec![
                    Effect::CopyText(text.join("\n")),
                    self.notice(NoticeKind::Info, "Path copied"),
                ]
            }
            A::CopySelection | A::CutSelection => {
                let paths = match self.selection_or_notice() {
                    Ok(s) => s,
                    Err(fx) => return fx,
                };
                let cut = action == A::CutSelection;
                let n = paths.len();
                let what = if n == 1 {
                    "1 item".to_string()
                } else {
                    format!("{n} items")
                };
                let msg = if cut {
                    format!("Cut {what}. Paste with ⌘V to move")
                } else {
                    format!("Copied {what}")
                };
                self.clipboard = Some(FileClipboard {
                    paths: paths.clone(),
                    cut,
                });
                vec![
                    Effect::WritePasteboard(paths),
                    self.notice(NoticeKind::Info, msg),
                ]
            }
            A::Paste {
                pasteboard,
                move_items,
            } => self.paste(pasteboard, move_items),
            A::TrashSelected => match self.selection_or_notice() {
                Ok(paths) => self.start_op(FileOp::Trash { paths }),
                Err(fx) => fx,
            },
            A::BeginRename => {
                let pane = self.active_pane();
                let selected = pane.selected_paths();
                if selected.len() > 1 {
                    return self.begin_batch_rename(&selected);
                }
                let target = match selected.as_slice() {
                    [one] => pane.nodes().iter().find(|n| &n.path == one).cloned(),
                    _ => pane.cursor_node().cloned(),
                };
                match target {
                    Some(n) => {
                        self.modal = Some(Modal::Rename {
                            path: n.path,
                            original: n.name,
                        });
                        Vec::new()
                    }
                    None => vec![self.notice(NoticeKind::Info, "Select one item to rename")],
                }
            }
            A::BeginNewFile => {
                let pane = self.active_pane();
                let taken = |name: &str| pane.listing().iter().any(|n| n.name == name);
                let suggested = std::iter::once("untitled.txt".to_string())
                    .chain((2..).map(|i| format!("untitled {i}.txt")))
                    .find(|n| !taken(n))
                    .unwrap_or_else(|| "untitled.txt".into());
                self.modal = Some(Modal::NewFile {
                    dir: pane.dir().to_path_buf(),
                    suggested,
                });
                Vec::new()
            }
            A::Duplicate => match self.selection_or_notice() {
                Ok(paths) => self.start_op(FileOp::Duplicate { paths }),
                Err(fx) => fx,
            },
            A::Compress => match self.selection_or_notice() {
                Ok(paths) => self.start_op(FileOp::Compress { paths }),
                Err(fx) => fx,
            },
            A::Extract => match self.active_pane().cursor_node() {
                Some(n) if n.kind == FileKind::Archive => {
                    let archive = n.path.clone();
                    self.start_op(FileOp::Extract { archive })
                }
                _ => vec![self.notice(NoticeKind::Info, "Select an archive")],
            },
            A::OpenWith => match self.active_pane().cursor_node() {
                Some(n) => vec![Effect::OpenWith(n.path.clone())],
                None => vec![self.notice(NoticeKind::Info, "Select a file first")],
            },
            A::AppsListed { path, apps } => {
                if self.modal.is_none() {
                    self.modal = Some(Modal::OpenWith { path, apps });
                }
                Vec::new()
            }
            A::ToggleTag(tag) => match self.selection_or_notice() {
                Ok(paths) => vec![Effect::ToggleTag { paths, tag }],
                Err(fx) => fx,
            },
            A::NewTab => {
                let dir = self.active_pane().dir().to_path_buf();
                self.open_tab(dir)
            }
            A::OpenInNewTab(dir) => self.open_tab(dir),
            A::SelectTab { pane, tab } => self.select_tab(pane, tab),
            A::CloseTab { pane, tab } => self.close_tab(pane, tab),
            A::CloseActiveTab => {
                let pane = self.active;
                self.close_tab(pane, self.active_tab(pane))
            }
            A::CycleTab(step) => {
                let pane = self.active;
                let count = self.tab_count(pane) as isize;
                let next = (self.active_tab(pane) as isize + step).rem_euclid(count);
                self.select_tab(pane, next as usize)
            }
            A::BeginNewFolder => {
                let pane = self.active_pane();
                let taken = |name: &str| pane.listing().iter().any(|n| n.name == name);
                let suggested = std::iter::once(UNTITLED_FOLDER.to_string())
                    .chain((2..).map(|i| format!("{UNTITLED_FOLDER} {i}")))
                    .find(|n| !taken(n))
                    .unwrap_or_else(|| UNTITLED_FOLDER.into());
                self.modal = Some(Modal::NewFolder {
                    dir: pane.dir().to_path_buf(),
                    suggested,
                });
                Vec::new()
            }
            A::CommitModal(text) => self.commit_modal(text),
            A::ShowContextMenu { pane, item } => {
                let menu = ContextMenu { pane, item };
                if pane < self.panes.len() {
                    self.active = pane;
                }
                menu.select_before_show(self);
                self.context_menu = Some(menu);
                Vec::new()
            }
            A::CloseContextMenu => {
                self.context_menu = None;
                Vec::new()
            }
            A::CloseModal => match self.modal.take() {
                Some(Modal::Search) => vec![Effect::CancelSearch],
                Some(_) => Vec::new(),
                None => {
                    // Esc dengan modal kosong menutup context menu bila terbuka.
                    self.context_menu = None;
                    if self.view != View::Browser {
                        self.view = View::Browser;
                    }
                    Vec::new()
                }
            },
            A::OpenSearch => {
                self.context_menu = None;
                self.modal = Some(Modal::Search);
                self.search = SearchState::new(self.active_pane().dir().to_path_buf());
                vec![Effect::CancelSearch]
            }
            A::TogglePeek => {
                if self.modal == Some(Modal::Peek) {
                    self.modal = None;
                } else if self.active_pane().cursor_node().is_some() {
                    self.modal = Some(Modal::Peek);
                }
                Vec::new()
            }
            A::Undo | A::Redo => {
                let direction = if action == A::Undo {
                    Direction::Undo
                } else {
                    Direction::Redo
                };
                if let Some(busy) = &self.busy {
                    let msg = format!("Please wait: {busy}");
                    return vec![self.notice(NoticeKind::Info, msg)];
                }
                match self.undo.take(direction) {
                    Some(entry) => {
                        let verb = if direction == Direction::Undo {
                            "Undoing"
                        } else {
                            "Redoing"
                        };
                        self.busy = Some(format!("{verb} {}…", entry.label));
                        vec![Effect::Revert { direction, entry }]
                    }
                    None => {
                        let msg = if direction == Direction::Undo {
                            "Nothing to undo"
                        } else {
                            "Nothing to redo"
                        };
                        vec![self.notice(NoticeKind::Info, msg)]
                    }
                }
            }
            A::ToggleHidden => {
                self.config.show_hidden = !self.config.show_hidden;
                let mut fx = self.reload_all();
                fx.push(Effect::SaveConfig);
                fx
            }
            A::SidebarAdd(path) => {
                if self.config.add_sidebar_item(&path) {
                    vec![Effect::SaveConfig]
                } else {
                    Vec::new()
                }
            }
            A::SidebarRemove(ix) => match self.config.remove_sidebar_item(ix) {
                Some(_) => vec![Effect::SaveConfig],
                None => Vec::new(),
            },
            A::SidebarMove { from, to } => {
                if from != to && self.config.move_sidebar_item(from, to) {
                    vec![Effect::SaveConfig]
                } else {
                    Vec::new()
                }
            }
            A::DismissNotice(id) => {
                self.notices.retain(|n| n.id != id);
                Vec::new()
            }
            A::Notify { kind, text } => vec![self.notice(kind, text)],
            A::ScanFinished {
                pane,
                generation,
                result,
            } => {
                let Some(p) = self.panes.get_mut(pane) else {
                    return Vec::new();
                };
                let applied = match result {
                    Ok(nodes) => p.apply_listing(generation, nodes),
                    Err(msg) => p.fail_listing(generation, msg),
                };
                // Peek ikut kursor; tutup jika tidak ada lagi yang bisa dilihat.
                if self.modal == Some(Modal::Peek) && self.active_pane().cursor_node().is_none() {
                    self.modal = None;
                }
                if applied {
                    // Folder yang terbuka di tree ikut dibaca ulang.
                    let dirs = self.panes[pane].expanded_dirs();
                    let mut fx: Vec<Effect> = dirs
                        .into_iter()
                        .map(|d| self.children_scan(pane, d))
                        .collect();
                    fx.push(Effect::ScrollToCursor { pane });
                    fx
                } else {
                    Vec::new()
                }
            }
            A::ChildrenScanned {
                pane,
                generation,
                dir,
                result,
            } => {
                if let Some(p) = self.panes.get_mut(pane) {
                    p.apply_children(generation, &dir, result);
                }
                Vec::new()
            }
            A::ToggleExpand { pane, ix } => {
                if pane >= self.panes.len() {
                    return Vec::new();
                }
                self.active = pane;
                match self.panes[pane].toggle_expanded(ix) {
                    Some(dir) => vec![self.children_scan(pane, dir)],
                    None => Vec::new(),
                }
            }
            A::OpFinished { op: _, result } => {
                self.busy = None;
                let mut fx = Vec::new();
                if let Some(record) = result.record {
                    self.rebase_panes(&record);
                    self.select_results(&record);
                    self.undo.push(record);
                }
                fx.extend(self.error_notices(&result.errors));
                fx.extend(self.reload_all());
                fx.extend(self.refresh_cleanup_view());
                fx
            }
            A::RevertFinished {
                direction,
                label,
                record,
                errors,
            } => {
                self.busy = None;
                let mut fx = Vec::new();
                if let Some(r) = &record {
                    self.rebase_panes(r);
                    self.select_results(r);
                    let verb = if direction == Direction::Undo {
                        "Undid"
                    } else {
                        "Redid"
                    };
                    fx.push(self.notice(NoticeKind::Info, format!("{verb} {label}")));
                }
                self.undo.finish(direction, label, record);
                fx.extend(self.error_notices(&errors));
                fx.extend(self.reload_all());
                fx.extend(self.refresh_cleanup_view());
                fx
            }
            // Sudah ditangani di `update_organize`.
            _ => Vec::new(),
        }
    }

    /// Ubah jumlah panel sesuai layout. Panel baru membuka folder panel aktif.
    fn set_layout(&mut self, kind: LayoutKind) -> Vec<Effect> {
        let count = kind.pane_count();
        self.config.layout = kind;
        let mut fx = Vec::new();
        if count < self.panes.len() {
            self.panes.truncate(count);
            self.active = self.active.min(count - 1);
        }
        while self.panes.len() < count {
            let dir = self.active_pane().dir().to_path_buf();
            self.panes.push(PaneState::new(dir));
            let pane = self.panes.len() - 1;
            fx.extend(self.after_navigation(pane, true));
        }
        fx.push(Effect::PanesResized { count });
        fx
    }

    fn show_workspace(&mut self, ix: usize) -> Vec<Effect> {
        let Some(ws) = self.config.workspaces.get(ix) else {
            return Vec::new();
        };
        let paths = ws.items.iter().map(|i| i.path.clone()).collect();
        self.view = View::Workspace(ix);
        self.workspace_status.clear();
        vec![Effect::CheckWorkspace {
            workspace: ix,
            paths,
        }]
    }

    fn recheck_workspace(&mut self) -> Vec<Effect> {
        match self.view {
            View::Workspace(ix) => self.show_workspace(ix),
            _ => Vec::new(),
        }
    }

    /// Aksi Tahap 2–3 (layout, workspace, lokasi, drop shelf, pencarian, home).
    /// `Err` = bukan salah satunya.
    fn update_organize(&mut self, action: Action) -> Result<Vec<Effect>, Box<Action>> {
        use Action as A;
        let fx = match action {
            A::SetLayout(kind) => {
                let mut fx = self.set_layout(kind);
                fx.push(Effect::SaveConfig);
                fx
            }
            A::BeginSaveLayout => {
                let n = self.config.layouts.len() + 1;
                self.modal = Some(Modal::SaveLayout {
                    suggested: format!("Layout {n}"),
                });
                Vec::new()
            }
            A::ApplyLayout(ix) => {
                let Some(saved) = self.config.layouts.get(ix).cloned() else {
                    return Ok(Vec::new());
                };
                self.view = View::Browser;
                let mut fx = self.set_layout(saved.kind);
                for (pane, dir) in saved.panes.into_iter().enumerate().take(self.panes.len()) {
                    let changed = self.panes[pane].navigate(dir);
                    fx.extend(self.after_navigation(pane, changed));
                }
                fx.push(Effect::SaveConfig);
                fx
            }
            A::DeleteLayout(ix) => {
                if ix < self.config.layouts.len() {
                    self.config.layouts.remove(ix);
                    vec![Effect::SaveConfig]
                } else {
                    Vec::new()
                }
            }
            A::ShowBrowser => {
                self.view = View::Browser;
                Vec::new()
            }
            A::ShowWorkspace(ix) => self.show_workspace(ix),
            A::BeginNewWorkspace => {
                let n = self.config.workspaces.len() + 1;
                self.modal = Some(Modal::NewWorkspace {
                    suggested: format!("Workspace {n}"),
                });
                Vec::new()
            }
            A::BeginDeleteWorkspace(ix) => {
                if let Some(ws) = self.config.workspaces.get(ix) {
                    self.modal = Some(Modal::ConfirmDeleteWorkspace {
                        index: ix,
                        name: ws.name.clone(),
                    });
                }
                Vec::new()
            }
            A::AddToWorkspace { workspace, paths } => {
                let Some(ws) = self.config.workspaces.get_mut(workspace) else {
                    return Ok(Vec::new());
                };
                let added = ws.add(paths);
                let name = ws.name.clone();
                if added == 0 {
                    return Ok(vec![
                        self.notice(NoticeKind::Info, "Already in this workspace"),
                    ]);
                }
                let what = if added == 1 {
                    "1 item".into()
                } else {
                    format!("{added} items")
                };
                let mut fx = vec![
                    Effect::SaveConfig,
                    self.notice(NoticeKind::Info, format!("Added {what} to “{name}”")),
                ];
                if self.view == View::Workspace(workspace) {
                    fx.extend(self.recheck_workspace());
                }
                fx
            }
            A::AddSelectionToWorkspace(ws) => {
                let mut paths = self.active_pane().selected_paths();
                if paths.is_empty() {
                    paths.push(self.active_pane().dir().to_path_buf());
                }
                return self.update_organize(A::AddToWorkspace {
                    workspace: ws,
                    paths,
                });
            }
            A::RemoveWorkspaceItem { workspace, item } => {
                let removed = self
                    .config
                    .workspaces
                    .get_mut(workspace)
                    .and_then(|w| w.remove(item));
                if removed.is_none() {
                    return Ok(Vec::new());
                }
                if self.view == View::Workspace(workspace) && item < self.workspace_status.len() {
                    self.workspace_status.remove(item);
                }
                vec![Effect::SaveConfig]
            }
            A::OpenWorkspaceItem { workspace, item } => {
                let Some(entry) = self
                    .config
                    .workspaces
                    .get(workspace)
                    .and_then(|w| w.items.get(item))
                    .cloned()
                else {
                    return Ok(Vec::new());
                };
                let status = self.workspace_status.get(item).cloned();
                match status {
                    Some(ItemStatus::VolumeMissing(v)) => {
                        let msg = format!("Connect “{v}” to open {}", entry.name());
                        vec![self.notice(NoticeKind::Info, msg)]
                    }
                    Some(ItemStatus::Missing) => {
                        let msg = format!("{} is no longer at its saved location", entry.name());
                        vec![self.notice(NoticeKind::Error, msg)]
                    }
                    Some(ItemStatus::Available { is_dir: false }) => {
                        // File: tampilkan di folder induknya dengan file terpilih.
                        let Some(parent) = entry.path.parent().map(Path::to_path_buf) else {
                            return Ok(Vec::new());
                        };
                        self.view = View::Browser;
                        let pane = self.active;
                        let changed = self.panes[pane].navigate(parent);
                        self.panes[pane].select_after_load(vec![entry.path]);
                        if changed {
                            self.after_navigation(pane, true)
                        } else {
                            vec![self.reload(pane)]
                        }
                    }
                    _ => {
                        self.view = View::Browser;
                        let pane = self.active;
                        let changed = self.panes[pane].navigate(entry.path);
                        self.after_navigation(pane, changed)
                    }
                }
            }
            A::WorkspaceChecked {
                workspace,
                statuses,
            } => {
                if self.view == View::Workspace(workspace) {
                    self.workspace_status = statuses;
                }
                Vec::new()
            }
            A::VolumesChanged(volumes) => {
                if volumes == self.volumes {
                    return Ok(Vec::new());
                }
                let gone: Vec<_> = self
                    .volumes
                    .iter()
                    .filter(|v| !volumes.contains(v))
                    .map(|v| v.path.clone())
                    .collect();
                self.volumes = volumes;
                let mut fx = Vec::new();
                for pane in 0..self.panes.len() {
                    if gone.iter().any(|g| self.panes[pane].dir().starts_with(g)) {
                        fx.push(self.reload(pane));
                    }
                }
                fx.extend(self.recheck_workspace());
                fx
            }
            A::EjectVolume(path) => {
                let Some(vol) = self.volumes.iter().find(|v| v.path == path).cloned() else {
                    return Ok(Vec::new());
                };
                // Panel yang membuka isi volume pindah ke Home dulu, agar Digidaw Finder sendiri tidak
                // menahan volume (scan & watcher).
                let mut fx = Vec::new();
                for pane in 0..self.panes.len() {
                    if self.panes[pane].dir().starts_with(&vol.path) {
                        let home = self.home.clone();
                        let changed = self.panes[pane].navigate(home);
                        fx.extend(self.after_navigation(pane, changed));
                    }
                }
                let msg = format!("Ejecting “{}”…", vol.name);
                fx.push(self.notice(NoticeKind::Info, msg));
                fx.push(Effect::Eject {
                    path: vol.path,
                    name: vol.name,
                });
                fx
            }
            A::ShowTrash => {
                let dir = user_trash(&self.home);
                self.update(A::NavigateActive(dir))
            }
            A::BeginEmptyTrash => vec![Effect::TrashStats(user_trash(&self.home))],
            A::TrashStatsLoaded { dir, result } => match result {
                Err(e) => {
                    let msg = format!(
                        "Could not read the Trash: {e}. Digidaw Finder may need Full Disk Access."
                    );
                    vec![self.notice(NoticeKind::Error, msg)]
                }
                Ok(s) if s.count == 0 => vec![self.notice(NoticeKind::Info, "The Trash is empty")],
                Ok(s) => {
                    if self.modal.is_none() {
                        self.modal = Some(Modal::ConfirmEmptyTrash {
                            dir,
                            count: s.count,
                            bytes: s.bytes,
                        });
                    }
                    Vec::new()
                }
            },
            A::TrashEmptied(result) => {
                let mut fx = match result {
                    Err(e) => vec![
                        self.notice(NoticeKind::Error, format!("Could not empty the Trash: {e}")),
                    ],
                    Ok(done) if done.failed.is_empty() => {
                        let msg = format!("Emptied the Trash ({} items)", done.count);
                        vec![self.notice(NoticeKind::Info, msg)]
                    }
                    Ok(done) => {
                        let msg = format!(
                            "Emptied {} items, but {} could not be deleted (first: {})",
                            done.count,
                            done.failed.len(),
                            done.failed[0]
                        );
                        vec![self.notice(NoticeKind::Error, msg)]
                    }
                };
                let trash = user_trash(&self.home);
                for pane in 0..self.panes.len() {
                    if self.panes[pane].dir().starts_with(&trash) {
                        fx.push(self.reload(pane));
                    }
                }
                fx
            }
            A::BeginGoToFolder => {
                self.goto = GoToState::default();
                self.modal = Some(Modal::GoToFolder);
                Vec::new()
            }
            A::GoToQuery(text) => {
                if self.modal != Some(Modal::GoToFolder) || text == self.goto.text {
                    return Ok(Vec::new());
                }
                let g = &mut self.goto;
                g.generation += 1;
                g.text = text.clone();
                g.items.clear();
                g.selected = None;
                vec![Effect::CompleteGoTo {
                    generation: g.generation,
                    text,
                    home: self.home.clone(),
                    cwd: self.active_pane().dir().to_path_buf(),
                }]
            }
            A::GoToSuggestions { generation, items } => {
                if generation == self.goto.generation {
                    self.goto.items = items;
                }
                Vec::new()
            }
            A::GoToResolved(result) => match result {
                Ok(dir) => {
                    self.modal = None;
                    self.update(A::NavigateActive(dir))
                }
                Err(e) => vec![self.notice(NoticeKind::Error, e)],
            },
            A::BeginConnectServer => {
                self.modal = Some(Modal::ConnectServer);
                Vec::new()
            }
            A::ConnectServer(text) => self.connect_server(&text),
            A::ServerMounted { url, result } => match result {
                Err(e) => {
                    let label = ServerAddr::parse(&url).map_or(url, |a| a.label());
                    let msg = format!("Could not connect to {label}: {e}");
                    vec![self.notice(NoticeKind::Error, msg)]
                }
                Ok(path) => {
                    let recent = &mut self.config.recent_servers;
                    recent.retain(|u| *u != url);
                    recent.insert(0, url);
                    recent.truncate(MAX_RECENT_SERVERS);
                    let mut fx = vec![Effect::SaveConfig];
                    fx.extend(self.update(A::NavigateActive(path)));
                    fx
                }
            },
            A::ToggleServerFavorite(text) => {
                let Ok(addr) = ServerAddr::parse(&text) else {
                    return Ok(Vec::new());
                };
                let url = addr.url();
                match self.config.servers.iter().position(|s| s.url == url) {
                    Some(ix) => {
                        self.config.servers.remove(ix);
                    }
                    None => self.config.servers.push(Server {
                        name: addr.label(),
                        url,
                    }),
                }
                vec![Effect::SaveConfig]
            }
            A::RemoveServer(ix) => {
                if ix < self.config.servers.len() {
                    self.config.servers.remove(ix);
                    return Ok(vec![Effect::SaveConfig]);
                }
                Vec::new()
            }
            A::EjectFinished { path, name, error } => match error {
                None => {
                    self.volumes.retain(|v| v.path != path);
                    let mut fx = vec![self.notice(NoticeKind::Info, format!("Ejected “{name}”"))];
                    fx.extend(self.recheck_workspace());
                    fx
                }
                Some(e) => {
                    let msg = format!("Could not eject “{name}”: {e}");
                    vec![self.notice(NoticeKind::Error, msg)]
                }
            },
            A::SetICloud(path) => {
                self.icloud = path;
                Vec::new()
            }
            A::PinToShelf(path) => {
                if self.config.shelf.contains(&path) {
                    return Ok(Vec::new());
                }
                self.config.shelf.push(path);
                let mut fx = vec![Effect::SaveConfig];
                if !self.shelf_open {
                    self.shelf_open = true;
                    fx.push(Effect::ShowShelf(true));
                }
                fx
            }
            A::UnpinShelf(ix) => {
                if ix < self.config.shelf.len() {
                    self.config.shelf.remove(ix);
                    vec![Effect::SaveConfig]
                } else {
                    Vec::new()
                }
            }
            A::ToggleShelf => {
                self.shelf_open = !self.shelf_open;
                vec![Effect::ShowShelf(self.shelf_open)]
            }
            A::DropPaths { paths, dest, mode } => {
                // Menjatuhkan item ke folder tempatnya sendiri tidak melakukan apa-apa.
                let srcs: Vec<_> = paths
                    .into_iter()
                    .filter(|p| p.parent() != Some(dest.as_path()) && *p != dest)
                    .collect();
                if srcs.is_empty() {
                    return Ok(Vec::new());
                }
                match mode {
                    DropMode::Copy => self.start_op(FileOp::Copy { srcs, dest }),
                    DropMode::Move => self.start_op(FileOp::Move { srcs, dest }),
                }
            }
            A::SearchQuery(query) => {
                if self.modal != Some(Modal::Search) || query == self.search.query {
                    return Ok(Vec::new());
                }
                let s = &mut self.search;
                s.generation += 1;
                s.query = query.clone();
                s.folders.clear();
                s.files.clear();
                s.content.clear();
                s.name_total = 0;
                s.selected = 0;
                let q = query.trim().to_string();
                let mut fx = vec![Effect::CancelSearch];
                s.names_done = q.is_empty();
                s.content_done = q.chars().count() < CONTENT_MIN_CHARS;
                if !q.is_empty() {
                    fx.push(Effect::SearchNames {
                        generation: s.generation,
                        query: q.clone(),
                    });
                }
                if !s.content_done {
                    fx.push(Effect::SearchContent {
                        generation: s.generation,
                        query: q,
                        root: s.scope.clone(),
                    });
                }
                fx
            }
            A::SearchNameResults {
                generation,
                folders,
                files,
                total,
            } => {
                let s = &mut self.search;
                if generation == s.generation {
                    s.folders = folders;
                    s.files = files;
                    s.name_total = total;
                    s.names_done = true;
                }
                Vec::new()
            }
            A::SearchContentResults { generation, hits } => {
                let s = &mut self.search;
                if generation == s.generation {
                    s.content.extend(hits);
                }
                Vec::new()
            }
            A::SearchContentDone { generation } => {
                if generation == self.search.generation {
                    self.search.content_done = true;
                }
                Vec::new()
            }
            A::SearchMove(delta) => {
                if self.modal == Some(Modal::GoToFolder) {
                    self.goto.step(delta);
                } else {
                    self.search.move_selection(delta);
                }
                Vec::new()
            }
            A::SearchActivate { index, with_system } => self.activate_search(index, with_system),
            A::IndexProgress(status) => {
                self.index_status = status;
                Vec::new()
            }
            A::ShowHome => {
                self.view = View::Home;
                vec![Effect::LoadHome]
            }
            A::Reveal(path) => self.reveal(path),
            A::OpenPath(path) => vec![Effect::Open(path)],
            A::HomeLoaded { recent, disk } => {
                self.recent = recent;
                self.disk = disk;
                Vec::new()
            }
            A::ShowSmartDownloads => {
                self.view = View::SmartDownloads;
                self.plan_downloads()
            }
            A::DownloadsPlanned(items) => {
                self.downloads = items;
                self.downloads_loading = false;
                Vec::new()
            }
            A::ToggleDownload(ix) => {
                if let Some(item) = self.downloads.get_mut(ix) {
                    item.selected = !item.selected;
                }
                Vec::new()
            }
            A::SelectAllDownloads(on) => {
                self.downloads.iter_mut().for_each(|i| i.selected = on);
                Vec::new()
            }
            A::OrganizeDownloads => {
                let moves: Vec<_> = self
                    .downloads
                    .iter()
                    .filter(|i| i.selected)
                    .map(|i| (i.path.clone(), i.dest_dir.clone()))
                    .collect();
                if moves.is_empty() {
                    return Ok(vec![self.notice(NoticeKind::Info, "Nothing selected")]);
                }
                self.start_op(FileOp::Organize { moves })
            }
            A::ShowSmartClean => {
                self.view = View::SmartClean;
                self.clean_loading = true;
                self.usage_loading = true;
                vec![Effect::ScanClean, Effect::ScanUsage]
            }
            A::CleanScanned {
                suggestions,
                full_disk_access,
            } => {
                // Pertahankan pilihan pengguna; saran baru "Safe to clear" dipilih otomatis.
                let known: HashSet<_> = self.clean.iter().map(|s| s.id.clone()).collect();
                for s in &suggestions {
                    if !known.contains(&s.id)
                        && s.category == CleanCategory::SafeToClear
                        && !s.needs_full_disk_access
                    {
                        self.clean_selected.insert(s.id.clone());
                    }
                }
                self.clean_selected
                    .retain(|id| suggestions.iter().any(|s| &s.id == id));
                self.clean = suggestions;
                self.full_disk_access = Some(full_disk_access);
                self.clean_loading = false;
                Vec::new()
            }
            A::UsageScanned(usage) => {
                self.usage = usage;
                self.usage_loading = false;
                Vec::new()
            }
            A::ToggleSuggestion(id) => {
                if !self.clean_selected.remove(&id) {
                    self.clean_selected.insert(id);
                }
                Vec::new()
            }
            A::CleanSelected => {
                // Satu file bisa muncul di dua saran (mis. installer yang juga duplikat).
                let mut seen = HashSet::new();
                let paths: Vec<PathBuf> = self
                    .clean
                    .iter()
                    .filter(|s| self.clean_selected.contains(&s.id))
                    .flat_map(|s| s.paths.iter().cloned())
                    .filter(|p| seen.insert(p.clone()))
                    .collect();
                if paths.is_empty() {
                    return Ok(vec![self.notice(NoticeKind::Info, "Nothing selected")]);
                }
                self.start_op(FileOp::Trash { paths })
            }
            A::OpenFullDiskAccessSettings => vec![Effect::OpenUrl(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles".into(),
            )],
            A::ShowAboutMac => {
                self.view = View::AboutMac;
                vec![Effect::LoadAbout]
            }
            other => return Err(Box::new(other)),
        };
        Ok(fx)
    }

    /// Buka hasil pencarian: folder → buka di panel aktif; file → tampilkan di folder induknya
    /// (terpilih), atau buka dengan aplikasi bawaan jika `with_system`.
    fn activate_search(&mut self, index: Option<usize>, with_system: bool) -> Vec<Effect> {
        if self.modal != Some(Modal::Search) {
            return Vec::new();
        }
        let ix = index.unwrap_or(self.search.selected);
        let target = self
            .search
            .items()
            .into_iter()
            .nth(ix)
            .map(|item| match item {
                SearchItem::Folder(h) => (h.path.clone(), true),
                SearchItem::File(h) => (h.path.clone(), false),
                SearchItem::Content(c) => (c.path.clone(), false),
            });
        let Some((path, is_dir)) = target else {
            return Vec::new();
        };
        self.modal = None;
        let mut fx = vec![Effect::CancelSearch];
        if !is_dir && with_system {
            fx.push(Effect::Open(path));
            return fx;
        }
        if is_dir {
            self.view = View::Browser;
            let pane = self.active;
            let changed = self.panes[pane].navigate(path);
            fx.extend(self.after_navigation(pane, changed));
        } else {
            fx.extend(self.reveal(path));
        }
        fx
    }

    /// Buka folder induk `path` di panel aktif dengan `path` terpilih.
    fn reveal(&mut self, path: PathBuf) -> Vec<Effect> {
        let Some(parent) = path.parent().map(Path::to_path_buf) else {
            return Vec::new();
        };
        self.view = View::Browser;
        let pane = self.active;
        let changed = self.panes[pane].navigate(parent);
        self.panes[pane].select_after_load(vec![path]);
        if changed {
            self.after_navigation(pane, true)
        } else {
            vec![self.reload(pane)]
        }
    }

    fn plan_downloads(&mut self) -> Vec<Effect> {
        self.downloads_loading = true;
        vec![Effect::PlanDownloads {
            dir: self.home.join("Downloads"),
        }]
    }

    /// Setelah operasi file: segarkan halaman pembersihan yang sedang terbuka.
    fn refresh_cleanup_view(&mut self) -> Vec<Effect> {
        match self.view {
            View::SmartDownloads => self.plan_downloads(),
            View::SmartClean => {
                self.clean_loading = true;
                vec![Effect::ScanClean]
            }
            View::DevCaches => self.scan_dev_caches(),
            View::Compare => match &self.compare {
                Some(c) => {
                    let (l, r) = (c.left.clone(), c.right.clone());
                    self.run_compare(l, r)
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn commit_modal(&mut self, text: String) -> Vec<Effect> {
        let Some(modal) = self.modal.clone() else {
            return Vec::new();
        };
        match modal {
            Modal::Rename { path, original } => {
                if text == original {
                    self.modal = None;
                    return Vec::new();
                }
                if let Err(e) = validate_name(&text) {
                    return vec![self.notice(NoticeKind::Error, e.to_string())];
                }
                self.modal = None;
                self.start_op(FileOp::Rename { path, name: text })
            }
            Modal::NewFile { dir, .. } => {
                if let Err(e) = validate_name(&text) {
                    return vec![self.notice(NoticeKind::Error, e.to_string())];
                }
                self.modal = None;
                self.start_op(FileOp::NewFile { dir, name: text })
            }
            Modal::NewFolder { dir, .. } => {
                if let Err(e) = validate_name(&text) {
                    return vec![self.notice(NoticeKind::Error, e.to_string())];
                }
                self.modal = None;
                self.start_op(FileOp::NewFolder { dir, name: text })
            }
            Modal::Search => self.activate_search(None, false),
            Modal::Peek | Modal::Info(_) | Modal::OpenWith { .. } => {
                self.modal = None;
                Vec::new()
            }
            Modal::SaveLayout { .. } => {
                let name = text.trim().to_string();
                if name.is_empty() {
                    return vec![self.notice(NoticeKind::Error, "Give the layout a name")];
                }
                self.modal = None;
                let layout = SavedLayout {
                    name: name.clone(),
                    kind: self.config.layout,
                    panes: self.panes.iter().map(|p| p.dir().to_path_buf()).collect(),
                };
                match self.config.layouts.iter_mut().find(|l| l.name == name) {
                    Some(existing) => *existing = layout,
                    None => self.config.layouts.push(layout),
                }
                vec![
                    Effect::SaveConfig,
                    self.notice(NoticeKind::Info, format!("Saved layout “{name}”")),
                ]
            }
            Modal::ConfirmEmptyTrash { dir, .. } => {
                self.modal = None;
                vec![
                    self.notice(NoticeKind::Info, "Emptying the Trash…"),
                    Effect::EmptyTrash(dir),
                ]
            }
            Modal::GoToFolder => {
                if let Some(dir) = self
                    .goto
                    .selected
                    .and_then(|i| self.goto.items.get(i))
                    .cloned()
                {
                    self.modal = None;
                    return self.update(Action::NavigateActive(dir));
                }
                vec![Effect::ResolveGoTo {
                    text,
                    home: self.home.clone(),
                    cwd: self.active_pane().dir().to_path_buf(),
                }]
            }
            Modal::ConnectServer => {
                let fx = self.connect_server(&text);
                if !fx.iter().any(|e| matches!(e, Effect::MountServer(_))) {
                    return fx;
                }
                self.modal = None;
                fx
            }
            Modal::NewWorkspace { .. } => {
                let name = text.trim().to_string();
                if name.is_empty() {
                    return vec![self.notice(NoticeKind::Error, "Give the workspace a name")];
                }
                self.modal = None;
                self.config.workspaces.push(Workspace::new(name));
                let ix = self.config.workspaces.len() - 1;
                let mut fx = self.show_workspace(ix);
                fx.push(Effect::SaveConfig);
                fx
            }
            Modal::ConfirmDeleteWorkspace { index, .. } => {
                self.modal = None;
                if index < self.config.workspaces.len() {
                    let removed = self.config.workspaces.remove(index);
                    self.view = match self.view {
                        View::Workspace(w) if w == index => View::Browser,
                        View::Workspace(w) if w > index => View::Workspace(w - 1),
                        v => v,
                    };
                    let msg = format!(
                        "Removed workspace “{}”. Files were not touched.",
                        removed.name
                    );
                    return vec![Effect::SaveConfig, self.notice(NoticeKind::Info, msg)];
                }
                Vec::new()
            }
            Modal::ConfirmCleanDevCaches { .. } => self.commit_clean_dev_caches(),
            Modal::AddBookmark { collection } => self.commit_add_bookmark(collection, &text),
            Modal::NewCollection { .. } => self.commit_new_collection(&text),
            Modal::ConfirmDeleteCollection { index, .. } => self.commit_delete_collection(index),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::FileKind;
    use crate::ops::Transfer;

    fn node(dir: &str, name: &str, is_dir: bool) -> FsNode {
        FsNode {
            path: PathBuf::from(dir).join(name),
            name: name.into(),
            size: 1,
            modified: None,
            kind: if is_dir {
                FileKind::Folder
            } else {
                FileKind::Text
            },
            is_dir,
            is_symlink: false,
            hidden: false,
            cloud: Default::default(),
        }
    }

    fn config() -> Config {
        let mut c = Config::with_home(Path::new("/h"));
        c.panes = vec!["/a".into(), "/b".into()];
        c
    }

    /// State dengan panel 0 = /a {x.txt, y.txt, sub/}, panel 1 = /b {}.
    fn ready() -> AppState {
        let (mut s, _) = AppState::new(config(), Path::new("/h"));
        let g0 = s.panes[0].generation();
        let g1 = s.panes[1].generation();
        s.update(Action::ScanFinished {
            pane: 0,
            generation: g0,
            result: Ok(vec![
                node("/a", "x.txt", false),
                node("/a", "y.txt", false),
                node("/a", "sub", true),
            ]),
        });
        s.update(Action::ScanFinished {
            pane: 1,
            generation: g1,
            result: Ok(vec![]),
        });
        s.update(Action::ShowBrowser);
        s
    }

    fn select(s: &mut AppState, ix: usize) {
        s.update(Action::Click {
            pane: 0,
            ix,
            mode: SelectMode::Replace,
        });
    }

    #[test]
    fn initial_effects_scan_and_watch_both_panes() {
        let (_, fx) = AppState::new(config(), Path::new("/h"));
        let scans = fx
            .iter()
            .filter(|e| matches!(e, Effect::Scan { .. }))
            .count();
        let watches = fx
            .iter()
            .filter(|e| matches!(e, Effect::Watch { .. }))
            .count();
        assert_eq!((scans, watches), (2, 2));
    }

    #[test]
    fn open_folder_navigates_and_open_file_emits_open() {
        let mut s = ready();
        // Urutan: sub (folder), x.txt, y.txt
        let fx = s.update(Action::OpenAt { pane: 0, ix: 0 });
        assert_eq!(s.panes[0].dir(), Path::new("/a/sub"));
        assert!(matches!(fx[0], Effect::Scan { ref dir, .. } if dir == Path::new("/a/sub")));
        assert!(matches!(fx[1], Effect::Watch { .. }));

        let mut s = ready();
        let fx = s.update(Action::OpenAt { pane: 0, ix: 1 });
        assert!(matches!(&fx[0], Effect::Open(p) if p == Path::new("/a/x.txt")));
    }

    #[test]
    fn copy_to_other_flow_with_undo() {
        let mut s = ready();
        assert!(matches!(
            s.update(Action::CopyToOther)[0],
            Effect::DismissLater { .. }
        )); // tidak ada seleksi
        select(&mut s, 1);
        let fx = s.update(Action::CopyToOther);
        let Effect::Run(op) = &fx[0] else {
            panic!("expected Run")
        };
        assert_eq!(
            op,
            &FileOp::Copy {
                srcs: vec!["/a/x.txt".into()],
                dest: "/b".into()
            }
        );
        assert!(s.busy.is_some());

        // Operasi kedua ditolak selama sibuk.
        let fx = s.update(Action::TrashSelected);
        assert!(matches!(fx[0], Effect::DismissLater { .. }));

        let record = UndoRecord::Copied(vec![Transfer {
            from: "/a/x.txt".into(),
            to: "/b/x.txt".into(),
        }]);
        let fx = s.update(Action::OpFinished {
            op: op.clone(),
            result: OpResult {
                record: Some(record.clone()),
                errors: vec![],
            },
        });
        assert!(s.busy.is_none());
        assert_eq!(s.undo.undo_label(), Some("Copy 1 item"));
        assert_eq!(
            fx.iter()
                .filter(|e| matches!(e, Effect::Scan { .. }))
                .count(),
            2
        );
        // Hasil salinan terpilih di panel tujuan setelah scan.
        let g = s.panes[1].generation();
        s.update(Action::ScanFinished {
            pane: 1,
            generation: g,
            result: Ok(vec![node("/b", "x.txt", false)]),
        });
        assert_eq!(s.panes[1].selected_paths(), vec![PathBuf::from("/b/x.txt")]);

        // Undo → Revert dengan entri tadi.
        let fx = s.update(Action::Undo);
        let Effect::Revert { direction, entry } = &fx[0] else {
            panic!("expected Revert")
        };
        assert_eq!(*direction, Direction::Undo);
        assert_eq!(entry.record, record);
        s.update(Action::RevertFinished {
            direction: Direction::Undo,
            label: entry.label.clone(),
            record: Some(UndoRecord::Trashed(vec![])),
            errors: vec![],
        });
        assert_eq!(s.undo.redo_label(), Some("Copy 1 item"));
        assert!(s.notices.iter().any(|n| n.text == "Undid Copy 1 item"));
    }

    #[test]
    fn copy_cut_paste_flow() {
        let paste = |pasteboard: Vec<PathBuf>, move_items| Action::Paste {
            pasteboard,
            move_items,
        };
        let mut s = ready();
        // Belum ada apa pun untuk ditempel / disalin.
        assert!(matches!(
            s.update(paste(vec![], false))[0],
            Effect::DismissLater { .. }
        ));
        assert!(matches!(
            s.update(Action::CopySelection)[0],
            Effect::DismissLater { .. }
        ));

        // ⌘C → clipboard sistem ditulis; ⌘V di panel lain → salin ke /b.
        select(&mut s, 1);
        let x = PathBuf::from("/a/x.txt");
        let fx = s.update(Action::CopySelection);
        assert!(matches!(&fx[0], Effect::WritePasteboard(p) if p == std::slice::from_ref(&x)));
        s.update(Action::FocusPane(1));
        let fx = s.update(paste(vec![x.clone()], false));
        assert!(matches!(&fx[0], Effect::Run(op) if *op == FileOp::Copy {
            srcs: vec![x.clone()],
            dest: "/b".into()
        }));
        assert!(s.clipboard.is_some(), "copy can be pasted again");
        s.busy = None;

        // ⌘X → ⌘V memindahkan, lalu clipboard dikosongkan.
        s.update(Action::FocusPane(0));
        s.update(Action::CutSelection);
        assert!(s.clipboard.as_ref().is_some_and(|c| c.cut));
        // Tempel di folder yang sama ditolak.
        assert!(matches!(
            s.update(paste(vec![x.clone()], false))[0],
            Effect::DismissLater { .. }
        ));
        s.update(Action::FocusPane(1));
        let fx = s.update(paste(vec![], false));
        assert!(matches!(&fx[0], Effect::Run(op) if *op == FileOp::Move {
            srcs: vec![x.clone()],
            dest: "/b".into()
        }));
        assert!(s.clipboard.is_none());
        s.busy = None;

        // Clipboard sistem berisi file lain (disalin di Finder) → file itu yang disalin;
        // ⌥⌘V memindahkannya.
        s.update(Action::FocusPane(0));
        s.update(Action::CopySelection);
        s.update(Action::FocusPane(1));
        let other = vec![PathBuf::from("/elsewhere/z.png")];
        let fx = s.update(paste(other.clone(), true));
        assert!(matches!(&fx[0], Effect::Run(op) if *op == FileOp::Move {
            srcs: other,
            dest: "/b".into()
        }));
    }

    #[test]
    fn compare_and_sync_flow() {
        use crate::compare::{CompareStatus as S, EntryInfo, SyncAction as SA};
        let mut s = ready();
        let fx = s.update(Action::ShowCompare);
        assert_eq!(s.view, View::Compare);
        let Effect::CompareFolders {
            generation,
            left,
            right,
        } = &fx[0]
        else {
            panic!("expected CompareFolders")
        };
        assert_eq!(
            (left.as_path(), right.as_path()),
            (Path::new("/a"), Path::new("/b"))
        );
        let generation = *generation;
        let f = |secs| {
            Some(EntryInfo {
                size: 1,
                modified: Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)),
                is_dir: false,
            })
        };
        let entries = vec![
            CompareEntry {
                rel: "x.txt".into(),
                status: S::OnlyLeft,
                left: f(0),
                right: None,
            },
            CompareEntry {
                rel: "z.txt".into(),
                status: S::RightNewer,
                left: f(0),
                right: f(99),
            },
            CompareEntry {
                rel: "same.txt".into(),
                status: S::Same,
                left: f(0),
                right: f(0),
            },
        ];
        // Hasil lama (generation berbeda) diabaikan.
        s.update(Action::CompareFinished {
            generation: generation + 7,
            result: Ok(vec![]),
        });
        assert!(s.compare.as_ref().unwrap().loading);
        s.update(Action::CompareFinished {
            generation,
            result: Ok(entries),
        });
        let c = s.compare.as_ref().unwrap();
        assert_eq!(c.actions, [SA::ToRight, SA::ToLeft, SA::Skip]);
        assert_eq!(c.visible(), [0, 1], "identical rows hidden by default");

        s.update(Action::SetSyncDirection(SyncDirection::LeftToRight));
        assert_eq!(
            s.compare.as_ref().unwrap().actions,
            [SA::ToRight, SA::Skip, SA::Skip]
        );
        s.update(Action::CycleSyncAction(1));
        assert_eq!(s.compare.as_ref().unwrap().actions[1], SA::ToRight);

        let fx = s.update(Action::RunSync);
        let Effect::Run(FileOp::Sync { copies }) = &fx[0] else {
            panic!("expected Sync")
        };
        assert_eq!(copies.len(), 2);
        assert!(copies[1].replace && copies[1].to == Path::new("/b/z.txt"));

        // Setelah sync selesai, perbandingan diulang otomatis.
        let fx = s.update(Action::OpFinished {
            op: FileOp::Sync { copies: vec![] },
            result: OpResult::default(),
        });
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::CompareFolders { .. }))
        );

        // Satu panel / folder sama → tidak bisa dibandingkan.
        let mut one = ready();
        one.update(Action::SetLayout(LayoutKind::Single));
        let fx = one.update(Action::ShowCompare);
        assert!(matches!(fx[0], Effect::DismissLater { .. }));
        assert_ne!(one.view, View::Compare);
    }

    #[test]
    fn batch_rename_flow() {
        use crate::batch_rename::RenameRule;
        let mut s = ready();
        s.update(Action::SelectAll);
        s.update(Action::BeginRename);
        assert_eq!(s.view, View::BatchRename);
        assert_eq!(s.batch_rename.as_ref().unwrap().items.len(), 3);
        assert_eq!(s.batch_rename.as_ref().unwrap().changes(), 0);

        // Semua jadi nama yang sama → bentrok, tidak dijalankan.
        s.update(Action::SetRenameRule(RenameRule {
            template: "same".into(),
            ..Default::default()
        }));
        assert!(s.batch_rename.as_ref().unwrap().problems() > 0);
        let fx = s.update(Action::CommitBatchRename);
        assert!(matches!(fx[0], Effect::DismissLater { .. }));
        assert_eq!(s.view, View::BatchRename);

        s.update(Action::SetRenameRule(RenameRule {
            template: "{n:2} {name}".into(),
            ..Default::default()
        }));
        let fx = s.update(Action::CommitBatchRename);
        let Effect::Run(FileOp::BatchRename { renames }) = &fx[0] else {
            panic!("expected BatchRename")
        };
        let new: Vec<&str> = renames.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(new, ["01 sub", "02 x.txt", "03 y.txt"]);
        assert_eq!(s.view, View::Browser);
        assert!(s.batch_rename.is_none());

        // Satu item tetap memakai rename biasa.
        let mut one = ready();
        select(&mut one, 1);
        one.update(Action::BeginRename);
        assert!(matches!(one.modal, Some(Modal::Rename { .. })));
    }

    #[test]
    fn list_tree_keyboard_and_rescan() {
        let mut s = ready();
        // Kursor di "sub" (folder di atas). → membuka dan meminta isinya.
        assert_eq!(s.panes[0].cursor_node().unwrap().name, "sub");
        let fx = s.update(Action::MoveHorizontal(1));
        let Effect::ScanChildren {
            pane: 0,
            generation,
            dir,
            ..
        } = &fx[0]
        else {
            panic!("expected ScanChildren, got {fx:?}")
        };
        assert_eq!(dir, Path::new("/a/sub"));
        let generation = *generation;
        s.update(Action::ChildrenScanned {
            pane: 0,
            generation,
            dir: "/a/sub".into(),
            result: Ok(vec![node("/a/sub", "inner.txt", false)]),
        });
        assert_eq!(s.panes[0].nodes()[1].name, "inner.txt");
        assert_eq!(s.panes[0].depth(1), 1);
        // → lagi: masuk ke anak pertama; ← : kembali ke induk; ← lagi: ditutup.
        s.update(Action::MoveHorizontal(1));
        assert_eq!(s.panes[0].cursor_node().unwrap().name, "inner.txt");
        s.update(Action::MoveHorizontal(-1));
        assert_eq!(s.panes[0].cursor_node().unwrap().name, "sub");

        // Scan ulang folder panel → isi folder terbuka ikut dibaca ulang.
        let fx = s.update(Action::Reload { pane: 0 });
        let g = s.panes[0].generation();
        assert!(matches!(fx[0], Effect::Scan { .. }));
        let fx = s.update(Action::ScanFinished {
            pane: 0,
            generation: g,
            result: Ok(vec![node("/a", "sub", true), node("/a", "x.txt", false)]),
        });
        assert!(fx.iter().any(
            |e| matches!(e, Effect::ScanChildren { dir, generation, .. } if dir == Path::new("/a/sub") && *generation == g)
        ));

        s.update(Action::MoveHorizontal(-1));
        assert_eq!(s.panes[0].nodes().len(), 2);
        // Klik segitiga.
        let fx = s.update(Action::ToggleExpand { pane: 0, ix: 0 });
        assert!(matches!(fx[0], Effect::ScanChildren { .. }));
        assert!(s.update(Action::ToggleExpand { pane: 0, ix: 0 }).is_empty());
        // Mode Icons: ← / → tetap berpindah item, bukan tree.
        s.update(Action::SetViewMode(ViewMode::Icons));
        s.update(Action::MoveHorizontal(1));
        assert_eq!(s.panes[0].cursor_node().unwrap().name, "x.txt");
    }

    #[test]
    fn move_to_same_folder_is_refused() {
        let mut s = ready();
        s.update(Action::Navigate {
            pane: 1,
            path: "/a".into(),
        });
        s.update(Action::FocusPane(0));
        select(&mut s, 1);
        let fx = s.update(Action::MoveToOther);
        assert!(matches!(fx[0], Effect::DismissLater { .. }));
        assert!(s.busy.is_none());
    }

    #[test]
    fn rename_modal_flow() {
        let mut s = ready();
        select(&mut s, 1);
        s.update(Action::BeginRename);
        assert_eq!(
            s.modal,
            Some(Modal::Rename {
                path: "/a/x.txt".into(),
                original: "x.txt".into()
            })
        );
        // Navigasi diblokir saat mengetik.
        assert!(
            s.update(Action::MoveCursor {
                delta: 1,
                extend: false
            })
            .is_empty()
        );
        assert!(s.update(Action::TogglePeek).is_empty());

        // Nama tidak valid: modal tetap terbuka.
        s.update(Action::CommitModal("a/b".into()));
        assert!(s.modal.is_some());
        assert!(s.notices.iter().any(|n| n.kind == NoticeKind::Error));

        let fx = s.update(Action::CommitModal("z.txt".into()));
        assert!(s.modal.is_none());
        assert!(matches!(&fx[0], Effect::Run(FileOp::Rename { name, .. }) if name == "z.txt"));

        // Nama sama → tutup tanpa operasi.
        let mut s = ready();
        select(&mut s, 1);
        s.update(Action::BeginRename);
        assert!(s.update(Action::CommitModal("x.txt".into())).is_empty());
        assert!(s.modal.is_none());
    }

    #[test]
    fn new_folder_suggests_unique_name() {
        let mut s = ready();
        let g = s.panes[0].generation();
        s.update(Action::Reload { pane: 0 });
        let g2 = s.panes[0].generation();
        assert_ne!(g, g2);
        s.update(Action::ScanFinished {
            pane: 0,
            generation: g2,
            result: Ok(vec![
                node("/a", UNTITLED_FOLDER, true),
                node("/a", "untitled folder 2", true),
            ]),
        });
        s.update(Action::BeginNewFolder);
        assert_eq!(
            s.modal,
            Some(Modal::NewFolder {
                dir: "/a".into(),
                suggested: "untitled folder 3".into()
            })
        );
    }

    #[test]
    fn peek_toggles_and_allows_navigation() {
        let mut s = ready();
        s.update(Action::TogglePeek);
        assert_eq!(s.modal, Some(Modal::Peek));
        assert!(
            !s.update(Action::MoveCursor {
                delta: 1,
                extend: false
            })
            .is_empty()
        );
        s.update(Action::TogglePeek);
        assert!(s.modal.is_none());
    }

    #[test]
    fn undo_with_empty_stack_and_rename_rebases_history() {
        let mut s = ready();
        assert!(matches!(
            s.update(Action::Undo)[0],
            Effect::DismissLater { .. }
        ));

        // Panel 1 sedang di dalam folder yang di-rename oleh panel 0.
        s.update(Action::Navigate {
            pane: 1,
            path: "/a/sub".into(),
        });
        let record = UndoRecord::Renamed(Transfer {
            from: "/a/sub".into(),
            to: "/a/renamed".into(),
        });
        s.update(Action::OpFinished {
            op: FileOp::Rename {
                path: "/a/sub".into(),
                name: "renamed".into(),
            },
            result: OpResult {
                record: Some(record),
                errors: vec![],
            },
        });
        assert_eq!(s.panes[1].dir(), Path::new("/a/renamed"));
    }

    #[test]
    fn sidebar_and_hidden_toggle_save_config() {
        let mut s = ready();
        assert!(matches!(
            s.update(Action::SidebarMove { from: 0, to: 2 })[0],
            Effect::SaveConfig
        ));
        let fx = s.update(Action::ToggleHidden);
        assert!(s.config.show_hidden);
        assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)));
        assert!(fx.iter().any(|e| matches!(
            e,
            Effect::Scan {
                show_hidden: true,
                ..
            }
        )));
    }

    #[test]
    fn execute_runs_real_operations() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let trash = crate::DirTrash::new(root.join("Trash")).unwrap();
        std::fs::create_dir(root.join("w")).unwrap();
        let r = execute(
            &FileOp::NewFolder {
                dir: root.join("w"),
                name: "New".into(),
            },
            &trash,
        );
        assert!(r.errors.is_empty());
        assert!(root.join("w/New").is_dir());
        let r = execute(
            &FileOp::Rename {
                path: root.join("w/missing"),
                name: "x".into(),
            },
            &trash,
        );
        assert_eq!(r.errors.len(), 1);
        assert!(r.record.is_none());
    }

    // ---- Tahap 2 -----------------------------------------------------------------------

    fn count<F: Fn(&Effect) -> bool>(fx: &[Effect], f: F) -> usize {
        fx.iter().filter(|e| f(e)).count()
    }

    #[test]
    fn layout_grows_and_shrinks_panes() {
        let mut s = ready();
        let fx = s.update(Action::SetLayout(LayoutKind::Grid4));
        assert_eq!(s.panes.len(), 4);
        // Panel baru membuka folder panel aktif (/a) dan dipindai + diawasi.
        assert_eq!(s.panes[3].dir(), Path::new("/a"));
        assert_eq!(count(&fx, |e| matches!(e, Effect::Scan { .. })), 2);
        assert_eq!(count(&fx, |e| matches!(e, Effect::Watch { .. })), 2);
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::PanesResized { count: 4 }))
        );
        assert_eq!(s.config.layout, LayoutKind::Grid4);

        s.update(Action::FocusPane(3));
        s.update(Action::SetLayout(LayoutKind::Single));
        assert_eq!((s.panes.len(), s.active), (1, 0));

        // Satu panel: F5 memberi petunjuk, bukan menyalin ke folder yang sama.
        select(&mut s, 1);
        let fx = s.update(Action::CopyToOther);
        assert!(matches!(fx[0], Effect::DismissLater { .. }));
        assert!(s.busy.is_none());
    }

    #[test]
    fn save_and_apply_named_layout() {
        let mut s = ready();
        s.update(Action::SetLayout(LayoutKind::Rows2));
        s.update(Action::BeginSaveLayout);
        assert!(matches!(s.modal, Some(Modal::SaveLayout { .. })));
        s.update(Action::CommitModal("  ".into()));
        assert!(s.modal.is_some(), "empty name keeps the dialog open");
        s.update(Action::CommitModal("Review".into()));
        assert_eq!(s.config.layouts.len(), 1);
        assert_eq!(s.config.layouts[0].kind, LayoutKind::Rows2);
        assert_eq!(
            s.config.layouts[0].panes,
            vec![PathBuf::from("/a"), PathBuf::from("/b")]
        );

        // Menyimpan dengan nama sama menimpa entri lama.
        s.update(Action::BeginSaveLayout);
        s.update(Action::CommitModal("Review".into()));
        assert_eq!(s.config.layouts.len(), 1);

        s.update(Action::SetLayout(LayoutKind::Single));
        s.update(Action::Navigate {
            pane: 0,
            path: "/elsewhere".into(),
        });
        s.update(Action::ApplyLayout(0));
        assert_eq!(s.panes.len(), 2);
        assert_eq!(s.panes[0].dir(), Path::new("/a"));
        assert_eq!(s.panes[1].dir(), Path::new("/b"));

        s.update(Action::DeleteLayout(0));
        assert!(s.config.layouts.is_empty());
    }

    #[test]
    fn workspace_lifecycle() {
        let mut s = ready();
        s.update(Action::BeginNewWorkspace);
        let fx = s.update(Action::CommitModal("Thesis".into()));
        assert_eq!(s.view, View::Workspace(0));
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::CheckWorkspace { workspace: 0, .. }))
        );

        // Tambah seleksi panel (x.txt) dan referensi dari volume eksternal.
        select(&mut s, 1);
        s.update(Action::AddSelectionToWorkspace(0));
        let fx = s.update(Action::AddToWorkspace {
            workspace: 0,
            paths: vec!["/Volumes/USB/draft".into(), "/a/x.txt".into()],
        });
        assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)));
        assert_eq!(
            s.config.workspaces[0].items.len(),
            2,
            "duplicates are ignored"
        );

        s.update(Action::WorkspaceChecked {
            workspace: 0,
            statuses: vec![
                ItemStatus::Available { is_dir: false },
                ItemStatus::VolumeMissing("USB".into()),
            ],
        });
        // Item di volume yang tidak terpasang: hanya pesan, tidak navigasi.
        let fx = s.update(Action::OpenWorkspaceItem {
            workspace: 0,
            item: 1,
        });
        assert!(matches!(fx[0], Effect::DismissLater { .. }));
        assert!(s.notices.iter().any(|n| n.text.contains("Connect “USB”")));
        assert_eq!(s.view, View::Workspace(0));

        // Aksi panel diabaikan di halaman workspace.
        assert!(s.update(Action::TrashSelected).is_empty());

        // File: buka folder induk dengan file terpilih.
        s.update(Action::OpenWorkspaceItem {
            workspace: 0,
            item: 0,
        });
        assert_eq!(s.view, View::Browser);
        assert_eq!(s.active_pane().dir(), Path::new("/a"));

        s.update(Action::RemoveWorkspaceItem {
            workspace: 0,
            item: 0,
        });
        assert_eq!(s.config.workspaces[0].items.len(), 1);

        s.update(Action::ShowWorkspace(0));
        s.update(Action::BeginDeleteWorkspace(0));
        assert!(matches!(
            s.modal,
            Some(Modal::ConfirmDeleteWorkspace { index: 0, .. })
        ));
        // Konfirmasi memblokir navigasi seperti modal lain.
        assert!(s.update(Action::GoUp).is_empty());
        s.update(Action::CommitModal(String::new()));
        assert!(s.config.workspaces.is_empty());
        assert_eq!(s.view, View::Browser);
    }

    #[test]
    fn escape_leaves_workspace_page() {
        let mut s = ready();
        s.config.workspaces.push(Workspace::new("W"));
        s.update(Action::ShowWorkspace(0));
        s.update(Action::CloseModal);
        assert_eq!(s.view, View::Browser);
    }

    #[test]
    fn unmounted_volume_reloads_affected_pane() {
        let mut s = ready();
        let usb = Volume {
            name: "USB".into(),
            path: "/Volumes/USB".into(),
        };
        s.update(Action::VolumesChanged(vec![usb.clone()]));
        s.update(Action::Navigate {
            pane: 1,
            path: "/Volumes/USB/photos".into(),
        });
        let fx = s.update(Action::VolumesChanged(vec![]));
        assert!(fx.iter().any(|e| matches!(e, Effect::Scan { pane: 1, .. })));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Scan { pane: 0, .. })));
        assert!(s.update(Action::VolumesChanged(vec![])).is_empty());
    }

    #[test]
    fn drop_paths_and_shelf() {
        let mut s = ready();
        // Jatuh ke folder asalnya sendiri: tidak ada operasi.
        assert!(
            s.update(Action::DropPaths {
                paths: vec!["/a/x.txt".into()],
                dest: "/a".into(),
                mode: DropMode::Copy,
            })
            .is_empty()
        );
        let fx = s.update(Action::DropPaths {
            paths: vec!["/a/x.txt".into(), "/b".into()],
            dest: "/b".into(),
            mode: DropMode::Move,
        });
        assert!(matches!(
            &fx[0],
            Effect::Run(FileOp::Move { srcs, dest }) if srcs == &vec![PathBuf::from("/a/x.txt")] && dest == Path::new("/b")
        ));

        let before = s.config.shelf.len();
        let fx = s.update(Action::PinToShelf("/a".into()));
        assert_eq!(s.config.shelf.len(), before + 1);
        assert!(s.shelf_open);
        assert!(fx.iter().any(|e| matches!(e, Effect::ShowShelf(true))));
        assert!(s.update(Action::PinToShelf("/a".into())).is_empty());
        s.update(Action::UnpinShelf(before));
        assert_eq!(s.config.shelf.len(), before);
        assert!(matches!(
            s.update(Action::ToggleShelf)[0],
            Effect::ShowShelf(false)
        ));
    }

    // ---- Tahap 3 -----------------------------------------------------------------------

    #[test]
    fn starts_on_home_and_ignores_pane_keys_there() {
        let (mut s, fx) = AppState::new(config(), Path::new("/h"));
        assert_eq!(s.view, View::Home);
        assert!(fx.iter().any(|e| matches!(e, Effect::LoadHome)));
        assert!(
            s.update(Action::MoveCursor {
                delta: 1,
                extend: false
            })
            .is_empty()
        );
        s.update(Action::HomeLoaded {
            recent: vec![],
            disk: Some(DiskSpace {
                total: 10,
                available: 4,
            }),
        });
        assert_eq!(s.disk.map(|d| d.available), Some(4));
        // Sidebar → browser.
        s.update(Action::NavigateActive("/a".into()));
        assert_eq!(s.view, View::Browser);
        assert!(matches!(s.update(Action::ShowHome)[0], Effect::LoadHome));
    }

    #[test]
    fn search_flow_names_then_content_with_stale_results_ignored() {
        let mut s = ready();
        s.update(Action::OpenSearch);
        assert_eq!(s.search.scope, PathBuf::from("/a"));

        // 2 karakter: hanya nama.
        let fx = s.update(Action::SearchQuery("re".into()));
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::SearchNames { generation: 1, .. }))
        );
        assert!(!fx.iter().any(|e| matches!(e, Effect::SearchContent { .. })));

        // 3+ karakter: nama + isi di folder panel aktif.
        let fx = s.update(Action::SearchQuery("rep".into()));
        assert!(fx.iter().any(|e| matches!(e, Effect::CancelSearch)));
        assert!(fx.iter().any(
            |e| matches!(e, Effect::SearchContent { generation: 2, root, .. } if root == Path::new("/a"))
        ));

        // Hasil generasi lama diabaikan.
        s.update(Action::SearchNameResults {
            generation: 1,
            folders: vec![SearchHit {
                path: "/old".into(),
                is_dir: true,
            }],
            files: vec![],
            total: 1,
        });
        assert!(s.search.folders.is_empty());

        s.update(Action::SearchNameResults {
            generation: 2,
            folders: vec![SearchHit {
                path: "/a/reports".into(),
                is_dir: true,
            }],
            files: vec![SearchHit {
                path: "/b/rep.txt".into(),
                is_dir: false,
            }],
            total: 2,
        });
        s.update(Action::SearchContentResults {
            generation: 2,
            hits: vec![ContentMatch {
                path: "/a/x.txt".into(),
                line_no: 3,
                line: "rep".into(),
            }],
        });
        s.update(Action::SearchContentDone { generation: 2 });
        assert_eq!(s.search.len(), 3);
        assert!(s.search.content_done && s.search.names_done);

        // Enter pada file → buka folder induk dengan file terpilih.
        s.update(Action::SearchMove(1));
        let fx = s.update(Action::CommitModal(String::new()));
        assert!(s.modal.is_none());
        assert_eq!(s.active_pane().dir(), Path::new("/b"));
        assert!(fx.iter().any(|e| matches!(e, Effect::Scan { .. })));
    }

    #[test]
    fn search_activate_folder_and_open_with_system() {
        let mut s = ready();
        s.update(Action::OpenSearch);
        s.update(Action::SearchQuery("x".into()));
        s.update(Action::SearchNameResults {
            generation: 1,
            folders: vec![SearchHit {
                path: "/z/dir".into(),
                is_dir: true,
            }],
            files: vec![SearchHit {
                path: "/z/f.txt".into(),
                is_dir: false,
            }],
            total: 2,
        });
        let fx = s.update(Action::SearchActivate {
            index: Some(1),
            with_system: true,
        });
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::Open(p) if p == Path::new("/z/f.txt")))
        );
        assert_eq!(
            s.active_pane().dir(),
            Path::new("/a"),
            "open-with-app keeps the pane"
        );

        s.update(Action::OpenSearch);
        s.update(Action::SearchQuery("x".into()));
        s.update(Action::SearchNameResults {
            generation: 1,
            folders: vec![SearchHit {
                path: "/z/dir".into(),
                is_dir: true,
            }],
            files: vec![],
            total: 1,
        });
        s.update(Action::SearchActivate {
            index: None,
            with_system: false,
        });
        assert_eq!(s.active_pane().dir(), Path::new("/z/dir"));

        // Esc menutup palet dan membatalkan pencarian.
        s.update(Action::OpenSearch);
        assert!(matches!(
            s.update(Action::CloseModal)[0],
            Effect::CancelSearch
        ));
    }
    // ---- Tahap 4 -----------------------------------------------------------------------

    fn plan_item(name: &str, selected: bool) -> PlanItem {
        PlanItem {
            path: PathBuf::from("/h/Downloads").join(name),
            size: 1,
            category: crate::cleanup::DownloadCategory::Documents,
            dest_dir: "/h/Downloads/Documents".into(),
            flags: vec![],
            selected,
        }
    }

    #[test]
    fn smart_downloads_flow() {
        let mut s = ready();
        let fx = s.update(Action::ShowSmartDownloads);
        assert!(
            matches!(&fx[0], Effect::PlanDownloads { dir } if dir == Path::new("/h/Downloads"))
        );
        assert!(s.downloads_loading);
        s.update(Action::DownloadsPlanned(vec![
            plan_item("a.pdf", true),
            plan_item("b.pdf", true),
        ]));
        s.update(Action::ToggleDownload(1));
        let fx = s.update(Action::OrganizeDownloads);
        let Effect::Run(FileOp::Organize { moves }) = &fx[0] else {
            panic!("expected Organize")
        };
        assert_eq!(moves.len(), 1);

        // Setelah selesai, rencana dibuat ulang karena halaman masih terbuka.
        let fx = s.update(Action::OpFinished {
            op: FileOp::Organize { moves: vec![] },
            result: OpResult::default(),
        });
        assert!(fx.iter().any(|e| matches!(e, Effect::PlanDownloads { .. })));

        s.update(Action::SelectAllDownloads(false));
        assert!(matches!(
            s.update(Action::OrganizeDownloads)[0],
            Effect::DismissLater { .. }
        ));
    }

    fn suggestion(id: &str, category: CleanCategory, fda: bool) -> Suggestion {
        Suggestion {
            id: id.into(),
            category,
            title: id.into(),
            reason: "because".into(),
            paths: vec![PathBuf::from("/h/Library/Caches").join(id)],
            bytes: 100,
            needs_full_disk_access: fda,
        }
    }

    #[test]
    fn smart_clean_selection_and_trash() {
        let mut s = ready();
        let fx = s.update(Action::ShowSmartClean);
        assert!(fx.iter().any(|e| matches!(e, Effect::ScanClean)));
        assert!(fx.iter().any(|e| matches!(e, Effect::ScanUsage)));
        s.update(Action::CleanScanned {
            suggestions: vec![
                suggestion("safe", CleanCategory::SafeToClear, false),
                suggestion("mine", CleanCategory::YourCall, false),
                suggestion("backup", CleanCategory::YourCall, true),
            ],
            full_disk_access: false,
        });
        // Hanya "Safe to clear" yang dipilih otomatis.
        assert_eq!(s.clean_selected, HashSet::from(["safe".to_string()]));
        assert_eq!(s.full_disk_access, Some(false));

        s.update(Action::ToggleSuggestion("mine".into()));
        let fx = s.update(Action::CleanSelected);
        let Effect::Run(FileOp::Trash { paths }) = &fx[0] else {
            panic!("expected Trash")
        };
        assert_eq!(paths.len(), 2);

        // Pilihan bertahan saat scan ulang; saran yang hilang dibuang dari pilihan.
        s.busy = None;
        s.update(Action::ToggleSuggestion("safe".into()));
        s.update(Action::CleanScanned {
            suggestions: vec![suggestion("safe", CleanCategory::SafeToClear, false)],
            full_disk_access: true,
        });
        assert!(s.clean_selected.is_empty());

        assert!(matches!(
            &s.update(Action::OpenFullDiskAccessSettings)[0],
            Effect::OpenUrl(u) if u.contains("Privacy_AllFiles")
        ));
        assert!(matches!(
            s.update(Action::ShowAboutMac)[0],
            Effect::LoadAbout
        ));
    }

    #[test]
    fn organize_executes_as_one_undoable_step() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let trash = crate::DirTrash::new(root.join("Trash")).unwrap();
        let dl = root.join("Downloads");
        std::fs::create_dir(&dl).unwrap();
        std::fs::write(dl.join("a.pdf"), "a").unwrap();
        std::fs::write(dl.join("b.jpg"), "b").unwrap();
        let op = FileOp::Organize {
            moves: vec![
                (dl.join("a.pdf"), dl.join("Documents")),
                (dl.join("b.jpg"), dl.join("Images")),
            ],
        };
        let r = execute(&op, &trash);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(dl.join("Documents/a.pdf").exists() && dl.join("Images/b.jpg").exists());
        let record = r.record.unwrap();
        assert_eq!(record.label(), "Organize 2 files");

        let mut stack = UndoStack::default();
        stack.push(record);
        assert!(stack.undo(&trash).unwrap().errors.is_empty());
        assert!(dl.join("a.pdf").exists() && dl.join("b.jpg").exists());
        assert!(!dl.join("Documents").exists() && !dl.join("Images").exists());
    }

    // ---- Tahap 5 ---------------------------------------------------------------------------

    #[test]
    fn open_with_tool_targets_selected_folder_or_pane() {
        // Netral OS: tool eksplisit dengan program & placeholder, bukan default macOS.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut cfg = config();
        cfg.open_tools = vec![crate::config::OpenTool {
            name: "Term".into(),
            program: PathBuf::from("term-exe"),
            args: vec!["--cwd".into(), "{path}".into()],
            shortcut: None,
        }];
        cfg.panes = vec![root.clone(), root.join("other")];
        let (mut s, _) = AppState::new(cfg, &root);
        let g0 = s.panes[0].generation();
        let root_str = root.to_string_lossy().into_owned();
        s.update(Action::ScanFinished {
            pane: 0,
            generation: g0,
            result: Ok(vec![
                node(&root_str, "x.txt", false),
                node(&root_str, "y.txt", false),
                node(&root_str, "sub", true),
            ]),
        });
        s.update(Action::ShowBrowser);
        let launch = |fx: &[Effect]| match fx {
            [
                Effect::Launch {
                    name,
                    program,
                    args,
                },
            ] => (name.clone(), program.clone(), args.clone()),
            other => panic!("expected Launch, got {other:?}"),
        };
        // Tanpa seleksi → folder panel.
        let (name, program, args) = launch(&s.update(Action::OpenWithTool(0)));
        assert_eq!(name, "Term");
        assert_eq!(program, PathBuf::from("term-exe"));
        assert_eq!(args, ["--cwd", root.to_string_lossy().as_ref()]);
        // Satu folder terpilih → folder itu; file terpilih → folder panel.
        // Folder diurutkan di atas: 0 = sub/, 1 = x.txt.
        select(&mut s, 0);
        assert_eq!(
            launch(&s.update(Action::OpenWithTool(0))).2[1],
            root.join("sub").to_string_lossy().as_ref()
        );
        select(&mut s, 1);
        assert_eq!(
            launch(&s.update(Action::OpenWithTool(0))).2[1],
            root.to_string_lossy().as_ref()
        );
        assert!(s.update(Action::OpenWithTool(99)).is_empty());
        // Halaman Markdown → folder file tersebut.
        let md = root.join("docs/notes/readme.md");
        s.update(Action::OpenMarkdown(md));
        assert_eq!(
            launch(&s.update(Action::OpenWithTool(0))).2[1],
            root.join("docs/notes").to_string_lossy().as_ref()
        );
    }

    #[test]
    fn dev_caches_need_confirmation_and_trash_undoably() {
        let mut s = ready();
        assert!(matches!(
            s.update(Action::ShowDevCaches)[..],
            [Effect::ScanDevCaches]
        ));
        assert!(s.dev_loading);
        s.update(Action::DevCachesScanned(vec![
            suggestion("dev:npm", CleanCategory::SafeToClear, false),
            suggestion(
                "dev:/h/code/web/node_modules",
                CleanCategory::YourCall,
                false,
            ),
        ]));
        assert!(
            !s.dev_loading && s.dev_selected.is_empty(),
            "nothing preselected"
        );
        // Tanpa pilihan → pesan, tanpa modal.
        s.update(Action::BeginCleanDevCaches);
        assert!(s.modal.is_none());

        s.update(Action::SelectAllDevCaches(true));
        s.update(Action::ToggleDevCache("dev:npm".into()));
        s.update(Action::BeginCleanDevCaches);
        assert_eq!(
            s.modal,
            Some(Modal::ConfirmCleanDevCaches {
                count: 1,
                bytes: 100
            })
        );
        // Membatalkan konfirmasi tidak membuang apa pun.
        assert!(s.update(Action::CloseModal).is_empty());
        s.update(Action::BeginCleanDevCaches);
        let fx = s.update(Action::CommitModal(String::new()));
        let Some(Effect::Run(FileOp::Trash { paths })) = fx.first() else {
            panic!("expected Trash, got {fx:?}")
        };
        assert_eq!(paths.len(), 1);
        assert!(s.modal.is_none());

        // Selesai → daftar dipindai ulang; pilihan yang hilang dibuang.
        let fx = s.update(Action::OpFinished {
            op: FileOp::Trash {
                paths: paths.clone(),
            },
            result: OpResult::default(),
        });
        assert_eq!(count(&fx, |e| matches!(e, Effect::ScanDevCaches)), 1);
        s.update(Action::DevCachesScanned(vec![suggestion(
            "dev:npm",
            CleanCategory::SafeToClear,
            false,
        )]));
        assert!(s.dev_selected.is_empty());
    }

    #[test]
    fn bookmarks_flow() {
        let mut s = ready();
        // Koleksi default kosong → tidak ada yang diambil.
        assert!(s.update(Action::ShowBookmarks).is_empty());
        assert_eq!(s.view, View::Bookmarks);

        s.update(Action::BeginAddBookmark);
        assert_eq!(s.modal, Some(Modal::AddBookmark { collection: 0 }));
        // URL tidak valid → modal tetap terbuka dengan pesan error.
        s.update(Action::CommitModal("javascript:alert(1)".into()));
        assert!(s.modal.is_some());
        let fx = s.update(Action::CommitModal("rust-lang.org".into()));
        assert!(s.modal.is_none());
        assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)));
        assert!(fx.iter().any(
            |e| matches!(e, Effect::FetchLinkPreview { url } if url == "https://rust-lang.org")
        ));

        // Koleksi baru menjadi aktif; tautan yang sama memakai ulang pratinjau yang ada.
        s.update(Action::LinkPreviewFetched {
            url: "https://rust-lang.org".into(),
            preview: Some(LinkPreview {
                title: Some("Rust".into()),
                ..Default::default()
            }),
            now: 5,
        });
        s.update(Action::BeginNewCollection);
        s.update(Action::CommitModal("Work".into()));
        assert_eq!(s.bookmark_collection, 1);
        s.update(Action::BeginAddBookmark);
        let fx = s.update(Action::CommitModal("https://rust-lang.org".into()));
        assert_eq!(
            count(&fx, |e| matches!(e, Effect::FetchLinkPreview { .. })),
            0
        );
        assert_eq!(
            s.config.bookmarks[1].items[0].title.as_deref(),
            Some("Rust")
        );

        // Duplikat di koleksi yang sama ditolak.
        s.update(Action::BeginAddBookmark);
        s.update(Action::CommitModal("rust-lang.org".into()));
        assert_eq!(s.config.bookmarks[1].items.len(), 1);

        assert!(matches!(
            &s.update(Action::OpenBookmark { collection: 1, item: 0 })[..],
            [Effect::OpenUrl(u)] if u == "https://rust-lang.org"
        ));
        assert!(matches!(
            &s.update(Action::RefreshBookmark {
                collection: 1,
                item: 0
            })[..],
            [Effect::FetchLinkPreview { .. }]
        ));
        s.update(Action::RemoveBookmark {
            collection: 1,
            item: 0,
        });
        assert!(s.config.bookmarks[1].items.is_empty());

        // Hapus koleksi lewat konfirmasi; pilihan bergeser.
        s.update(Action::BeginDeleteCollection(1));
        s.update(Action::CommitModal(String::new()));
        assert_eq!(s.config.bookmarks.len(), 1);
        assert_eq!(s.bookmark_collection, 0);

        // Tautan yang belum pernah diambil diambil saat halaman dibuka lagi (sekali per URL).
        s.config.bookmarks[0].add("https://docs.rs".into());
        let fx = s.update(Action::ShowBookmarks);
        assert_eq!(
            count(&fx, |e| matches!(e, Effect::FetchLinkPreview { .. })),
            1
        );
    }

    #[test]
    fn markdown_opens_from_cursor_only_for_md_files() {
        let mut s = ready();
        let g = s.panes[0].generation();
        s.panes[0].apply_listing(
            g,
            vec![node("/a", "README.md", false), node("/a", "x.txt", false)],
        );
        s.update(Action::Click {
            pane: 0,
            ix: 1,
            mode: SelectMode::Replace,
        });
        s.update(Action::OpenMarkdownCursor);
        assert_eq!(s.view, View::Browser, "x.txt is not Markdown");
        s.update(Action::Click {
            pane: 0,
            ix: 0,
            mode: SelectMode::Replace,
        });
        let fx = s.update(Action::OpenMarkdownCursor);
        assert_eq!(s.view, View::Markdown);
        assert!(matches!(&fx[..], [Effect::LoadMarkdown(p)] if p.ends_with("README.md")));
        // Di luar browser, shortcut tidak berlaku; Escape kembali ke browser.
        assert!(s.update(Action::OpenMarkdownCursor).is_empty());
        s.update(Action::CloseModal);
        assert_eq!(s.view, View::Browser);
        assert!(is_markdown(Path::new("a.MARKDOWN")) && !is_markdown(Path::new("a.txt")));
    }

    #[test]
    fn device_import_blocks_other_ops_and_undoes_as_one_step() {
        let mut s = ready();
        assert!(matches!(
            s.update(Action::ShowDevices)[..],
            [Effect::WatchDevices]
        ));
        assert_eq!(s.view, View::Devices);
        assert!(
            s.update(Action::BeginImport {
                label: "Importing from iPhone…".into()
            })
            .is_empty()
        );
        // Operasi file lain ditolak selama impor.
        s.update(Action::ShowBrowser);
        select(&mut s, 1);
        let fx = s.update(Action::TrashSelected);
        assert!(!fx.iter().any(|e| matches!(e, Effect::Run(_))));
        // Impor kedua juga ditolak.
        s.update(Action::BeginImport {
            label: "again".into(),
        });
        assert_eq!(s.busy.as_deref(), Some("Importing from iPhone…"));

        let record = crate::import_record(vec![], vec!["/b/IMG_1.HEIC".into()], "iPhone");
        let fx = s.update(Action::ImportFinished {
            record,
            imported: 1,
            skipped: 2,
            errors: vec!["IMG_9.MOV: device disconnected".into()],
        });
        assert!(s.busy.is_none());
        assert_eq!(s.undo.undo_label(), Some("Import 1 item from iPhone"));
        assert!(s.notices.iter().any(|n| n.text.contains("skipped 2")));
        assert!(s.notices.iter().any(|n| n.kind == NoticeKind::Error));
        assert!(fx.iter().any(|e| matches!(e, Effect::Scan { .. })));
    }

    #[test]
    fn view_modes_are_per_pane_and_saved() {
        let mut s = ready();
        let fx = s.update(Action::SetViewMode(ViewMode::Icons));
        assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)));
        assert_eq!(s.panes[0].mode(), ViewMode::Icons);
        assert_eq!(
            s.panes[1].mode(),
            ViewMode::List,
            "other pane keeps its mode"
        );
        assert_eq!(s.config.pane_modes, [ViewMode::Icons, ViewMode::List]);

        // Mode dimuat lagi dari config saat start.
        let (s2, _) = AppState::new(s.config.clone(), Path::new("/h"));
        assert_eq!(s2.panes[0].mode(), ViewMode::Icons);

        // ←/→ di Icons: item sebelah. Di List: tidak apa-apa.
        select(&mut s, 0);
        s.update(Action::MoveHorizontal(1));
        assert_eq!(s.panes[0].cursor(), Some(1));
        s.update(Action::SetViewMode(ViewMode::List));
        s.update(Action::MoveHorizontal(1));
        assert_eq!(s.panes[0].cursor(), Some(1));

        // Columns: → masuk ke folder di kursor, ← naik dengan folder asal terpilih.
        s.update(Action::SetViewMode(ViewMode::Columns));
        select(&mut s, 0); // sub/
        let fx = s.update(Action::MoveHorizontal(1));
        assert_eq!(s.panes[0].dir(), Path::new("/a/sub"));
        assert!(fx.iter().any(|e| matches!(e, Effect::Scan { .. })));
        s.update(Action::MoveHorizontal(-1));
        assert_eq!(s.panes[0].dir(), Path::new("/a"));
        // Pada file, → tidak berbuat apa-apa.
        let g = s.panes[0].generation();
        s.update(Action::ScanFinished {
            pane: 0,
            generation: g,
            result: Ok(vec![node("/a", "x.txt", false)]),
        });
        select(&mut s, 0);
        assert!(s.update(Action::MoveHorizontal(1)).is_empty());
    }

    #[test]
    fn connect_server_validates_remembers_and_favorites() {
        let (mut s, _) = AppState::new(config(), Path::new("/h"));
        // Alamat tidak sah: hanya notice error, modal tetap.
        s.update(Action::BeginConnectServer);
        let fx = s.update(Action::CommitModal("smb://192.168.1.10".into()));
        assert!(!fx.iter().any(|e| matches!(e, Effect::MountServer(_))));
        assert_eq!(s.modal, Some(Modal::ConnectServer));
        // IP + share sah: modal tutup, mount diminta.
        let fx = s.update(Action::CommitModal("192.168.1.10/Public".into()));
        assert!(fx.iter().any(
            |e| matches!(e, Effect::MountServer(a) if a.url() == "smb://192.168.1.10/Public")
        ));
        assert!(s.modal.is_none());
        // Berhasil: masuk daftar terakhir (tanpa duplikat, maksimum) dan panel aktif pindah.
        let url = "smb://192.168.1.10/Public".to_string();
        for _ in 0..2 {
            s.update(Action::ServerMounted {
                url: url.clone(),
                result: Ok("/Volumes/Public".into()),
            });
        }
        assert_eq!(s.config.recent_servers, vec![url.clone()]);
        assert_eq!(s.active_pane().dir(), Path::new("/Volumes/Public"));
        for n in 0..12 {
            s.update(Action::ServerMounted {
                url: format!("smb://10.0.0.{n}/s"),
                result: Ok("/Volumes/s".into()),
            });
        }
        assert_eq!(s.config.recent_servers.len(), MAX_RECENT_SERVERS);
        assert_eq!(s.config.recent_servers[0], "smb://10.0.0.11/s");
        // Gagal: tidak masuk daftar terakhir.
        s.update(Action::ServerMounted {
            url: "smb://9.9.9.9/x".into(),
            result: Err("timed out".into()),
        });
        assert!(
            !s.config
                .recent_servers
                .iter()
                .any(|u| u.contains("9.9.9.9"))
        );
        // Favorit: toggle menambah lalu menghapus; alamat dinormalkan.
        s.update(Action::ToggleServerFavorite("10.0.0.1/s".into()));
        assert_eq!(s.config.servers.len(), 1);
        assert_eq!(s.config.servers[0].url, "smb://10.0.0.1/s");
        s.update(Action::ToggleServerFavorite("smb://10.0.0.1/s".into()));
        assert!(s.config.servers.is_empty());
    }

    #[test]
    fn go_to_folder_flow() {
        let (mut s, _) = AppState::new(config(), Path::new("/h"));
        s.update(Action::BeginGoToFolder);
        assert_eq!(s.modal, Some(Modal::GoToFolder));
        // Mengetik meminta saran; hasil basi (generation lama) diabaikan.
        let fx = s.update(Action::GoToQuery("/tm".into()));
        let Some(Effect::CompleteGoTo { generation, .. }) = fx.first() else {
            panic!("expected CompleteGoTo, got {fx:?}");
        };
        let g = *generation;
        assert!(
            s.update(Action::GoToQuery("/tm".into())).is_empty(),
            "same text ignored"
        );
        s.update(Action::GoToSuggestions {
            generation: g - 1,
            items: vec!["/old".into()],
        });
        assert!(s.goto.items.is_empty());
        s.update(Action::GoToSuggestions {
            generation: g,
            items: vec!["/tmp".into(), "/tmpx".into()],
        });
        // Tanpa pilihan panah: Enter memeriksa teks yang diketik.
        let fx = s.update(Action::CommitModal("/tm".into()));
        assert!(matches!(fx.first(), Some(Effect::ResolveGoTo { text, .. }) if text == "/tm"));
        assert_eq!(
            s.modal,
            Some(Modal::GoToFolder),
            "stays open until resolved"
        );
        // Gagal: modal tetap; berhasil: modal tutup dan panel aktif pindah.
        s.update(Action::GoToResolved(Err("nope".into())));
        assert_eq!(s.modal, Some(Modal::GoToFolder));
        s.update(Action::GoToResolved(Ok("/tmp".into())));
        assert!(s.modal.is_none());
        assert_eq!(s.active_pane().dir(), Path::new("/tmp"));
        // ↑/↓ memilih saran; Enter membukanya langsung.
        s.update(Action::BeginGoToFolder);
        s.update(Action::GoToQuery("/v".into()));
        let g = s.goto.generation;
        s.update(Action::GoToSuggestions {
            generation: g,
            items: vec!["/var".into(), "/vol".into()],
        });
        s.update(Action::SearchMove(1));
        s.update(Action::SearchMove(1));
        assert_eq!(s.goto.selected, Some(1));
        s.update(Action::SearchMove(1));
        assert_eq!(s.goto.selected, Some(1), "stops at the end");
        s.update(Action::CommitModal("/v".into()));
        assert_eq!(s.active_pane().dir(), Path::new("/vol"));
    }

    #[test]
    fn empty_trash_needs_confirmation_and_reports() {
        let (mut s, _) = AppState::new(config(), Path::new("/h"));
        let trash = PathBuf::from("/h/.Trash");
        let fx = s.update(Action::BeginEmptyTrash);
        assert!(matches!(fx.as_slice(), [Effect::TrashStats(d)] if *d == trash));
        // Kosong: hanya notice, tanpa dialog.
        s.update(Action::TrashStatsLoaded {
            dir: trash.clone(),
            result: Ok(TrashStats::default()),
        });
        assert!(s.modal.is_none());
        // Ada isi: dialog konfirmasi; membatalkan tidak menghapus apa pun.
        s.update(Action::TrashStatsLoaded {
            dir: trash.clone(),
            result: Ok(TrashStats {
                count: 3,
                bytes: 500,
            }),
        });
        assert!(matches!(
            s.modal,
            Some(Modal::ConfirmEmptyTrash { count: 3, .. })
        ));
        assert!(
            !s.update(Action::CloseModal)
                .iter()
                .any(|e| matches!(e, Effect::EmptyTrash(_)))
        );
        // Konfirmasi: baru efek penghapusan keluar, dan panel yang membuka Trash dimuat ulang.
        s.update(Action::TrashStatsLoaded {
            dir: trash.clone(),
            result: Ok(TrashStats {
                count: 3,
                bytes: 500,
            }),
        });
        let fx = s.update(Action::CommitModal(String::new()));
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::EmptyTrash(d) if *d == trash))
        );
        s.update(Action::ShowTrash);
        assert_eq!(s.active_pane().dir(), trash);
        let fx = s.update(Action::TrashEmptied(Ok(Emptied {
            count: 3,
            bytes: 500,
            failed: vec![],
        })));
        assert!(
            fx.iter().any(|e| matches!(e, Effect::Scan { .. })),
            "Trash pane reloads"
        );
        // Gagal sebagian: dilaporkan sebagai error.
        s.update(Action::TrashEmptied(Ok(Emptied {
            count: 1,
            bytes: 1,
            failed: vec!["x: locked".into()],
        })));
        assert!(
            matches!(s.notices.last(), Some(n) if n.kind == NoticeKind::Error && n.text.contains("locked"))
        );
    }

    #[test]
    fn tabs_survive_a_restart() {
        let (mut s, _) = AppState::new(config(), Path::new("/h"));
        s.update(Action::ShowBrowser);
        s.update(Action::OpenInNewTab("/a/sub".into()));
        s.update(Action::OpenInNewTab("/b".into()));
        let dirs = s.tab_dirs(0);
        assert_eq!(dirs.len(), 3);
        s.update(Action::SelectTab { pane: 0, tab: 1 });
        let active = s.active_tab(0);
        s.remember_panes();
        // Panel dengan satu tab tidak menambah isi config.
        assert!(s.config.tabs[1].is_empty());

        let (s2, fx) = AppState::new(s.config.clone(), Path::new("/h"));
        assert_eq!(s2.tab_dirs(0), dirs);
        assert_eq!(s2.active_tab(0), active);
        assert_eq!(s2.active_pane().dir(), dirs[active]);
        assert_eq!(s2.tab_count(1), 1);
        assert!(fx.iter().any(|e| matches!(e, Effect::Scan { pane: 0, .. })));
        // Memilih tab lain sesudah pulih memindai foldernya.
        let mut s2 = s2;
        let fx = s2.update(Action::SelectTab { pane: 0, tab: 0 });
        assert!(fx.iter().any(|e| matches!(e, Effect::Scan { pane: 0, .. })));
        assert_eq!(s2.active_pane().dir(), dirs[0]);
    }

    #[test]
    fn eject_moves_panes_off_the_volume_first() {
        let mut s = ready();
        let vol = Volume {
            name: "Rustman".into(),
            path: "/Volumes/Rustman".into(),
        };
        s.update(Action::VolumesChanged(vec![vol.clone()]));
        s.update(Action::Navigate {
            pane: 1,
            path: "/Volumes/Rustman/app".into(),
        });
        let fx = s.update(Action::EjectVolume(vol.path.clone()));
        assert_eq!(s.panes[1].dir(), Path::new("/h"), "pane left the volume");
        assert_eq!(s.panes[0].dir(), Path::new("/a"), "other panes untouched");
        assert!(matches!(
            fx.last(),
            Some(Effect::Eject { name, .. }) if name == "Rustman"
        ));
        // Volume tak dikenal: tidak ada yang terjadi.
        assert!(
            s.update(Action::EjectVolume("/Volumes/Nope".into()))
                .is_empty()
        );

        // Gagal: volume tetap ada, pesan error.
        s.update(Action::EjectFinished {
            path: vol.path.clone(),
            name: vol.name.clone(),
            error: Some("in use".into()),
        });
        assert_eq!(s.volumes.len(), 1);
        assert!(
            s.notices
                .iter()
                .any(|n| n.kind == NoticeKind::Error && n.text.contains("in use"))
        );
        // Berhasil: volume hilang dari sidebar.
        s.update(Action::EjectFinished {
            path: vol.path,
            name: vol.name,
            error: None,
        });
        assert!(s.volumes.is_empty());
    }

    #[test]
    fn agents_page_loads_each_time_it_opens() {
        let mut s = ready();
        assert!(matches!(
            s.update(Action::ShowAgents)[..],
            [Effect::LoadAgents]
        ));
        assert_eq!(s.view, View::Agents);
        // Aksi panel tidak berlaku di halaman ini; Escape kembali ke browser.
        assert!(s.update(Action::TrashSelected).is_empty());
        s.update(Action::CloseModal);
        assert_eq!(s.view, View::Browser);
    }
}

#[cfg(test)]
mod tab_tests {
    use super::*;

    #[test]
    fn tabs_keep_their_own_folder_and_reject_old_scans() {
        let config = Config::with_home(Path::new("/h"));
        let (mut s, _) = AppState::new(config, Path::new("/h"));
        s.update(Action::ShowBrowser);
        s.update(Action::Navigate {
            pane: 0,
            path: "/a".into(),
        });
        s.update(Action::NewTab);
        s.update(Action::Navigate {
            pane: 0,
            path: "/b".into(),
        });
        assert_eq!(s.tab_dirs(0), [PathBuf::from("/a"), PathBuf::from("/b")]);
        let stale = s.active_pane().generation();
        s.update(Action::CycleTab(1));
        assert_eq!(s.active_pane().dir(), Path::new("/a"));
        assert!(s.active_pane().generation() > stale);
        s.update(Action::CloseActiveTab);
        assert_eq!(
            (s.tab_count(0), s.active_pane().dir()),
            (1, Path::new("/b"))
        );
        assert!(
            s.update(Action::CloseActiveTab).is_empty(),
            "tab terakhir tetap"
        );
    }
}
