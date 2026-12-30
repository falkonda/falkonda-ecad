//! Whether copper keeps its distance, exactly. The squares of [`crate::bits`] only say where it is worth looking.

use crate::lay::{Motion, Nets};
use crate::take::{Layout, MAX_ERROR};
use crate::wiring::{Circuit, Wiring};
use ecad_board::{Board, Footprint, Layer, NetId};
use ecad_geom::{Nm, Rect, pt};
use ecad_rules::{Item, Rules, Size};
use ecad_sexpr::NodeId;
use ecad_shape::item::{Outlines, drawing};
use ecad_shape::{Places, Shape, Tree};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Rounding may take this much.
const SLACK: Nm = 1_000;

/// Copper somewhere: its layer, its net, and whether it is near to the edge where the circuit is finished too.
#[derive(Clone)]
pub(crate) struct Piece {
    layer: Layer,
    net: NetId,
    at_edge: bool,
    bounds: Rect,
    shape: Shape,
}

/// The copper of the finished circuit, each with what it is: a pad, or the node of a track or via.
pub(crate) struct Own {
    pads: Vec<(usize, usize, Layer, Shape, bool)>,
    /// Drawings and words of copper that belong to it.
    drawn: Vec<(Layer, Shape, bool)>,
    /// With the run that it belongs to.
    copper: Vec<(usize, NodeId, Layer, Shape, bool)>,
    /// The net of each pad and of each piece of copper, and the clearance of each net, on the board of the circuit.
    nets: (Vec<NetId>, Vec<NetId>),
    gaps: Vec<Nm>,
}

/// The clearance of each net.
fn gaps(board: &Board, rules: &Rules) -> Vec<Nm> {
    let gap = |n: usize| rules.net_class(NetId(n as u32)).get(Size::Clearance).unwrap_or(200_000).max(rules.settings.setup.clearance);
    (0..board.nets.len()).map(gap).collect()
}

/// How far apart things of these two nets are to be.
fn between(gaps: &[Nm], a: NetId, b: NetId) -> Nm {
    let gap = |n: NetId| gaps.get(n.0 as usize).copied().unwrap_or(200_000);
    (gap(a).max(gap(b)) - SLACK).max(0)
}

/// A copy, and the way to where it is laid.
#[derive(Clone, Copy)]
pub(crate) struct Laying<'l, 'a> {
    pub from: &'l Wiring<'a>,
    pub layout: &'l Layout,
    pub to: &'l Wiring<'a>,
    pub copy: &'l Circuit,
    pub nets: &'l Nets,
}

fn edges(board: &Board) -> Vec<Shape> {
    let own = board.shapes.iter().chain(board.footprints.iter().flat_map(|f| &f.shapes));
    own.filter(|s| s.layers.contains(Layer::EDGE)).flat_map(|s| drawing(&s.geometry, 0, false, MAX_ERROR)).collect()
}

fn edge_gap(rules: &Rules) -> Nm {
    (rules.settings.setup.edge_clearance - SLACK).max(0)
}

impl Own {
    pub fn new(from: &Wiring, layout: &Layout) -> Own {
        let board = from.board;
        let outlines = Outlines::without_rules(board, MAX_ERROR);
        let edges = edges(board);
        let tree = Tree::new(&edges.iter().map(Shape::bounds).collect::<Vec<_>>());
        let rules = Rules::load(board, &Places::new(board));
        let gap = edge_gap(&rules);
        let at_edge = |s: &Shape| tree.find(&s.bounds().grown(gap)).into_iter().any(|i| edges[i].touches(s, gap));
        let (mut pads, mut copper, mut nets) = (Vec::new(), Vec::new(), (Vec::new(), Vec::new()));
        for (slot, &p) in layout.parts.iter().enumerate() {
            let f = &board.footprints[p];
            for (k, pad) in f.pads.iter().enumerate() {
                for l in pad.layers.iter().filter(|l| l.is_copper()) {
                    let shape = outlines.shape(Item::Pad(f, pad), l);
                    if !shape.is_empty() {
                        pads.push((slot, k, l, shape.clone(), at_edge(&shape)));
                        nets.0.push(pad.net);
                    }
                }
            }
        }
        let all = layout.runs.iter().enumerate().flat_map(|(i, r)| r.copper.iter().map(move |c| (c.node, (i, c.cut))));
        let cuts: HashMap<NodeId, _> = all.collect();
        for t in &board.tracks {
            if let Some((run, cut)) = cuts.get(&t.node) {
                let shape = cut.map_or_else(|| outlines.shape(Item::Track(t), t.layer), |(a, b)| Shape::track(a, b, t.width));
                copper.push((*run, t.node, t.layer, shape.clone(), at_edge(&shape)));
                nets.1.push(t.net);
            }
        }
        for (v, run) in board.vias.iter().filter_map(|v| Some((v, cuts.get(&v.node)?.0))) {
            for l in v.layers().iter().filter(|l| l.is_copper()) {
                let shape = outlines.shape(Item::Via(v), l);
                copper.push((run, v.node, l, shape.clone(), at_edge(&shape)));
                nets.1.push(v.net);
            }
        }
        let prints: HashSet<NodeId> = layout.prints.iter().copied().collect();
        let mut drawn = Vec::new();
        for layer in board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper() && !prints.is_empty()) {
            for item in outlines.on(layer).filter(|i| i.node().is_some_and(|n| prints.contains(&n)) && self::drawn(&outlines, *i, layer).is_some()) {
                let shape = outlines.shape(item, layer);
                drawn.push((layer, shape.clone(), at_edge(&shape)));
            }
        }
        Own { pads, drawn, copper, nets, gaps: gaps(board, &rules) }
    }

    /// The runs that are too near to others of the same circuit in this copy, as its nets need wider gaps than those
    /// of the finished one.
    pub fn too_tight(&self, there: &Fixed, l: Laying) -> HashSet<usize> {
        let pad_net = |(slot, k, ..): &(usize, usize, Layer, Shape, bool)| {
            let there = &l.to.board.footprints[l.copy.parts[*slot]?];
            crate::lay::pad_net(&l.from.board.footprints[l.layout.parts[*slot]], *k, there)
        };
        // The run, the net here and there, the layer and the shape.
        let pads = self.pads.iter().zip(&self.nets.0).filter_map(|(p, &net)| Some((None, net, pad_net(p)?, p.2, &p.3)));
        let copper = self.copper.iter().zip(&self.nets.1).filter_map(|(c, &net)| Some((Some(c.0), net, *l.nets.of.get(&c.1)?, c.2, &c.3)));
        let all: Vec<(Option<usize>, NetId, NetId, Layer, &Shape)> = pads.chain(copper).collect();
        let is_wider = |net: NetId, new: NetId| between(&there.gaps, new, new) > between(&self.gaps, net, net);
        if !all.iter().any(|a| is_wider(a.1, a.2)) {
            return HashSet::new();
        }
        let tree = Tree::new(&all.iter().map(|a| a.4.bounds()).collect::<Vec<_>>());
        let mut out: HashSet<usize> = HashSet::new();
        for a in &all {
            let Some(run) = a.0.filter(|r| !out.contains(r)) else { continue };
            let is_hit = |i: usize| {
                let b = all[i];
                let (gap, old) = (between(&there.gaps, a.2, b.2), between(&self.gaps, a.1, b.1));
                let is_other = a.3 == b.3 && a.1 != b.1 && a.2 != b.2 && b.0.is_none_or(|r| !out.contains(&r));
                is_other && gap > old && a.4.touches(b.4, gap) && !a.4.touches(b.4, old)
            };
            if tree.find(&a.4.bounds().grown(there.widest)).into_iter().any(is_hit) {
                out.insert(run);
            }
        }
        out
    }

    /// Where it lies once it is laid for a copy.
    pub fn at(&self, motion: &Motion, l: Laying) -> Vec<Piece> {
        let mut out = self.pads_at(motion, l);
        out.extend(self.runs_at(motion, l).map(|(_, p)| p));
        out
    }

    /// Its pads, and what is drawn in copper.
    pub fn pads_at(&self, motion: &Motion, l: Laying) -> Vec<Piece> {
        let pads = self.pads.iter().filter_map(|(slot, k, layer, shape, at_edge)| {
            let there = &l.to.board.footprints[l.copy.parts[*slot]?];
            let net = crate::lay::pad_net(&l.from.board.footprints[l.layout.parts[*slot]], *k, there)?;
            Some(piece(motion, l.to.board, *layer, net, shape, *at_edge))
        });
        let drawn = self.drawn.iter().map(|(layer, shape, at_edge)| piece(motion, l.to.board, *layer, NetId::NONE, shape, *at_edge));
        pads.chain(drawn).collect()
    }

    /// Its tracks and vias, each with its run.
    pub fn runs_at<'s>(&'s self, motion: &'s Motion, l: Laying<'s, '_>) -> impl Iterator<Item = (usize, Piece)> + 's {
        let (nets, board) = (l.nets, l.to.board);
        self.copper.iter().filter_map(move |(run, node, layer, shape, at_edge)| {
            Some((*run, piece(motion, board, *layer, *nets.of.get(node)?, shape, *at_edge)))
        })
    }
}

fn piece(motion: &Motion, to: &Board, layer: Layer, net: NetId, shape: &Shape, at_edge: bool) -> Piece {
    let middle = if motion.is_flipped { pt(motion.from.x, -motion.from.y) } else { pt(-motion.from.x, -motion.from.y) };
    let by = middle.rotated(motion.turn) + motion.to;
    let (layer, shape) = if motion.is_flipped { (to.opposite(layer), shape.mirrored()) } else { (layer, shape.clone()) };
    let shape = shape.placed(motion.turn, by);
    Piece { layer, net, at_edge, bounds: shape.bounds(), shape }
}

/// The footprint and the net of a drawing or of words made of copper. In a footprint it is the net of the pad they touch.
pub(crate) fn drawn<'b>(outlines: &Outlines<'b>, item: Item<'b>, layer: Layer) -> Option<(Option<&'b Footprint>, NetId)> {
    let f = match item {
        Item::Text(f, t) if t.visible => f,
        Item::Shape(f, _) | Item::TextBox(f, _) | Item::Table(f, _) | Item::Dimension(f, _) | Item::Barcode(f, _) => f,
        _ => return None,
    };
    let Some(f) = f else { return Some((None, item.net().unwrap_or(NetId::NONE))) };
    let shape = outlines.shape(item, layer);
    let mut pads = f.pads.iter().filter(|p| p.layers.contains(layer));
    let pad = pads.find(|p| outlines.shape(Item::Pad(f, p), layer).touches(&shape, 0));
    Some((Some(f), pad.map_or(NetId::NONE, |p| p.net)))
}

/// What copies have to keep away from.
pub(crate) struct Fixed {
    layers: BTreeMap<Layer, (Tree, Vec<Piece>)>,
    /// What was laid since.
    later: Vec<(Rect, Vec<Piece>)>,
    edges: (Tree, Vec<Shape>),
    edge_gap: Nm,
    /// The clearance of each net.
    gaps: Vec<Nm>,
    widest: Nm,
}

impl Fixed {
    /// The pads of these parts, and tracks, vias and drawings that may not go.
    pub fn new(board: &Board, stays: &HashSet<usize>, may_go: impl Fn(NodeId, bool) -> bool) -> Fixed {
        let rules = Rules::load(board, &Places::new(board));
        let gaps = gaps(board, &rules);
        let outlines = Outlines::without_rules(board, MAX_ERROR);
        let parts: HashSet<NodeId> = stays.iter().map(|&p| board.footprints[p].node).collect();
        let mut layers = BTreeMap::new();
        for layer in board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()) {
            let mut all = Vec::new();
            for item in outlines.on(layer) {
                let (is_fixed, net) = match item {
                    Item::Pad(f, p) => (parts.contains(&f.node), p.net),
                    Item::Track(t) => (!may_go(t.node, t.locked), t.net),
                    Item::Via(v) => (!may_go(v.node, v.locked), v.net),
                    _ => match drawn(&outlines, item, layer) {
                        Some((f, net)) => (f.map_or_else(|| item.node().is_none_or(|n| !may_go(n, true)), |f| parts.contains(&f.node)), net),
                        None => continue,
                    },
                };
                if is_fixed {
                    let shape = outlines.shape(item, layer);
                    all.push(Piece { layer, net, at_edge: false, bounds: shape.bounds(), shape });
                }
            }
            layers.insert(layer, (Tree::new(&all.iter().map(|p| p.bounds).collect::<Vec<_>>()), all));
        }
        let edges = edges(board);
        Fixed {
            layers,
            later: Vec::new(),
            edges: (Tree::new(&edges.iter().map(Shape::bounds).collect::<Vec<_>>()), edges),
            edge_gap: edge_gap(&rules),
            widest: gaps.iter().copied().max().unwrap_or(200_000),
            gaps,
        }
    }

    fn are_near(&self, a: &Piece, b: &Piece) -> bool {
        if a.layer != b.layer || a.net == b.net && a.net != NetId::NONE {
            return false;
        }
        let gap = between(&self.gaps, a.net, b.net);
        a.bounds.grown(gap).touches(&b.bounds) && a.shape.touches(&b.shape, gap)
    }

    /// Whether these keep away from everything that is fixed.
    pub fn is_clear(&self, own: &[Piece]) -> bool {
        let all = own.iter().fold(Rect::EMPTY, |r, p| r.union(p.bounds)).grown(self.widest);
        let later: Vec<&Piece> = self.later.iter().filter(|l| l.0.touches(&all)).flat_map(|l| &l.1).collect();
        own.iter().all(|p| {
            let fixed = self.layers.get(&p.layer).is_none_or(|(tree, all)| {
                !tree.find(&p.bounds.grown(self.widest)).into_iter().any(|i| self.are_near(p, &all[i]))
            });
            let edge = p.at_edge || {
                let (tree, edges) = &self.edges;
                !tree.find(&p.bounds.grown(self.edge_gap)).into_iter().any(|i| edges[i].touches(&p.shape, self.edge_gap))
            };
            fixed && edge && !later.iter().any(|q| self.are_near(p, q))
        })
    }

    /// Whether two copies keep away from each other.
    pub fn are_apart(&self, a: &[Piece], b: &[Piece]) -> bool {
        let of = |all: &[Piece]| all.iter().fold(Rect::EMPTY, |r, p| r.union(p.bounds)).grown(self.widest);
        let (around_a, around_b) = (of(a), of(b));
        let a: Vec<&Piece> = a.iter().filter(|p| p.bounds.touches(&around_b)).collect();
        let b: Vec<&Piece> = b.iter().filter(|p| p.bounds.touches(&around_a)).collect();
        !a.iter().any(|p| b.iter().any(|q| self.are_near(p, q)))
    }

    /// From now on these are fixed, too.
    pub fn put(&mut self, own: Vec<Piece>) {
        self.later.push((own.iter().fold(Rect::EMPTY, |r, p| r.union(p.bounds)), own));
    }
}
