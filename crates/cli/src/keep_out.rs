//! Areas of a board that forbid tracks, vias, copper, pads or parts: `ecad keep-out`.

use crate::track::{copper_layer, save, spot};
use ecad_board::{Board, Keepout, Layer};
use ecad_draft::KeepOut;
use ecad_geom::{Pt, Rect, format_mm, pt};
use std::path::Path;
use std::process::ExitCode;

/// What can be forbidden, by its name.
fn flag<'a>(k: &'a mut Keepout, name: &str) -> Option<&'a mut bool> {
    Some(match name {
        "tracks" => &mut k.tracks,
        "vias" => &mut k.vias,
        "copper" => &mut k.copper,
        "pads" => &mut k.pads,
        "parts" => &mut k.footprints,
        _ => return None,
    })
}

/// `ecad keep-out BOARD [CORNER CORNER...] [options]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let mut board = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let (mut corners, mut out, mut only_try): (Vec<Pt>, _, _) = (Vec::new(), file, false);
    let copper = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper());
    let (mut layers, mut no, mut name): (Vec<Layer>, _, _) = (copper.collect(), KeepOut::USUAL, String::new());
    let mut words = words.iter().copied();
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("expected something after {word}"));
        match word {
            "-o" => out = value()?,
            "--try" => only_try = true,
            "--name" => name = value()?.to_owned(),
            "--no" => {
                no = Keepout::default();
                for n in value()?.split(',') {
                    let known = flag(&mut no, n);
                    *known.ok_or(format!("{n} can't be forbidden: say tracks, vias, copper, pads or parts"))? = true;
                }
            }
            "--layer" => {
                let names = value()?.split(',');
                layers = names.map(|n| copper_layer(&board, n)).collect::<Result<_, _>>()?;
            }
            other if other.starts_with("--") => return Err(format!("ecad keep-out does not know {other}").into()),
            place => corners.push(spot(&board, place)?),
        }
    }
    if corners.is_empty() {
        list(&board);
        return Ok(ExitCode::SUCCESS);
    }
    if let &[a, b] = &corners[..] {
        corners = vec![a, pt(b.x, a.y), b, pt(a.x, b.y)];
    }
    let size = Rect::of(corners.iter().copied()).size();
    if corners.len() < 3 || size.0 == 0 || size.1 == 0 {
        return Err("name two corners across from each other, or all of them".into());
    }
    if no == Keepout::default() {
        return Err("an area that forbids nothing does nothing".into());
    }
    let area = KeepOut { corners, layers, no, name };
    println!("Nothing but what is allowed goes into {} × {} mm", mm(size.0), mm(size.1));
    if only_try {
        return Ok(ExitCode::SUCCESS);
    }
    board.edit("Keep an area free", |e| {
        let text = area.text(|l| e.layer_name(l));
        e.add(&text).map(drop)
    })?;
    save(&mut board, out)
}

fn mm(v: i64) -> String {
    format_mm(v as i32)
}

fn list(board: &Board) {
    let mut count = 0;
    for z in &board.zones {
        let Some(k) = z.keepout else { continue };
        count += 1;
        let r = z.outline.first().map_or(Rect::EMPTY, |o| o.bounds());
        let all = [("tracks", k.tracks), ("vias", k.vias), ("copper", k.copper), ("pads", k.pads), ("parts", k.footprints)];
        let no: Vec<&str> = all.iter().filter(|a| a.1).map(|a| a.0).collect();
        let layers: Vec<String> = z.layers.iter().map(|l| l.name()).collect();
        let name = if z.name.is_empty() { "(no name)" } else { &z.name };
        println!(
            "{name}\tno {}\t{}\t{},{} to {},{}",
            no.join(", "),
            layers.join(" "),
            format_mm(r.min.x),
            format_mm(r.min.y),
            format_mm(r.max.x),
            format_mm(r.max.y)
        );
    }
    if count == 0 {
        println!("The board has no such area. Name two corners to make one, such as 100,80 120,95");
    }
}
