//! Copper of a supply over ground is a capacitor as well as a coil. Together with those on the board
//! it rings, and by itself it does so where half a wave fits along it.
//!
//! The areas are split into cells of some millimetres. All squares of a cell share one plate, which is
//! joined to the copper in the middle of the cell. Between the plates are the coils that the copper is.

use crate::loops::Grounds;
use crate::net::Layered;
use ecad_board::Layer;
use ecad_geom::Pt;
use ecad_signal::Stack;
use std::collections::BTreeMap;

/// What a millimetre of empty space holds, in farads.
const SPACE: f64 = 8.854e-15;
/// Less than this, in farads, is as good as nothing beside any capacitor.
const LEAST: f64 = 2e-11;
/// So many cells along the longest side of an area, if they don't get larger or smaller than this, in
/// millimetres. At 1 GHz a wave in FR4 is 145 mm long.
const ALONG: f64 = 12.0;
const CELLS: (f64, f64) = (2.0, 10.0);
/// The copper around the middle of a cell that its plate is joined to, as a part of its side.
const MIDDLE: f64 = 0.06;

/// Some copper with the ground above and below it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plate {
    pub farads: f64,
    /// The part of the energy that the insulation turns to heat in each turn.
    pub loss: f64,
}

/// What lies between two layers of copper: how much charge it takes for each volt and square
/// millimetre, and how much of that is lost.
pub(crate) fn between(stack: &Stack, a: Layer, b: Layer) -> Option<Plate> {
    let (a, b) = (stack.position(a)?, stack.position(b)?);
    let sheets = stack.between[a.min(b)..a.max(b)].iter().flat_map(|i| &i.sheets);
    // Sheets on top of each other are capacitors in a row.
    let (mut row, mut lost) = (0.0, 0.0);
    for s in sheets.filter(|s| s.height > 0.0) {
        let own = s.height / s.permittivity.max(1.0);
        row += own;
        lost += own * s.loss;
    }
    (row > 0.0).then(|| Plate { farads: SPACE / row, loss: lost / row })
}

/// The plates of a net, each with the nodes that it is joined to. Cells get larger rather than more
/// than `most`, but each layer has one at least.
pub(crate) fn plates(stack: &Stack, grounds: &Grounds, layers: &[Layered], most: usize) -> Vec<(Plate, Vec<u32>)> {
    // Of each layer the squares over ground, with their place and what they hold.
    let mut all: Vec<Vec<(Pt, f64, f64, u32)>> = Vec::new();
    let (mut sum, mut longest) = (0.0, 0.0_f64);
    for Layered { layer, mesh, nodes, .. } in layers {
        let mut own = Vec::new();
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        for n in 0..mesh.squares.len() as u32 {
            let (at, area) = (mesh.center(n), mesh.side(n).powi(2));
            let (farads, loss) = grounds.holds(stack, *layer, at);
            if farads == 0.0 {
                continue;
            }
            for (k, v) in [at.x, at.y].into_iter().enumerate() {
                let v = f64::from(v) * 1e-6;
                (low[k], high[k]) = (low[k].min(v), high[k].max(v));
            }
            sum += farads * area;
            own.push((at, farads * area, loss, nodes[n as usize]));
        }
        longest = (0..2).map(|k| high[k] - low[k]).fold(longest, f64::max);
        all.push(own);
    }
    if sum < LEAST {
        return Vec::new();
    }
    let mut side = (longest / ALONG).clamp(CELLS.0, CELLS.1);
    loop {
        let cells = split(&all, side);
        if cells.len() <= most.max(all.len()) {
            return cells;
        }
        side *= 1.2;
    }
}

fn split(all: &[Vec<(Pt, f64, f64, u32)>], side: f64) -> Vec<(Plate, Vec<u32>)> {
    let mut out = Vec::new();
    for own in all {
        let mut cells: BTreeMap<(i32, i32), Vec<&(Pt, f64, f64, u32)>> = BTreeMap::new();
        let mm = |p: &Pt| (f64::from(p.x) * 1e-6, f64::from(p.y) * 1e-6);
        // The first and the last cell of an area are as large as all others.
        let low = own.iter().map(|s| mm(&s.0)).fold((f64::MAX, f64::MAX), |a, b| (a.0.min(b.0), a.1.min(b.1)));
        let high = own.iter().map(|s| mm(&s.0)).fold((f64::MIN, f64::MIN), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        let count = |low: f64, high: f64| ((high - low) / side).ceil().max(1.0);
        let (across, down) = (count(low.0, high.0), count(low.1, high.1));
        for s in own {
            let (x, y) = mm(&s.0);
            let of = |v: f64, low: f64, high: f64, count: f64| {
                ((v - low) / (high - low).max(1e-3) * count).min(count - 1.0) as i32
            };
            let place = (of(x, low.0, high.0, across), of(y, low.1, high.1, down));
            cells.entry(place).or_default().push(s);
        }
        for squares in cells.values() {
            let farads: f64 = squares.iter().map(|s| s.1).sum();
            let mean = |of: &dyn Fn(&(Pt, f64, f64, u32)) -> f64| {
                squares.iter().map(|s| s.1 * of(s)).sum::<f64>() / farads
            };
            let middle = (mean(&|s| mm(&s.0).0), mean(&|s| mm(&s.0).1));
            let loss = mean(&|s| s.2);
            let far = |s: &(Pt, f64, f64, u32)| (mm(&s.0).0 - middle.0).hypot(mm(&s.0).1 - middle.1);
            let nearest = squares.iter().map(|s| far(s)).fold(f64::MAX, f64::min);
            let reach = (MIDDLE * side).max(nearest + 1e-6);
            let mut nodes: Vec<u32> = squares.iter().filter(|s| far(s) <= reach).map(|s| s.3).collect();
            nodes.sort_unstable();
            nodes.dedup();
            out.push((Plate { farads, loss }, nodes));
        }
    }
    out
}
