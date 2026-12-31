//! Lines that pass one chip after the other, such as the commands of memories.
//!
//! Each way goes from one pin to the next in the order of [`Net::chain`](crate::task::Net), and both of
//! its ends are pins. It never joins the middle of another way of the net, as that would be a branch,
//! which throws back a part of the signal. Only close to a pin do the ways before and after it share
//! copper, such as the hole beside a ball.

use crate::joined::ByNode;
use crate::route::{NetRoute, Router, Wire};
use crate::search::{OwnVia, Port, Query, Scratch, Window};
use crate::own::Own;
use crate::task::Task;
use ecad_board::Board;
use ecad_geom::MM;
use ecad_intent::Intent;
use ecad_sexpr::NodeId;
use std::collections::HashMap;

/// So near to its pins, the ways of a line may share copper: about the way from a ball to its hole, and
/// the room to leave that to the other side.
const SHARED: f64 = 1.2 * MM as f64;

/// Points where a way must not go, though they belong to the same net.
#[derive(Default)]
pub struct Closed {
    tracks: ByNode<()>,
    vias: ByNode<()>,
}

impl Closed {
    #[inline]
    pub fn has_track(&self, node: usize) -> bool {
        self.tracks.contains_key(&(node as u32))
    }

    #[inline]
    pub fn has_via(&self, at: usize) -> bool {
        self.vias.contains_key(&(at as u32))
    }
}

impl Task {
    /// Notes the order of the pins for lines that have one. Those that have copper already keep it.
    pub(crate) fn find_chains(&mut self, board: &Board, intent: &Intent) {
        let known = self.pins.iter().enumerate().filter_map(|(i, p)| Some((p.node?, i as u32)));
        let known: HashMap<NodeId, u32> = known.collect();
        for chain in &intent.chains {
            let Some(net) = self.nets.get_mut(chain.net.0 as usize) else { continue };
            let node = |r: ecad_roles::PadRef| board.footprints[r.part as usize].pads[r.pad as usize].node;
            let pins: Vec<u32> = chain.pads().filter_map(|r| known.get(&node(r)).copied()).collect();
            let mut groups: Vec<u32> = pins.iter().map(|&p| self.pins[p as usize].group).collect();
            groups.sort_unstable();
            groups.dedup();
            if pins.len() > 2 && pins.len() == net.pins.len() && groups.len() == pins.len() && net.planes.is_empty() {
                net.chain = pins;
            }
        }
    }
}

impl Router<'_> {
    /// The same as [`Router::connect`] for a line with an order.
    pub(crate) fn connect_chain(&self, net: u32, route: NetRoute, lost: &mut Vec<(usize, usize)>, scratch: &mut Scratch, own: &Own) -> NetRoute {
        let task = self.task;
        let of = &task.nets[net as usize];
        let link = |w: &Wire| {
            let [a, b] = w.pins.map(|p| of.chain.iter().position(|&q| p.is_some_and(|p| p.0 == q)));
            let (a, b) = (a?, b?);
            (a.abs_diff(b) == 1).then(|| a.min(b))
        };
        // The way of each link.
        let mut ways: Vec<Option<Wire>> = vec![None; of.chain.len() - 1];
        for w in route.wires {
            if let Some(k) = link(&w) {
                ways[k].get_or_insert(w);
            }
        }
        let own_costs = self.own_costs(net);
        let mut missing = 0;
        for k in 0..ways.len() {
            if ways[k].is_some() {
                continue;
            }
            if self.is_stopped() || lost.contains(&(k, k + 1)) {
                missing += 1;
                continue;
            }
            let ends = [of.chain[k], of.chain[k + 1]];
            let closed = self.closed_for(net, ends, ways.iter().flatten());
            let ports = ends.map(|p| &self.entries[p as usize].ports[..]);
            let vias = self.own_vias(ways.iter().flatten());
            let query = Query {
                maps: &self.maps,
                own,
                net,
                class: of.class,
                costs: own_costs.as_ref().unwrap_or(&self.costs),
                prices: &self.prices,
                starts: ports[0],
                ends: ports[1],
                window: Window { x0: 0, y0: 0, x1: 0, y1: 0 },
                vias: &vias,
                hole_gap: task.hole_gap,
                planes: None,
                is_pair: false,
                barred: of.barred,
                no_vias: of.no_vias,
                closed: Some(&closed),
            };
            let at = ends.map(|p| task.pins[p as usize].center);
            let Some(way) = self.look(query, None, at, scratch).0.filter(|w| w.nodes.len() > 1) else {
                lost.push((k, k + 1));
                missing += 1;
                continue;
            };
            let landing = |p: u32, node: u32| {
                let entry = &self.entries[p as usize];
                entry.ports.iter().position(|q: &Port| q.node == node).map(|i| (p, entry.landings[i]))
            };
            let pins = [landing(ends[0], way.nodes[0]), landing(ends[1], way.nodes[way.nodes.len() - 1])];
            let thin = query.thin_steps(&way.nodes);
            ways[k] = Some(Wire::new(way.nodes, thin, pins, way.cost));
        }
        NetRoute::found(ways.into_iter().flatten().collect(), missing)
    }

    fn own_vias<'a>(&self, wires: impl Iterator<Item = &'a Wire>) -> Vec<OwnVia> {
        let sheet = self.maps.grid.sheet;
        let steps = wires.flat_map(|w| w.nodes.windows(2).zip(&w.thin)).filter(|(s, _)| s[0] as usize / sheet != s[1] as usize / sheet);
        let mut out: Vec<OwnVia> = steps.map(|(s, &kind)| OwnVia { at: (s[0] as usize % sheet) as u32, kind }).collect();
        out.sort_unstable_by_key(|v| v.at);
        out
    }

    /// Where a way between two pins must not go: over the other ways of its net and too close to them, and
    /// over the other pins.
    fn closed_for<'a>(&self, net: u32, ends: [u32; 2], ways: impl Iterator<Item = &'a Wire>) -> Closed {
        let (maps, grid) = (&self.maps, &self.maps.grid);
        let mut closed = Closed::default();
        let at = ends.map(|p| self.task.pins[p as usize].center);
        let is_shared = |i: usize| at.iter().any(|&p| (grid.point(i) - p).length() < SHARED);
        let of = &self.task.nets[net as usize];
        let wide = maps.of_net[net as usize].0 as usize;
        let via = maps.number_of_via(maps.via_of[of.class][0] as usize);
        for s in ways.flat_map(|w| self.cover_wire(net, w)) {
            let row = s.row as usize * grid.columns;
            let cells = (row + s.from as usize..row + s.to as usize).filter(|&i| !is_shared(i));
            match s.map as usize {
                m if m == via => closed.vias.extend(cells.map(|i| (i as u32, ()))),
                m => if let Some(layer) = (0..grid.layers).find(|&l| maps.number_of(wide, l) == m) {
                    closed.tracks.extend(cells.map(|i| ((layer * grid.sheet + i) as u32, ())));
                }
            }
        }
        for &p in of.chain.iter().filter(|p| !ends.contains(p)) {
            let pin = &self.task.pins[p as usize];
            for (layers, solid) in &pin.copper {
                let half = maps.tracks[wide].half.iter().copied().fold(0.0, f64::max);
                let [x0, y0, x1, y1] = grid.around(&solid.bounds, half + grid.step);
                let cells = (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x));
                for i in cells.filter(|&i| !is_shared(i)) {
                    closed.vias.insert(i as u32, ());
                    let on = (0..grid.layers).filter(|l| layers >> l & 1 == 1);
                    closed.tracks.extend(on.map(|l| ((l * grid.sheet + i) as u32, ())));
                }
            }
        }
        closed
    }
}
