//! Pratinjau lewat framework sistem: halaman PDF (PDFKit) dan thumbnail (Quick Look).
//! Semua fungsi menghasilkan bytes PNG dan **memblokir**, jadi panggil dari thread pool,
//! bukan thread UI.
//!
//! Signature dicek dari objc2-pdf-kit 0.3.2 (`PDFDocument::initWithURL`, `pageCount`,
//! `pageAtIndex`, `PDFPage::boundsForBox`, `thumbnailOfSize_forBox`) dan
//! objc2-quick-look-thumbnailing 0.3.2 (`QLThumbnailGenerator::sharedGenerator`,
//! `generateBestRepresentationForRequest_completionHandler` dengan
//! `DynBlock<dyn Fn(*mut QLThumbnailRepresentation, *mut NSError)>`).

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSDictionary, NSError, NSSize, NSURL};
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument};
use objc2_quick_look_thumbnailing::{
    QLThumbnailGenerationRequest, QLThumbnailGenerationRequestRepresentationTypes,
    QLThumbnailGenerator, QLThumbnailRepresentation,
};

const QL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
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
}

/// Ubah `NSImage` menjadi PNG.
fn png_bytes(image: &NSImage) -> Result<Vec<u8>, PreviewError> {
    let tiff = image.TIFFRepresentation().ok_or(PreviewError::Encode)?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or(PreviewError::Encode)?;
    let props = NSDictionary::new();
    // SAFETY: kamus properti kosong bertipe benar untuk representationUsingType.
    let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) }
        .ok_or(PreviewError::Encode)?;
    Ok(png.to_vec())
}

fn open_pdf(path: &Path) -> Result<objc2::rc::Retained<PDFDocument>, PreviewError> {
    let url = NSURL::from_file_path(path).ok_or(PreviewError::InvalidPath)?;
    // SAFETY: URL file valid; initWithURL mengembalikan nil jika gagal (ditangani).
    unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &url) }.ok_or(PreviewError::Unreadable)
}

/// Jumlah halaman PDF.
pub fn pdf_page_count(path: &Path) -> Result<usize, PreviewError> {
    let doc = open_pdf(path)?;
    // SAFETY: dokumen valid.
    Ok(unsafe { doc.pageCount() })
}

/// Render halaman `index` (mulai 0) dengan sisi terpanjang `max_side` titik.
pub fn render_pdf_page(path: &Path, index: usize, max_side: f64) -> Result<Vec<u8>, PreviewError> {
    let doc = open_pdf(path)?;
    // SAFETY: dokumen valid; indeks dicek terhadap pageCount.
    let page = unsafe {
        if index >= doc.pageCount() {
            return Err(PreviewError::NoSuchPage(index));
        }
        doc.pageAtIndex(index)
    }
    .ok_or(PreviewError::NoSuchPage(index))?;
    // SAFETY: halaman valid; MediaBox selalu ada.
    let bounds = unsafe { page.boundsForBox(PDFDisplayBox::MediaBox) };
    let (w, h) = (bounds.size.width.max(1.0), bounds.size.height.max(1.0));
    let scale = max_side / w.max(h);
    let size = NSSize::new((w * scale).round(), (h * scale).round());
    // SAFETY: ukuran positif; PDFKit menggambar ke NSImage baru (aman di luar main thread).
    let image = unsafe { page.thumbnailOfSize_forBox(size, PDFDisplayBox::MediaBox) };
    png_bytes(&image)
}

/// Thumbnail Quick Look (format apa pun yang didukung sistem: HEIC, RAW, video, dokumen…).
/// `side` dalam titik, `scale` faktor layar (mis. 2.0 untuk Retina).
pub fn quicklook_thumbnail(path: &Path, side: f64, scale: f64) -> Result<Vec<u8>, PreviewError> {
    let url = NSURL::from_file_path(path).ok_or(PreviewError::InvalidPath)?;
    let (tx, rx) = mpsc::sync_channel::<Result<Vec<u8>, PreviewError>>(1);

    let handler = RcBlock::new(
        move |rep: *mut QLThumbnailRepresentation, err: *mut NSError| {
            // SAFETY: Quick Look memberi pointer valid (atau null) selama callback berjalan.
            let result = match unsafe { rep.as_ref() } {
                Some(rep) => {
                    let image = unsafe { rep.NSImage() };
                    png_bytes(&image)
                }
                None => {
                    let reason = unsafe { err.as_ref() }
                        .map(|e| e.localizedDescription().to_string())
                        .unwrap_or_else(|| "unknown error".into());
                    Err(PreviewError::Unavailable(reason))
                }
            };
            // Penerima mungkin sudah timeout; abaikan.
            let _ = tx.try_send(result);
        },
    );

    // SAFETY: argumen valid; generator milik sistem dan thread-safe. Handler dipanggil sekali
    // di antrean milik Quick Look.
    unsafe {
        let request =
            QLThumbnailGenerationRequest::initWithFileAtURL_size_scale_representationTypes(
                QLThumbnailGenerationRequest::alloc(),
                &url,
                CGSize::new(side, side),
                scale,
                QLThumbnailGenerationRequestRepresentationTypes::Thumbnail,
            );
        QLThumbnailGenerator::sharedGenerator()
            .generateBestRepresentationForRequest_completionHandler(&request, &handler);
    }
    rx.recv_timeout(QL_TIMEOUT)
        .map_err(|_| PreviewError::Timeout)?
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_MAGIC: &[u8] = b"\x89PNG";

    /// PDF satu halaman minimal (PDFKit memperbaiki tabel xref sendiri).
    fn tiny_pdf() -> Vec<u8> {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>",
            "<< /Length 21 >>\nstream\n0 0 1 rg 10 10 50 50 re f\nendstream",
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for off in offsets {
            out.extend(format!("{off:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .bytes(),
        );
        out
    }

    #[test]
    fn renders_pdf_page_to_png() {
        let tmp = tempfile::tempdir().unwrap();
        let pdf = tmp.path().join("doc.pdf");
        std::fs::write(&pdf, tiny_pdf()).unwrap();
        assert_eq!(pdf_page_count(&pdf).unwrap(), 1);
        let png = render_pdf_page(&pdf, 0, 400.0).unwrap();
        assert!(png.starts_with(PNG_MAGIC));
        assert!(matches!(
            render_pdf_page(&pdf, 3, 400.0),
            Err(PreviewError::NoSuchPage(3))
        ));
        let bad = tmp.path().join("bad.pdf");
        std::fs::write(&bad, b"not a pdf").unwrap();
        assert!(render_pdf_page(&bad, 0, 100.0).is_err());
    }

    #[test]
    fn quicklook_thumbnail_for_pdf() {
        let tmp = tempfile::tempdir().unwrap();
        let pdf = tmp.path().join("doc.pdf");
        std::fs::write(&pdf, tiny_pdf()).unwrap();
        let png = quicklook_thumbnail(&pdf, 128.0, 2.0).unwrap();
        assert!(png.starts_with(PNG_MAGIC));
    }
}
