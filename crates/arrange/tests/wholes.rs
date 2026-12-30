//! Circuits that are finished in themselves move as one piece, with their tracks.

#[path = "../../repeat/tests/channels/mod.rs"]
mod channels;

use channels::{board, from, heap, named, neat};
use ecad_arrange::{Options, Proposal, arrange, old_tracks};
use ecad_board::Board;
use ecad_geom::{MM, Pt};
use ecad_repeat::{is_begun, open_inside};
use ecad_roles::Roles;

fn quick() -> Options {
    Options { count: 1, effort: 0.3, ..Options::default() }
}

fn placed(board: &mut Board, options: &Options) -> Proposal {
    let best = arrange(board, Roles::of(board), options, &|_| true).remove(0);
    let old = old_tracks(board, &best);
    board.edit("Place", |e| best.apply(e).and_then(|_| e.delete(&old))).unwrap();
    best
}

fn channel(board: &Board, n: usize) -> Vec<usize> {
    let names = ["U", "R", "C"].map(|p| format!("{p}{n}"));
    (0..board.footprints.len()).filter(|&i| names.iter().any(|n| n == board.footprints[i].reference())).collect()
}

fn is_on(board: &Board, name: &str, w: i32, h: i32) -> bool {
    let is_in = |p: Pt| (0..w * MM).contains(&p.x) && (0..h * MM).contains(&p.y);
    named(board, name).pads.iter().all(|p| is_in(p.position))
}

#[test]
fn finished_circuits_get_their_places_as_one_piece() {
    let mut b = board(&[neat(120.0, 10.0), neat(120.0, 30.0), heap(120.0, 50.0)], Some((60.0, 40.0)));
    let best = placed(&mut b, &quick());
    assert!(best.no_room.is_empty());
    assert_eq!(b.tracks.len(), 6);
    for n in [1, 2] {
        // Turned as a whole, so seen from the chip the others are where they were.
        let turn = from(&board(&[neat(0.0, 0.0)], None), "U1", "U1").2 + named(&b, &format!("U{n}")).transform.rotate.0;
        let (x, y, r) = from(&b, &format!("U{n}"), &format!("R{n}"));
        let (sin, cos) = turn.to_radians().sin_cos();
        let near = |a: f64, b: f64| (a - b).abs() < 0.002;
        assert!(near(x, -5.0 * cos - sin) && near(y, 5.0 * sin - cos) && r == 0.0, "{n}: {x} {y} {r}, turned by {turn}");
        assert!(is_on(&b, &format!("U{n}"), 60, 40));
        // With its tracks, which still join the same pads.
        assert_eq!(open_inside(&b, &channel(&b, n)), 0);
    }
    assert!(is_on(&b, "R3", 60, 40) && !is_begun(&b, &channel(&b, 3)));
    let why = &best.moves.iter().find(|m| m.reference == "R1").unwrap().reason;
    assert_eq!(why, "with the rest of CH1, which is finished and moves as one piece");
}

#[test]
fn they_are_taken_apart_if_asked() {
    let mut b = board(&[neat(120.0, 10.0), neat(120.0, 30.0)], Some((60.0, 40.0)));
    placed(&mut b, &Options { splits: true, ..quick() });
    assert!(b.tracks.is_empty());
}

#[test]
fn what_has_its_place_is_left_alone() {
    let mut b = board(&[neat(15.0, 10.0), neat(120.0, 30.0)], Some((60.0, 40.0)));
    let before = named(&b, "U1").transform;
    let only = channel(&b, 2).into_iter().map(|i| b.footprints[i].node).collect();
    placed(&mut b, &Options { only: Some(only), ..quick() });
    assert_eq!(named(&b, "U1").transform, before);
    assert_eq!((open_inside(&b, &channel(&b, 1)), open_inside(&b, &channel(&b, 2))), (0, 0));
    assert!(is_on(&b, "C2", 60, 40));
}
