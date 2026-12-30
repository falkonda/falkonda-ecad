//! A document with what was done to it.

use crate::Wrong;
use ecad_geom::{Pt, format_mm, parse_mm};
use ecad_sexpr::{Changes, Doc, NodeId, Style};

/// A document that remembers each step, to go back and forth.
pub struct Draft {
    pub doc: Doc,
    past: Vec<(String, Changes)>,
    next: Vec<(String, Changes)>,
    /// How many steps there were when it was last saved.
    saved: Option<usize>,
}

/// Where a document was before something was tried.
pub(crate) struct Trial {
    depth: usize,
    next: Vec<(String, Changes)>,
    saved: Option<usize>,
}

impl Draft {
    pub fn new(doc: Doc) -> Draft {
        Draft { doc, past: Vec::new(), next: Vec::new(), saved: Some(0) }
    }

    /// Does all of it, or nothing if it fails.
    pub fn step<T>(
        &mut self,
        name: &str,
        work: impl FnOnce(&mut Doc) -> Result<T, Wrong>,
    ) -> Result<T, Wrong> {
        self.doc.record_changes();
        let result = work(&mut self.doc);
        let mut changes = self.doc.take_changes();
        if result.is_err() {
            self.doc.exchange(&mut changes);
        } else if !changes.is_empty() {
            // The state that was saved lies on a way that nobody can go any more.
            if self.saved.is_some_and(|s| s > self.past.len()) {
                self.saved = None;
            }
            self.past.push((name.to_owned(), changes));
            self.next.clear();
        }
        result
    }

    /// How many steps were done, for [`Draft::as_one`].
    pub fn depth(&self) -> usize {
        self.past.len()
    }

    /// Makes one step of all since `depth`, called `name`. If the last of them failed, all go back.
    pub fn as_one<T>(&mut self, depth: usize, name: &str, result: Result<T, Wrong>) -> Result<T, Wrong> {
        if result.is_err() {
            while self.past.len() > depth {
                self.undo();
                self.next.pop();
            }
            return result;
        }
        while self.past.len() > depth + 1 {
            if let (Some((_, last)), Some((_, before))) = (self.past.pop(), self.past.last_mut()) {
                before.then(last);
            }
        }
        if let Some(one) = self.past.get_mut(depth) {
            name.clone_into(&mut one.0);
        }
        result
    }

    /// Makes one step of the last two, as when something is dragged.
    pub fn join(&mut self) {
        if self.past.len() < 2 || self.saved == Some(self.past.len() - 1) {
            return;
        }
        if let (Some((_, last)), Some((_, before))) = (self.past.pop(), self.past.last_mut()) {
            before.then(last);
        }
    }

    /// Remembers where it is, for something that is only tried.
    pub(crate) fn begin_trial(&mut self) -> Trial {
        Trial { depth: self.past.len(), next: std::mem::take(&mut self.next), saved: self.saved }
    }

    pub(crate) fn end_trial(&mut self, trial: Trial) {
        while self.past.len() > trial.depth {
            self.undo();
        }
        (self.next, self.saved) = (trial.next, trial.saved);
    }

    /// Takes the last step back, and says which it was.
    pub fn undo(&mut self) -> Option<String> {
        let (name, mut changes) = self.past.pop()?;
        self.doc.exchange(&mut changes);
        self.next.push((name.clone(), changes));
        Some(name)
    }

    pub fn redo(&mut self) -> Option<String> {
        let (name, mut changes) = self.next.pop()?;
        self.doc.exchange(&mut changes);
        self.past.push((name.clone(), changes));
        Some(name)
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.next.is_empty()
    }

    pub fn is_changed(&self) -> bool {
        self.saved != Some(self.past.len())
    }

    pub fn was_saved(&mut self) {
        self.saved = Some(self.past.len());
    }

    pub fn write(&self) -> String {
        self.doc.write(Style::Normal)
    }
}

/// A length or place of a file, in nanometres.
pub(crate) fn length(doc: &Doc, list: NodeId, index: usize) -> Option<i32> {
    parse_mm(&doc.text(doc.arg(list, index)?))
}

pub(crate) fn number(doc: &Doc, list: NodeId, index: usize) -> Option<f64> {
    doc.text(doc.arg(list, index)?).parse().ok()
}

/// Two numbers behind a word, such as `(start 1 2)`.
pub(crate) fn point(doc: &Doc, node: NodeId, head: &str) -> Option<Pt> {
    let list = doc.find(node, head)?;
    Some(Pt { x: length(doc, list, 0)?, y: length(doc, list, 1)? })
}

pub(crate) fn text_of(doc: &Doc, node: NodeId, head: &str) -> Option<String> {
    let list = doc.find(node, head)?;
    Some(doc.text(doc.arg(list, 0)?).into_owned())
}

/// Writes a number behind a word, and adds the word if it is not there.
pub(crate) fn set_number(doc: &mut Doc, node: NodeId, head: &str, index: usize, value: &str) {
    match doc.find(node, head) {
        Some(list) => match doc.arg(list, index) {
            Some(old) => doc.set_atom(old, value),
            None => {
                let new = doc.new_atom(value);
                doc.append(list, new);
            }
        },
        None => {
            let (word, new) = (doc.new_atom(head), doc.new_atom(value));
            let list = doc.new_list(&[word, new]);
            doc.append(node, list);
        }
    }
}

pub(crate) fn set_text(doc: &mut Doc, node: NodeId, head: &str, value: &str) {
    match doc.find(node, head).and_then(|l| doc.arg(l, 0)) {
        Some(old) => doc.set_str(old, value),
        None => {
            let (word, new) = (doc.new_atom(head), doc.new_str(value));
            let list = doc.new_list(&[word, new]);
            doc.append(node, list);
        }
    }
}

pub(crate) fn set_point(doc: &mut Doc, list: NodeId, at: Pt) {
    for (i, v) in [at.x, at.y].into_iter().enumerate() {
        if let Some(old) = doc.arg(list, i) {
            doc.set_atom(old, &format_mm(v));
        }
    }
}

/// `(hide yes)`, or `hide` alone in older files.
pub(crate) fn is_on(doc: &Doc, node: NodeId, head: &str) -> bool {
    let word = |c| doc.head(c).is_none() && doc.text(c) == head;
    match doc.find(node, head) {
        Some(list) => doc.arg(list, 0).is_none_or(|a| doc.text(a) != "no"),
        None => doc.args(node).any(word),
    }
}

pub(crate) fn switch(doc: &mut Doc, node: NodeId, head: &str, on: bool) {
    if is_on(doc, node, head) == on {
        return;
    }
    doc.remove_where(node, |d, c| d.head(c) == Some(head) || d.head(c).is_none() && d.text(c) == head);
    if on {
        let (word, yes) = (doc.new_atom(head), doc.new_atom("yes"));
        let list = doc.new_list(&[word, yes]);
        doc.append(node, list);
    }
}
