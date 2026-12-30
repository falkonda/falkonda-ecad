//! Puts the names of parts where they can be read: beside their part, off the pads and off each
//! other.

use crate::loose::Taken;
use crate::names::Need;
use crate::problem::shifted;
use crate::random::Random;
use ecad_board::{Board, Edit, EditError, Footprint, Layer, LayerSet, Text};
use ecad_geom::{Angle, MM, Nm, Pt, Rect, pt};
use ecad_sexpr::NodeId;
use ecad_shape::closed::board_area;
use ecad_shape::item::{self, drawing, pad_copper};
use rayon::prelude::*;
use std::collections::HashSet;

const MAX_ERROR: Nm = 10_000;
/// Between a name and what it stands beside.
pub(crate) const GAP: Nm = 150_000;
/// Nearer than this it touches: a check would find it.
const CLOSE: Nm = 30_000;
/// And between two names in one line, as they would read as one word.
const WORD: Nm = 500_000;
/// Rows of places around a part, each this much further away. The far ones only win if the others are taken.
const ROWS: Nm = 14;
const ROW: Nm = 500_000;
/// How far past the end of its part a name may stand.
const PAST: Nm = 3 * MM;
/// Rounds in which each name looks for a better place among the others.
const ROUNDS: usize = 4;

// What a square millimetre of overlap costs, compared with a millimetre away from the part.
const ON_PAD: f64 = 30.0;
const ON_NAME: f64 = 30.0;
const ON_LINE: f64 = 20.0;
/// The letters break up at its hole, also where the mask covers it.
pub(crate) const ON_VIA: f64 = 20.0;
/// Under another part it cannot be read, and beside it, it seems to be that part's name.
const ON_PART: f64 = 10.0;
/// The same under its own part, and the most of that. In the middle of a large part is better than far away.
const ON_OWN: f64 = 1.5;
const ON_LARGE: f64 = 6.0;
const OFF_BOARD: f64 = 60.0;
/// Where people take it for the name of another part.
const MISTAKEN: f64 = 8.0;
/// Another part of its kind is nearer, though not beside it.
const NEARER: f64 = 2.5;
/// A part with other letters is nearer. Nobody mixes these up for long, but it looks careless.
const CARELESS: f64 = 0.4;
/// What a millimetre more costs from here on: nobody looks for a name further away.
const FAR: f64 = 2.0;
const FAR_FROM: f64 = 1.2;
/// A name with so much of it under another part cannot be read once the board is built.
const UNDER: f64 = 0.3;
/// So many millimetres later it is as good as gone.
const FAR_AWAY: f64 = 2.5;
/// A name that has to be hidden, as something else is there.
const LOST: f64 = 12.0;
/// How many places are looked at for each name, and how many changes are tried.
const CHOICES: usize = 160;
const TRIES: usize = 600;
/// How much worse a change may be at first and at the end, in millimetres.
const HOT: f64 = 3.0;
const COLD: f64 = 0.03;
/// What only touching costs, as if so many square millimetres lay on each other: a check finds that too.
const TOUCH: f64 = 0.1;

/// A name that goes elsewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Label {
    pub text: NodeId,
    pub from: Pt,
    pub to: Pt,
    /// How much it is turned about the place where it was.
    pub turn: Angle,
    /// Its letters get this size and lines of this thickness.
    pub size: Option<(Pt, Nm)>,
    /// There is no room for it anywhere: it would be cut by pads or lie over other print.
    pub hide: bool,
}

/// The smallest letters that can be read and that all makers print, and their lines compared with that.
pub(crate) const SMALL: Nm = 800_000;
pub(crate) const LINES: f64 = 0.15;
/// What small letters cost, in millimetres away from the part.
const SMALLER: f64 = 0.8;

/// The letters of a reference such as `C5` or `U3A`, or nothing if a text is not one.
pub fn letters(text: &str) -> Option<&str> {
    let (letters, number) = text.split_at(text.find(|c: char| c.is_ascii_digit())?);
    let digits = number.trim_end_matches(|c: char| c.is_ascii_uppercase());
    let is_name = (1..=4).contains(&letters.len()) && letters.bytes().all(|b| b.is_ascii_uppercase());
    (is_name && number.len() <= digits.len() + 1 && digits.bytes().all(|b| b.is_ascii_digit())).then_some(letters)
}

/// How far apart two boxes are, in millimetres. Nothing if they touch.
pub fn gap(a: &Rect, b: &Rect) -> f64 {
    let out = |lies: i32| f64::from(lies.max(0)) / f64::from(MM);
    let x = out(a.min.x - b.max.x).max(out(b.min.x - a.max.x));
    let y = out(a.min.y - b.max.y).max(out(b.min.y - a.max.y));
    x.hypot(y)
}

/// The pads of a part and what is drawn of its body, on the front and on the back.
pub fn body(f: &Footprint) -> [Rect; 2] {
    let mut out = [Rect::EMPTY; 2];
    for p in &f.pads {
        for (side, layer) in [Layer::F_CU, Layer::B_CU].into_iter().enumerate() {
            if p.layers.contains(layer) {
                let copper = pad_copper(p, p.stack.on(layer), MAX_ERROR);
                out[side] = copper.iter().fold(out[side], |a, s| a.union(s.bounds()));
            }
        }
    }
    let side = usize::from(f.side == Layer::B_CU);
    for s in f.shapes.iter().filter(|s| [Layer::F_FAB, Layer::B_FAB].iter().any(|&l| s.layers.contains(l))) {
        out[side] = drawing(&s.geometry, 0, false, MAX_ERROR).iter().fold(out[side], |a, s| a.union(s.bounds()));
    }
    out
}

/// A name this near to its part belongs to it in any case.
const NEAR: f64 = 0.8;
/// And one this near to another part seems to belong to that one, if its own is so many times as far.
const BESIDE: f64 = 0.6;
const TIMES: f64 = 2.5;

/// Whether people take a name for that of another part than its own. That can only be one whose name has
/// the same letters: nobody takes a "C5" for the name of a chip.
pub fn seems_of(name: &Rect, own: &Rect, other: &Rect) -> bool {
    let far = if own.is_empty() { f64::INFINITY } else { gap(name, own) };
    let near = gap(name, other);
    far > NEAR && near <= BESIDE && far >= TIMES * near.max(0.1)
}

struct Name {
    text: NodeId,
    from: Pt,
    angle: f64,
    is_back: bool,
    /// Around the letters if the text stood at 0, level and upright, and the same with small letters.
    boxes: [Rect; 4],
    small: Option<(Pt, Nm)>,
    /// The room of its own part.
    own: Rect,
    /// The pads and body of its part alone, and those of parts near it whose names look alike.
    body: Rect,
    alike: Vec<Rect>,
    /// Those of all other parts near it.
    others: Vec<Rect>,
    /// What it should keep off, and what that costs.
    near: Vec<(Rect, f64)>,
    /// How many times worse than for the least it is if there is no place for it.
    weight: f64,
}

/// Whether the middle of a part is within another one.
pub fn lies_in(own: &Rect, other: &Rect) -> bool {
    !own.is_empty() && other.contains(crate::state::middle(own))
}

fn corners(r: &Rect) -> [Pt; 4] {
    [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)]
}

fn square(r: Rect) -> f64 {
    let (w, h) = r.size();
    w as f64 * h as f64 / f64::from(MM).powi(2)
}

fn common(a: &Rect, b: &Rect) -> f64 {
    let (min, max) = (pt(a.min.x.max(b.min.x), a.min.y.max(b.min.y)), pt(a.max.x.min(b.max.x), a.max.y.min(b.max.y)));
    if min.x < max.x && min.y < max.y { square(Rect { min, max }) } else { 0.0 }
}

fn clash(a: &Rect, b: &Rect) -> f64 {
    let area = common(a, b);
    if area > 0.0 { area + TOUCH } else { 0.0 }
}

/// The reference of a part and other fields, if they are printed on the board.
pub(crate) fn names_of(f: &Footprint) -> impl Iterator<Item = &Text> {
    let printed = LayerSet::of(&[Layer::F_SILK, Layer::B_SILK]);
    f.texts.iter().filter(move |t| t.field.is_some() && t.visible && !t.knockout && printed.contains(t.layer))
}

/// Where vias come up, on the front (0) and on the back (1).
pub(crate) fn vias(board: &Board) -> impl Iterator<Item = (usize, Rect)> {
    let on = |v: &ecad_board::Via, layer: Layer| v.top == layer || v.bottom == layer;
    board.vias.iter().flat_map(move |v| {
        let sides = [Layer::F_CU, Layer::B_CU].into_iter().enumerate().filter(move |(_, l)| on(v, *l));
        sides.map(|(side, l)| (side, Rect::of([v.position]).grown(v.size_on(l) / 2 + GAP / 2 - CLOSE)))
    })
}

/// The parts that stayed, but whose names have pads, holes or lines of `moved` parts on them now.
pub fn covered(board: &Board, moved: &HashSet<NodeId>) -> HashSet<NodeId> {
    let sides = [(Layer::F_SILK, Layer::F_CU), (Layer::B_SILK, Layer::B_CU)];
    let mut things: [Vec<Rect>; 2] = Default::default();
    for f in board.footprints.iter().filter(|f| moved.contains(&f.node)) {
        for ((silk, copper), things) in sides.into_iter().zip(&mut things) {
            for p in f.pads.iter().filter(|p| p.layers.contains(copper) || p.drill.is_some()) {
                let hole = p.drill.map_or(0, |d| d.size.x.max(d.size.y) / 2);
                let pad = pad_copper(p, p.stack.on(copper), MAX_ERROR).iter().fold(Rect::EMPTY, |a, s| a.union(s.bounds()));
                things.push(pad.union(Rect::of([p.position]).grown(hole)).grown(GAP / 2));
            }
            let lines = f.shapes.iter().filter(|s| s.layers.contains(silk));
            things.extend(lines.flat_map(|s| drawing(&s.geometry, s.width, false, MAX_ERROR)).map(|s| s.bounds().grown(GAP / 2)));
        }
    }
    let is_covered = |t: &Text| {
        let room = item::text(t, &t.text, MAX_ERROR).bounds();
        things[usize::from(t.layer == Layer::B_SILK)].iter().any(|r| common(r, &room) > 0.0)
    };
    let others = board.footprints.iter().filter(|f| !moved.contains(&f.node) && !f.locked);
    others.filter(|f| names_of(f).any(is_covered)).map(|f| f.node).collect()
}

/// How many names people do not find at their parts any more: those that are gone since `before`, those that are
/// under another part, those that are far away, by how far they are, and half of those that are nearer to another part with the same letters.
pub(crate) fn astray(before: &Board, board: &Board) -> f64 {
    let names = |b: &Board| b.footprints.iter().map(|f| names_of(f).filter(|t| t.text == f.reference()).count()).sum::<usize>();
    let gone = names(before).saturating_sub(names(board)) as f64;
    gone + how_bad(board).iter().sum::<f64>()
}

/// The same for the printed names of each part: 0 if they are where people look for them, 1 if nobody finds them.
pub(crate) fn how_bad(board: &Board) -> Vec<f64> {
    let bodies: Vec<(Option<&str>, [Rect; 2])> = board.footprints.iter().map(|f| (letters(f.reference()), body(f))).collect();
    let one = |(f, (like, own)): (&Footprint, &(Option<&str>, [Rect; 2]))| {
        let of = |t: &Text| {
            let is_under = |side: usize, room: &Rect| bodies.iter().zip(&board.footprints)
                .any(|(b, o)| o.node != f.node && !b.1[side].is_empty() && !lies_in(&own[side], &b.1[side]) && common(room, &b.1[side]) > UNDER * square(*room));
            let side = usize::from(t.layer == Layer::B_SILK);
            let room = item::text(t, &t.text, MAX_ERROR).bounds();
            let far = if own[side].is_empty() { 0.0 } else { gap(&room, &own[side]) };
            let is_other = |b: &(Option<&str>, [Rect; 2])| like.is_some() && b.0 == *like && !b.1[side].is_empty() && gap(&room, &b.1[side]) < far;
            if is_under(side, &room) {
                return 1.0;
            }
            ((far - FAR_FROM) / FAR_AWAY).clamp(0.0, 1.0) + if bodies.iter().any(is_other) { 0.5 } else { 0.0 }
        };
        names_of(f).filter(|t| t.text == f.reference()).map(of).sum::<f64>()
    };
    board.footprints.iter().zip(&bodies).map(one).collect()
}

/// How bad a place may be before a name looks for a better one.
const FINE: f64 = 0.2;

/// Those of the printed fields of these parts that are cut by something, lie over other print, or are names that are
/// not where people look for them.
pub(crate) fn homeless(board: &Board, of: &HashSet<NodeId>) -> HashSet<NodeId> {
    let taken = Taken::new(board, &HashSet::new(), of).with_vias(board);
    let mut names: Vec<(NodeId, usize, Rect)> = Vec::new();
    for f in board.footprints.iter().filter(|f| of.contains(&f.node)) {
        names.extend(names_of(f).map(|t| (t.node, usize::from(t.layer == Layer::B_SILK), item::text(t, &t.text, MAX_ERROR).bounds())));
    }
    names.sort_by_key(|n| n.2.min.x);
    let mut out: HashSet<NodeId> = names.par_iter().filter(|n| !taken.is_clear(&n.2.grown(CLOSE - GAP / 2), n.1)).map(|n| n.0).collect();
    for (i, a) in names.iter().enumerate() {
        let near = names[i + 1..].iter().take_while(|b| b.2.min.x < a.2.max.x);
        near.filter(|b| b.1 == a.1 && common(&a.2, &b.2) > 0.0).for_each(|b| out.extend([a.0, b.0]));
    }
    let bad = board.footprints.iter().zip(how_bad(board)).filter(|(f, bad)| *bad > FINE && of.contains(&f.node));
    out.extend(bad.flat_map(|(f, _)| names_of(f).filter(|t| t.text == f.reference()).map(|t| t.node)));
    out
}

/// Finds places for the names of some parts. The others are left alone.
pub fn labels(board: &Board, of: &HashSet<NodeId>) -> Vec<Label> {
    labels_beside(board, of, &[], true)
}

/// The same, but no name goes to these places on the front (0) or on the back (1). Names that find no place near
/// their part are hidden, or go farther away with `is_last`.
pub(crate) fn labels_beside(board: &Board, of: &HashSet<NodeId>, taken: &[(usize, Rect)], is_last: bool) -> Vec<Label> {
    let own = board.footprints.iter().filter(|f| of.contains(&f.node)).flat_map(names_of);
    places_for(board, &own.map(|t| t.node).collect(), taken, is_last)
}

/// The same for these printed fields alone. Others of their parts stay where they are.
pub(crate) fn places_for(board: &Board, texts: &HashSet<NodeId>, taken: &[(usize, Rect)], is_last: bool) -> Vec<Label> {
    // What is in the way on the front and on the back.
    let mut things: [Vec<(NodeId, Rect, f64)>; 2] = Default::default();
    taken.iter().for_each(|(side, room)| things[*side].push((board.doc.root(), *room, ON_NAME)));
    let edge = board_area(board, MAX_ERROR);
    let mut rooms = Vec::new();
    for f in &board.footprints {
        let own_names: Vec<NodeId> = names_of(f).map(|t| t.node).filter(|n| texts.contains(n)).collect();
        let mut room = Rect::EMPTY;
        for p in &f.pads {
            for (side, layer) in [Layer::F_CU, Layer::B_CU].into_iter().enumerate() {
                let hole = p.drill.map_or(0, |d| d.size.x.max(d.size.y) / 2);
                if !p.layers.contains(layer) && hole == 0 {
                    continue;
                }
                let copper = pad_copper(p, p.stack.on(layer), MAX_ERROR);
                let copper = copper.iter().fold(Rect::EMPTY, |a, s| a.union(s.bounds()));
                let r = copper.union(Rect::of([p.position]).grown(hole)).grown(GAP / 2);
                things[side].push((f.node, r, ON_PAD));
                room = room.union(r);
            }
        }
        let mut body = Rect::EMPTY;
        for s in &f.shapes {
            for (side, layer) in [Layer::F_SILK, Layer::B_SILK].into_iter().enumerate() {
                if s.layers.contains(layer) {
                    // Line by line, as the inside of an outline is free.
                    for piece in drawing(&s.geometry, s.width, false, MAX_ERROR) {
                        things[side].push((f.node, piece.bounds().grown(GAP / 2), ON_LINE));
                        room = room.union(piece.bounds());
                    }
                }
            }
            if [Layer::F_FAB, Layer::B_FAB].iter().any(|&l| s.layers.contains(l)) {
                body = drawing(&s.geometry, 0, false, MAX_ERROR).iter().fold(body, |b, s| b.union(s.bounds()));
            }
        }
        let side = usize::from(f.side == Layer::B_CU);
        if !body.is_empty() {
            things[side].push((f.node, body, ON_PART));
            room = room.union(body);
        }
        for t in f.texts.iter().filter(|t| t.visible && !own_names.contains(&t.node)) {
            for (side, layer) in [Layer::F_SILK, Layer::B_SILK].into_iter().enumerate() {
                if t.layer == layer {
                    things[side].push((f.node, item::text(t, &t.text, MAX_ERROR).bounds().grown(GAP / 2), ON_NAME));
                }
            }
        }
        rooms.push(room);
    }
    for t in board.texts.iter().filter(|t| t.visible) {
        for (side, layer) in [Layer::F_SILK, Layer::B_SILK].into_iter().enumerate() {
            if t.layer == layer {
                things[side].push((t.node, item::text(t, &t.text, MAX_ERROR).bounds().grown(GAP / 2), ON_NAME));
            }
        }
    }

    // Frames and logos on the board itself.
    for s in &board.shapes {
        for (side, _) in [Layer::F_SILK, Layer::B_SILK].into_iter().enumerate().filter(|(_, l)| s.layers.contains(*l)) {
            let pieces = drawing(&s.geometry, s.width, false, MAX_ERROR);
            things[side].extend(pieces.iter().map(|piece| (s.node, piece.bounds().grown(GAP / 2), ON_LINE)));
        }
    }
    for (side, room) in vias(board) {
        things[side].push((board.doc.root(), room, ON_VIA));
    }

    let bodies: Vec<(Option<&str>, [Rect; 2])> = board.footprints.iter().map(|f| (letters(f.reference()), body(f))).collect();
    let least = ecad_rules::Settings::of(board).setup.text_height.max(SMALL);
    let mut names: Vec<Name> = Vec::new();
    let movable = board.footprints.iter().zip(rooms).enumerate().filter(|(_, (_, r))| !r.is_empty());
    let movable = movable.flat_map(|(i, (f, r))| names_of(f).map(move |t| (i, f, r, t)));
    for (i, f, own, t) in movable.filter(|m| texts.contains(&m.3.node)) {
        let is_back = t.layer == Layer::B_SILK;
        let small = (t.size.y > least).then(|| {
            let wide = i64::from(t.size.x) * i64::from(least) / i64::from(t.size.y);
            (pt(wide as Nm, least), (f64::from(least) * LINES) as Nm)
        });
        let box_at = |angle: f64, small: Option<(Pt, Nm)>| {
            let (size, thickness) = small.map_or((t.size, t.thickness), |s| (s.0, Some(s.1)));
            let t = Text { position: pt(0, 0), angle: Angle(angle), size, thickness, drawn: Vec::new(), ..t.clone() };
            item::text(&t, &t.text, MAX_ERROR).bounds()
        };
        let boxes = [box_at(0.0, None), box_at(90.0, None), box_at(0.0, small), box_at(90.0, small)];
        if boxes[0].is_empty() {
            continue;
        }
        let far = ROWS * ROW + (boxes[0].size().0 as Nm) + GAP;
        let reach = own.grown(far);
        // A part that lies under another one, such as a module on pins, has its name there too.
        let is_above = |t: &(NodeId, Rect, f64)| t.0 != f.node && t.2 == ON_PART && lies_in(&bodies[i].1[usize::from(is_back)], &t.1);
        let near = things[usize::from(is_back)].iter().filter(|t| t.1.touches(&reach) && !is_above(t));
        // Over the body of its own part is not nice, but better than nowhere.
        let near = near.map(|&(node, r, cost)| (r, if node == f.node && cost == ON_PART { ON_OWN } else { cost })).collect();
        let (like, side) = (bodies[i].0, usize::from(is_back));
        let others = bodies.iter().enumerate().filter(|(j, b)| *j != i && like.is_some() && b.0 == like);
        let alike = others.map(|(_, b)| b.1[side]).filter(|b| !b.is_empty() && b.touches(&reach)).collect();
        let body = bodies[i].1[side];
        let is_other = |b: &Rect| !b.is_empty() && b.touches(&reach) && !lies_in(&body, b);
        let others = bodies.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| b.1[side]).filter(is_other).collect();
        let weight = Need::of(f).weight();
        names.push(Name { text: t.node, from: t.position, angle: t.angle.0, is_back, boxes, small, own, body, alike, others, near, weight });
    }
    // Of two that are in each other's way at the end, the first one is hidden.
    names.sort_by(|a, b| a.weight.total_cmp(&b.weight));

    let on_board = |r: &Rect| !edge.is_good || corners(r).iter().all(|&c| edge.area.contains(c));
    let choices: Vec<Vec<Choice>> = names.par_iter().map(|n| choices(n, &on_board)).collect();
    let mut places = choose(&names, &choices);
    if is_last {
        rescue(&names, &choices, &mut places);
    }
    let shown = |i: usize| choices[i][places[i]].room.grown(CLOSE / 2);
    let mut bad = vec![false; names.len()];
    for i in 0..names.len() {
        let own = shown(i);
        bad[i] = choices[i][places[i]].is_bad
            || (0..names.len()).any(|j| j != i && !(bad[j] && j < i) && names[j].is_back == names[i].is_back && common(&own, &shown(j)) > 0.0);
    }
    names.iter().zip(bad).enumerate().map(|(i, (n, hide))| {
        let Choice { at, turned, .. } = choices[i][places[i]];
        let turn = Angle((turned % 2) as f64 * 90.0 - n.angle).normalized();
        let size = n.small.filter(|_| turned >= 2 && !hide);
        Label { text: n.text, from: n.from, to: at, turn, size, hide }
    }).filter(|l| l.from != l.to || l.turn.0 != 0.0 || l.size.is_some() || l.hide).collect()
}

/// A place for a name, and what it costs whatever the other names do.
#[derive(Clone, Copy)]
struct Choice {
    at: Pt,
    turned: usize,
    cost: f64,
    /// Around the letters, and with the space to the next word.
    room: Rect,
    apart: Rect,
    /// Something is there that a check would find, and that nobody can read the name on.
    is_bad: bool,
    weight: f64,
}

/// All places for a name, the best first.
fn choices(me: &Name, on_board: &dyn Fn(&Rect) -> bool) -> Vec<Choice> {
    let choice = |(at, turned, extra): (Pt, usize, f64)| {
        let room = shifted(&me.boxes[turned], at);
        let grown = room.grown(GAP / 2);
        let by = if turned % 2 == 0 { pt(WORD, 0) } else { pt(0, WORD) };
        // The things around have half the gap already.
        let shown = room.grown(CLOSE - GAP / 2);
        let mut cost = extra;
        let mut is_bad = !on_board(&shown);
        for (t, dear) in &me.near {
            let price = dear * clash(&room, t);
            cost += if *dear == ON_OWN { price.min(ON_LARGE) } else { price };
            is_bad |= *dear >= ON_LINE && common(&shown, t) > 0.0;
        }
        if !on_board(&grown) {
            cost += OFF_BOARD * square(room);
        }
        let own = gap(&room, &me.body);
        cost += FAR * (own - FAR_FROM).max(0.0);
        if me.alike.iter().any(|b| seems_of(&room, &me.body, b)) {
            cost += MISTAKEN;
        } else if own > 0.0 && me.alike.iter().any(|b| gap(&room, b) < own) {
            cost += NEARER;
        } else if own > 0.0 && me.others.iter().any(|b| gap(&room, b) < own) {
            cost += CARELESS;
        }
        cost += if is_bad { LOST * me.weight } else { 0.0 };
        Choice { at, turned, cost, room, apart: Rect { min: grown.min - by, max: grown.max + by }, is_bad, weight: me.weight }
    };
    let mut out: Vec<Choice> = places(me).into_iter().map(choice).collect();
    out.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    out
}

/// What two names cost that are in each other's way.
fn between(a: &Choice, b: &Choice) -> f64 {
    if !a.apart.touches(&b.apart) {
        return 0.0;
    }
    let area = clash(&a.room, &b.apart).max(clash(&b.room, &a.apart));
    let is_lost = common(&a.room.grown(CLOSE / 2), &b.room.grown(CLOSE / 2)) > 0.0;
    ON_NAME * area + if is_lost { LOST * a.weight.min(b.weight) } else { 0.0 }
}

/// Finds a place for names that have none yet, wherever that is. Up to so many others move for it.
fn rescue(names: &[Name], choices: &[Vec<Choice>], places: &mut [usize]) {
    const OTHERS: usize = 2;
    // Only these can ever be in each other's way.
    let reach: Vec<Rect> = choices.iter().map(|all| all.iter().fold(Rect::EMPTY, |r, c| r.union(c.apart))).collect();
    let near: Vec<Vec<usize>> = (0..names.len()).into_par_iter().map(|i| {
        (0..names.len()).filter(|&j| j != i && names[j].is_back == names[i].is_back && reach[j].touches(&reach[i])).collect()
    }).collect();
    // What a name costs at a place, with where the others are.
    let cost = |places: &[usize], i: usize, k: usize| {
        choices[i][k].cost + near[i].iter().map(|&j| between(&choices[i][k], &choices[j][places[j]])).sum::<f64>()
    };
    let is_lost = |places: &[usize], i: usize| cost(places, i, places[i]) >= LOST && {
        let own = choices[i][places[i]];
        own.is_bad || near[i].iter().any(|&j| between(&own, &choices[j][places[j]]) >= LOST)
    };
    for i in 0..names.len() {
        if !is_lost(places, i) {
            continue;
        }
        let mut best: Option<(f64, Vec<(usize, usize)>)> = None;
        for (k, own) in choices[i].iter().enumerate().filter(|c| !c.1.is_bad) {
            if best.as_ref().is_some_and(|b| own.cost >= b.0) {
                break;
            }
            let in_way: Vec<usize> = near[i].iter().copied().filter(|&j| between(own, &choices[j][places[j]]) > 0.0).collect();
            if in_way.len() > OTHERS {
                continue;
            }
            let mut now = places.to_vec();
            now[i] = k;
            let mut more = own.cost;
            for &j in &in_way {
                let before = choices[j][places[j]].cost;
                let found = (0..choices[j].len()).take(CHOICES).map(|l| (cost(&now, j, l), l)).min_by(|a, b| a.0.total_cmp(&b.0));
                let Some((after, l)) = found else { continue };
                now[j] = l;
                more += after - before;
            }
            let is_good = !is_lost(&now, i) && in_way.iter().all(|&j| !is_lost(&now, j));
            if is_good && best.as_ref().is_none_or(|b| more < b.0) {
                best = Some((more, std::iter::once(i).chain(in_way).map(|j| (j, now[j])).collect()));
            }
        }
        for (j, k) in best.map(|b| b.1).unwrap_or_default() {
            places[j] = k;
        }
    }
}

/// Picks a place for each name so that all together cost the least. Where names crowd, a good place for one
/// often needs that others make way, so changes that cost more are kept at first too.
fn choose(names: &[Name], choices: &[Vec<Choice>]) -> Vec<usize> {
    let count = names.len();
    let reach: Vec<Rect> = choices.iter().map(|all| all.iter().take(CHOICES).fold(Rect::EMPTY, |r, c| r.union(c.apart))).collect();
    let near: Vec<Vec<u32>> = (0..count).map(|i| {
        let is_near = |&j: &usize| j != i && names[j].is_back == names[i].is_back && reach[j].touches(&reach[i]);
        (0..count).filter(is_near).map(|j| j as u32).collect()
    }).collect();
    let mut places = vec![0; count];
    let cost = |places: &[usize], i: usize, k: usize| {
        let own = &choices[i][k];
        own.cost + near[i].iter().map(|&j| between(own, &choices[j as usize][places[j as usize]])).sum::<f64>()
    };
    // Names alone in their room have the best place already.
    let crowded: Vec<usize> = (0..count).filter(|&i| cost(&places, i, 0) > choices[i][0].cost).collect();
    if !crowded.is_empty() {
        let mut random = Random::new(1);
        let tries = TRIES * count;
        for t in 0..tries {
            let heat = HOT * (COLD / HOT).powf(t as f64 / tries as f64);
            let i = random.below(count);
            // Mostly one of the good ones.
            let all = choices[i].len().min(CHOICES);
            let among = if random.below(3) == 0 { all } else { all.min(24) };
            let k = random.below(among);
            if k != places[i] && cost(&places, i, k) - cost(&places, i, places[i]) <= -heat * random.part().max(1e-300).ln() {
                places[i] = k;
            }
        }
    }
    for _ in 0..ROUNDS {
        let mut is_changed = false;
        for i in 0..count {
            let best = (0..choices[i].len().min(CHOICES)).map(|k| (cost(&places, i, k), k)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((new, k)) = best.filter(|b| b.1 != places[i] && b.0 < cost(&places, i, places[i]) - 1e-9) {
                debug_assert!(new.is_finite());
                places[i] = k;
                is_changed = true;
            }
        }
        if !is_changed {
            break;
        }
    }
    places
}

/// Places around a part and on it, each with what it costs by itself.
fn places(me: &Name) -> Vec<(Pt, usize, f64)> {
    let mut out = Vec::new();
    let own = &me.own;
    let center = crate::state::middle(own);
    let sizes = if me.small.is_some() { 4 } else { 2 };
    for (turned, b) in me.boxes[..sizes].iter().enumerate() {
        let half = crate::state::middle(b);
        // Upright names are harder to read.
        let upright = (turned % 2) as f64 * 0.3 + (turned / 2) as f64 * SMALLER;
        out.push((center - half, turned, 0.8 + upright));
        for row in 0..ROWS {
            let away = GAP + row * ROW;
            let cost = upright + f64::from(away) / f64::from(MM);
            let (left, right) = (own.min.x - away - b.max.x, own.max.x + away - b.min.x);
            let (above, below) = (own.min.y - away - b.max.y, own.max.y + away - b.min.y);
            // In the middle of a side, in line with its ends, between those, and half past the ends.
            let along_side = |middle: Nm, first: Nm, last: Nm| {
                let (a, b) = (middle / 2 + first / 2, middle / 2 + last / 2);
                // Beside large parts that would be far away, where nobody looks for it.
                let past = ((a - first).abs()).min(PAST) * (a - first).signum();
                let ends = (first - past, last + past);
                let step = |k: i32| (ends.0 + ((i64::from(ends.1) - i64::from(ends.0)) * i64::from(k) / 10) as Nm, 0.25);
                [(middle, 0.0), (first, 0.1), (last, 0.1), (a, 0.15), (b, 0.15), (ends.0, 0.3), (ends.1, 0.3)].into_iter().chain((1..10).map(step)).collect::<Vec<_>>()
            };
            let across = along_side(center.x - half.x, own.min.x - b.min.x, own.max.x - b.max.x);
            let along = along_side(center.y - half.y, own.min.y - b.min.y, own.max.y - b.max.y);
            out.extend(across.iter().flat_map(|&(x, more)| [(pt(x, above), turned, cost + more), (pt(x, below), turned, cost + more + 0.05)]));
            out.extend(along.iter().flat_map(|&(y, more)| [(pt(right, y), turned, cost + more + 0.1), (pt(left, y), turned, cost + more + 0.15)]));
        }
    }
    out
}

/// Moves the names on the board that they were found for.
pub fn apply(labels: &[Label], e: &mut Edit) -> Result<(), EditError> {
    for l in labels {
        if l.turn.0 != 0.0 {
            e.rotate(&[l.text], l.from, l.turn)?;
        }
        if l.to != l.from {
            e.translate(&[l.text], l.to - l.from)?;
        }
        if let Some((size, thickness)) = l.size {
            e.set_text_size(l.text, size, thickness)?;
        }
        if l.hide {
            e.hide_text(l.text)?;
        }
    }
    Ok(())
}
