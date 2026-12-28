use ecad_board::Board;
use ecad_fab::{Job, Stamp};
use std::collections::{HashMap, HashSet};
use std::io::Read;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "x") (general (thickness 1.6))
  (layers (0 "F.Cu" signal "Top Side") (2 "B.Cu" signal) (3 "B.Mask" user) (1 "F.Mask" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "big net;ä")
  (gr_rect (start 100 50) (end 140 80) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
  (footprint "R:R" (layer "F.Cu") (at 110 60 30)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS")) (property "MPN" "RC'1" (at 0 0) (layer "F.Fab"))
    (pad "1" smd roundrect (at -1 0 30) (size 1 1.4) (layers "F.Cu" "F.Mask") (roundrect_rratio 0.2)
      (chamfer_ratio 0.3) (chamfer top_left) (net 1 "A"))
    (pad "2" smd rect (at 1 0 30) (size 1 1.4) (layers "F.Cu" "F.Mask") (net 2 "big net;ä")))
  (footprint "R:R" (layer "B.Cu") (at 130 60 30) (attr smd dnp)
    (property "Reference" "R2" (at 0 0) (layer "B.SilkS"))
    (pad "1" smd rect (at -1 0 30) (size 1 1.4) (layers "B.Cu" "B.Mask") (net 1 "A"))
    (pad "2" smd rect (at 1 0 30) (size 1 1.4) (layers "B.Cu")))
  (footprint "H:H" (layer "F.Cu") (at 120 70)
    (property "Reference" "H1" (at 0 0) (layer "F.SilkS"))
    (pad "1" thru_hole circle (at 0 0) (size 2.6 2.6) (drill 2.2) (layers "*.Cu" "*.Mask") (net 1 "A")))
  (segment (start 111 60) (end 125 60) (width 0.25) (layer "F.Cu") (net 2))
  (via (at 125 60) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2)))"#;

fn job<T>(use_it: impl Fn(&Job) -> T) -> T {
    let mut board = Board::parse(BOARD).unwrap();
    ecad_connect::settle_nets(&mut board);
    use_it(&Job { board: &board, name: "My Lamp", stamp: &Stamp::now() })
}

fn files() -> HashMap<String, String> {
    job(ecad_exchange::odb_files).into_iter().map(|(n, t)| (n.strip_prefix("my_lamp/").unwrap().to_owned(), t)).collect()
}

/// The words of all lines that start like this.
fn records<'a>(text: &'a str, start: &str) -> Vec<Vec<&'a str>> {
    let all = text.lines().map(|l| l.split(' ').collect::<Vec<_>>());
    all.filter(|w| w[0] == start).collect()
}

fn near(a: &str, b: f64) -> bool {
    (a.parse::<f64>().unwrap() - b).abs() < 1e-5
}

#[test]
fn has_the_files_that_every_reader_needs() {
    let files = files();
    for name in ["matrix/matrix", "misc/info", "fonts/standard", "steps/pcb/stephdr", "steps/pcb/profile"] {
        assert!(files.contains_key(name), "{name}");
    }
    let legal = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "/._+-".contains(c);
    assert!(files.keys().all(|n| n.chars().all(legal)), "{:?}", files.keys());
    assert!(files.values().all(|t| t.is_ascii()));
    let layers: Vec<&str> =
        files["matrix/matrix"].split("LAYER {").skip(1).map(|l| l.split("   NAME=").nth(1).unwrap().lines().next().unwrap()).collect();
    assert!(layers.contains(&"top_side"));
    for name in layers {
        let what = if name.starts_with("comp_+_") { "components" } else { "features" };
        assert!(files.contains_key(&format!("steps/pcb/layers/{name}/{what}")), "{name}");
    }
}

#[test]
fn turns_go_clockwise_and_the_back_is_mirrored() {
    let files = files();
    let front = &files["steps/pcb/layers/comp_+_top/components"];
    let [part, _] = &records(front, "CMP")[..] else { panic!("{front}") };
    assert_eq!(part[2..7], ["110", "-60", "330", "N", "R1"]);
    let back = &files["steps/pcb/layers/comp_+_bot/components"];
    let [part] = &records(back, "CMP")[..] else { panic!("{back}") };
    assert_eq!(part[2..7], ["130", "-60", "210", "M", "R2"]);
    // Not fitted.
    assert_eq!(*part.last().unwrap(), ";0=1,1");
    // The pins lie where the pads are.
    let turned = 30f64.to_radians();
    for (text, x) in [(front, 110.0), (back, 130.0)] {
        let pin = &records(text, "TOP")[0];
        assert!(near(pin[2], x - turned.cos()) && near(pin[3], -60.0 - turned.sin()), "{pin:?}");
    }
}

#[test]
fn nets_name_the_copper_they_have() {
    let files = files();
    let data = &files["steps/pcb/eda/data"];
    let names: Vec<_> = records(data, "NET").iter().map(|w| w[1]).collect();
    assert_eq!(names, ["$NONE$", "A", "big_net__"]);
    let layers = records(data, "LYR").remove(0);
    let count = |name: &str| {
        let text = &files[&format!("steps/pcb/layers/{name}/features")];
        records(text, "F")[0][1].parse::<usize>().unwrap()
    };
    let mut seen = HashSet::new();
    for f in records(data, "FID") {
        let (layer, feature) = (layers[1 + f[2].parse::<usize>().unwrap()], f[3].parse::<usize>().unwrap());
        assert!(feature < count(layer), "{f:?}");
        assert!(seen.insert((layer, feature)), "{f:?} is on two nets");
    }
    // Four flat pads, one with a hole on both sides, a via on both sides, a track, and two holes.
    assert_eq!(seen.len(), 11);
    // A via belongs to its net on every layer and in its hole.
    let via = data.split("SNT VIA\n").nth(1).unwrap();
    assert_eq!(via.lines().take_while(|l| l.starts_with("FID")).count(), 3);
}

#[test]
fn a_part_with_an_order_number_can_be_bought() {
    let files = files();
    assert!(files["steps/pcb/layers/comp_+_top/components"].contains("MPN 0 Y RC\"1\n"));
}

#[test]
fn everything_is_in_one_archive() {
    let (name, bytes) = job(ecad_exchange::odb);
    assert_eq!(name, "My Lamp-odb.tgz");
    let mut all = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
    let mut found = 0;
    for entry in all.entries().unwrap() {
        let mut entry = entry.unwrap();
        let path = entry.path().unwrap().to_string_lossy().into_owned();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        if entry.header().entry_type().is_file() {
            assert!(files().contains_key(path.strip_prefix("my_lamp/").unwrap()));
            found += 1;
        }
    }
    assert_eq!(found, files().len());
}
