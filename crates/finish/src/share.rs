//! Shares the inner layers for supplies out among all supplies that chips with a field of pins need.
//!
//! The largest supply of a layer covers all of it. The others get a way through it from pad to pad, as wide
//! as there is room, so that the pins in the middle of a chip find their copper right below.

use ecad_board::{Board, Layer, NetId};
use ecad_geom::{Nm, Pt, pt};
use ecad_poly::{PolySet, Polygon};
use ecad_roles::Roles;
use ecad_stackup::fields;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Cells of the raster are at least so large, and there are at most so many.
const FINEST: Nm = 200_000;
const MOST: f64 = 600e3;
/// Around the pads of other nets on the same layer it is this tight, as their vias go there.
const PAD: Nm = 500_000;
/// What a cell so near to one costs, where others cost 1, and what a pad that is left out costs.
const TIGHT: u32 = 6;
const LEFT_OUT: u64 = 400;
/// Areas get wider than their way by at most this on each side.
const WIDEST: Nm = 3_000_000;

/// An area for one supply on a layer that belongs to another.
pub(crate) struct Share {
    pub layer: Layer,
    pub net: NetId,
    pub area: PolySet,
}

/// The supplies among `nets` that chips with a field of pins need, those with the most pins below them first.
pub(crate) fn hungry(board: &Board, roles: &Roles, nets: &[NetId]) -> Vec<NetId> {
    let mut pins: HashMap<NetId, usize> = HashMap::new();
    for field in fields(board, roles) {
        let chip = board.footprints.iter().filter(|f| f.reference() == field.reference);
        for pad in chip.flat_map(|f| &f.pads).filter(|p| nets.contains(&p.net) && field.supplies.contains(&p.net)) {
            *pins.entry(pad.net).or_default() += 1;
        }
    }
    let mut all: Vec<_> = pins.into_iter().map(|(net, n)| (Reverse(n), net.0)).collect();
    all.sort_unstable();
    all.into_iter().map(|(_, net)| NetId(net)).collect()
}

/// A raster over the board.
struct Raster {
    min: Pt,
    cell: Nm,
    columns: i32,
    rows: i32,
    is_board: Vec<bool>,
}

impl Raster {
    fn new(area: &PolySet) -> Raster {
        let bounds = area.bounds();
        let (w, h) = bounds.size();
        let cell = ((w as f64 * h as f64 / MOST).sqrt() as Nm).max(FINEST);
        let count = |size: i64| (size / i64::from(cell) + 1) as i32;
        let mut r = Raster { min: bounds.min, cell, columns: count(w), rows: count(h), is_board: Vec::new() };
        let mut inside = area.clone();
        inside.inflate(-cell, ecad_poly::Corners::ChamferAcute, cell / 4);
        r.is_board = (0..r.columns * r.rows).map(|i| inside.contains(r.middle(i as usize))).collect();
        r
    }

    fn middle(&self, i: usize) -> Pt {
        let (x, y) = (i as i32 % self.columns, i as i32 / self.columns);
        pt(self.min.x + x * self.cell + self.cell / 2, self.min.y + y * self.cell + self.cell / 2)
    }

    fn at(&self, p: Pt) -> Option<usize> {
        let (x, y) = ((p.x - self.min.x) / self.cell, (p.y - self.min.y) / self.cell);
        let is_there = p.x >= self.min.x && p.y >= self.min.y && x < self.columns && y < self.rows;
        is_there.then(|| (y * self.columns + x) as usize)
    }

    fn beside(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (columns, rows) = (self.columns, self.rows);
        let (x, y) = (i as i32 % columns, i as i32 / columns);
        let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().map(move |(dx, dy)| (x + dx, y + dy));
        sides.filter(move |(x, y)| (0..columns).contains(x) && (0..rows).contains(y)).map(move |(x, y)| (y * columns + x) as usize)
    }

    /// The cells around a place, up to a distance.
    fn around(&self, p: Pt, far: Nm) -> Vec<usize> {
        let n = far / self.cell + 1;
        let places = (-n..=n).flat_map(|y| (-n..=n).map(move |x| (x, y)));
        let places = places.map(|(x, y)| pt(p.x + x * self.cell, p.y + y * self.cell));
        places.filter_map(|q| self.at(q)).filter(|&i| self.middle(i).distance(p) <= f64::from(far)).collect()
    }

    /// The shape of all cells that `is_in`, with its steps evened out.
    fn shape(&self, is_in: impl Fn(usize) -> bool) -> PolySet {
        let mut all = PolySet::new();
        for y in 0..self.rows {
            let mut x = 0;
            while x < self.columns {
                let start = x;
                while x < self.columns && is_in((y * self.columns + x) as usize) {
                    x += 1;
                }
                if x > start {
                    let (l, t) = (self.min.x + start * self.cell, self.min.y + y * self.cell);
                    let (r, b) = (self.min.x + x * self.cell, t + self.cell);
                    all.push(vec![pt(l, t), pt(r, t), pt(r, b), pt(l, b)]);
                }
                x += 1;
            }
        }
        all.simplify();
        for p in &mut all.polygons {
            for ring in p.rings_mut() {
                *ring = ecad_poly::simplify_ring(ring, self.cell * 3 / 4);
            }
        }
        all.polygons.retain(|p: &Polygon| p.outline.len() > 2);
        all.fracture();
        all
    }
}

/// One layer while it is shared out.
struct Sheet {
    layer: Layer,
    base: NetId,
    /// Whose each cell is: 0 for the base, else the number of the share from 1.
    owner: Vec<u8>,
    nets: Vec<NetId>,
}

/// The way through a layer that joins the pads of a net, and what it costs.
struct Way {
    cost: u64,
    cells: Vec<usize>,
}

/// Areas for the `nets`, each on the layer where its way is best. Each layer has a net that covers the rest.
pub(crate) fn share(board: &Board, area: &PolySet, layers: &[(Layer, NetId)], nets: &[NetId]) -> Vec<Share> {
    let raster = Raster::new(area);
    let free = vec![0; raster.is_board.len()];
    let sheet = |&(layer, base): &(Layer, NetId)| Sheet { layer, base, owner: free.clone(), nets: Vec::new() };
    let mut sheets: Vec<Sheet> = layers.iter().map(sheet).collect();
    let nets = &nets[..nets.len().min(usize::from(u8::MAX) - 1)];
    for (i, &net) in nets.iter().enumerate() {
        let ways = sheets.iter().map(|s| way(board, &raster, s, net, &nets[i + 1..]));
        let Some((best, way)) = ways.enumerate().min_by_key(|(_, w)| w.cost) else { break };
        let sheet = &mut sheets[best];
        sheet.nets.push(net);
        let own = sheet.nets.len() as u8;
        way.cells.iter().for_each(|&c| sheet.owner[c] = own);
    }
    let mut out = Vec::new();
    for mut sheet in sheets {
        widen(board, &raster, &mut sheet);
        for (i, &net) in sheet.nets.iter().enumerate() {
            let area = raster.shape(|c| usize::from(sheet.owner[c]) == i + 1);
            out.push(Share { layer: sheet.layer, net, area });
        }
    }
    out
}

/// Where the pads of a net are that a layer has to reach, which is all that no wide copper reaches else.
fn pads(board: &Board, net: NetId) -> impl Iterator<Item = Pt> + '_ {
    board.footprints.iter().flat_map(|f| &f.pads).filter(move |p| p.net == net).map(|p| p.position)
}

/// Joins the pads of a net, each time with the one that is nearest to what is joined already. It keeps away
/// from the pads of nets that are on this layer, or may still come to it.
fn way(board: &Board, raster: &Raster, sheet: &Sheet, net: NetId, to_come: &[NetId]) -> Way {
    let mut price: Vec<u32> = raster.is_board.iter().map(|b| u32::from(*b)).collect();
    for (cell, owner) in price.iter_mut().zip(&sheet.owner) {
        if *owner != 0 {
            *cell = 0;
        }
    }
    for other in sheet.nets.iter().chain(to_come).chain([&sheet.base]) {
        for p in pads(board, *other) {
            for c in raster.around(p, PAD) {
                if price[c] != 0 {
                    price[c] = TIGHT;
                }
            }
        }
    }
    let mut goals: Vec<usize> = pads(board, net).filter_map(|p| raster.at(p)).filter(|&c| price[c] != 0).collect();
    goals.sort_unstable();
    goals.dedup();
    let all = pads(board, net).count();
    let mut is_goal = vec![false; price.len()];
    goals.iter().for_each(|&c| is_goal[c] = true);
    // The way begins at the chip with the most pins of the net, where it matters the most.
    let most = board.footprints.iter().max_by_key(|f| f.pads.iter().filter(|p| p.net == net).count());
    let first = most.into_iter().flat_map(|f| &f.pads).filter(|p| p.net == net).find_map(|p| {
        raster.at(p.position).filter(|&c| price[c] != 0)
    });
    let Some(first) = first.or(goals.first().copied()) else { return Way { cost: LEFT_OUT * all as u64, cells: Vec::new() } };
    let mut far = vec![u32::MAX; price.len()];
    let mut from = vec![u32::MAX; price.len()];
    let mut heap = BinaryHeap::from([Reverse((0u32, first as u32))]);
    far[first] = 0;
    let (mut cells, mut cost, mut open) = (vec![first], 0, goals.len());
    let mut is_way = vec![false; price.len()];
    is_way[first] = true;
    while let Some(Reverse((d, c))) = heap.pop() {
        let c = c as usize;
        if d > far[c] {
            continue;
        }
        if is_goal[c] {
            is_goal[c] = false;
            open -= 1;
            cost += u64::from(d);
            let mut at = c;
            while !is_way[at] {
                is_way[at] = true;
                cells.push(at);
                far[at] = 0;
                heap.push(Reverse((0, at as u32)));
                at = from[at] as usize;
            }
            if open == 0 {
                break;
            }
            if c != first {
                continue;
            }
        }
        for n in raster.beside(c) {
            let d = d.saturating_add(price[n]);
            if price[n] != 0 && d < far[n] {
                (far[n], from[n]) = (d, c as u32);
                heap.push(Reverse((d, n as u32)));
            }
        }
    }
    let missed = all - goals.len() + open;
    Way { cost: cost + LEFT_OUT * missed as u64, cells }
}

/// Lets all areas of a layer grow at the same speed until they meet, or the pads of others.
fn widen(board: &Board, raster: &Raster, sheet: &mut Sheet) {
    let mut kept: Vec<u8> = vec![u8::MAX; sheet.owner.len()];
    for (i, net) in [sheet.base].iter().chain(&sheet.nets).enumerate() {
        for p in pads(board, *net) {
            raster.around(p, PAD).into_iter().for_each(|c| kept[c] = i as u8);
        }
    }
    let mut edge: Vec<usize> = (0..sheet.owner.len()).filter(|&c| sheet.owner[c] != 0).collect();
    for _ in 0..WIDEST / raster.cell {
        let mut next = Vec::new();
        for &c in &edge {
            let own = sheet.owner[c];
            for n in raster.beside(c) {
                if sheet.owner[n] == 0 && raster.is_board[n] && (kept[n] == u8::MAX || kept[n] == own) {
                    sheet.owner[n] = own;
                    next.push(n);
                }
            }
        }
        edge = next;
    }
}

/// The gap around other copper in an area, which is also the thinnest copper left in it, in millimetres: what
/// is usual, or a third of the room between two vias under the chip with the closest pins.
pub(crate) fn thin(board: &Board, roles: &Roles, via: f64) -> f64 {
    const USUAL: f64 = 0.25;
    const THINNEST: f64 = 0.1;
    let finest = fields(board, roles).iter().map(|f| f.pitch).min();
    let Some(pitch) = finest else { return USUAL };
    (((f64::from(pitch) / 1e6 - via) / 3.0 * 100.0 + 1e-6).floor() / 100.0).clamp(THINNEST, USUAL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_board::BLANK;
    use ecad_shape::closed::board_area;

    /// A board of 30 x 30 mm with a chip of 12 x 12 pins, 0.8 mm apart: four supplies in its middle, each in a
    /// corner of its own, ground around them, signals outside.
    fn board() -> Board {
        let net = |x: i32, y: i32| match (x.min(11 - x).min(y).min(11 - y), x < 6, y < 6) {
            (3.., true, true) => "+1V0",
            (3.., false, true) => "+1V8",
            (3.., true, false) => "+2V5",
            (3.., false, false) => "+3V3",
            (2, ..) => "GND",
            _ => "",
        };
        let pads: String = (0..144).map(|i| {
            let (x, y) = (i % 12, i / 12);
            let name = match net(x, y) {
                "" => format!("S{i}"),
                name => name.to_owned(),
            };
            let (at_x, at_y) = (f64::from(x) * 0.8 - 4.4, f64::from(y) * 0.8 - 4.4);
            format!("(pad \"{}{y}\" smd circle (at {at_x:.1} {at_y:.1}) (size 0.4 0.4) (layers \"F.Cu\") (net \"{name}\"))", (b'A' + x as u8) as char)
        }).collect();
        let edge = "(gr_rect (start 0 0) (end 30 30) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";
        let chip = format!("(footprint \"x:chip\" (layer \"F.Cu\") (at 15 15) (property \"Reference\" \"U1\" (at 0 0) (layer \"F.SilkS\")) {pads})");
        let plug: String = ["+1V0", "+1V8", "+2V5", "+3V3", "GND"].iter().enumerate().map(|(i, name)| {
            format!("(pad \"{}\" smd rect (at {i} 0) (size 0.6 1) (layers \"F.Cu\") (net \"{name}\"))", i + 1)
        }).collect();
        let plug = format!("(footprint \"x:plug\" (layer \"F.Cu\") (at 5 3) (property \"Reference\" \"J1\" (at 0 0) (layer \"F.SilkS\")) {plug})");
        let text = BLANK.trim_end().strip_suffix(')').unwrap().to_owned() + edge + &chip + &plug + ")";
        Board::open_as("chip.kicad_pcb".as_ref(), text).unwrap()
    }

    #[test]
    fn each_supply_reaches_all_its_pins() {
        let board = board();
        let roles = Roles::of(&board);
        let named = |name: &str| NetId(board.nets.iter().position(|n| n == name).unwrap() as u32);
        let nets = ["+1V0", "+1V8", "+2V5", "+3V3"].map(named);
        assert_eq!(hungry(&board, &roles, &nets).len(), 4);
        let base = named("+3V3");
        let layer = Layer::B_CU;
        let shares = share(&board, &board_area(&board, 5_000).area, &[(layer, base)], &nets[..3]);
        assert_eq!(shares.len(), 3);
        for pad in board.footprints.iter().flat_map(|f| &f.pads) {
            let own: Vec<NetId> = shares.iter().filter(|s| s.area.contains(pad.position)).map(|s| s.net).collect();
            if nets[..3].contains(&pad.net) {
                assert_eq!(own, [pad.net], "{}", pad.number);
            } else if pad.net == base {
                assert!(own.is_empty(), "{} lost its own supply", pad.number);
            }
        }
    }

    #[test]
    fn gaps_leave_copper_between_the_vias() {
        let board = board();
        let roles = Roles::of(&board);
        assert_eq!(thin(&board, &roles, 0.4), 0.13);
        assert_eq!(thin(&board, &roles, 0.6), 0.1);
        assert_eq!(thin(&Board::open_as("x.kicad_pcb".as_ref(), BLANK).unwrap(), &roles, 0.4), 0.25);
    }

    #[test]
    fn sizes_follow_the_closest_pins() {
        let mut board = board();
        let roles = Roles::of(&board);
        let why = crate::fine::fit_chips(&mut board, &roles).unwrap();
        assert!(why.contains("0.1 mm") && why.contains("U1") && why.contains("0.80 mm"), "{why}");
        assert_eq!(crate::fine::via_width(&board), 0.45);
        assert!(crate::fine::fit_chips(&mut board, &roles).is_none(), "they fit now");
        // What somebody chose stays.
        let theirs = r#"{"net_settings":{"classes":[{"name":"Default","track_width":0.25,"clearance":0.2,"via_diameter":0.8,"via_drill":0.4}]}}"#;
        board.beside.settings = Some(theirs.into());
        assert!(crate::fine::fit_chips(&mut board, &roles).unwrap().contains("too large"));
        assert_eq!(crate::fine::via_width(&board), 0.8);
    }
}
