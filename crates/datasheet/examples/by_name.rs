//! Measures how many parts come right without a hand: `by_name [all] MAKER_PART.pdf...`. The part
//! that the name of the file ends with is looked up in KiCad's library, and its pins and pads are
//! compared with what was read. `silent` is the worst: wrong, and nothing was told.

use ecad_datasheet::make::{Ready, is_for, parts};
use ecad_datasheet::pinout::plain;
use ecad_library::pack::{Pack, Packed, PackedLibrary, of_kicad};
use ecad_package::Density;

type Pins = Vec<(String, String)>;

fn pins_of(text: &str) -> Pins {
    let word = |t: &str, key: &str| -> Option<String> {
        let at = t.find(key)? + key.len();
        Some(t[at..].split('"').next()?.to_owned())
    };
    let all = text.split("(pin ").skip(1);
    all.filter_map(|p| Some((word(p, "(number \"")?, word(p, "(name \"")?))).collect()
}

/// Number, place and size of each pad on copper.
fn pads_of(text: &str) -> Vec<(String, [f64; 4])> {
    let numbers = |t: &str, key: &str| -> Option<Vec<f64>> {
        let at = t.find(key)? + key.len();
        let inside = t[at..].split(')').next()?;
        Some(inside.split_whitespace().filter_map(|n| n.parse().ok()).collect())
    };
    let one = |p: &str| {
        let number = p.split('"').nth(1)?.to_owned();
        let layers = p.split("(layers").nth(1)?.split(')').next()?;
        let (at, size) = (numbers(p, "(at ")?, numbers(p, "(size ")?);
        let is_turned = at.get(2).is_some_and(|a| (a.abs() - 90.0).abs() < 1.0);
        let (w, h) = if is_turned { (size[1], size[0]) } else { (size[0], size[1]) };
        (layers.contains("Cu") && !number.is_empty()).then_some((number, [at[0], at[1], w, h]))
    };
    text.split("(pad ").skip(1).filter_map(one).collect()
}

/// How far the contacts are from KiCad's, or what does not fit.
fn pads(ours: &str, theirs: &str) -> Result<f64, String> {
    let (ours, theirs) = (pads_of(ours), pads_of(theirs));
    let mut most: f64 = 0.0;
    for (n, a) in &ours {
        let all = theirs.iter().filter(|t| t.0 == *n);
        let off = |b: &[f64; 4]| (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
        let Some(best) = all.map(|t| off(&t.1)).min_by(f64::total_cmp) else {
            return Err(format!("no pad {n} in KiCad's"));
        };
        // The metal area has the odd number.
        most = most.max(best);
    }
    match theirs.iter().find(|t| !ours.iter().any(|o| o.0 == t.0)) {
        Some(t) => Err(format!("pad {} is missing", t.0)),
        None => Ok(most),
    }
}

fn is_same(ours: &[String], theirs: &str) -> bool {
    let a = plain(theirs);
    ours.iter().any(|o| {
        // KiCad gives amplifiers only the sign.
        if matches!(theirs, "+" | "-") && (o.starts_with(theirs) || o.ends_with(theirs)) {
            return true;
        }
        let o = plain(o);
        // `VSS_1` is the first of several.
        let usual = |n: &str| match n.trim_end_matches(|c: char| c == '_' || c.is_ascii_digit()) {
            "VSS" | "GND" | "AGND" | "DGND" | "GNDA" => "GND".to_owned(),
            "VDD" | "VCC" | "V+" => "VCC".to_owned(),
            "S" => "SOURCE".to_owned(),
            "D" => "DRAIN".to_owned(),
            _ => n.to_owned(),
        };
        let (o, a) = (usual(&o), usual(&a));
        o == a || o.is_empty() || o.len() > 1 && a.contains(&o) || a.len() > 1 && o.contains(&a)
    })
}

/// The pins that differ, out of how many.
fn wrong(r: &Ready, theirs: &Pins) -> Option<(usize, Vec<String>)> {
    let ours: Vec<_> = r.pins.iter().filter(|p| p.number.parse::<u32>().is_ok()).collect();
    let is_ball = ours.is_empty();
    let ours: Vec<_> = if is_ball { r.pins.iter().collect() } else { ours };
    let mut bad = Vec::new();
    let mut seen = 0;
    for p in &ours {
        // The metal area below is a pin with a number there.
        let Some((_, name)) = theirs.iter().find(|t| t.0 == p.number) else { continue };
        seen += 1;
        let mut names = vec![p.name.clone()];
        names.extend(p.alternates.iter().cloned());
        if !plain(name).is_empty() && !is_same(&names, name) {
            bad.push(format!("{} {} is {name}", p.number, p.name));
        }
    }
    let counted = theirs.iter().filter(|t| t.0.parse::<u32>().is_ok() || is_ball).count();
    (seen * 10 >= ours.len() * 7 && counted <= ours.len() + 2).then_some((ours.len(), bad))
}

fn text(pack: &Pack, library: &PackedLibrary, p: &Packed) -> String {
    let base = p.info.based_on.as_ref().and_then(|b| library.find(b)).unwrap_or(p);
    pack.text(base).unwrap_or_default()
}

fn main() {
    let mut files: Vec<String> = std::env::args().skip(1).collect();
    let all = files.first().is_some_and(|f| f == "all");
    if all {
        files.remove(0);
    }
    let pack = of_kicad();
    let (mut whole, mut silent, mut with, mut some) = (0, 0, 0, 0);
    for f in &files {
        let stem = f.rsplit('/').next().unwrap_or(f).trim_end_matches(".pdf");
        let name = stem.split_once('_').map_or(stem, |s| s.1);
        let Some(pages) = std::fs::read(f).ok().and_then(|d| ecad_datasheet::read(d).ok()) else {
            println!("{stem}: can't be read");
            continue;
        };
        let mut read = parts(&pages, Density::default());
        let own = read.iter().any(|r| is_for(&r.name, name));
        read.retain(|r| !own || is_for(&r.name, name));
        let theirs: Vec<_> = pack
            .symbols
            .iter()
            .flat_map(|l| l.parts.iter().map(move |p| (l, p)))
            .filter(|(_, p)| is_for(&p.name, name) || is_for(name, &p.name))
            .collect();
        let feet = |id: &str| {
            let (library, foot) = id.split_once(':')?;
            let l = pack.footprints.iter().find(|l| l.name == library)?;
            pack.text(l.find(foot)?).ok()
        };
        // KiCad may have the part in some of its packages only.
        let form = |t: &str| ecad_datasheet::outline::family(t).map(|f| f.1);
        let mut lines = Vec::new();
        let (mut is_whole, mut is_silent) = (false, false);
        for r in &read {
            let mut best: Option<(usize, String, String)> = None;
            for (l, p) in &theirs {
                let t = text(pack, l, p);
                let Some((n, bad)) = wrong(r, &pins_of(&t)) else { continue };
                let mut points = bad.len() * 10;
                let own = p.info.footprint.as_str();
                let ours = r.footprint.as_ref().map_or(r.package.as_str(), |f| f.name.as_str());
                if form(ours).is_some() && form(own).is_some() && form(ours) != form(own) {
                    continue;
                }
                let foot = match (&r.footprint, feet(own)) {
                    (Some(a), Some(b)) => match pads(&a.text, &b) {
                        Ok(d) if d < 0.35 => format!("pads right ({d:.2})"),
                        Ok(d) => {
                            points += 5;
                            format!("PADS OFF BY {d:.2}")
                        }
                        Err(e) => {
                            points += 6;
                            format!("PADS: {e}")
                        }
                    },
                    (None, _) => "no footprint".to_owned(),
                    _ => "no footprint of KiCad".to_owned(),
                };
                if best.as_ref().is_none_or(|b| points < b.0) {
                    let more = bad.iter().take(4).cloned().collect::<Vec<_>>().join("; ");
                    let line = format!("{} of {n} pins wrong {more} | {foot} {own} [{}]", bad.len(), p.name);
                    best = Some((points, line, String::new()));
                }
            }
            let open = r.open.len();
            let is_done = r.footprint.is_some() && open == 0;
            is_whole |= is_done && best.as_ref().is_none_or(|b| b.0 < 10);
            is_silent |= is_done && best.as_ref().is_some_and(|b| b.0 >= 5);
            let foot = r.footprint.as_ref().map_or("-", |f| &f.name);
            let line = best.map_or("not in KiCad".to_owned(), |b| b.1);
            lines.push(format!("  {} {} {foot} pages {:?}: {line}", r.name, r.package, r.pages));
            lines.extend(r.open.iter().take(5).map(|o| format!("      {o}")));
        }
        whole += usize::from(is_whole);
        silent += usize::from(is_silent);
        with += usize::from(read.iter().any(|r| r.footprint.is_some()));
        some += usize::from(!read.is_empty());
        let mark = if is_silent { "SILENT" } else if is_whole { "whole" } else { "-" };
        println!("{stem}: {mark}, {} parts, KiCad has {}", read.len(), theirs.len());
        if all {
            lines.iter().for_each(|l| println!("{l}"));
        }
    }
    println!("{} sheets: {some} with pins, {with} with a footprint, {whole} with a part that has nothing open, {silent} wrong without a word", files.len());
}
