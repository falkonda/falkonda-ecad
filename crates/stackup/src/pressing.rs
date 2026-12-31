//! How often a board has to be pressed for its blind and buried holes, and whether that can be done.
//!
//! A hole that a drill makes only goes through all of what lies under the drill. So a hole that ends inside
//! the board is drilled while only those layers are pressed together, and the others come on top later.
//! A laser stops at the copper it meets, but it needs the layer it starts on to be the outer one at that
//! time. What can be made that way is always packs of layers inside of other packs. Two packs that share
//! a layer, but neither of which holds the other, can't be made.

use ecad_board::{Board, Layer, ViaKind};
use ecad_geom::{Nm, Pt, format_mm};
use ecad_sexpr::NodeId;
use ecad_shape::Stack;
use std::collections::HashSet;

/// Layers that are pressed together, counted from 0 at the front. Both ends belong to it.
type Pack = (usize, usize);

/// Holes between the same two layers.
#[derive(Clone, PartialEq, Debug)]
pub struct Holes {
    /// First and last copper layer, counted from 0 at the front.
    pub span: Pack,
    /// Made by a laser and not with a drill.
    pub is_laser: bool,
    /// The vias, by where the file describes them, and where they are.
    pub vias: Vec<(NodeId, Pt)>,
    /// How deep they go below the copper they start on, if the stack of the board says so.
    pub depth: Nm,
    /// The narrowest of them.
    pub width: Nm,
}

/// What it takes to make the holes of a board.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Pressing {
    /// Copper layers from the front to the back.
    pub layers: Vec<Layer>,
    /// Holes that don't go through the whole board, from the front to the back.
    pub holes: Vec<Holes>,
    /// How often the board is pressed one after another. One is what every board of four layers or more takes.
    pub presses: usize,
    /// Kinds of holes that can't be on one board, as places in `holes`.
    pub conflicts: Vec<(usize, usize)>,
}

fn holds(outer: Pack, inner: Pack) -> bool {
    outer.0 <= inner.0 && inner.1 <= outer.1
}

fn fits(a: Pack, b: Pack) -> bool {
    a.1 < b.0 || b.1 < a.0 || holds(a, b) || holds(b, a)
}

/// The packs in which a laser could make a hole, the usual one first: a board grows by the same number of
/// layers on both sides.
fn packs_for_laser((a, b): Pack, layers: usize) -> Vec<Pack> {
    let last = layers - 1;
    let from_front = (b..=last).map(|end| (a, end));
    let from_back = (0..=a).map(|start| (start, b));
    let mut all: Vec<Pack> = from_front.chain(from_back).collect();
    all.sort_by_key(|&(a, b)| ((a + b).abs_diff(last), std::cmp::Reverse(b - a), a));
    all
}

/// How often is pressed one after another, up to the whole board. `cores` tells which two neighbours come as
/// one sheet that is hard already.
fn rounds(packs: &[Pack], cores: &[bool]) -> usize {
    let mut packs = packs.to_vec();
    packs.sort_by_key(|p| p.1 - p.0);
    packs.dedup();
    let mut depth: Vec<usize> = Vec::new();
    for (i, &(a, b)) in packs.iter().enumerate() {
        let inside = (0..i).filter(|&j| packs[j] != packs[i] && holds(packs[i], packs[j]));
        let before = inside.map(|j| depth[j]).max().unwrap_or(0);
        let is_sheet = b == a + 1 && cores.get(a).copied().unwrap_or(false);
        depth.push(before + usize::from(!is_sheet));
    }
    depth.into_iter().max().unwrap_or(0)
}

impl Pressing {
    pub fn of(board: &Board) -> Pressing {
        let stack = Stack::new(board);
        let mut layers: Vec<Layer> = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
        layers.sort_by_key(|l| l.copper_depth());
        if layers.len() < 2 {
            return Pressing { layers, presses: 1, ..Pressing::default() };
        }
        let mut holes: Vec<Holes> = Vec::new();
        for v in board.vias.iter().filter(|v| v.kind != ViaKind::Through && v.drill > 0) {
            let place = |l| layers.iter().position(|&m| m == l);
            let (Some(a), Some(b)) = (place(v.top), place(v.bottom)) else { continue };
            let (span, is_laser) = ((a.min(b), a.max(b)), v.kind == ViaKind::Micro);
            if a == b || span == (0, layers.len() - 1) {
                continue;
            }
            match holes.iter_mut().find(|h| h.span == span && h.is_laser == is_laser) {
                Some(h) => {
                    h.vias.push((v.node, v.position));
                    h.width = h.width.min(v.drill);
                }
                None => {
                    let depth = stack.between(layers[span.0], layers[span.1]);
                    holes.push(Holes { span, is_laser, vias: vec![(v.node, v.position)], depth, width: v.drill });
                }
            }
        }
        holes.sort_by_key(|h| (h.span, h.is_laser));
        let place = |l: Layer| stack.levels.iter().position(|level| level.layer == Some(l));
        let core = |pair: &[Layer]| {
            let (Some(a), Some(b)) = (place(pair[0]), place(pair[1])) else { return false };
            let mut between = stack.levels[a.min(b)..a.max(b)].iter().skip(1).peekable();
            between.peek().is_some() && between.all(|l| l.is_core)
        };
        let cores: Vec<bool> = layers.windows(2).map(core).collect();
        Pressing::plan(layers, holes, &cores)
    }

    fn plan(layers: Vec<Layer>, holes: Vec<Holes>, cores: &[bool]) -> Pressing {
        let whole = (0, layers.len() - 1);
        let mut packs: Vec<(Pack, Option<usize>)> = vec![(whole, None)];
        let mut conflicts = Vec::new();
        // A drill has no choice, so those come first.
        let drilled = (0..holes.len()).filter(|&i| !holes[i].is_laser);
        let mut lasers: Vec<usize> = (0..holes.len()).filter(|&i| holes[i].is_laser).collect();
        // Those near the outside belong to larger packs.
        lasers.sort_by_key(|&i| (holes[i].span.0.min(whole.1 - holes[i].span.1), i));
        for i in drilled.chain(lasers) {
            let options = if holes[i].is_laser {
                packs_for_laser(holes[i].span, layers.len())
            } else {
                vec![holes[i].span]
            };
            let clash = |p: Pack| packs.iter().find(|(q, _)| !fits(p, *q)).map(|(_, by)| *by);
            let with = |p: Pack| rounds(&packs.iter().map(|q| q.0).chain([p]).collect::<Vec<_>>(), cores);
            let possible = options.iter().copied().filter(|&p| clash(p).is_none());
            match possible.min_by_key(|&p| with(p)) {
                Some(p) => packs.push((p, Some(i))),
                None => {
                    if let Some(j) = options.first().and_then(|&p| clash(p)).flatten() {
                        conflicts.push((i.min(j), i.max(j)));
                    }
                }
            }
        }
        conflicts.sort_unstable();
        let presses = rounds(&packs.iter().map(|p| p.0).collect::<Vec<_>>(), cores).max(1);
        Pressing { layers, holes, presses, conflicts }
    }

    /// Whether all holes go through the whole board.
    pub fn is_plain(&self) -> bool {
        self.holes.is_empty()
    }

    /// `1 to 2`, with the layers counted from 1 at the front as board houses do.
    pub fn span(&self, holes: usize) -> String {
        let (a, b) = self.holes[holes].span;
        format!("{} to {}", a + 1, b + 1)
    }

    /// Whether laser holes stand on top of each other.
    fn is_stacked(&self) -> bool {
        let lasers = || self.holes.iter().filter(|h| h.is_laser);
        let mut places = HashSet::new();
        lasers().any(|h| lasers().filter(|o| o.span.0 == h.span.1).any(|below| {
            places.clear();
            places.extend(below.vias.iter().map(|v| v.1));
            h.vias.iter().any(|v| places.contains(&v.1))
        }))
    }

    /// What a board house has to do for the holes that end inside the board. None if there are none.
    pub fn says(&self) -> Option<String> {
        if self.is_plain() {
            return None;
        }
        let kind = |laser: bool| {
            let spans = (0..self.holes.len()).filter(|&i| self.holes[i].is_laser == laser);
            let spans: Vec<String> = spans.map(|i| self.span(i)).collect();
            (!spans.is_empty()).then(|| {
                let how = if laser { "Laser holes" } else { "Drilled holes" };
                format!("{how} between layers {}", listed(&spans))
            })
        };
        let mut out: Vec<String> = [true, false].into_iter().filter_map(kind).collect();
        if self.is_stacked() {
            out.push("Laser holes that stand on others are filled with copper".to_owned());
        }
        if self.conflicts.is_empty() {
            out.push(match self.presses {
                1 => "The board is still pressed only once, with one more step for each kind of hole".to_owned(),
                n => format!("The board is pressed {n} times instead of once, which costs more and takes longer"),
            });
        }
        Some(out.join(". "))
    }

    /// How much more such a board costs than one with normal vias, very roughly. Only for what a maker has published:
    /// laser holes with one or two more rounds of pressing. The figures are in `docs/notes/short-vias.md`.
    pub fn price(&self) -> Option<String> {
        if !self.conflicts.is_empty() || !self.holes.iter().any(|h| h.is_laser) {
            return None;
        }
        let more = match self.presses {
            1 => "costs up to about a third more",
            2 => "costs roughly a third to a half more",
            3 => "costs roughly twice as much",
            _ => return None,
        };
        Some(format!("In small numbers such a board {more} than one with normal vias. Only a quote tells exactly"))
    }

    /// What the holes ask of the factory, and roughly what that costs.
    pub fn says_with_price(&self) -> Option<String> {
        let says = self.says()?;
        Some(self.price().map_or(says.clone(), |p| format!("{says}. {p}")))
    }

    /// Why the board can't be made as it is, with the vias to change.
    pub fn faults(&self) -> Vec<(String, Vec<NodeId>)> {
        let nodes = |h: &Holes| h.vias.iter().map(|v| v.0).collect();
        let pairs = self.conflicts.iter().map(|&(a, b)| {
            let text = format!(
                "Vias between layers {} and vias between layers {} can't be on one board: the layers of one would \
                 have to be pressed together before those of the other",
                self.span(a),
                self.span(b)
            );
            // Those that are fewer are easier to change.
            let (a, b) = (&self.holes[a], &self.holes[b]);
            (text, nodes(if a.vias.len() <= b.vias.len() { a } else { b }))
        });
        let is_deep = |i: &usize| self.holes[*i].is_laser && self.holes[*i].depth > self.holes[*i].width;
        let deep = (0..self.holes.len()).filter(is_deep).map(|i| {
            let h = &self.holes[i];
            let text = format!(
                "The laser vias between layers {} are {} mm deep but only {} mm wide. A laser hole can't be deeper \
                 than wide: take a stack with less between these layers",
                self.span(i),
                rounded(h.depth),
                format_mm(h.width)
            );
            (text, nodes(h))
        });
        pairs.chain(deep).collect()
    }
}

/// A kind of via that ends inside the board and that a factory makes without much ado.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ShortVia {
    pub kind: ViaKind,
    pub top: Layer,
    pub bottom: Layer,
    /// The smallest hole and copper around it that are easy to make. Rules of the board may ask for more.
    pub drill: Nm,
    pub diameter: Nm,
}

/// The usual laser hole, how its width grows, and what all short vias need around the hole, all from
/// jlcpcb.com/help/article/hdi-pcb-capabilities-faq, December 2026.
const LASER: Nm = 100_000;
const STEP: Nm = 25_000;
const RING: Nm = 150_000;
/// A drill of 0.2 mm costs nothing more at most makers.
const DRILL: Nm = 200_000;

/// The short vias that a router may use on this board, which all go together: laser holes from both outsides
/// to the next layer, drilled holes through all layers between, and laser holes one layer further in, which are made
/// when those between are pressed together and drilled anyway. The drilled ones only join what lies between all laser holes. Empty if the board has only two layers
/// or no laser gets through its outer sheets; [`for_lasers`](crate::for_lasers) then has another stack.
pub fn short_vias(board: &Board) -> Vec<ShortVia> {
    let stack = Stack::new(board);
    let mut layers: Vec<Layer> = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
    layers.sort_by_key(|l| l.copper_depth());
    let [front, below, .., above, back] = layers[..] else { return Vec::new() };
    let laser = |top: Layer, bottom: Layer| {
        let drill = ((stack.between(top, bottom) + STEP - 1) / STEP * STEP).max(LASER);
        let via = ShortVia { kind: ViaKind::Micro, top, bottom, drill, diameter: drill + RING };
        stack.suits_laser(top, bottom).then_some(via)
    };
    let (Some(first), Some(last)) = (laser(front, below), laser(above, back)) else { return Vec::new() };
    let inside = |top, bottom| ShortVia { kind: ViaKind::Buried, top, bottom, drill: DRILL, diameter: DRILL + RING };
    if let [_, a, b, .., c, d, _] = layers[..]
        && let (Some(second), Some(third)) = (laser(a, b), laser(c, d))
    {
        // What is left between them is pressed before, so it can be drilled then. Such a hole leaves the layers free where the
        // laser holes stand close to each other.
        return vec![first, inside(b, c), last, second, third];
    }
    let mut all = vec![first, inside(below, above), last];
    if let [_, a, b, .., c, d, _] = layers[..] {
        all.extend([laser(a, b), laser(c, d)].into_iter().flatten());
    }
    all
}

fn rounded(length: Nm) -> String {
    format_mm((length + 5_000) / 10_000 * 10_000)
}

fn listed(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_router_may_use_what_a_laser_gets_through() {
        let board = Board::parse(ecad_board::BLANK).unwrap();
        assert_eq!(short_vias(&board), []);
        let choice = |layers| {
            crate::offer(&board, &ecad_roles::Roles::of(&board)).with(layers)
        };
        for layers in [4, 6, 8] {
            let usual = crate::with_layers(&board, &choice(layers));
            let thin = crate::for_lasers(&usual).unwrap();
            let vias = short_vias(&crate::with_layers(&board, &thin));
            assert_eq!(vias.len(), 3, "{layers}");
            assert_eq!(vias[1].kind, ViaKind::Buried);
            assert!(vias[0].drill <= 125_000 && vias[0].diameter == vias[0].drill + RING);
        }
        // A soft sheet below the first one takes a laser, too, before the outer layers come on.
        let usual = crate::with_layers(&board, &crate::for_lasers(&crate::with_layers(&board, &choice(6))).unwrap());
        let text = usual.doc.write(Default::default()).replace("(type \"core\")", "(type \"prepreg\")").replace("(thickness 0.55)", "(thickness 0.1)");
        let vias = short_vias(&Board::parse(text).unwrap());
        assert_eq!(vias.len(), 5);
        assert!(vias[3..].iter().all(|v| v.kind == ViaKind::Micro));
        assert_eq!((vias[3].bottom, vias[4].top), (vias[1].top, vias[1].bottom), "the drilled holes begin where the laser holes end");
        // What is usual for four layers is too thick outside.
        assert_eq!(short_vias(&crate::with_layers(&board, &choice(4))), []);
    }

    /// How often a board is pressed, and which holes don't go together. `true` is a laser.
    fn plan(layers: usize, cores: &[usize], holes: &[(usize, usize, bool)]) -> (usize, Vec<(usize, usize)>) {
        let names = std::iter::once(Layer::F_CU).chain((1..layers - 1).filter_map(|n| Layer::from_name(&format!("In{n}.Cu"))));
        let names: Vec<Layer> = names.chain([Layer::B_CU]).collect();
        assert_eq!(names.len(), layers);
        let holes = holes.iter().map(|&(a, b, is_laser)| Holes { span: (a - 1, b - 1), is_laser, vias: Vec::new(), depth: 0, width: 0 });
        let cores: Vec<bool> = (1..layers).map(|i| cores.contains(&i)).collect();
        let found = Pressing::plan(names, holes.collect(), &cores);
        (found.presses, found.conflicts)
    }

    #[test]
    fn a_price_only_where_one_is_known() {
        let hole = |is_laser| Holes { span: (0, 1), is_laser, vias: Vec::new(), depth: 0, width: 0 };
        let with = |presses, holes: Vec<Holes>| Pressing { holes, presses, ..Pressing::default() }.price();
        assert_eq!(with(1, vec![]), None);
        assert_eq!(with(2, vec![hole(false)]), None);
        assert!(with(1, vec![hole(true)]).unwrap().contains("up to about a third"));
        assert!(with(2, vec![hole(true)]).unwrap().contains("a third to a half"));
        assert!(with(3, vec![hole(true)]).unwrap().contains("twice"));
        assert_eq!(with(4, vec![hole(true)]), None);
    }

    #[test]
    fn usual_boards() {
        assert_eq!(plan(4, &[2], &[]), (1, vec![]));
        // Lasers from both outsides, and a drill through the sheet in the middle.
        assert_eq!(plan(4, &[2], &[(1, 2, true), (2, 3, false), (3, 4, true)]), (1, vec![]));
        // One layer more on both sides: 1+4+1.
        assert_eq!(plan(6, &[2, 4], &[(1, 2, true), (2, 5, false), (5, 6, true)]), (2, vec![]));
        // 2+4+2.
        let two = [(1, 2, true), (2, 3, true), (3, 6, false), (6, 7, true), (7, 8, true)];
        assert_eq!(plan(8, &[4], &two), (3, vec![]));
        // Laser holes one after another down to the middle: each layer is pressed by itself.
        assert_eq!(plan(8, &[4], &[(1, 2, true), (2, 3, true), (3, 4, true)]), (3, vec![]));
    }

    #[test]
    fn drills_from_the_outside() {
        // The two outer layers have to be a sheet, else they are pressed before.
        assert_eq!(plan(4, &[1, 3], &[(1, 2, false)]), (1, vec![]));
        assert_eq!(plan(4, &[2], &[(1, 2, false)]), (2, vec![]));
        assert_eq!(plan(6, &[2, 4], &[(1, 3, false), (4, 6, false)]), (2, vec![]));
    }

    #[test]
    fn what_nobody_can_make() {
        assert_eq!(plan(4, &[2], &[(1, 3, false), (2, 4, false)]).1, [(0, 1)]);
        assert_eq!(plan(4, &[2], &[(1, 2, false), (2, 3, false)]).1, [(0, 1)]);
        // With a laser instead of one of the drills it works.
        assert_eq!(plan(4, &[2], &[(1, 2, true), (2, 3, false)]).1, []);
        // The laser starts on layer 3 before the first ones are pressed on it.
        assert_eq!(plan(6, &[2, 4], &[(1, 3, false), (2, 3, true)]).1, []);
        // Neither layer 2 nor layer 3 is outside at any time.
        assert_eq!(plan(6, &[2, 4], &[(1, 2, false), (2, 3, true), (3, 4, false)]).1, [(0, 1)]);
        // Not the usual pack, but another one: the layers 1 and 2 and those below by themselves.
        assert_eq!(plan(6, &[2, 4], &[(2, 3, true), (4, 6, false)]).1, []);
    }
}
