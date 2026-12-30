//! What people do on the boards that they routed, to see what a router has to be able to do.
//! `habits BOARD...` prints one line for each board and then how many boards have what.

use ecad_board::{Board, Layer, NetId, Pad, PadKind, PadShape, Track, ViaKind};
use ecad_geom::{Pt, Rect};
use std::collections::{BTreeMap, HashMap, HashSet};

/// What is counted, with how much of it a board needs before it counts as a habit.
const NAMES: [(&str, usize); 14] = [
    ("blind or buried vias", 1), ("laser vias", 1), ("vias in small pads", 3), ("necks at pads", 5), ("narrow between balls", 5), ("curved tracks", 5), ("other angles", 10),
    ("teardrops", 1), ("areas of supplies", 1), ("supply areas on outer layers", 1), ("tracks side by side, % of length", 15), ("via sizes", 3), ("areas with rules of their own", 1), ("tracks without mask", 1),
];

fn main() {
    let mut totals: BTreeMap<(bool, usize), usize> = BTreeMap::new();
    let mut boards = [0; 2];
    for path in std::env::args().skip(1) {
        let Ok(board) = Board::open(path.as_ref()) else { continue };
        let layers = board.layers.iter().filter(|l| l.layer.is_copper()).count();
        if board.tracks.len() < 100 {
            continue;
        }
        let of = habits(&board);
        let is_large = layers > 2;
        boards[is_large as usize] += 1;
        for (i, &n) in of.iter().enumerate() {
            *totals.entry((is_large, i)).or_default() += (n >= NAMES[i].1) as usize;
        }
        println!("{layers:3} {} {path}", of.map(|n| format!("{n:5}")).join(" "));
    }
    println!("\n{:36} 2 layers ({})  more ({})", "boards with", boards[0], boards[1]);
    for (i, name) in NAMES.iter().enumerate() {
        let of = |is_large| totals.get(&(is_large, i)).copied().unwrap_or(0);
        println!("{:36} {:8} {:12}", format!("{} (from {})", name.0, name.1), of(false), of(true));
    }
}

fn habits(board: &Board) -> [usize; 14] {
    let of_kind = |kinds: &[ViaKind]| board.vias.iter().filter(|v| kinds.contains(&v.kind)).count();
    // Pads with their nets, and whether they are small ones to solder on.
    let pads: Vec<(NetId, &Pad, bool)> = board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.net != NetId::NONE).map(|p| {
        let size = p.stack.on(p.layers.iter().next().unwrap_or(Layer::F_CU)).size;
        (p.net, p, p.kind == PadKind::Smd && p.drill.is_none() && size.x.min(size.y) < 1_000_000)
    }).collect();
    let is_in = |p: &Pad, at: Pt| {
        let size = p.stack.on(p.layers.iter().next().unwrap_or(Layer::F_CU)).size;
        let off = (at.vec() - p.position.vec()).rotated(ecad_geom::Angle(-p.angle.0));
        off.x.abs() <= size.x as f64 / 2.0 && off.y.abs() <= size.y as f64 / 2.0
    };
    let mut of_net: HashMap<NetId, Vec<usize>> = HashMap::new();
    pads.iter().enumerate().for_each(|(i, p)| of_net.entry(p.0).or_default().push(i));
    let pad_at = |net: NetId, at: Pt| of_net.get(&net).and_then(|l| l.iter().copied().find(|&i| is_in(pads[i].1, at)));
    let in_pads = board.vias.iter().filter(|v| pad_at(v.net, v.position).is_some_and(|i| pads[i].2)).count();
    let mut ends: HashMap<(NetId, Pt), Vec<&Track>> = HashMap::new();
    board.tracks.iter().for_each(|t| [t.start, t.end].into_iter().for_each(|p| ends.entry((t.net, p)).or_default().push(t)));
    let long = |t: &Track| t.start.distance(t.end);
    // Narrow for a short way at a pad, then wider.
    let is_neck = |t: &&Track| long(t) < 2e6 && [(t.start, t.end), (t.end, t.start)].iter().any(|&(at, other)| {
        pad_at(t.net, at).is_some() && ends[&(t.net, other)].iter().any(|o| o.layer == t.layer && o.width as f64 > 1.2 * t.width as f64)
    });
    let necks = board.tracks.iter().filter(is_neck).count();
    // The same below chips with balls, wherever it gets wider.
    let grids: Vec<Rect> = board.footprints.iter().filter(|f| {
        let round = f.pads.iter().filter(|p| p.kind == PadKind::Smd && matches!(p.stack.on(Layer::F_CU).shape, PadShape::Circle)).count();
        round > 40
    }).map(|f| Rect::of(f.pads.iter().map(|p| p.position))).collect();
    let mut widest: HashMap<NetId, i32> = HashMap::new();
    board.tracks.iter().for_each(|t| { let w = widest.entry(t.net).or_default(); *w = (*w).max(t.width) });
    let between = board.tracks.iter().filter(|t| grids.iter().any(|g| g.contains(t.start) && g.contains(t.end)) && (t.width as f64) < 0.85 * widest[&t.net] as f64).count();
    let curved = board.tracks.iter().filter(|t| t.mid.is_some()).count();
    let is_odd = |t: &&Track| {
        let (x, y) = ((t.end.x as f64 - t.start.x as f64).abs(), (t.end.y as f64 - t.start.y as f64).abs());
        t.mid.is_none() && x.hypot(y) > 5e5 && x.min(y).min((x - y).abs()) > 0.02 * x.max(y)
    };
    let odd = board.tracks.iter().filter(is_odd).count();
    let teardrops = board.zones.iter().filter(|z| z.teardrop.is_some()).count();
    let is_ground = |n: NetId| board.nets[n.0 as usize].to_string().to_uppercase().contains("GND");
    let supplies: Vec<_> = board.zones.iter().filter(|z| z.keepout.is_none() && z.teardrop.is_none() && z.net != NetId::NONE && !is_ground(z.net)).collect();
    let outer = supplies.iter().filter(|z| z.layers.contains(Layer::F_CU) || z.layers.contains(Layer::B_CU)).count();
    let sizes: HashSet<_> = board.vias.iter().map(|v| (v.largest_size(), v.drill)).collect();
    let areas = board.zones.iter().filter(|z| z.keepout.is_some() && !z.name.is_empty()).count();
    let bare = board.tracks.iter().filter(|t| t.mask_opening).count();
    [of_kind(&[ViaKind::Blind, ViaKind::Buried]), of_kind(&[ViaKind::Micro]), in_pads, necks, between, curved, odd, teardrops, supplies.len(), outer, side_by_side(board), sizes.len(), areas, bare]
}

/// How many percent of the length of all tracks have one of another net right beside them for at least 3 mm.
fn side_by_side(board: &Board) -> usize {
    const LONG: f64 = 3e6;
    let all: Vec<&Track> = board.tracks.iter().filter(|t| t.mid.is_none() && t.start.distance(t.end) > LONG).collect();
    let total: f64 = board.tracks.iter().map(|t| t.start.distance(t.end)).sum();
    let is_beside = |t: &Track, o: &Track| {
        if t.layer != o.layer || t.net == o.net { return false }
        let (a, d) = (t.start.vec(), t.end.vec() - t.start.vec());
        let long = d.length();
        let (p, q) = (o.start.vec() - a, o.end.vec() - a);
        let far = |v: ecad_geom::Vec2| d.cross(v).abs() / long;
        let along = |v: ecad_geom::Vec2| d.dot(v) / long;
        let near = 2.5 * (t.width + o.width) as f64 / 2.0 + 1e5;
        let shared = along(p).max(along(q)).min(long) - along(p).min(along(q)).max(0.0);
        far(p) < near && far(q) < near && shared > LONG
    };
    let beside: f64 = all.iter().filter(|t| all.iter().any(|o| is_beside(t, o))).map(|t| t.start.distance(t.end)).sum();
    (100.0 * beside / total.max(1.0)) as usize
}
