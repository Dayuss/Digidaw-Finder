//! Keadaan input sistem yang tidak diteruskan GPUI (ADR 0013).

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

/// Belum ada `IDropSource` (W1): drag antar panel memakai drag internal GPUI.
pub const SUPPORTS_DRAG_OUT: bool = false;
/// Explorer: Enter = buka, F2 = rename.
pub const RENAME_ON_ENTER: bool = false;

/// Tombol (salin, pindah) yang sedang ditahan: (Ctrl, Shift), seperti Explorer.
pub fn drag_keys() -> (bool, bool) {
    // SAFETY: tanpa pointer; bit tertinggi = tombol sedang ditekan.
    let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    (down(VK_CONTROL.0), down(VK_SHIFT.0))
}

/// Settings → Accessibility → Visual effects → Animation effects.
pub fn reduce_motion() -> bool {
    let mut enabled = windows::core::BOOL(1);
    // SAFETY: SPI_GETCLIENTAREAANIMATION menulis satu BOOL ke pointer yang valid.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !enabled.as_bool()
}
