use ecad_blocks::{Layouts, Shelf};
use ecad_board::{BLANK, Board};
use ecad_library::Libraries;
use ecad_repeat::Wish;
use ecad_schematic::{Audience, Design, Nets};
use ecad_update::Options;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

pub fn run(schematic: &str, board: &str, words: &[&str]) -> crate::Outcome {
    let mut options = Options::default();
    let (mut write, mut is_plain) = (false, false);
    for &word in words {
        match word {
            "--write" => write = true,
            "--as-kicad" => (options.follow, is_plain) = (false, true),
            "--no-layouts" => is_plain = true,
            "--by-reference" => options.by_reference = true,
            "--keep-footprints" => options.replace_footprints = false,
            "--delete-extra" => options.delete_extra = true,
            "--locked-too" => options.override_locks = true,
            other => return Err(format!("unknown option {other}").into()),
        }
    }
    let path = Path::new(board);
    let design = Design::load(schematic.as_ref())?;
    let new = !path.exists();
    let mut board = if new { Board::open_as(path, BLANK)? } else { Board::open(path)? };
    if new {
        board = ecad_finish::titled(board, &design);
    }
    let mut libraries = Libraries::for_project(path.parent().unwrap_or(Path::new("")));
    libraries.warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    let options = options.for_design(&design);
    let components = design.components(&Nets::new(&design), Audience::Board);
    let variants = design.variants();
    let start = Instant::now();
    let layouts = if is_plain { Layouts::default() } else { Layouts::of(&design, path, Shelf::usual().as_ref()) };
    layouts.lend(&mut libraries);
    let report = match write {
        true => ecad_update::apply(&mut board, &components, &variants, &libraries, &options)?,
        false => ecad_update::preview(&mut board, &components, &variants, &libraries, &options)?,
    };
    let fresh = match write && !is_plain && !report.added.is_empty() {
        true => layouts.lay_out(&mut board, &report.added.iter().copied().collect(), Wish::Best)?,
        false => Vec::new(),
    };
    if !fresh.is_empty() {
        let poured = ecad_fill::refill(board.clone());
        board.edit_along("Fill zones", |e| poured.store(e))?;
    }
    if write {
        board.edit_along("Print names", ecad_arrange::names::obey)?;
    }
    let took = start.elapsed();
    report.changes.iter().for_each(|c| println!("{c}"));
    report.notes.iter().for_each(|n| println!("note: {n}"));
    fresh.iter().for_each(|f| println!("{}", f.text()));
    if write && (new || !report.is_empty()) {
        crate::files::save(&board, path)?;
    }
    let done = if write { "made" } else { "to make" };
    let parts = components.len();
    eprintln!("{} changes {done} for {parts} parts, in {took:.1?}", report.changes.len());
    Ok(ExitCode::SUCCESS)
}
