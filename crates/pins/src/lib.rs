//! Chooses the pins of a processor so that its tracks get short and don't cross, changes the schematic
//! accordingly, and writes the new pins down for the program.
//!
//! A processor can do most jobs on many of its pins. Which one is drawn in the schematic is mostly the
//! first that came to mind, while on the board another one is right next to where the net goes. Only what
//! can surely move moves: a plain pin to a plain pin, a line of an interface to a pin that has the same
//! line. Everything else stays, with the reason in words.

mod choose;
mod code;
mod draw;
mod skill;
mod uses;

pub use choose::Reach;
pub use code::{Code, code};
pub use skill::Family;
pub use uses::{Job, Pin, Processor};

use ecad_board::{Board, NetId};
use ecad_edit::EditError;
use ecad_geom::Pt;
use ecad_helper::view::View;
use ecad_schematic::{Design, Nets};
use ecad_sexpr::NodeId;
use std::collections::{BTreeMap, BTreeSet};

/// Why a net stays that would have to be routed again.
pub const ROUTED: &str = "has tracks already";

/// What the engineer decided. Pins go by their numbers.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Wish {
    /// These stay.
    pub keep: BTreeSet<String>,
    /// Any pin will do for these, although the schematic does not tell.
    pub free: BTreeSet<String>,
    /// Nets that have tracks already can move too. Their tracks have to go then.
    pub routed_too: bool,
}

/// A net that goes to another pin.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Move {
    /// Without the path in front.
    pub net: String,
    /// Number and name of the pin.
    pub from: (String, String),
    pub to: (String, String),
    /// What it is for, in words.
    pub what: String,
}

/// A net that stays, and why.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stay {
    pub net: String,
    pub pin: (String, String),
    pub why: String,
    /// Whether the engineer may say otherwise.
    pub sure: bool,
}

/// The straight way of a net from the processor to the nearest pad of another part.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Line {
    pub now: [Pt; 2],
    pub then: [Pt; 2],
    pub is_moved: bool,
}

pub struct Plan {
    pub processor: Processor,
    pub moves: Vec<Move>,
    pub stays: Vec<Stay>,
    pub before: Reach,
    pub after: Reach,
    pub lines: Vec<Line>,
    changes: Vec<(usize, usize)>,
    renamed: BTreeMap<usize, String>,
    /// The nets of the pins as they are now.
    nets: Vec<String>,
}

/// The references of the processors whose pins can be chosen, the largest first.
pub fn processors(design: &Design, nets: &Nets) -> Vec<String> {
    let view = View::of(design, nets);
    let mut all = uses::processors(&view);
    all.sort_by_key(|c| std::cmp::Reverse(c.pins.len()));
    all.into_iter().map(|c| c.reference.clone()).collect()
}

/// Looks for better pins on a board whose parts are placed.
pub fn plan(design: &Design, board: &Board, reference: &str, wish: &Wish) -> Result<Plan, String> {
    let nets = Nets::new(design);
    let view = View::of(design, &nets);
    let chip = view.chips.iter().find(|c| c.reference == reference);
    let chip = chip.ok_or(format!("there is no processor {reference}"))?;
    let known = "It knows STM32, RP2040, RP2350, ESP32, ESP32-S2, S3, C3 and C6, nRF52832, nRF52840 and ATmega328";
    let mut own = uses::read(design, &nets, &view, chip)
        .ok_or(format!("the pins of {} ({reference}) are not known. {known}", chip.name))?;
    for pin in &mut own.pins {
        match &pin.job {
            Job::Kept { sure: false, .. } if wish.free.contains(&pin.number) => pin.job = Job::Plain,
            Job::Open | Job::Kept { .. } => {}
            _ if wish.keep.contains(&pin.number) => {
                pin.job = Job::Kept { why: "you keep it here".to_owned(), sure: false };
            }
            _ => {}
        }
    }
    let choice = choose::choose(&own, &nets, board, wish.routed_too)
        .ok_or(format!("{reference} is not on the board yet"))?;
    let net = |p: usize| own.pins[p].net.map_or(String::new(), |n| short(&nets.all[n].name));
    let spot = |p: usize| (own.pins[p].number.clone(), own.pins[p].name.clone());
    let mut moves: Vec<Move> = (choice.moves.iter())
        .map(|&(a, b)| Move {
            net: net(a),
            from: spot(a),
            to: spot(b),
            what: words(&own.pins[a].job, choice.renamed.get(&a)),
        })
        .collect();
    moves.sort_by(|a, b| ecad_schematic::natural_order(&a.net, &b.net));
    let mut stays: Vec<Stay> = Vec::new();
    for (i, pin) in own.pins.iter().enumerate().filter(|(_, p)| p.net.is_some()) {
        let (why, sure) = match &pin.job {
            Job::Kept { why, .. } if why == "supply" => continue,
            Job::Kept { why, sure } => (why.clone(), *sure),
            Job::Open => continue,
            _ if choice.moves.iter().any(|m| m.0 == i) => continue,
            _ if !wish.routed_too && choice.routed.contains(&i) => (ROUTED.to_owned(), true),
            _ => ("is on a good pin already".to_owned(), true),
        };
        stays.push(Stay { net: net(i), pin: spot(i), why, sure });
    }
    stays.sort_by(|a, b| ecad_schematic::natural_order(&a.net, &b.net));
    Ok(Plan {
        moves,
        stays,
        lines: (choice.lines.iter())
            .map(|&(p, now, then)| Line { now, then, is_moved: choice.moves.iter().any(|m| m.0 == p) })
            .collect(),
        before: choice.before,
        after: choice.after,
        changes: choice.moves,
        renamed: choice.renamed,
        nets: (0..own.pins.len()).map(net).collect(),
        processor: own,
    })
}

/// The name of a net as people say it.
fn short(name: &str) -> String {
    let name = ecad_sexpr::markup::unescape(name.rsplit('/').next().unwrap_or(name));
    let inner = name.strip_prefix("Net-(").and_then(|n| n.strip_suffix(')'));
    inner.map_or(name.clone(), str::to_owned)
}

fn words(job: &Job, new: Option<&String>) -> String {
    match job {
        Job::Plain => "any free pin will do".to_owned(),
        Job::Pulses => "it can make pulses there too, to dim or steer".to_owned(),
        Job::Wakes => "any pin with a number of its own can tell the program".to_owned(),
        Job::Analog(unit) => format!("measured by {unit}"),
        Job::Function(f) => f.clone(),
        Job::Line { bus, which, .. } => match (which, new) {
            (Some(w), Some(new)) => format!("{new} instead of {w}, which is the same"),
            (Some(w), None) => format!("{w} has it there too"),
            (None, _) => format!("{} can be on any free pin", bus.word()),
        },
        Job::Open | Job::Kept { .. } => String::new(),
    }
}

impl Plan {
    /// Puts the nets on their new pins in the schematic, as one step that can be undone. The board follows with
    /// the next update from the schematic.
    pub fn apply(&self, design: &mut Design) -> Result<(), EditError> {
        let mut chosen: BTreeMap<usize, Option<String>> = BTreeMap::new();
        for &(from, to) in &self.changes {
            let pin = &self.processor.pins[from];
            let Some(function) = &pin.chosen else { continue };
            // `GPIO_EXTI3` on another pin is `GPIO_EXTI7`.
            let new = &self.processor.pins[to].skill.functions;
            let stem = |f: &str| f.trim_end_matches(|c: char| c.is_ascii_digit()).to_uppercase();
            let is_any = matches!(pin.job, Job::Wakes | Job::Analog(_));
            let same = new.iter().find(|f| *f == function);
            let same = same.or_else(|| new.iter().find(|f| is_any && stem(f) == stem(function)));
            chosen.entry(from).or_insert(None);
            chosen.insert(to, same.cloned());
        }
        // A function goes with its net, and what comes instead has its own.
        for &(_, to) in &self.changes {
            if self.processor.pins[to].chosen.is_some() {
                chosen.entry(to).or_insert(None);
            }
        }
        draw::apply(design, &self.processor, &self.changes, &chosen)
    }

    /// Tracks and vias of the nets that move, which would lead to the wrong pin. To be asked before the board
    /// is brought up to date.
    pub fn old_tracks(&self, board: &Board) -> Vec<NodeId> {
        let Some(chip) = board.footprint(&self.processor.reference) else { return Vec::new() };
        let pads: BTreeSet<&str> =
            self.changes.iter().map(|c| self.processor.pins[c.0].pad.as_str()).collect();
        let own = chip.pads.iter().filter(|p| pads.contains(p.number.as_str())).map(|p| p.net);
        let nets: BTreeSet<_> = own.filter(|n| *n != NetId::NONE).collect();
        let tracks = board.tracks.iter().map(|t| (t.net, t.node));
        let all = tracks.chain(board.vias.iter().map(|v| (v.net, v.node)));
        all.filter(|(n, _)| nets.contains(n)).map(|(_, node)| node).collect()
    }

    pub(crate) fn net_of(&self, pin: usize) -> String {
        self.nets[pin].clone()
    }

    /// The pin that each net is on afterwards, and what the interface there is called now.
    pub(crate) fn places(&self) -> Vec<(usize, usize, Option<&String>)> {
        let pins = self.processor.pins.iter().enumerate();
        let used = pins.filter(|(_, p)| p.net.is_some() && p.job != Job::Open);
        let used = used.filter(|(_, p)| !matches!(&p.job, Job::Kept { why, .. } if why == "supply" || why == "crystal"));
        let to = |i: usize| self.changes.iter().find(|c| c.0 == i).map_or(i, |c| c.1);
        used.map(|(i, _)| (i, to(i), self.renamed.get(&i))).collect()
    }
}
