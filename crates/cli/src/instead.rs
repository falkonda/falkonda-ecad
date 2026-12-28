//! Parts that can stand in for another one.

use crate::Outcome;
use ecad_instead::{Note, Shelf, StandIn, put};
use ecad_library::Libraries;
use ecad_shops::need;
use std::path::Path;
use std::process::ExitCode;

/// How many are listed.
const SHOWN: usize = 12;

pub fn instead(words: &[&str]) -> Outcome {
    let (mut named, mut package, mut take, mut all) = (Vec::new(), None, None, false);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        let mut next = || words.next().copied().ok_or(format!("{word} needs a value"));
        match word {
            "--package" => package = Some(next()?),
            "--take" => take = Some(next()?),
            "--all" => all = true,
            w if w.starts_with("--") => return Err(format!("unknown option {w}").into()),
            w => named.push(w),
        }
    }
    let is_page = |f: &str| Path::new(f).extension().is_some_and(|e| e == "kicad_sch");
    let (file, part) = match *named {
        [file, part] if is_page(file) => (Some(file), part),
        [part] if !is_page(part) => (None, part),
        _ => return Err("say: ecad parts instead 2N7002, or: ecad parts instead SCHEMATIC U3".into()),
    };
    let folder = file.and_then(|f| Path::new(f).parent()).filter(|p| !p.as_os_str().is_empty());
    let shelf = Shelf::new(Libraries::for_project(folder.unwrap_or(Path::new("."))));
    let design = file.map(|f| crate::variants::design(f, None)).transpose()?;
    let original = match &design {
        Some(design) => shelf.original_of(design, part),
        None => shelf.original(part),
    };
    let mut original = original.map_err(|e| format!("{part}: {e}"))?;
    if let Some(package) = package {
        original = original.in_package(package);
    }
    let found = shelf.find(&original).map_err(|e| match e {
        ecad_instead::Unknown::NoPackage => {
            format!("{part} comes in several packages: name its footprint with --package")
        }
        e => format!("{part}: {e}"),
    })?;
    let (Some(wanted), Some(mut design)) = (take, design) else {
        if take.is_some() {
            return Err("--take changes a schematic: name it, too".into());
        }
        let count = if all { found.len() } else { SHOWN };
        found.iter().take(count).for_each(show);
        if found.is_empty() {
            println!("no library has another part with these pins, this package and this function");
            return Ok(ExitCode::FAILURE);
        }
        if found.len() > count {
            println!("and {} more: --all", found.len() - count);
        }
        println!();
        println!("Compare in the data sheets: {}.", original.to_compare());
        return Ok(ExitCode::SUCCESS);
    };
    let plain = ecad_shops::plain;
    let new = found.iter().find(|s| s.id == wanted || plain(&s.name) == plain(wanted));
    let new = new.ok_or(format!("{wanted} is not among the {} that fit", found.len()))?;
    let source = shelf.symbol(&new.id)?;
    let before = crate::around::texts(&design);
    for place in need::places(&design, &[part.to_owned()]) {
        design.edit(place.page, "Take another part", |e| put(e, place.symbol, new, &source.doc, &place.of_buying))?;
    }
    crate::around::save(&design, &before)?;
    show(new);
    println!("{part} is {} now. Compare in the data sheets: {}.", new.name, original.to_compare());
    Ok(ExitCode::SUCCESS)
}

fn show(s: &StandIn) {
    println!("{}\t{}", s.name, s.description);
    for note in &s.notes {
        match note {
            Note::Less(t) => println!("    worse: {t}"),
            Note::Other(t) => println!("    other: {t}"),
        }
    }
}
