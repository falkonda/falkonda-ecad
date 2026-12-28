//! Why a file could not be opened or saved, for people who do not know what is in it.

use ecad_board::ReadError as NoBoard;
use ecad_schematic::{LoadError, ReadError as NoPage};
use ecad_sexpr::ErrorKind;
use std::io;
use std::path::Path;

pub(crate) fn on_disk(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "it is not there any more".to_owned(),
        io::ErrorKind::PermissionDenied => "you may not read it".to_owned(),
        _ => e.to_string(),
    }
}

fn in_text(e: &ecad_sexpr::Error) -> String {
    match e.kind {
        ErrorKind::Empty => "the file is empty".to_owned(),
        ErrorKind::ExpectedList => {
            format!("it is not a board or schematic that {} can read", crate::NAME)
        }
        ErrorKind::UnclosedList | ErrorKind::UnterminatedString => {
            "its end is missing, as if it was not copied or saved completely".to_owned()
        }
        ErrorKind::TooLarge | ErrorKind::TrailingText => e.to_string(),
    }
}

pub(crate) fn board(e: &NoBoard) -> String {
    match e {
        NoBoard::File(e) => on_disk(e),
        NoBoard::Syntax(e) => in_text(e),
        NoBoard::NotABoard(_) => "there is no board in it".to_owned(),
        NoBoard::TooOld(_) => e.to_string(),
    }
}

/// `opened` is the file that was asked for. The trouble may be with a page below it.
pub(crate) fn schematic(e: &LoadError, opened: &Path) -> String {
    let (path, why) = match e {
        LoadError::Io(path, e) => (path, on_disk(e)),
        LoadError::Read(path, NoPage::Syntax(e)) => (path, in_text(e)),
        LoadError::Read(path, NoPage::NotASchematic(_)) => {
            (path, "there is no schematic in it".to_owned())
        }
        LoadError::Old(e) => return e.to_string(),
    };
    match path.file_name() == opened.file_name() {
        true => why,
        false => {
            let page = path.file_name().unwrap_or_default().to_string_lossy();
            format!("trouble with its page {page}: {why}")
        }
    }
}

/// Why a file could not be written.
pub(crate) fn unwritten(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "its folder is not there any more".to_owned(),
        io::ErrorKind::PermissionDenied => "you may not write in this folder".to_owned(),
        io::ErrorKind::ReadOnlyFilesystem => "this disk can only be read".to_owned(),
        io::ErrorKind::StorageFull => "the disk is full".to_owned(),
        _ => e.to_string(),
    }
}
