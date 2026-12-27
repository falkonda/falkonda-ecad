//! Judges the places of the parts on finished boards, to see what professionals keep to and to hold ours
//! against theirs. `--tell` lists what could be better.
//!
//!     review [--tell] BOARD...

use ecad_arrange::review::{Habit, review};
use ecad_board::Board;
use ecad_roles::{Drawn, Roles};
use ecad_schematic::Design;
use std::path::Path;

fn main() {
    let (options, paths): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let tells = options.iter().any(|o| o == "--tell");
    print!("{:28}{:>6}", "", "points");
    Habit::ALL.iter().for_each(|h| print!("{:>9}", format!("{h:?}").chars().take(8).collect::<String>()));
    println!();
    for path in &paths {
        let name = Path::new(path).file_stem().unwrap_or_default().to_string_lossy();
        let board = match Board::open(path.as_ref()) {
            Ok(b) => b,
            Err(e) => {
                println!("{name:28} {e}");
                continue;
            }
        };
        let drawn = Design::load(&Path::new(path).with_extension("kicad_sch")).map(|d| Drawn::of(&d)).unwrap_or_default();
        let found = review(&board, Roles::with_hints(&board, &drawn));
        print!("{name:28.28}{:6.2}", found.points());
        for h in Habit::ALL {
            match found.of(h) {
                Some(c) => print!("{:>9}", format!("{:.2}/{}", c.good, c.cases)),
                None => print!("{:>9}", "-"),
            }
        }
        println!();
        for r in found.checks.iter().filter(|_| tells).flat_map(|c| &c.remarks) {
            println!("    {:.2}  {}", r.good, r.says);
        }
    }
}
