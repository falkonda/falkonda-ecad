//! A part goes from one person's library into a collection, and from its pack to everybody.

use ecad_collection::{Collection, Finding, NEWEST, request};
use ecad_library::outside::Outside;
use ecad_library::{Libraries, Places};
use ecad_parts::{Found, Same, Store};
use std::path::PathBuf;
use std::time::Duration;

const SYMBOL: &str = r#"(kicad_symbol_lib (version 20251024) (generator "test")
  (symbol "ZQX4711" (exclude_from_sim no) (in_bom yes) (on_board yes)
    (property "Reference" "U" (at 0 6 0) (effects (font (size 1.27 1.27))))
    (property "Value" "ZQX4711" (at 0 -6 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "Mine:ZQX_DFN-3" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
    (property "Datasheet" "https://example.com/zqx4711.pdf" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
    (property "Description" "Flux gate driver" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
    (symbol "ZQX4711_1_1"
      (pin power_in line (at -7.62 2.54 0) (length 2.54) (name "VIN" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
      (pin output line (at 7.62 2.54 180) (length 2.54) (name "OUT" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))
      (pin power_in line (at 0 -5.08 90) (length 2.54) (name "GND" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27))))))))"#;

const FOOTPRINT: &str = r#"(footprint "ZQX_DFN-3" (version 20250114) (generator "test") (layer "F.Cu") (attr smd)
  (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))
  (fp_line (start -1 -1.5) (end 1 -1.5) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
  (pad "1" smd rect (at -1 0.65) (size 0.6 0.4) (layers "F.Cu" "F.Mask" "F.Paste"))
  (pad "2" smd rect (at 1 0.65) (size 0.6 0.4) (layers "F.Cu" "F.Mask" "F.Paste"))
  (pad "3" smd rect (at 0 -0.65 90) (size 0.6 0.4) (layers "F.Cu" "F.Mask" "F.Paste"))
  (model "zqx.step" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))"#;

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-collection-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn known() -> Libraries {
    Libraries::with(&Places { built_in: true, ..Places::default() })
}

fn found(symbol: &str, footprint: &str) -> Found {
    let mut found = Found::default();
    found.add("a.kicad_sym", symbol.as_bytes());
    found.add("ZQX_DFN-3.kicad_mod", footprint.as_bytes());
    found.add("zqx.step", b"ISO-10303-21;\nEND-ISO-10303-21;\n");
    found
}

/// What is wrong with a part, in a collection that has only this one.
fn wrong(symbol: &str, footprint: &str) -> String {
    let dir = folder("wrong");
    let collection = Collection::at(&dir).unwrap();
    collection.take(&found(symbol, footprint), "Flux Works").unwrap();
    let all = collection.check(&known()).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    all.into_iter().filter(|f| f.is_bad).map(|f| f.text).collect::<Vec<_>>().join("; ")
}

#[test]
fn a_part_goes_to_everybody() {
    let dir = folder("whole");
    // A person has it in the own library, with a 3D file of this computer.
    let own = Store::at(dir.join("own"));
    own.add(&found(SYMBOL, FOOTPRINT), Same::Replace).unwrap();
    let (zip, notes) = own.give(&["ZQX4711".to_owned()]).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let (again, _) = own.give(&["ZQX4711".to_owned()]).unwrap();
    assert_eq!(zip, again);
    assert!(own.give(&["ZQX4712".to_owned()]).is_err());

    let parts = dir.join("parts");
    std::fs::create_dir_all(&parts).unwrap();
    let collection = Collection::at(&parts).unwrap();
    let mut from_zip = Found::default();
    from_zip.add("a.zip", &zip);
    let added = collection.take(&from_zip, "Flux Works, Inc.").unwrap();
    assert_eq!(added[0].name, "Flux_Works_Inc:ZQX4711");
    let all = collection.check(&known()).unwrap();
    assert_eq!(all, Vec::<Finding>::new());
    let read = |file: &str| std::fs::read_to_string(parts.join(file)).unwrap();
    let footprint = read("Flux_Works_Inc.pretty/ZQX_DFN-3.kicad_mod");
    assert!(footprint.contains("${FALKONDA_PARTS}/Flux_Works_Inc.3dshapes/zqx.step"), "{footprint}");
    let card = collection.card("Flux_Works_Inc.kicad_symdir/ZQX4711.kicad_sym").unwrap();
    assert!(card.contains("| `1` | `VIN` | power in |"), "{card}");
    // The same maker, written in another way, has the same library.
    collection.take(&from_zip, "FLUX WORKS INC").unwrap();
    assert_eq!(collection.libraries().unwrap(), ["Flux_Works_Inc"]);

    let to = dir.join("packs");
    assert!(collection.pack(&to).is_err(), "nobody said the licence");
    let about = "Name: Test\nLicence: CC0-1.0\nCredits: those who add parts\n";
    std::fs::write(parts.join("about.txt"), about).unwrap();
    let (name, notes) = collection.pack(&to).unwrap();
    assert!(notes.is_empty() && to.join(&name).is_file(), "{notes:?}");
    // Somebody else has it, whose computer doesn't have the collection.
    let other = dir.join("other");
    std::fs::rename(&parts, dir.join("gone")).unwrap();
    let newest = to.join(NEWEST);
    assert!(Outside::in_own(&other).follow(newest.to_str().unwrap(), Duration::ZERO).unwrap());
    let libraries = Libraries::with(&Places { own: other, ..Places::default() });
    libraries.symbol("Flux_Works_Inc:ZQX4711").unwrap();
    let footprint = libraries.footprint("Flux_Works_Inc:ZQX_DFN-3").unwrap();
    assert!(footprint.doc.write(ecad_sexpr::Style::Normal).contains("kicad-embed://zqx.step"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mistakes_are_found() {
    assert_eq!(wrong(SYMBOL, FOOTPRINT), "");
    let symbol = |old: &str, new: &str, says: &str| {
        assert!(SYMBOL.contains(old), "{old}");
        let all = wrong(&SYMBOL.replace(old, new), FOOTPRINT);
        assert!(all.contains(says), "{says}: {all}");
    };
    symbol("(number \"2\"", "(number \"3\"", "more than one pin with the number 3");
    symbol("(number \"2\"", "(number \"4\"", "no pad for the pins 4");
    symbol("(at 7.62 2.54 180)", "(at 7.5 2.54 180)", "off the grid");
    symbol("(at 7.62 2.54 180)", "(at -7.62 2.54 180)", "lie on each other");
    symbol("https://example.com/zqx4711.pdf", "see the box", "Datasheet has to be");
    symbol("Flux gate driver", "", "Description has to say");
    symbol("\"Value\" \"ZQX4711\"", "\"Value\" \"ABC\"", "Value has to be");
    let footprint = |old: &str, new: &str, says: &str| {
        assert!(FOOTPRINT.contains(old), "{old}");
        let all = wrong(SYMBOL, &FOOTPRINT.replace(old, new));
        assert!(all.contains(says), "{says}: {all}");
    };
    footprint("(at 1 0.65)", "(at -0.7 0.65)", "not the same signal: 1 and 2");
    footprint("F.CrtYd", "F.Fab", "courtyard is missing");
    let hole = "\"2\" thru_hole rect (at 1 0.65) (size 0.6 0.4) (drill 0.5)";
    footprint("\"2\" smd rect (at 1 0.65) (size 0.6 0.4)", hole, "no copper is left");
}

#[test]
fn what_belongs_to_no_part_is_told() {
    let dir = folder("stray");
    let collection = Collection::at(&dir).unwrap();
    collection.take(&found(SYMBOL, FOOTPRINT), "Flux").unwrap();
    std::fs::write(dir.join("Flux.pretty/run.sh"), "").unwrap();
    std::fs::copy(dir.join("Flux.3dshapes/zqx.step"), dir.join("Flux.3dshapes/two.step")).unwrap();
    std::fs::create_dir(dir.join("Sensor.pretty")).unwrap();
    let all = collection.check(&known()).unwrap();
    let has = |file: &str, text: &str, is_bad: bool| {
        let is_it = |f: &Finding| f.file == file && f.text.contains(text) && f.is_bad == is_bad;
        assert!(all.iter().any(is_it), "{file}: {all:?}");
    };
    has("Flux.pretty/run.sh", "belongs to no part", true);
    has("Flux.3dshapes/two.step", "no footprint uses", false);
    has("Sensor", "a library of this name", true);
    assert!(collection.card("../x.txt").is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_files_at_github_are_taken_from_the_form() {
    let file = "https://github.com/user-attachments/files/123/a.zip";
    let good = format!("### Maker\n\nFlux Works\n\n### Files\n\n[a.zip]({file})\n");
    let read = request::read(&good).unwrap();
    assert_eq!((&*read.maker, &read.files[..]), ("Flux Works", &[file.to_owned()][..]));
    for bad in [
        good.replace("https://github.com/user-attachments", "https://example.com"),
        good.replace("123/a.zip", "../../../a.zip"),
        good.replace("a.zip)", "a.exe)"),
        good.replace("Flux Works", "_No response_"),
        good.replace("Flux Works", "$(;)"),
    ] {
        assert!(request::read(&bad).is_err(), "{bad}");
    }
    // Nothing of it can be read as a command.
    let maker = request::read(&good.replace("Flux Works", "Flux `$(id)` \"Works\"")).unwrap().maker;
    assert_eq!(maker, "Flux (id) Works");
}
