//! What shuts a pin in that has no way at all.

use crate::grid::{BLOCKED, FREE, STEP_BITS, STEPS};
use crate::route::Router;
use crate::solid::point_to_side;
use crate::world::Piece;
use ecad_geom::Vec2;
use std::collections::HashSet;

/// Where a net gets from one of its pins without crossing what does not move, if that is not far.
pub struct Pocket {
    /// The points around it that it cannot go to, with their layers.
    rim: Vec<(usize, Vec2)>,
    /// How far lines may be from these to be in the way.
    reach: f64,
}

impl Pocket {
    /// How much of its rim some lines are.
    pub fn is_shut_by<'p>(&self, lines: impl Iterator<Item = &'p Piece> + Clone) -> usize {
        let is_near = |&&(l, at): &&(usize, Vec2)| lines.clone().any(|p| p.layers >> l & 1 == 1 && point_to_side(at, p.a, p.b) < p.half + self.reach);
        self.rim.iter().filter(is_near).count()
    }
}

impl Router<'_> {
    /// The pocket that a pin with this middle is in, or nothing if it is large.
    pub fn pocket_of(&self, net: u32, at: Vec2) -> Option<Pocket> {
        /// Points of larger ones.
        const MOST: usize = 4_000;
        let (task, maps) = (self.task, &self.maps);
        let own = &task.nets[net as usize];
        let map = maps.of_net[net as usize].1 as usize;
        let is_open = |cell: u32| [FREE, net].contains(&(cell & BLOCKED));
        let pins = own.pins.iter().filter(|&&p| (task.pins[p as usize].center - at).length() < 1.0);
        let mut next: Vec<usize> = pins.flat_map(|&p| self.entries[p as usize].ports.iter().map(|e| e.node as usize)).collect();
        let mut seen: HashSet<usize> = next.iter().copied().collect();
        let (mut rim, grid) = (HashSet::new(), &maps.grid);
        while let Some(node) = next.pop() {
            if seen.len() > MOST {
                return None;
            }
            let (layer, i) = (node / grid.sheet, node % grid.sheet);
            let cells = maps.on(map, layer);
            for (d, &(dx, dy)) in STEPS.iter().enumerate() {
                let (x, y) = ((i % grid.columns) as i64 + dx as i64, (i / grid.columns) as i64 + dy as i64);
                if x < 0 || y < 0 || x >= grid.columns as i64 || y >= grid.rows as i64 {
                    continue;
                }
                let there = y as usize * grid.columns + x as usize;
                let is_cut = cells[if d < 4 { i } else { there }] >> (STEP_BITS + (d as u32 & 3)) & 1 == 1;
                if !is_open(cells[there]) || is_cut {
                    rim.insert(layer * grid.sheet + there);
                } else if seen.insert(layer * grid.sheet + there) {
                    next.push(layer * grid.sheet + there);
                }
            }
            if own.no_vias {
                continue;
            }
            for &v in &maps.via_of[own.class] {
                let joins = maps.vias[v as usize].layers;
                if joins >> layer & 1 == 1 && is_open(maps.of_via(v as usize)[i]) {
                    let others = (0..grid.layers).filter(|&l| l != layer && joins >> l & 1 == 1 && own.barred >> l & 1 == 0);
                    next.extend(others.filter(|&l| is_open(maps.on(map, l)[i])).map(|l| l * grid.sheet + i).filter(|&n| seen.insert(n)));
                }
            }
        }
        let widest = own.neck.iter().copied().fold(0.0, f64::max);
        let gap = task.between[own.class].iter().map(|g| g.track.max(g.via)).fold(0.0, f64::max);
        let rim = rim.into_iter().map(|n| (n / grid.sheet, maps.place(n / grid.sheet, n % grid.sheet))).collect();
        Some(Pocket { rim, reach: widest / 2.0 + gap + grid.step })
    }
}
