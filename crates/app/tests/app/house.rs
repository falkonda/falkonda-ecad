//! A command, or an AI that begins something new, has a file shown in a window.

use ecad_app::app::App;
use ecad_app::desk::{Around, Desk};
use ecad_link::window::show_to;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn window(doors: &Path) -> Desk {
    let mut app = App::new([1200, 800], 1.0, Arc::new(|| ()));
    app.aide.folder = Some(doors.to_owned());
    let mut desk = Desk::with(app, Around::default(), Arc::new(|_| ()));
    desk.open_house();
    desk.turn(0.0);
    desk
}

/// The window goes on while a command waits for it.
fn show(desks: &mut [&mut Desk], doors: &Path, file: &Path, for_ai: bool) -> Result<(), String> {
    let (folder, file) = (doors.to_owned(), file.to_owned());
    let command = std::thread::spawn(move || show_to(&folder, &file, None, for_ai));
    let since = Instant::now();
    while !command.is_finished() {
        assert!(since.elapsed() < Duration::from_secs(60), "the command never ends");
        for d in desks.iter_mut() {
            d.turn(since.elapsed().as_secs_f64());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    command.join().unwrap()
}

fn folder(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-house-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn an_empty_window_shows_the_file_and_a_full_one_keeps_its_own() {
    let folder = folder("show");
    let doors = folder.join("doors");
    let lamp = ecad_finish::create(&folder.join("lamp")).unwrap();
    let radio = ecad_finish::create(&folder.join("radio")).unwrap();
    let mut first = window(&doors);
    show(&mut [&mut first], &doors, &lamp, false).unwrap();
    assert!(first.app.doc.as_ref().unwrap().path.ends_with("lamp.kicad_sch"));
    // It is there already, and stays.
    show(&mut [&mut first], &doors, &lamp, false).unwrap();
    // Another one needs another window, and here no program can open one.
    let why = show(&mut [&mut first], &doors, &radio, false).unwrap_err();
    assert!(why.contains("install Falkonda"), "{why}");
    assert!(first.app.doc.as_ref().unwrap().path.ends_with("lamp.kicad_sch"));
    let mut second = window(&doors);
    show(&mut [&mut first, &mut second], &doors, &radio, false).unwrap();
    assert!(second.app.doc.as_ref().unwrap().path.ends_with("radio.kicad_sch"));
    // Nobody let an AI in by that.
    assert!(!first.app.aide.has_door() && !second.app.aide.has_door());
    drop((first, second));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_ai_may_knock_at_what_it_began_but_is_not_let_in() {
    let folder = folder("ai");
    let doors = folder.join("doors");
    let lamp = ecad_finish::create(&folder.join("lamp")).unwrap();
    let mut desk = window(&doors);
    show(&mut [&mut desk], &doors, &lamp, true).unwrap();
    assert!(desk.app.aide.has_door() && !desk.app.aide.is_visited());
    // It is for this design only, and no preference.
    assert!(!desk.app.prefs.lets_ai_in);
    desk.app.let_ai_in(false);
    assert!(!desk.app.aide.has_door());
    drop(desk);
    std::fs::remove_dir_all(folder).unwrap();
}
