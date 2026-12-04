use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use digidaw_finder_core::{
    CoreError, FsNode, ListOptions, Listing, SkippedEntry, SortSpec, sort_nodes,
};
use futures_channel::oneshot;
use rayon::prelude::*;

use crate::cancel::CancelToken;

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("scan cancelled")]
    Cancelled,
    #[error(transparent)]
    Core(#[from] CoreError),
}

#[derive(Debug)]
pub struct ScanOutput {
    pub dir: PathBuf,
    /// Sudah diurutkan sesuai `SortSpec` yang diminta.
    pub listing: Listing,
    pub elapsed: Duration,
}

/// Baca dan urutkan isi satu folder. `stat` dijalankan paralel di pool rayon saat ini.
pub fn scan_dir(
    dir: &Path,
    opts: ListOptions,
    sort: SortSpec,
    cancel: &CancelToken,
) -> Result<ScanOutput, ScanError> {
    let start = Instant::now();
    let read = std::fs::read_dir(dir).map_err(|source| CoreError::Io {
        op: "read folder",
        path: dir.to_path_buf(),
        source,
    })?;

    let mut paths = Vec::new();
    let mut skipped = Vec::new();
    for (i, entry) in read.enumerate() {
        if i % 1024 == 0 && cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        match entry {
            Ok(e) => paths.push(e.path()),
            Err(e) => skipped.push(SkippedEntry {
                path: dir.to_path_buf(),
                reason: e.to_string(),
            }),
        }
    }

    let results: Vec<_> = paths
        .into_par_iter()
        .map(|p| {
            if cancel.is_cancelled() {
                return None;
            }
            Some(FsNode::from_path(&p).map_err(|e| SkippedEntry {
                path: p,
                reason: e.to_string(),
            }))
        })
        .collect();
    if cancel.is_cancelled() {
        return Err(ScanError::Cancelled);
    }

    let mut nodes = Vec::with_capacity(results.len());
    for r in results.into_iter().flatten() {
        match r {
            Ok(n) if n.hidden && !opts.show_hidden => {}
            Ok(n) => nodes.push(n),
            Err(s) => skipped.push(s),
        }
    }
    sort_nodes(&mut nodes, sort);

    Ok(ScanOutput {
        dir: dir.to_path_buf(),
        listing: Listing { nodes, skipped },
        elapsed: start.elapsed(),
    })
}

/// Pool thread khusus I/O direktori.
#[derive(Clone)]
pub struct Scanner {
    pool: Arc<rayon::ThreadPool>,
}

impl Scanner {
    pub fn new() -> Result<Self, rayon::ThreadPoolBuildError> {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("digidaw-finder-scan-{i}"))
            .build()?;
        Ok(Self {
            pool: Arc::new(pool),
        })
    }

    /// Jalankan scan di pool. Drop handle (atau future-nya) membatalkan scan.
    pub fn scan(&self, dir: PathBuf, opts: ListOptions, sort: SortSpec) -> ScanHandle {
        let cancel = CancelToken::new();
        let (tx, rx) = oneshot::channel();
        let token = cancel.clone();
        self.pool.spawn(move || {
            let result = scan_dir(&dir, opts, sort, &token);
            let _ = tx.send(result);
        });
        ScanHandle { rx, cancel }
    }

    /// Jalankan pekerjaan apa pun di pool I/O dan tunggu hasilnya secara async.
    pub fn run<R: Send + 'static>(
        &self,
        f: impl FnOnce() -> R + Send + 'static,
    ) -> oneshot::Receiver<R> {
        let (tx, rx) = oneshot::channel();
        self.pool.spawn(move || {
            let _ = tx.send(f());
        });
        rx
    }
}

pub struct ScanHandle {
    rx: oneshot::Receiver<Result<ScanOutput, ScanError>>,
    cancel: CancelToken,
}

impl ScanHandle {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub async fn result(mut self) -> Result<ScanOutput, ScanError> {
        (&mut self.rx).await.unwrap_or(Err(ScanError::Cancelled))
    }
}

impl Drop for ScanHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use digidaw_finder_core::{SortDirection, SortKey};
    use std::fs;

    fn make_files(dir: &Path, n: usize) {
        for i in 0..n {
            fs::write(dir.join(format!("file{i}.txt")), b"x").unwrap();
        }
    }

    #[test]
    fn scans_and_sorts_10k_files_quickly() {
        let tmp = tempfile::tempdir().unwrap();
        make_files(tmp.path(), 10_000);
        fs::create_dir(tmp.path().join("zzz-folder")).unwrap();
        let out = scan_dir(
            tmp.path(),
            ListOptions::default(),
            SortSpec::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(out.listing.nodes.len(), 10_001);
        assert_eq!(out.listing.nodes[0].name, "zzz-folder");
        assert_eq!(out.listing.nodes[1].name, "file0.txt");
        assert_eq!(out.listing.nodes[10_000].name, "file9999.txt");
        eprintln!("scan 10k: {:?}", out.elapsed);
        assert!(out.elapsed < Duration::from_secs(2), "{:?}", out.elapsed);
    }

    #[test]
    fn cancelled_scan_returns_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        make_files(tmp.path(), 10);
        let token = CancelToken::new();
        token.cancel();
        let r = scan_dir(
            tmp.path(),
            ListOptions::default(),
            SortSpec::default(),
            &token,
        );
        assert!(matches!(r, Err(ScanError::Cancelled)));
    }

    #[test]
    fn scanner_runs_on_pool() {
        let tmp = tempfile::tempdir().unwrap();
        make_files(tmp.path(), 3);
        let scanner = Scanner::new().unwrap();
        let sort = SortSpec {
            key: SortKey::Name,
            direction: SortDirection::Descending,
        };
        let handle = scanner.scan(tmp.path().to_path_buf(), ListOptions::default(), sort);
        let out = futures_executor_block_on(handle.result()).unwrap();
        let names: Vec<_> = out.listing.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["file2.txt", "file1.txt", "file0.txt"]);
    }

    #[test]
    fn missing_dir_is_error() {
        let r = scan_dir(
            Path::new("/definitely/not/here"),
            ListOptions::default(),
            SortSpec::default(),
            &CancelToken::new(),
        );
        assert!(matches!(r, Err(ScanError::Core(_))));
    }

    /// Executor minimal untuk test (menghindari dependensi tambahan).
    fn futures_executor_block_on<F: std::future::Future>(f: F) -> F::Output {
        use std::task::{Context, Poll, Wake, Waker};
        struct ThreadWaker(std::thread::Thread);
        impl Wake for ThreadWaker {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let mut f = std::pin::pin!(f);
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
            std::thread::park_timeout(Duration::from_millis(50));
        }
    }
}
