//! Lining up what is selected, with the buttons beside it.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Target;
use ecad_app::input::{Event, Key, Mods};
use ecad_geom::Pt;

/// Selects what is at these places.
fn takes(p: &mut Person, places: &[(f64, f64)]) {
    p.presses(Key::Escape);
    p.does(Event::Mods(Mods { shift: true, ..Mods::default() }));
    for &(x, y) in places {
        p.clicks(x, y);
        p.wait(0.6);
    }
    p.does(Event::Mods(Mods::default()));
}

fn waits(p: &mut Person) {
    while p.app.is_lining_up() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        p.wait(0.01);
    }
}

fn parts(p: &Person) -> Vec<Pt> {
    p.doc().board.footprints.iter().map(|f| f.transform.translate).collect()
}

#[test]
fn a_row_of_parts_becomes_a_column_with_its_tracks() {
    let mut p = Person::new();
    let (before, old) = (p.doc().board.clone(), parts(&p));
    takes(&mut p, &[(10.0, 10.0), (30.0, 10.0)]);
    assert_eq!(p.has(), ["Part on the front  R1", "Part on the front  R2"]);
    p.clicks_button("Line up on the left");
    waits(&mut p);
    let new = parts(&p);
    assert_eq!((new[0].x, new[1].x), (old[0].x, old[0].x));
    assert!((new[1].y - new[0].y).abs() >= 1_000_000, "{new:?}");
    assert!(ecad_route::torn(&before, &p.doc().board).is_empty());
    // They stay selected, for what comes next.
    assert_eq!(p.has().len(), 2);
    p.command('z');
    assert_eq!(parts(&p), old);
    // One alone can't be lined up, and is not offered it.
    takes(&mut p, &[(10.0, 10.0)]);
    p.wait(0.1);
    assert!(p.app.place_of_button("Line up on the left").is_none());
    p.app.run(Command::LineLeft);
    waits(&mut p);
    assert_eq!(parts(&p), old);
}

#[test]
fn what_is_locked_gives_the_line() {
    let mut p = Person::new();
    let old = parts(&p);
    takes(&mut p, &[(30.0, 10.0)]);
    p.app.run(Command::Lock);
    takes(&mut p, &[(10.0, 10.0), (30.0, 10.0)]);
    p.app.run(Command::LineLeft);
    waits(&mut p);
    // It would have to lie on the locked one, or push it away.
    assert_eq!(parts(&p)[1], old[1]);
}

#[test]
fn symbols_line_up_on_the_grid_and_stay_joined() {
    let (mut p, dir) = Person::with_schematic("even");
    let count = p.doc().pages.as_ref().unwrap().page().symbols.len();
    let all: Vec<Target> = (0..count as u32).map(Target::Part).collect();
    p.app.select(all);
    let nets = |p: &Person| {
        let mut all: Vec<_> = p.doc().pages.as_ref().unwrap().nets.all.iter().map(|n| n.nodes.len()).collect();
        all.sort_unstable();
        all
    };
    let old = nets(&p);
    p.app.run(Command::LineTop);
    let page = p.doc().pages.as_ref().unwrap().page();
    assert!(page.symbols.iter().all(|s| s.at.x % 1_270_000 == 0 && s.at.y % 1_270_000 == 0));
    assert_eq!(nets(&p), old);
    std::fs::remove_dir_all(dir).unwrap();
}
