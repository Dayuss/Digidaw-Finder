//! Drag file dari Digidaw Finder ke aplikasi lain lewat `NSDraggingSession`.
//!
//! GPUI 0.2.2 hanya menerima drop file (NSFilenamesPboardType) dan tidak bisa memulai drag
//! native, jadi sesi dimulai langsung pada `NSView` milik jendela GPUI.
//! Signature dicek dari objc2-app-kit 0.3.2:
//! - `NSView::beginDraggingSessionWithItems_event_source(&self, &NSArray<NSDraggingItem>,
//!   &NSEvent, &ProtocolObject<dyn NSDraggingSource>) -> Retained<NSDraggingSession>`
//! - `NSDraggingItem::initWithPasteboardWriter(Allocated<Self>,
//!   &ProtocolObject<dyn NSPasteboardWriting>)`; `NSURL: NSPasteboardWriting`.

use std::cell::RefCell;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
    NSDraggingSource, NSEventType, NSView, NSWorkspace,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Debug, thiserror::Error)]
pub enum DragError {
    #[error("drag must start on the main thread")]
    NotMainThread,
    #[error("window has no AppKit view")]
    NoView,
    #[error("no mouse event to start the drag from")]
    NoMouseEvent,
    #[error("nothing to drag")]
    Empty,
}

define_class!(
    // SAFETY: NSObject tidak punya syarat subclassing; kelas ini tidak mengimplementasikan Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DigidawFinderDragSource"]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operation_mask(
            &self,
            _session: &NSDraggingSession,
            _context: NSDraggingContext,
        ) -> NSDragOperation {
            // Hanya Copy/Generic: aplikasi tujuan tidak boleh memindahkan (menghapus) file
            // asli tanpa sepengetahuan Digidaw Finder.
            NSDragOperation::Copy | NSDragOperation::Generic
        }
    }
);

impl DragSource {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: `init` milik NSObject selalu aman dipanggil pada objek yang baru dialokasi.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    // Simpan sumber drag terakhir agar tetap hidup selama sesi berlangsung.
    static LAST_SOURCE: RefCell<Option<Retained<DragSource>>> = const { RefCell::new(None) };
}

const ICON_SIZE: f64 = 48.0;

/// Mulai drag native untuk `paths` dari jendela `window`. Harus dipanggil dari handler mouse
/// (event saat ini harus event mouse) di main thread.
pub fn start_file_drag(window: &impl HasWindowHandle, paths: &[PathBuf]) -> Result<(), DragError> {
    let mtm = MainThreadMarker::new().ok_or(DragError::NotMainThread)?;
    let handle = window.window_handle().map_err(|_| DragError::NoView)?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return Err(DragError::NoView);
    };
    // SAFETY: GPUI mengisi `ns_view` dengan NSView jendela yang hidup selama `window`
    // dipinjam; kita hanya memakainya di dalam fungsi ini.
    let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };

    let event = NSApplication::sharedApplication(mtm)
        .currentEvent()
        .filter(|e| {
            matches!(
                e.r#type(),
                NSEventType::LeftMouseDragged | NSEventType::LeftMouseDown
            )
        })
        .ok_or(DragError::NoMouseEvent)?;
    let origin = view.convertPoint_fromView(event.locationInWindow(), None);

    let workspace = NSWorkspace::sharedWorkspace();
    let items: Vec<Retained<NSDraggingItem>> = paths
        .iter()
        .filter_map(|path| {
            let url = NSURL::from_file_path(path)?;
            let writer = ProtocolObject::from_ref(&*url);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let icon = workspace.iconForFile(&NSString::from_str(&path.to_string_lossy()));
            let frame = NSRect::new(
                NSPoint::new(origin.x - ICON_SIZE / 2.0, origin.y - ICON_SIZE / 2.0),
                NSSize::new(ICON_SIZE, ICON_SIZE),
            );
            // SAFETY: `contents` menerima NSImage (didokumentasikan untuk dragging frame).
            unsafe { item.setDraggingFrame_contents(frame, Some(&icon)) };
            Some(item)
        })
        .collect();
    if items.is_empty() {
        return Err(DragError::Empty);
    }

    let source = DragSource::new(mtm);
    let array = NSArray::from_retained_slice(&items);
    let _session = view.beginDraggingSessionWithItems_event_source(
        &array,
        &event,
        ProtocolObject::from_ref(&*source),
    );
    LAST_SOURCE.with(|s| *s.borrow_mut() = Some(source));
    Ok(())
}

#[cfg(test)]
mod tests {
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    #[allow(deprecated)]
    use objc2_app_kit::{NSFilenamesPboardType, NSPasteboard, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSString, NSURL};

    /// GPUI menerima drop lewat NSFilenamesPboardType (legacy). Pastikan item NSURL yang kita
    /// tulis bisa dibaca sebagai tipe itu, agar drag internal (panel → panel/shelf) berfungsi.
    #[test]
    #[allow(deprecated)] // GPUI 0.2.2 sendiri masih membaca tipe legacy ini.
    fn file_urls_are_readable_as_filenames() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.txt");
        std::fs::write(&a, "x").unwrap();

        let board = NSPasteboard::pasteboardWithUniqueName();
        board.clearContents();
        let url = NSURL::from_file_path(&a).unwrap();
        let writers: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
            vec![ProtocolObject::from_retained(url)];
        assert!(board.writeObjects(&NSArray::from_retained_slice(&writers)));

        // SAFETY: konstanta AppKit statis.
        let kind = unsafe { NSFilenamesPboardType };
        let list = board
            .propertyListForType(kind)
            .expect("filenames type available");
        let list = list.downcast::<NSArray>().expect("array of filenames");
        let first = list.firstObject().expect("one filename");
        let first = first.downcast::<NSString>().expect("filename string");
        assert_eq!(first.to_string(), a.to_string_lossy());
    }
}
