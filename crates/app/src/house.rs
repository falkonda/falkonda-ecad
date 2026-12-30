//! Commands show their files in a window that has nothing open: `ecad show FILE`, and an AI that begins
//! something new. The window has a door of its own for that (`ecad_link::window`), apart from the one of
//! its design (`aide.rs`). Nothing but the view changes by it, so nobody is asked.

use crate::app::{App, Wake};
use ecad_link::door::{Design, Door, What};
use ecad_link::mcp::Content;
use ecad_link::window::{self, BUSY, OPEN};
use std::path::{Path, PathBuf};

const KINDS: [&str; 3] = ["kicad_sch", "kicad_pcb", "kicad_pro"];

#[derive(Default)]
pub(crate) struct House {
    door: Option<Door>,
    /// What is on its way into this window, and whether an AI wants to work on it.
    coming: Option<Coming>,
}

struct Coming {
    file: PathBuf,
    for_ai: bool,
    /// It was given to the window, which is still reading it or has it by now.
    begun: bool,
}

impl App {
    /// Without a folder for doors, or if there can be none, files only come by hand.
    pub(crate) fn open_house(&mut self, wake: Wake) {
        let Some(folder) = &self.aide.folder else { return };
        self.house.door = window::door(folder, &KINDS, wake).ok();
    }

    /// The files of the design, as others name them.
    pub(crate) fn files_behind(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = Vec::new();
        for d in self.halves() {
            files.push(d.path.clone());
            files.extend(d.pages.iter().flat_map(|p| &p.design.pages).map(|p| p.0.clone()));
        }
        files.extend(self.doc.iter().map(|d| d.path.with_extension("kicad_pro")));
        let mut files: Vec<PathBuf> = files.iter().filter_map(|f| dunce::canonicalize(f).ok()).collect();
        files.sort();
        files.dedup();
        files
    }

    /// Hears what the window is asked for, and gives the file that it has to open now.
    pub(crate) fn look_at_house(&mut self) -> Option<PathBuf> {
        self.house.door.as_ref()?;
        let files = self.files_behind();
        let kinds = KINDS.map(str::to_owned).to_vec();
        let as_now = Design { files: files.clone(), opens: kinds, ..Design::default() };
        while let Some(ask) = self.house.door.as_ref().and_then(Door::hear) {
            let What::Call(call) = ask.what else { continue };
            let file = Path::new(call.arguments["file"].as_str().unwrap_or_default());
            let answer = match dunce::canonicalize(file) {
                _ if call.tool != OPEN => Err("a window only opens files".to_owned()),
                Err(e) => Err(format!("{}: {e}", file.display())),
                Ok(file) => self.take_in(file, &files, call.arguments["for_ai"] == true),
            };
            call.reply.send(answer.map(|()| Content::Text("it is on its way".to_owned())));
        }
        let (mut opens, is_loading) = (None, self.is_loading());
        if let Some(coming) = &mut self.house.coming {
            if files.contains(&coming.file) {
                self.aide.invited |= coming.for_ai;
                self.house.coming = None;
            } else if !coming.begun {
                coming.begun = true;
                opens = Some(coming.file.clone());
            } else if !is_loading {
                // It could not be read, which the window has said.
                self.house.coming = None;
            }
        }
        // Without the file of the door nobody finds it, which is no reason to stop anything.
        let _ = self.house.door.as_mut()?.is_for(as_now);
        opens
    }

    fn take_in(&mut self, file: PathBuf, open: &[PathBuf], for_ai: bool) -> Result<(), String> {
        let is_coming = self.house.coming.as_ref().is_some_and(|c| c.file == file);
        let is_free = self.doc.is_none() && self.house.coming.is_none() && !self.is_loading();
        if !is_coming && !is_free && !open.contains(&file) {
            return Err(BUSY.to_owned());
        }
        let begun = is_coming && self.house.coming.as_ref().is_some_and(|c| c.begun);
        self.house.coming = Some(Coming { file, for_ai, begun });
        Ok(())
    }
}
