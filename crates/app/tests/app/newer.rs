//! New versions of the app itself. The fetching and installing is tested in `ecad-renew`.

use crate::person::Person;
use ecad_app::app::{Command, Request};
use ecad_app::document::Document;
use ecad_app::input::{Event, Key};
use ecad_app::question::{Next, Question};
use ecad_app::update::BLANK;
use ecad_board::Board;
use ecad_renew::{FALKONDA, Place, Renewal, Version, Way};
use std::path::PathBuf;
use std::sync::Arc;

fn person() -> Person {
    Person::at(Document::new("board.kicad_pcb".into(), Board::parse(BLANK).unwrap()))
}

/// Version 9.9.9 has arrived. Its program installs itself here, but does nothing else.
fn with_new_version(name: &str) -> (Person, PathBuf) {
    let home = std::env::temp_dir().join(format!("ecad newer {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let next = home.join("next/unpacked/Falkonda");
    std::fs::create_dir_all(&next).unwrap();
    std::fs::write(home.join("ecad-app"), "old").unwrap();
    let program = format!("#!/bin/sh\ncp \"$0\" '{0}/new' && mv '{0}/new' '{0}/ecad-app'\n", home.display());
    std::fs::write(next.join("Install Falkonda"), program).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        next.join("Install Falkonda"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let about = r#"{"version":"9.9.9","notes":"* A faster router by @x in https://github.com/a/b/pull/1",
        "bytes":47000000,"name":"ecad-linux.tar.xz","sha256":"",
        "address":"https://api.github.com/repos/falkonda/falkonda-ecad/releases/assets/1"}"#;
    std::fs::write(home.join("next/about.json"), about).unwrap();
    let place = Place {
        home: home.clone(),
        program: "ecad-app",
        parts: &["ecad-app"],
        now: Version::parse("0.1.0").unwrap(),
        way: Way::Folder,
    };
    let mut p = person();
    p.app.renewal = Some(Renewal::new(FALKONDA, place, false, Arc::new(|| {})));
    p.wait(0.05);
    (p, home)
}

fn draws_a_line(p: &mut Person) {
    p.app.doc.as_mut().unwrap().change("Test", |e| {
        let text = "(gr_line (start 0 0) (end 1 1) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\"))";
        e.add(text).map(|_| None)
    })
    .unwrap();
}

#[test]
fn it_is_found_on_the_start_screen_and_beside_a_board() {
    let (mut p, home) = with_new_version("found");
    p.clicks_button("ready");
    p.clicks_button("all that is new");
    p.wait(0.1);
    assert!(p.app.is_newer_open());
    p.presses(Key::Escape);
    p.app.run(Command::Start);
    p.wait(0.1);
    assert!(p.app.is_at_start() && !p.app.is_newer_open());
    assert!(p.app.place_of_button("about").is_some());
    // The sign is there, too.
    p.clicks_button("ready");
    p.wait(0.1);
    assert!(p.app.in_window() && !p.app.is_newer_open());
    p.presses(Key::Escape);
    p.wait(0.1);
    p.clicks_button("New versions");
    p.wait(0.1);
    assert!(p.app.is_newer_open());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
#[cfg(unix)]
fn restarting_asks_for_what_is_not_saved_and_opens_the_design_again() {
    let (mut p, home) = with_new_version("restart");
    p.app.run(Command::Newer);
    p.app.requests.clear();
    p.clicks_button("Restart into 9.9.9");
    p.wait(0.05);
    let file = std::path::absolute("board.kicad_pcb").unwrap();
    let restart = Request::Restart { file: Some(file), back: false };
    assert_eq!(p.app.requests, [restart], "{:?}", p.app.notice.as_ref().map(|n| &n.text));
    assert!(std::fs::read_to_string(home.join("ecad-app")).unwrap().starts_with("#!"));
    assert_eq!(std::fs::read_to_string(home.join("before/ecad-app")).unwrap(), "old");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn nothing_is_lost_by_restarting() {
    let (mut p, home) = with_new_version("unsaved");
    let doc = p.app.doc.as_mut().unwrap();
    doc.change("Test", |e| {
        let text = "(gr_line (start 0 0) (end 1 1) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\"))";
        e.add(text).map(|_| None)
    })
    .unwrap();
    p.app.run(Command::Newer);
    p.clicks_button("Restart into 9.9.9");
    p.wait(0.05);
    let next = Next::Renew { back: false };
    assert_eq!(p.app.question, Some(Question::Unsaved(next)));
    assert_eq!(std::fs::read_to_string(home.join("ecad-app")).unwrap(), "old");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn looking_by_itself_can_be_switched_off() {
    let (mut p, home) = with_new_version("switch");
    assert!(p.app.prefs.renew);
    p.app.run(Command::Newer);
    p.clicks_button("renew");
    p.wait(0.05);
    assert!(!p.app.prefs.renew && p.app.requests.contains(&Request::Prefs));
    assert!(!ecad_app::prefs::Prefs::read(&p.app.prefs.write()).renew);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_copy_that_is_not_installed_shows_where_to_get_it() {
    let mut p = person();
    p.app.run(Command::Newer);
    p.wait(0.05);
    p.app.requests.clear();
    p.presses(Key::Enter);
    let page = PathBuf::from("https://github.com/falkonda/falkonda-ecad/releases/latest");
    assert_eq!(p.app.requests, [Request::Show(page)]);
}

#[test]
fn inside_another_program_that_one_is_asked() {
    let mut p = person();
    p.app.inside = true;
    p.app.requests.clear();
    p.app.run(Command::Newer);
    assert_eq!(p.app.requests, [Request::Newer]);
}

#[test]
fn a_sign_in_the_bar_says_it_once_and_waits() {
    let (mut p, home) = with_new_version("sign");
    // Nothing has opened by itself.
    assert!(!p.app.in_window());
    p.does(ecad_app::input::Event::Resize([1600, 900]));
    p.wait(0.1);
    assert_eq!(p.app.has_ready_sign(), Some(true));
    p.clicks_button("ready");
    p.wait(0.1);
    assert!(p.app.in_window() && !p.app.is_newer_open());
    p.presses(Key::Escape);
    p.wait(0.1);
    assert!(!p.app.in_window() && p.app.has_ready_sign() == Some(true));
    p.clicks_button("ready");
    p.clicks_button("later");
    p.wait(0.1);
    // Only its icon stays, and it still opens.
    assert!(!p.app.in_window() && p.app.has_ready_sign() == Some(false));
    p.clicks_button("ready");
    p.clicks_button("all that is new");
    p.wait(0.1);
    assert!(p.app.is_newer_open());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn the_sign_moves_nothing_but_the_search() {
    let mut p = person();
    let names = ["Show the whole board", "Flip the board over", "Hide or show panels"];
    let places = |p: &Person| names.map(|n| p.app.place_of_button(n));
    let before = places(&p);
    assert!(before.iter().all(Option::is_some), "{before:?}");
    let (q, home) = with_new_version("moves");
    assert!(q.app.place_of_button("ready").is_some());
    assert_eq!(places(&q), before);
    p.wait(0.1);
    assert_eq!(p.app.place_of_button("ready"), None);
    std::fs::remove_dir_all(home).unwrap();
}

/// The next step beside it comes, goes and gets other words when the checks have looked at a change.
#[test]
fn the_sign_stays_under_the_pointer_when_the_next_step_changes() {
    let (mut p, home) = with_new_version("stays");
    let at = p.app.place_of_button("ready").unwrap();
    let bar = p.app.place_of_button("Show the whole board").unwrap();
    p.does(Event::Pointer(at));
    draws_a_line(&mut p);
    // Until the checks are through, which work beside the window.
    for _ in 0..100 {
        p.wait(0.01);
        assert_eq!(p.app.place_of_button("ready"), Some(at));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(p.app.place_of_button("Show the whole board"), Some(bar));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
#[cfg(unix)]
fn the_sign_restarts_only_when_nothing_is_lost() {
    let (mut p, home) = with_new_version("sign unsaved");
    draws_a_line(&mut p);
    p.clicks_button("ready");
    p.clicks_button("Restart and update");
    p.wait(0.05);
    let next = Next::Renew { back: false };
    assert_eq!(p.app.question, Some(Question::Unsaved(next.clone())));
    p.presses(Key::Escape);
    p.wait(0.05);
    assert!(p.app.question.is_none() && p.app.requests.iter().all(|r| !matches!(r, Request::Restart { .. })));
    assert_eq!(std::fs::read_to_string(home.join("ecad-app")).unwrap(), "old");
    p.clicks_button("ready");
    p.clicks_button("Restart and update");
    p.clicks_button("Don't save");
    p.wait(0.05);
    assert!(p.app.requests.iter().any(|r| matches!(r, Request::Restart { back: false, .. })));
    std::fs::remove_dir_all(home).unwrap();
}

/// A check in the background brings the button for the next step into the bar, whenever it is done.
#[test]
fn the_sign_stays_while_other_things_come_into_the_bar() {
    for width in [1200, 1280, 1440, 1600, 1920] {
        let (mut p, home) = with_new_version(&format!("stays {width}"));
        p.does(ecad_app::input::Event::Resize([width, 900]));
        draws_a_line(&mut p);
        let next = [
            "Place a part", "Place the parts", "Place all parts", "Route all", "Check the board",
            "Show the mistakes", "Show what to fix", "Make the files", "Update the board",
        ];
        p.app.guide.shown = false;
        let start = std::time::Instant::now();
        while next.iter().all(|n| p.app.place_of_button(n).is_none()) {
            assert!(start.elapsed().as_secs() < 60, "no next button at {width}");
            std::thread::sleep(std::time::Duration::from_millis(1));
            p.wait(0.01);
        }
        let mut seen = Vec::new();
        for shown in [true, false] {
            // An open way has the button for the next step itself, so there is none in the bar.
            p.app.guide.shown = shown;
            p.wait(0.1);
            p.clicks_button("ready");
            p.wait(0.1);
            let panel = p.app.place_of_button("Restart and update");
            assert!(panel.is_some());
            p.app.guide.shown = !shown;
            p.wait(0.1);
            assert_eq!(p.app.place_of_button("Restart and update"), panel, "{width} wide");
            seen.push(panel);
            p.presses(Key::Escape);
            p.wait(0.1);
        }
        assert_eq!(seen[0], seen[1], "{width} wide");
        std::fs::remove_dir_all(home).unwrap();
    }
}
