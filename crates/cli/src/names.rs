use ecad_arrange::names::{self, Told, Which};
use ecad_board::Board;
use ecad_guide::{Change, Level, Tip};
use ecad_roles::Roles;
use ecad_sexpr::NodeId;
use std::path::Path;
use std::process::ExitCode;

/// `ecad names BOARD [--fix] [-o FILE]`: names and marks on the board that mislead.
/// `ecad names BOARD print [auto|all|larger|none] [-o FILE]`: which names the board gets.
/// `ecad names FILE PART always|never|auto`: whether one part has its name printed, on a board or in a schematic.
pub fn run(path: &str, options: &[&str]) -> crate::Outcome {
    match options {
        ["print", rest @ ..] => return choose(path, rest),
        [part, how @ ("always" | "never" | "auto")] => return choose_one(path, part, how),
        _ => {}
    }
    let (mut fixes, mut out) = (false, path);
    let mut options = options.iter();
    while let Some(o) = options.next() {
        match *o {
            "--fix" => fixes = true,
            "-o" => out = options.next().ok_or("expected a file after -o")?,
            _ => return Err(format!("unknown option {o}").into()),
        }
    }
    let mut board = Board::open(Path::new(path))?;
    let mut tips = find(&board);
    let count = tips.len();
    if fixes {
        for tip in &tips {
            let Some(Change::Board(change)) = tip.fix.as_ref().map(|f| &f.change) else { continue };
            board.edit("Correct printed names", |e| change(e))?;
            println!("{}: {}", tip.title, tip.fix.as_ref().map_or("", |f| &f.label));
        }
        crate::files::save(&board, out)?;
        println!("wrote {out}");
        tips = find(&board);
    }
    tell(&tips);
    match (count, tips.len()) {
        (_, 0) => eprintln!("All printed names are right"),
        (_, left) if fixes => eprintln!("{left} things are left for you"),
        (_, left) => eprintln!("{left} things; --fix corrects those with an answer in brackets"),
    }
    Ok(if tips.iter().any(|t| t.level == Level::Problem) { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn choose(path: &str, options: &[&str]) -> crate::Outcome {
    let (which, out) = match options {
        [] => (None, path),
        ["-o", out] => (None, *out),
        [which] => (Some(which.parse::<Which>()?), path),
        [which, "-o", out] => (Some(which.parse::<Which>()?), *out),
        _ => return Err("expected auto, all, larger or none, and perhaps -o FILE".into()),
    };
    let mut board = Board::open(Path::new(path))?;
    let which = which.unwrap_or_else(|| names::wanted(&board));
    let all = board.footprints.iter().map(|f| f.node).collect();
    let told = board.edit("Choose the printed names", |e| names::print_names(e, &all, which, &|_| true))?;
    crate::files::save(&board, out)?;
    // What is chosen again is chosen the same way.
    if Path::new(out).with_extension("kicad_pro").exists() {
        names::want(Path::new(out), which)?;
    }
    say(&board, which, &told);
    println!("wrote {out}");
    Ok(ExitCode::SUCCESS)
}

fn say(board: &Board, which: Which, told: &Told) {
    let listed = |nodes: &[NodeId]| {
        let mut all: Vec<&str> = board.footprints.iter().filter(|f| nodes.contains(&f.node)).map(|f| f.reference()).collect();
        all.sort_by(|a, b| ecad_schematic::natural_order(a, b));
        all.join(", ")
    };
    println!("{} names are printed", told.printed);
    if !told.left_out.is_empty() {
        let why = if which == Which::Auto { ", as they stand too close for all to be read" } else { "" };
        println!("  {} are left out{why}: {}", told.left_out.len(), listed(&told.left_out));
        println!("  The drawing for assembly has them all");
    }
    if !told.no_room.is_empty() {
        println!("  no free place near the part, so not printed or on something else: {}", listed(&told.no_room));
    }
}

fn choose_one(path: &str, part: &str, how: &str) -> crate::Outcome {
    let text = if how == "auto" { "" } else { how };
    let (file, label) = (Path::new(path), "Say whether a name is printed");
    if file.extension().is_some_and(|e| e == "kicad_sch") {
        crate::fix::say_in_schematic(file, part, label, &[(names::FIELD, text)])?;
        println!("{part}: its name is {}", in_words(how));
        return Ok(ExitCode::SUCCESS);
    }
    let mut board = Board::open(file)?;
    crate::fix::say_on_board(&mut board, part, label, &[(names::FIELD, text)])?;
    let Some(f) = board.footprint(part) else { return Err(format!("there is no {part} on this board").into()) };
    let (node, which) = (f.node, names::wanted(&board));
    let told = board.edit(label, |e| names::print_names(e, &[node].into(), which, &|_| true))?;
    crate::files::save(&board, path)?;
    println!("{part}: its name is {}", in_words(how));
    if !told.no_room.is_empty() {
        let lies = if how == "always" { ", so it lies on something else" } else { "" };
        println!("  There is no free place for it near the part{lies}. Move something, then say it again");
    }
    Ok(ExitCode::SUCCESS)
}

fn in_words(how: &str) -> &'static str {
    match how {
        "always" => "always printed",
        "never" => "never printed",
        _ => "printed where it helps",
    }
}

pub fn find(board: &Board) -> Vec<Tip> {
    ecad_advice::names(board, &Roles::of(board))
}

pub fn tell(tips: &[Tip]) {
    for tip in tips {
        let level = if tip.level == Level::Problem { "error" } else { "warning" };
        let fix = tip.fix.as_ref().map_or(String::new(), |f| format!(" [{}]", f.label));
        println!("{level}: {}{fix}\n    {}", tip.title, tip.says);
    }
}
