//! Puts the program into the app menu of a Linux desktop, and makes it the command `ecad` in a
//! terminal, for one user and without a password.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const ICON: &str = include_str!("../linux/ecad-app.svg");
const KINDS: &str = include_str!("../linux/ecad-app.xml");

/// What is installed, below the folder for the data of programs.
const PROGRAM: &str = "ecad/ecad-app";
const ENTRY: &str = "applications/ecad-app.desktop";
const PICTURE: &str = "icons/hicolor/scalable/apps/ecad-app.svg";
const KINDS_FILE: &str = "mime/packages/ecad-app.xml";

/// The name of the command. Under this name the program has no window.
pub const COMMAND: &str = "ecad";

/// The download is this same program under the name "Install Falkonda", so a double click is enough.
pub fn is_installer(program: &Path) -> bool {
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    cfg!(target_os = "linux") && name.to_lowercase().starts_with("install")
}

/// Where the programs of this user keep their data.
pub fn data_folder() -> Option<PathBuf> {
    let dir = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    dir("XDG_DATA_HOME").or_else(|| Some(dir("HOME")?.join(".local/share")))
}

/// Where a user has commands of their own.
pub fn command_folder() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(home).join(".local/bin"))
}

/// Whether the program was started as the command.
pub fn is_command(name: &Path) -> bool {
    name.file_name().is_some_and(|n| n == COMMAND)
}

/// How the command can be used after installing.
#[derive(Debug, PartialEq, Eq)]
pub enum Reach {
    Ready,
    /// The folder of the command is not among those where a terminal looks.
    NotInPath,
    /// This is something else of the same name, which stays, or which a terminal finds first.
    Taken(PathBuf),
}

/// Makes the command a link to the installed program, so that both are always the same version.
pub fn link(program: &Path, folder: &Path, path: &OsStr) -> io::Result<Reach> {
    let link = folder.join(COMMAND);
    match std::fs::symlink_metadata(&link) {
        Ok(_) if !leads_to(&link, program) => return Ok(Reach::Taken(link)),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir_all(folder)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(program, &link)?;
        }
        Err(e) => return Err(e),
    }
    let mut found = std::env::split_paths(path).map(|f| f.join(COMMAND)).filter(|f| f.is_file());
    Ok(match found.next() {
        None => Reach::NotInPath,
        Some(first) if std::fs::canonicalize(&first)? == std::fs::canonicalize(program)? => {
            Reach::Ready
        }
        Some(first) => Reach::Taken(first),
    })
}

/// Takes the link away, but nothing else of that name.
pub fn unlink(data: &Path, folder: &Path) -> io::Result<()> {
    let link = folder.join(COMMAND);
    if leads_to(&link, &data.join(PROGRAM)) { std::fs::remove_file(link) } else { Ok(()) }
}

fn leads_to(link: &Path, program: &Path) -> bool {
    std::fs::read_link(link).is_ok_and(|to| to == program)
}

/// Copies the program and makes its entry in the menu. Gives the installed program.
pub fn install(program: &Path, data: &Path) -> io::Result<PathBuf> {
    let to = data.join(PROGRAM);
    // Someone may start the installed one with the option.
    if std::fs::canonicalize(program).ok() != std::fs::canonicalize(&to).ok() {
        // An older one may be running, so it is replaced and not written over.
        let new = to.with_extension("new");
        std::fs::create_dir_all(data.join("ecad"))?;
        if let Err(e) = std::fs::copy(program, &new).and_then(|_| std::fs::rename(&new, &to)) {
            let _ = std::fs::remove_file(&new);
            return Err(e);
        }
    }
    for (file, text) in [(PICTURE, ICON), (KINDS_FILE, KINDS), (ENTRY, &entry(&to))] {
        let file = data.join(file);
        std::fs::create_dir_all(file.parent().unwrap_or(data))?;
        std::fs::write(file, text)?;
    }
    refresh(data);
    Ok(to)
}

/// Takes away what `install` made. Designs, settings and unsaved work stay.
pub fn remove(data: &Path) -> io::Result<()> {
    for file in [ENTRY, PICTURE, KINDS_FILE, PROGRAM] {
        match std::fs::remove_file(data.join(file)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    // Only if nothing else is in it.
    let _ = std::fs::remove_dir(data.join("ecad"));
    refresh(data);
    Ok(())
}

/// Desktops keep lists of the entries. Most notice a change themselves, so these may be missing.
fn refresh(data: &Path) {
    for (tool, folder) in
        [("update-mime-database", "mime"), ("update-desktop-database", "applications")]
    {
        let mut call = Command::new(tool);
        call.arg(data.join(folder)).stdout(Stdio::null()).stderr(Stdio::null());
        let _ = call.status();
    }
    // Without this a desktop that is already running shows a gear instead of the logo: it looks for
    // new icons only when the time of this folder has changed.
    if let Ok(folder) = std::fs::File::open(data.join("icons/hicolor")) {
        let _ = folder.set_modified(std::time::SystemTime::now());
    }
}

fn entry(program: &Path) -> String {
    let program = quoted(&program.to_string_lossy());
    format!(
        "[Desktop Entry]
Type=Application
Name=Falkonda
GenericName=Circuit board design
Comment=Draw schematics, make circuit boards and try them out
Exec={program} %f
Icon=ecad-app
Terminal=false
StartupWMClass=ecad-app
Categories=Development;Electronics;Engineering;
Keywords=ecad;pcb;kicad;schematic;board;circuit;electronics;
MimeType=application/x-kicad-project;application/x-kicad-schematic;application/x-kicad-pcb;
Actions=remove;

[Desktop Action remove]
Name=Remove Falkonda
Exec={program} --remove
"
    )
}

/// A path as the entry wants it: first the rules for arguments, then those for all values.
fn quoted(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => out.extend(['\\', '\\', c]),
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strange_folders_are_quoted() {
        assert_eq!(quoted("/home/a b/ecad"), "\"/home/a b/ecad\"");
        assert_eq!(quoted("/50%/$x"), "\"/50%%/\\\\$x\"");
    }

    #[test]
    fn only_the_download_installs() {
        assert!(!is_installer(Path::new("/x/install/ecad-app")));
        assert_eq!(is_installer(Path::new("/x/Install Falkonda")), cfg!(target_os = "linux"));
    }

    #[cfg(unix)]
    #[test]
    fn a_running_desktop_sees_the_logo() {
        let home = std::env::temp_dir().join(format!("ecad-install-logo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let icons = home.join("icons/hicolor");
        std::fs::create_dir_all(icons.join("scalable/apps")).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::File::open(&icons).unwrap().set_modified(old).unwrap();
        let program = home.join("Install Falkonda");
        std::fs::write(&program, "program").unwrap();
        install(&program, &home).unwrap();
        assert!(home.join(PICTURE).is_file());
        assert!(std::fs::metadata(&icons).unwrap().modified().unwrap() > old);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
