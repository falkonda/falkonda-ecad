//! Lays the circuits that repeat on finished boards out like one of them, and checks what comes of it:
//! `trial BOARD... [--row] [--bare] [--most GROUPS] [--out FOLDER]`. Boards of people show whether anything gets worse by it.
//! With `--bare` the copies first lose their tracks and lie in a heap beside the board, as after an update from the
//! schematic, so it also shows whether they find their places.

use ecad_board::{Board, NetId};
use ecad_connect::Network;
use ecad_drc::Kind;
use ecad_geom::{MM, Rect, pt};
use ecad_repeat::{Place, Step, Wiring, Wish, circuits, copies, hanging, lay_out, open_inside};
use ecad_roles::Roles;
use ecad_shape::item::Outlines;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What a copy could break.
const KINDS: [Kind; 12] = [
    Kind::ShortingItems, Kind::Clearance, Kind::TracksCrossing, Kind::CourtyardsOverlap, Kind::HoleClearance, Kind::HoleToHole,
    Kind::CopperEdgeClearance, Kind::HolesCoLocated, Kind::TrackDangling, Kind::ViaDangling, Kind::PthInsideCourtyard, Kind::UnconnectedItems,
];

fn faults(board: &Board) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for f in ecad_drc::check(board.clone(), true).findings.iter().filter(|f| KINDS.contains(&f.kind)) {
        *out.entry(format!("{:?}", f.kind)).or_default() += 1;
    }
    out
}

fn filled(mut board: Board) -> Board {
    let poured = ecad_fill::refill(board.clone());
    board.edit("Fill zones", |e| poured.store(e)).expect("fills");
    board
}

/// The board with these parts in rows beside it, and without the tracks that only they need.
fn bare(board: &Board, parts: &[usize]) -> Board {
    let outlines = Outlines::without_rules(board, 5_000);
    let network = Network::new(&outlines);
    let own: HashSet<usize> = parts.iter().copied().collect();
    let mut gone = hanging(&network, parts);
    let is_inner = |n: NetId| {
        let mut on = board.footprints.iter().enumerate().filter(|(_, f)| f.pads.iter().any(|p| p.net == n));
        n != NetId::NONE && on.all(|(i, _)| own.contains(&i))
    };
    gone.extend(board.tracks.iter().filter(|t| is_inner(t.net)).map(|t| t.node));
    gone.extend(board.vias.iter().filter(|v| is_inner(v.net)).map(|v| v.node));
    gone.extend(board.zones.iter().filter(|z| is_inner(z.net)).map(|z| z.node));
    gone.sort_unstable();
    gone.dedup();
    let all = Rect::of(board.footprints.iter().flat_map(|f| f.pads.iter().map(|p| p.position)));
    let mut out = board.clone();
    let moves: Vec<_> = parts.iter().enumerate().map(|(k, &p)| {
        let (x, y) = ((k / 12) as i32, (k % 12) as i32);
        (board.footprints[p].node, all.min + pt(all.max.x - all.min.x + (40 + 15 * x) * MM, 15 * y * MM) - board.footprints[p].transform.translate)
    }).collect();
    out.edit("Heap", |e| {
        if !gone.is_empty() {
            e.delete(&gone)?;
        }
        moves.iter().try_for_each(|&(n, by)| e.translate(&[n], by))
    }).expect("moves");
    out
}

fn main() {
    let mut words = std::env::args().skip(1);
    let (mut files, mut wish, mut out, mut is_bare, mut most) = (Vec::new(), Wish::Best, None::<PathBuf>, false, usize::MAX);
    while let Some(w) = words.next() {
        match w.as_str() {
            "--row" => wish = Wish::Row,
            "--bare" => is_bare = true,
            "--most" => most = words.next().and_then(|n| n.parse().ok()).unwrap_or(most),
            "--out" => out = words.next().map(PathBuf::from),
            _ => files.push(w),
        }
    }
    for file in &files {
        let name = Path::new(file).file_stem().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        let board = match Board::open(Path::new(file)) {
            Ok(b) => b,
            Err(e) => {
                println!("{name}: {e}");
                continue;
            }
        };
        let roles = Roles::of(&board);
        let wiring = Wiring::new(&board, &roles);
        let start = Instant::now();
        let all = circuits(&wiring);
        let found_in = start.elapsed();
        if all.is_empty() {
            continue;
        }
        println!("{name}: {} parts, {} groups in {found_in:.1?}", board.footprints.len(), all.len());
        let before = faults(&filled(board.clone()));
        for (g, group) in all.iter().enumerate().take(most) {
            let open = |parts: &[usize], b: &Board| open_inside(b, parts);
            let parts = |c: usize| group[c].all().collect::<Vec<_>>();
            let best = (0..group.len()).min_by_key(|&c| (open(&parts(c), &board), c)).unwrap_or(0);
            let set = parts(best);
            let people = &board;
            let heap;
            let (board, wiring) = if is_bare {
                let moved: Vec<usize> = copies(&wiring, &set, &wiring).iter().flat_map(|c| c.all().collect::<Vec<_>>()).collect();
                heap = bare(&board, &moved);
                (&heap, Wiring::new(&heap, &roles))
            } else {
                (&board, Wiring::new(&board, &roles))
            };
            let start = Instant::now();
            let others = copies(&wiring, &set, &wiring);
            let matched = start.elapsed();
            let whole = others.iter().filter(|c| !c.parts.contains(&None)).count();
            let source = ecad_repeat::Circuit { parts: set.iter().map(|&p| Some(p)).collect(), ..group[best].clone() };
            let start = Instant::now();
            let done = lay_out(&wiring, &source, &wiring, &others.iter().collect::<Vec<_>>(), wish, Step::New("Lay out alike"));
            let took = start.elapsed();
            let done = match done {
                Ok(d) => d,
                Err(e) => {
                    println!("  {}: {e}", group[best].name);
                    continue;
                }
            };
            let mut places = [0; 5];
            let mut refused = 0;
            for c in &done.copies {
                match c {
                    Ok((s, _)) => places[match s.place {
                        Place::Here => 0,
                        Place::Near(_) => 1,
                        Place::InLine => 2,
                        Place::Free => 3,
                        Place::Beside => 4,
                    }] += 1,
                    Err(_) => refused += 1,
                }
            }
            let new = filled(done.board);
            let after = faults(&new);
            let kinds: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
            let get = |m: &BTreeMap<String, usize>, k: &String| m.get(k).copied().unwrap_or(0);
            let diff: Vec<String> = kinds.into_iter().filter(|k| get(&before, k) != get(&after, k))
                .map(|k| format!("{k} {}→{}", get(&before, k), get(&after, k))).collect();
            let inside: usize = others.iter().map(|c| open(&c.all().collect::<Vec<_>>(), &new)).sum();
            let own = open(&set, board);
            println!(
                "  {}{} of {} with {} parts, source {own} open: {} others ({whole} whole) in {matched:.0?}; here {}, near {}, line {}, free {}, beside {}, refused {refused}, removed {}; open inside {inside} (as in the source: {}); {} in {took:.0?}",
                group[best].name, if group[best].is_sheet { " (sheet)" } else { "" }, group.len(), set.len(), others.len(),
                places[0], places[1], places[2], places[3], places[4], done.removed, own * others.len(), diff.join(", "),
            );
            if is_bare {
                // Where people had put them.
                let is_same = |p: usize| new.footprints[p].transform.translate.distance(people.footprints[p].transform.translate) < 10_000.0;
                let same = others.iter().filter(|c| c.all().all(is_same)).count();
                println!("    {same} of {} exactly where people had put them", others.len());
            }
            if let Some(out) = &out {
                let _ = std::fs::write(out.join(format!("{name}-{g}.kicad_pcb")), new.doc.write(Default::default()));
            }
        }
    }
}
