//! Lays a copy of a circuit out like the finished one.

use crate::equal::{most, net_votes};
use crate::take::{Layout, MAX_ERROR};
use crate::wiring::{Circuit, Wiring, numbered};
use ecad_board::{Board, Edit, EditError, Footprint, Layer, NetId, Pad, PadKind, Text};
use ecad_edit::values::set_point;
use ecad_geom::{Angle, Nm, Pt, Rect, pt};
use ecad_rules::{Item, Rules, Size};
use ecad_sexpr::NodeId;
use ecad_shape::item::{Outlines, hole, pad_copper};
use ecad_shape::{Places, Shape, Tree};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The way from the finished circuit to its copy: turned over left to right, then turned, then moved.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Motion {
    pub from: Pt,
    pub is_flipped: bool,
    pub turn: Angle,
    pub to: Pt,
}

impl Motion {
    /// The one that brings a part to where another one stands.
    pub fn between(from: &Footprint, to: &Footprint) -> Motion {
        let is_flipped = from.side != to.side;
        let turned = if is_flipped { Angle(180.0 - from.transform.rotate.0) } else { from.transform.rotate };
        let turn = Angle(to.transform.rotate.0 - turned.0).normalized();
        Motion { from: from.transform.translate, is_flipped, turn, to: to.transform.translate }
    }

    pub fn point(&self, p: Pt) -> Pt {
        let p = if self.is_flipped { pt(2 * self.from.x - p.x, p.y) } else { p };
        (p - self.from).rotated(self.turn) + self.to
    }

    pub fn angle(&self, a: Angle) -> Angle {
        let a = if self.is_flipped { 180.0 - a.0 } else { a.0 };
        Angle(a + self.turn.0).normalized()
    }

    /// Whether a part stands where this brings another one.
    pub fn fits(&self, from: &Footprint, to: &Footprint) -> bool {
        let turn = Angle(self.angle(from.transform.rotate).0 - to.transform.rotate.0).normalized().0;
        (from.side != to.side) == self.is_flipped
            && self.point(from.transform.translate).distance(to.transform.translate) < 2_000.0
            && turn.min(360.0 - turn) < 0.05
    }

    pub fn is_none(&self) -> bool {
        !self.is_flipped && self.turn.0 == 0.0 && self.from == self.to
    }
}

/// What came of laying out one copy.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    /// Parts of the finished circuit that this one does not have.
    pub missing: Vec<String>,
    /// Parts with another footprint, so tracks may not meet their pads.
    pub other_footprint: Vec<String>,
    /// Nets of the finished circuit whose pads are not on one net here. Their tracks are left out.
    pub other_wiring: Vec<String>,
    /// Nets without the new tracks, as there is not enough room for them.
    pub blocked: Vec<String>,
    /// Things on layers that this board does not have.
    pub left_out: usize,
    /// The parts, tracks and so on.
    pub nodes: Vec<NodeId>,
}

fn field<'b>(f: &'b Footprint, name: &str) -> Option<&'b Text> {
    f.texts.iter().find(|t| t.field.as_deref() == Some(name))
}

/// Of a pad, the same one of the part in its place.
pub(crate) fn pad_net(from: &Footprint, pad: usize, to: &Footprint) -> Option<NetId> {
    pad_of(from, pad, to).map(|p| p.net)
}

fn pad_of<'b>(from: &Footprint, pad: usize, to: &'b Footprint) -> Option<&'b Pad> {
    let number = &from.pads[pad].number;
    let nth = from.pads[..pad].iter().filter(|p| p.number == *number).count();
    let mut same = to.pads.iter().filter(|p| p.number == *number);
    same.clone().nth(nth).or_else(|| same.next())
}

/// Whether a track to the middle of a pad still meets the one that is there instead of it. It does not at a part of
/// another size.
fn meets(from: &Footprint, pad: usize, to: &Footprint) -> bool {
    let own = |f: &Footprint, p: &Pad| {
        let at = f.transform.invert(p.position);
        if f.side == Layer::B_CU { pt(at.x, -at.y) } else { at }
    };
    let Some(there) = pad_of(from, pad, to) else { return false };
    let far = own(from, &from.pads[pad]).distance(own(to, there));
    if far < 1_000.0 {
        return true;
    }
    let copper = there.layers.iter().filter(|l| l.is_copper()).flat_map(|l| pad_copper(there, there.stack.on(l), MAX_ERROR));
    let (w, h) = copper.fold(Rect::EMPTY, |r, s| r.union(s.bounds())).size();
    far <= w.min(h) as f64 / 2.0
}

/// What the copper of a copy is joined to.
#[derive(Clone)]
pub(crate) struct Nets {
    /// By what it is a copy of. Without an entry it has to be left out.
    pub of: HashMap<NodeId, NetId>,
    /// Nets of the finished circuit whose pads are not on one net there.
    pub others: Vec<String>,
    /// Nets of the copy for which there is no room.
    pub blocked: HashSet<NetId>,
}

/// A finished circuit, ready to be laid somewhere else.
pub struct Source<'s, 'a> {
    pub wiring: &'s Wiring<'a>,
    pub layout: &'s Layout,
    /// What people call it.
    pub name: String,
    /// A board with only its tracks and so on, which are on no net.
    piece: Board,
    /// For each item of that board, what it is on the first one.
    origin: HashMap<NodeId, NodeId>,
}

impl<'s, 'a> Source<'s, 'a> {
    pub fn new(wiring: &'s Wiring<'a>, layout: &'s Layout, name: &str) -> Result<Self, EditError> {
        let board = wiring.board;
        let wanted: HashSet<NodeId> = layout.nodes().collect();
        let nodes: Vec<NodeId> = board.doc.args(board.doc.root()).filter(|n| wanted.contains(n)).collect();
        let mut piece = Board::parse(board.excerpt(&nodes))
            .map_err(|_| EditError::Unsupported(board.doc.root(), "a part of this board cannot be read by itself"))?;
        let b = &piece;
        let own = b.tracks.iter().map(|t| t.node).chain(b.vias.iter().map(|v| v.node)).chain(b.zones.iter().map(|z| z.node));
        let own = own.chain(b.shapes.iter().map(|s| s.node)).chain(b.texts.iter().map(|t| t.node));
        let items: HashSet<NodeId> =
            own.chain(b.text_boxes.iter().map(|t| t.text.node)).chain(b.barcodes.iter().map(|c| c.text.node)).collect();
        let found: Vec<NodeId> = piece.doc.args(piece.doc.root()).filter(|n| items.contains(n)).collect();
        let origin: HashMap<NodeId, NodeId> = found.iter().copied().zip(nodes).collect();
        // Nets of this board are of no use on another one.
        let on_nets = piece.tracks.iter().map(|t| t.node).chain(piece.vias.iter().map(|v| v.node));
        let zones = piece.zones.iter().filter(|z| z.keepout.is_none()).map(|z| z.node);
        let on_nets: Vec<NodeId> = on_nets.chain(zones).chain(piece.shapes.iter().filter(|s| s.net != NetId::NONE).map(|s| s.node)).collect();
        piece.edit("Take", |e| on_nets.iter().try_for_each(|&n| e.set_net(n, "")))?;
        Ok(Source { wiring, layout, name: name.to_owned(), piece, origin })
    }

    /// The net in the copy that each thing of copper is on.
    pub(crate) fn nets(&self, to: &Wiring, copy: &Circuit) -> Nets {
        let from = self.wiring;
        let votes = net_votes(from, &self.layout.parts, to, &copy.parts);
        let of_pads = |pads: &[(usize, usize)]| -> BTreeSet<NetId> {
            pads.iter().filter_map(|&(s, k)| {
                let there = &to.board.footprints[copy.parts[s]?];
                pad_net(&from.board.footprints[self.layout.parts[s]], k, there)
            }).collect()
        };
        // Without a pad: as the others on that net, or a supply of the same name.
        let by_name = |n: NetId| {
            let found = votes.get(&n).and_then(most);
            found.or_else(|| to.board.nets.iter().position(|o| *o == from.board.nets[n.0 as usize]).map(|i| NetId(i as u32)))
        };
        let (mut nets, mut others) = (HashMap::new(), BTreeSet::new());
        let is_met = |&&(s, k): &&(usize, usize)| {
            copy.parts[s].is_none_or(|t| meets(&from.board.footprints[self.layout.parts[s]], k, &to.board.footprints[t]))
        };
        for run in &self.layout.runs {
            let there = of_pads(&run.pads);
            if run.pads.iter().filter(is_met).count() < run.pads.len() {
                others.insert(from.board.nets[run.net.0 as usize].clone());
                continue;
            }
            let net = match there.len() {
                1 => there.first().copied().filter(|n| *n != NetId::NONE),
                0 if run.pads.is_empty() => by_name(run.net),
                0 => None,
                _ => {
                    others.insert(from.board.nets[run.net.0 as usize].clone());
                    None
                }
            };
            if let Some(net) = net {
                nets.extend(run.copper.iter().map(|c| (c.node, net)));
            }
        }
        for (node, net, pads) in &self.layout.areas {
            let there = of_pads(pads);
            let net = match there.len() {
                _ if *net == NetId::NONE => Some(NetId::NONE),
                1 => there.first().copied(),
                _ => by_name(*net),
            };
            if let Some(net) = net {
                nets.insert(*node, net);
            }
        }
        Nets { of: nets, others: others.into_iter().collect(), blocked: HashSet::new() }
    }

    /// What is written between the parts, with the names of the copy.
    fn words(&self, text: &str, to: &Wiring, copy: &Circuit) -> String {
        for (&p, t) in self.layout.parts.iter().zip(&copy.parts) {
            if let Some(t) = t
                && text.eq_ignore_ascii_case(self.wiring.board.footprints[p].reference())
            {
                return to.board.footprints[*t].reference().to_owned();
            }
        }
        if !self.name.is_empty() && text.contains(&self.name) {
            return text.replace(&self.name, &copy.name);
        }
        // `IN 1` beside the parts of `channel1`.
        let ((letters, number), (_, own), (_, new)) = (numbered(text), numbered(&self.name), numbered(&copy.name));
        let is_counted = |name: &str| name.ends_with(|c: char| c.is_ascii_digit());
        if copy.is_sheet && is_counted(text) && is_counted(&self.name) && is_counted(&copy.name) && number == own {
            return format!("{letters}{new}");
        }
        text.to_owned()
    }

    /// Lays one copy out. Its own old tracks have to be gone already, and what is `there` is not laid again.
    pub(crate) fn lay(&self, e: &mut Edit, to: &Wiring, copy: &Circuit, motion: &Motion, nets: &Nets, there: &HashSet<NodeId>) -> Result<Laid, EditError> {
        let from = self.wiring.board;
        let mut out = Laid::default();
        let mut pairs: Vec<(&Footprint, &Footprint)> = Vec::new();
        for (&p, t) in self.layout.parts.iter().zip(&copy.parts) {
            let f = &from.footprints[p];
            match t.map(|t| &to.board.footprints[t]) {
                Some(there) => pairs.push((f, there)),
                None => out.missing.push(f.reference().to_owned()),
            }
        }
        let name = |f: &Footprint| f.lib_id.rsplit(':').next().unwrap_or("").to_owned();
        out.other_footprint = pairs.iter().filter(|(f, t)| name(f) != name(t)).map(|(_, t)| t.reference().to_owned()).collect();
        // First all lies exactly on the finished circuit.
        for (f, t) in &pairs {
            let (place, node) = (t.transform.translate, [t.node]);
            let mut angle = t.transform.rotate;
            if f.side != t.side {
                e.flip(&node, place)?;
                angle = Angle(180.0 - angle.0);
            }
            e.rotate(&node, place, Angle(f.transform.rotate.0 - angle.0).normalized())?;
            e.translate(&node, f.transform.translate - place)?;
            for text in f.texts.iter().filter(|x| x.field.is_some()) {
                let Some(own) = text.field.as_deref().and_then(|n| field(t, n)) else { continue };
                if to.board.writes_like(from) {
                    e.look_like(own.node, from, text.node)?;
                }
            }
        }
        out.other_wiring = nets.others.clone();
        out.blocked = nets.blocked.iter().map(|n| to.board.nets[n.0 as usize].clone()).collect();
        out.blocked.sort_unstable();
        let pasted = e.paste(&self.piece)?;
        out.left_out = pasted.left_out;
        let cuts: HashMap<NodeId, (Pt, Pt)> =
            self.layout.runs.iter().flat_map(|r| &r.copper).filter_map(|c| Some((c.node, c.cut?))).collect();
        let is_copper: HashSet<NodeId> =
            self.layout.runs.iter().flat_map(|r| &r.copper).map(|c| c.node).chain(self.layout.areas.iter().map(|a| a.0)).collect();
        let mut lost = Vec::new();
        for (&node, piece) in pasted.nodes.iter().zip(&pasted.from) {
            let origin = self.origin[piece];
            if is_copper.contains(&origin) {
                let Some(net) = nets.of.get(&origin).filter(|_| !there.contains(&origin)) else {
                    lost.push(node);
                    continue;
                };
                if *net != NetId::NONE {
                    e.set_net(node, &to.board.nets[net.0 as usize])?;
                }
                if let Some(&(a, b)) = cuts.get(&origin) {
                    e.change(node, |doc| {
                        for (name, p) in [("start", a), ("end", b)] {
                            if let Some(n) = doc.find(node, name) {
                                set_point(doc, n, p);
                            }
                        }
                    })?;
                }
            } else if let Some(t) = from.texts.iter().find(|t| t.node == origin) {
                let words = self.words(&t.text, to, copy);
                if words != t.text {
                    e.set_text(node, &words)?;
                }
            }
            out.nodes.push(node);
        }
        if !lost.is_empty() {
            e.delete(&lost)?;
        }
        out.nodes.extend(pairs.iter().map(|p| p.1.node));
        if motion.is_flipped {
            e.flip(&out.nodes, motion.from)?;
        }
        if motion.turn.0 != 0.0 {
            e.rotate(&out.nodes, motion.from, motion.turn)?;
        }
        if motion.to != motion.from {
            e.translate(&out.nodes, motion.to - motion.from)?;
        }
        Ok(out)
    }
}

/// Unlocked tracks and vias of others that are too near to these things, but for those that have to stay.
pub(crate) fn in_the_way(board: &Board, own: &HashSet<NodeId>, stays: &HashSet<NodeId>) -> Vec<NodeId> {
    let rules = Rules::load(board, &Places::new(board));
    let gap = |net: NetId| rules.net_class(net).get(Size::Clearance).unwrap_or(200_000).max(rules.settings.setup.clearance);
    let outlines = Outlines::without_rules(board, MAX_ERROR);
    let mut out: BTreeSet<NodeId> = BTreeSet::new();
    // Vias whose hole is too near to one of these, whatever their nets are, and tracks at holes without copper.
    let (setup, mut holes) = (&rules.settings.setup, Vec::new());
    for f in board.footprints.iter().filter(|f| own.contains(&f.node)) {
        for p in &f.pads {
            holes.extend(hole(Item::Pad(f, p)).map(|(l, width)| (Shape::track(l.a, l.b, width), p.kind == PadKind::Mechanical)));
        }
    }
    holes.extend(board.vias.iter().filter(|v| own.contains(&v.node)).map(|v| (Shape::Circle { center: v.position, radius: v.drill / 2 }, false)));
    let tree = Tree::new(&holes.iter().map(|h| h.0.bounds()).collect::<Vec<_>>());
    let near = |shape: &Shape, gap: Nm, is_bare_only: bool| {
        tree.find(&shape.bounds().grown(gap)).into_iter().any(|i| (holes[i].1 || !is_bare_only) && holes[i].0.touches(shape, gap - 1))
    };
    for v in board.vias.iter().filter(|v| !v.locked && !own.contains(&v.node)) {
        let round = |width: Nm| Shape::Circle { center: v.position, radius: width / 2 };
        if near(&round(v.drill), setup.hole_to_hole, false) || near(&round(v.largest_size()), setup.hole_clearance, true) {
            out.insert(v.node);
        }
    }
    for t in board.tracks.iter().filter(|t| !t.locked && !own.contains(&t.node)) {
        if near(&Shape::track(t.start, t.end, t.width), setup.hole_clearance, true) {
            out.insert(t.node);
        }
    }
    for layer in board.layers.iter().map(|l| l.layer).filter(|l: &Layer| l.is_copper()) {
        let (mut ours, mut others) = (Vec::new(), Vec::new());
        for item in outlines.on(layer) {
            let (is_ours, node, net) = match item {
                Item::Pad(f, p) => (own.contains(&f.node), p.node, p.net),
                Item::Track(t) => (own.contains(&t.node), t.node, t.net),
                Item::Via(v) => (own.contains(&v.node), v.node, v.net),
                _ => continue,
            };
            let may_go = match item {
                Item::Track(t) => !t.locked,
                Item::Via(v) => !v.locked,
                _ => false,
            };
            if is_ours || may_go {
                let list: &mut Vec<(NodeId, NetId, Rect, Shape)> = if is_ours { &mut ours } else { &mut others };
                let shape = outlines.shape(item, layer);
                list.push((node, net, shape.bounds(), shape));
            }
        }
        let tree = Tree::new(&ours.iter().map(|o| o.2).collect::<Vec<_>>());
        for (node, net, area, shape) in &others {
            let is_hit = tree.find(&area.grown(gap(*net) * 2)).into_iter().any(|i| {
                let (_, own, _, with) = &ours[i];
                let gap = gap(*own).max(gap(*net));
                (own != net || *net == NetId::NONE) && with.touches(shape, gap)
            });
            if is_hit {
                out.insert(*node);
            }
        }
    }
    out.difference(&stays.iter().copied().collect()).copied().collect()
}
