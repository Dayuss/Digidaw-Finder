//! Sambung share SMB di Windows lewat path UNC (`\\host\share`) dan `WNetAddConnection2W`.

use std::path::PathBuf;

use digidaw_finder_core::ServerAddr;
use windows::Win32::NetworkManagement::WNet::{
    CONNECT_INTERACTIVE, CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK, WNetAddConnection2W,
};
use windows::core::PWSTR;

/// Pastikan share bisa dibuka dan kembalikan path UNC-nya. Jika belum bisa, Windows
/// menampilkan dialog login sendiri; kata sandi tidak melewati aplikasi ini.
pub fn mount_server(addr: &ServerAddr) -> Result<PathBuf, String> {
    let unc = addr
        .unc()
        .ok_or_else(|| "only smb:// addresses without a port work on Windows".to_string())?;
    let path = PathBuf::from(&unc);
    if std::fs::read_dir(&path).is_ok() {
        return Ok(path);
    }
    let mut remote: Vec<u16> = unc.encode_utf16().chain(Some(0)).collect();
    let resource = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        lpRemoteName: PWSTR(remote.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: `resource` dan buffer `remote` hidup sampai panggilan selesai.
    let code = unsafe {
        WNetAddConnection2W(
            &resource,
            None,
            None,
            CONNECT_INTERACTIVE | CONNECT_TEMPORARY,
        )
    };
    if code.0 != 0 {
        return Err(match code.0 {
            1223 => "cancelled".to_string(),
            53 | 67 => "the server or share was not found".to_string(),
            1326 => "wrong user name or password".to_string(),
            n => format!("Windows error {n}"),
        });
    }
    std::fs::read_dir(&path)
        .map(|_| path)
        .map_err(|e| format!("it connected, but the folder can't be opened: {e}"))
}
