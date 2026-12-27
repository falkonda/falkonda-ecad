//! Gives all names of parts their places again, and says how far they are from their parts:
//! `cargo run --release -p ecad-arrange --example names -- BOARD...`

use ecad_arrange::labels::{apply, body, gap, labels, letters};
use ecad_board::{Board, Layer};
use ecad_shape::item;
use std::collections::HashSet;
use std::time::Instant;

fn main() {
    println!("{:28} {:>5} {:>6} {:>6} {:>6} {:>6} {:>6} {:>7}", "board", "names", "hidden", ">2 mm", ">4 mm", "nearer", "small", "mean");
    let mut sum = [0.0; 7];
    let is_told = std::env::var_os("TELL").is_some();
    let start = Instant::now();
    for path in std::env::args().skip(1) {
        let Ok(mut board) = Board::open(path.as_ref()) else { continue };
        let all: HashSet<_> = board.footprints.iter().map(|f| f.node).collect();
        if std::env::var_os("KEEP").is_none() {
            let found = labels(&board, &all);
            board.edit("Names", |e| apply(&found, e)).unwrap();
        }
        let bodies: Vec<_> = board.footprints.iter().map(body).collect();
        let mut n = [0.0; 7];
        for (i, f) in board.footprints.iter().enumerate() {
            let side = usize::from(f.side == Layer::B_CU);
            let printed = f.texts.iter().filter(|t| t.text == f.reference() && [Layer::F_SILK, Layer::B_SILK].contains(&t.layer));
            for t in printed.filter(|_| !bodies[i][side].is_empty() && f.pads.len() > 1) {
                n[0] += 1.0;
                if !t.visible {
                    n[1] += 1.0;
                    continue;
                }
                let r = item::text(t, &t.text, 10_000).bounds();
                let far = gap(&r, &bodies[i][side]);
                let like = |j: &usize| *j != i && letters(board.footprints[*j].reference()) == letters(f.reference());
                let other = (0..bodies.len()).filter(like).map(|j| (gap(&r, &bodies[j][side]), j)).min_by(|a, b| a.0.total_cmp(&b.0));
                n[2] += f64::from(u8::from(far > 2.0));
                n[3] += f64::from(u8::from(far > 4.0));
                if let Some((near, j)) = other.filter(|o| o.0 < far) {
                    n[4] += 1.0;
                    if is_told {
                        println!("  {} is {far:.1} mm away, {} only {near:.1}", f.reference(), board.footprints[j].reference());
                    }
                }
                n[5] += f64::from(u8::from(t.size.y < 900_000));
                n[6] += far;
            }
        }
        let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().into_owned();
        println!("{name:28.28} {:5} {:6} {:6} {:6} {:6} {:6} {:7.2}", n[0], n[1], n[2], n[3], n[4], n[5], n[6] / (n[0] - n[1]).max(1.0));
        sum.iter_mut().zip(n).for_each(|(s, n)| *s += n);
    }
    println!("{:28} {:5} {:6} {:6} {:6} {:6} {:6} {:7.2}  in {:.1} s", "all", sum[0], sum[1], sum[2], sum[3], sum[4], sum[5], sum[6] / (sum[0] - sum[1]), start.elapsed().as_secs_f64());
}
