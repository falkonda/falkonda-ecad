use crate::route::follow;
use ecad_arrange::{Options, Proposal, Trial, arrange, old_tracks, place_and_route_with};
use ecad_board::Board;
use ecad_compute::{Choice, Compute, Watch};
use ecad_draft::Follow;
use ecad_roles::Roles;
use ecad_sexpr::NodeId;
use std::collections::HashSet;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

const NOTHING: &str = "nothing to place: all parts are locked, or connectors and holes that have their place";

/// `ecad arrange BOARD [-o FILE] [--route [--seconds N]] [--why] [--count N] [--both-sides] [--all]`
///
/// A board that nobody has begun with also gets its layers and areas of ground, as with `ecad make`.
pub fn run(path: &str, options: &[&str]) -> crate::Outcome {
    let mut wanted = Options::default();
    let (mut out, mut tells, mut routes, mut seconds, mut count) = (None, false, false, None, None);
    let mut layers = None;
    let mut options = options.iter();
    while let Some(o) = options.next() {
        let mut number = || options.next().and_then(|n| n.parse::<u16>().ok()).ok_or("expected a number");
        match *o {
            "--effort" => wanted.effort = f64::from(number()?),
            "--seed" => wanted.seed = u64::from(number()?),
            "--count" => count = Some(usize::from(number()?)),
            "--seconds" => seconds = Some(Duration::from_secs(number()?.into())),
            "--route" => routes = true,
            "--both-sides" => wanted.both_sides = true,
            "--all" => wanted.move_connectors = true,
            "--why" => tells = true,
            "--layers" => layers = Some(crate::layers::number(options.next().ok_or("expected a number")?)?),
            "-o" => out = Some(*options.next().ok_or("expected a file after -o")?),
            _ => return Err(format!("unknown option {o}").into()),
        }
    }
    // Without a look at the tracks, the first one is as good a guess as the others.
    wanted.count = count.unwrap_or(if routes { wanted.count } else { 1 });
    let board = Board::open(Path::new(path))?;
    let drawn = crate::roles::drawn(path, None)?;
    let (mut board, roles, own) = match ecad_finish::is_open(&board) {
        true => {
            let own = ecad_finish::ready(ecad_finish::marked(board), &drawn, true, layers)?;
            own.layers.iter().chain(&own.signals.told()).chain(&own.rooms).for_each(|l| println!("  {l}"));
            (own.board.clone(), own.roles.clone(), Some(own))
        }
        false if layers.is_some() => {
            return Err("--layers is only for a board that nobody has begun with".into());
        }
        false => {
            let roles = Roles::with_hints(&board, &drawn);
            (board, roles, None)
        }
    };
    let with_ground = |b: &mut Board| own.as_ref().map_or(Ok(()), |o| o.add_ground(b));
    if routes {
        let compute = Compute::new(Choice::default());
        let (all, is_stopped) = follow(seconds, |watch| {
            place_and_route_with(&board, &roles, &wanted, &compute, watch, &with_ground)
        });
        let gets_ground = own.as_ref().is_some_and(|o| o.gets_ground);
        // So much work is not to be lost.
        let own = Path::new(path).with_extension("");
        let free = (1..).map(|i| format!("{}-arranged{}.kicad_pcb", own.display(), if i > 1 { format!("-{i}") } else { String::new() }));
        let mut free = free.filter(|name| !Path::new(name).exists());
        let out = out.map(str::to_owned).or_else(|| free.next()).ok_or(NOTHING)?;
        return routed(&board, &all?, is_stopped, &out, tells, gets_ground, &compute);
    }
    let found = arrange(&board, roles, &wanted, &|_| true);
    if found.is_empty() {
        println!("{NOTHING}");
        return Ok(ExitCode::SUCCESS);
    }
    for (i, f) in found.iter().enumerate() {
        let r = &f.report;
        println!(
            "layout {}: {} parts placed, about {:.0} mm of track and {:.0} vias{}",
            i + 1, r.movable, r.length, r.vias,
            if r.overflow > r.length * 0.02 { ", tight for this many layers" } else { "" },
        );
        tell(f, tells);
    }
    let Some(out) = out else { return Ok(ExitCode::SUCCESS) };
    for (i, f) in found.iter().enumerate() {
        let old = old_tracks(&board, f);
        // Said at the end, but the board has them only now.
        let without = without(&board, &old);
        tell_locked(&board, &old);
        let sizes = Follow::new(&board);
        board.edit("Place parts", |e| {
            e.delete(&old)?;
            f.apply(e)
        })?;
        sizes.go(&mut board, "Place parts")?;
        // out.kicad_pcb, out-2.kicad_pcb and so on.
        let name = Path::new(out);
        let name = match i {
            0 => name.to_path_buf(),
            _ => name.with_file_name(format!("{}-{}.kicad_pcb", name.file_stem().unwrap_or_default().display(), i + 1)),
        };
        let mut placed = board.clone();
        with_ground(&mut placed)?;
        crate::files::save(&placed, &name)?;
        ecad_finish::keep(&mut placed, &name)?;
        tell_misplaced(&placed, f);
        println!("wrote {}{without}", name.display());
        board.undo();
    }
    Ok(ExitCode::SUCCESS)
}

/// What was taken off with the parts.
fn without(board: &Board, old: &[NodeId]) -> String {
    let vias = board.vias.iter().filter(|v| old.contains(&v.node)).count();
    match (old.len() - vias, vias) {
        (0, 0) => String::new(),
        (tracks, vias) => format!(", without {tracks} old tracks and {vias} old vias of these parts"),
    }
}

/// Says so if a part did not come to the place that a person wants. Its reason stands in `--why` only.
fn tell_misplaced(placed: &Board, f: &Proposal) {
    let moved = |b: &ecad_arrange::wish::Broken| f.moves.iter().any(|m| m.node == b.node);
    let all: Vec<_> = ecad_arrange::wish::misplaced(placed).into_iter().filter(moved).collect();
    all.iter().for_each(|b| println!("  {}", b.text));
    if !all.is_empty() {
        println!("  If there was no room: make the board larger, name another place or take a smaller part. Then place again.");
    }
}

/// Says so if copper goes that a person locked.
fn tell_locked(board: &Board, old: &[NodeId]) {
    let tracks = board.tracks.iter().filter(|t| t.locked && old.contains(&t.node)).count();
    let vias = board.vias.iter().filter(|v| v.locked && old.contains(&v.node)).count();
    if tracks + vias > 0 {
        println!("  {tracks} locked tracks and {vias} locked vias are gone, as they hung on parts that moved");
    }
}

/// What there is to know about a layout. With `why`, also the reason for each part's place.
fn tell(f: &Proposal, why: bool) {
    if let Some(r) = &f.outline {
        let (w, h) = r.size();
        println!("  on a new board of {} x {} mm, as none was drawn", w as f64 / 1e6, h as f64 / 1e6);
    }
    let names = f.moves.iter().filter(|m| f.no_room.contains(&m.node)).map(|m| m.reference.as_str());
    let names: Vec<&str> = names.collect();
    if !names.is_empty() {
        println!("  no room for {}", names.join(", "));
    }
    let names = f.moves.iter().filter(|m| f.on_others.contains(&m.node)).map(|m| m.reference.as_str());
    let names: Vec<&str> = names.collect();
    if !names.is_empty() {
        println!("  something is in the way where a person wants {}", names.join(", "));
    }
    if why {
        let mut moves: Vec<_> = f.moves.iter().collect();
        moves.sort_by_key(|m| (m.reference.len(), &m.reference));
        // Parts of a finished circuit all have the same reason.
        let mut said: Vec<&str> = Vec::new();
        for m in &moves {
            let alike: Vec<String> = moves.iter().filter(|o| o.reason == m.reason).map(|o| o.reference.clone()).collect();
            if alike.len() < 4 {
                println!("  {} goes {}", m.reference, m.reason);
            } else if !said.contains(&m.reason.as_str()) {
                println!("  {} go {}", ecad_repeat::listed(&alike), m.reason);
                said.push(&m.reason);
            }
        }
    }
}

/// Says what became of layouts that were routed, and writes the best one with its tracks.
fn routed(board: &Board, all: &[Trial], is_stopped: bool, out: &str, tells: bool, gets_ground: bool, compute: &Compute) -> crate::Outcome {
    let Some(best) = all.first() else {
        println!("{}", if is_stopped { "stopped before there was a layout" } else { NOTHING });
        return Ok(ExitCode::from(u8::from(is_stopped)));
    };
    for (i, t) in all.iter().enumerate() {
        let (open, copper) = (t.routed.open.len(), &t.routed.copper);
        println!(
            "layout {}: {} of {} connections made, {:.0} mm of track and {} vias{}",
            i + 1, t.routed.wanted as usize - open, t.routed.wanted, copper.length().abs(), copper.vias.len(),
            if open > 0 && is_stopped { ", stopped early" } else { "" },
        );
        tell(&t.proposal, tells && i == 0);
    }
    tell_locked(board, &old_tracks(board, &best.proposal));
    let moved: HashSet<_> = best.proposal.moves.iter().map(|m| m.node).collect();
    let (mut finished, homeless) = ecad_finish::complete(best.finished()?, board, &moved, gets_ground, compute, &Watch::default())?;
    let mut doubts: Vec<_> = homeless.into_iter().collect();
    doubts.extend(ecad_finish::left_out(board, &finished));
    doubts.extend(ecad_finish::doubts(&finished, false));
    crate::files::save(&finished, out)?;
    ecad_finish::keep(&mut finished, Path::new(out))?;
    tell_misplaced(&finished, &best.proposal);
    println!("wrote layout 1 with its tracks to {out}");
    crate::fab::tell(&doubts);
    Ok(if best.routed.open.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
