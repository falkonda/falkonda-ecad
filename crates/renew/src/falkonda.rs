//! Falkonda for circuit boards: where its versions come from, and where they are installed.

use crate::{GITHUB, Place, Source, Version, Way};
use std::path::PathBuf;

/// Its public releases.
pub const FALKONDA: Source = Source {
    server: GITHUB,
    repository: "falkonda/falkonda-ecad",
    file: if cfg!(windows) { ("Falkonda-Setup", ".exe") } else { ("ecad-linux", ".tar.xz") },
    key: None,
    signers: crate::signed::SIGNERS,
};

/// Where the programs of this user keep their data on Linux.
pub fn data_folder() -> Option<PathBuf> {
    let dir = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    dir("XDG_DATA_HOME").or_else(|| Some(dir("HOME")?.join(".local/share")))
}

/// The installed Falkonda, if this process is its window or its command.
pub fn installed() -> Option<Place> {
    let now = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let place = if cfg!(target_os = "linux") {
        let home = data_folder()?.join("ecad");
        Place { home, program: "ecad-app", parts: &["ecad-app"], now, way: Way::Folder }
    } else if cfg!(windows) {
        let own = std::env::current_exe().ok()?;
        // The command is one folder further down.
        let home = own.ancestors().skip(1).take(2).find(|f| f.join("unins000.exe").is_file())?;
        let parts = &["Falkonda.exe", "bin/ecad.exe"];
        let home = home.to_owned();
        return Some(Place { home, program: "Falkonda.exe", parts, now, way: Way::Setup });
    } else {
        return None;
    };
    place.is_here().then_some(place)
}
