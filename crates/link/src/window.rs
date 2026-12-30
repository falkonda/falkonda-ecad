//! Shows a design in a window: in one that is open and has nothing else in it, or in a new one. A
//! person need not be asked for that, as nothing but the view changes.

use crate::bridge::{Bridge, is_open, is_shown};
use crate::door::{Design, Door};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the door of a window is called that opens files, which is not the door of a design.
pub const OPEN: &str = "open";
/// What it says when another design is in the way.
pub const BUSY: &str = "busy";
/// So long a window may take to show a file.
const PATIENCE: Duration = Duration::from_secs(30);

/// Opens the door through which files are shown. `kinds` are the endings of the files that this window
/// can open.
pub fn door(folder: &Path, kinds: &[&str], wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Door> {
    let opens = kinds.iter().map(|k| (*k).to_owned()).collect();
    Door::open(folder, Design { opens, ..Design::default() }, wake)
}

/// The program with the window that belongs to this one, which may be only its command.
pub fn program() -> Option<PathBuf> {
    let own = dunce::canonicalize(std::env::current_exe().ok()?).ok()?;
    beside(&own)
}

fn beside(own: &Path) -> Option<PathBuf> {
    if own.file_stem()? != "ecad" {
        return Some(own.to_owned());
    }
    let folders = own.ancestors().skip(1).take(2);
    let ending = if cfg!(windows) { ".exe" } else { "" };
    let names = ["Falkonda", "falkonda", "ecad-app"];
    let all = folders.flat_map(|f| names.iter().map(move |n| f.join(format!("{n}{ending}"))));
    all.into_iter().find(|f| f.is_file())
}

/// Shows a file, and waits until it is there.
pub fn show(folder: &Path, file: &Path) -> Result<(), String> {
    show_to(folder, file, program().as_deref(), false)
}

/// `for_ai` also opens the door of the design, so that an AI can knock there. Whether it may come in
/// is still for the person to say.
pub fn show_to(folder: &Path, file: &Path, program: Option<&Path>, for_ai: bool) -> Result<(), String> {
    let file = dunce::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let wants = json!({"file": file.to_string_lossy(), "for_ai": for_ai});
    if !passed_on(folder, &file, &wants)? {
        let program = program.ok_or("the program with the window is not on this computer, only its command\n  fix: ask the person to install Falkonda")?;
        start(program, &file).map_err(|e| format!("Falkonda could not be started: {e}"))?;
        wait_for(|| is_shown(folder, &file))?;
        if for_ai {
            passed_on(folder, &file, &wants)?;
        }
    }
    wait_for(|| is_shown(folder, &file) && (!for_ai || is_open(folder, &file)))
}

/// Asks the open windows, until one takes it.
fn passed_on(folder: &Path, file: &Path, wants: &serde_json::Value) -> Result<bool, String> {
    let mut windows = Bridge::new(folder.to_owned(), None, "show".to_owned());
    for door in windows.houses(file) {
        match windows.pass_to(door, OPEN, wants) {
            Ok(_) => return Ok(true),
            Err(why) if why == BUSY => {}
            // It ended just now.
            Err(why) if why.starts_with("no design") => {}
            Err(why) => return Err(why),
        }
    }
    Ok(false)
}

fn wait_for(is_there: impl Fn() -> bool) -> Result<(), String> {
    let since = Instant::now();
    while !is_there() {
        if since.elapsed() > PATIENCE {
            return Err("Falkonda does not show it yet\n  fix: ask the person what its window says".to_owned());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Starts it so that it stays when we end.
fn start(program: &Path, file: &Path) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command.arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    // Apart from this one, and in a group of its own.
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0208);
    #[cfg(target_os = "linux")]
    command.envs(screen());
    let mut child = command.spawn()?;
    // Nobody else waits for it to end.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// AI programs start us without saying where the screen is. They know it themselves, or whoever started
/// them does.
#[cfg(target_os = "linux")]
fn screen() -> Vec<(String, String)> {
    const NAMES: [&str; 7] = [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
        "DBUS_SESSION_BUS_ADDRESS",
    ];
    let has = |n: &str| std::env::var_os(n).is_some_and(|v| !v.is_empty());
    if has("DISPLAY") || has("WAYLAND_DISPLAY") {
        return Vec::new();
    }
    let mut process = std::os::unix::process::parent_id();
    for _ in 0..12 {
        let Ok(all) = std::fs::read(format!("/proc/{process}/environ")) else { break };
        let all = String::from_utf8_lossy(&all).into_owned();
        let known: Vec<(String, String)> = all
            .split('\0')
            .filter_map(|v| v.split_once('='))
            .filter(|(n, v)| NAMES.contains(n) && !v.is_empty())
            .map(|(n, v)| (n.to_owned(), v.to_owned()))
            .collect();
        if known.iter().any(|(n, _)| n == "DISPLAY" || n == "WAYLAND_DISPLAY") {
            return known;
        }
        let status = std::fs::read_to_string(format!("/proc/{process}/status")).unwrap_or_default();
        let parent = status.lines().find_map(|l| l.strip_prefix("PPid:")?.trim().parse().ok());
        match parent {
            Some(p) if p > 1 => process = p,
            _ => break,
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_found_from_the_command() {
        let base = std::env::temp_dir().join(format!("ecad-beside-{}", std::process::id()));
        std::fs::create_dir_all(base.join("bin")).unwrap();
        let ending = if cfg!(windows) { ".exe" } else { "" };
        let command = base.join("bin").join(format!("ecad{ending}"));
        assert_eq!(beside(&command), None);
        let window = base.join(format!("Falkonda{ending}"));
        std::fs::write(&window, "").unwrap();
        assert_eq!(beside(&command), Some(window.clone()));
        assert_eq!(beside(&window), Some(window));
        std::fs::remove_dir_all(base).unwrap();
    }
}
