//! A footprint that is worked on, as it looks on a board.

use crate::footprint::is_thing;
use crate::{Wrong, wrong};
use ecad_board::{BLANK, Board, Footprint, Layer, NetId, Pad, PadKind};
use ecad_geom::{Pt, Rect};
use ecad_poly::{Fit, PolySet};
use ecad_rules::Item;
use ecad_sexpr::{Doc, NodeId};
use ecad_shape::Shape;
use ecad_shape::closed::courtyard;
use ecad_shape::item::{Outlines, hole, pad_copper};
use ecad_shape::polygon::Curves;
use std::collections::HashMap;

/// How far outlines may be beside round ones.
const FINE: i32 = 2_000;

pub struct Picture {
    /// With nothing but the footprint, at its origin.
    pub board: Board,
    /// From the parts of the file that is worked on to those on the board.
    there: HashMap<NodeId, NodeId>,
    back: HashMap<NodeId, NodeId>,
}

impl Picture {
    pub(crate) fn new(doc: &Doc) -> Result<Picture, Wrong> {
        let failed = |e: String| Wrong(format!("This footprint can't be drawn: {e}"));
        let mut blank = Doc::parse(BLANK).map_err(|e| failed(e.to_string()))?;
        let version = |d: &Doc| d.find(d.root(), "version").and_then(|v| d.arg(v, 0));
        // In its own version, so that nothing has to be turned into anything else.
        if let (Some(own), Some(new)) = (version(&blank), version(doc)) {
            blank.set_atom(own, doc.raw(new));
        }
        let mut board = Board::from_doc(blank).map_err(|e| failed(e.to_string()))?;
        let node = board.edit("", |e| e.add_footprint(doc, "x:x")).map_err(|e| failed(e.to_string()))?;
        let things = |d: &Doc, of: NodeId| -> Vec<NodeId> { d.args(of).filter(|n| is_thing(d, *n)).collect() };
        let (ours, theirs) = (things(doc, doc.root()), things(&board.doc, node));
        if ours.len() != theirs.len() {
            return wrong("This footprint can't be drawn: some of its parts are not known");
        }
        let there: HashMap<NodeId, NodeId> = ours.iter().copied().zip(theirs.iter().copied()).collect();
        let back = theirs.into_iter().zip(ours).collect();
        Ok(Picture { board, there, back })
    }

    fn footprint(&self) -> &Footprint {
        &self.board.footprints[0]
    }

    /// The part of the file that is worked on, for one of the board.
    pub fn ours(&self, node: NodeId) -> Option<NodeId> {
        self.back.get(&node).copied()
    }

    pub fn pad(&self, node: NodeId) -> Option<&Pad> {
        let there = self.there.get(&node)?;
        self.footprint().pads.iter().find(|p| p.node == *there)
    }

    fn item(&self, node: NodeId) -> Option<Item<'_>> {
        let there = Some(*self.there.get(&node)?);
        Item::all(&self.board).find(|i| i.node() == there)
    }

    /// What something covers, copper or not.
    pub fn outline(&self, node: NodeId) -> PolySet {
        let curves = Curves { max_error: FINE, fit: Fit::Inside };
        if let Some(p) = self.pad(node) {
            let layer = copper_of(p);
            return curves.pad(p, p.stack.on(layer), 0);
        }
        let Some(item) = self.item(node) else { return PolySet::new() };
        match item {
            Item::Shape(_, s) => curves.drawing(&s.geometry, s.width, s.fill != ecad_board::Fill::None, 0),
            // The letters of a text are too thin to be hit, so its box counts.
            Item::Text(..) | Item::TextBox(..) | Item::Table(..) | Item::Dimension(..) | Item::Barcode(..) => {
                boxed(self.shape(item).bounds())
            }
            Item::Zone(_, z) => {
                let rings = z.outline.iter().map(|o| o.flat(f64::from(FINE)));
                let mut out = PolySet::new();
                rings.for_each(|r| out.push(r));
                out
            }
            _ => PolySet::new(),
        }
    }

    fn shape(&self, item: Item<'_>) -> Shape {
        let layer = item.layers(&self.board).iter().next().unwrap_or(Layer::F_FAB);
        Outlines::without_rules(&self.board, FINE).shape(item, layer)
    }

    pub fn bounds(&self, node: NodeId) -> Rect {
        let mut out = self.outline(node).bounds();
        // The copper can be beside its hole.
        if let Some((p, hole)) = self.pad(node).and_then(|p| Some((p, p.drill?))) {
            let reach = Pt { x: hole.size.x / 2, y: hole.size.y / 2 };
            let reach = if hole.slot { reach.x.max(reach.y) } else { reach.x };
            out = out.union(Rect::of([p.position]).grown(reach));
        }
        out
    }

    /// Whether there is copper all around the hole of a pad.
    pub(crate) fn covers_hole(&self, node: NodeId) -> bool {
        let Some(p) = self.pad(node) else { return true };
        let Some((line, width)) = hole(Item::Pad(self.footprint(), p)) else { return true };
        let curves = Curves { max_error: FINE, fit: Fit::Inside };
        let copper = curves.pad(p, p.stack.on(copper_of(p)), 0);
        let mut left = curves.track(line.a, line.b, (width - 2 * FINE).max(1));
        left.subtract(&copper);
        // Nothing sticks out, and something is left around.
        left.area().abs() < 1e6 && copper.area().abs() > curves.track(line.a, line.b, width).area().abs() * 1.01
    }

    /// Whether another drawing opens the mask over a pad.
    pub(crate) fn has_opening(&self, node: NodeId) -> bool {
        let Some(p) = self.pad(node) else { return true };
        let mask = if p.layers.contains(Layer::B_CU) { Layer::B_MASK } else { Layer::F_MASK };
        let all = Outlines::without_rules(&self.board, FINE);
        let is_over = |i: Item<'_>| !matches!(i, Item::Footprint(_)) && all.shape(i, mask).contains(p.position);
        all.on(mask).any(is_over)
    }

    /// Pads of different numbers whose copper touches, unless the footprint is made to join them.
    pub(crate) fn shorts(&self) -> Vec<(NodeId, NodeId)> {
        let f = self.footprint();
        let ties = ecad_board::net_tie_groups(&self.board.doc, f.node, self.board.version);
        let ties: Vec<Vec<&str>> =
            ties.iter().map(|t| t.split(',').map(str::trim).filter(|n| !n.is_empty()).collect()).collect();
        let is_tied = |a: &str, b: &str| ties.iter().any(|t| t.contains(&a) && t.contains(&b));
        let has_copper = |p: &&Pad| {
            p.kind != PadKind::Mechanical && !p.number.is_empty() && p.layers.iter().any(Layer::is_copper)
        };
        let shape = |p: &Pad| Shape::Group(pad_copper(p, p.stack.on(copper_of(p)), FINE));
        let pads: Vec<(&Pad, Shape)> = f.pads.iter().filter(has_copper).map(|p| (p, shape(p))).collect();
        let boxes: Vec<Rect> = pads.iter().map(|p| p.1.bounds()).collect();
        // From left to right, so that only neighbours are compared.
        let mut order: Vec<usize> = (0..pads.len()).collect();
        order.sort_by_key(|i| boxes[*i].min.x);
        let mut out = Vec::new();
        for (n, &i) in order.iter().enumerate() {
            for &j in order[n + 1..].iter().take_while(|j| boxes[**j].min.x <= boxes[i].max.x) {
                let ((a, one), (b, other)) = (&pads[i], &pads[j]);
                let is_beside = a.layers.iter().any(|l| l.is_copper() && b.layers.contains(l));
                if a.number == b.number || !is_beside || !boxes[i].touches(&boxes[j]) || is_tied(&a.number, &b.number) {
                    continue;
                }
                if one.touches(other, 0) {
                    let ours = |p: &Pad| self.back.get(&p.node).copied();
                    out.extend(ours(a).zip(ours(b)));
                }
            }
        }
        out
    }

    /// The drawings of a free room that do not close.
    pub(crate) fn open_room(&self) -> Option<Vec<NodeId>> {
        let f = self.footprint();
        [Layer::F_COURTYARD, Layer::B_COURTYARD].into_iter().find_map(|layer| {
            if !f.shapes.iter().any(|s| s.layers.contains(layer)) {
                return None;
            }
            let room = courtyard(f, layer);
            let at = room.faults.iter().flat_map(|f| f.drawings.into_iter().flatten());
            (!room.is_good).then(|| at.filter_map(|n| self.ours(n)).collect())
        })
    }

    /// Whether something belongs to a net, which a footprint of a library never does.
    pub fn is_clean(&self) -> bool {
        self.footprint().pads.iter().all(|p| p.net == NetId::NONE)
    }
}

/// The layer whose form of a pad counts.
fn copper_of(p: &Pad) -> Layer {
    if p.layers.contains(Layer::B_CU) && !p.layers.contains(Layer::F_CU) { Layer::B_CU } else { Layer::F_CU }
}

fn boxed(r: Rect) -> PolySet {
    if r.is_empty() {
        return PolySet::new();
    }
    vec![r.min, Pt { x: r.max.x, y: r.min.y }, r.max, Pt { x: r.min.x, y: r.max.y }].into()
}
