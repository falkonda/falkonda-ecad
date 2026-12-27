//! New projects: an empty page and an empty board in a folder of their own.

use crate::app::{App, Request};
use crate::desk::Beside;
use crate::looking::Looking;
use crate::project::file_of;
use crate::question::Next;
use ecad_finish::create;
use std::path::{Path, PathBuf};

impl App {
    /// Makes a new project at a place that was chosen, and opens it. Gives its schematic.
    pub(crate) fn create(&mut self, path: &Path) -> Option<PathBuf> {
        match create(path) {
            Ok(schematic) => {
                if self.goes_beside(&schematic) {
                    let design = Beside { path: schematic.clone(), is_new: true };
                    self.requests.push(Request::Beside(design));
                } else {
                    self.open_new(schematic.clone());
                }
                Some(schematic)
            }
            Err(e) => {
                self.tell(format!("Could not make the project: {e}"), true);
                None
            }
        }
    }

    /// Opens a project that was made just now.
    pub fn open_new(&mut self, schematic: PathBuf) {
        // The guide says how to begin.
        self.guide.greets = Some(schematic.clone());
        self.looking = Looking::No;
        self.leave(Next::Open(schematic));
    }

    /// Whether this file goes into a tab of its own, as another project is open in this one.
    pub(crate) fn goes_beside(&self, path: &Path) -> bool {
        let project = file_of(path.to_owned()).with_extension("");
        self.inside
            && self.doc.as_ref().is_some_and(|d| d.path.with_extension("") != project)
    }
}
