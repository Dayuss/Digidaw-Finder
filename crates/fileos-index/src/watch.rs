//! Watcher folder aktif via FSEvents (`notify` backend default macOS: `macos_fsevent`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// Path yang berubah (sudah di-debounce).
    Changed(Vec<PathBuf>),
    /// Event terlewat; baca ulang seluruh folder.
    Rescan,
    Error(String),
}

/// Mengawasi folder. Berhenti saat di-drop.
pub struct DirWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
}

impl DirWatcher {
    pub fn watch(
        dir: &Path,
        debounce: Duration,
    ) -> Result<(Self, UnboundedReceiver<WatchEvent>), notify::Error> {
        Self::watch_mode(dir, debounce, RecursiveMode::NonRecursive)
    }

    /// Awasi seluruh pohon di bawah `dir` (FSEvents efisien untuk ini).
    pub fn watch_recursive(
        dir: &Path,
        debounce: Duration,
    ) -> Result<(Self, UnboundedReceiver<WatchEvent>), notify::Error> {
        Self::watch_mode(dir, debounce, RecursiveMode::Recursive)
    }

    fn watch_mode(
        dir: &Path,
        debounce: Duration,
        mode: RecursiveMode,
    ) -> Result<(Self, UnboundedReceiver<WatchEvent>), notify::Error> {
        let (tx, rx) = unbounded();
        let mut debouncer = new_debouncer(debounce, move |res: DebounceEventResult| {
            let event = match res {
                Ok(DebouncedEventBatch::Events(events)) => {
                    WatchEvent::Changed(events.into_iter().map(|e| e.path).collect())
                }
                Ok(DebouncedEventBatch::Rescan) => WatchEvent::Rescan,
                Ok(_) => WatchEvent::Rescan,
                Err(e) => WatchEvent::Error(e.to_string()),
            };
            let _ = tx.unbounded_send(event);
        })?;
        debouncer.watcher().watch(dir, mode)?;
        Ok((
            Self {
                _debouncer: debouncer,
            },
            rx,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn reports_new_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let (_w, mut rx) = DirWatcher::watch(&dir, Duration::from_millis(100)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(dir.join("new.txt"), "x").unwrap();

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match rx.try_recv() {
                Ok(WatchEvent::Changed(paths)) if paths.iter().any(|p| p.ends_with("new.txt")) => {
                    return;
                }
                Ok(WatchEvent::Rescan) => return,
                _ if Instant::now() > deadline => panic!("no watch event within 10s"),
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}
