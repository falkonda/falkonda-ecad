//! The rules of a board, changed by a person.

use ecad_board::{BLANK, Board};
use ecad_finish::{ALL_NETS, FACTORIES, Limit, Size, Sizes, Verdict, keep, too_large};
use ecad_roles::Roles;
use ecad_rules::Rules;
use ecad_shape::Places;
use serde_json::{Value, json};
use std::path::PathBuf;

const BODY: &str = r#"
(footprint "x:two" (layer "F.Cu") (at 10 10) (property "Reference" "U1" (at 0 0) (layer "F.SilkS"))
  (pad "1" smd rect (at 0 0) (size 0.3 1) (layers "F.Cu") (net "A"))
  (pad "2" smd rect (at 0.5 0) (size 0.3 1) (layers "F.Cu") (net "+5V")))
"#;

fn board(name: &str) -> (Board, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ecad-sizes-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = BLANK.trim_end().strip_suffix(')').unwrap().to_owned() + BODY + ")";
    std::fs::write(dir.join("a.kicad_pcb"), &text).unwrap();
    (Board::open_as(&dir.join("a.kicad_pcb"), text).unwrap(), dir)
}

fn width_of(board: &Board, net: &str) -> i32 {
    let rules = Rules::load(board, &Places::new(board));
    let net = board.nets.iter().position(|n| n == net).unwrap() as u32;
    rules.net_class(ecad_board::NetId(net)).get(ecad_rules::Size::TrackWidth).unwrap()
}

#[test]
fn a_change_holds_at_once_and_can_be_undone_even_after_saving() {
    let (mut board, dir) = board("undo");
    let theirs = json!({ "board": { "design_settings": { "defaults": { "x": 1 } } }, "mine": true,
        "net_settings": { "classes": [{ "name": "Default", "track_width": 0.3, "pcb_color": "red" }], "meta": { "version": 5 } } });
    std::fs::write(dir.join("a.kicad_pro"), theirs.to_string()).unwrap();
    let read = || {
        serde_json::from_slice::<Value>(&std::fs::read(dir.join("a.kicad_pro")).unwrap()).unwrap()
    };

    let mut sizes = Sizes::of(&board).unwrap();
    assert_eq!(sizes.get(ALL_NETS, Size::Track), 0.3);
    sizes.set(ALL_NETS, Size::Track, Some(0.25)).unwrap();
    sizes.add_class("Power").unwrap();
    sizes.set("Power", Size::Track, Some(0.8)).unwrap();
    sizes.add_nets("Power", &["+5V".to_owned()]).unwrap();
    sizes.set_limit(Limit::Edge, 0.3).unwrap();
    sizes.put(&mut board, "Change the rules");
    assert_eq!((width_of(&board, "A"), width_of(&board, "+5V")), (250_000, 800_000));
    let rules = Rules::load(&board, &Places::new(&board));
    assert_eq!(rules.settings.setup.edge_clearance, 300_000);
    assert_eq!(read(), theirs, "nothing is written before the board is saved");

    let path = board.path.clone();
    keep(&mut board, &path).unwrap();
    let now = read();
    assert_eq!(now["mine"], true);
    assert_eq!(
        now["text_variables"]["ROUTE_OLD_SIZES"], "0.3",
        "the router has to know what was usual"
    );
    assert_eq!(now["board"]["design_settings"]["defaults"]["x"], 1);
    assert_eq!(now["board"]["design_settings"]["rules"]["min_copper_edge_clearance"], 0.3);
    assert_eq!(now["net_settings"]["classes"][0]["pcb_color"], "red");
    assert_eq!(
        now["net_settings"]["netclass_patterns"][0],
        json!({ "netclass": "Power", "pattern": "+5V" })
    );
    assert_eq!(width_of(&board, "+5V"), 800_000);

    assert_eq!(board.undo().as_deref(), Some("Change the rules"));
    assert_eq!((width_of(&board, "A"), width_of(&board, "+5V")), (300_000, 300_000));
    keep(&mut board, &path).unwrap();
    assert_eq!(width_of(&board, "+5V"), 300_000);
    assert_eq!(board.redo().as_deref(), Some("Change the rules"));
    assert_eq!(width_of(&board, "+5V"), 800_000);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn limits_never_take_a_size_back_in_silence() {
    let (mut board, dir) = board("limits");
    let mut sizes = Sizes::of(&board).unwrap();
    let note = sizes.set(ALL_NETS, Size::Track, Some(0.12)).unwrap().unwrap();
    assert!(note.contains("Thinnest track is now 0.12 mm"), "{note}");
    let note = sizes.set(ALL_NETS, Size::Hole, Some(0.2)).unwrap().unwrap();
    assert!(note.contains("Smallest hole"), "{note}");
    assert!(sizes.set(ALL_NETS, Size::Via, Some(0.2)).unwrap_err().contains("no copper"));
    assert_eq!(sizes.get(ALL_NETS, Size::Via), 0.6, "what failed changes nothing");
    assert!(sizes.set(ALL_NETS, Size::Track, Some(200.0)).is_err());
    assert_eq!(sizes.set(ALL_NETS, Size::Gap, Some(0.15)), Ok(None));
    sizes.put(&mut board, "x");
    let rules = Rules::load(&board, &Places::new(&board));
    assert_eq!(rules.settings.setup.track_width, 120_000);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn factories_say_what_they_cannot_make_and_what_costs_more() {
    let (board, dir) = board("factory");
    let [jlc, pcbway, osh, aisler] = FACTORIES;
    let mut sizes = Sizes::of(&board).unwrap();
    for f in FACTORIES {
        let is_right = match f.judge(&sizes, 2) {
            Verdict::Fine => ["JLCPCB", "OSH Park"].contains(&f.name),
            Verdict::Limits(w) => f.name == "PCBWay" && w.contains("hole to hole"),
            // Its simple service asks for wider rings.
            Verdict::Dearer(w) => f.name == "AISLER" && w.contains("rings"),
            _ => false,
        };
        assert!(is_right, "{}", f.name);
    }
    sizes.set(ALL_NETS, Size::Track, Some(0.13)).unwrap();
    assert_eq!(jlc.judge(&sizes, 2), Verdict::Fine);
    assert!(
        matches!(osh.judge(&sizes, 2), Verdict::No(w) if w.contains("tracks 0.1524 mm, not 0.13"))
    );
    assert_eq!(osh.judge(&sizes, 4), Verdict::Fine);
    assert!(matches!(aisler.judge(&sizes, 2), Verdict::Dearer(_)));
    assert_eq!(osh.judge(&sizes, 10), Verdict::Unknown);
    sizes.set(ALL_NETS, Size::Hole, Some(0.2)).unwrap();
    sizes.set(ALL_NETS, Size::Via, Some(0.4)).unwrap();
    assert!(matches!(jlc.judge(&sizes, 2), Verdict::Dearer(w) if w.contains("vias 0.45 mm")));
    assert!(matches!(pcbway.judge(&sizes, 2), Verdict::No(w) if w.contains("rings")));

    // Taking the limits of one makes all fit it.
    for f in FACTORIES {
        let mut own = sizes.clone();
        f.apply(&mut own, 2).unwrap();
        assert!(!matches!(f.judge(&own, 2), Verdict::No(_)), "{}: {:?}", f.name, f.judge(&own, 2));
        assert!(f.is_chosen(&own, 2) && !f.is_chosen(&sizes, 2), "{}", f.name);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn classes_and_their_nets() {
    let (mut board, dir) = board("classes");
    let mut sizes = Sizes::of(&board).unwrap();
    assert_eq!(sizes.free_name(), "Class 1");
    sizes.add_class("One").unwrap();
    sizes.add_class("Two").unwrap();
    assert!(
        sizes.add_class("Two").is_err()
            && sizes.add_class("a,b").is_err()
            && sizes.add_class("Default").is_err()
    );
    sizes.set("One", Size::Track, Some(0.4)).unwrap();
    sizes.set("Two", Size::Track, Some(0.7)).unwrap();
    sizes.add_nets("One", &["+5V".to_owned()]).unwrap();
    // A net moves with its name, and a pattern takes in what fits.
    sizes.add_nets("Two", &["+5V".to_owned()]).unwrap();
    let names: Vec<_> = sizes.classes().into_iter().map(|c| (c.name, c.nets.len())).collect();
    assert_eq!(names, [("Two".to_owned(), 1), ("One".to_owned(), 0)]);
    sizes.rename_class("Two", "Power").unwrap();
    sizes.put(&mut board, "x");
    assert_eq!(width_of(&board, "+5V"), 700_000);
    sizes.remove_nets("Power", "+5V");
    sizes.add_nets("Power", &["+*".to_owned()]).unwrap();
    sizes.put(&mut board, "x");
    assert_eq!((width_of(&board, "+5V"), width_of(&board, "A")), (700_000, 200_000));
    sizes.remove_class("Power");
    sizes.put(&mut board, "x");
    assert_eq!(width_of(&board, "+5V"), 200_000);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn says_when_a_gap_is_too_large_for_the_pads() {
    let (board, dir) = board("pads");
    let mut sizes = Sizes::of(&board).unwrap();
    let roles = Roles::of(&board);
    assert!(too_large(&board, &roles, &sizes).is_empty());
    sizes.set(ALL_NETS, Size::Gap, Some(0.25)).unwrap();
    let found = too_large(&board, &roles, &sizes);
    assert!(found[0].contains("U1") && found[0].contains("0.2 mm apart"), "{found:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// In tight places the autorouter goes down to the limits, so only they can be too large for a chip.
#[test]
fn vias_between_pins_may_go_down_to_the_limits() {
    let pin = |x: i32, y: i32| {
        let at = |i: i32| f64::from(i) * 0.8;
        let name = format!("{}{}", char::from(b'A' + y as u8), x + 1);
        format!(
            r#"(pad "{name}" smd circle (at {} {}) (size 0.45 0.45) (layers "F.Cu") (net "N{name}"))"#,
            at(x),
            at(y)
        )
    };
    let pins: String = (0..64).map(|i| pin(i % 8, i / 8)).collect();
    let part = format!(
        r#"(footprint "x:grid" (layer "F.Cu") (at 30 30) (property "Reference" "U2" (at 0 0) (layer "F.SilkS")) {pins})"#
    );
    let board =
        Board::parse(BLANK.trim_end().strip_suffix(')').unwrap().to_owned() + &part + ")").unwrap();
    let roles = Roles::of(&board);
    let mut sizes = Sizes::of(&board).unwrap();
    sizes.set(ALL_NETS, Size::Track, Some(0.1)).unwrap();
    sizes.set(ALL_NETS, Size::Gap, Some(0.125)).unwrap();
    let found = too_large(&board, &roles, &sizes);
    assert!(found.len() == 1 && found[0].contains("U2"), "{found:?}");
    sizes.set_limit(Limit::Via, 0.4).unwrap();
    assert!(too_large(&board, &roles, &sizes).is_empty());
}
