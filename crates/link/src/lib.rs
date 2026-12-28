//! Lets an AI program on this computer work on a design that is open in a window, while a person
//! watches.
//!
//! The AI program starts ours without a window, as `ecad serve`, and talks to it in the Model Context
//! Protocol ([`mcp`]). That one is a [`bridge`]: it finds the windows that let an AI in and passes on
//! what is asked. A window has a [`door`] for each open design, which is closed until a person opens it.
//!
//! Nothing here goes beyond this computer, and nothing here knows boards or parts: whoever has the
//! door decides what is done.

pub mod bridge;
pub mod door;
pub mod mcp;
pub mod programs;
pub mod said;
pub mod window;

use std::path::PathBuf;

/// The folder with a file for each open door. Only its owner can read it.
pub fn folder() -> Option<PathBuf> {
    let dir = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        dir("LOCALAPPDATA").or_else(|| dir("APPDATA"))?
    } else if cfg!(target_os = "macos") {
        dir("HOME")?.join("Library/Application Support")
    } else {
        dir("XDG_STATE_HOME").or_else(|| Some(dir("HOME")?.join(".local/state")))?
    };
    Some(base.join("ecad").join("doors"))
}
