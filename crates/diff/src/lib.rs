//! What is different between two boards or two schematics: in words that a person would use, and where.
//!
//! Things are matched by their ids and then by their names, never by their place in the file. What only looks
//! different, such as a part that moved on its page, is kept apart from what works differently.

mod board;
mod gist;
mod links;
mod pages;
mod rules;
mod state;

pub use board::boards;
pub use pages::{designs, same_sheets};
pub use rules::rules;
pub use state::{Commit, State, What, between, commits, file_texts, git_texts, other_side};

use ecad_sexpr::NodeId;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Kind {
    Sheets,
    Parts,
    Connections,
    Tracks,
    Copper,
    Edge,
    Build,
    Rules,
    Drawings,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Sheets,
        Kind::Parts,
        Kind::Connections,
        Kind::Tracks,
        Kind::Copper,
        Kind::Edge,
        Kind::Build,
        Kind::Rules,
        Kind::Drawings,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Sheets => "Sheets",
            Kind::Parts => "Parts",
            Kind::Connections => "Connections",
            Kind::Tracks => "Tracks",
            Kind::Copper => "Copper areas",
            Kind::Edge => "Edge of the board",
            Kind::Build => "Layers and build",
            Kind::Rules => "Rules",
            Kind::Drawings => "Texts and drawings",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Did {
    Added,
    Removed,
    Changed,
}

/// Something in a file: which sheet of the design, which is 0 on a board, and the node on its page.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Place {
    pub sheet: usize,
    pub node: NodeId,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Change {
    pub kind: Kind,
    pub did: Did,
    /// What it is about, such as `R5` or a net. Parts with the same change are named together.
    pub name: String,
    /// How many things that are.
    pub count: usize,
    /// What is different, in short sentences without a point.
    pub words: String,
    /// It works as before and only looks different.
    pub only_looks: bool,
    pub old: Vec<Place>,
    pub new: Vec<Place>,
}

impl Change {
    fn new(kind: Kind, did: Did, name: impl Into<String>, words: impl Into<String>) -> Change {
        let (name, words) = (name.into(), words.into());
        Change { kind, did, name, count: 1, words, only_looks: false, old: Vec::new(), new: Vec::new() }
    }

    fn at(mut self, old: Vec<Place>, new: Vec<Place>) -> Change {
        (self.old, self.new) = (old, new);
        self
    }

    fn looks(mut self) -> Change {
        self.only_looks = true;
        self
    }
}

/// In the order of the kinds, and by name in each. Parts with the same change become one.
fn sorted(mut all: Vec<Change>) -> Vec<Change> {
    by_name(&mut all);
    let mut out: Vec<(Change, Vec<String>)> = Vec::new();
    let mut known = HashMap::new();
    for c in all {
        if c.kind != Kind::Parts {
            out.push((c, Vec::new()));
            continue;
        }
        let at = *known.entry((c.did, c.words.clone(), c.only_looks)).or_insert(out.len());
        if at == out.len() {
            out.push((c.clone(), vec![c.name]));
        } else {
            let (first, names) = &mut out[at];
            first.count += 1;
            first.old.extend(c.old);
            first.new.extend(c.new);
            names.push(c.name);
        }
    }
    for (c, names) in out.iter_mut().filter(|c| !c.1.is_empty()) {
        c.name = ecad_table::short(names);
    }
    out.into_iter().map(|c| c.0).collect()
}

fn by_name(all: &mut [Change]) {
    all.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| ecad_schematic::natural_order(&a.name, &b.name)));
}

/// Changes from several places in the order of a list.
pub fn in_order(mut all: Vec<Change>) -> Vec<Change> {
    by_name(&mut all);
    all
}

/// `4 parts, 2 connections`: what there is, in short.
pub fn summary(all: &[Change]) -> String {
    if all.is_empty() {
        return "No difference".to_owned();
    }
    let count = |k: Kind| all.iter().filter(|c| c.kind == k).map(|c| c.count).sum::<usize>();
    let words = |k: Kind| {
        let n = count(k);
        let (one, many) = match k {
            Kind::Sheets => ("sheet", "sheets"),
            Kind::Parts => ("part", "parts"),
            Kind::Connections => ("connection", "connections"),
            Kind::Tracks => ("net with other tracks", "nets with other tracks"),
            Kind::Copper => ("copper area", "copper areas"),
            Kind::Edge => return Some("the edge".to_owned()).filter(|_| n > 0),
            Kind::Build => return Some("the build".to_owned()).filter(|_| n > 0),
            Kind::Rules => ("rule", "rules"),
            Kind::Drawings => ("drawing", "drawings"),
        };
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    Kind::ALL.into_iter().filter_map(words).collect::<Vec<_>>().join(", ")
}

/// `10k → 12k`, or what was put in or taken out.
fn turned(what: &str, old: &str, new: &str) -> String {
    match (old.is_empty(), new.is_empty()) {
        (true, _) => format!("{what} {new}, had none"),
        (_, true) => format!("{what} {old} taken out"),
        _ => format!("{what} {old} → {new}"),
    }
}
