//! Coils of copper over a plane, against formulas and measured ones.

use ecad_board::{Board, NetId};
use ecad_copper::{Loops, Picture};
use ecad_sim::Complex;
use std::f64::consts::{PI, TAU};
use ecad_roles::PadRef;
use ecad_signal::current::loop_over_plane;

/// Four layers: ground is the second one, `height` below the front, and the third is close to it.
fn board(height: f64, gap: f64, content: &str) -> Board {
    let text = format!(
        r#"(kicad_pcb (version 20260206) (generator "test") (general (thickness 1.6))
        (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal))
        (setup (stackup
            (layer "F.Cu" (type "copper") (thickness 0.035))
            (layer "dielectric 1" (type "prepreg") (thickness {height}) (material "FR4") (epsilon_r 4.5))
            (layer "In1.Cu" (type "copper") (thickness 0.035))
            (layer "dielectric 2" (type "core") (thickness {gap}) (material "FR4") (epsilon_r 4.5))
            (layer "In2.Cu" (type "copper") (thickness 0.035))
            (layer "dielectric 3" (type "prepreg") (thickness 1) (material "FR4") (epsilon_r 4.5))
            (layer "B.Cu" (type "copper") (thickness 0.035))))
        {content})"#
    );
    Board::parse(text).unwrap()
}

/// A part with a pad on `+5V`, and one on `GND` some way below it.
fn part(name: &str, x: f64, y: f64, size: (f64, f64), apart: f64) -> String {
    let pad = |number: &str, y: f64, net: &str| {
        format!(
            r#"(pad "{number}" smd rect (at 0 {y}) (size {} {}) (layers "F.Cu") (net "{net}"))"#,
            size.0, size.1
        )
    };
    format!(
        r#"(footprint "Part" (layer "F.Cu") (at {x} {y}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) {} {})"#,
        pad("1", 0.0, "+5V"),
        pad("2", apart, "GND")
    )
}

fn track(a: (f64, f64), b: (f64, f64), width: f64, net: &str) -> String {
    format!(
        r#"(segment (start {} {}) (end {} {}) (width {width}) (layer "F.Cu") (net "{net}"))"#,
        a.0, a.1, b.0, b.1
    )
}

fn via(x: f64, y: f64, drill: f64, net: &str) -> String {
    format!(
        r#"(via (at {x} {y}) (size {}) (drill {drill}) (layers "F.Cu" "B.Cu") (net "{net}"))"#,
        drill + 0.25
    )
}

/// A plane from -30 to 80 and from -30 to 30.
fn plane(layer: &str, net: &str) -> String {
    let points = "(xy -30 -30) (xy 80 -30) (xy 80 30) (xy -30 30)";
    format!(
        r#"(zone (net "{net}") (layer "{layer}") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
        (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
        (polygon (pts {points})) (filled_polygon (layer "{layer}") (pts {points})))"#
    )
}

fn loops(board: &Board) -> Loops {
    let net = |name: &str| NetId(board.nets.iter().position(|n| n == name).unwrap() as u32);
    let picture = Picture::new(board);
    let grounds = picture.grounds(&[net("GND")]);
    let place = |part: u32| (vec![PadRef { part, pad: 0 }], vec![PadRef { part, pad: 1 }]);
    let places: Vec<_> = (0..board.footprints.len() as u32).map(place).collect();
    picture.loops(&grounds, net("+5V"), &places).unwrap()
}

/// In nanohenries, from the first place to the second.
fn nano(loops: &Loops) -> f64 {
    1e9 / loops.growth[0]
}

fn near(a: f64, b: f64, part: f64) {
    assert!((a - b).abs() <= part * b.abs(), "{a} is not near {b}");
}

/// A long track is so much longer than all around its ends that those don't matter.
#[test]
fn tracks_over_a_plane() {
    for (width, height) in [(0.2, 0.2), (0.5, 0.2), (1.0, 0.4), (3.0, 0.2)] {
        let content = [
            part("J1", 0.0, 0.0, (1.0, 1.0), 2.0),
            part("J2", 50.0, 0.0, (1.0, 1.0), 2.0),
            track((0.0, 0.0), (50.0, 0.0), width, "+5V"),
            via(0.0, 2.0, 0.3, "GND"),
            via(50.0, 2.0, 0.3, "GND"),
            plane("In1.Cu", "GND"),
        ];
        let found = nano(&loops(&board(height, 0.5, &content.concat())));
        near(found, 50.0 * loop_over_plane(width, height), 0.08);
    }
}

/// Between two vias in a pair of planes: `mu0 h / pi ln(s / r)`.
#[test]
fn planes() {
    let gap = 0.2;
    let content = |x: f64| {
        [
            part("J1", 0.0, 0.0, (1.0, 1.0), 2.0),
            part("J2", x, 0.0, (1.0, 1.0), 2.0),
            via(0.0, 0.0, 0.3, "+5V"),
            via(x, 0.0, 0.3, "+5V"),
            via(0.0, 2.0, 0.3, "GND"),
            via(x, 2.0, 0.3, "GND"),
            plane("In1.Cu", "GND"),
            plane("In2.Cu", "+5V"),
        ]
        .concat()
    };
    let [close, far] = [3.0, 10.0].map(|x| nano(&loops(&board(0.1, gap, &content(x)))));
    // The mesh is right to 6 % of the whole, which is more of the difference.
    near(far - close, 0.4 * gap * (10.0_f64 / 3.0).ln(), 0.25);
}

/// Capacitors with a via at the end of each pad, measured on solid models a hundred times as large
/// (H. Johnson, <https://www.sigcon.com/Pubs/news/6_09.htm>), in nanohenries. Where the vias were
/// isn't told there, so this puts them next to the usual pads, and comes out higher. The formulas
/// that Intel gives for the same (<https://www.intel.com/content/www/us/en/docs/programmable/683073/current/mounting-inductance.html>)
/// come out higher still, from 0.86 to 2.17 for 0603.
#[test]
fn capacitors_with_their_vias() {
    let sizes = [("0603", 1.6, 0.8, 0.8), ("0402", 1.0, 0.5, 0.5)];
    let measured = [[0.50, 0.59, 0.77, 1.16], [0.42, 0.50, 0.67, 1.01]];
    for ((name, length, width, pad), measured) in sizes.into_iter().zip(measured) {
        for (height, measured) in [0.102, 0.152, 0.254, 0.508].into_iter().zip(measured) {
            let end = length + pad / 2.0 + 0.2;
            let content = [
                part("C1", 0.0, 0.0, (width, pad), length),
                part("J1", 40.0, 0.0, (4.0, 4.0), 5.0),
                via(0.0, -pad / 2.0 - 0.2, 0.25, "+5V"),
                track((0.0, -pad / 2.0 - 0.2), (0.0, 0.0), width, "+5V"),
                via(0.0, end, 0.25, "GND"),
                track((0.0, end), (0.0, length), width, "GND"),
                (0..9)
                    .map(|i| via(39.0 + f64::from(i % 3), f64::from(i / 3) - 1.0, 0.25, "+5V"))
                    .collect(),
                (0..9)
                    .map(|i| via(39.0 + f64::from(i % 3), f64::from(i / 3) + 4.0, 0.25, "GND"))
                    .collect(),
                plane("In1.Cu", "GND"),
                plane("In2.Cu", "+5V"),
            ];
            let found = nano(&loops(&board(height, 0.01, &content.concat())));
            let all = found + loop_over_plane(width, height) * length;
            assert!(
                (1.0..1.5).contains(&(all / measured)),
                "{name} {height}: {all} for {measured}"
            );
        }
    }
}

/// A supply plane over ground, with a via into it at each of some places. Gives how it is fed.
fn plane_pair(gap: f64, ports: &[(f64, f64)]) -> Loops {
    let mut content = vec![plane("In1.Cu", "GND"), plane("In2.Cu", "+5V")];
    for (i, &(x, y)) in ports.iter().enumerate() {
        content.push(part(&format!("J{i}"), x, y, (1.0, 1.0), 2.0));
        content.push(via(x, y, 0.8, "+5V"));
        content.push(via(x, y + 2.0, 0.8, "GND"));
    }
    let board = board(0.1, gap, &content.concat());
    let net = |name: &str| NetId(board.nets.iter().position(|n| n == name).unwrap() as u32);
    let picture = Picture::new(&board);
    let grounds = picture.grounds(&[net("GND")]);
    let place = |part: u32| (vec![PadRef { part, pad: 0 }], vec![PadRef { part, pad: 1 }]);
    let places: Vec<_> = (0..ports.len() as u32).map(place).collect();
    picture.loops_and_plates(&grounds, net("+5V"), &places, 160).unwrap()
}

/// The voltage at the last port for 1 A into the first one.
fn through(loops: &Loops, hertz: f64) -> Complex {
    let (n, s) = (loops.count, Complex::new(0.0, TAU * hertz));
    let parts = n - loops.plates.len();
    let factor = Complex::from(1.0) / (s + Complex::from(loops.ratio));
    let mut m: Vec<Vec<Complex>> =
        (0..n).map(|i| (0..n).map(|j| factor * loops.growth[i * n + j].into()).collect()).collect();
    for (i, p) in loops.plates.iter().enumerate() {
        m[parts + i][parts + i] += s * Complex::new(p.farads, -p.farads * p.loss);
    }
    let mut x = vec![Complex::default(); n];
    x[0] = 1.0.into();
    for i in 0..n {
        for k in i + 1..n {
            let part = m[k][i] / m[i][i];
            let (above, below) = m.split_at_mut(k);
            below[0][i..].iter_mut().zip(&above[i][i..]).for_each(|(a, b)| *a -= part * *b);
            let done = part * x[i];
            x[k] -= done;
        }
    }
    for i in (0..n).rev() {
        let done = (i + 1..n).fold(Complex::default(), |sum, k| sum + m[i][k] * x[k]);
        x[i] = (x[i] - done) / m[i][i];
    }
    x[parts - 1]
}

/// Two bare planes from one place to another, by the exact sum over all ways in which a wave can
/// stand between them (Okoshi; Lei, Techentin and Gilbert, IEEE Trans. MTT 47, 1999).
fn exact(gap: f64, [a, b]: [(f64, f64); 2], hertz: f64, ratio: f64) -> Complex {
    let (wide, high) = (0.110, 0.060);
    let mu = 4e-7 * PI;
    let epsilon = 4.5 * 8.854e-12;
    let s = Complex::new(0.0, TAU * hertz);
    let coil = s * mu.into() + Complex::from(ratio * mu);
    let plate = s * Complex::new(epsilon, -0.02 * epsilon);
    let place = |v: f64| (v + 30.0) * 1e-3;
    let mut sum = Complex::default();
    for m in 0..60 {
        for n in 0..60 {
            let (kx, ky) = (f64::from(m) * PI / wide, f64::from(n) * PI / high);
            let shape = |p: (f64, f64)| (kx * place(p.0)).cos() * (ky * place(p.1)).cos();
            let twice = |k: i32| if k == 0 { 1.0 } else { 2.0 };
            let weight = twice(m) * twice(n) * shape(a) * shape(b);
            sum += Complex::from(weight) / (coil * plate + (kx * kx + ky * ky).into()) * coil;
        }
    }
    sum * (gap * 1e-3 / (wide * high)).into()
}

/// Planes that ring: a board of 110 by 60 mm, whose first waves stand at 644 MHz and 1.18 GHz.
#[test]
fn planes_that_ring() {
    let ends = [(-22.0, -20.0), (70.0, 15.0)];
    for gap in [0.1, 0.5] {
        let loops = plane_pair(gap, &ends);
        let whole: f64 = loops.plates.iter().map(|p| p.farads).sum();
        near(whole, 8.854e-15 * 4.5 * 110.0 * 60.0 / gap, 0.02);
        let grid: Vec<f64> = (0..=700).map(|i| 1e7 * 10f64.powf(f64::from(i) / 330.0)).collect();
        let own: Vec<f64> = grid.iter().map(|&f| through(&loops, f).magnitude()).collect();
        let wanted: Vec<f64> =
            grid.iter().map(|&f| exact(gap, ends, f, loops.ratio).magnitude()).collect();
        let peaks = |of: &[f64]| -> Vec<(f64, f64)> {
            let is_peak = |i: &usize| of[*i] > of[i - 1] && of[*i] > of[i + 1];
            (1..of.len() - 1).filter(is_peak).map(|i| (grid[i], of[i])).collect()
        };
        let (own_peaks, peaks) = (peaks(&own), peaks(&wanted));
        for (own, wanted) in own_peaks.iter().zip(&peaks).take(2) {
            near(own.0, wanted.0, 0.04);
            near(own.1, wanted.1, 0.08);
        }
        // Below the first of them the whole curve is the same.
        let slow = grid.iter().take_while(|&&f| f < 3e8).count();
        own.iter().zip(&wanted).take(slow).for_each(|(a, b)| near(*a, *b, 0.04));
    }
}
