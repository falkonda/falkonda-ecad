//! Parts come from the collection by themselves, and an own part goes to everyone.

use crate::add_parts::pack;
use crate::person::Person;
use ecad_app::app::{Command, Request};
use ecad_app::input::{Event, Key};
use ecad_parts::{Found, Same, Store};
use std::time::{Duration, Instant};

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

fn until(p: &mut Person, mut done: impl FnMut(&mut Person) -> bool) {
    let start = Instant::now();
    while !done(p) {
        assert!(start.elapsed() < Duration::from_secs(120), "it never came");
        std::thread::sleep(Duration::from_millis(2));
        p.wait(0.01);
    }
}

#[test]
fn new_parts_come_by_themselves() {
    let (mut p, dir) = Person::with_schematic("follow");
    let far = dir.join("far");
    std::fs::create_dir_all(&far).unwrap();
    std::fs::write(far.join("gauges.pack"), pack()).unwrap();
    std::fs::write(far.join("newest.txt"), "gauges.pack\n").unwrap();
    p.app.own_parts = Some(dir.join("own"));
    p.app.collection = Some(far.join("newest.txt").to_str().unwrap().to_owned());
    // Somebody searches already while it comes.
    p.app.run(Command::Part);
    until(&mut p, |p| !p.app.is_following() && !p.app.is_reading_libraries());
    p.does(Event::Text("Gauge".to_owned()));
    until(&mut p, |p| p.app.offered_parts().contains(&"Gauges:Gauge".to_owned()));
    p.presses(Key::Escape);
    p.presses(Key::Escape);

    // It is one of the packs. Taken away, it stays away.
    p.app.run(Command::Packs);
    p.wait(0.5);
    assert_eq!(p.app.shown_packs().unwrap()[0].0, "Gauges");
    p.clicks_button("remove pack 0");
    p.presses(Key::Escape);
    p.wait(0.1);
    assert!(!p.app.prefs.new_parts && p.app.requests.iter().any(|r| matches!(r, Request::Prefs)));
    p.app.run(Command::Packs);
    p.wait(0.5);
    assert!(p.app.shown_packs().unwrap().is_empty());
}

#[test]
fn an_own_part_goes_to_everyone() {
    let (mut p, dir) = Person::with_schematic("give");
    let (own, saved) = (dir.join("own"), dir.join("Saved"));
    std::fs::create_dir_all(&saved).unwrap();
    (p.app.own_parts, p.app.downloads) = (Some(own.clone()), Some(saved.clone()));
    let mut found = Found::default();
    found.add("a.kicad_sym", SYMBOL.as_bytes());
    found.add("ZQX_DFN-3.kicad_mod", FOOTPRINT.as_bytes());
    found.add("zqx.step", b"ISO-10303-21;\nEND-ISO-10303-21;\n");
    Store::at(&own).add(&found, Same::Replace).unwrap();

    p.app.run(Command::Give);
    until(&mut p, |p| !p.app.is_busy_with_packs());
    // Nobody said yet who makes it.
    assert_eq!(p.app.can_give(), Some(false));
    assert!(p.app.place_of_button("Give it").is_none());
    for (field, words) in [
        ("part maker", "Flux Works"),
        ("part sheet", "https://example.com/zqx.pdf"),
        ("part is", "Flux gate driver with three pins"),
    ] {
        p.clicks_button(field);
        p.does(Event::Text(words.to_owned()));
        p.presses(Key::Enter);
    }
    until(&mut p, |p| !p.app.is_busy_with_packs());
    assert_eq!(p.app.can_give(), Some(true), "{:?}", p.app.wrong_with_gift());
    p.clicks_button("Give it");
    until(&mut p, |p| !p.app.is_busy_with_packs());
    let page = p.app.requests.iter().find_map(|r| match r {
        Request::Show(page) => Some(page.to_string_lossy().into_owned()),
        _ => None,
    });
    let page = page.unwrap();
    assert!(page.contains("falkonda/parts/issues/new") && page.contains("maker=Flux%20Works"), "{page}");
    assert!(saved.join("ZQX4711-for-everyone.zip").is_file());
    // What was said stays with the part.
    let kept = std::fs::read_to_string(Store::at(&own).symbol_file("ZQX4711")).unwrap();
    assert!(kept.contains("Flux gate driver with three pins") && kept.contains("Flux Works"));
}
