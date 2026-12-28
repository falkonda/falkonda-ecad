//! New versions of the app itself. The fetching and installing is tested in `ecad-renew`.

use crate::person::Person;
use ecad_app::app::{Command, Request};
use ecad_app::document::Document;
use ecad_app::input::Key;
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

#[test]
fn it_is_found_on_the_start_screen_and_beside_a_board() {
    let (mut p, home) = with_new_version("found");
    p.clicks_button("new version");
    p.wait(0.1);
    assert!(p.app.is_newer_open());
    p.presses(Key::Escape);
    p.app.run(Command::Start);
    p.wait(0.1);
    assert!(p.app.is_at_start() && !p.app.is_newer_open());
    assert!(p.app.place_of_button("about").is_some());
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
