//! What goes into a plug.

use ecad_library::Libraries;
use ecad_product::family::{Half, family, half, pitch};
use ecad_product::{By, Cable, Part, is_contact};

/// The plug for the new board.
#[derive(Clone, PartialEq, Debug)]
pub struct Mate {
    /// `Library:Name`, or empty if none is known.
    pub footprint: String,
    pub symbol: String,
    pub by: By,
    pub doubt: Option<String>,
}

/// So many rows, and pins in each. By where the pads are, or else by the name.
fn rows(part: &Part) -> [usize; 2] {
    let count = part.contacts().count();
    let name = part.footprint.to_uppercase();
    if let Some(stands) = &part.stands {
        let pads: Vec<[f64; 2]> = stands.pads.iter().filter(|p| is_contact(&p.number)).map(|p| p.at).collect();
        let lines = |axis: usize| {
            let mut at: Vec<f64> = pads.iter().map(|p| p[axis]).collect();
            at.sort_by(f64::total_cmp);
            at.dedup_by(|a, b| (*a - *b).abs() < 0.3);
            at.len()
        };
        let least = lines(0).min(lines(1));
        // The pads of a single row for the surface lie to its left and right by turns.
        if least == 1 || name.contains("_1X") {
            return [1, count];
        }
        if least == 2 && count.is_multiple_of(2) {
            return [2, count / 2];
        }
    }
    if name.contains("_2X") && count.is_multiple_of(2) { [2, count / 2] } else { [1, count] }
}

fn symbol(part: &Part, libraries: &Libraries) -> Result<String, String> {
    let is_there = |id: &String| libraries.symbol(id).is_ok();
    let [rows, long] = rows(part);
    let count = part.contacts().count();
    let is_plain = part.contacts().all(|(_, p)| p.number.parse::<usize>().is_ok_and(|n| (1..=count).contains(&n)));
    if is_plain {
        let has_shield = part.pins.iter().any(|p| p.number == "MP");
        let more = if has_shield { "_MountingPin" } else { "" };
        let id = match rows {
            2 => format!("Connector_Generic{more}:Conn_02x{long:02}_Odd_Even{more}"),
            _ => format!("Connector_Generic{more}:Conn_01x{count:02}{more}"),
        };
        if is_there(&id) {
            return Ok(id);
        }
    }
    if !part.symbol.is_empty() && is_there(&part.symbol) {
        return Ok(part.symbol.clone());
    }
    Err(format!("no symbol of the library has the {count} pins of {}. Draw its counterpart by hand", part.reference))
}

/// Header and socket, or the two halves of a small plug, by the names of their footprints.
fn other_half(part: &Part, libraries: &Libraries) -> Option<String> {
    let is_there = |id: &String| libraries.footprint(id).is_ok();
    let id = &part.footprint;
    let swaps = [("PinHeader", "PinSocket"), ("PinSocket", "PinHeader"), ("DP-", "DS-"), ("DS-", "DP-")];
    let known = swaps.iter().filter(|(a, _)| id.contains(a)).map(|(a, b)| id.replace(a, b)).find(is_there);
    if known.is_some() {
        return known;
    }
    if family(part)?.name != "pin header" {
        return None;
    }
    // Of another maker, or lying down: the usual one with as many pins.
    let step = pitch(part).or_else(|| by_pads(part)).unwrap_or(2.54);
    let kind = if half(part) == Half::Holes { "PinHeader" } else { "PinSocket" };
    let [rows, long] = rows(part);
    let id = format!("Connector_{kind}_{step:.2}mm:{kind}_{rows}x{long:02}_P{step:.2}mm_Vertical");
    is_there(&id).then_some(id)
}

/// Between two pads that are next to each other.
fn by_pads(part: &Part) -> Option<f64> {
    let pads = &part.stands.as_ref()?.pads;
    let away = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let all = pads.iter().enumerate().flat_map(|(i, a)| pads[..i].iter().map(move |b| away(a.at, b.at)));
    let least = all.filter(|d| *d > 0.3).reduce(f64::min)?;
    [1.0, 1.27, 2.0, 2.54].into_iter().find(|p| (p - least).abs() < 0.06)
}

/// The plug that goes into this one, and how: in it, or over a cable.
pub fn mate(part: &Part, libraries: &Libraries) -> Result<Mate, String> {
    if part.contacts().count() == 0 {
        return Err(format!("{} has no pins", part.reference));
    }
    let symbol = symbol(part, libraries)?;
    let own = &part.footprint;
    let is_known = libraries.footprint(own).is_ok();
    let of_own = |why: Option<String>| {
        let missing = (!is_known).then(|| format!("The footprint of {} is in no library. Choose one for its counterpart", part.reference));
        Mate { footprint: if is_known { own.clone() } else { String::new() }, symbol: symbol.clone(), by: By::Cable(Cable::default()), doubt: missing.or(why) }
    };
    Ok(match family(part) {
        Some(f) if f.stacks => match other_half(part, libraries) {
            Some(footprint) => Mate { footprint, symbol, by: By::Plugged, doubt: None },
            None => Mate {
                footprint: String::new(),
                symbol,
                by: By::Plugged,
                doubt: Some(format!("The library has no counterpart of {}. Choose its footprint in the schematic", part.reference)),
            },
        },
        // The same plug at both ends, with a cable between them.
        Some(_) => of_own(None),
        None => of_own(Some(format!("Nothing tells what kind of plug {} is, so the new board got the same one and a cable", part.reference))),
    })
}
