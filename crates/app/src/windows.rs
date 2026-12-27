//! What only Windows needs.

#![allow(unsafe_code)]

use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
};

/// The number of the icon in the program, see `build.rs`.
pub(crate) const ICON: u16 = 1;

/// Lets the window of another process come to the front, as this one was started by the user.
pub(crate) fn let_come_forward() {
    // SAFETY: takes a plain number.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Whether the system was told that things should not move.
pub(crate) fn wants_calm() -> bool {
    let mut moves: i32 = 1;
    // SAFETY: this question writes one BOOL, for which there is room.
    let known = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut moves).cast(), 0)
    };
    known != 0 && moves == 0
}

/// Such as "Microsoft Windows [Version 10.0.26100.1]".
pub(crate) fn version() -> String {
    const NO_WINDOW: u32 = 0x0800_0000;
    let said = Command::new("cmd").args(["/c", "ver"]).creation_flags(NO_WINDOW).output();
    let said = said.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    said.ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "Windows".to_owned())
}
