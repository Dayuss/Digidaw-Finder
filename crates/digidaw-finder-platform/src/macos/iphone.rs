//! iPhone/kamera lewat ImageCaptureCore: deteksi perangkat, daftar media, unduh file.
//!
//! Semua callback ImageCaptureCore datang di main thread; delegate di sini meneruskannya sebagai
//! [`DeviceEvent`] ke closure milik UI. File di perangkat tidak pernah dihapus atau diubah.
//!
//! Signature dicek dari objc2-image-capture-core 0.3.2. Semua metode protokol yang *wajib*
//! (ICDeviceBrowserDelegate, ICDeviceDelegate, ICCameraDeviceDelegate) diimplementasikan, karena
//! metode wajib yang hilang membuat aplikasi crash saat perangkat dicolok.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use digidaw_finder_core::{MediaItem, MediaKind};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSString, NSURL};
use objc2_image_capture_core::{
    ICCameraDevice, ICCameraDeviceDelegate, ICCameraDeviceDownloadDelegate, ICCameraFile,
    ICCameraItem, ICDevice, ICDeviceBrowser, ICDeviceBrowserDelegate, ICDeviceDelegate,
    ICDeviceLocationTypeMask, ICDeviceTypeMask, ICDownloadOption, ICDownloadsDirectoryURL,
    ICSaveAsFilename,
};

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("device access must start on the main thread")]
    NotMainThread,
    #[error("the device is no longer connected")]
    Gone,
    #[error("that item is no longer on the device")]
    NoSuchItem,
}

/// Kejadian perangkat untuk UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceEvent {
    Added {
        id: u64,
        name: String,
    },
    Removed {
        id: u64,
    },
    /// Sesi gagal dibuka (mis. iPhone terkunci atau belum "Trust This Computer").
    SessionFailed {
        id: u64,
        message: String,
    },
    /// Daftar media lengkap.
    CatalogReady {
        id: u64,
        items: Vec<MediaItem>,
    },
    /// Satu file selesai diunduh (atau gagal).
    Downloaded {
        id: u64,
        index: usize,
        result: Result<PathBuf, String>,
    },
}

struct Camera {
    id: u64,
    device: Retained<ICCameraDevice>,
    files: Vec<Retained<ICCameraFile>>,
}

pub struct Ivars {
    on_event: Box<dyn Fn(DeviceEvent)>,
    cameras: RefCell<Vec<Camera>>,
    next_id: Cell<u64>,
}

impl Ivars {
    fn emit(&self, e: DeviceEvent) {
        (self.on_event)(e);
    }

    fn id_of(&self, device: &ICDevice) -> Option<u64> {
        let ptr: *const ICDevice = device;
        self.cameras
            .borrow()
            .iter()
            .find(|c| std::ptr::eq(Retained::as_ptr(&c.device).cast::<ICDevice>(), ptr))
            .map(|c| c.id)
    }
}

fn ns_to_string(s: Option<Retained<NSString>>) -> String {
    s.map(|s| s.to_string()).unwrap_or_default()
}

fn error_text(e: &NSError) -> String {
    e.localizedDescription().to_string()
}

fn media_items(files: &[Retained<ICCameraFile>]) -> Vec<MediaItem> {
    files
        .iter()
        .enumerate()
        .map(|(index, f)| {
            // SAFETY: properti baca-saja pada objek ICCameraFile yang hidup, di main thread.
            let (name, size, created) = unsafe {
                let name = ns_to_string(f.name());
                let size = u64::try_from(f.fileSize()).unwrap_or(0);
                let created = f.creationDate().and_then(|d| {
                    let secs = d.timeIntervalSince1970();
                    (secs.is_finite() && secs >= 0.0)
                        .then(|| UNIX_EPOCH + Duration::from_secs_f64(secs))
                });
                (name, size, created)
            };
            MediaItem {
                index,
                kind: MediaKind::from_name(&name),
                name,
                size,
                created,
            }
        })
        .collect()
}

define_class!(
    // SAFETY: NSObject tidak punya syarat subclassing; `Ivars` tidak butuh Drop khusus.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DigidawFinderDeviceDelegate"]
    #[ivars = Ivars]
    pub struct DeviceDelegate;

    unsafe impl NSObjectProtocol for DeviceDelegate {}

    unsafe impl ICDeviceBrowserDelegate for DeviceDelegate {
        #[unsafe(method(deviceBrowser:didAddDevice:moreComing:))]
        fn did_add_device(&self, _browser: &ICDeviceBrowser, device: &ICDevice, _more: bool) {
            // Hanya kamera/iPhone (bukan scanner).
            let Some(camera) = device.downcast_ref::<ICCameraDevice>() else {
                return;
            };
            let iv = self.ivars();
            let id = iv.next_id.get();
            iv.next_id.set(id + 1);
            // SAFETY: objek perangkat hidup; delegate diset sebelum sesi dibuka, di main thread.
            let name = unsafe {
                camera.setDelegate(Some(ProtocolObject::from_ref(self)));
                ns_to_string(camera.name())
            };
            iv.cameras.borrow_mut().push(Camera {
                id,
                device: camera.retain(),
                files: Vec::new(),
            });
            iv.emit(DeviceEvent::Added { id, name });
            // SAFETY: sesi dibuka setelah delegate siap; hasilnya lewat callback.
            unsafe { camera.requestOpenSession() };
        }

        #[unsafe(method(deviceBrowser:didRemoveDevice:moreGoing:))]
        fn did_remove_from_browser(
            &self,
            _browser: &ICDeviceBrowser,
            device: &ICDevice,
            _more: bool,
        ) {
            self.forget(device);
        }
    }

    unsafe impl ICDeviceDelegate for DeviceDelegate {
        #[unsafe(method(device:didCloseSessionWithError:))]
        fn did_close_session(&self, _device: &ICDevice, _error: Option<&NSError>) {}

        #[unsafe(method(didRemoveDevice:))]
        fn did_remove_device(&self, device: &ICDevice) {
            self.forget(device);
        }

        #[unsafe(method(device:didOpenSessionWithError:))]
        fn did_open_session(&self, device: &ICDevice, error: Option<&NSError>) {
            let iv = self.ivars();
            if let (Some(e), Some(id)) = (error, iv.id_of(device)) {
                iv.emit(DeviceEvent::SessionFailed {
                    id,
                    message: error_text(e),
                });
            }
        }
    }

    unsafe impl ICCameraDeviceDelegate for DeviceDelegate {
        #[unsafe(method(cameraDevice:didAddItems:))]
        fn did_add_items(&self, _camera: &ICCameraDevice, _items: &NSArray<ICCameraItem>) {}

        #[unsafe(method(cameraDevice:didRemoveItems:))]
        fn did_remove_items(&self, _camera: &ICCameraDevice, _items: &NSArray<ICCameraItem>) {}

        #[unsafe(method(cameraDevice:didReceiveThumbnail:forItem:error:))]
        fn did_receive_thumbnail(
            &self,
            _camera: &ICCameraDevice,
            _thumbnail: Option<&CGImage>,
            _item: &ICCameraItem,
            _error: Option<&NSError>,
        ) {
        }

        #[unsafe(method(cameraDevice:didReceiveMetadata:forItem:error:))]
        fn did_receive_metadata(
            &self,
            _camera: &ICCameraDevice,
            _metadata: Option<&NSDictionary>,
            _item: &ICCameraItem,
            _error: Option<&NSError>,
        ) {
        }

        #[unsafe(method(cameraDevice:didRenameItems:))]
        fn did_rename_items(&self, _camera: &ICCameraDevice, _items: &NSArray<ICCameraItem>) {}

        #[unsafe(method(cameraDeviceDidChangeCapability:))]
        fn did_change_capability(&self, _camera: &ICCameraDevice) {}

        #[unsafe(method(cameraDevice:didReceivePTPEvent:))]
        fn did_receive_ptp_event(&self, _camera: &ICCameraDevice, _data: &NSData) {}

        #[unsafe(method(deviceDidBecomeReadyWithCompleteContentCatalog:))]
        fn catalog_ready(&self, camera: &ICCameraDevice) {
            // SAFETY: properti baca-saja pada perangkat yang hidup.
            let files: Vec<Retained<ICCameraFile>> = unsafe { camera.mediaFiles() }
                .map(|all| {
                    all.iter()
                        .filter_map(|item| item.downcast::<ICCameraFile>().ok())
                        .collect()
                })
                .unwrap_or_default();
            let items = media_items(&files);
            let iv = self.ivars();
            let id = {
                let mut cams = iv.cameras.borrow_mut();
                let ptr: *const ICCameraDevice = camera;
                let Some(cam) = cams
                    .iter_mut()
                    .find(|c| std::ptr::eq(Retained::as_ptr(&c.device), ptr))
                else {
                    return;
                };
                cam.files = files;
                cam.id
            };
            iv.emit(DeviceEvent::CatalogReady { id, items });
        }

        #[unsafe(method(cameraDeviceDidRemoveAccessRestriction:))]
        fn access_restriction_removed(&self, _device: &ICDevice) {}

        #[unsafe(method(cameraDeviceDidEnableAccessRestriction:))]
        fn access_restriction_enabled(&self, _device: &ICDevice) {}

        // Thumbnail & metadata tidak dipakai: lewati agar katalog lebih cepat.
        #[unsafe(method(cameraDevice:shouldGetThumbnailOfItem:))]
        fn should_get_thumbnail(&self, _camera: &ICCameraDevice, _item: &ICCameraItem) -> bool {
            false
        }

        #[unsafe(method(cameraDevice:shouldGetMetadataOfItem:))]
        fn should_get_metadata(&self, _camera: &ICCameraDevice, _item: &ICCameraItem) -> bool {
            false
        }
    }

    unsafe impl ICCameraDeviceDownloadDelegate for DeviceDelegate {
        #[unsafe(method(didDownloadFile:error:options:contextInfo:))]
        fn did_download(
            &self,
            _file: &ICCameraFile,
            error: Option<&NSError>,
            options: &NSDictionary<NSString, AnyObject>,
            context: *mut c_void,
        ) {
            let (id, index) = unpack(context);
            let result = match error {
                Some(e) => Err(error_text(e)),
                None => saved_path(options).ok_or_else(|| "the file was not saved".to_string()),
            };
            self.ivars()
                .emit(DeviceEvent::Downloaded { id, index, result });
        }
    }
);

/// id perangkat (32 bit atas) + indeks file (32 bit bawah) dalam `contextInfo`.
fn pack(id: u64, index: usize) -> *mut c_void {
    (((id & 0xffff_ffff) << 32) | (index as u64 & 0xffff_ffff)) as usize as *mut c_void
}

fn unpack(ctx: *mut c_void) -> (u64, usize) {
    let v = ctx as usize as u64;
    (v >> 32, (v & 0xffff_ffff) as usize)
}

/// Path hasil unduhan dari dictionary opsi callback (folder + nama file yang dipakai).
fn saved_path(options: &NSDictionary<NSString, AnyObject>) -> Option<PathBuf> {
    // SAFETY: konstanta statis dari framework.
    let (dir_key, name_key) = unsafe { (ICDownloadsDirectoryURL, ICSaveAsFilename) };
    let dir = options.objectForKey(dir_key)?;
    let dir = dir.downcast_ref::<NSURL>()?.path()?.to_string();
    let name = options
        .objectForKey(name_key)?
        .downcast_ref::<NSString>()?
        .to_string();
    Some(PathBuf::from(dir).join(name))
}

impl DeviceDelegate {
    fn create(mtm: MainThreadMarker, on_event: Box<dyn Fn(DeviceEvent)>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            on_event,
            cameras: RefCell::new(Vec::new()),
            next_id: Cell::new(1),
        });
        // SAFETY: `init` milik NSObject selalu aman pada objek yang baru dialokasi.
        unsafe { msg_send![super(this), init] }
    }

    fn forget(&self, device: &ICDevice) {
        let iv = self.ivars();
        let Some(id) = iv.id_of(device) else {
            return;
        };
        iv.cameras.borrow_mut().retain(|c| c.id != id);
        iv.emit(DeviceEvent::Removed { id });
    }
}

/// Pencari perangkat yang aktif selama objek ini hidup. Hanya di main thread.
pub struct DeviceBrowser {
    browser: Retained<ICDeviceBrowser>,
    delegate: Retained<DeviceDelegate>,
}

impl DeviceBrowser {
    pub fn start(on_event: impl Fn(DeviceEvent) + 'static) -> Result<Self, DeviceError> {
        let mtm = MainThreadMarker::new().ok_or(DeviceError::NotMainThread)?;
        let delegate = DeviceDelegate::create(mtm, Box::new(on_event));
        // SAFETY: dibuat dan dipakai di main thread; delegate tetap hidup karena disimpan di
        // `self` (ICDeviceBrowser hanya menyimpan referensi lemah).
        let browser = unsafe {
            let browser = ICDeviceBrowser::new();
            browser.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            browser.setBrowsedDeviceTypeMask(ICDeviceTypeMask(
                ICDeviceTypeMask::Camera.0 | ICDeviceLocationTypeMask::Local.0,
            ));
            browser.start();
            browser
        };
        Ok(Self { browser, delegate })
    }

    /// Unduh file `index` dari perangkat `id` ke `dir/file_name`. Hasilnya datang sebagai
    /// [`DeviceEvent::Downloaded`]. Nama file harus sudah unik (lihat `plan_import`).
    pub fn download(
        &self,
        id: u64,
        index: usize,
        dir: &Path,
        file_name: &str,
    ) -> Result<(), DeviceError> {
        let cams = self.delegate.ivars().cameras.borrow();
        let cam = cams.iter().find(|c| c.id == id).ok_or(DeviceError::Gone)?;
        let file = cam.files.get(index).ok_or(DeviceError::NoSuchItem)?;
        let url =
            NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&dir.to_string_lossy()), true);
        let name = NSString::from_str(file_name);
        // SAFETY: konstanta statis dari framework; objek hidup selama panggilan; callback datang
        // ke delegate yang hidup selama `self`; selector diimplementasikan di DeviceDelegate.
        unsafe {
            let keys: [&ICDownloadOption; 2] = [ICDownloadsDirectoryURL, ICSaveAsFilename];
            let values: [&AnyObject; 2] = [url.as_ref(), name.as_ref()];
            let options = NSDictionary::from_slices(&keys, &values);
            cam.device
                .requestDownloadFile_options_downloadDelegate_didDownloadSelector_contextInfo(
                    file,
                    &options,
                    ProtocolObject::from_ref(&*self.delegate),
                    sel!(didDownloadFile:error:options:contextInfo:),
                    pack(id, index),
                );
        }
        Ok(())
    }

    /// Jumlah perangkat kamera yang sedang terhubung.
    pub fn connected(&self) -> usize {
        self.delegate.ivars().cameras.borrow().len()
    }
}

impl Drop for DeviceBrowser {
    fn drop(&mut self) {
        // SAFETY: di main thread (tipe ini tidak Send); menutup sesi yang dibuka di sini.
        unsafe {
            for cam in self.delegate.ivars().cameras.borrow().iter() {
                cam.device.requestCloseSession();
            }
            self.browser.stop();
            self.browser.setDelegate(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_packing_round_trips() {
        for (id, ix) in [(1u64, 0usize), (7, 123_456), (0xffff_ffff, 0xffff_fffe)] {
            assert_eq!(unpack(pack(id, ix)), (id, ix));
        }
    }
}
