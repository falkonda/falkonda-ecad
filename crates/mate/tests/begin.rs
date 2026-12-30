//! New boards from the plugs of small ones.

use ecad_board::{Board, Layer};
use ecad_mate::{Begun, From, Size, begin};
use ecad_product::{By, Level, Member, Product, Whole, judge, members};
use std::path::PathBuf;

struct Case {
    folder: PathBuf,
    file: PathBuf,
    product: Product,
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A plug of the library with its nets, by the order of its pads, at a place.
fn plug(id: &str, reference: &str, at: &str, nets: &[&str]) -> String {
    let libraries = ecad_library::Libraries::with(&ecad_library::Places { built_in: true, ..Default::default() });
    let doc = libraries.footprint(id).unwrap().doc;
    let mut text = doc.write(Default::default());
    let name = id.split(':').nth(1).unwrap();
    text = text.replacen(&format!("(footprint \"{name}\""), &format!("(footprint \"{id}\" (at {at})"), 1);
    text = text.replacen("\"REF**\"", &format!("\"{reference}\""), 1);
    for (i, net) in nets.iter().enumerate().filter(|n| !n.1.is_empty()) {
        let pad = format!("(pad \"{}\"", i + 1);
        let start = text.find(&pad).unwrap() + pad.len();
        // Behind its layers.
        let end = start + text[start..].find("(layers").unwrap();
        text.insert_str(end, &format!("(net \"{net}\") "));
    }
    text
}

fn case(name: &str, items: &str) -> Case {
    let folder = std::env::temp_dir().join(format!("ecad-mate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("main")).unwrap();
    let board = ecad_board::BLANK.trim_end().strip_suffix(')').unwrap().to_owned() + items + ")";
    std::fs::write(folder.join("main/main.kicad_pcb"), board).unwrap();
    std::fs::write(folder.join("main/main.kicad_pro"), "{}").unwrap();
    let file = folder.join("robot.ecad_product");
    let mut product = Product::new("robot");
    product.add(&file, &folder.join("main/main.kicad_pro"), None);
    Case { folder, file, product }
}

impl Case {
    fn begin(&mut self, plugs: &[&str]) -> Begun {
        let member = Member::open(&self.folder.join("main/main.kicad_pro")).unwrap();
        begin(&mut self.product, &self.file, From { board: "main", member: &member, other: None }, plugs, "top", Size::Fitting).unwrap()
    }

    /// What is wrong between the boards, all in words.
    fn wrong(&self) -> Vec<String> {
        let all = members(&self.product, &self.file).into_iter().map(|m| Some(m.unwrap())).collect();
        let found = judge(&Whole::new(&self.product, all));
        found.into_iter().filter(|f| f.level != Level::Note).map(|f| f.says).collect()
    }

    fn new_board(&self) -> Board {
        Board::open(&self.folder.join("top/top.kicad_pcb")).unwrap()
    }
}

const FRAME: &str = "(gr_rect (start 100 80) (end 160 110) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";

#[test]
fn a_board_on_two_headers() {
    let nets = ["+3V3", "GND", "SDA", "SCL", "TX", "RX", "", "/a/OUT", "/b/OUT", "+5V"];
    let first = plug("Connector_PinHeader_2.54mm:PinHeader_2x05_P2.54mm_Vertical", "J1", "105 90", &nets);
    let second = plug("Connector_PinSocket_2.54mm:PinSocket_1x04_P2.54mm_Vertical", "J2", "150 90 90", &["GND", "SCK", "MOSI", "MISO"]);
    let hole = "(footprint \"MountingHole:MountingHole_3.2mm_M3\" (layer \"F.Cu\") (at 104 84) (property \"Reference\" \"H1\" (at 0 0) (layer \"F.SilkS\")) \
        (pad \"\" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers \"*.Cu\" \"*.Mask\")))";
    let mut case = case("headers", &format!("{first}{second}{hole}{FRAME}"));
    let done = case.begin(&["J1", "J2"]);
    assert!(done.doubts.is_empty(), "{:#?}", done.doubts);
    assert!(case.product.links.iter().all(|l| l.by == By::Plugged) && case.product.links.len() == 2);
    // The new board sends where the first one listens, and all else is the same.
    assert!(case.wrong().is_empty(), "{:#?}", case.wrong());
    let board = case.new_board();
    let old = Board::open(&case.folder.join("main/main.kicad_pcb")).unwrap();
    for (link, own) in case.product.links.iter().zip(["J1", "J2"]) {
        assert_eq!(link.ends[0].plug, own);
        let (a, b) = (old.footprint(own).unwrap(), board.footprint(&link.ends[1].plug).unwrap());
        assert_eq!(b.side, Layer::B_CU, "it looks down at the other one");
        for p in &a.pads {
            let q = b.pads.iter().find(|q| q.number == p.number).unwrap();
            let (p, q) = (p.position, q.position);
            assert!((p.x - q.x).abs() < 20_000 && (p.y - q.y).abs() < 20_000, "{p:?} {q:?}");
        }
        assert_ne!(a.lib_id.contains("Socket"), b.lib_id.contains("Socket"));
    }
    // They reach over most of the board, so the new one is as large, with the same hole.
    let edge = ecad_outline::find(&board).unwrap();
    assert_eq!(edge.bounds, ecad_outline::find(&old).unwrap().bounds);
    assert!(board.footprints.iter().any(|f| f.lib_id.contains("MountingHole")));
    let names: Vec<&str> = board.nets.iter().map(|n| &**n).collect();
    for name in ["+3V3", "GND", "+5V"] {
        assert!(names.contains(&name), "{names:?}");
    }
    let page = ecad_schematic::Design::load(&case.folder.join("top/top.kicad_sch")).unwrap();
    let nets = ecad_schematic::Nets::new(&page);
    assert!(nets.all.iter().any(|n| n.name == "/RX") && nets.all.iter().any(|n| n.name.contains("b_OUT")), "{:?}", nets.all.iter().map(|n| &n.name).collect::<Vec<_>>());
}

#[test]
fn a_board_at_a_cable() {
    let own = plug("Connector_JST:JST_PH_B4B-PH-K_1x04_P2.00mm_Vertical", "J3", "105 90", &["GND", "+3V3", "SDA", "SCL"]);
    let mut case = case("cable", &format!("{own}{FRAME}"));
    let done = case.begin(&["J3"]);
    assert!(done.doubts.is_empty(), "{:#?}", done.doubts);
    assert!(case.product.links[0].cable().is_some() && case.wrong().is_empty(), "{:#?}", case.wrong());
    let board = case.new_board();
    assert!(board.footprints[0].lib_id.contains("JST_PH_B4B") && ecad_outline::find(&board).is_none());
    // The same plug can't get a second board.
    let member = Member::open(&case.folder.join("main/main.kicad_pro")).unwrap();
    assert!(begin(&mut case.product, &case.file, From { board: "main", member: &member, other: None }, &["J3"], "other", Size::Fitting).is_err());
    assert!(!case.folder.join("other").exists());
}
