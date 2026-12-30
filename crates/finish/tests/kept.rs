//! A circuit that was kept with its finished layout, used twice on a new board and once more on an old one.

use ecad_blocks::{Layouts, Shelf};
use ecad_board::{BLANK, Board};
use ecad_compute::{Choice, Compute, Watch};
use ecad_finish::{Built, How, Wish, build_with};
use ecad_library::{Libraries, Places};
use ecad_schematic::{Design, Page};
use ecad_update::Options;
use std::fs;
use std::path::PathBuf;

const TABLE: &str = r#"(fp_lib_table (version 7)
  (lib (name "Parts")(type "KiCad")(uri "${KIPRJMOD}/parts.pretty")(options "")(descr "")))"#;
const FOOTPRINT: &str = r#"(footprint "Small" (version 20241229) (generator "test") (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -2 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (property "Value" "Small" (at 0 2 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  (attr smd)
  (fp_rect (start -2 -1) (end 2 1) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd"))
  (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste"))
  (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste")))"#;
const TOP: &str = r#"(kicad_sch (version 20250114) (generator "test") (uuid "11111111-1111-1111-1111-111111111111") (paper "A4") (lib_symbols)
  (sheet (at 50 50) (size 20 20) (uuid "22222222-2222-2222-2222-222222222222")
    (property "Sheetname" "Ring" (at 50 49 0)) (property "Sheetfile" "ring.kicad_sch" (at 50 71 0))
    (instances (project "p" (path "/11111111-1111-1111-1111-111111111111" (page "2")))))
  (sheet_instances (path "/" (page "1"))))"#;

/// Four parts in a ring, so that all nets are its own.
fn ring() -> String {
    let nets = ["A", "B", "C", "D", "A"];
    let part = |i: usize| {
        let x = 50 + 50 * i;
        let label = |net: &str, at: f64, id: usize| format!(r#"(label "{net}" (at {at} 50 0) (uuid "00000000-0000-0000-0000-{id:012}"))"#);
        format!(
            r#"{} {} (symbol (lib_id "T:R") (at {x} 50 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)
            (uuid "00000000-0000-0000-0000-{i:012}")
            (property "Reference" "R{}" (at {x} 48 0)) (property "Value" "1k" (at {x} 52 0)) (property "Footprint" "Parts:Small" (at {x} 50 0))
            (instances (project "p" (path "/11111111-1111-1111-1111-111111111111/22222222-2222-2222-2222-222222222222" (reference "R{}") (unit 1)))))"#,
            label(nets[i], x as f64 - 5.08, 100 + i),
            label(nets[i + 1], x as f64 + 5.08, 200 + i),
            i + 1,
            i + 1,
        )
    };
    format!(
        r#"(kicad_sch (version 20250114) (generator "test") (uuid "33333333-3333-3333-3333-333333333333") (paper "A4")
        (lib_symbols (symbol "T:R" (exclude_from_sim no) (in_bom yes) (on_board yes)
          (property "Reference" "R" (at 0 0 0)) (property "Value" "R" (at 0 0 0))
          (symbol "R_1_1"
            (pin passive line (at -5.08 0 0) (length 2.54) (name "A") (number "1"))
            (pin passive line (at 5.08 0 180) (length 2.54) (name "B") (number "2")))))
        {})"#,
        (0..4).map(part).collect::<String>(),
    )
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        let folder = std::env::temp_dir().join(format!("ecad-finish-kept-{}", std::process::id()));
        fs::create_dir_all(folder.join("first/parts.pretty")).unwrap();
        fs::create_dir_all(folder.join("second")).unwrap();
        fs::write(folder.join("first/fp-lib-table"), TABLE).unwrap();
        fs::write(folder.join("first/parts.pretty/Small.kicad_mod"), FOOTPRINT).unwrap();
        fs::write(folder.join("first/p.kicad_sch"), TOP).unwrap();
        fs::write(folder.join("first/ring.kicad_sch"), ring()).unwrap();
        Folder(folder)
    }

    fn build(&self, design: &Design, board: Board, project: &str, layouts: &Layouts) -> Built {
        let mut libraries = Libraries::with(&Places {
            project: self.0.join(project),
            settings: self.0.join("none"),
            installed: self.0.join("none"),
            ..Places::default()
        });
        layouts.lend(&mut libraries);
        let update = Options::default();
        let wish = Wish { update: &update, anew: false, layers: None, how: How::default(), layouts, show: &|_| {} };
        build_with(design, board, &libraries, wish, &Compute::new(Choice::default()), &Watch::default()).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// How the parts of a ring lie to each other: all distances between them, in micrometres.
fn shape(board: &Board, parts: &[usize]) -> Vec<i64> {
    let at = |r: usize| board.footprints.iter().find(|f| f.reference() == format!("R{r}")).unwrap().transform.translate;
    let pairs = parts.iter().enumerate().flat_map(|(i, &a)| parts[i + 1..].iter().map(move |&b| (a, b)));
    let far = |(a, b): (usize, usize)| f64::hypot((at(a).x - at(b).x).into(), (at(a).y - at(b).y).into());
    pairs.map(|p| (far(p) / 1e3).round() as i64).collect()
}

#[test]
fn a_kept_circuit_comes_with_its_layout() {
    let folder = Folder::new();
    let design = Design::load(&folder.0.join("first/p.kicad_sch")).unwrap();
    let first = folder.build(&design, Board::parse(BLANK).unwrap(), "first", &Layouts::default());
    assert_eq!(first.doubts, []);
    let shelf = Shelf::new(folder.0.join("Mine.kicad_blocks"));
    let kept = shelf.keep(&design, 1, "Ring", "", false, Some(&first.board)).unwrap();
    assert!(kept.layout.is_some());

    // Another project, without a library that has the footprint.
    let mut other = Design::new(&folder.0.join("second/q.kicad_sch"), Page::parse(ecad_schematic::BLANK).unwrap());
    let place = folder.0.join("second/q.kicad_pcb");
    shelf.put(&mut other, 0, &kept, None).unwrap();
    shelf.put(&mut other, 0, &kept, None).unwrap();
    let layouts = Layouts::of(&other, &place, Some(&shelf));
    let made = folder.build(&other, Board::parse(BLANK).unwrap(), "second", &layouts);
    assert_eq!(made.doubts, []);
    assert_eq!(made.board.footprints.len(), 8);
    let wanted = shape(&first.board, &[1, 2, 3, 4]);
    assert_eq!(shape(&made.board, &[1, 2, 3, 4]), wanted);
    assert_eq!(shape(&made.board, &[5, 6, 7, 8]), wanted);
    assert_eq!(made.board.tracks.len(), 2 * first.board.tracks.len());
    assert!(made.notes.iter().any(|n| n.ends_with("are laid out as it was kept with the block")), "{:?}", made.notes);

    // One more later. What is there stays, and the new one is like it.
    shelf.put(&mut other, 0, &kept, None).unwrap();
    let layouts = Layouts::of(&other, &place, Some(&shelf));
    let places = |b: &Board| b.footprints.iter().take(8).map(|f| f.transform).collect::<Vec<_>>();
    let before = places(&made.board);
    let more = folder.build(&other, made.board, "second", &layouts);
    assert_eq!(places(&more.board), before);
    assert_eq!(shape(&more.board, &[9, 10, 11, 12]), wanted);
}
