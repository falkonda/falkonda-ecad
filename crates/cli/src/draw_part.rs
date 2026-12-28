//! Changes the symbol of a part by hand: `ecad parts edit`.

use crate::Outcome;
use ecad_draft::{PinChange, SymbolDraft, Wrong};
use ecad_geom::{format_mm, parse_mm, pt};
use ecad_library::Libraries;
use ecad_package::Side;
use ecad_parts::{Found, Same, Store};
use ecad_sexpr::Style;
use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

fn side(word: &str) -> Result<Side, Box<dyn Error>> {
    Ok(match word {
        "left" => Side::Left,
        "right" => Side::Right,
        "top" => Side::Top,
        "bottom" => Side::Bottom,
        _ => return Err(format!("a side is left, right, top or bottom, not {word}").into()),
    })
}

fn side_name(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
        Side::Top => "top",
        Side::Bottom => "bottom",
    }
}

enum Todo {
    Pin(String, PinChange),
    Add(PinChange),
    Remove(String),
    Swap(String, String),
    Text(String, String),
    Rename(String),
    Arrange,
}

pub fn edit(words: &[&str]) -> Outcome {
    let (mut name, mut project, mut folder, mut tries) = (None, ".", None, false);
    let mut todo: Vec<Todo> = Vec::new();
    let mut words = words.iter().copied();
    while let Some(word) = words.next() {
        let mut next = || words.next().ok_or(format!("{word} needs a value"));
        match word {
            "--pin" => todo.push(Todo::Pin(next()?.to_owned(), PinChange::default())),
            "--add-pin" => todo.push(Todo::Add(PinChange::default())),
            "--remove-pin" => todo.push(Todo::Remove(next()?.to_owned())),
            "--swap" => todo.push(Todo::Swap(next()?.to_owned(), next()?.to_owned())),
            "--field" => todo.push(Todo::Text(next()?.to_owned(), next()?.to_owned())),
            "--rename" => todo.push(Todo::Rename(next()?.to_owned())),
            "--arrange" => todo.push(Todo::Arrange),
            "--project" => project = next()?,
            "--from" => folder = Some(next()?),
            "--try" => tries = true,
            "--number" | "--name" | "--kind" | "--look" | "--side" | "--at" | "--length" | "--hidden" => {
                let Some(Todo::Pin(_, change) | Todo::Add(change)) = todo.last_mut() else {
                    return Err(format!("say which pin first: --pin 3 {word} …").into());
                };
                let mm = |text: &str| parse_mm(text).ok_or(format!("{text} is no length in millimetres"));
                match word {
                    "--number" => change.number = Some(next()?.to_owned()),
                    "--name" => change.name = Some(next()?.to_owned()),
                    "--kind" => change.kind = Some(next()?.to_owned()),
                    "--look" => change.look = Some(next()?.to_owned()),
                    "--side" => change.side = Some(side(next()?)?),
                    "--at" => change.at = Some(pt(mm(next()?)?, mm(next()?)?)),
                    "--length" => change.length = Some(mm(next()?)?),
                    _ => change.is_hidden = Some(next()? == "yes"),
                }
            }
            w if w.starts_with("--") => return Err(format!("unknown option {w}").into()),
            w if name.is_none() => name = Some(w),
            w => return Err(format!("one part at a time, not also {w}").into()),
        }
    }
    let store = match folder {
        Some(f) => Store::at(std::path::absolute(f)?),
        None => Store::of_user().ok_or("no folder for own parts is known: use --from FOLDER")?,
    };
    let name = name.ok_or("say: ecad parts edit NAME, or LIBRARY:NAME")?;
    let own = name.strip_prefix(&format!("{}:", store.name())).unwrap_or(name);
    // An own part is changed in its place. One of another library is copied first.
    let is_own = store.symbol_file(own).is_file();
    let text = if is_own {
        std::fs::read_to_string(store.symbol_file(own))?
    } else {
        let libraries = Libraries::for_project(Path::new(project));
        libraries.symbol(name)?.doc.write(Style::Normal)
    };
    let mut draft = SymbolDraft::read(&text, None)?;
    let node = |s: &SymbolDraft, n: &str| s.numbered(n).map(|p| p.node).ok_or(Wrong(format!("there is no pin {n}")));
    let is_new = todo.iter().any(|t| matches!(t, Todo::Rename(_)));
    for one in &todo {
        match one {
            Todo::Pin(n, change) => draft.change(&[node(&draft, n)?], change)?,
            Todo::Add(change) => drop(draft.add_pin(1, change)?),
            Todo::Remove(n) => draft.remove(&[node(&draft, n)?])?,
            Todo::Swap(a, b) => draft.swap(node(&draft, a)?, node(&draft, b)?)?,
            Todo::Text(name, value) => draft.set_text(name, value)?,
            Todo::Rename(name) => draft.rename(name)?,
            Todo::Arrange => draft.arrange()?,
        }
    }
    println!("{}  {}", draft.name(), draft.text("Description"));
    for p in draft.pins() {
        let (x, y) = (format_mm(p.at.x), format_mm(p.at.y));
        let unit = if draft.units() > 1 { format!("\tunit {}", p.unit) } else { String::new() };
        println!("{}\t{}\t{}\t{}\t{x} {y}{unit}", p.number, p.name, p.kind, side_name(p.side));
    }
    let mistakes = draft.mistakes();
    for m in &mistakes {
        println!("{}: {}", if m.is_bad { "wrong" } else { "look at" }, m.text);
    }
    if !todo.is_empty() && !tries {
        let mut found = Found::default();
        found.add("changed.kicad_sym", draft.draft.write().as_bytes());
        // Nothing of the same name is written over, except for the part that was meant.
        let same = if is_own && !is_new { Same::Replace } else { Same::KeepBoth };
        for added in store.add(&found, same)? {
            println!("saved as {}", added.name);
        }
    }
    Ok(if mistakes.iter().any(|m| m.is_bad) { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
