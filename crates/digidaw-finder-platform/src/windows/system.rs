//! Info sistem Windows via API Win32 (mirror kontrak `macos::system`).
//!
//! Fungsi yang bisa memblokir (`summary`, `memory`, `battery`, `volume_capacity`,
//! `security_status`) dipanggil dari thread pool sesuai kontrak `docs/CONTEXT.md` §5.3.
//! `displays()` dipanggil di main thread sesuai kontrak yang sama.

use std::mem::size_of;
use std::path::Path;
use std::time::SystemTime;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::BOOL;
use windows::core::HSTRING;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemSummary {
    pub model: Option<String>,
    pub chip: Option<String>,
    pub os_version: Option<String>,
}

/// Nama lama saat macOS-only; dipertahankan agar call site/test lama tidak pecah.
pub type MacSummary = SystemSummary;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryInfo {
    pub total: Option<u64>,
    pub used: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatteryInfo {
    pub charge_percent: Option<u32>,
    pub cycle_count: Option<u32>,
    pub health_percent: Option<u32>,
    pub charging: Option<bool>,
    pub on_power_adapter: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VolumeCapacity {
    pub total: Option<u64>,
    pub available: Option<u64>,
    /// Windows tidak punya konsep purgeable; selalu = `available`.
    pub available_for_important_usage: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayInfo {
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SecurityStatus {
    pub sip: Option<bool>,
    pub filevault: Option<bool>,
    pub gatekeeper: Option<bool>,
    pub firewall: Option<bool>,
}

/// CPU dari registry; model host & versi OS dari registry yang sama.
pub fn summary() -> SystemSummary {
    SystemSummary {
        model: None,
        chip: reg_string(
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        ),
        os_version: os_version(),
    }
}

pub fn memory() -> MemoryInfo {
    let mut ms = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: struct terisi ukuran yang benar; pointer valid.
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_err() {
        return MemoryInfo::default();
    }
    MemoryInfo {
        total: Some(ms.ullTotalPhys),
        used: ms.ullTotalPhys.checked_sub(ms.ullAvailPhys),
    }
}

pub fn battery() -> Option<BatteryInfo> {
    let mut sps = SYSTEM_POWER_STATUS::default();
    // SAFETY: pointer ke struct POD valid.
    unsafe { GetSystemPowerStatus(&mut sps) }.ok()?;
    let valid_pct = |v: u8| (v != 255).then_some(u32::from(v));
    let on_ac = sps.ACLineStatus != 0;
    Some(BatteryInfo {
        charge_percent: valid_pct(sps.BatteryLifePercent),
        // Health & siklus butuh WMI (Win32_Battery / BatteryStaticData); kosong untuk Fase 0.
        cycle_count: None,
        health_percent: None,
        charging: Some(on_ac),
        on_power_adapter: Some(on_ac),
    })
}

pub fn volume_capacity(path: &Path) -> Option<VolumeCapacity> {
    let dir = wstring(path).ok()?;
    let mut free: u64 = 0;
    let mut total: u64 = 0;
    let mut _total_free: u64 = 0;
    // SAFETY: pointer u64 valid; string folder valid.
    unsafe {
        GetDiskFreeSpaceExW(
            &dir,
            Some(&mut free),
            Some(&mut total),
            Some(&mut _total_free),
        )
    }
    .ok()?;
    Some(VolumeCapacity {
        total: Some(total),
        available: Some(free),
        available_for_important_usage: Some(free),
    })
}

/// Enumerasi monitor via `EnumDisplayMonitors` + `GetMonitorInfoW`. Nama monitor butuh
/// `EnumDisplayDevicesW` tambahan; Fase 0 memakai nama generik dan scale 1.0.
pub fn displays() -> Vec<DisplayInfo> {
    let mut out: Vec<DisplayInfo> = Vec::new();
    let target = &mut out as *mut Vec<DisplayInfo>;
    // SAFETY: lparam meneruskan pointer ke `out` yang hidup selama panggilan sinkron ini.
    // Hasil BOOL (jumlah monitor) tidak dipakai; kegagalan hanya berarti daftar kosong.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(monitor_proc), LPARAM(target as isize));
    };
    out
}

/// Callback `EnumDisplayMonitors`: baca geometry monitor ke vektor target.
unsafe extern "system" fn monitor_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Vec<DisplayInfo>) };
    let mut mi = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: hmon valid dari enumerator; mi pointer valid.
    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        let r = mi.rcMonitor;
        out.push(DisplayInfo {
            name: "Display".into(),
            width: f64::from(r.right - r.left),
            height: f64::from(r.bottom - r.top),
            scale: 1.0,
        });
    }
    true.into()
}

/// Konsep macOS (SIP, Gatekeeper, FileVault, firewall per-aplikasi) tidak punya padanan
/// semantik; semua `None` — UI menampilkan "tidak tersedia", bukan nilai palsu.
pub fn security_status() -> SecurityStatus {
    SecurityStatus::default()
}

/// Windows tidak punya Full Disk Access; anggap akses penuh agar banner FDA disembunyikan.
pub fn has_full_disk_access(_home: &Path) -> bool {
    true
}

pub const FULL_DISK_ACCESS_SETTINGS: &str = "ms-settings:privacy";

/// Waktu akses terakhir; Windows sering mematikan update atime → fallback mtime.
pub fn last_used_date(path: &Path) -> Option<SystemTime> {
    let m = std::fs::metadata(path).ok()?;
    m.accessed().ok().or_else(|| m.modified().ok())
}

// Tetap diekspor untuk menjaga kesamaan bentuk facade dengan macOS (tidak dipakai Windows).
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

// ---- Helper internal ---------------------------------------------------------------------------

fn wstring(s: impl AsRef<std::ffi::OsStr>) -> Result<HSTRING, ()> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = s.as_ref().encode_wide().collect();
    if wide.contains(&0) {
        return Err(());
    }
    Ok(HSTRING::from_wide(&wide))
}

/// Baca satu nilai `REG_SZ` dari HKLM. `subkey` path lengkap di bawah HKLM.
fn reg_string(subkey: &str, value: &str) -> Option<String> {
    let key = wstring(subkey).ok()?;
    let name = wstring(value).ok()?;
    let mut buf = [0u16; 512];
    let mut len = u32::try_from(buf.len()).ok()? * 2;
    // SAFETY: buffer & panjang valid; hasil REG_SZ diakhiri NUL oleh API.
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    }
    .is_err()
    {
        return None;
    }
    let chars = (usize::try_from(len).ok()? / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    let s = s.trim_end_matches('\0').trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Versi Windows dari registry: "ProductName DisplayVersion (Build N)".
fn os_version() -> Option<String> {
    const CV: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let product = reg_string(CV, "ProductName")?;
    let display = reg_string(CV, "DisplayVersion").unwrap_or_default();
    let build = reg_string(CV, "CurrentBuildNumber").unwrap_or_default();
    let mut out = product;
    if !display.is_empty() {
        out.push(' ');
        out.push_str(&display);
    }
    if !build.is_empty() {
        out.push_str(&format!(" (Build {build})"));
    }
    Some(out)
}
