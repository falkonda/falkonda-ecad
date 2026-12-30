mod channels;

use channels::{Channel, NEAT, board, from, heap, named, neat};
use ecad_board::{Board, Layer};
use ecad_drc::Kind;
use ecad_repeat::{Circuit, Done, Place, Step, Wiring, Wish, are_done, circuit_of, circuits, copies, lay_out, open_inside, wholes};
use ecad_roles::Roles;
use ecad_sexpr::Style;

/// The channel with this part, and those that are like it.
fn like(w: &Wiring, name: &str) -> (Circuit, Vec<Circuit>) {
    let part = w.board.footprints.iter().position(|f| f.reference() == name).unwrap();
    let all = circuits(w);
    let (g, c) = circuit_of(&all, &[part]).unwrap();
    let source = all[g][c].clone();
    let others = copies(w, &source.all().collect::<Vec<_>>(), w);
    (source, others)
}

fn laid(board: &Board, name: &str, wish: Wish) -> Done {
    let roles = Roles::of(board);
    let w = Wiring::new(board, &roles);
    let (source, others) = like(&w, name);
    lay_out(&w, &source, &w, &others.iter().collect::<Vec<_>>(), wish, Step::New("Lay out alike")).unwrap()
}

fn is_done(board: &Board, name: &str) -> bool {
    let roles = Roles::of(board);
    let w = Wiring::new(board, &roles);
    let (source, others) = like(&w, name);
    assert!(!others.is_empty());
    are_done(&w, &source, &others.iter().collect::<Vec<_>>())
}

/// Copper that touches or comes too near.
fn faults(board: &Board) -> usize {
    let kinds = [Kind::Clearance, Kind::ShortingItems, Kind::TracksCrossing, Kind::CourtyardsOverlap];
    ecad_drc::check(board.clone(), true).findings.iter().filter(|f| kinds.contains(&f.kind)).count()
}

/// Whether the parts of this channel lie to each other like those of the first one.
fn is_neat(board: &Board, n: usize) -> bool {
    ["R", "C"].iter().all(|p| from(board, &format!("U{n}"), &format!("{p}{n}")) == from(board, "U1", &format!("{p}1")))
}

#[test]
fn all_channels_get_the_layout_of_the_finished_one() {
    let start = board(&[neat(15.0, 10.0), heap(15.0, 60.0), heap(40.0, 60.0)], Some((80.0, 50.0)));
    assert!(!is_done(&start, "U1"));
    let done = laid(&start, "U1", Wish::Best);
    assert!(done.copies.iter().all(|c| c.as_ref().is_ok_and(|(spot, _)| spot.place != Place::Beside)));
    assert_eq!(done.board.tracks.len(), 9);
    assert!(is_neat(&done.board, 2) && is_neat(&done.board, 3));
    assert_eq!(faults(&done.board), 0);
    assert!(is_done(&done.board, "U1"));
    // Any other one shows the same way.
    assert!(is_done(&done.board, "C3"));
    // One step takes all of it back.
    let mut after = done.board;
    after.undo();
    assert_eq!(after.doc.write(Style::Normal), start.doc.write(Style::Normal));
}

#[test]
fn a_missing_track_or_a_moved_part_is_not_done() {
    let whole = [neat(15.0, 10.0), neat(15.0, 25.0)];
    assert!(is_done(&board(&whole, Some((80.0, 50.0))), "U1"));
    let mut bare = whole;
    bare[1].has_tracks = false;
    assert!(!is_done(&board(&bare, Some((80.0, 50.0))), "U1"));
    let moved = [neat(15.0, 10.0), Channel { parts: [NEAT[0], (-5.5, -1.0, 0.0), NEAT[2]], ..neat(15.0, 25.0) }];
    assert!(!is_done(&board(&moved, Some((80.0, 50.0))), "U1"));
}

#[test]
fn another_channel_goes_on_in_the_row() {
    // The third one of a row 14 mm apart.
    let start = board(&[neat(15.0, 10.0), neat(15.0, 24.0), heap(100.0, 10.0)], Some((80.0, 50.0)));
    let done = laid(&start, "U1", Wish::Best);
    assert_eq!(from(&done.board, "U1", "U3"), (0.0, 28.0, 0.0));
    let place = |c: &Result<_, String>| c.as_ref().map(|(spot, _): &(ecad_repeat::Spot, _)| spot.place).unwrap();
    assert_eq!(done.copies.iter().map(place).collect::<Vec<_>>(), [Place::Here, Place::InLine]);
    // A gap in the row is filled first.
    let start = board(&[neat(15.0, 8.0), neat(15.0, 36.0), heap(100.0, 10.0), neat(15.0, 22.0)], Some((80.0, 60.0)));
    assert_eq!(from(&laid(&start, "U1", Wish::Best).board, "U1", "U3"), (0.0, 42.0, 0.0));
    let start = board(&[neat(15.0, 8.0), neat(15.0, 36.0), heap(100.0, 10.0), neat(15.0, 50.0)], Some((80.0, 60.0)));
    assert_eq!(from(&laid(&start, "U1", Wish::Best).board, "U1", "U3"), (0.0, 14.0, 0.0));
}

#[test]
fn a_copy_stands_where_most_of_its_parts_are() {
    // Only the chip of the second one is not placed yet.
    let half = Channel { parts: [(60.0, 0.0, 0.0), NEAT[1], NEAT[2]], has_tracks: false, at: (15.0, 30.0) };
    let start = board(&[neat(15.0, 10.0), half], Some((60.0, 50.0)));
    let done = laid(&start, "U1", Wish::Best);
    assert_eq!(from(&done.board, "U1", "U2"), (0.0, 20.0, 0.0));
    assert_eq!(named(&done.board, "R2").transform.translate, named(&start, "R2").transform.translate);
    assert_eq!(done.copies[0].as_ref().unwrap().0.place, Place::Here);
}

#[test]
fn finished_circuits_that_wait_are_found() {
    let names = |b: &Board| -> Vec<(String, usize, usize, usize)> {
        wholes(b, &Roles::of(b)).into_iter().map(|w| (w.name, w.parts.len(), w.others.len(), w.kind)).collect()
    };
    let all = [neat(15.0, 10.0), neat(100.0, 25.0), heap(100.0, 50.0)];
    // On a board with an edge what is on it has its place.
    assert_eq!(names(&board(&all, Some((80.0, 50.0)))), [("CH2".to_owned(), 3, 3, 0)]);
    assert_eq!(names(&board(&all, None)), [("CH1".to_owned(), 3, 3, 0), ("CH2".to_owned(), 3, 3, 0)]);
    assert!(names(&board(&[heap(10.0, 10.0), heap(30.0, 10.0)], None)).is_empty());
}

#[test]
fn a_copy_on_the_other_side_is_laid_out_there() {
    let mut start = board(&[neat(15.0, 10.0), Channel { has_tracks: false, ..neat(15.0, 30.0) }], Some((60.0, 50.0)));
    let parts = ["U2", "R2", "C2"].map(|n| named(&start, n).node);
    let at = named(&start, "U2").transform.translate;
    start.edit("Flip", |e| e.flip(&parts, at)).unwrap();
    let done = laid(&start, "U1", Wish::Best);
    assert_eq!(done.copies[0].as_ref().unwrap().0.place, Place::Here);
    assert_eq!(named(&done.board, "R2").transform, named(&start, "R2").transform);
    let back = done.board.tracks.iter().filter(|t| t.layer == Layer::B_CU).count();
    assert_eq!((back, done.board.tracks.len(), faults(&done.board)), (3, 6, 0));
    assert!(is_done(&done.board, "U1"));
    let w = Roles::of(&done.board);
    let w = Wiring::new(&done.board, &w);
    let (_, others) = like(&w, "U1");
    assert_eq!(open_inside(&done.board, &others[0].all().collect::<Vec<_>>()), 0);
}

#[test]
fn nets_that_need_wider_gaps_are_left_to_the_router() {
    let mut start = board(&[neat(15.0, 10.0), Channel { has_tracks: false, ..neat(15.0, 30.0) }], Some((60.0, 50.0)));
    let wide = r#"{"net_settings": {"classes": [{"name": "Default", "clearance": 0.2}, {"name": "Wide", "clearance": 0.8}],
        "netclass_patterns": [{"netclass": "Wide", "pattern": "/CH2/B"}]}}"#;
    start.beside.settings = Some(wide.into());
    let done = laid(&start, "U1", Wish::Best);
    // The track that passes the other pad of C2 stays out, the other one is laid.
    assert_eq!((done.board.tracks.len(), faults(&done.board)), (4, 0));
    let laid = &done.copies[0].as_ref().unwrap().1;
    assert_eq!(laid.blocked, ["/CH2/B"]);
    // There is nothing more to do for it, so that nobody is asked to do it again.
    assert!(is_done(&done.board, "U1"));
}

#[test]
fn one_that_is_finished_in_its_own_way_does_not_go_far() {
    // The capacitor of the second one lies the other way round, and two large parts are where the first layout needs room.
    let own = Channel { parts: [NEAT[0], NEAT[1], (5.0, -3.0, 270.0)], ..neat(30.0, 30.0) };
    let text = board(&[neat(15.0, 10.0), own], Some((60.0, 50.0))).doc.write(Style::Normal);
    let large = |name: &str, (x, y): (f64, f64), (w, h): (f64, f64)| format!(
        r#"(footprint "Test:Large" (layer "F.Cu") (at {x} {y}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
        (fp_rect (start 0 0) (end {w} {h}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")))"#
    );
    let more = large("X1", (33.3, 28.8), (8.0, 8.0)) + &large("X2", (22.0, 20.0), (11.2, 7.8));
    let start = Board::parse(format!("{}{more})", text.trim_end().strip_suffix(')').unwrap())).unwrap();
    let done = laid(&start, "U1", Wish::Best);
    assert!(done.copies[0].as_ref().is_err_and(|e| e.contains("its own way")), "{:?}", done.copies[0].as_ref().map(|c| c.0));
    assert_eq!(done.board.tracks.len(), 6);
    assert_eq!(named(&done.board, "C2").transform, named(&start, "C2").transform);
    // Without them it gets the layout of the first one where it is.
    let start = Board::parse(text).unwrap();
    let done = laid(&start, "U1", Wish::Best);
    assert_eq!(done.copies[0].as_ref().unwrap().0.place, Place::Here);
    assert!(is_neat(&done.board, 2) && done.board.tracks.len() == 6 && faults(&done.board) == 0);
}

#[test]
fn copies_keep_off_words_made_of_copper() {
    let two = |copper: &str| {
        let text = board(&[neat(15.0, 10.0), heap(15.0, 80.0)], Some((60.0, 50.0))).doc.write(Style::Normal);
        let words = format!(r#"(gr_text "BATTERY" (at 15 14.2 0) (layer "{copper}") (effects (font (size 1.5 1.5) (thickness 0.3))))"#);
        Board::parse(format!("{}{words})", text.trim_end().strip_suffix(')').unwrap())).unwrap()
    };
    // The next one below is as near as it can be, so that the words are in its way.
    let is_free = laid(&two("F.SilkS"), "U1", Wish::Best).board;
    let done = laid(&two("F.Cu"), "U1", Wish::Best).board;
    assert_ne!(from(&is_free, "U1", "U2"), from(&done, "U1", "U2"));
    assert_eq!((done.tracks.len(), faults(&done)), (6, 0));
    assert!(is_neat(&done, 2));
    // Where there is no other choice, the tracks that would touch them are left out.
    let here = Channel { has_tracks: false, ..neat(15.0, 15.2) };
    let text = board(&[neat(15.0, 40.0), here], Some((60.0, 50.0))).doc.write(Style::Normal);
    let words = r#"(gr_text "I" (at 18 14.2 0) (layer "F.Cu") (effects (font (size 1 1) (thickness 0.2))))"#;
    let start = Board::parse(format!("{}{words})", text.trim_end().strip_suffix(')').unwrap())).unwrap();
    let done = laid(&start, "U1", Wish::Here);
    assert_eq!(done.copies[0].as_ref().unwrap().1.blocked, ["/CH2/B"]);
    assert_eq!((done.board.tracks.len(), faults(&done.board)), (4, 0));
}

#[test]
fn without_copies_there_is_nothing_to_do() {
    let start = board(&[neat(15.0, 10.0), heap(15.0, 30.0)], Some((60.0, 50.0)));
    let roles = Roles::of(&start);
    let w = Wiring::new(&start, &roles);
    let done = lay_out(&w, &like(&w, "U1").0, &w, &[], Wish::Best, Step::New("Lay out alike")).unwrap();
    assert!(done.copies.is_empty() && done.board.tracks.len() == start.tracks.len());
}
