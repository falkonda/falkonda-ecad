//! `ecad vias`: rows of vias beside tracks, along the edge, a line, or all over an area.

use crate::track::{put, spot};
use ecad_board::{Board, NetId};
use ecad_draft::likely_net;
use ecad_geom::{Pt, format_mm, parse_mm, pt};
use ecad_route::{Along, Place, Router, Row, Settings, apart_for};
use ecad_rules::Rules;
use ecad_shape::Places;
use std::path::Path;
use std::process::ExitCode;

/// `ecad vias BOARD beside NET...|edge|along X,Y X,Y...|in X,Y X,Y... [options]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let mut board = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let (mut net, mut out, mut only_try) = (None, file, false);
    let (mut apart, mut gap, mut size) = (None, None, None);
    let mut named: Vec<&str> = Vec::new();
    let mut words = words.iter().copied();
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("expected something after {word}"));
        let mm = |w: &str| parse_mm(w).filter(|l| *l > 0).ok_or(format!("{w} is no length in mm"));
        match word {
            "-o" => out = value()?,
            "--try" => only_try = true,
            "--net" => net = Some(value()?.to_owned()),
            "--apart" => apart = Some(mm(value()?)?),
            "--up-to" => {
                let word = value()?;
                let number = word.trim_end_matches("GHz").parse().ok().filter(|g: &f64| *g > 0.0);
                apart = Some(apart_for(number.ok_or(format!("{word} is no frequency in GHz"))?));
            }
            "--gap" => gap = Some(mm(value()?)?),
            "--via" => size = Some(crate::fanout::via(value()?)?),
            _ if word.starts_with("--") => return Err(format!("what is {word}?").into()),
            _ => named.push(word),
        }
    }
    let Some((how, named)) = named.split_first() else {
        return Err("say where: beside NET, edge, along X,Y X,Y or in X,Y X,Y".into());
    };
    let along = match *how {
        "edge" => Along::Edge,
        "beside" => Along::Tracks(tracks_of(&board, named)?),
        "along" | "in" => {
            let points: Vec<Pt> = named.iter().map(|w| spot(&board, w)).collect::<Result<_, _>>()?;
            match (*how, &*points) {
                (_, [] | [_]) => return Err("this needs two points at least".into()),
                ("along", _) => Along::Line(points),
                (_, &[a, b]) => Along::Area(vec![a, pt(b.x, a.y), b, pt(a.x, b.y)]),
                _ => Along::Area(points),
            }
        }
        other => return Err(format!("vias go beside, along, in or at the edge, not {other}").into()),
    };
    let net = net.unwrap_or_else(|| likely_net(&board));
    let Some(id) = board.nets.iter().position(|n| *n == net).filter(|_| !net.is_empty()) else {
        return Err(format!("there is no net {net} on the board").into());
    };
    let rules = Rules::load(&board, &Places::new(&board));
    let places = Places::with_rules(&board, &rules);
    let router = Router::new(rules.on(&board, &places), Settings::default());
    let row = Row { along, net: NetId(id as u32), apart, gap, size };
    let found = router.row(&row);
    println!("{net}: {}", found.says());
    let (d, h) = found.size;
    if !found.changes.is_empty() {
        println!("  {} mm wide with a hole of {} mm; a wall up to {:.1} GHz", format_mm(d), format_mm(h), found.good_to());
    }
    for p in found.blocked.iter().take(5) {
        println!("  no room at {},{}", format_mm(p.x), format_mm(p.y));
    }
    drop(router);
    drop(places);
    drop(rules);
    if only_try || found.changes.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    put(&mut board, "Row of vias", &found.changes, out)
}

/// All tracks and vias of some nets.
fn tracks_of(board: &Board, nets: &[&str]) -> Result<Vec<Place>, String> {
    let mut all = Vec::new();
    for name in nets {
        let is_it = |n: &String| n == name || n.rsplit('/').next() == Some(*name);
        let net = board.nets.iter().position(is_it).ok_or(format!("there is no net {name} on the board"))?;
        let net = NetId(net as u32);
        all.extend((0..).zip(&board.tracks).filter(|(_, t)| t.net == net).map(|(i, _)| Place::Track(i)));
        all.extend((0..).zip(&board.vias).filter(|(_, v)| v.net == net).map(|(i, _)| Place::Via(i)));
    }
    if all.is_empty() { Err("there are no tracks to go beside".to_owned()) } else { Ok(all) }
}
