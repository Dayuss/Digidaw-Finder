//! Keadaan input sistem yang tidak diteruskan GPUI (ADR 0013).

use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSWorkspace};

/// Drag keluar native ada, jadi drag dari panel memakai `start_file_drag`.
pub const SUPPORTS_DRAG_OUT: bool = true;
/// Finder: Return = rename, ⌘↓ = buka.
pub const RENAME_ON_ENTER: bool = true;

/// Tombol (salin, pindah) yang sedang ditahan: (Option, ⌘). Dibaca langsung dari sistem karena
/// modifier jendela GPUI tidak diperbarui selama sesi drag native.
pub fn drag_keys() -> (bool, bool) {
    let flags = NSEvent::modifierFlags_class();
    (
        flags.contains(NSEventModifierFlags::Option),
        flags.contains(NSEventModifierFlags::Command),
    )
}

/// System Settings → Accessibility → Reduce motion.
pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}
