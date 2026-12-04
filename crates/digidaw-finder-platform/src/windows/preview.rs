//! Thumbnail & PDF: belum diimplementasikan di Windows (kandidat: `IShellItemImageFactory`
//! + WIC untuk thumbnail, PDFium atau WinRT `PdfDocument` untuk PDF; lihat ADR 0012).
//!
//! Stub menjaga nama tipe/fungsi yang dipakai `ui/src/previews.rs`.

use std::path::Path;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PreviewError {
    #[error("invalid path")]
    InvalidPath,
    #[error("the document could not be opened")]
    Unreadable,
    #[error("page {0} does not exist")]
    NoSuchPage(usize),
    #[error("image conversion failed")]
    Encode,
    #[error("no preview available: {0}")]
    Unavailable(String),
    #[error("preview timed out")]
    Timeout,
    #[error("preview is not implemented on this platform yet")]
    Unsupported,
}

pub fn pdf_page_count(_path: &Path) -> Result<usize, PreviewError> {
    Err(PreviewError::Unsupported)
}

pub fn render_pdf_page(
    _path: &Path,
    _index: usize,
    _max_side: f64,
) -> Result<Vec<u8>, PreviewError> {
    Err(PreviewError::Unsupported)
}

pub fn quicklook_thumbnail(_path: &Path, _side: f64, _scale: f64) -> Result<Vec<u8>, PreviewError> {
    Err(PreviewError::Unsupported)
}
