use ecad_arrange::plugged::{self, ALONE, Apart};
use ecad_arrange::tall::{limit, limits};
use ecad_arrange::{FIELD, Wish, broken};
use ecad_board::Board;
use ecad_schematic::Design;
use std::path::Path;
use std::process::ExitCode;

/// What takes a wish back.
const FREE: &str = "free";

/// `ecad fix FILE [PART WHERE...]`: where a person wants a part, on a schematic or a board. Or how far a row of
/// pins is from the other one that holds the same module.
pub fn run(path: &str, options: &[&str]) -> crate::Outcome {
    let path = Path::new(path);
    let is_board = path.extension().is_some_and(|e| e == "kicad_pcb");
    let [part, place @ ..] = options else {
        return if is_board { of_board(path) } else { of_schematic(path) };
    };
    let place = place.join(" ");
    let as_row = place.parse::<Apart>().ok().filter(|a| a.from.is_some());
    let (name, text) = match place.as_str() {
        "" => return Err(format!("say where {part} has to be, or `{FREE}`: left, right, top, bottom, middle, at X Y, front, back, turned ANGLE. Or for a row of pins that holds a module: 25.4 from U1A, or `{ALONE}` if it holds none").into()),
        FREE => (FIELD, String::new()),
        ALONE => (plugged::FIELD, ALONE.to_owned()),
        text => match as_row {
            Some(row) => (plugged::FIELD, row.to_string()),
            None => (FIELD, text.parse::<Wish>()?.to_string()),
        },
    };
    // Only a row of pins has the second one.
    let mut all = vec![(name, text.as_str())];
    all.extend((place == FREE).then_some((plugged::FIELD, "")));
    let label = "Say where a part has to be";
    if is_board {
        let mut board = Board::open(path)?;
        let f = board.footprint(part).ok_or(format!("there is no {part} on this board"))?;
        if let Some(from) = place.parse::<Apart>().ok().and_then(|a| a.from).filter(|_| name == plugged::FIELD) {
            board.footprint(&from).filter(|o| o.node != f.node).ok_or(format!("there is no other part {from} on this board"))?;
        }
        let is_locked = f.locked;
        say_on_board(&mut board, part, label, &all)?;
        crate::files::save(&board, path)?;
        if is_locked {
            eprintln!("{part} is locked on this board, so it stays where it is until it is unlocked");
        }
    } else {
        say_in_schematic(path, part, label, &all)?;
    }
    println!("{part}: {}", if text.is_empty() { "wherever it fits best" } else { &text });
    Ok(ExitCode::SUCCESS)
}

/// Writes fields of a part on a board. Empty ones are only emptied if they are there.
pub(crate) fn say_on_board(board: &mut Board, part: &str, label: &str, all: &[(&str, &str)]) -> Result<(), Box<dyn std::error::Error>> {
    let f = board.footprint(part).ok_or(format!("there is no {part} on this board"))?;
    let node = f.node;
    let new: Vec<_> = all.iter().filter(|(name, text)| !text.is_empty() || f.field(name).is_some()).collect();
    board.edit(label, |e| new.iter().try_for_each(|(name, text)| e.set_field(node, name, text)))?;
    Ok(())
}

/// The same in a schematic, which it saves.
pub(crate) fn say_in_schematic(path: &Path, part: &str, label: &str, fields: &[(&str, &str)]) -> Result<(), Box<dyn std::error::Error>> {
    let mut design = Design::load(path)?;
    let old = crate::around::texts(&design);
    let mut found = design.parts.iter().filter(|p| p.reference.eq_ignore_ascii_case(part)).peekable();
    found.peek().ok_or(format!("there is no {part} in this schematic"))?;
    let mut all: Vec<_> = found.map(|p| (design.sheets[p.sheet].page, design.page(p.sheet).symbols[p.symbol].node)).collect();
    all.sort_unstable();
    all.dedup();
    let is_same = |p: &&ecad_schematic::Part| all.contains(&(design.sheets[p.sheet].page, design.page(p.sheet).symbols[p.symbol].node));
    let mut others: Vec<String> = design.parts.iter().filter(is_same).map(|p| p.reference.clone()).collect();
    others.retain(|r| !r.eq_ignore_ascii_case(part));
    for (page, node) in all {
        let has = |name: &str| design.pages[page].1.symbols.iter().any(|s| s.node == node && s.field(name).is_some());
        let new: Vec<_> = fields.iter().filter(|(name, text)| !text.is_empty() || has(name)).collect();
        design.edit(page, label, |e| new.iter().try_for_each(|(name, text)| e.set_field(node, name, text)))?;
    }
    crate::around::save(&design, &old)?;
    if !others.is_empty() {
        eprintln!("The page of {part} is used several times, so this holds for {} too", others.join(", "));
    }
    Ok(())
}

fn of_schematic(path: &Path) -> crate::Outcome {
    let design = Design::load(path)?;
    let mut all: Vec<(&str, String, String)> = Vec::new();
    for p in &design.parts {
        let symbol = &design.page(p.sheet).symbols[p.symbol];
        let texts = [FIELD, plugged::FIELD].into_iter().filter_map(|n| Some((n, symbol.field(n).filter(|t| !t.is_empty())?)));
        all.extend(texts.map(|(n, t)| (n, p.reference.clone(), t.to_owned())));
    }
    all.dedup();
    if all.is_empty() {
        println!("Nobody said where a part has to be, so all go where they fit best");
    }
    let mut is_good = true;
    for (name, part, text) in all {
        let read = match name {
            FIELD => text.parse::<Wish>().map(|w| w.to_string()),
            _ if text == ALONE => Ok(text.clone()),
            _ => text.parse::<Apart>().map(|a| a.to_string()),
        };
        is_good &= read.is_ok();
        println!("{part}: {}", read.unwrap_or_else(|e| format!("\"{text}\" cannot be read: {e}")));
    }
    Ok(if is_good { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn of_board(path: &Path) -> crate::Outcome {
    let board = Board::open(path)?;
    for f in &board.footprints {
        for text in [FIELD, plugged::FIELD].into_iter().filter_map(|n| f.field(n)).filter(|t| !t.is_empty()) {
            println!("{}: {text}", f.reference());
        }
    }
    tell(&board)
}

fn tell(board: &Board) -> crate::Outcome {
    let broken = broken(board);
    broken.iter().for_each(|b| println!("error: {}", b.text));
    Ok(if broken.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// So many of the tallest parts are listed.
const TALLEST: usize = 10;

/// `ecad heights FILE [front MM] [back MM]`: how tall parts may be, and how tall they are.
pub fn heights(path: &str, options: &[&str]) -> crate::Outcome {
    let path = Path::new(path);
    let mut options = options.iter();
    while let Some(o) = options.next() {
        let side = ["front", "back"].iter().position(|s| s == o).ok_or(format!("{o} is neither front nor back"))?;
        let value = *options.next().ok_or(format!("after {o} comes a height in millimetres, or `{FREE}`"))?;
        let mm = match value {
            FREE => None,
            v => Some(v.trim_end_matches("mm").parse::<f64>().ok().filter(|v| (0.0..1000.0).contains(v)).ok_or(format!("{v} is no height"))?),
        };
        limit(path, side, mm)?;
    }
    let file = path.with_extension("kicad_pcb");
    let board = if file.exists() { Board::open(&file)? } else { Board::open_as(&file, ecad_board::BLANK)? };
    let limits = limits(&board);
    if limits.is_empty() {
        println!("Parts may be as tall as they are");
    }
    for l in &limits {
        println!("{} mm on the {}{}", l.mm, ["front", "back"][l.side], if l.area.is_some() { ", in an area" } else { "" });
    }
    if board.footprints.is_empty() {
        println!("There is no board yet, so it is made for these heights");
        return Ok(ExitCode::SUCCESS);
    }
    let mut all: Vec<_> = board.footprints.iter().zip(ecad_space::heights(&board)).filter(|(_, h)| h.mm > 0.0).collect();
    all.sort_by(|a, b| b.1.mm.total_cmp(&a.1.mm));
    for (f, h) in all.iter().take(TALLEST) {
        let side = if f.side == ecad_board::Layer::B_CU { "back" } else { "front" };
        println!("  {:6} {:5.1} mm on the {side}{}", f.reference(), h.mm, if h.is_guess { ", a guess" } else { "" });
    }
    if all.len() > TALLEST {
        println!("  and {} lower ones", all.len() - TALLEST);
    }
    tell(&board)
}
