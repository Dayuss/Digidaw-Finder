//! Bandingkan & sinkronkan dua panel, dan rename massal.

use std::path::{Path, PathBuf};

use super::{Action, AppState, Effect, FileOp, NoticeKind, View};
use crate::batch_rename::{self, RenameItem, RenamePreview, RenameRule};
use crate::compare::{
    CompareEntry, CompareStatus, SyncAction, SyncCopy, SyncDirection, default_action, next_action,
    sync_plan,
};

/// Halaman Compare: dua akar folder, hasil perbandingan, dan aksi per baris.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareState {
    pub left: PathBuf,
    pub right: PathBuf,
    pub entries: Vec<CompareEntry>,
    /// Sejajar dengan `entries`.
    pub actions: Vec<SyncAction>,
    pub direction: SyncDirection,
    pub loading: bool,
    pub generation: u64,
    pub error: Option<String>,
    pub show_same: bool,
}

impl CompareState {
    fn new(left: PathBuf, right: PathBuf, generation: u64) -> Self {
        Self {
            left,
            right,
            entries: Vec::new(),
            actions: Vec::new(),
            direction: SyncDirection::default(),
            loading: true,
            generation,
            error: None,
            show_same: false,
        }
    }

    /// Indeks baris yang ditampilkan (identik disembunyikan kecuali diminta).
    pub fn visible(&self) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|&i| self.show_same || self.entries[i].status != CompareStatus::Same)
            .collect()
    }

    pub fn count(&self, status: CompareStatus) -> usize {
        self.entries.iter().filter(|e| e.status == status).count()
    }

    pub fn plan(&self) -> Vec<SyncCopy> {
        sync_plan(&self.left, &self.right, &self.entries, &self.actions)
    }

    fn apply_direction(&mut self) {
        self.actions = self
            .entries
            .iter()
            .map(|e| default_action(e.status, self.direction))
            .collect();
    }
}

/// Halaman Rename: item terpilih, aturan, dan pratinjau yang selalu sesuai aturan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchRenameState {
    pub dir: PathBuf,
    pub items: Vec<RenameItem>,
    /// Path lain yang terlihat di panel (untuk deteksi bentrok per folder).
    pub existing: Vec<PathBuf>,
    pub rule: RenameRule,
    /// `Err` = pola regex tidak valid.
    pub preview: Result<Vec<RenamePreview>, String>,
}

impl BatchRenameState {
    pub fn changes(&self) -> usize {
        self.preview
            .as_ref()
            .map(|p| p.iter().filter(|p| p.changes()).count())
            .unwrap_or(0)
    }

    pub fn problems(&self) -> usize {
        self.preview
            .as_ref()
            .map(|p| p.iter().filter(|p| p.problem.is_some()).count())
            .unwrap_or(0)
    }

    fn refresh(&mut self) {
        self.preview = batch_rename::preview(&self.items, &self.rule, &self.existing);
    }
}

fn nested(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

impl AppState {
    /// `Err` = bukan aksi halaman Compare/Rename.
    pub(super) fn update_power(&mut self, action: Action) -> Result<Vec<Effect>, Box<Action>> {
        use Action as A;
        let fx = match action {
            A::ShowCompare => self.start_compare(),
            A::RefreshCompare => match &self.compare {
                Some(c) => {
                    let (l, r) = (c.left.clone(), c.right.clone());
                    self.run_compare(l, r)
                }
                None => self.start_compare(),
            },
            A::SwapCompareSides => match &self.compare {
                Some(c) => {
                    let (l, r) = (c.right.clone(), c.left.clone());
                    self.run_compare(l, r)
                }
                None => Vec::new(),
            },
            A::CompareFinished { generation, result } => {
                if let Some(c) = self.compare.as_mut().filter(|c| c.generation == generation) {
                    c.loading = false;
                    match result {
                        Ok(entries) => {
                            c.entries = entries;
                            c.error = None;
                            c.apply_direction();
                        }
                        Err(e) => {
                            c.entries.clear();
                            c.actions.clear();
                            c.error = Some(e);
                        }
                    }
                }
                Vec::new()
            }
            A::SetSyncDirection(d) => {
                if let Some(c) = &mut self.compare {
                    c.direction = d;
                    c.apply_direction();
                }
                Vec::new()
            }
            A::CycleSyncAction(ix) => {
                if let Some(c) = &mut self.compare
                    && let (Some(e), Some(a)) = (c.entries.get(ix), c.actions.get(ix))
                {
                    c.actions[ix] = next_action(e, *a);
                }
                Vec::new()
            }
            A::ToggleShowSame => {
                if let Some(c) = &mut self.compare {
                    c.show_same = !c.show_same;
                }
                Vec::new()
            }
            A::RunSync => {
                let copies = self.compare.as_ref().map(|c| c.plan()).unwrap_or_default();
                if copies.is_empty() {
                    return Ok(vec![self.notice(NoticeKind::Info, "Nothing to sync")]);
                }
                self.start_op(FileOp::Sync { copies })
            }
            A::SetRenameRule(rule) => {
                if let Some(r) = &mut self.batch_rename {
                    r.rule = rule;
                    r.refresh();
                }
                Vec::new()
            }
            A::CommitBatchRename => self.commit_batch_rename(),
            other => return Err(Box::new(other)),
        };
        Ok(fx)
    }

    fn start_compare(&mut self) -> Vec<Effect> {
        if self.panes.len() < 2 {
            let msg = "Open a second pane to compare two folders";
            return vec![self.notice(NoticeKind::Info, msg)];
        }
        // Panel dengan indeks lebih kecil = kiri, seperti di layar.
        let (a, b) = (self.active.min(self.other()), self.active.max(self.other()));
        let (l, r) = (
            self.panes[a].dir().to_path_buf(),
            self.panes[b].dir().to_path_buf(),
        );
        self.run_compare(l, r)
    }

    pub(super) fn run_compare(&mut self, left: PathBuf, right: PathBuf) -> Vec<Effect> {
        if left == right {
            return vec![self.notice(NoticeKind::Info, "Both panes show the same folder")];
        }
        if nested(&left, &right) {
            let msg = "One folder is inside the other. Choose two separate folders.";
            return vec![self.notice(NoticeKind::Info, msg)];
        }
        let generation = self.compare.as_ref().map_or(1, |c| c.generation + 1);
        let keep = self.compare.as_ref().map(|c| (c.direction, c.show_same));
        let mut state = CompareState::new(left.clone(), right.clone(), generation);
        if let Some((direction, show_same)) = keep {
            state.direction = direction;
            state.show_same = show_same;
        }
        self.compare = Some(state);
        self.view = View::Compare;
        vec![Effect::CompareFolders {
            generation,
            left,
            right,
        }]
    }

    /// F2/Enter dengan banyak item terpilih membuka halaman rename massal.
    pub(super) fn begin_batch_rename(&mut self, paths: &[PathBuf]) -> Vec<Effect> {
        let pane = self.active_pane();
        let items: Vec<RenameItem> = pane
            .nodes()
            .iter()
            .filter(|n| paths.contains(&n.path))
            .map(|n| RenameItem {
                path: n.path.clone(),
                name: n.name.clone(),
                is_dir: n.is_dir && !n.is_symlink,
                modified: n.modified,
            })
            .collect();
        let existing = pane
            .nodes()
            .iter()
            .filter(|n| !paths.contains(&n.path))
            .map(|n| n.path.clone())
            .collect();
        let mut state = BatchRenameState {
            dir: pane.dir().to_path_buf(),
            items,
            existing,
            rule: RenameRule::default(),
            preview: Ok(Vec::new()),
        };
        state.refresh();
        self.batch_rename = Some(state);
        self.view = View::BatchRename;
        Vec::new()
    }

    fn commit_batch_rename(&mut self) -> Vec<Effect> {
        let Some(state) = &self.batch_rename else {
            return Vec::new();
        };
        let renames: Vec<(PathBuf, String)> = match &state.preview {
            Ok(p) => p
                .iter()
                .filter(|p| p.changes())
                .map(|p| (p.path.clone(), p.new.clone()))
                .collect(),
            Err(e) => {
                let e = e.clone();
                return vec![self.notice(NoticeKind::Error, e)];
            }
        };
        if state.problems() > 0 {
            let msg = "Some new names clash or are not valid. Fix them first.";
            return vec![self.notice(NoticeKind::Info, msg)];
        }
        if renames.is_empty() {
            return vec![self.notice(NoticeKind::Info, "No names change")];
        }
        let fx = self.start_op(FileOp::BatchRename { renames });
        if matches!(fx.first(), Some(Effect::Run(_))) {
            self.batch_rename = None;
            self.view = View::Browser;
        }
        fx
    }
}
