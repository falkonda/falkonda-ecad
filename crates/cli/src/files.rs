use ecad_board::Board;
use ecad_earlier::Store;
use ecad_schematic::Design;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Every file under `paths` with one of these extensions, in a fixed order.
pub fn collect(paths: &[&str], extensions: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut dirs = Vec::new();
    for p in paths {
        let p = PathBuf::from(p);
        // A file named on the command line is always taken, whatever it is called.
        if std::fs::metadata(&p)?.is_dir() { dirs.push(p) } else { found.push(p) }
    }
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_file() && has_extension(&entry.path(), extensions) {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

pub fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.contains(&e))
}

/// What this run does, in words for a person who watches in a window.
static WORDS: OnceLock<String> = OnceLock::new();

pub fn call_it(words: String) {
    let _ = WORDS.set(words);
}

/// Keeps what is on the disk before it is written over. That it cannot is no reason to stop.
pub fn keep(design: &Path, files: &[PathBuf]) {
    // A window that has it open shows the change under this name.
    let words = WORDS.get().cloned().or_else(|| std::env::args().nth(1).map(|c| format!("ecad {c}")));
    ecad_link::said::leave(files, &words.unwrap_or_default());
    let then: Vec<String> = std::env::args().nth(1).map(|c| format!("ecad {c}")).into_iter().collect();
    if let Some(Err(e)) = Store::here().map(|s| s.keep(design, files, &then)) {
        eprintln!("warning: the version from before could not be kept: {e}");
    }
}

/// Writes a board, and keeps the one that was there: `ecad earlier` goes back to it.
pub fn save(board: &Board, path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    keep(path, &[path.to_owned()]);
    std::fs::write(path, board.doc.write(Default::default()))
}

/// To be called before pages of a schematic are written over.
pub fn keep_pages(design: &Design) {
    if let Some((top, _)) = design.pages.first() {
        let used = design.pages.iter().enumerate().filter(|(i, _)| design.is_used(*i));
        keep(top, &used.map(|(_, (path, _))| path.clone()).collect::<Vec<_>>());
    }
}
