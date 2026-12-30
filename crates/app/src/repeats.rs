//! Circuits that are on the board several times: lays the others out like the one that is finished, and says what
//! an update from the schematic laid out by itself.

use crate::app::{App, Command};
use crate::document::Document;
use crate::ui::Area;
use ecad_board::{Board, EditError};
use ecad_repeat::{Circuit, Done, Place, Step, Wiring, Wish, are_done, circuit_of, circuits, copies, is_begun, is_or_are, lay_out, listed};
use ecad_roles::Roles;
use ecad_sexpr::NodeId;
use std::cmp::Reverse;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

const LABEL: &str = "Lay out alike";

/// How long one frame waits for the words of the button. Usual boards need less, the largest half a second.
const PATIENCE: Duration = Duration::from_millis(8);

/// The circuit of the parts that are selected, looked up once for each selection.
pub(crate) struct Offer {
    version: usize,
    parts: Vec<usize>,
    /// The words of the button, if this one has tracks and there are others that differ from it.
    words: Option<String>,
    /// Where they come from, as long as they are not there.
    from: Option<Receiver<Option<String>>>,
}

impl Offer {
    /// The words, if they are there by now.
    fn look(&mut self, patience: Duration) -> Option<String> {
        match self.from.as_ref().map(|f| f.recv_timeout(patience)) {
            None | Some(Err(RecvTimeoutError::Timeout)) => {}
            Some(words) => (self.words, self.from) = (words.unwrap_or_default(), None),
        }
        self.words.clone()
    }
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

/// `Lay out 3 others like CH1`, if these parts belong to a circuit with tracks and others are not like it yet.
fn offer(board: &Board, parts: &[usize]) -> Option<String> {
    let roles = Roles::of(board);
    let wiring = Wiring::new(board, &roles);
    let all = circuits(&wiring);
    let (g, c) = circuit_of(&all, parts)?;
    let source = &all[g][c];
    let is_finished = is_begun(board, &source.all().collect::<Vec<_>>());
    let others: Vec<&Circuit> = all[g].iter().enumerate().filter(|(k, _)| *k != c).map(|o| o.1).collect();
    let n = others.len();
    (is_finished && !are_done(&wiring, source, &others)).then(|| format!("Lay out {n} {} like {}", if n == 1 { "other" } else { "others" }, called(source)))
}

impl App {
    /// What the button under a part says whose circuit is there several times: `Lay out 3 others like CH1`.
    pub(crate) fn offers_repeat(&mut self) -> Option<String> {
        let doc = self.doc.as_ref().filter(|d| !d.is_schematic())?;
        let (parts, version) = (chosen(doc), doc.versions.now());
        if parts.is_empty() {
            return None;
        }
        if let Some(o) = self.offer.as_mut().filter(|o| o.version == version && o.parts == parts) {
            return o.look(Duration::ZERO);
        }
        let (send, from) = channel();
        let (board, own, wake) = (doc.board.clone(), parts.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let words = offer(&board, &own);
            drop(board);
            if send.send(words).is_ok() {
                wake();
            }
        });
        let offer = self.offer.insert(Offer { version, parts, words: None, from: Some(from) });
        offer.look(PATIENCE)
    }

    /// Whether it is still being looked up if other circuits are like the selected one.
    pub fn is_looking_for_alike(&self) -> bool {
        self.offer.as_ref().is_some_and(|o| o.from.is_some())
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
        doc.take_moved(done.board, LABEL);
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
            let what = if done.removed > 0 { "Tracks that were in the way are gone" } else { "Some tracks are left out, as there is not enough room" };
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
