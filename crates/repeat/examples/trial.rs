//! Lays the circuits that repeat on finished boards out like one of them, and checks what comes of it:
//! `trial BOARD... [--row] [--out FOLDER]`. Boards of people show whether anything gets worse by it.

use ecad_board::Board;
use ecad_drc::Kind;
use ecad_repeat::{Place, Wiring, Wish, circuits, copies, lay_out, open_inside};
use ecad_roles::Roles;
use std::collections::BTreeMap;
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

fn main() {
    let mut words = std::env::args().skip(1);
    let (mut files, mut wish, mut out) = (Vec::new(), Wish::Best, None::<PathBuf>);
    while let Some(w) = words.next() {
        match w.as_str() {
            "--row" => wish = Wish::Row,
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
        for (g, group) in all.iter().enumerate() {
            let open = |parts: &[usize], b: &Board| open_inside(b, parts);
            let parts = |c: usize| group[c].all().collect::<Vec<_>>();
            let best = (0..group.len()).min_by_key(|&c| (open(&parts(c), &board), c)).unwrap_or(0);
            let set = parts(best);
            let start = Instant::now();
            let others = copies(&wiring, &set, &wiring);
            let matched = start.elapsed();
            let whole = others.iter().filter(|c| !c.parts.contains(&None)).count();
            let source = ecad_repeat::Circuit { parts: set.iter().map(|&p| Some(p)).collect(), ..group[best].clone() };
            let start = Instant::now();
            let done = lay_out(&wiring, &source, &wiring, &others.iter().collect::<Vec<_>>(), wish, "Lay out alike");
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
            let own = open(&set, &board);
            println!(
                "  {}{} of {} with {} parts, source {own} open: {} others ({whole} whole) in {matched:.0?}; here {}, near {}, line {}, free {}, beside {}, refused {refused}, removed {}; open inside {inside} (as in the source: {}); {} in {took:.0?}",
                group[best].name, if group[best].is_sheet { " (sheet)" } else { "" }, group.len(), set.len(), others.len(),
                places[0], places[1], places[2], places[3], places[4], done.removed, own * others.len(), diff.join(", "),
            );
            if let Some(out) = &out {
                let _ = std::fs::write(out.join(format!("{name}-{g}.kicad_pcb")), new.doc.write(Default::default()));
            }
        }
    }
}
