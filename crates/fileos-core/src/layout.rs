//! Susunan panel: 1–4 folder dalam satu jendela.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const MAX_PANES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    Single,
    /// Dua panel kiri-kanan.
    #[default]
    Columns2,
    /// Dua panel atas-bawah.
    Rows2,
    Columns3,
    /// 2×2.
    Grid4,
}

impl LayoutKind {
    pub const ALL: [LayoutKind; 5] = [
        Self::Single,
        Self::Columns2,
        Self::Rows2,
        Self::Columns3,
        Self::Grid4,
    ];

    pub fn pane_count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Columns2 | Self::Rows2 => 2,
            Self::Columns3 => 3,
            Self::Grid4 => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "Single",
            Self::Columns2 => "Side by side",
            Self::Rows2 => "Stacked",
            Self::Columns3 => "Three columns",
            Self::Grid4 => "Grid",
        }
    }

    /// Baris-baris panel: tiap elemen adalah indeks panel dalam satu baris.
    pub fn rows(self) -> Vec<Vec<usize>> {
        match self {
            Self::Single => vec![vec![0]],
            Self::Columns2 => vec![vec![0, 1]],
            Self::Rows2 => vec![vec![0], vec![1]],
            Self::Columns3 => vec![vec![0, 1, 2]],
            Self::Grid4 => vec![vec![0, 1], vec![2, 3]],
        }
    }
}

/// Susunan bernama yang bisa dibuka kembali.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLayout {
    pub name: String,
    pub kind: LayoutKind,
    pub panes: Vec<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_cover_every_pane_once() {
        for kind in LayoutKind::ALL {
            let mut all: Vec<usize> = kind.rows().into_iter().flatten().collect();
            all.sort();
            assert_eq!(all, (0..kind.pane_count()).collect::<Vec<_>>(), "{kind:?}");
            assert!(kind.pane_count() <= MAX_PANES);
        }
    }
}
