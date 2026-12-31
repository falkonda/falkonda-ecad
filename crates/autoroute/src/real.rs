//! Fills the planes of a routed board as it is really done, and compares.
//!
//! While it routes, the router only estimates where the copper of planes will be. That is wrong in
//! some places, such as in planes that are hatched, or at corners that are cut.

use crate::bridge::bridges;
use crate::route::Router;
use crate::solid::Outline;
use crate::tidy::Tidy;
use crate::world::Piece;
use ecad_board::{Board, NetId};
use ecad_connect::Gap;
use ecad_fill::filled;
use ecad_poly::{Polygon, PolySet};
use ecad_rules::Rules;
use std::collections::BTreeSet;

/// What a board looks like with its planes filled.
pub struct Seen {
    /// The connections that are open.
    pub gaps: Vec<Gap>,
    /// Short tracks for pads that too few spokes join to their planes.
    pub bridges: Vec<Piece>,
}

/// Finds the connections that are really open with some copper on the board, and tells the router
/// where the planes of their nets have no copper, though it seemed so.
pub fn look<'a>(router: &mut Router<'a>, tidy: &Tidy<'a>, board: &Board, rules: &Rules) -> Seen {
    let mut board = board.clone();
    if crate::copper(tidy, router.task).add_to(&mut board).is_err() {
        return Seen { gaps: Vec::new(), bridges: Vec::new() };
    }
    let (board, mut gaps) = filled(&board, rules);
    let task = router.task;
    // What is open in nets that nobody asked for is no reason to try again.
    let own: BTreeSet<u32> = router.nets().into_iter().map(|n| task.on_board(n)).collect();
    gaps.retain(|g| own.contains(&g.net.0));
    for g in &gaps {
        router.say(|| format!("open: {} from {:?} to {:?}", board.nets[g.net.0 as usize], g.ends[0], g.ends[1]));
    }
    let nets: BTreeSet<NetId> = gaps.iter().map(|g| g.net).collect();
    for net in nets {
        let outline = |zone: usize, layer| {
            let fills = board.zones[zone].fills.iter().filter(|f| f.layer == layer);
            let polygons = fills.map(|f| Polygon { outline: ecad_shape::item::ring_of(&f.outline), holes: Vec::new() });
            Outline::new(&PolySet { polygons: polygons.collect() })
        };
        router.correct(net.0, outline);
    }
    gaps.retain(|g| task.plan.counts(g.ends[0].at, g.ends[1].at));
    Seen { gaps, bridges: bridges(router.task, &board, tidy) }
}
