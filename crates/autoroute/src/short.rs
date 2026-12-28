//! Vias that need not go through the whole board, for what has no way with those that do.

use crate::task::{Short, ViaSize};
use crate::wishes::ShortVias;
use ecad_board::{Board, Layer, NetId};
use ecad_geom::Rect;
use ecad_rules::Rules;
use ecad_stackup::short_vias;

/// The kinds that a router may use and where, for a [`Plan`](crate::wishes::Plan).
#[derive(Clone, Debug, Default)]
pub struct Allowed {
    pub kinds: Vec<Short>,
    /// Everywhere without a list.
    pub places: Option<Vec<Rect>>,
    pub most: Option<usize>,
}

impl Allowed {
    /// What can be made on this board, its rules allow and a person wants. Also says what is wrong with the wish.
    pub fn of(board: &Board, rules: &Rules, wish: &ShortVias) -> (Allowed, Vec<String>) {
        let (places, notes) = wish.places(board);
        if places.as_ref().is_some_and(Vec::is_empty) {
            return (Allowed::default(), notes);
        }
        let mut copper: Vec<Layer> = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
        copper.sort_by_key(|l| l.copper_depth());
        let place = |l: Layer| copper.iter().position(|c| *c == l);
        let setup = &rules.settings.setup;
        let kinds = short_vias(board).into_iter().filter_map(|v| {
            let layers = (place(v.top)?..=place(v.bottom)?).fold(0, |m, l| m | 1 << l);
            let is_laser = v.kind == ecad_board::ViaKind::Micro;
            let least = if is_laser { (setup.microvia_diameter, setup.microvia_drill) } else { (setup.via_diameter, setup.hole_size) };
            // The copper around the hole stays as wide if the hole has to be wider.
            let drill = v.drill.max(least.1);
            let width = (v.diameter - v.drill + drill).max(least.0);
            Some(Short { layers, size: ViaSize { width: width as f64, drill: drill as f64 }, kind: v.kind })
        });
        (Allowed { kinds: kinds.collect(), places, most: wish.most }, notes)
    }
}

/// What vias that end inside the board brought for a net.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gain {
    pub net: NetId,
    pub vias: usize,
    /// How many of its connections had no way without them. 0 if the net only made room for others.
    pub connections: u32,
}
