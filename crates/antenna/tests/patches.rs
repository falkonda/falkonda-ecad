//! Patches over ground, alone and side by side.

#![allow(dead_code)]

mod boards;

use ecad_advice::Advisor;
use ecad_antenna::{Antenna, Found, Model, Options, arrays, find};
use ecad_board::Board;
use ecad_rules::Rules;
use ecad_shape::Places;

fn open(text: &str) -> (Board, Advisor, Vec<Antenna>) {
    let board = Board::parse(text).unwrap();
    let rules = Rules::load(&board, &Places::new(&board));
    let advisor = Advisor::new(&board, &rules);
    let all = find(&advisor, &board).into_iter().map(|f| match f {
        Found::Copper(a) => a,
        other => panic!("{other:?}"),
    });
    let all = all.collect();
    (board, advisor, all)
}

fn options(from: f64, to: f64, listen: Vec<f64>) -> Options {
    Options { from, to, step: Some(0.6), case: [None, None], surface: Default::default(), listen }
}

#[test]
fn patches_are_found_by_their_shape() {
    let (board, advisor, all) = open(&boards::patches(5, 22.0));
    assert_eq!(all.len(), 5);
    assert!(all.iter().all(|a| a.patches() == 1 && a.plug.is_some() && a.part.is_none()));
    // The line leads to the lower side, so the patch is 16 mm long.
    let guess = all[0].guess(&advisor).unwrap();
    assert!((guess / 6.0e9 - 1.0).abs() < 0.05, "{guess}");
    let refs: Vec<&Antenna> = all.iter().collect();
    let found = arrays(&refs);
    let [array] = &found[..] else { panic!("{found:?}") };
    assert_eq!((array.members.len(), array.middle, array.ways.len()), (5, 2, 1));
    assert!((array.step(0) - 22.0).abs() < 1e-6);
    // Half a wave apart there is never a second beam; one wave apart it is there from the start.
    assert_eq!(array.limit(0, 6.8e9), None);
    assert!(array.limit(0, 13.627e9).unwrap() < 1.0);
    // Three are no array.
    let (_, _, three) = open(&boards::patches(3, 22.0));
    assert!(arrays(&three.iter().collect::<Vec<_>>()).is_empty());
    drop(board);
}

#[test]
fn copper_without_a_net_and_plugs_without_one_count() {
    // As files of other programs are: the plug joins nothing, and the line has a net without pads.
    let text = boards::patches(1, 22.0).replace(r#"(layers "F.Cu") (net "/P0")"#, r#"(layers "F.Cu") (net "")"#);
    let (_, _, all) = open(&text);
    assert_eq!((all.len(), all[0].patches()), (1, 1));
}

/// Measured by Wu, Alexopoulos and Fordham: its best match is near 7.6 GHz (after PIER 34, 2001, pages 165 to 187).
#[test]
#[ignore = "takes a minute: the fields around the copper are calculated"]
fn a_patch_rings_where_a_measured_one_did() {
    let (board, advisor, all) = open(&boards::patches(1, 22.0));
    let seen = Model::new(&advisor, &board, &all[0], options(6e9, 9e9, vec![7.5e9])).unwrap().solve(&mut |_| true);
    let all = seen.hertz.iter().zip(&seen.back).map(|(f, b)| (f / 1e9, b.magnitude()));
    let (at, least) = all.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    println!("{at:.3} GHz, {least:.3}, {} cells, {:?}", seen.cells, seen.far);
    assert!((at / 7.6 - 1.0).abs() < 0.02 && least < 0.4, "{at} {least}");
}

/// Five of them: the beam goes where it is sent, as wide as five sources that far apart make it.
#[test]
#[ignore = "takes a minute: the fields around the copper are calculated"]
fn a_beam_is_steered() {
    let (board, advisor, all) = open(&boards::patches(5, 22.0));
    let refs: Vec<&Antenna> = all.iter().collect();
    let array = &arrays(&refs)[0];
    let beams = array.solve(&advisor, &board, &refs, options(6.4e9, 8.6e9, vec![]), 7.5e9, &mut |_| true).unwrap();
    for to in [0.0, 20.0] {
        let b = beams.steer(0, to);
        println!("{to}: at {} {:.1} dBi {:.1} wide, {:?}, {:.2} back, {:.0}", b.at, 10.0 * b.gain.log10(), b.width, b.side, b.back, b.phase);
        assert!((b.at - to).abs() < 3.0, "{} instead of {to}", b.at);
        // 50.8 degrees through the length in waves. The edge of the ground, two waves away, makes one antenna a
        // little weaker straight ahead than beside it, and so the beam wider.
        let book = 50.8 / (5.0 * 22.0 / 39.97) / f64::to_radians(to).cos();
        assert!((b.width / book - 1.0).abs() < 0.2, "{} instead of {book}", b.width);
    }
    assert!(beams.coupling() < 0.2, "{}", beams.coupling());
}
