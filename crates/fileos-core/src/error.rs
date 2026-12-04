use std::io;
use std::path::{Path, PathBuf};

/// Error operasi inti.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("{op} failed for {path}: {source}")]
    Io {
        op: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("an item named \"{}\" already exists", .0.display())]
    AlreadyExists(PathBuf),
    #[error("invalid name: {0:?}")]
    InvalidName(String),
    #[error("cannot copy or move a folder into itself: {}", .0.display())]
    IntoItself(PathBuf),
    #[error("folder is not empty: {}", .0.display())]
    NotEmpty(PathBuf),
    #[error("could not move {} to Trash: {reason}", .path.display())]
    Trash { path: PathBuf, reason: String },
}

pub type Result<T> = std::result::Result<T, CoreError>;

pub(crate) trait IoContext<T> {
    fn ctx(self, op: &'static str, path: &Path) -> Result<T>;
}

impl<T> IoContext<T> for io::Result<T> {
    fn ctx(self, op: &'static str, path: &Path) -> Result<T> {
        self.map_err(|source| {
            if source.kind() == io::ErrorKind::AlreadyExists {
                CoreError::AlreadyExists(path.to_path_buf())
            } else {
                CoreError::Io {
                    op,
                    path: path.to_path_buf(),
                    source,
                }
            }
        })
    }
}
