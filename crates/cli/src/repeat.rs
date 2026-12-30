//! `ecad repeat`: lays equal circuits out like one that is finished.

use crate::track::save;
use ecad_board::Board;
use ecad_connect::Network;
use ecad_draft::Follow;
use ecad_geom::{MM, Pt};
use ecad_repeat::{Circuit, Laid, Place, Spot, Step, Wiring, Wish, circuit_of, circuits, copies, lay_out, open_inside};
use ecad_roles::Roles;
use ecad_shape::item::Outlines;
use std::path::Path;
use std::process::ExitCode;

const LABEL: &str = "Lay out alike";

/// `ecad repeat BOARD [PART...] [--to PART...] [--row|--column|--here] [--try] [-o FILE]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let (mut out, mut wish, mut write) = (file, Wish::Best, true);
    let (mut names, mut only, mut is_to): (Vec<&str>, Vec<&str>, bool) = (Vec::new(), Vec::new(), false);
    let mut words = words.iter();
    while let Some(&w) = words.next() {
        match w {
            "--to" => is_to = true,
            "--row" => wish = Wish::Row,
            "--column" => wish = Wish::Column,
            "--here" => wish = Wish::Here,
            "--try" => write = false,
            "-o" => out = words.next().ok_or("expected a file after -o")?,
            o if o.starts_with('-') => return Err(format!("unknown option {o}").into()),
            name if is_to => only.push(name),
            name => names.push(name),
        }
    }
    if is_to && only.is_empty() {
        return Err("which part of the copy? It goes after --to".into());
    }
    let old = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let roles = Roles::of(&old);
    let wiring = Wiring::new(&old, &roles);
    let find = |name: &&str| {
        let found = old.footprints.iter().position(|f| f.reference().eq_ignore_ascii_case(name));
        found.ok_or(format!("there is no part {name} on the board"))
    };
    let parts: Vec<usize> = names.iter().map(find).collect::<Result<_, _>>()?;
    let only: Vec<usize> = only.iter().map(find).collect::<Result<_, _>>()?;
    let source = match parts[..] {
        [] => return list(&wiring),
        [one] => {
            let all = circuits(&wiring);
            let (g, c) = circuit_of(&all, &[one])
                .ok_or(format!("{} is in no circuit that repeats. Name all parts of the circuit to look for others wired like it", names[0]))?;
            all[g][c].clone()
        }
        _ => {
            let main = parts.iter().max_by_key(|&&p| (old.footprints[p].pads.len(), std::cmp::Reverse(p)));
            let name = main.map_or(String::new(), |&p| old.footprints[p].reference().to_owned());
            Circuit { name, parts: parts.iter().map(|&p| Some(p)).collect(), is_sheet: false }
        }
    };
    let set: Vec<usize> = source.all().collect();
    let source = Circuit { parts: set.iter().map(|&p| Some(p)).collect(), ..source };
    let mut others = copies(&wiring, &set, &wiring);
    if !only.is_empty() {
        if let Some(lost) = only.iter().find(|p| !others.iter().any(|c| c.all().any(|q| q == **p))) {
            return Err(format!("{} is in no circuit that is equal to {}", old.footprints[*lost].reference(), source.name).into());
        }
        others.retain(|c| c.all().any(|p| only.contains(&p)));
    }
    if others.is_empty() {
        return Err(format!("nothing else on the board is wired like {}", source.name).into());
    }
    println!("{}: {}", source.name, state(&old, &source));
    let mut done = lay_out(&wiring, &source, &wiring, &others.iter().collect::<Vec<_>>(), wish, Step::New(LABEL))?;
    Follow::new(&old).go(&mut done.board, LABEL)?;
    for (copy, laid) in others.iter().zip(&done.copies) {
        match laid {
            Ok((spot, laid)) => println!("{}: {}{}", copy.name, place(spot), notes(laid)),
            Err(why) => println!("{}: left as it is, as {why}", copy.name),
        }
    }
    if done.removed > 0 {
        println!("{} tracks and vias of others were in the way and are gone: `ecad route` lays them anew", done.removed);
    }
    let mut board = done.board;
    if !write {
        return Ok(ExitCode::SUCCESS);
    }
    let done = save(&mut board, out)?;
    match (open(&old), open(&board)) {
        (_, 0) => println!("everything is connected"),
        (before, now) => println!("{} open, {before} before: `ecad route {out}` lays them", count(now, "connection is", "connections are")),
    }
    Ok(done)
}

/// How many connections of a board are missing.
fn open(board: &Board) -> usize {
    Network::new(&Outlines::without_rules(board, 5_000)).gaps().len()
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What there is of a circuit.
fn state(board: &Board, c: &Circuit) -> String {
    let parts: Vec<usize> = c.all().collect();
    let open = match open_inside(board, &parts) {
        0 => "all connected".to_owned(),
        n => format!("{n} open"),
    };
    format!("{}, {open}", count(parts.len(), "part", "parts"))
}

fn list(w: &Wiring) -> crate::Outcome {
    let all = circuits(w);
    if all.is_empty() {
        println!("no circuit is there more than once");
        return Ok(ExitCode::SUCCESS);
    }
    for group in &all {
        let kind = if group[0].is_sheet { "the same sheet" } else { "wired alike" };
        println!("{} times {kind}, {}:", group.len(), count(group[0].parts.len(), "part", "parts"));
        for c in group {
            let main = c.all().max_by_key(|&p| (w.board.footprints[p].pads.len(), std::cmp::Reverse(p)));
            let main = main.map_or("", |p| w.board.footprints[p].reference());
            let name = if c.name == main { main.to_owned() } else { format!("{} with {main}", c.name) };
            println!("  {name}: {}", state(w.board, c));
        }
    }
    println!("name one part of the circuit that is finished, and the others are laid out like it");
    Ok(ExitCode::SUCCESS)
}

/// Where a copy went, in words.
fn place(spot: &Spot) -> String {
    let by = spot.motion.to - spot.motion.from;
    let far = |v: i32, plus: &str, minus: &str| match v {
        0 => None,
        v => Some(format!("{:.1} mm {}", f64::from(v.abs()) / f64::from(MM), if v > 0 { plus } else { minus })),
    };
    let ways: Vec<String> = far(by.x, "right", "left").into_iter().chain(far(by.y, "below", "above")).collect();
    let mut out = match spot.place {
        Place::Here => "where it stands".to_owned(),
        Place::Near(d) => format!("{d:.1} mm from where it stood, as there is something else"),
        Place::InLine => format!("in line, {}", ways.join(", ")),
        Place::Free => format!("where there is room, {}", ways.join(", ")),
        Place::Beside => "beside the board, as there is no room for it".to_owned(),
    };
    if by == Pt::default() {
        out = "in the same place".to_owned();
    }
    let turn = (spot.motion.turn.0 * 10.0).round() / 10.0;
    if turn != 0.0 {
        out += &format!(", turned by {turn}°");
    }
    if spot.motion.is_flipped {
        out += ", on the other side";
    }
    out
}

fn notes(laid: &Laid) -> String {
    let mut out = String::new();
    let mut add = |all: &[String], words: &str| {
        if !all.is_empty() {
            out += &format!("; {words} {}", all.join(", "));
        }
    };
    add(&laid.missing, "it has nothing for");
    add(&laid.other_footprint, "other footprints:");
    add(&laid.blocked, "there is not enough room for the tracks of");
    add(&laid.other_wiring, "wired in another way, so without the tracks of");
    if laid.left_out > 0 {
        out += &format!("; {} on layers that this board lacks left out", laid.left_out);
    }
    out
}
