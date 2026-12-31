//! Finds places for the words: those at pins in one line beside the part, each at its own pin.

use super::{Sign, is_for_people};
use crate::labels::{self, GAP, LINES, ON_VIA, body, gap, names_of};
use crate::loose::{Label, ON_PRINT, Piece, PinRooms, Place, Taken, around, from_pin, half_of, is_seen, overlap, pad_room, side_of, smaller};
use crate::state::middle;
use ecad_board::{Board, Edit, EditError, Footprint, Layer, NetId, Text};
use ecad_edit::values::quoted;
use ecad_geom::{Angle, MM, Nm, Pt, Rect, format_mm, pt};
use ecad_roles::{Kind, Roles};
use ecad_sexpr::NodeId;
use std::collections::HashSet;

/// How large the letters are at first, and the signs for plus and minus, which matter most.
const SIZE: Nm = 1_000_000;
const SIGN: Nm = 1_500_000;
const SMALL_SIGN: f64 = 0.75;

/// How far from the pins a line of words is looked for, and in what steps.
const FAR: Nm = 14 * MM;
const STEP: Nm = 125_000;
/// Between two words in a line.
const WORD: Nm = 350_000;
/// How far from its part a word for the whole may be.
const REACH: Nm = 3 * MM;
/// So near to a new word names go elsewhere too if one that it lies on finds no place.
const MAKE_WAY: Nm = 3 * MM;

// What it costs, compared with a millimetre away from the part.
/// Over the part, where the words are hidden once it is there.
const OVER: f64 = 0.2;
const AWAY: f64 = 1.5;
/// Hidden by its own part, for each word.
const COVERED: f64 = 10.0;
/// On the name of a part that can find another place.
const ON_NAME: f64 = 2.0;
const UPRIGHT: f64 = 1.0;
const SMALLER: f64 = 0.6;
/// Where people take it for the pin or the part beside it.
const WRONG: f64 = 40.0;
/// So few pins at a plug each need their word.
const FEW: usize = 6;
/// Farther from its pin, nobody knows what a plus or minus is for.
const SIGN_FAR: f64 = 4.0;
/// A plus or minus that seems to belong to a capacitor.
const MARK: f64 = 6.0;
/// A word for the whole part is so many times nearer to its own part than to others that people use.
const CLEARLY: f64 = 2.0;
/// Nearer to a part that nobody would take it for, which still looks careless.
const CARELESS: f64 = 2.0;
/// From here on it is read for the part that is nearer, whatever that is.
const ASTRAY: f64 = 1.2;
/// What a square millimetre of vias costs: first they are kept off, then a word with a hole in it is better than none.
const ON_VIAS: [f64; 3] = [ON_VIA, 1.0, 0.0];

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Printed {
    pub texts: Vec<NodeId>,
    /// Parts at whose pins there is no room for words that say which is plus.
    pub no_room: Vec<NodeId>,
    /// Parts that cover the words at their pins once they are there.
    pub covered: Vec<NodeId>,
    /// How many parts have no word at all, as none found a place. Those that hide theirs count too. A plus or a minus that is missing counts twice,
    /// as something breaks without it. A row of 40 pins counts once, as nobody misses each of its words.
    pub lost: usize,
}

/// A word that is on the board already, but has no place yet.
struct Word {
    piece: Piece,
    part: NodeId,
    pad: Option<NodeId>,
}

impl Word {
    fn is_sign(&self) -> bool {
        self.piece.text.as_ref().is_some_and(|t| crate::loose::is_sign(&t.text))
    }

    /// The size that it may shrink to. Plus and minus stay larger, as they matter most.
    fn small(&self, board: &Board) -> Option<(Pt, Nm)> {
        let t = self.piece.text.as_ref()?;
        smaller(board, t, if crate::loose::is_sign(&t.text) { SMALL_SIGN } else { 0.0 })
    }
}

/// What is around, and where names of parts are that would have to go.
struct Around {
    taken: Taken,
    names: [Vec<(NodeId, Rect)>; 2],
    /// Pins that people connect or measure at, with their nets, on the front and on the back.
    pads: [Vec<(NodeId, NetId, Vec<Rect>)>; 2],
    /// Those of all others, which plus and minus can seem to belong to.
    small: [Vec<(NetId, Vec<Rect>)>; 2],
    bodies: [Vec<(NodeId, Rect)>; 2],
    others: [Vec<Rect>; 2],
    /// What lies on the print once it is there, each with its part.
    covers: [Vec<(NodeId, Rect)>; 2],
}

impl Around {
    fn on_names(&self, room: &Rect, side: usize) -> f64 {
        self.names[side].iter().map(|n| overlap(room, &n.1)).filter(|a| *a > 0.0).map(|a| ON_NAME * (a + 0.5)).sum()
    }

    /// Whether another pin is as near as its own.
    fn is_mistaken(&self, room: &Rect, side: usize, pad: NodeId) -> bool {
        let Some((own, net)) = self.own(room, side, pad) else { return false };
        self.pads[side].iter().any(|p| p.0 != pad && p.1 != net && from_pin(room, &p.2) < own + 0.1)
    }

    /// How far its pin is, and the net there.
    fn own(&self, room: &Rect, side: usize, pad: NodeId) -> Option<(f64, NetId)> {
        self.pads[side].iter().find(|p| p.0 == pad).map(|p| (from_pin(room, &p.2), p.1))
    }

    /// Whether a plus or minus seems to be a mark at a capacitor or the like.
    fn is_mark(&self, room: &Rect, side: usize, w: &Word) -> bool {
        let Some((own, net)) = w.pad.filter(|_| w.is_sign()).and_then(|p| self.own(room, side, p)) else { return false };
        self.small[side].iter().any(|p| p.0 != net && from_pin(room, &p.1) < own + 0.1)
    }

    /// Whether a plus or minus says nothing at its pin: far from it, or on another part, which covers it.
    fn is_lost(&self, room: &Rect, w: &Word) -> bool {
        let side = w.piece.side;
        let Some((own, _)) = w.pad.filter(|_| w.is_sign()).and_then(|p| self.own(room, side, p)) else { return false };
        let pin = self.pads[side].iter().find(|p| Some(p.0) == w.pad).map_or(Pt::default(), |p| middle(&p.2[0]));
        // A part that lies under a module has its words there too.
        let is_under = |b: &(NodeId, Rect)| b.0 != w.part && b.1.contains(middle(room)) && !b.1.contains(pin);
        own > SIGN_FAR || self.covers[side].iter().any(is_under)
    }

    /// Whether people could take it for that of another part. Between two buttons a word has to be far nearer to
    /// its own, as they press the one that they take it for. A module on pins that lies over the part is near everywhere.
    fn is_strayed(&self, room: &Rect, side: usize, part: NodeId) -> bool {
        let all = &self.bodies[side];
        let own = all.iter().find(|b| b.0 == part).map_or(Rect::EMPTY, |b| b.1);
        let others = all.iter().filter(|b| b.0 != part && !labels::lies_in(&own, &b.1));
        let least = others.map(|b| gap(room, &b.1)).fold(f64::INFINITY, f64::min);
        let far = gap(room, &own);
        least < CLEARLY * far + 0.5 || far > ASTRAY && self.is_careless(room, side, &own)
    }

    /// Whether any other part is nearer.
    fn is_careless(&self, room: &Rect, side: usize, own: &Rect) -> bool {
        let far = gap(room, own);
        self.others[side].iter().any(|b| b != own && !labels::lies_in(own, b) && gap(room, b) < far)
    }
}

/// Looks for a place off the vias first, and then for any.
fn off_vias<T>(around: &mut Around, find: impl Fn(&Around) -> Option<T>) -> Option<T> {
    let found = ON_VIAS.into_iter().find_map(|cost| {
        around.taken.on_via = cost;
        find(around)
    });
    around.taken.on_via = ON_VIA;
    found
}

fn side_at(f: &Footprint) -> usize {
    usize::from(f.side == Layer::B_CU)
}

fn write(e: &mut Edit, f: &Footprint, word: &str) -> Result<NodeId, EditError> {
    let is_back = f.side == Layer::B_CU;
    let size = if word == "+" || word == "-" { SIGN } else { SIZE };
    e.add(&format!(
        "(gr_text {} (at {} {}) (layer \"{}\") (effects (font (size {} {}) (thickness {})){}))",
        quoted(word), format_mm(f.transform.translate.x), format_mm(f.transform.translate.y),
        if is_back { "B.SilkS" } else { "F.SilkS" },
        format_mm(size), format_mm(size), format_mm((f64::from(size) * LINES) as Nm),
        if is_back { " (justify mirror)" } else { "" },
    ))
}

/// Where a line of words goes.
struct Line {
    cost: f64,
    places: Vec<Place>,
}

fn find_line(board: &Board, around: &Around, f: &Footprint, words: &[&Word]) -> Option<Line> {
    let side = side_at(f);
    let rooms: Vec<Rect> = words.iter().map(|w| pad_room(f, w.pad.unwrap_or(f.node), side)).collect();
    let all = rooms.iter().copied().fold(Rect::EMPTY, Rect::union);
    let (first, last) = (middle(rooms.first()?), middle(rooms.last()?));
    let is_level = (last.x - first.x).abs() >= (last.y - first.y).abs();
    // Along the pins and away from them.
    let pick = |p: Pt| if is_level { (p.x, p.y) } else { (p.y, p.x) };
    let make = |along: Nm, away: Nm| if is_level { pt(along, away) } else { pt(away, along) };
    if rooms.iter().any(|r| (pick(middle(r)).1 - pick(first).1).abs() > MM / 2) {
        return None;
    }
    let outline = body(f)[side].union(all);
    let small: Vec<Option<(Pt, Nm)>> = words.iter().map(|w| w.small(board)).collect();
    let mut best: Option<Line> = None;
    for (is_small, is_upright) in [(false, false), (false, true), (true, false), (true, true)] {
        // A minus that stands upright reads as a one.
        let is_odd = is_upright && words.iter().any(|w| w.is_sign());
        if is_odd || is_small && small.iter().all(Option::is_none) {
            continue;
        }
        let halves: Vec<Pt> = words.iter().zip(&small).map(|(w, s)| {
            let high = w.piece.text.as_ref().map_or(SIZE, |t| t.size.y);
            let times = s.filter(|_| is_small).map_or(1.0, |s| f64::from(s.0.y) / f64::from(high));
            half_of(&w.piece.room, is_upright, times)
        }).collect();
        // All in one line, also a minus, which is low.
        let high = halves.iter().map(|h| pick(*h).1).max().unwrap_or(0);
        // Two words that touch read as one.
        let ends = |i: usize| (pick(middle(&rooms[i])).0 - pick(halves[i]).0, pick(middle(&rooms[i])).0 + pick(halves[i]).0);
        if (0..words.len()).any(|i| (0..i).any(|j| ends(i).0 < ends(j).1 + WORD && ends(j).0 < ends(i).1 + WORD)) {
            continue;
        }
        for (up, step) in [false, true].into_iter().flat_map(|up| (0..=FAR / STEP).map(move |s| (up, s))) {
            let off = GAP + step * STEP;
            let (edge, end) = if up { (pick(all.min).1 - off, pick(outline.min).1) } else { (pick(all.max).1 + off, pick(outline.max).1) };
            let beyond = f64::from(if up { end - edge } else { edge - end }.max(0)) / f64::from(MM);
            let mut cost = OVER * f64::from(off) / f64::from(MM) + AWAY * beyond
                + if is_upright { UPRIGHT } else { 0.0 } + if is_small { SMALLER } else { 0.0 };
            let mut places = Vec::new();
            for (i, w) in words.iter().enumerate() {
                let half = halves[i];
                let at = make(pick(middle(&rooms[i])).0, if up { edge - high } else { edge + high });
                let room = Rect { min: at - half, max: at + half };
                cost += around.taken.cost(&room, side) + around.on_names(&apart(room, is_upright), side)
                    + if w.pad.is_some_and(|p| around.is_mistaken(&room, side, p)) { WRONG } else { 0.0 }
                    + if body(f)[side].contains(at) { COVERED } else { 0.0 }
                    + if around.is_mark(&room, side, w) { MARK } else { 0.0 };
                if around.is_lost(&room, w) {
                    cost = f64::INFINITY;
                }
                if best.as_ref().is_some_and(|b| cost >= b.cost) {
                    break;
                }
                places.push(Place { at, turn: Angle(if is_upright { 90.0 } else { 0.0 }), small: small[i].filter(|_| is_small) });
            }
            if places.len() == words.len() {
                best = Some(Line { cost, places });
            }
        }
    }
    best
}

/// With the room that keeps it apart from other words in its line.
fn apart(room: Rect, is_upright: bool) -> Rect {
    let by = if is_upright { pt(0, WORD) } else { pt(WORD, 0) };
    Rect { min: room.min - by, max: room.max + by }
}

/// The room that a word has at a place.
fn room_at(w: &Word, p: &Place) -> Rect {
    let high = w.piece.text.as_ref().map_or(SIZE, |t| t.size.y);
    let times = p.small.map_or(1.0, |s| f64::from(s.0.y) / f64::from(high));
    let half = half_of(&w.piece.room, p.turn.0 != 0.0, times);
    Rect { min: p.at - half, max: p.at + half }
}

/// What is printed at the pins of a part already: where that is, and which of it is plus or minus.
struct AtPins {
    room: Rect,
    signs: Vec<(bool, Rect)>,
}

impl AtPins {
    /// Whether a word for the whole part misleads beside these. A "5V" nearer to the minus reads as -5V. And what plus and
    /// minus say already is worth no word that seems to belong to another part.
    fn is_misleading(&self, around: &Around, room: &Rect, side: usize, own: &Rect, word: &str) -> bool {
        let far = |is_plus: bool| self.signs.iter().filter(|s| s.0 == is_plus).map(|s| gap(room, &s.1)).fold(f64::INFINITY, f64::min);
        !self.signs.is_empty()
            && (word.starts_with(|c: char| c.is_ascii_digit()) && far(false) < far(true) || around.is_careless(room, side, own))
    }
}

/// A place beside a part for a word that speaks of all of it. `pins` is what is printed at its pins.
fn find_title(board: &Board, around: &Around, f: &Footprint, w: &Word, pins: &AtPins) -> Option<Place> {
    let side = side_at(f);
    let outline = body(f)[side].union(pins.room);
    let word = w.piece.text.as_ref().map_or("", |t| t.text.as_str());
    let center = middle(&outline);
    let small = w.small(board);
    let mut best: Option<(f64, Place)> = None;
    for (is_small, is_upright) in [(false, false), (false, true), (true, false), (true, true)] {
        let extra = if is_upright { UPRIGHT } else { 0.0 } + if is_small { SMALLER } else { 0.0 };
        let turn = Angle(if is_upright { 90.0 } else { 0.0 });
        let place = |at: Pt| Place { at, turn, small: small.filter(|_| is_small) };
        if is_small && small.is_none() {
            continue;
        }
        let half = middle(&Rect { min: pt(0, 0), max: { let r = room_at(w, &place(pt(0, 0))); r.max - r.min } });
        let slides = |least: Nm, most: Nm, middle: Nm| {
            let steps = (most - least).max(0) / 2 / STEP;
            (-steps..=steps).map(move |s| (middle + s * STEP, f64::from(s.abs()) * 0.05))
        };
        for step in 0..=REACH / STEP {
            let off = GAP + step * STEP;
            let across = slides(outline.min.x, outline.max.x, center.x).flat_map(|(x, more)| {
                [(pt(x, outline.min.y - off - half.y), more), (pt(x, outline.max.y + off + half.y), more)]
            });
            let along = slides(outline.min.y, outline.max.y, center.y).flat_map(|(y, more)| {
                [(pt(outline.min.x - off - half.x, y), more + 0.1), (pt(outline.max.x + off + half.x, y), more + 0.1)]
            });
            for (at, more) in across.chain(along) {
                let mut cost = extra + more + AWAY * f64::from(off) / f64::from(MM);
                if best.as_ref().is_some_and(|b| cost >= b.0) {
                    continue;
                }
                let room = Rect { min: at - half, max: at + half };
                cost += around.taken.cost(&room, side) + around.on_names(&apart(room, is_upright), side)
                    + if around.is_strayed(&room, side, f.node) || pins.is_misleading(around, &room, side, &body(f)[side], word) { WRONG } else { 0.0 }
                    + if around.is_careless(&room, side, &body(f)[side]) { CARELESS } else { 0.0 };
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, place(at)));
                }
            }
        }
    }
    best.map(|b| b.1)
}

fn put(e: &mut Edit, around: &mut Around, w: &Word, place: Place) -> Result<(), EditError> {
    let center = middle(&w.piece.room);
    w.piece.put(e, &mut around.taken, center, w.piece.side, place)
}

/// Prints words on the board, off everything that is there. Names of parts that are in the way go
/// elsewhere, but not those of locked parts.
pub fn print(e: &mut Edit, roles: &Roles, signs: &[Sign]) -> Result<Printed, EditError> {
    let mut out = Printed::default();
    if signs.is_empty() {
        return Ok(out);
    }
    let old = e.refresh().clone();
    let part = |n: NodeId| old.footprints.iter().find(|f| f.node == n);
    let mut new: Vec<(usize, NodeId, Option<NodeId>)> = Vec::new();
    for (i, s) in signs.iter().enumerate() {
        let Some(f) = part(s.part) else { continue };
        for (pad, word) in &s.pins {
            new.push((i, write(e, f, word)?, Some(*pad)));
        }
        if let Some(title) = &s.title {
            new.push((i, write(e, f, title)?, None));
        }
    }
    let texts: Vec<Text> = e.refresh().texts.clone();
    let mut words: Vec<Vec<Word>> = signs.iter().map(|_| Vec::new()).collect();
    for (i, node, pad) in &new {
        let Some(t) = texts.iter().find(|t| t.node == *node) else { continue };
        let piece = Piece { nodes: vec![*node], side: side_of(t.layer).unwrap_or(0), room: self::around(t), text: Some(t.clone()) };
        words[*i].push(Word { piece, part: signs[*i].part, pad: *pad });
    }

    let free: HashSet<NodeId> = old.footprints.iter().filter(|f| !f.locked).map(|f| f.node).collect();
    let mut around = Around { taken: Taken::new(&old, &HashSet::new(), &free).rather_off_vias(&old), names: Default::default(), pads: Default::default(), small: Default::default(), bodies: Default::default(), others: Default::default(), covers: Default::default() };
    for (f, role) in old.footprints.iter().zip(&roles.parts) {
        for t in names_of(f).filter(|_| free.contains(&f.node)) {
            around.names[side_of(t.layer).unwrap_or(0)].push((f.node, self::around(t)));
        }
        for (covers, body) in around.covers.iter_mut().zip(body(f)) {
            covers.extend(Some((f.node, body)).filter(|b| !b.1.is_empty()));
        }
        for (others, body) in around.others.iter_mut().zip(body(f)) {
            others.extend(Some(body).filter(|b| !b.is_empty()));
        }
        let on = &[0, 1].map(|side| PinRooms::new(f, side));
        let pads = |side: usize| f.pads.iter().enumerate().filter(move |(_, p)| is_seen(p, side)).map(move |(i, p)| (p.node, p.net, on[side].of(i))).filter(|p| !p.2[0].is_empty());
        if !is_for_people(f, role.kind) && role.kind != Kind::Led {
            for side in 0..2 {
                around.small[side].extend(pads(side).map(|p| (p.1, p.2)));
            }
        } else {
            for side in 0..2 {
                around.pads[side].extend(pads(side));
            }
        }
        if role.kind == Kind::Led || is_for_people(f, role.kind) && role.kind != Kind::Jumper {
            for side in 0..2 {
                around.bodies[side].push((f.node, body(f)[side]));
            }
        }
    }
    // Several pads of one net at one part are one pin for people.
    let mut placed: HashSet<NodeId> = HashSet::new();
    let mut lines: Vec<(usize, Rect)> = Vec::new();
    let is_free = |around: &Around, w: &Word, p: &Place| {
        let room = room_at(w, p);
        let is_wrong = w.pad.map_or_else(|| around.is_strayed(&room, w.piece.side, w.part), |pad| around.is_mistaken(&room, w.piece.side, pad));
        !is_wrong && !around.is_lost(&room, w) && around.taken.is_clear(&room, w.piece.side)
    };

    let mut order: Vec<usize> = (0..signs.len()).collect();
    order.sort_by_key(|&i| (!signs[i].is_polar, signs[i].pins.is_empty(), signs[i].pins.len()));
    for &i in &order {
        let Some(f) = part(signs[i].part) else { continue };
        let side = side_at(f);
        for row in rows(f, &words[i]) {
            let row: Vec<&Word> = row.into_iter().map(|w| &words[i][w]).collect();
            let line = off_vias(&mut around, |around| find_line(&old, around, f, &row).filter(|l| row.iter().zip(&l.places).all(|(w, p)| is_free(around, w, p))));
            if let Some(line) = line {
                // Nothing goes between the words of a line.
                let whole = row.iter().zip(&line.places).map(|(w, p)| apart(room_at(w, p), p.turn.0 != 0.0)).fold(Rect::EMPTY, Rect::union);
                lines.push((side, whole));
                for (w, p) in row.iter().zip(line.places) {
                    put(e, &mut around, w, p)?;
                    placed.insert(w.piece.nodes[0]);
                }
                continue;
            }
            // One by one where there is no room for a line.
            let mut found = Vec::new();
            for w in &row {
                let is_beside = |p: &Place| !row.iter().any(|o| o.pad != w.pad && spans(f, w, o, &room_at(w, p), side));
                let place = off_vias(&mut around, |around| alone(&old, around, f, w, side).filter(|p| is_free(around, w, p) && is_beside(p)));
                let Some(place) = place else { continue };
                // Two words with nothing between them read as one.
                let room = room_at(w, &place).grown(WORD);
                around.taken.things[side].push((room, ON_PRINT));
                found.push((*w, place));
            }
            // Only one of plus and minus is better than none, as the other one follows.
            if !signs[i].is_polar && found.len() < row.len() {
                let all = around.taken.things[side].len();
                around.taken.things[side].truncate(all - found.len());
                continue;
            }
            for (w, place) in found {
                w.piece.put(e, &mut around.taken, middle(&w.piece.room), side, place)?;
                placed.insert(w.piece.nodes[0]);
            }
        }
        if signs[i].is_polar && !words[i].iter().any(|w| w.pad.is_some() && placed.contains(&w.piece.nodes[0])) {
            out.no_room.push(signs[i].part);
        }
    }
    // Words that only help come last. Names of parts make way for these if they find another place.
    let mut extras: Vec<NodeId> = Vec::new();
    order.sort_by_key(|&i| signs[i].pins.is_empty() && part(signs[i].part).is_some_and(|f| f.pads.len() <= 2));
    for i in order {
        let Some(f) = part(signs[i].part) else { continue };
        let Some(w) = words[i].iter().find(|w| w.pad.is_none()) else { continue };
        let is_extra = signs[i].pins.is_empty() && f.pads.len() <= 2;
        let now = e.refresh();
        let own = now.texts.iter().filter(|t| placed.contains(&t.node) && words[i].iter().any(|w| w.piece.nodes[0] == t.node));
        let mut pins = AtPins { room: Rect::EMPTY, signs: Vec::new() };
        for t in own {
            let room = self::around(t);
            pins.room = pins.room.union(room);
            pins.signs.extend(crate::loose::is_sign(&t.text).then_some((t.text == "+", room)));
        }
        let word = w.piece.text.as_ref().map_or("", |t| t.text.as_str());
        let is_good = |around: &Around, p: &Place| is_free(around, w, p) && !pins.is_misleading(around, &room_at(w, p), w.piece.side, &body(f)[w.piece.side], word);
        let Some(place) = off_vias(&mut around, |around| find_title(&old, around, f, w, &pins).filter(|p| is_good(around, p))) else { continue };
        if is_extra && around.on_names(&apart(room_at(w, &place), place.turn.0 != 0.0), w.piece.side) > 0.0 {
            extras.push(w.piece.nodes[0]);
        }
        put(e, &mut around, w, place)?;
        placed.insert(w.piece.nodes[0]);
    }

    let lost: Vec<NodeId> = new.iter().map(|n| n.1).filter(|n| !placed.contains(n)).collect();
    if !lost.is_empty() {
        e.delete(&lost)?;
    }
    // Names under the new words find another place.
    let free_names = |side: usize| around.names[side].iter();
    loop {
        let now = e.refresh();
        let words = now.texts.iter().filter(|t| placed.contains(&t.node));
        // A name right above a minus makes it part of the name.
        let room_of = |t: &Text| match crate::loose::is_sign(&t.text) {
            true => self::around(t).grown(WORD),
            false => apart(self::around(t), t.angle.0.rem_euclid(180.0) == 90.0),
        };
        let words: Vec<(NodeId, usize, Rect)> = words.map(|t| (t.node, side_of(t.layer).unwrap_or(0), room_of(t))).collect();
        let mut rooms = lines.clone();
        rooms.extend(words.iter().map(|w| (w.1, w.2)));
        let near = |by: Nm| -> HashSet<NodeId> {
            let is_hit = |side: usize, r: &Rect| rooms.iter().any(|(s, room)| *s == side && overlap(&room.grown(by), r) > 0.0);
            (0..2).flat_map(|side| free_names(side).filter(move |n| is_hit(side, &n.1)).map(|n| n.0)).collect()
        };
        let mut moved = labels::labels_beside(now, &near(0), &rooms, false);
        if moved.iter().any(|l| l.hide) {
            // Those around them make way too.
            moved = labels::labels_beside(now, &near(MAKE_WAY), &rooms, false);
        }
        // The name of a part says more than a word that only helps.
        let hidden: Vec<Pt> = moved.iter().filter(|l| l.hide).map(|l| l.from).collect();
        let far = |n: &NodeId| {
            let room = words.iter().find(|w| w.0 == *n).map_or(Rect::EMPTY, |w| w.2);
            hidden.iter().map(|p| gap(&room, &Rect::of([*p]))).fold(f64::INFINITY, f64::min)
        };
        let nearest = extras.iter().copied().map(|n| (far(&n), n)).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, extra)) = nearest.filter(|_| !hidden.is_empty()) else {
            if !hidden.is_empty() {
                moved = labels::labels_beside(now, &near(MAKE_WAY), &rooms, true);
            }
            labels::apply(&moved, e)?;
            break;
        };
        extras.retain(|n| *n != extra);
        placed.remove(&extra);
        e.delete(&[extra])?;
    }
    let last = e.refresh();
    let is_hidden = |s: &Sign, text: &NodeId| {
        let at = last.texts.iter().find(|t| t.node == *text).map(|t| (side_of(t.layer).unwrap_or(0), middle(&self::around(t))));
        at.is_some_and(|(side, at)| part(s.part).is_some_and(|f| body(f)[side].contains(at)))
    };
    for (i, s) in signs.iter().enumerate() {
        if new.iter().any(|(n, text, pad)| *n == i && pad.is_some() && placed.contains(text) && is_hidden(s, text)) {
            out.covered.push(s.part);
        }
    }
    out.texts = new.iter().map(|n| n.1).filter(|n| placed.contains(n)).collect();
    let is_there = |i: usize, is_pin: bool| new.iter().any(|(n, text, pad)| *n == i && pad.is_some() == is_pin && placed.contains(text));
    let signs_lost = |i: usize| 2 * new.iter().filter(|(n, text, pad)| *n == i && pad.is_some() && !placed.contains(text)).count();
    out.lost = (0..signs.len()).map(|i| match signs[i].is_polar {
        true => signs_lost(i),
        // Where a cable has few wires, which one is ground matters as well.
        false if (3..=FEW).contains(&signs[i].pins.len()) && !is_there(i, true) => 1,
        false => usize::from(!is_there(i, true) && !is_there(i, false)),
    }).sum();
    // What its own part hides is read once, and not when something is plugged in again.
    out.lost += out.covered.len();
    Ok(out)
}

/// The words at pins, by the lines that these stand in. Those of a double row come apart.
fn rows(f: &Footprint, words: &[Word]) -> Vec<Vec<usize>> {
    let at = |i: usize| f.pads.iter().find(|p| Some(p.node) == words[i].pad).map_or(pt(0, 0), |p| f.transform.invert(p.position));
    let pins: Vec<usize> = (0..words.len()).filter(|&i| words[i].pad.is_some()).collect();
    let all = Rect::of(pins.iter().map(|&i| at(i)));
    let (w, h) = all.size();
    let away = |i: usize| if w >= h { at(i).y } else { at(i).x };
    let along = |i: usize| if w >= h { at(i).x } else { at(i).y };
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in pins {
        match out.iter_mut().find(|r| (away(r[0]) - away(i)).abs() < MM / 2) {
            Some(row) => row.push(i),
            None => out.push(vec![i]),
        }
    }
    out.iter_mut().for_each(|r| r.sort_by_key(|&i| along(i)));
    out
}

/// Whether a word beside a row of pins reaches past another pin of it than its own.
fn spans(f: &Footprint, w: &Word, other: &Word, room: &Rect, side: usize) -> bool {
    let at = |w: &Word| middle(&pad_room(f, w.pad.unwrap_or(f.node), side));
    let (own, other) = (at(w), at(other));
    if (own.x - other.x).abs() > (own.y - other.y).abs() {
        (room.min.x..=room.max.x).contains(&other.x)
    } else {
        (room.min.y..=room.max.y).contains(&other.y)
    }
}

/// The best place for one word at its pin.
fn alone(board: &Board, around: &Around, f: &Footprint, w: &Word, side: usize) -> Option<Place> {
    let pin = pad_room(f, w.pad?, side);
    let (outline, at) = (body(f)[side], middle(&pin));
    let half = half_of(&w.piece.room, false, 1.0);
    // Straight out of the part, on each side.
    let wanted = [
        pt(at.x, outline.min.y - GAP - half.y), pt(at.x, outline.max.y + GAP + half.y),
        pt(outline.min.x - GAP - half.x, at.y), pt(outline.max.x + GAP + half.x, at.y),
    ];
    let label = |to: Pt| Label {
        piece: Piece { nodes: w.piece.nodes.clone(), text: w.piece.text.clone(), ..w.piece },
        part: w.part, pad: w.pad, away: from_pin(&Rect::of([to]), &[pin]), was_wrong: false,
    };
    let found = wanted.into_iter().map(|to| {
        let l = label(to);
        (l.away * 0.3, l.best(board, &around.taken, side, to, Angle(0.0)))
    });
    found.map(|(far, (cost, place))| (far + cost, place)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
}

