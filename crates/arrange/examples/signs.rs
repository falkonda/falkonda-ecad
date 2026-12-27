//! Lists the words for connectors, buttons and test points, to see whether they are right.
//! `cargo run --release -p ecad-arrange --example signs -- [--print FOLDER] BOARDS`. With
//! `--print` it writes the boards with these words and without what people printed.

use ecad_arrange::signs::{Sign, print, signs};
use ecad_board::{Board, Layer};
use ecad_roles::Roles;

/// How many words people printed at the same parts, and which are others.
fn compare(board: &Board, found: &[Sign], path: &str) -> [usize; 2] {
    let plain = |s: &str| s.to_uppercase().replace(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '-', "");
    let mut out = [0; 2];
    for s in found {
        let Some(f) = board.footprints.iter().find(|f| f.node == s.part) else { continue };
        let near = |at: ecad_geom::Pt| {
            let texts = board.texts.iter().filter(move |t| t.visible && [Layer::F_SILK, Layer::B_SILK].contains(&t.layer) && t.position.distance(at) < 7e6);
            texts.flat_map(|t| t.text.split('\n')).map(plain).collect::<Vec<String>>()
        };
        for (node, word) in &s.pins {
            let Some(pad) = f.pads.iter().find(|p| p.node == *node) else { continue };
            let texts = near(pad.position);
            if texts.is_empty() {
                continue;
            }
            let is_same = texts.iter().any(|t| *t == plain(word) || t.trim_start_matches('+') == plain(word));
            out[usize::from(!is_same)] += 1;
            if !is_same {
                println!("    {path} {}: {word}, people: {}", f.reference(), texts.join(" "));
            }
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let folder = (args.first().is_some_and(|a| a == "--print")).then(|| args.drain(..2).last()).flatten();
    for path in args {
        let Ok(mut board) = Board::parse(std::fs::read_to_string(&path)?) else { continue };
        let real = board.clone();
        // As if nobody had printed anything.
        let loose: Vec<_> = board.texts.iter().map(|t| t.node).collect();
        board.edit("Bare", |e| e.delete(&loose))?;
        println!("{path}");
        let found = signs(&board, &Roles::of(&board));
        let [same, others] = compare(&real, &found, path.split('/').next_back().unwrap_or(""));
        println!("  same {same} other {others}");
        if let Some(folder) = &folder {
            let mut done = None;
            let start = std::time::Instant::now();
            let roles = Roles::of(&board);
            board.edit("Signs", |e| {
                done = Some(print(e, &roles, &found)?);
                Ok(())
            })?;
            let (words, done) = (found.iter().map(|s| s.pins.len() + usize::from(s.title.is_some())).sum::<usize>(), done.unwrap_or_default());
            println!("  {} of {words} words printed in {:.1?}, {} without plus and minus, {} parts cover them", done.texts.len(), start.elapsed(), done.no_room.len(), done.covered.len());
            std::fs::write(std::path::Path::new(folder).join(path.split('/').next_back().unwrap_or("board")), board.doc.write(ecad_sexpr::Style::Normal))?;
        }
        for s in found {
            let Some(f) = board.footprints.iter().find(|f| f.node == s.part) else { continue };
            let net = |n| f.pads.iter().find(|p| p.node == n).map_or("", |p| board.nets[p.net.0 as usize].as_str());
            let pins: Vec<String> = s.pins.iter().map(|(n, word)| format!("{word} ({})", net(*n))).collect();
            let name = f.lib_id.split(':').next_back().unwrap_or("");
            println!("  {} \"{}\" {name}: {} | {}", f.reference(), f.value(), s.title.as_deref().unwrap_or("-"), pins.join(", "));
        }
    }
    Ok(())
}
