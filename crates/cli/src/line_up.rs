use crate::around::texts;
use crate::track::{point, save};
use ecad_board::Board;
use ecad_even::{FINE, Move, Thing, Way, bumps, move_all, offsets, order, place_of};
use ecad_geom::{Pt, Rect, format_mm};
use ecad_route::Settings;
use ecad_schematic::Design;
use ecad_sexpr::NodeId;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

/// How long the router may look for each part.
const PATIENCE: Duration = Duration::from_secs(4);
/// The grid of schematics.
const GRID: i32 = 1_270_000;

/// `ecad line-up BOARD|SCHEMATIC left|column|right|top|row|bottom|across|down PART... [--leave-tracks] [--try] [--anyway]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let (options, mut words): (Vec<&str>, Vec<&str>) = words.iter().partition(|w| w.starts_with("--"));
    if let Some(other) = options.iter().find(|o| !["--leave-tracks", "--try", "--anyway"].contains(o)) {
        return Err(format!("unknown option {other}").into());
    }
    let all = Way::ALL.map(Way::word).join(", ");
    let way = words.first().and_then(|w| Way::parse(w)).ok_or(format!("expected how: {all}"))?;
    words.remove(0);
    if words.len() < way.least() {
        return Err(format!("this needs at least {} parts", way.least()).into());
    }
    let (follow, write) = (!options.contains(&"--leave-tracks"), !options.contains(&"--try"));
    let label = if way.is_spread() { "Spread evenly" } else { "Line up" };
    if file.ends_with(".kicad_sch") { on_page(file, way, &words, follow, write, label) } else { on_board(file, way, &words, follow, write, options.contains(&"--anyway"), label) }
}

/// Which way each goes, and in which order.
fn plan(names: &[&str], nodes: &[NodeId], things: &[Thing], way: Way, grid: i32) -> Result<Vec<Move>, String> {
    let by = offsets(things, way, grid).map_err(|e| e.to_string())?;
    let order = order(things, &by);
    if order.is_empty() {
        println!("nothing to do: they are that way already");
    }
    for (name, by) in names.iter().zip(&by).filter(|(_, by)| **by != Pt::default()) {
        println!("{name}: by {}, {} mm", format_mm(by.x), format_mm(by.y));
    }
    Ok(order.into_iter().map(|i| Move { node: nodes[i], by: by[i] }).collect())
}

fn on_board(
    file: &str,
    way: Way,
    names: &[&str],
    follow: bool,
    write: bool,
    anyway: bool,
    label: &str,
) -> crate::Outcome {
    let old = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let mut found = Vec::new();
    for name in names {
        let f = old.footprints.iter().find(|f| f.reference().eq_ignore_ascii_case(name));
        found.push(f.ok_or(format!("there is no part {name} on the board"))?);
    }
    let nodes: Vec<NodeId> = found.iter().map(|f| f.node).collect();
    let things: Vec<Thing> = found.iter().map(|f| place_of(f)).collect();
    let moves = plan(names, &nodes, &things, way, FINE)?;
    if moves.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let settings = Settings::default();
    let done = move_all(&old, &moves, label, follow.then_some(&settings), PATIENCE)?;
    let open = done.open.iter().map(|(net, at)| format!("no way for a track of {} at {}", old.nets[net.0 as usize], point(*at)));
    let bumps = bumps(&old, &done.board, &nodes).into_iter().map(|(a, b)| format!("{a} would lie on {b}"));
    let trouble: Vec<String> = open.chain(bumps).collect();
    if !trouble.is_empty() && write && !anyway {
        return Err(format!("this can't be done without trouble:\n  {}\n--anyway takes that", trouble.join("\n  ")).into());
    }
    trouble.iter().for_each(|t| println!("{t}"));
    let mut board = done.board;
    ecad_draft::Follow::new(&old).go(&mut board, label)?;
    if write { save(&mut board, file) } else { Ok(ExitCode::SUCCESS) }
}

fn on_page(file: &str, way: Way, names: &[&str], follow: bool, write: bool, label: &str) -> crate::Outcome {
    let mut design = Design::load(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let mut nodes = Vec::new();
    let mut things = Vec::new();
    let mut on: Option<usize> = None;
    for name in names {
        let part = design.parts.iter().find(|p| p.reference.eq_ignore_ascii_case(name));
        let part = part.ok_or(format!("there is no part {name}"))?;
        let page = design.sheets[part.sheet].page;
        if on.is_some_and(|on| on != page) {
            return Err(format!("{name} is on another sheet than {}", names[0]).into());
        }
        on = Some(page);
        let node = design.symbol(part).node;
        let face = Rect::of(design.pins(part).map(|p| p.at).chain([design.symbol(part).at]));
        nodes.push(node);
        things.push(Thing { face, room: face.grown(GRID), sides: [true, false], is_fixed: false });
    }
    let moves = plan(names, &nodes, &things, way, GRID)?;
    let Some(page) = on.filter(|_| !moves.is_empty()) else { return Ok(ExitCode::SUCCESS) };
    let old = texts(&design);
    design.edit(page, label, |e| {
        for m in &moves {
            if follow { e.drag(&[m.node], m.by)? } else { e.translate(&[m.node], m.by)? }
        }
        e.tidy()
    })?;
    if write {
        crate::around::save(&design, &old)?;
    }
    Ok(ExitCode::SUCCESS)
}
