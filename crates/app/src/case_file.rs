//! Saves the board with its parts as a STEP file, for whoever draws its case.

use crate::app::{App, Request};
use ecad_board::Board;
use ecad_compute::Compute;
use ecad_library::Places;
use ecad_space::{Finder, Shelf, Space};
use ecad_step::{Options, Written};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// What every file begins with that is from here.
const OURS: &str = "'Falkonda','Falkonda'";

pub(crate) type Saving = Receiver<std::io::Result<(PathBuf, Written)>>;

/// Next to the board. A file of that name that somebody else made stays.
pub(crate) fn free(board: &Path) -> PathBuf {
    let name = board.file_stem().unwrap_or_default().to_string_lossy();
    let is_ours = |p: &Path| {
        use std::io::Read;
        let mut start = String::new();
        let read = std::fs::File::open(p).map(|f| f.take(2000).read_to_string(&mut start));
        read.is_ok_and(|r| r.is_ok()) && start.contains(OURS)
    };
    let names = std::iter::once(format!("{name}.step")).chain((2..).map(|i| format!("{name} {i}.step")));
    let mut paths = names.map(|n| board.with_file_name(n));
    paths.find(|p| !p.exists() || is_ours(p)).unwrap_or_else(|| board.with_extension("step"))
}

fn save(board: &Board, path: &Path, folder: Option<PathBuf>, compute: Compute) -> std::io::Result<(PathBuf, Written)> {
    let mut finder = Finder::new(Places::of_user(path.parent().unwrap_or(Path::new("."))));
    let space = Space::new(board, &mut finder);
    let mut shelf = Shelf::new(folder, compute, || {});
    shelf.fetch(board, &space);
    shelf.finish();
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let done = ecad_step::write(board, &space, &shelf, &name, &ecad_fab::Stamp::now().time, Options::default());
    let file = free(path);
    std::fs::write(&file, &done.text)?;
    Ok((file, done))
}

impl App {
    pub(crate) fn save_for_case(&mut self) {
        self.settle();
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else {
            return self.tell("Open the board first. The schematic has no shape".to_owned(), true);
        };
        if self.case_file.is_some() {
            return;
        }
        let (board, path) = (doc.board.clone(), doc.path.clone());
        let (folder, compute, wake) = (self.depth.folder.clone(), self.compute.clone(), self.wake.clone());
        let (send, saving) = channel();
        // It waits for work on the shared threads, so it has to be on one of its own.
        std::thread::spawn(move || {
            let done = save(&board, &path, folder, compute);
            drop(board);
            if send.send(done).is_ok() {
                wake();
            }
        });
        self.case_file = Some(saving);
        self.tell("Writing the board with all its parts…".to_owned(), false);
    }

    /// Says what has been written once it is there.
    pub(crate) fn finish_case_file(&mut self) {
        let done = match self.case_file.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(done) => done,
        };
        self.case_file = None;
        match done {
            Ok(Ok((file, w))) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                let parts = if w.parts == 1 { "1 part".to_owned() } else { format!("{} parts", w.parts) };
                let mut words = format!("“{name}” is written next to the board, with {parts}");
                // The last line is only where zero is.
                let says = w.says();
                for line in &says[..says.len() - 1] {
                    words = format!("{words}. {line}");
                }
                self.tell(words, !w.has_outline);
                self.requests.push(Request::Show(file));
            }
            Ok(Err(e)) => {
                let why = crate::unread::unwritten(&e);
                self.tell(format!("This could not be written: {why}"), true);
            }
            Err(_) => self.tell("The board could not be written".to_owned(), true),
        }
    }
}
