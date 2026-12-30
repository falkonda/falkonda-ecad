//! Another footprint for parts that are on the board already.

use crate::app::App;
use crate::document::{Document, Target};
use crate::draw_part::few;
use crate::keep::Said;
use crate::shelf::Fit;
use ecad_board::Board;
use ecad_sexpr::{Doc, NodeId};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// What the step is called, to undo it.
const ONE: &str = "Change the footprint";
const MANY: &str = "Change footprints";

/// The footprints that a board has, those that are used most first.
pub(crate) fn used(board: &Board) -> Vec<(String, usize)> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for f in board.footprints.iter().filter(|f| f.lib_id.contains(':')) {
        *count.entry(&f.lib_id).or_default() += 1;
    }
    let mut all: Vec<_> = count.into_iter().map(|(id, n)| (id.to_owned(), n)).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    all
}

/// What suits these parts of a board.
pub(crate) fn fit(board: &Board, parts: &[u32]) -> Fit {
    let mut fit = Fit::default();
    for &p in parts {
        let f = &board.footprints[p as usize];
        let filters = ecad_update::filters(&board.doc, f.node).1;
        fit.filters = filters.split_whitespace().map(str::to_lowercase).collect();
        fit.pins = numbers(f).len();
    }
    fit
}

fn numbers(f: &ecad_board::Footprint) -> HashSet<&str> {
    f.pads.iter().map(|p| &*p.number).filter(|n| !n.is_empty()).collect()
}

impl Document {
    /// The parts of a board that are selected, or that something selected belongs to.
    pub(crate) fn chosen_parts(&self) -> Vec<u32> {
        let part = |t: &Target| match *t {
            Target::Part(p) => Some(p),
            Target::Item(i) => self.part_of(i),
            Target::Net(_) => None,
        };
        let mut all: Vec<u32> = self.selection.iter().filter_map(part).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Puts another footprint in the place of these. Gives the pads that are missing now, though
    /// something was connected to them.
    fn exchange(&mut self, parts: &[u32], source: &Doc, id: &str) -> Result<Vec<String>, String> {
        let all = &self.board.footprints;
        let old: Vec<NodeId> = parts.iter().map(|&p| all[p as usize].node).collect();
        let joined = |&p: &u32| {
            let f = &all[p as usize];
            let pads = f.pads.iter().filter(|p| p.net != ecad_board::NetId::NONE);
            pads.map(|p| (f.reference().to_owned(), p.number.clone())).collect::<HashSet<_>>()
        };
        let before: HashSet<(String, String)> = parts.iter().flat_map(joined).collect();
        let mut new = Vec::new();
        let label = if parts.len() == 1 { ONE } else { MANY };
        self.change(label, |e| {
            for node in old {
                new.push(e.replace_footprint(node, source, id)?);
            }
            Ok(Some(new.clone()))
        })
        .map_err(|e| format!("This did not work: {e}"))?;
        let now = self.board.footprints.iter().filter(|f| new.contains(&f.node));
        let has: HashSet<(&str, &str)> =
            now.flat_map(|f| numbers(f).into_iter().map(|n| (f.reference(), n))).collect();
        let lost = before.iter().filter(|(r, n)| !has.contains(&(r, n)));
        let mut lost: Vec<String> = lost.map(|(r, n)| format!("{r}.{n}")).collect();
        lost.sort();
        Ok(lost)
    }

    /// The parts of a board with this footprint: those that may be changed, and the names of the locked.
    fn with_footprint(&self, id: &str, is_one: impl Fn(&str) -> bool) -> (Vec<u32>, Vec<String>) {
        let all = self.board.footprints.iter().zip(0..);
        let all = all.filter(|(f, _)| f.lib_id == id && is_one(f.reference())).map(|(_, i)| i);
        let (held, free): (Vec<u32>, Vec<u32>) = all.partition(|&p| self.is_locked(Target::Part(p)));
        let name = |p: u32| self.board.footprints[p as usize].reference().to_owned();
        (free, held.into_iter().map(name).collect())
    }

    /// The name of the one symbol that is chosen on a page.
    pub(crate) fn chosen_name(&self) -> Option<String> {
        let pages = self.pages.as_ref()?;
        let [Target::Part(p)] = self.selection[..] else { return None };
        let crate::pages::Owner::Symbol(s) = pages.owner(p) else { return None };
        let page = &pages.design.pages[pages.design.sheets[pages.sheet].page].1;
        let symbol = page.symbols.get(s as usize)?;
        symbol.fields.iter().find(|f| f.name == "Reference").map(|f| f.value.clone())
    }

    /// Writes into a schematic that these parts have this footprint.
    fn note_footprint(&mut self, parts: &HashSet<String>, id: &str) -> bool {
        let Some(pages) = &self.pages else { return false };
        let design = &pages.design;
        let mut nodes: Vec<(usize, NodeId)> = (design.parts.iter())
            .filter(|p| parts.contains(&p.reference))
            .map(|p| (design.sheets[p.sheet].page, design.symbol(p).node))
            .collect();
        nodes.sort_unstable();
        nodes.dedup();
        let done = self.change_design(ONE, |all, _| {
            for (page, node) in nodes {
                all.page(page).set_field(node, "Footprint", id)?;
            }
            Ok(None)
        });
        done.is_ok()
    }
}

impl App {
    /// Gives the selected parts of a board another footprint, in the schematic as well.
    pub(crate) fn exchange_footprints(&mut self, id: &str) {
        if self.refuses() {
            return;
        }
        let Some(doc) = &mut self.doc else { return };
        let parts = doc.chosen_parts();
        if parts.iter().any(|&p| doc.is_locked(Target::Part(p))) {
            return self.tell("This is locked. Press L to unlock it".to_owned(), true);
        }
        let (lost, noted) = match self.exchange_parts(&parts, id) {
            Ok(done) => done,
            Err(why) => return self.tell(why, true),
        };
        let name = id.rsplit(':').next().unwrap_or(id);
        let place = if noted { ", in the schematic too" } else { "" };
        match lost.as_slice() {
            [] => self.tell(format!("Now {name}{place}"), false),
            all => {
                let more = if all.len() > 4 { " and more" } else { "" };
                let pads = all[..all.len().min(4)].join(", ");
                let text = format!("{name} has no pad for {pads}{more}. Ctrl Z takes it back");
                self.tell(text, true);
            }
        }
    }

    /// The same without words, for these parts. Gives the pads that are missing now, and whether the
    /// schematic was told.
    fn exchange_parts(&mut self, parts: &[u32], id: &str) -> Result<(Vec<String>, bool), String> {
        let Some(doc) = &mut self.doc else { return Ok((Vec::new(), false)) };
        let folder = doc.path.parent().unwrap_or(Path::new("")).to_owned();
        let source = crate::shelf::libraries(&folder, self.own_parts.as_deref()).footprint(id);
        let source = source.map_err(|e| format!("This footprint cannot be read: {e}"))?.doc;
        let names = |components: &[ecad_schematic::Component], board: &Board, parts: &[u32]| {
            let is_one = |n: NodeId| parts.iter().any(|&p| board.footprints[p as usize].node == n);
            let links = ecad_update::links(board, components).into_iter();
            let chosen = links.filter(|l| is_one(l.footprint));
            chosen.map(|l| components[l.component].reference.clone()).collect::<HashSet<_>>()
        };
        let half = self.other.as_mut().map(|o| &mut o.doc).filter(|d| d.is_schematic());
        let known = half.as_ref().map(|h| names(&h.components(), &doc.board, parts));
        let lost = doc.exchange(parts, &source, id)?;
        let label = if parts.len() == 1 { ONE } else { MANY };
        let all: Vec<_> = self.picked().into_iter().map(|n| (n, id.to_owned())).collect();
        let mut noted = self.tell_schematic(label, &Said::Field("Footprint"), &all);
        let half = self.other.as_mut().map(|o| &mut o.doc).filter(|d| d.is_schematic());
        if let (Some(half), Some(known), Some(doc)) = (half, known, &self.doc)
            && !known.is_empty()
        {
            // A page that is used several times says it for all of them.
            noted = noted || half.note_footprint(&known, id);
            // Other uses of the same page have it now as well, though not on the board.
            let components = half.components();
            let differs = |l: &ecad_update::Link| {
                let f = doc.board.footprints.iter().find(|f| f.node == l.footprint);
                f.is_some_and(|f| f.lib_id != components[l.component].footprint)
            };
            self.behind |= ecad_update::links(&doc.board, &components).iter().any(differs);
        }
        self.after_change();
        Ok((lost, noted))
    }

    /// Gives a footprint that was just saved to the parts that had the old one: to all of them, or only
    /// to the chosen one. Both halves of the design get it.
    pub(crate) fn give_footprint(&mut self, old: &str, id: &str, for_all: bool) {
        let mut words = format!("{id} is saved");
        let (is_schematic, looks_only) = match &self.doc {
            Some(doc) => (doc.is_schematic(), self.looks_only()),
            None => return self.tell(words, false),
        };
        if looks_only {
            return self.tell(words, false);
        }
        let mut lost = Vec::new();
        let (mut new, mut locked): (Vec<String>, Vec<String>) = Default::default();
        if is_schematic {
            let Some(doc) = &mut self.doc else { return };
            let chosen = (!for_all).then(|| doc.chosen_name()).flatten();
            let is_one = |r: &str| chosen.as_deref().is_none_or(|c| c == r);
            let had = doc.components().into_iter().filter(|c| c.footprint == old);
            let parts: HashSet<String> = had.map(|c| c.reference).filter(|r| is_one(r)).collect();
            if old != id && !parts.is_empty() && doc.note_footprint(&parts, id) {
                self.after_change();
            }
            let folder = self.doc.as_ref().and_then(|d| d.path.parent()).unwrap_or(Path::new("")).to_owned();
            let own = self.own_parts.clone();
            let half = self.other.as_mut().map(|o| &mut o.doc).filter(|d| !d.is_schematic());
            if let Some(board) = half {
                let (free, held) = board.with_footprint(old, |r| parts.contains(r));
                locked = held;
                let source = crate::shelf::libraries(&folder, own.as_deref()).footprint(id);
                if let (Ok(source), false) = (source, free.is_empty()) {
                    match board.exchange(&free, &source.doc, id) {
                        Ok(gone) => lost = gone,
                        Err(why) => return self.tell(format!("{words}. {why}"), true),
                    }
                }
            }
            new = parts.into_iter().filter(|p| !locked.contains(p)).collect();
        } else if let Some(doc) = &self.doc {
            let chosen = doc.chosen_parts();
            let is_one = |r: &str| {
                for_all || chosen.iter().any(|&p| doc.board.footprints[p as usize].reference() == r)
            };
            let (free, held) = doc.with_footprint(old, is_one);
            locked = held;
            if !free.is_empty() {
                new = free.iter().map(|&p| doc.board.footprints[p as usize].reference().to_owned()).collect();
                match self.exchange_parts(&free, id) {
                    Ok(done) => lost = done.0,
                    Err(why) => return self.tell(format!("{words}. {why}"), true),
                }
            }
        }
        if !new.is_empty() {
            words += &format!(". {} {} it now", few(&new), if new.len() == 1 { "has" } else { "have" });
        }
        if !locked.is_empty() {
            let keep = if locked.len() == 1 { "is locked and keeps" } else { "are locked and keep" };
            words += &format!(". {} {keep} the old one", few(&locked));
        }
        if !lost.is_empty() {
            words += &format!(". No pad for {} any more. Ctrl Z takes it back", few(&lost));
        }
        self.tell(words, !lost.is_empty() || !locked.is_empty());
    }
}
