//! Scanning, watcher, indeks nama, pencarian isi, dan info folder.
//!
//! Semua I/O berat berjalan di thread pool (rayon / walker paralel `ignore`), bukan di thread UI.

mod agents;
mod cancel;
mod clean;
mod compare;
mod content;
mod dev;
mod dupes;
mod folders;
mod names;
mod scan;
mod watch;
mod web;

pub use agents::{
    AGENT_MARKERS, AgentProject, AgentsReport, ListeningPort, McpServer, McpTransport, TokenUsage,
    agent_markers, agents_report, claude_code_usage, find_agent_projects, listening_ports,
    mcp_servers, parse_lsof_cwd, parse_lsof_listen, parse_mcp_servers,
};
pub use cancel::CancelToken;
pub use clean::{CleanThresholds, LastUsed, collect_downloads, evaluate_clean, largest_folders};
pub use compare::{CompareError, MAX_COMPARE_ITEMS, compare_dirs};
pub use content::{ContentHit, ContentLimits, is_binary, search_contents, search_file};
pub use dev::{
    GitInfo, INACTIVE_PROJECT_DAYS, InstalledReport, Manager, Package, counts,
    cross_manager_duplicates, dev_caches, git_info, installed_packages, launch, rarely_used,
};
pub use dupes::{DupGroup, find_duplicates};
pub use folders::{FolderSize, RecentFile, count_items, folder_size, recent_files};
pub use names::{IndexScope, NameHit, NameIndex, NameResults, SharedIndex};
pub use scan::{ScanError, ScanHandle, ScanOutput, Scanner, scan_dir};
pub use watch::{DirWatcher, WatchEvent};
pub use web::{cached_image, fetch_image, fetch_link_preview, parse_preview, resolve_url};
