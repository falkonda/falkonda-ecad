//! Which parts get their names printed on the board.
//!
//! Finished boards of professionals print the names of all parts of a kind or of none: where the small resistors
//! and capacitors stand too close for that, chips and plugs keep their names and all small parts go without.
//! A few names among many that are missing would only look like a mistake. The drawing for assembly has all names
//! in any case.

use crate::labels::{self, Label, body, how_bad, letters};
use ecad_board::{Board, Edit, EditError, Footprint, Layer, Text};
use ecad_geom::MM;
use ecad_sexpr::NodeId;
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::str::FromStr;

/// The project's text variable that says which names the whole board gets. Without it they are chosen here.
pub const VARIABLE: &str = "PRINTED_NAMES";

/// The field of a symbol or footprint that says whether its name is printed, whatever the others do.
pub const FIELD: &str = "Print name";

/// The most that a part covers whose name is left out first, in square millimetres: a 1206 with its pads.
const SMALL: f64 = 8.0;
/// If a larger share of the names of small parts has no good place on a side, all of them are left out there.
const CROWDED: f64 = 0.25;
/// Fewer small parts than this say nothing about what a person wants for the others.
pub const HABIT: usize = 5;

/// How much the name of a part is needed on the board itself.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Need {
    /// Holes, marks for the machine, logos and single pads: nobody looks for them by name.
    Nobody,
    /// Small resistors, capacitors and coils.
    Small,
    /// All other parts.
    Part,
    /// Where people plug in, press or measure, and what a person asked for.
    People,
}

impl Need {
    pub fn of(f: &Footprint) -> Need {
        match said(f) {
            Some(true) => return Need::People,
            Some(false) => return Need::Nobody,
            None => {}
        }
        let numbered = f.pads.iter().filter(|p| !p.number.is_empty()).count();
        let Some(like) = letters(f.reference()).filter(|_| numbered > 0) else { return Need::Nobody };
        match like {
            "J" | "P" | "CN" | "CON" | "SW" | "S" | "BT" | "BAT" | "JP" | "TP" | "TB" => Need::People,
            "H" | "MH" | "FID" => Need::Nobody,
            _ if numbered == 1 => Need::Nobody,
            "R" | "C" | "L" | "FB" | "RN" if area(f) <= SMALL => Need::Small,
            _ => Need::Part,
        }
    }

    pub(crate) fn weight(self) -> f64 {
        match self {
            Need::Nobody | Need::Small => 1.0,
            Need::Part => 1.5,
            Need::People => 2.0,
        }
    }
}

/// What a part covers, in square millimetres.
fn area(f: &Footprint) -> f64 {
    let (w, h) = body(f)[usize::from(f.side == Layer::B_CU)].size();
    w.max(0) as f64 * h.max(0) as f64 / f64::from(MM).powi(2)
}

/// What a person said about the name of a part.
pub fn said(f: &Footprint) -> Option<bool> {
    read(f.field(FIELD)?)
}

/// Whether the text of that field asks for the name or against it.
pub fn read(text: &str) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "always" | "yes" => Some(true),
        "never" | "no" => Some(false),
        _ => None,
    }
}

/// Which names a board gets.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Which {
    /// All, but those of small parts only on sides where nearly all of them have room.
    #[default]
    Auto,
    All,
    /// All but those of small parts.
    Larger,
    None,
}

impl Which {
    pub const ALL: [Which; 4] = [Which::Auto, Which::All, Which::Larger, Which::None];

    pub fn word(self) -> &'static str {
        match self {
            Which::Auto => "auto",
            Which::All => "all",
            Which::Larger => "larger",
            Which::None => "none",
        }
    }
}

impl FromStr for Which {
    type Err = String;

    fn from_str(text: &str) -> Result<Which, String> {
        let found = Which::ALL.into_iter().find(|w| w.word() == text);
        found.ok_or_else(|| format!("expected auto, all, larger or none, not \"{text}\""))
    }
}

/// Which names a person wants on a board.
pub fn wanted(board: &Board) -> Which {
    let settings = ecad_project::settings_beside(&board.path);
    settings.and_then(|s| s["text_variables"][VARIABLE].as_str()?.parse().ok()).unwrap_or_default()
}

/// Says that in the project next to a board.
pub fn want(page: &Path, which: Which) -> io::Result<()> {
    ecad_project::change_file(page, |json| {
        if !json["text_variables"].is_object() {
            json["text_variables"] = serde_json::json!({});
        }
        let Some(all) = json["text_variables"].as_object_mut() else { return };
        match which {
            Which::Auto => _ = all.remove(VARIABLE),
            _ => _ = all.insert(VARIABLE.into(), serde_json::json!(which.word())),
        }
    })
}

/// What became of the names, by footprint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub printed: usize,
    /// Left out, as there are too many small parts for all of their names or nobody wants them.
    pub left_out: Vec<NodeId>,
    /// These should have one, but nowhere near them is it free. Those that a person wants printed always are, and
    /// lie on something else then.
    pub no_room: Vec<NodeId>,
    /// Which share of the names of small parts has no good place on the front and on the back, if that was looked at.
    pub crowded: [f64; 2],
}

/// The texts of a part that show its name on the board, or would if they were not hidden.
fn names(f: &Footprint) -> impl Iterator<Item = &Text> {
    let is_print = |t: &Text| [Layer::F_SILK, Layer::B_SILK].contains(&t.layer);
    f.texts.iter().filter(move |t| match t.field.as_deref() {
        Some(field) => field == "Reference",
        None => is_print(t) && t.text == "${REFERENCE}",
    })
}

fn is_printed(t: &Text) -> bool {
    t.visible && [Layer::F_SILK, Layer::B_SILK].contains(&t.layer)
}

/// Whether the name of a part is on the board.
pub fn is_named(f: &Footprint) -> bool {
    names(f).any(is_printed)
}

/// A name in such a place, by `how_bad`, is left out.
const LOST: f64 = 1.0;

/// What has to be changed for that.
#[derive(Clone, Debug, Default)]
struct Plan {
    hide: Vec<NodeId>,
    show: Vec<(NodeId, Layer)>,
    labels: Vec<Label>,
    /// Names that are printed though something else is there.
    squeezed: Vec<NodeId>,
}

impl Plan {
    fn apply(&self, e: &mut Edit) -> Result<(), EditError> {
        self.hide.iter().try_for_each(|n| e.hide_text(*n))?;
        for &(node, layer) in &self.show {
            e.show_text(node)?;
            e.set_layer(node, layer)?;
        }
        labels::apply(&self.labels, e)
    }
}

/// Decides for these parts whether their names are printed, and gives those that are a good place. Names that are fine
/// where they are stay there, and so do other fields, as somebody put them there. `new` is for parts that nobody saw
/// yet: only these of them had a name that was not hidden, and their other fields find better places too. What a person
/// said about a part holds in any case.
pub fn print_names(e: &mut Edit, of: &HashSet<NodeId>, which: Which, new: Option<&HashSet<NodeId>>) -> Result<Told, EditError> {
    let may_show = |n: NodeId| new.is_none_or(|new| new.contains(&n));
    let board = &e.refresh().clone();
    let small = match which {
        Which::All => [true; 2],
        Which::Larger | Which::None => [false; 2],
        Which::Auto => [Layer::F_CU, Layer::B_CU].map(|side| habit(board, of, side)).map(|h| h.unwrap_or(true)),
    };
    let wanted = |f: &Footprint, small: [bool; 2]| match Need::of(f) {
        Need::Nobody => false,
        _ if said(f) == Some(true) => true,
        _ if which == Which::None => false,
        Need::Small => small[side(f)],
        _ => true,
    };
    let plan = |small: [bool; 2]| -> Result<(Plan, Board, HashSet<NodeId>), EditError> {
        let (mut plan, mut after) = (Plan::default(), board.clone());
        for f in board.footprints.iter().filter(|f| of.contains(&f.node) && !f.locked) {
            let is_wanted = wanted(f, small);
            if !is_wanted {
                plan.hide.extend(names(f).filter(|t| is_printed(t)).map(|t| t.node));
            } else if !is_named(f) && (may_show(f.node) || said(f) == Some(true)) {
                let own = names(f).find(|t| t.field.is_some());
                plan.show.extend(own.map(|t| (t.node, [Layer::F_SILK, Layer::B_SILK][side(f)])));
            }
        }
        after.edit("Names", |e| plan.apply(e))?;
        let shown: HashSet<NodeId> = after.footprints.iter().filter(|f| of.contains(&f.node) && !f.locked && is_named(f)).map(|f| f.node).collect();
        let mut homeless = labels::homeless(&after, &shown);
        if new.is_none() {
            let all: HashSet<NodeId> = after.footprints.iter().flat_map(names).map(|t| t.node).collect();
            homeless.retain(|n| all.contains(n));
        }
        plan.labels = labels::places_for(&after, &homeless, &[], true);
        // Who asks for a name sees it, and can drag it to where it is good.
        let asked = after.footprints.iter().filter(|f| said(f) == Some(true)).flat_map(names).map(|t| t.node);
        let asked: HashSet<NodeId> = asked.collect();
        for l in plan.labels.iter_mut().filter(|l| l.hide && asked.contains(&l.text)) {
            l.hide = false;
            plan.squeezed.push(l.text);
        }
        after.edit("Names", |e| labels::apply(&plan.labels, e))?;
        // Under a chip or beside others of its kind it helps nobody. What a person printed there stays.
        let may_go = |f: &Footprint| match new {
            Some(new) => new.contains(&f.node),
            None => plan.show.iter().any(|(n, _)| names(f).any(|t| t.node == *n)),
        };
        let lost = after.footprints.iter().zip(how_bad(&after)).filter(|(f, bad)| *bad >= LOST && shown.contains(&f.node) && said(f) != Some(true) && may_go(f));
        let lost: HashSet<NodeId> = lost.flat_map(|(f, _)| names(f)).filter(|t| t.field.is_some()).map(|t| t.node).collect();
        if !lost.is_empty() {
            plan.show.retain(|(n, _)| !lost.contains(n));
            plan.labels.retain(|l| !lost.contains(&l.text));
            plan.hide.extend(lost);
            after = board.clone();
            after.edit("Names", |e| plan.apply(e))?;
        }
        Ok((plan, after, shown))
    };
    let (mut best, mut after, mut tried) = plan(small)?;
    let mut told = Told::default();
    if which == Which::Auto {
        told.crowded = [0, 1].map(|on| if small[on] { crowd(&after, &tried, on) } else { 0.0 });
        // Both sides alike, unless one of them has clearly more room.
        let most = if told.crowded.iter().any(|c| *c > CROWDED) { CROWDED / 2.0 } else { CROWDED };
        let fits = [0, 1].map(|on| small[on] && told.crowded[on] <= most);
        if fits != small {
            (best, after, tried) = plan(fits)?;
        }
    }
    for f in after.footprints.iter().filter(|f| of.contains(&f.node) && Need::of(f) != Need::Nobody) {
        match is_named(f) {
            true => {
                told.printed += 1;
                if names(f).any(|t| best.squeezed.contains(&t.node)) {
                    told.no_room.push(f.node);
                }
            }
            false if tried.contains(&f.node) => told.no_room.push(f.node),
            false => told.left_out.push(f.node),
        }
    }
    best.apply(e)?;
    Ok(told)
}

/// Prints the names that somebody asked for and hides those that nobody wants, where the board does not follow yet:
/// after an update from the schematic, which says so too.
pub fn obey(e: &mut Edit) -> Result<(), EditError> {
    let differs = |f: &&Footprint| said(f).is_some_and(|on| on != is_named(f));
    let of: HashSet<NodeId> = e.refresh().footprints.iter().filter(differs).map(|f| f.node).collect();
    if of.is_empty() {
        return Ok(());
    }
    print_names(e, &of, Which::Auto, None).map(|_| ())
}

fn side(f: &Footprint) -> usize {
    usize::from(f.side == Layer::B_CU)
}

/// Whether a person who made the rest of a board printed the names of small parts on this side. Nothing if there are
/// too few to tell.
fn habit(board: &Board, but: &HashSet<NodeId>, on: Layer) -> Option<bool> {
    let own = board.footprints.iter().filter(|f| !but.contains(&f.node) && f.side == on && said(f).is_none() && Need::of(f) == Need::Small);
    let (mut all, mut named) = (0, 0);
    own.for_each(|f| (all, named) = (all + 1, named + usize::from(is_named(f))));
    (all >= HABIT).then_some(2 * named > all)
}

/// Which share of these names of small parts on a side found no good place.
fn crowd(after: &Board, tried: &HashSet<NodeId>, on: usize) -> f64 {
    let all = after.footprints.iter().zip(how_bad(after));
    let own = all.filter(|(f, _)| tried.contains(&f.node) && side(f) == on && said(f).is_none() && Need::of(f) == Need::Small);
    let bad: Vec<f64> = own.map(|(f, bad)| if is_named(f) { bad.min(1.0) } else { 1.0 }).collect();
    if bad.is_empty() { 0.0 } else { bad.iter().sum::<f64>() / bad.len() as f64 }
}
