//! Print that belongs to the board and not to a footprint: "5V" beside the pin of a connector, "RESET"
//! at a button, a title, a logo. What stands beside a part goes along with it, off the pads and lines at
//! the new place. The rest stays where it is, unless a part came to lie there. Texts in copper do the same,
//! but all of them before there are tracks, as they would join pads and tracks of different nets.

use crate::art::{Free, Print};
use crate::labels::{GAP, LINES, ON_VIA, SMALL, body, gap, letters, vias};
use crate::problem::{BACK, FRONT, shifted};
use crate::proposal::PartMove;
use crate::state::middle;
use ecad_board::{Board, Edit, EditError, Footprint, Layer, NetId, Text};
use ecad_edit::{is_group, Members};
use ecad_geom::{Angle, MM, Nm, Pt, Rect, pt};
use ecad_poly::PolySet;
use ecad_sexpr::{Doc, Kind, NodeId};
use ecad_shape::closed::board_area;
use ecad_shape::item::{self, drawing, pad_copper};
use std::collections::{HashMap, HashSet};

const MAX_ERROR: Nm = 10_000;
const SILK: [Layer; 2] = [Layer::F_SILK, Layer::B_SILK];
const COPPER: [Layer; 2] = [Layer::F_CU, Layer::B_CU];

// How far a print may be from the part that it speaks of, in millimetres.
/// From one that people touch, plug in or look at, as these are what labels are for.
const FROM_HANDS: f64 = 4.0;
/// From one with a pin on a net of that name.
const FROM_NET: f64 = 3.0;
const FROM_OTHERS: f64 = 1.0;
/// How much nearer to its pin than to the next one a label must be to mean this one.
const CLEAR: f64 = 0.1;
/// Graphics larger than this are logos, and not marks at a part.
const MARK: i64 = 5 * MM as i64;

/// How far from its place a label looks for a free one, and in what steps.
const FAR: Nm = 6 * MM;
const STEP: Nm = 250_000;
/// Texts in copper keep off pads by so much more than print does.
const APART: Nm = 150_000;
/// The same for titles and logos, which look on the whole board.
const WIDE_STEP: Nm = 500_000;

/// Drawings with less between them, in millimetres, are one logo.
const WHOLE: f64 = 1.5;

// What a square millimetre of overlap costs, compared with a millimetre away from the best place.
pub(crate) const ON_PRINT: f64 = 30.0;
const ON_BODY: f64 = 6.0;
const OFF_BOARD: f64 = 60.0;
const TOUCH: f64 = 2.0;
/// Nearer to another pin than to its own, which can make a person connect it the wrong way round.
const WRONG_PIN: f64 = 40.0;
/// Plus and minus nearer to a capacitor or the like, which seem to be its marks.
const OTHER_PIN: f64 = 6.0;
const TURNED: f64 = 0.5;
const SMALLER: f64 = 1.0;

/// Something printed, as large as it moves: a text, or drawings that touch or are in one group.
pub(crate) struct Piece {
    pub nodes: Vec<NodeId>,
    pub side: usize,
    pub room: Rect,
    /// If it is one text and nothing else.
    pub text: Option<Text>,
}

impl Piece {
    fn is_copper(&self) -> bool {
        self.text.as_ref().is_some_and(|t| COPPER.contains(&t.layer))
    }
}

/// A label and the part, and maybe the pin, that it speaks of.
pub(crate) struct Label {
    pub piece: Piece,
    pub part: NodeId,
    pub pad: Option<NodeId>,
    /// How far the pin is from it.
    pub away: f64,
    /// People could take it for another pin before anything moved.
    pub was_wrong: bool,
}

/// What is printed on the board itself, as it was before parts moved.
pub(crate) struct Loose {
    labels: Vec<Label>,
    /// What speaks of no part.
    others: Vec<Piece>,
}

fn is_locked(doc: &Doc, n: NodeId) -> bool {
    doc.args(n).any(|a| match doc.head(a) {
        Some("locked") => doc.arg(a, 0).is_none_or(|v| doc.raw(v) != "no"),
        _ => doc.kind(a) == Kind::Atom && doc.raw(a) == "locked",
    })
}

pub(crate) fn side_of(layer: Layer) -> Option<usize> {
    SILK.iter().chain(&COPPER).position(|&l| l == layer).map(|i| i % 2)
}

/// Around a text as it is drawn.
pub(crate) fn around(t: &Text) -> Rect {
    item::text(t, &t.text, MAX_ERROR).bounds()
}

/// Everything loose that is printed and not locked.
fn pieces(board: &Board) -> Vec<Piece> {
    let doc = &board.doc;
    let mut all: Vec<Piece> = Vec::new();
    for t in board.texts.iter().filter(|t| t.visible) {
        if let Some(side) = side_of(t.layer) {
            let more = if COPPER.contains(&t.layer) { APART } else { 0 };
            all.push(Piece { nodes: vec![t.node], side, room: around(t).grown(more), text: Some(t.clone()) });
        }
    }
    for s in &board.shapes {
        for side in [FRONT, BACK].into_iter().filter(|&i| s.layers.contains(SILK[i])) {
            let room = drawing(&s.geometry, s.width, false, MAX_ERROR).iter().fold(Rect::EMPTY, |a, s| a.union(s.bounds()));
            all.push(Piece { nodes: vec![s.node], side, room, text: None });
        }
    }
    all.retain(|p| !p.room.is_empty() && !is_locked(doc, p.nodes[0]));
    if all.is_empty() {
        return all;
    }
    // Groups stay together, and drawings that touch.
    let groups: Vec<NodeId> = doc.args(doc.root()).filter(|&n| is_group(doc, n)).collect();
    let members = (!groups.is_empty()).then(|| Members::new(doc));
    let mut group_of: HashMap<NodeId, usize> = HashMap::new();
    let mut fixed: HashSet<usize> = HashSet::new();
    for (i, group) in groups.into_iter().enumerate() {
        if is_locked(doc, group) {
            fixed.insert(i);
        }
        members.iter().flat_map(|m| m.with(&[group])).for_each(|n| _ = group_of.insert(n, i));
    }
    all.retain(|p| group_of.get(&p.nodes[0]).is_none_or(|g| !fixed.contains(g)));
    let mut out: Vec<(Option<usize>, Piece)> = Vec::new();
    for piece in all {
        let mut own = (group_of.get(&piece.nodes[0]).copied(), piece);
        while let Some(i) = out.iter().position(|(group, p)| {
            let is_one = match (&p.text, &own.1.text) {
                (None, None) => p.room.touches(&own.1.room),
                (Some(_), None) => frames(&own.1.room, &p.room),
                (None, Some(_)) => frames(&p.room, &own.1.room),
                _ => false,
            };
            p.side == own.1.side && p.is_copper() == own.1.is_copper() && *group == own.0 && (group.is_some() || is_one)
        }) {
            let (_, with) = out.swap_remove(i);
            own.1.nodes.extend(with.nodes);
            own.1.room = own.1.room.union(with.room);
            own.1.text = None;
        }
        out.push(own);
    }
    out.into_iter().map(|p| p.1).collect()
}

/// Whether a drawing is there to stand around one text.
fn frames(drawing: &Rect, text: &Rect) -> bool {
    let area = |r: &Rect| r.size().0 * r.size().1;
    drawing.contains(text.min) && drawing.contains(text.max) && area(drawing) < 4 * area(text)
}

/// Whether a text names a net, such as "5V" for `+5V` or "SIG" for `/Sensor/SIG`.
pub(crate) fn names_net(text: &str, net: &str) -> bool {
    let plain = |s: &str| s.trim().trim_start_matches(['+', '/', '~']).to_ascii_uppercase();
    let last = net.rsplit('/').next().unwrap_or(net);
    !text.trim().is_empty() && plain(text) == plain(last)
}

/// Whether labels on boards usually speak of such a part.
fn is_for_people(f: &Footprint) -> bool {
    let known = ["J", "P", "CN", "CON", "X", "SW", "S", "BT", "B", "BAT", "TP", "LED", "F", "RV", "JP"];
    letters(f.reference()).is_some_and(|l| known.contains(&l)) || f.lib_id.to_ascii_uppercase().contains("LED")
}

/// How far a pin is from the middle of a label, as long ones reach past other pins.
pub(crate) fn from_middle(label: &Rect, pin: &Rect) -> f64 {
    gap(&Rect::of([middle(label)]), pin)
}

fn copper_on(p: &ecad_board::Pad, side: usize) -> Rect {
    pad_copper(p, p.stack.on(COPPER[side]), MAX_ERROR).iter().fold(Rect::EMPTY, |a, s| a.union(s.bounds()))
}

pub(crate) fn pad_room(f: &Footprint, pad: NodeId, side: usize) -> Rect {
    f.pads.iter().find(|p| p.node == pad).map_or(Rect::EMPTY, |p| copper_on(p, side))
}

/// Whether people see a pad on this side of the board.
pub(crate) fn is_seen(p: &ecad_board::Pad, side: usize) -> bool {
    p.layers.contains(COPPER[side])
}

/// Where people read words for the pins of a part, on one side of the board. Made once for all of its pins, as
/// some chips have a thousand.
pub(crate) struct PinRooms {
    pads: Vec<Rect>,
    /// Around the pads and the body.
    pub all: Rect,
    /// The word of a button is for all of it, so its pads count alone.
    is_button: bool,
}

impl PinRooms {
    pub fn new(f: &Footprint, side: usize) -> PinRooms {
        let pads: Vec<Rect> = f.pads.iter().map(|p| copper_on(p, side)).collect();
        let all = pads.iter().copied().fold(body(f)[side], Rect::union);
        PinRooms { pads, all, is_button: letters(f.reference()).is_some_and(|l| ["SW", "S", "BTN", "KEY"].contains(&l)) }
    }

    /// The pad of the part at this place in its list, and straight out from there to the edge of the body if no
    /// other pin is in between. A word right outside a terminal belongs to the pin behind it, also if a part
    /// across is nearer to it than that pin.
    pub fn of(&self, pad: usize) -> Vec<Rect> {
        let (own, all) = (self.pads[pad], &self.all);
        let mut out = vec![own];
        if own.is_empty() || self.is_button {
            return out;
        }
        let ways = [
            Rect { min: pt(own.min.x, all.min.y), max: pt(own.max.x, own.min.y) }, Rect { min: pt(own.min.x, own.max.y), max: pt(own.max.x, all.max.y) },
            Rect { min: pt(all.min.x, own.min.y), max: pt(own.min.x, own.max.y) }, Rect { min: pt(own.max.x, own.min.y), max: pt(all.max.x, own.max.y) },
        ];
        let is_free = |w: &Rect| !self.pads.iter().enumerate().any(|(i, o)| i != pad && !o.is_empty() && overlap(w, o) > 0.0);
        out.extend(ways.into_iter().filter(is_free));
        out
    }
}

pub(crate) fn pin_rooms(f: &Footprint, pad: NodeId, side: usize) -> Vec<Rect> {
    f.pads.iter().position(|p| p.node == pad).map_or(vec![Rect::EMPTY], |i| PinRooms::new(f, side).of(i))
}

/// How far a pin is from the middle of a label, by all the places where people read it for that pin.
pub(crate) fn from_pin(label: &Rect, pin: &[Rect]) -> f64 {
    pin.iter().map(|r| from_middle(label, r)).fold(f64::INFINITY, f64::min)
}

/// Whether a text is the name of the board, who made it, or its revision.
pub(crate) fn is_title(board: &Board, text: &str) -> bool {
    if ["${TITLE", "${REVISION", "${PROJECTNAME", "${COMPANY", "${ISSUE_DATE"].iter().any(|v| text.contains(v)) {
        return true;
    }
    // A revision such as "C" alone is in many texts.
    let has = |value: &str| value.len() >= 4 && text.contains(value);
    let words = |s: &str| -> Vec<String> { s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_uppercase).collect() };
    let (own, title) = (words(text), words(&board.title));
    has(&board.title)
        || board.title_block.iter().any(|(_, value)| has(value))
        || own.first().is_some_and(|w| w.len() >= 4 && title.first() == Some(w))
        || own.iter().any(|w| w == "REV" || w == "REVISION")
}

/// The part that a piece speaks of. `bodies` are those of all parts.
fn owner(board: &Board, bodies: &[[Rect; 2]], piece: &Piece) -> Option<(NodeId, Option<NodeId>, f64)> {
    let (w, h) = piece.room.size();
    if piece.text.is_none() && w.max(h) > MARK {
        return None;
    }
    let text = piece.text.as_ref().map_or("", |t| &t.text);
    if is_title(board, text) {
        return None;
    }
    let mut best: Option<(f64, &Footprint)> = None;
    for (f, body) in board.footprints.iter().zip(bodies).filter(|(f, _)| !f.pads.is_empty()) {
        let room = if body[piece.side].is_empty() { body[1 - piece.side] } else { body[piece.side] };
        let away = gap(&piece.room, &room);
        // Farther than any of the limits below.
        if away > FROM_HANDS {
            continue;
        }
        let is_named = f.pads.iter().any(|p| p.net != NetId::NONE && names_net(text, &board.nets[p.net.0 as usize]));
        let far = match (is_for_people(f), is_named) {
            (true, _) => FROM_HANDS,
            (false, true) => FROM_NET,
            _ => FROM_OTHERS,
        };
        let cost = away - far - if is_named && is_for_people(f) { FROM_NET } else { 0.0 };
        if away <= far && best.is_none_or(|b| cost < b.0) {
            best = Some((cost, f));
        }
    }
    let f = best?.1;
    let rooms = PinRooms::new(f, piece.side);
    let mut pads: Vec<(f64, &ecad_board::Pad)> = f.pads.iter().enumerate().map(|(i, p)| (from_pin(&piece.room, &rooms.of(i)), p)).collect();
    pads.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The only pin of that name, or else the nearest one if it is clear which that is.
    let mut named = pads.iter().filter(|p| p.1.net != NetId::NONE && names_net(text, &board.nets[p.1.net.0 as usize]));
    let named = named.next().filter(|_| named.next().is_none());
    let pad = named.or(pads.first()).filter(|first| {
        let next = pads.iter().find(|p| p.1.net != first.1.net);
        next.is_some_and(|n| n.0 >= first.0 + CLEAR || named.is_some())
    });
    Some((f.node, pad.map(|p| p.1.node), pad.map_or(0.0, |p| p.0)))
}

/// What a print has to keep off on one side of the board, and what each square millimetre of it costs.
pub(crate) struct Taken {
    pub things: [Vec<(Rect, f64)>; 2],
    area: Option<PolySet>,
    /// Vias that print rather keeps off, and what a square millimetre of them costs.
    vias: [Vec<Rect>; 2],
    pub on_via: f64,
}

pub(crate) fn overlap(a: &Rect, b: &Rect) -> f64 {
    let (w, h) = (a.max.x.min(b.max.x) - a.min.x.max(b.min.x), a.max.y.min(b.max.y) - a.min.y.max(b.min.y));
    if w <= 0 || h <= 0 { 0.0 } else { f64::from(w) * f64::from(h) / f64::from(MM).powi(2) }
}

impl Taken {
    /// Without the print of `moving`, and without names of parts that look for their own place later.
    pub fn new(board: &Board, moving: &HashSet<NodeId>, renamed: &HashSet<NodeId>) -> Taken {
        let mut things: [Vec<(Rect, f64)>; 2] = Default::default();
        for f in &board.footprints {
            let own_names: Vec<NodeId> = match renamed.contains(&f.node) {
                true => crate::labels::names_of(f).map(|t| t.node).collect(),
                false => Vec::new(),
            };
            for (side, things) in things.iter_mut().enumerate() {
                for p in f.pads.iter().filter(|p| p.layers.contains(COPPER[side]) || p.drill.is_some()) {
                    let hole = p.drill.map_or(0, |d| d.size.x.max(d.size.y) / 2);
                    let room = pad_room(f, p.node, side).union(Rect::of([p.position]).grown(hole));
                    things.push((room.grown(GAP / 2), ON_PRINT));
                }
                let lines = f.shapes.iter().filter(|s| s.layers.contains(SILK[side]));
                let lines = lines.flat_map(|s| drawing(&s.geometry, s.width, false, MAX_ERROR));
                things.extend(lines.map(|s| (s.bounds().grown(GAP / 2), ON_PRINT)));
                let texts = f.texts.iter().filter(|t| t.visible && t.layer == SILK[side] && !own_names.contains(&t.node));
                things.extend(texts.map(|t| (around(t), ON_PRINT)));
            }
            let side = usize::from(f.side == Layer::B_CU);
            things[side].push((body(f)[side], ON_BODY));
        }
        for t in board.texts.iter().filter(|t| t.visible && !moving.contains(&t.node)) {
            if let Some(side) = side_of(t.layer) {
                things[side].push((around(t), ON_PRINT));
            }
        }
        for s in board.shapes.iter().filter(|s| !moving.contains(&s.node)) {
            for side in [FRONT, BACK].into_iter().filter(|&i| s.layers.contains(SILK[i])) {
                let lines = drawing(&s.geometry, s.width, false, MAX_ERROR);
                things[side].extend(lines.iter().map(|s| (s.bounds().grown(GAP / 2), ON_PRINT)));
            }
        }
        let closed = board_area(board, MAX_ERROR);
        Taken { things, area: closed.is_good.then_some(closed.area).filter(|a| !a.is_empty()), vias: Default::default(), on_via: 0.0 }
    }

    /// With the vias too, which print breaks up at.
    pub fn with_vias(mut self, board: &Board) -> Taken {
        vias(board).for_each(|(side, room)| self.things[side].push((room, ON_PRINT)));
        self
    }

    /// The same, but print that has no other place may go over them: a word with a hole in it is better than none.
    pub fn rather_off_vias(mut self, board: &Board) -> Taken {
        vias(board).for_each(|(side, room)| self.vias[side].push(room));
        self.on_via = ON_VIA;
        self
    }

    pub fn cost(&self, room: &Rect, side: usize) -> f64 {
        let corners = |r: Rect| [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)];
        let is_off = self.area.as_ref().is_some_and(|a| corners(room.grown(GAP)).iter().any(|&c| !a.contains(c)));
        let hits = self.things[side].iter().map(|(r, cost)| (overlap(room, r), cost)).filter(|h| h.0 > 0.0);
        hits.map(|(area, cost)| cost * area + if *cost >= ON_PRINT { TOUCH } else { 0.0 }).sum::<f64>()
            + if self.on_via > 0.0 { self.on_via * self.vias[side].iter().map(|r| overlap(room, r)).sum::<f64>() } else { 0.0 }
            + if is_off { OFF_BOARD } else { 0.0 }
    }

    /// Whether print there can be read, though it may be under a part.
    pub fn is_clear(&self, room: &Rect, side: usize) -> bool {
        let is_hit = self.things[side].iter().any(|(r, cost)| *cost >= ON_PRINT && overlap(room, r) > 0.0);
        !is_hit && self.cost(room, side) < OFF_BOARD
    }

    /// Whether nothing is in the way of print there, apart from bodies of parts.
    fn is_free(&self, room: &Rect, side: usize) -> bool {
        self.cost(room, side) < TOUCH
    }
}

/// A pin that a label can be read for, and how sure that is.
struct Mistake {
    room: Rect,
    /// At a connector, a test point or a jumper. Pins of others are only mistaken for plus and minus, as those
    /// are marks of capacitors and diodes too.
    is_for_people: bool,
}

/// The pins with another net than a label speaks of, near where it goes.
fn mistakes(board: &Board, l: &Label, side: usize, near: &Rect) -> Vec<Mistake> {
    let own = board.footprints.iter().find(|f| f.node == l.part).and_then(|f| f.pads.iter().find(|p| Some(p.node) == l.pad));
    let Some(own) = own else { return Vec::new() };
    let is_sign = l.piece.text.as_ref().is_some_and(|t| is_sign(&t.text));
    let mut out = Vec::new();
    for f in &board.footprints {
        let is_for_people = f.node == l.part || is_for_people(f);
        if !is_for_people && !is_sign {
            continue;
        }
        let rooms = PinRooms::new(f, side);
        if !rooms.all.touches(near) {
            continue;
        }
        let others = f.pads.iter().enumerate().filter(|(_, p)| is_seen(p, side) && (p.net != own.net || p.net == NetId::NONE && p.node != own.node));
        out.extend(others.flat_map(|(i, _)| rooms.of(i)).filter(|r| r.touches(near)).map(|room| Mistake { room, is_for_people }));
    }
    out
}

/// Whether a text says which pin is plus or minus.
pub fn is_sign(text: &str) -> bool {
    matches!(text.trim(), "+" | "-" | "\u{2212}" | "\u{2013}")
}

/// The labels of `before` that are not on the board any more, each with the name of its part. A label is left
/// out sooner than printed where people would read it for another pin.
pub fn left_out(before: &Board, after: &Board) -> Vec<(String, String)> {
    let left: HashSet<NodeId> = after.texts.iter().map(|t| t.node).collect();
    let gone = Loose::new(before, &HashSet::new()).labels.into_iter().filter(|l| l.piece.nodes.iter().any(|n| !left.contains(n)));
    gone.filter_map(|l| {
        let part = before.footprints.iter().find(|f| f.node == l.part)?;
        Some((l.piece.text?.text, part.reference().to_owned()))
    }).collect()
}

impl Loose {
    /// Without what goes along with a finished circuit.
    pub fn new(board: &Board, carried: &HashSet<NodeId>) -> Loose {
        let mut out = Loose { labels: Vec::new(), others: Vec::new() };
        let bodies: Vec<[Rect; 2]> = board.footprints.iter().map(body).collect();
        for piece in pieces(board).into_iter().filter(|p| !p.nodes.iter().any(|n| carried.contains(n))) {
            match owner(board, &bodies, &piece) {
                Some((part, pad, away)) => {
                    let mut label = Label { piece, part, pad, away, was_wrong: false };
                    label.was_wrong = label.is_mistaken(board, label.piece.side, &label.piece.room);
                    out.labels.push(label);
                }
                None => out.others.push(piece),
            }
        }
        out
    }

    /// The parts that something printed speaks of.
    pub fn labelled(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.labels.iter().map(|l| l.part)
    }

    /// Takes labels along with the parts that moved, and makes way with others where these came to lie on
    /// them. For before the names of the parts look for a place.
    pub fn follow(&self, e: &mut Edit, moves: &[PartMove]) -> Result<(), EditError> {
        let moves: HashMap<NodeId, &PartMove> = moves.iter().filter(|m| m.is_change()).map(|m| (m.node, m)).collect();
        if moves.is_empty() {
            return Ok(());
        }
        self.labels_follow(e, &moves)?;
        self.free_of(e, Piece::is_copper)
    }

    fn labels_follow(&self, e: &mut Edit, moves: &HashMap<NodeId, &PartMove>) -> Result<(), EditError> {
        if self.labels.is_empty() {
            return Ok(());
        }
        let moving = self.labels.iter().flat_map(|l| l.piece.nodes.iter().copied()).collect();
        let mut taken = Taken::new(e.refresh(), &moving, &moves.keys().copied().collect());
        let mut lost = Vec::new();
        let (own, others): (Vec<&Label>, Vec<&Label>) = self.labels.iter().partition(|l| moves.contains_key(&l.part));
        let is_good = |e: &Edit, l: &Label| l.was_wrong || !l.is_mistaken(e.board(), l.piece.side, &l.piece.room);
        let was_good = |e: &Edit, l: &&Label| taken.is_free(&l.piece.room, l.piece.side) && is_good(e, l);
        let (free, hit): (Vec<&Label>, Vec<&Label>) = others.into_iter().partition(|l| was_good(e, l));
        free.iter().for_each(|l| taken.things[l.piece.side].push((l.piece.room, ON_PRINT)));
        for l in hit {
            let (center, side) = (middle(&l.piece.room), l.piece.side);
            let place = l.best(e.board(), &taken, side, center, Angle(0.0)).1;
            l.put(e, &mut taken, center, side, place, &mut lost)?;
        }
        for l in own {
            let m = moves[&l.part];
            let mut old = m.from_angle.0;
            let mut center = middle(&l.piece.room);
            let mut side = l.piece.side;
            if m.flips {
                // As the part is turned over.
                e.flip_upright(&l.piece.nodes, m.from)?;
                old = -old;
                center = pt(center.x, 2 * m.from.y - center.y);
                side = 1 - side;
            }
            let by = Angle(m.angle.0 - old).normalized();
            let wanted = (center - m.from).rotated(by) + m.to;
            let place = l.best(e.board(), &taken, side, wanted, by).1;
            l.put(e, &mut taken, center, side, place, &mut lost)?;
        }
        if lost.is_empty() { Ok(()) } else { e.delete(&lost) }
    }

    /// Gives titles and logos that parts came to lie on a free place, as near as there is one. For when
    /// all else has its place.
    pub fn make_room(&self, e: &mut Edit) -> Result<(), EditError> {
        self.free_of(e, |p| !p.is_copper())
    }

    fn free_of(&self, e: &mut Edit, which: impl Fn(&Piece) -> bool) -> Result<(), EditError> {
        if !self.others.iter().any(&which) {
            return Ok(());
        }
        let own = self.others.iter().filter(|p| which(p)).flat_map(|p| p.nodes.iter().copied()).collect();
        let taken = Taken::new(e.refresh(), &own, &HashSet::new());
        let hit: Vec<&Piece> = self.others.iter().filter(|p| which(p) && !taken.is_free(&p.room, p.side)).collect();
        if hit.is_empty() {
            return Ok(());
        }
        let moving: HashSet<NodeId> = hit.iter().flat_map(|p| p.nodes.iter().copied()).collect();
        let Some(mut free) = Free::new(e.board(), &moving) else { return Ok(()) };
        let mut left: Vec<Piece> = hit.into_iter().map(|p| Piece { nodes: p.nodes.clone(), text: p.text.clone(), ..*p }).collect();
        // The largest first.
        left.sort_by_key(|p| p.room.size().0 * p.room.size().1);
        while let Some(piece) = left.pop() {
            if !piece.settle(e, &mut free)? {
                left.extend(piece.halves(e.refresh()).into_iter().flatten());
                left.sort_by_key(|p| p.room.size().0 * p.room.size().1);
            }
        }
        Ok(())
    }
}

/// Around print as it is now.
fn room_of(board: &Board, nodes: &[NodeId], side: usize) -> Rect {
    let texts = board.texts.iter().filter(|t| nodes.contains(&t.node)).map(around);
    let shapes = board.shapes.iter().filter(|s| nodes.contains(&s.node) && s.layers.contains(SILK[side]));
    let shapes = shapes.flat_map(|s| drawing(&s.geometry, s.width, false, MAX_ERROR)).map(|s| s.bounds());
    texts.chain(shapes).fold(Rect::EMPTY, Rect::union)
}

/// Where the middle of a label goes, how it is turned, and the size of its letters if they get smaller.
pub(crate) struct Place {
    pub at: Pt,
    pub turn: Angle,
    pub small: Option<(Pt, Nm)>,
}

/// Letters of at least the smallest size that can be read, so many times as large as they are.
pub(crate) fn smaller(board: &Board, t: &Text, times: f64) -> Option<(Pt, Nm)> {
    let least = ecad_rules::Settings::of(board).setup.text_height.max(SMALL);
    let high = ((f64::from(t.size.y) * times) as Nm).max(least);
    let wide = i64::from(t.size.x) * i64::from(high) / i64::from(t.size.y.max(1));
    (high < t.size.y).then_some((pt(wide as Nm, high), (f64::from(high) * LINES) as Nm))
}

/// How large a box is once it lies across.
pub(crate) fn half_of(room: &Rect, is_across: bool, times: f64) -> Pt {
    let (w, h) = room.size();
    let (w, h) = if is_across { (h, w) } else { (w, h) };
    pt((w as f64 * times / 2.0) as Nm, (h as f64 * times / 2.0) as Nm)
}

/// The rooms of a pad and of others of the part that are connected to the same.
fn own_rooms(f: &Footprint, pad: NodeId, side: usize) -> Vec<Rect> {
    let net = f.pads.iter().find(|p| p.node == pad).map(|p| p.net).filter(|n| *n != NetId::NONE);
    let rooms = PinRooms::new(f, side);
    f.pads.iter().enumerate().filter(|(_, p)| p.node == pad || Some(p.net) == net).flat_map(|(i, _)| rooms.of(i)).collect()
}

impl Label {
    /// Where people would take it for another pin than its own.
    fn is_mistaken(&self, board: &Board, side: usize, room: &Rect) -> bool {
        let part = board.footprints.iter().find(|f| f.node == self.part);
        let Some((f, pad)) = part.zip(self.pad).filter(|_| self.piece.text.is_some()) else { return false };
        let own = from_pin(room, &own_rooms(f, pad, side));
        let near = Rect::of([middle(room)]).grown((own * f64::from(MM)) as Nm + MM);
        mistakes(board, self, side, &near).iter().any(|m| m.is_for_people && from_middle(room, &m.room) < own + CLEAR)
    }

    /// Puts it at a place, or on the list of those that are left out if it would mislead there.
    pub fn put(&self, e: &mut Edit, taken: &mut Taken, center: Pt, side: usize, to: Place, lost: &mut Vec<NodeId>) -> Result<(), EditError> {
        self.piece.put(e, taken, center, side, to)?;
        let Some((room, _)) = taken.things[side].pop() else { return Ok(()) };
        let is_sign = self.piece.text.as_ref().is_some_and(|t| is_sign(&t.text));
        // Half a plus, cut off by a pad, could be a minus.
        if (is_sign || !self.was_wrong) && self.is_mistaken(e.board(), side, &room) || is_sign && !taken.is_clear(&room, side) {
            lost.extend(&self.piece.nodes);
        } else {
            taken.things[side].push((room, ON_PRINT));
        }
        Ok(())
    }

    /// The best place and what it costs.
    pub fn best(&self, board: &Board, taken: &Taken, side: usize, wanted: Pt, by: Angle) -> (f64, Place) {
        let part = board.footprints.iter().find(|f| f.node == self.part);
        let reach = Rect::of([wanted]).grown(2 * FAR);
        let others = mistakes(board, self, side, &reach);
        let pins = part.zip(self.pad).map(|(f, pad)| own_rooms(f, pad, side));
        // A mark turns with its part. Letters stay level, as they were, if there is room for it.
        let turns = self.piece.text.is_none();
        let quarter = (by.0 / 90.0).round().rem_euclid(2.0) == 1.0;
        let small = self.piece.text.as_ref().and_then(|t| smaller(board, t, 0.0));
        let times = small.map_or(1.0, |s| f64::from(s.0.y) / f64::from(self.piece.text.as_ref().map_or(1, |t| t.size.y)));
        let shapes: Vec<(bool, bool, f64)> = match turns {
            true => vec![(quarter, false, 0.0)],
            false => {
                let normal = [(false, false, 0.0), (true, false, TURNED)];
                let small = [(false, true, SMALLER), (true, true, SMALLER + TURNED)];
                let all = if small_is(&self.piece, times) { normal.into_iter().chain(small).collect() } else { normal.to_vec() };
                // A minus that stands upright reads as a one.
                let is_sign = self.piece.text.as_ref().is_some_and(|t| is_sign(&t.text));
                all.into_iter().filter(|s| !(s.0 && is_sign)).collect()
            }
        };
        let reach = Rect::of([wanted]).grown(FAR + half_of(&self.piece.room, false, 1.0).x + half_of(&self.piece.room, false, 1.0).y);
        let mut here = Taken { things: Default::default(), area: taken.area.clone(), vias: Default::default(), on_via: taken.on_via };
        here.things[side] = taken.things[side].iter().filter(|t| t.0.touches(&reach)).copied().collect();
        here.vias[side] = taken.vias[side].iter().filter(|r| r.touches(&reach)).copied().collect();
        let mut best = (f64::INFINITY, Place { at: wanted, turn: Angle(0.0), small: None });
        let steps = FAR / STEP;
        for &(is_across, is_small, extra) in &shapes {
            let half = half_of(&self.piece.room, is_across, if is_small { times } else { 1.0 });
            for (x, y) in (-steps..=steps).flat_map(|x| (-steps..=steps).map(move |y| (x, y))) {
                let off = pt(x * STEP, y * STEP);
                let far = f64::from(off.x).hypot(f64::from(off.y)) / f64::from(MM);
                if far + extra >= best.0 {
                    continue;
                }
                let at = wanted + off;
                let room = Rect { min: at - half, max: at + half };
                let mut cost = far + extra + here.cost(&room, side);
                if let Some(pins) = pins.as_ref().filter(|_| cost < best.0) {
                    let own = from_pin(&room, pins);
                    let is_nearer = |sure: bool| others.iter().any(|m| m.is_for_people == sure && from_middle(&room, &m.room) < own + CLEAR);
                    cost += (own - self.away).max(0.0) + if is_nearer(true) { WRONG_PIN } else { 0.0 }
                        + if is_nearer(false) { OTHER_PIN } else { 0.0 };
                }
                if cost < best.0 {
                    let turn = if turns { by } else { Angle(if is_across { 90.0 } else { 0.0 }) };
                    best = (cost, Place { at, turn, small: small.filter(|_| is_small) });
                }
            }
        }
        best
    }
}

/// Whether smaller letters would make a difference.
fn small_is(piece: &Piece, times: f64) -> bool {
    piece.text.is_some() && times < 0.95
}

impl Piece {
    /// Moves it from around `center` to a place, which is taken then.
    pub fn put(&self, e: &mut Edit, taken: &mut Taken, center: Pt, side: usize, to: Place) -> Result<(), EditError> {
        self.turn(e, center, to.turn)?;
        if let Some((size, thickness)) = to.small {
            e.set_text_size(self.nodes[0], size, thickness)?;
        }
        // Letters of another size may not be around the same middle.
        let now = room_of(e.refresh(), &self.nodes, side);
        e.translate(&self.nodes, to.at - middle(&now))?;
        taken.things[side].push((shifted(&now, to.at - middle(&now)), ON_PRINT));
        Ok(())
    }

    /// Turns it. A text gets the angle that it had at first and so much more, however it was turned over.
    fn turn(&self, e: &mut Edit, about: Pt, by: Angle) -> Result<(), EditError> {
        let mut by = by;
        if let Some(t) = &self.text {
            let now = e.refresh().texts.iter().find(|n| n.node == t.node).map_or(t.angle, |n| n.angle);
            by = Angle(t.angle.0 + by.0 - now.0);
        }
        let by = by.normalized();
        if by.0 != 0.0 { e.rotate(&self.nodes, about, by) } else { Ok(()) }
    }

    /// Several logos side by side that have no room together, parted where the widest gap is. Nothing for
    /// a single one.
    fn halves(&self, board: &Board) -> Option<[Piece; 2]> {
        let rooms: Vec<Rect> = self.nodes.iter().map(|&n| room_of(board, &[n], self.side)).collect();
        // Grows one half by what is nearest to it, and remembers where it had to go the farthest.
        let mut left: Vec<usize> = (1..rooms.len()).collect();
        let mut order = vec![0];
        let mut far: Vec<f64> = left.iter().map(|&i| gap(&rooms[0], &rooms[i])).collect();
        let mut widest = (WHOLE, 0);
        while let Some(next) = (0..left.len()).min_by(|&a, &b| far[a].total_cmp(&far[b])) {
            let (i, away) = (left.swap_remove(next), far.swap_remove(next));
            if away > widest.0 {
                widest = (away, order.len());
            }
            order.push(i);
            far.iter_mut().zip(&left).for_each(|(f, &other)| *f = f.min(gap(&rooms[i], &rooms[other])));
        }
        let (a, b) = order.split_at(widest.1);
        (!a.is_empty()).then(|| [a, b].map(|half| {
            let nodes: Vec<NodeId> = half.iter().map(|&i| self.nodes[i]).collect();
            let text = board.texts.iter().find(|t| nodes == [t.node]).cloned();
            Piece { side: self.side, room: room_of(board, &nodes, self.side), nodes, text }
        }))
    }

    /// Moves it to the nearest free place, turned, on the other side or with smaller letters if need be.
    /// Gives whether there was one.
    fn settle(&self, e: &mut Edit, free: &mut Free) -> Result<bool, EditError> {
        let center = middle(&self.room);
        let print = |is_across: bool, times: f64, side: usize| {
            let half = half_of(&self.room, is_across, times);
            Print::plain(Rect { min: pt(-half.x, -half.y), max: half }, side)
        };
        const TIMES: [f64; 4] = [1.0, 0.75, 0.5, 0.35];
        let sizes = if self.text.is_some() { &TIMES[..] } else { &TIMES[..1] };
        for &times in sizes {
            let small = self.text.as_ref().and_then(|t| smaller(e.board(), t, times));
            if times < 1.0 && small.is_none() {
                break;
            }
            let real = match (&self.text, small) {
                (Some(t), Some(s)) => f64::from(s.0.y) / f64::from(t.size.y),
                _ => 1.0,
            };
            for (flips, is_across) in [(false, false), (false, true), (true, false), (true, true)] {
                let side = if flips { 1 - self.side } else { self.side };
                let own = print(is_across, real, side);
                let Some(at) = free.nearest(&own, center, WIDE_STEP) else { continue };
                if flips {
                    e.flip_upright(&self.nodes, center)?;
                }
                // Turned over from left to right, so that nothing stands on its head.
                let over = if flips && self.text.is_none() { 180.0 } else { 0.0 };
                self.turn(e, center, Angle(over + if is_across { 90.0 } else { 0.0 }))?;
                if let (Some((size, thickness)), true) = (small, times < 1.0) {
                    e.set_text_size(self.nodes[0], size, thickness)?;
                }
                let now = room_of(e.refresh(), &self.nodes, side);
                e.translate(&self.nodes, at - middle(&now))?;
                free.take(&own.at(at));
                return Ok(true);
            }
        }
        Ok(false)
    }
}
