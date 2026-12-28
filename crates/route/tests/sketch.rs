//! Real boards, with tracks laid along lines as a person draws them.

use ecad_board::{Board, Layer, LayerSet, NetId};
use ecad_drc::Kind;
use ecad_geom::{Nm, Pt, Vec2, pt};
use ecad_route::{Copper, Router, Settings, Sketch, Stroke, Wish};
use ecad_rules::Rules;
use ecad_shape::Places;
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const MM: Nm = 1_000_000;

/// What is too close to each other, other than to filled areas.
fn too_close(board: &Board) -> Vec<String> {
    let close = [
        Kind::Clearance,
        Kind::ShortingItems,
        Kind::TracksCrossing,
        Kind::HoleClearance,
        Kind::CopperEdgeClearance,
        Kind::TrackWidth,
    ];
    let found = ecad_drc::check(board.clone(), true).findings;
    let is_fill = |f: &ecad_drc::Finding<Kind>| {
        f.items.iter().any(|i| i.name.contains("one") || i.name.contains("eardrop"))
    };
    let bad = found.iter().filter(|f| close.contains(&f.kind) && !is_fill(f));
    bad.map(|f| format!("{} at {:?}: {:?}", f.message, f.at, f.items)).collect()
}

/// What some engineer joined with tracks on one layer from one part to another.
struct Group {
    parts: (u32, u32),
    layer: Layer,
    nets: Vec<NetId>,
    /// The way of the one in the middle.
    way: Vec<Pt>,
}

/// The corners of a track without branches, from one end to the other.
fn way_of(board: &Board, net: NetId, from: Pt) -> Option<Vec<Pt>> {
    let mut left: Vec<[Pt; 2]> = Vec::new();
    for t in board.tracks.iter().filter(|t| t.net == net) {
        left.push([t.start, t.end]);
    }
    let mut out = vec![from];
    while !left.is_empty() {
        let last = *out.last()?;
        let off = |p: Pt| (p - last).vec().length();
        let near = |s: &[Pt; 2]| off(s[0]).min(off(s[1]));
        let next = (0..left.len()).min_by(|&a, &b| near(&left[a]).total_cmp(&near(&left[b])))?;
        let [a, b] = left.swap_remove(next);
        if near(&[a, b]) > f64::from(MM) {
            return None;
        }
        out.push(if off(a) < off(b) { b } else { a });
    }
    Some(out)
}

fn groups(board: &Board) -> Vec<Group> {
    let mut out: BTreeMap<_, Vec<(NetId, Pt)>> = BTreeMap::new();
    for net in (1..board.nets.len() as u32).map(NetId) {
        let pads = board.footprints.iter().enumerate().flat_map(|(f, footprint)| {
            footprint.pads.iter().filter(|p| p.net == net).map(move |p| (f as u32, p))
        });
        let pads: Vec<_> = pads.collect();
        let [(f, a), (g, b)] = pads[..] else { continue };
        let mut tracks = board.tracks.iter().filter(|t| t.net == net);
        let Some(first) = tracks.next() else { continue };
        let is_on = |l: LayerSet| l.contains(first.layer);
        let is_plain = tracks.all(|t| t.layer == first.layer)
            && board.vias.iter().all(|v| v.net != net)
            && is_on(a.layers)
            && is_on(b.layers);
        if f != g && is_plain {
            out.entry((f, g, first.layer.name())).or_default().push((net, a.position));
        }
    }
    let mut all = Vec::new();
    for ((f, g, _), nets) in out {
        let (net, from) = nets[nets.len() / 2];
        let layer = board.tracks.iter().find(|t| t.net == net).unwrap().layer;
        let Some(way) = way_of(board, net, from) else { continue };
        let nets = nets.into_iter().map(|n| n.0).collect();
        all.push(Group { parts: (f, g), layer, nets, way });
    }
    all
}

/// As a hand draws it: with many points, none quite where it should be.
fn shaky(way: &[Pt], off: Nm) -> Vec<Pt> {
    let mut out = Vec::new();
    for w in way.windows(2) {
        let long = (w[1] - w[0]).vec().length();
        let count = (long / 700_000.0).ceil().max(1.0) as usize;
        for i in 0..count {
            let n = out.len() as f64;
            let aside = pt(((n * 0.9).sin() * f64::from(off)) as Nm, ((n * 1.3).cos() * f64::from(off)) as Nm);
            let at = w[0].vec() + (w[1] - w[0]).vec().scaled(i as f64 / count as f64);
            out.push(Vec2::round(at) + aside);
        }
    }
    out.extend(way.last());
    out
}

/// Takes tracks from one part to another off real boards, and lays them along a shaky line where
/// one of them was. `ROUTE_BOARDS` is a list of files, `ROUTE_CHECK` runs the design checks,
/// `ROUTE_DETOUR` draws a line that swings out instead, `ROUTE_TALK` tells about each group,
/// `ROUTE_SAVE` is a folder for the boards, `ROUTE_ONLY` the number of one group, `ROUTE_PATIENCE` the seconds for each.
#[test]
#[ignore = "needs boards"]
fn lays_what_was_drawn() {
    let is_set = |name: &str| std::env::var_os(name).is_some();
    let (checks, detour, talks) = (is_set("ROUTE_CHECK"), is_set("ROUTE_DETOUR"), is_set("ROUTE_TALK"));
    let seconds = std::env::var("ROUTE_PATIENCE").map_or(5, |t| t.parse().unwrap());
    let patience = Duration::from_secs(seconds);
    let save = std::env::var("ROUTE_SAVE").ok();
    let only: Option<usize> = std::env::var("ROUTE_ONLY").ok().map(|n| n.parse().unwrap());
    let files = std::env::var("ROUTE_BOARDS").expect("ROUTE_BOARDS lists boards");
    let files: Vec<&str> = files.lines().filter(|l| !l.is_empty()).collect();
    let next = AtomicUsize::new(0);
    // Tracks, how many of them were laid, with other layers, off the line, and what broke rules.
    let sums = Mutex::new(([0usize; 5], Vec::<Duration>::new()));
    let work = || {
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            let board = Board::open(std::path::Path::new(file)).unwrap();
            for (number, group) in groups(&board).into_iter().enumerate() {
                if only.is_some_and(|o| o != number) {
                    continue;
                }
                let nets: HashSet<NetId> = group.nets.iter().copied().collect();
                let tracks = board.tracks.iter().filter(|t| nets.contains(&t.net));
                let nodes: Vec<_> = tracks.map(|t| t.node).collect();
                let mut bare = board.clone();
                bare.edit("Remove", |e| e.delete(&nodes)).unwrap();
                let rules = Rules::load(&bare, &Places::new(&bare));
                let places = Places::with_rules(&bare, &rules);
                let mut router = Router::new(rules.on(&bare, &places), Settings::default());
                let (a, b) = group.parts;
                let ties = router.ties_between(a, b, &|n| !nets.contains(&n));
                let way = match detour {
                    true => {
                        let (from, to) = (group.way[0], *group.way.last().unwrap());
                        let across = (to - from).vec().scaled(0.3);
                        let middle = from.vec() + (to - from).vec().scaled(0.5);
                        vec![from, (middle + Vec2::new(-across.y, across.x)).round(), to]
                    }
                    false => group.way.clone(),
                };
                let points = shaky(&way, 300_000);
                let strokes = vec![Stroke { layer: group.layer, points: points.clone() }];
                let sketch = Sketch { strokes, near: MM, may_change_layer: true };
                let begin = Instant::now();
                let wish = |_, _| Wish::default();
                let done = router.follow_sketch(&ties, &sketch, &wish, patience);
                let took = begin.elapsed();
                let changes = router.changes();
                let mut after = bare.clone();
                after.edit("Route", |e| changes.apply(e)).unwrap();
                let far = |p: Pt| {
                    let sides = points.windows(2).map(|w| {
                        let (d, v) = ((w[1] - w[0]).vec(), (p - w[0]).vec());
                        let on = (d.dot(v) / d.dot(d).max(1.0)).clamp(0.0, 1.0);
                        (v - d.scaled(on)).length()
                    });
                    sides.fold(f64::MAX, f64::min) / f64::from(MM)
                };
                let new = changes.added.iter().filter_map(|a| match &a.copper {
                    Copper::Track(t) if nets.contains(&t.net) => Some(t),
                    _ => None,
                });
                let farthest = new.map(|t| far(t.start).max(far(t.end))).fold(0.0, f64::max);
                let mut broken = Vec::new();
                if checks {
                    let old = too_close(&bare);
                    broken = too_close(&after);
                    broken.retain(|b| !old.contains(b));
                }
                if let Some(dir) = &save {
                    let name = std::path::Path::new(file).file_stem().unwrap().to_string_lossy();
                    for (when, board) in [("before", &bare), ("after", &after)] {
                        let text = board.doc.write(Default::default());
                        std::fs::write(format!("{dir}/{name}-{number}-{when}.kicad_pcb"), text)
                            .unwrap();
                    }
                }
                if talks || !broken.is_empty() {
                    let name = |f: u32| board.footprints[f as usize].reference().to_owned();
                    println!(
                        "{file} {number}: {} to {}, {} of {} ({} with vias), up to {farthest:.1} mm off, {took:.0?}",
                        name(a),
                        name(b),
                        done.laid.len(),
                        nets.len(),
                        done.changed_layer,
                    );
                    broken.iter().take(3).for_each(|b| println!("    {b}"));
                }
                let mut sums = sums.lock().unwrap();
                sums.0[0] += nets.len();
                sums.0[1] += done.laid.len();
                sums.0[2] += done.changed_layer;
                sums.0[3] += usize::from(farthest > 4.0);
                sums.0[4] += usize::from(!broken.is_empty());
                sums.1.push(took);
            }
        }
    };
    let threads = std::env::var("ROUTE_THREADS").map_or(3, |t| t.parse().unwrap());
    std::thread::scope(|s| (0..threads).for_each(|_| drop(s.spawn(work))));
    let ([all, laid, vias, far, worse], mut took) = sums.into_inner().unwrap();
    took.sort_unstable();
    let part = |part: usize| took.get((took.len().max(1) - 1) * part / 100).copied().unwrap_or_default();
    println!("{} lines for {all} tracks: {laid} laid, {vias} of them with vias", took.len());
    println!("{far} lines with a track far off; {worse} break rules");
    println!("half {:.0?}, 90% {:.0?}, slowest {:.0?}", part(50), part(90), part(100));
}
