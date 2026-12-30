//! Circuits that are on the board several times: lays the others out like the one that is finished, and says what
//! an update from the schematic laid out by itself.

use crate::app::{App, Command};
use crate::document::Document;
use crate::ui::Area;
use ecad_board::{Board, EditError};
use ecad_repeat::{Circuit, Done, Fresh, Place, Step, Wiring, Wish, circuit_of, circuits, copies, is_begun, lay_out};
use ecad_roles::Roles;
use ecad_sexpr::NodeId;
use std::cmp::Reverse;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const LABEL: &str = "Lay out alike";

/// The circuit of the parts that are selected, looked up once for each selection.
pub(crate) struct Offer {
    version: usize,
    parts: Vec<usize>,
    /// The words of the button, if there are others and this one has tracks.
    words: Option<String>,
}

/// The others are being laid out.
pub(crate) struct Repeating {
    from: Receiver<Result<(Done, String, Vec<Circuit>), Trouble>>,
    /// If anything else was changed meanwhile, it counts no more.
    version: usize,
}

enum Trouble {
    /// Nothing else is wired like it. With what was looked for.
    Alone(String),
    Edit(EditError),
}

/// `CH1`, or `the circuit of U3`.
fn called(c: &Circuit) -> String {
    if c.is_sheet { c.name.clone() } else { format!("the circuit of {}", c.name) }
}

/// `CH2`, `CH2 and CH3`, `CH2, CH3 and 6 more`.
fn listed(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] if all.len() <= 4 => format!("{} and {last}", most.join(", ")),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

fn is_or_are(n: usize) -> &'static str {
    if n == 1 { "is" } else { "are" }
}

/// What an update laid out by itself, in one sentence for each finished circuit. Empty if there was nothing.
pub(crate) fn told(fresh: &[Fresh]) -> String {
    let mut groups: Vec<((&str, bool), Vec<&Fresh>)> = Vec::new();
    for f in fresh {
        let key = (f.like.as_str(), f.is_kept);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(f),
            None => groups.push((key, vec![f])),
        }
    }
    let one = |((like, is_kept), all): &((&str, bool), Vec<&Fresh>)| {
        let names: Vec<String> = all.iter().map(|f| f.name.clone()).collect();
        let like = if *is_kept { "as it was kept with the block".to_owned() } else { format!("like {like}") };
        let beside = all.iter().filter(|f| f.place == Place::Beside).count();
        let place = match beside {
            0 => "",
            n if n == all.len() => ", beside the board",
            _ => ", some beside the board as there is no more room",
        };
        format!("{} {} laid out {like}{place}", listed(&names), is_or_are(all.len()))
    };
    groups.iter().map(one).collect::<Vec<_>>().join(". ")
}

fn chosen(doc: &Document) -> Vec<usize> {
    doc.chosen_parts().into_iter().map(|p| p as usize).collect()
}

/// The circuit that is meant with these parts, and the others like it.
fn others(wiring: &Wiring, parts: &[usize]) -> (Circuit, Vec<Circuit>) {
    let all = circuits(wiring);
    let source = match circuit_of(&all, parts) {
        Some((g, c)) => all[g][c].clone(),
        // Any parts will do, as long as others are wired like them.
        None => {
            let pads = |p: usize| wiring.board.footprints[p].pads.len();
            let main = parts.iter().copied().max_by_key(|&p| (pads(p), Reverse(p)));
            let name = main.map_or(String::new(), |p| wiring.board.footprints[p].reference().to_owned());
            Circuit { name, parts: parts.iter().map(|&p| Some(p)).collect(), is_sheet: false }
        }
    };
    let set: Vec<usize> = source.all().collect();
    let found = copies(wiring, &set, wiring);
    (Circuit { parts: set.into_iter().map(Some).collect(), ..source }, found)
}

fn repeat(board: &Board, parts: &[usize]) -> Result<(Done, String, Vec<Circuit>), Trouble> {
    let roles = Roles::of(board);
    let wiring = Wiring::new(board, &roles);
    let (source, others) = others(&wiring, parts);
    if others.is_empty() {
        return Err(Trouble::Alone(called(&source)));
    }
    let to: Vec<&Circuit> = others.iter().collect();
    let done = lay_out(&wiring, &source, &wiring, &to, Wish::Best, Step::New(LABEL)).map_err(Trouble::Edit)?;
    Ok((done, called(&source), others))
}

impl App {
    /// What the button under a part says whose circuit is there several times: `Lay out 3 others like CH1`.
    pub(crate) fn offers_repeat(&mut self) -> Option<String> {
        let doc = self.doc.as_ref().filter(|d| !d.is_schematic())?;
        let (parts, version) = (chosen(doc), doc.versions.now());
        if parts.is_empty() {
            return None;
        }
        if let Some(o) = self.offer.as_ref().filter(|o| o.version == version && o.parts == parts) {
            return o.words.clone();
        }
        let roles = Roles::of(&doc.board);
        let wiring = Wiring::new(&doc.board, &roles);
        let all = circuits(&wiring);
        let words = circuit_of(&all, &parts).and_then(|(g, c)| {
            let source = &all[g][c];
            let is_finished = is_begun(&doc.board, &source.all().collect::<Vec<_>>());
            let n = all[g].len() - 1;
            is_finished.then(|| format!("Lay out {n} {} like {}", if n == 1 { "other" } else { "others" }, called(source)))
        });
        self.offer = Some(Offer { version, parts, words: words.clone() });
        words
    }

    /// Lays all circuits that are wired like the selected one out like it.
    pub(crate) fn repeat_layout(&mut self) {
        if self.refuses() || self.repeating.is_some() {
            return;
        }
        self.settle();
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else {
            return self.tell("This is for the board: select a part of a finished circuit there".to_owned(), false);
        };
        let parts = chosen(doc);
        if parts.is_empty() {
            return self.tell("Select a part of the circuit that is finished first".to_owned(), false);
        }
        let (board, version) = (doc.board.clone(), doc.versions.now());
        let (send, from) = channel();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let done = repeat(&board, &parts);
            drop(board);
            if send.send(done).is_ok() {
                wake();
            }
        });
        self.repeating = Some(Repeating { from, version });
    }

    /// Takes over the board with the others laid out.
    pub(crate) fn finish_repeat(&mut self) {
        let done = match self.repeating.as_ref().map(|r| r.from.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(done) => done,
        };
        let Some(repeating) = self.repeating.take() else { return };
        let is_same = |d: &&mut Document| !d.is_schematic() && d.versions.now() == repeating.version;
        let Some(doc) = self.doc.as_mut().filter(is_same) else { return };
        let (done, like, others) = match done {
            Ok(Ok(done)) => done,
            Ok(Err(Trouble::Alone(name))) => {
                return self.tell(format!("Nothing else on the board is wired like {name}"), false);
            }
            Ok(Err(Trouble::Edit(e))) => return self.tell(format!("The others were not laid out: {e}"), true),
            Err(_) => return self.tell("The others were not laid out, as something went wrong".to_owned(), true),
        };
        let mut nodes: Vec<NodeId> = Vec::new();
        let (mut names, mut why_not, mut is_beside, mut open) = (Vec::new(), Vec::new(), false, 0);
        for (copy, laid) in others.iter().zip(&done.copies) {
            match laid {
                Ok((spot, laid)) => {
                    names.push(copy.name.clone());
                    nodes.extend(&laid.nodes);
                    is_beside |= spot.place == Place::Beside;
                    open += laid.other_wiring.len() + laid.blocked.len();
                }
                Err(why) => why_not.push(format!("{} stays as it is: {why}", copy.name)),
            }
        }
        if names.is_empty() {
            return self.tell(why_not.join(". "), true);
        }
        doc.take_board(done.board);
        self.after_change();
        if let Some(doc) = &self.doc {
            let new = doc.with_nodes(&nodes);
            self.select(new);
        }
        let mut words = format!("{} {} laid out like {like}", listed(&names), is_or_are(names.len()));
        if is_beside {
            words += ", beside the board where there is no room";
        }
        for why in &why_not {
            words += &format!(". {why}");
        }
        if done.removed > 0 || open > 0 {
            let what = if done.removed > 0 { "Tracks that were in the way are gone" } else { "Some tracks are left out, as something is in the way" };
            words += &format!(". {what}: {} lays them anew", self.keys_for(Command::Route));
        }
        let undo = self.keys_for(Command::Undo);
        self.tell(format!("{words}. {undo} takes it back"), !why_not.is_empty());
    }

    /// The button for it.
    pub(crate) fn offer_repeat(&mut self, row: Area, words: &str) {
        if self.ui.side_button("lay out others", row, words) {
            self.run(Command::Repeat);
        }
    }

    /// Whether other circuits are being laid out.
    pub fn is_repeating(&self) -> bool {
        self.repeating.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_laid_out_is_told_in_one_sentence() {
        let fresh = |name: &str, like: &str, is_kept, place| Fresh {
            name: name.into(),
            like: like.into(),
            is_kept,
            place,
            parts: Vec::new(),
            others: Vec::new(),
            open: Vec::new(),
        };
        assert_eq!(told(&[]), "");
        let row = [fresh("CH2", "CH1", false, Place::InLine), fresh("CH3", "CH1", false, Place::InLine)];
        assert_eq!(told(&row), "CH2 and CH3 are laid out like CH1");
        let kept = [fresh("Amp", "amp", true, Place::Beside), row[0].clone()];
        assert_eq!(told(&kept), "Amp is laid out as it was kept with the block, beside the board. CH2 is laid out like CH1");
        let many: Vec<String> = (1..=8).map(|n| format!("CH{n}")).collect();
        assert_eq!(listed(&many), "CH1, CH2 and 6 more");
        assert_eq!(listed(&many[..4]), "CH1, CH2, CH3 and CH4");
    }
}
