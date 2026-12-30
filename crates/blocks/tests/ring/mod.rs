//! A project whose schematic has one block, `Ring`: four parts, and nets that lead nowhere else.

use std::fs;
use std::path::Path;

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

/// Writes `p.kicad_sch`, its block and a library with the footprint.
pub fn project(folder: &Path) {
    fs::create_dir_all(folder.join("parts.pretty")).unwrap();
    fs::write(folder.join("fp-lib-table"), TABLE).unwrap();
    fs::write(folder.join("parts.pretty/Small.kicad_mod"), FOOTPRINT).unwrap();
    fs::write(folder.join("p.kicad_sch"), TOP).unwrap();
    fs::write(folder.join("ring.kicad_sch"), ring()).unwrap();
}
