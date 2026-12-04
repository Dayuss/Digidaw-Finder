//! Informasi sistem untuk "About This Mac" dan Smart Clean. Setiap nilai `Option`: `None`
//! berarti data tidak tersedia (mis. Mac desktop tanpa baterai) dan UI harus menyatakannya.
//!
//! Sumber (dicek dari crate objc2-* 0.3.2 dan libc 0.2.191):
//! - Baterai: registry IOKit `AppleSmartBattery` (`IOServiceGetMatchingService`,
//!   `IORegistryEntryCreateCFProperties`).
//! - Memori: `sysctlbyname("hw.memsize")`, `host_statistics64(HOST_VM_INFO64)`.
//! - Penyimpanan: `NSURL resourceValuesForKeys:` (termasuk kapasitas "important usage" yang
//!   menghitung ruang purgeable APFS).
//! - Layar: `NSScreen` (main thread).
//! - Keamanan: tidak ada API publik → perintah sistem dengan path absolut & argumen tetap,
//!   tanpa shell, dengan batas waktu.
//! - Terakhir dibuka: atribut Spotlight `kMDItemLastUsedDate` via `NSMetadataItem`.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::NSScreen;
use objc2_foundation::{
    NSArray, NSDate, NSDictionary, NSMetadataItem, NSNumber, NSProcessInfo, NSString, NSURL,
    NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeAvailableCapacityKey,
    NSURLVolumeTotalCapacityKey,
};

// ---- Ringkasan & memori -----------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemSummary {
    pub model: Option<String>,
    pub chip: Option<String>,
    pub os_version: Option<String>,
}

/// Nama lama saat macOS-only; dipertahankan agar call site/test lama tidak pecah.
pub type MacSummary = SystemSummary;

fn sysctl_string(name: &str) -> Option<String> {
    let c = std::ffi::CString::new(name).ok()?;
    let mut len: libc::size_t = 0;
    // SAFETY: panggilan pertama hanya menanyakan panjang (buffer null).
    if unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    let mut buf = vec![0u8; len];
    // SAFETY: buffer berukuran `len` yang dilaporkan sysctl.
    if unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    buf.truncate(len);
    let s = String::from_utf8_lossy(&buf)
        .trim_end_matches('\0')
        .trim()
        .to_string();
    (!s.is_empty()).then_some(s)
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let c = std::ffi::CString::new(name).ok()?;
    let mut value: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: tujuan u64 dengan panjang yang sesuai.
    let rc = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            (&mut value as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(value)
}

pub fn summary() -> SystemSummary {
    SystemSummary {
        model: sysctl_string("hw.model"),
        chip: sysctl_string("machdep.cpu.brand_string"),
        os_version: Some(
            NSProcessInfo::processInfo()
                .operatingSystemVersionString()
                .to_string(),
        ),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryInfo {
    pub total: Option<u64>,
    /// Kira-kira seperti "Memory Used" di Activity Monitor: app + wired + compressed.
    pub used: Option<u64>,
}

pub fn memory() -> MemoryInfo {
    let total = sysctl_u64("hw.memsize");
    let page = sysctl_u64("hw.pagesize");
    let used = page.and_then(|page| {
        let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        let mut count = libc::HOST_VM_INFO64_COUNT;
        // SAFETY: struktur & count sesuai flavor HOST_VM_INFO64.
        #[allow(deprecated)]
        let rc = unsafe {
            libc::host_statistics64(
                libc::mach_host_self(),
                libc::HOST_VM_INFO64,
                (&mut stats as *mut libc::vm_statistics64).cast(),
                &mut count,
            )
        };
        (rc == libc::KERN_SUCCESS).then(|| {
            let app = u64::from(stats.internal_page_count)
                .saturating_sub(u64::from(stats.purgeable_count));
            (app + u64::from(stats.wire_count) + u64::from(stats.compressor_page_count)) * page
        })
    });
    MemoryInfo { total, used }
}

// ---- Baterai ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatteryInfo {
    pub charge_percent: Option<u32>,
    pub cycle_count: Option<u32>,
    /// Kapasitas penuh saat ini dibanding kapasitas desain (dibatasi 100%).
    pub health_percent: Option<u32>,
    pub charging: Option<bool>,
    pub on_power_adapter: Option<bool>,
}

fn number(dict: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<i64> {
    dict.objectForKey(&NSString::from_str(key))?
        .downcast::<NSNumber>()
        .ok()
        .map(|n| n.as_i64())
}

fn boolean(dict: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<bool> {
    dict.objectForKey(&NSString::from_str(key))?
        .downcast::<NSNumber>()
        .ok()
        .map(|n| n.as_bool())
}

/// `None` jika tidak ada baterai (Mac desktop) atau registry tidak bisa dibaca.
pub fn battery() -> Option<BatteryInfo> {
    use objc2_io_kit::{
        IOObjectRelease, IORegistryEntryCreateCFProperties, IOServiceGetMatchingService,
        IOServiceMatching, kIOMainPortDefault,
    };
    // SAFETY: nama kelas IOKit statis; dictionary matching dikonsumsi oleh
    // IOServiceGetMatchingService; service dilepas dengan IOObjectRelease.
    unsafe {
        let matching = IOServiceMatching(c"AppleSmartBattery".as_ptr());
        // Upcast CFMutableDictionary → CFDictionary (retain tambahan; yang asli dilepas saat drop).
        let matching = matching.map(|m| {
            objc2_core_foundation::CFRetained::<objc2_core_foundation::CFDictionary>::from(&*m)
        });
        let service = IOServiceGetMatchingService(kIOMainPortDefault, matching);
        if service == 0 {
            return None;
        }
        let mut props: *mut objc2_core_foundation::CFMutableDictionary = std::ptr::null_mut();
        let rc = IORegistryEntryCreateCFProperties(service, &mut props, None, 0);
        IOObjectRelease(service);
        if rc != 0 || props.is_null() {
            return None;
        }
        // CFDictionary bebas-jembatan (toll-free) dengan NSDictionary; kepemilikan +1 diambil.
        let dict: Retained<NSDictionary<NSString, AnyObject>> = Retained::from_raw(props.cast())?;
        let design = number(&dict, "DesignCapacity").filter(|v| *v > 0);
        let raw_max = number(&dict, "AppleRawMaxCapacity").filter(|v| *v > 0);
        Some(BatteryInfo {
            charge_percent: number(&dict, "CurrentCapacity").map(|v| v.clamp(0, 100) as u32),
            cycle_count: number(&dict, "CycleCount").map(|v| v.max(0) as u32),
            health_percent: match (raw_max, design) {
                (Some(m), Some(d)) => Some(((m * 100) / d).clamp(0, 100) as u32),
                _ => None,
            },
            charging: boolean(&dict, "IsCharging"),
            on_power_adapter: boolean(&dict, "ExternalConnected"),
        })
    }
}

// ---- Penyimpanan ------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VolumeCapacity {
    pub total: Option<u64>,
    pub available: Option<u64>,
    /// Termasuk ruang yang bisa dibebaskan sistem (purgeable), seperti angka di Finder.
    pub available_for_important_usage: Option<u64>,
}

pub fn volume_capacity(path: &Path) -> Option<VolumeCapacity> {
    let url = NSURL::from_directory_path(path)?;
    // SAFETY: konstanta kunci statis Foundation.
    let keys = unsafe {
        [
            NSURLVolumeTotalCapacityKey,
            NSURLVolumeAvailableCapacityKey,
            NSURLVolumeAvailableCapacityForImportantUsageKey,
        ]
    };
    let values = url
        .resourceValuesForKeys_error(&NSArray::from_slice(&keys))
        .ok()?;
    let get = |k: &NSString| {
        values
            .objectForKey(k)
            .and_then(|v| v.downcast::<NSNumber>().ok())
            .map(|n| n.as_u64())
    };
    Some(VolumeCapacity {
        total: get(keys[0]),
        available: get(keys[1]),
        available_for_important_usage: get(keys[2]),
    })
}

// ---- Layar ------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayInfo {
    pub name: String,
    /// Ukuran dalam titik (point).
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

/// Harus dipanggil di main thread (NSScreen).
pub fn displays() -> Vec<DisplayInfo> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let f = s.frame();
            DisplayInfo {
                name: s.localizedName().to_string(),
                width: f.size.width,
                height: f.size.height,
                scale: s.backingScaleFactor(),
            }
        })
        .collect()
}

// ---- Keamanan ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SecurityStatus {
    pub sip: Option<bool>,
    pub filevault: Option<bool>,
    pub gatekeeper: Option<bool>,
    pub firewall: Option<bool>,
}

const CMD_TIMEOUT: Duration = Duration::from_secs(5);

/// Jalankan perintah sistem (path absolut, argumen tetap, tanpa shell) dengan batas waktu.
fn run_fixed(program: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + CMD_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut out);
    }
    Some(out)
}

/// Cari kata "enabled/on" vs "disabled/off" dalam keluaran perintah.
pub fn parse_on_off(output: &str) -> Option<bool> {
    let o = output.to_lowercase();
    if o.contains("disabled") || o.contains(" is off") {
        Some(false)
    } else if o.contains("enabled") || o.contains(" is on") {
        Some(true)
    } else {
        None
    }
}

/// Memblokir hingga beberapa detik; panggil di thread pool.
pub fn security_status() -> SecurityStatus {
    let check =
        |program: &str, args: &[&str]| run_fixed(program, args).and_then(|o| parse_on_off(&o));
    SecurityStatus {
        sip: check("/usr/bin/csrutil", &["status"]),
        filevault: check("/usr/bin/fdesetup", &["status"]),
        gatekeeper: check("/usr/sbin/spctl", &["--status"]),
        firewall: check(
            "/usr/libexec/ApplicationFirewall/socketfilterfw",
            &["--getglobalstate"],
        ),
    }
}

// ---- Full Disk Access & Spotlight -------------------------------------------------------------

/// macOS tidak punya prompt Full Disk Access; satu-satunya cara mendeteksi adalah mencoba
/// membaca berkas yang dilindungi TCC.
pub fn has_full_disk_access(home: &Path) -> bool {
    let tcc = home.join("Library/Application Support/com.apple.TCC/TCC.db");
    std::fs::File::open(tcc).is_ok()
}

/// URL pengaturan Privacy → Full Disk Access.
pub const FULL_DISK_ACCESS_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";

/// Kapan file terakhir dibuka menurut Spotlight (`kMDItemLastUsedDate`), jika tercatat.
pub fn last_used_date(path: &Path) -> Option<SystemTime> {
    let url = NSURL::from_file_path(path)?;
    let item = NSMetadataItem::initWithURL(NSMetadataItem::alloc(), &url)?;
    let value = item.valueForAttribute(&NSString::from_str("kMDItemLastUsedDate"))?;
    let date = value.downcast::<NSDate>().ok()?;
    let secs = date.timeIntervalSince1970();
    (secs > 0.0).then(|| UNIX_EPOCH + Duration::from_secs_f64(secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_security_outputs() {
        assert_eq!(
            parse_on_off("System Integrity Protection status: enabled."),
            Some(true)
        );
        assert_eq!(
            parse_on_off("System Integrity Protection status: disabled."),
            Some(false)
        );
        assert_eq!(parse_on_off("FileVault is On."), Some(true));
        assert_eq!(parse_on_off("FileVault is Off."), Some(false));
        assert_eq!(parse_on_off("assessments enabled"), Some(true));
        assert_eq!(
            parse_on_off("Firewall is disabled. (State = 0)"),
            Some(false)
        );
        assert_eq!(parse_on_off("Firewall is enabled. (State = 1)"), Some(true));
        assert_eq!(parse_on_off("command not found"), None);
    }

    #[test]
    fn reads_live_system_values() {
        let s = summary();
        assert!(s.model.is_some() && s.os_version.is_some());
        let m = memory();
        let total = m.total.unwrap();
        assert!(total > 0 && m.used.unwrap() <= total);
        let v = volume_capacity(Path::new("/")).unwrap();
        assert!(v.total.unwrap() > 0);
        assert!(v.available_for_important_usage.unwrap() >= v.available.unwrap());
        // Baterai: `None` di Mac desktop; jika ada, nilainya masuk akal.
        if let Some(b) = battery() {
            assert!(b.charge_percent.is_some_and(|p| p <= 100));
            assert!(b.health_percent.is_some_and(|p| p <= 100));
        }
        eprintln!(
            "{s:?}\n{m:?}\n{v:?}\n{:?}\n{:?}",
            battery(),
            security_status()
        );
    }

    #[test]
    fn missing_paths_are_none() {
        assert!(last_used_date(Path::new("/definitely/missing")).is_none());
        assert!(run_fixed("/definitely/missing", &[]).is_none());
    }
}
