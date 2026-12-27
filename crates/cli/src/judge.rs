use ecad_arrange::review::{Review, review};
use ecad_board::Board;
use ecad_roles::Roles;
use std::path::Path;
use std::process::ExitCode;

/// Remarks of one kind that are written out without `--all`.
const FEW: usize = 3;

/// `ecad judge BOARD [OTHER...] [--all] [--json]`: how well the parts are placed.
pub fn run(options: &[&str]) -> crate::Outcome {
    let (options, paths): (Vec<&str>, Vec<&str>) = options.iter().partition(|o| o.starts_with("--"));
    let (mut all, mut json) = (false, false);
    for o in options {
        match o {
            "--all" => all = true,
            "--json" => json = true,
            _ => return Err(format!("unknown option {o}").into()),
        }
    }
    if paths.is_empty() {
        return Err("expected a board".into());
    }
    let mut out = Vec::new();
    for path in paths {
        let board = Board::open(Path::new(path))?;
        let found = review(&board, Roles::with_hints(&board, &crate::roles::drawn(path, None)?));
        if json {
            out.push(as_json(path, &board, &found));
        } else {
            tell(path, &found, all);
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&out)?);
    }
    Ok(ExitCode::SUCCESS)
}

fn tell(path: &str, found: &Review, all: bool) {
    println!("{path}: {:.1} of 10 for the places of its parts", found.points());
    for c in &found.checks {
        println!("  {:<22} {:>4.1}  {}", c.habit.name(), 10.0 * c.good, c.habit.why());
        let most = if all { usize::MAX } else { FEW };
        c.remarks.iter().take(most).for_each(|r| println!("      {}", r.says));
        if c.remarks.len() > most {
            println!("      and {} more, see --all", c.remarks.len() - most);
        }
    }
}

fn as_json(path: &str, board: &Board, found: &Review) -> serde_json::Value {
    let name = |node| board.footprints.iter().find(|f| f.node == node).map_or("", |f| f.reference());
    let checks: Vec<_> = found.checks.iter().map(|c| {
        let remarks: Vec<_> = c.remarks.iter().map(|r| {
            let parts: Vec<&str> = r.parts.iter().map(|&p| name(p)).collect();
            serde_json::json!({ "parts": parts, "points": 10.0 * r.good, "says": r.says })
        }).collect();
        serde_json::json!({ "name": c.habit.name(), "why": c.habit.why(), "looked_at": c.cases, "points": 10.0 * c.good, "remarks": remarks })
    }).collect();
    serde_json::json!({ "board": path, "points": found.points(), "checks": checks })
}
