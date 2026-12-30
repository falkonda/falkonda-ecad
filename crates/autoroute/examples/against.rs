//! Lets another router do the same work, for comparisons. Any that speaks Specctra will do:
//!
//! 1. `against strip BOARD FOLDER` writes the board without its tracks, as our own router gets it.
//! 2. `kicad-cli pcb export specctra` makes a `.dsn` of it, the other router a `.ses` of that.
//! 3. `against add FOLDER/BOARD FILE.ses OUT` puts its tracks onto the board, for `quality` and KiCad's check.

use ecad_autoroute::{Copper, NewTrack, NewVia, loose_copper, strip};
use ecad_board::{Board, NetId};
use ecad_geom::Pt;
use ecad_sexpr::{Doc, NodeId};
use std::collections::HashMap;
use std::path::Path;

/// The board and the files with its rules, at another place.
fn save(board: &Board, from: &Path, to: &Path) {
    std::fs::write(to, board.doc.write(Default::default())).unwrap();
    for ext in ["kicad_pro", "kicad_dru"] {
        let _ = std::fs::copy(from.with_extension(ext), to.with_extension(ext));
    }
}

/// Specctra puts names into quotes or not, and KiCad writes some signs of them in its own way.
fn name(doc: &Doc, id: NodeId) -> String {
    doc.text(id).trim_matches('"').to_owned()
}

fn read(board: &Board, session: &str) -> Copper {
    let doc = Doc::parse(session).unwrap();
    let routes = doc.find(doc.root(), "routes").expect("no routes in the session");
    let numbers = |id: NodeId| -> Vec<f64> { doc.args(id).filter_map(|a| doc.text(a).parse().ok()).collect() };
    // Nanometres of one step: `(resolution um 10)` has ten in a micrometre.
    let resolution = doc.find(routes, "resolution").unwrap();
    assert_eq!(doc.text(doc.arg(resolution, 0).unwrap()), "um");
    let step = 1000.0 / numbers(resolution)[0];
    let at = |x: f64, y: f64| Pt { x: (x * step).round() as i32, y: (-y * step).round() as i32 };
    let copper = board.layers.iter().filter(|l| l.layer.is_copper());
    let layers: HashMap<String, _> = copper.flat_map(|l| [Some(l.layer.name()), l.user_name.clone()].into_iter().flatten().map(|n| (n, l.layer))).collect();
    let nets: HashMap<&str, NetId> = board.nets.iter().enumerate().map(|(i, n)| (n.as_str(), NetId(i as u32))).collect();
    let mut out = Copper::default();
    let network = doc.find(routes, "network_out").unwrap();
    for net in doc.find_all(network, "net") {
        let called = name(&doc, doc.arg(net, 0).unwrap());
        let Some(&id) = nets.get(called.as_str()) else {
            eprintln!("no net {called}");
            continue;
        };
        for wire in doc.find_all(net, "wire") {
            let Some(path) = doc.find(wire, "path") else { continue };
            let layer = layers[&*name(&doc, doc.arg(path, 0).unwrap())];
            let all: Vec<f64> = doc.args(path).skip(1).filter_map(|a| doc.text(a).parse().ok()).collect();
            let points: Vec<Pt> = all[1..].as_chunks::<2>().0.iter().map(|&[x, y]| at(x, y)).collect();
            let width = (all[0] * step).round() as i32;
            out.tracks.extend(points.windows(2).filter(|p| p[0] != p[1]).map(|p| NewTrack { a: p[0], b: p[1], width, layer, net: id }));
        }
        for via in doc.find_all(net, "via") {
            // KiCad calls them by layers, width and hole: `Via[0-3]_600:300_um`.
            let kind = name(&doc, doc.arg(via, 0).unwrap());
            let size = kind.split('_').nth(1).and_then(|s| s.split_once(':')).and_then(|(w, d)| Some((w.parse::<f64>().ok()?, d.parse::<f64>().ok()?)));
            let (width, drill) = size.unwrap_or_else(|| panic!("a via called {kind}"));
            let [x, y] = numbers(via)[..] else { panic!("a via without a place") };
            out.vias.push(NewVia { at: at(x, y), width: (width * 1000.0) as i32, drill: (drill * 1000.0) as i32, net: id, in_pad: None, short: None });
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["strip", from, folder] => {
            let from = Path::new(from);
            let mut board = Board::open(from).unwrap();
            strip(&mut board).unwrap();
            // They belong to the old tracks, and another router takes them for copper that is there to stay.
            let drops: Vec<NodeId> = board.zones.iter().filter(|z| z.teardrop.is_some()).map(|z| z.node).collect();
            board.edit("Remove teardrops", |e| e.delete(&drops)).unwrap();
            std::fs::create_dir_all(folder).unwrap();
            save(&board, from, &Path::new(folder).join(from.file_name().unwrap()));
        }
        ["add", from, session, to] => {
            let from = Path::new(from);
            let mut board = Board::open(from).unwrap();
            assert!(loose_copper(&board).is_empty(), "take the tracks off first");
            let copper = read(&board, &std::fs::read_to_string(session).unwrap());
            copper.add_to(&mut board).unwrap();
            println!("{} tracks, {:.0} mm, {} vias", copper.tracks.len(), copper.length(), copper.vias.len());
            save(&board, from, Path::new(to));
        }
        _ => eprintln!("against strip BOARD FOLDER, or against add BOARD FILE.ses OUT"),
    }
}
