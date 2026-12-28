//! Sheets of Linear Technology, now Analog Devices. The pins are told as `IN (Pins 7, 8/Pin 5):`,
//! one place for each package, and each package has a page with `Reference LTC DWG`.

use crate::ends::Order;
use crate::labels;
use crate::outline::{self, Outline, family};
use crate::page::Page;
use crate::pinout::phrases;
use crate::pins::{PinList, RawPin};
use ecad_package::{Form, Size};
use std::collections::BTreeMap;

/// `1-3` and `7, 8` of `Pins 1-3` and `Pins 7, 8`, `None` for `NA`.
fn numbers(text: &str) -> Option<Vec<String>> {
    let text = text.trim();
    let text = text.strip_prefix("Pins").or(text.strip_prefix("Pin")).unwrap_or(text);
    let mut out = Vec::new();
    for piece in text.replace('\u{2013}', "-").replace(" to ", "-").split(',') {
        let piece = piece.trim().trim_start_matches("Pin").trim();
        match piece.split_once('-') {
            Some((a, b)) => {
                let (a, b): (u32, u32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
                if a >= b || b - a > 100 {
                    return None;
                }
                out.extend((a..=b).map(|n| n.to_string()));
            }
            None => out.push(piece.parse::<u32>().ok()?.to_string()),
        }
    }
    Some(out)
}

/// `GND (Pin 14, Exposed Pad Pin 39): Ground.` as its name, the numbers for each package and the
/// text. `EP` is the metal area.
fn told(text: &str) -> Option<(String, Vec<Vec<String>>, String)> {
    let (name, rest) = text.split_once(" (")?;
    let (inner, about) = rest.split_once("):")?;
    if !inner.contains("Pin") || name.len() > 24 || inner.contains('(') {
        return None;
    }
    let is_metal = name.eq_ignore_ascii_case("exposed pad");
    let versions = inner.split('/').map(|v| {
        let low = v.to_lowercase();
        let (own, metal) = match low.find("exposed pad") {
            Some(at) => (v[..at].trim_end_matches([' ', ',']), true),
            None => (v, false),
        };
        if is_metal {
            return if numbers(v).is_some() { vec!["EP".to_owned()] } else { Vec::new() };
        }
        let mut all = numbers(own).unwrap_or_default();
        if metal {
            all.push("EP".to_owned());
        }
        all
    });
    Some((name.trim().to_owned(), versions.collect(), about.trim().to_owned()))
}

/// The pins of each package, from the descriptions.
pub fn lists(pages: &[Page]) -> Vec<PinList> {
    let mut all = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let found = phrases(page, &[]);
        let found = found.iter().filter(|p| p.turns == 0).filter_map(|p| told(&p.text));
        let first = all.len();
        all.extend(found.map(|f| (i + 1, f)));
        // Short lines are pulled apart to fill the column.
        for line in outline::lines(page).iter().filter_map(|l| told(&l.1)) {
            if !all[first..].iter().any(|(_, f)| f.1 == line.1) {
                all.push((i + 1, line));
            }
        }
    }
    let versions = all.iter().map(|(_, f)| f.1.len()).max().unwrap_or(0);
    // `Pin 5` alone counts for all packages.
    all.retain(|(_, f)| f.1.len() == versions || f.1.len() == 1);
    let mut out: Vec<PinList> = Vec::new();
    for v in 0..versions {
        let mut list = PinList::default();
        for (page, (name, numbers, about)) in &all {
            let own = numbers.get(v).unwrap_or(&numbers[0]);
            for number in own {
                match list.pins.iter_mut().find(|p| p.number == *number) {
                    Some(p) if p.name != *name => p.others.push(name.clone()),
                    Some(_) => {}
                    None => list.pins.push(RawPin {
                        number: number.clone(),
                        name: metal_name(name, about),
                        others: Vec::new(),
                        kind: String::new(),
                        about: about.clone(),
                    }),
                }
            }
            if !list.pages.contains(page) {
                list.pages.push(*page);
            }
        }
        list.pins.sort_by_key(|p| p.number.parse::<u32>().unwrap_or(u32::MAX));
        // One line can be written in another way.
        let last = list.pins.iter().filter_map(|p| p.number.parse::<usize>().ok()).max();
        let is_most = last.is_some_and(|n| list.pins.len() * 10 >= n * 9);
        if list.pins.len() > 2 && is_most && !out.iter().any(|o| o.pins == list.pins) {
            out.push(list);
        }
    }
    out
}

/// `Exposed Pad (Pin 9): OUT on MS8E and DFN packages` is `OUT`.
fn metal_name(name: &str, about: &str) -> String {
    if !name.eq_ignore_ascii_case("exposed pad") {
        return name.to_owned();
    }
    let first = about.split([' ', '.', ',']).next().unwrap_or_default();
    let is_name = first.len() > 1 && first.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    match first {
        _ if is_name => first.to_owned(),
        "Ground" => "GND".to_owned(),
        _ => "EP".to_owned(),
    }
}

/// `MS8E` of the line `MS8E Package` above a drawing.
fn letters(line: &str) -> Option<&str> {
    let word = line.trim().strip_suffix(" Package").or(line.trim().strip_suffix(" PACKAGE"))?;
    let is_code = word.len() < 6 && word.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    (is_code && !word.is_empty()).then_some(word)
}

/// `3mm × 5mm` in a title.
fn body(title: &str) -> Option<[f64; 2]> {
    let (_, rest) = title.split_once('(')?;
    let rest = rest.split(')').next()?.replace("mm", "").replace(['×', 'X'], "x");
    let (a, b) = rest.split_once('x')?;
    Some([a.trim().parse().ok()?, b.trim().parse().ok()?])
}

pub fn is_outline(page: &Page) -> bool {
    page.words.windows(2).any(|w| w[0].text == "LTC" && w[1].text == "DWG")
}

/// The package on this page.
pub fn read(page: &Page, number: usize) -> Option<Outline> {
    let lines = outline::lines(page);
    let at = lines.iter().position(|l| l.1.contains("LTC DWG"))?;
    let title = lines[..at].iter().rev().take(3).find(|l| l.1.contains("-Lead"))?;
    let code = lines[..at].iter().rev().take(4).find_map(|l| letters(&l.1));
    let (family, form) = family(&title.1)?;
    let pins: u32 = title.1.trim().split('-').next()?.trim().parse().ok()?;
    let (mut sizes, mut doubts) = match form {
        Form::NoLeadTwo | Form::NoLeadFour => {
            labels::no_lead_by_land(page, pins, form == Form::NoLeadFour, body(&title.1)?)?
        }
        Form::TwoSides => labels::read_beside_land(page, family, pins)?,
        _ => return None,
    };
    let has_metal = title.1.to_uppercase().contains("EXPOSED");
    if form == Form::TwoSides && has_metal {
        let [wide, long] = [sizes["body"][0], sizes["body"][1]];
        let steps = f64::from(pins / 2 - 1) * sizes["pitch"][0].nominal;
        match labels::metal(page, wide.nominal, long.nominal, steps) {
            Some(pad) => drop(sizes.insert("pad", pad.to_vec())),
            None => doubts.push("the size of the metal area below was not found".to_owned()),
        }
    }
    Some(Outline {
        family: family.to_owned(),
        title: title.1.clone(),
        code: code.unwrap_or_default().to_owned(),
        pins,
        form,
        letters: BTreeMap::new(),
        sizes,
        doubts,
        page: number,
    })
}

/// `LT3080EDD#PBF` is the LT3080 in the package `DD`, for the warmth `E`.
pub fn orders(pages: &[Page]) -> Vec<Order> {
    let mut codes: Vec<String> = Vec::new();
    for page in pages.iter().filter(|p| is_outline(p)) {
        for l in outline::lines(page).iter().take(12) {
            codes.extend(letters(&l.1).map(str::to_owned));
        }
    }
    codes.sort_by_key(|c| std::cmp::Reverse(c.len()));
    codes.dedup();
    let names = crate::make::named(pages);
    let mut out: Vec<Order> = Vec::new();
    for w in pages.iter().flat_map(|p| &p.words) {
        let Some((order, _)) = w.text.split_once('#').filter(|(_, r)| r.ends_with("PBF")) else {
            continue;
        };
        let name = names.iter().filter(|n| order.starts_with(n.as_str())).max_by_key(|n| n.len());
        let Some(name) = name else { continue };
        let rest = &order[name.len()..];
        let is_fit = |c: &&String| {
            rest.strip_suffix(c.as_str())
                .is_some_and(|g| g.len() < 3 && g.bytes().all(|b| b.is_ascii_uppercase()))
        };
        let code = codes.iter().find(is_fit).cloned();
        if !out.iter().any(|o| o.order == w.text) {
            out.push(Order {
                order: w.text.clone(),
                product: name.clone(),
                code,
                variant: None,
                is_sold: true,
            });
        }
    }
    out
}

/// A size that has to be there twice: in the drawing of the part and in that of the pads.
pub(crate) fn is_twice(a: Size, b: Size) -> bool {
    (a.nominal - b.nominal).abs() < 0.0051
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_tells_the_pins_of_each_package() {
        let (name, all, about) = told("XIN (Pins 7, 8/Pin 5/NA): The input.").unwrap();
        assert_eq!((name.as_str(), about.as_str()), ("XIN", "The input."));
        assert_eq!(all, [vec!["7", "8"], vec!["5"], vec![]]);
        let (_, all, _) = told("GND (Pin 14, Exposed Pad Pin 39): Ground.").unwrap();
        assert_eq!(all, [["14", "EP"]]);
        assert_eq!(told("Exposed Pad (Pin 9/NA): XOUT here.").unwrap().1, [vec!["EP"], vec![]]);
        assert!(told("as described above (see Figure 3): then").is_none());
        assert_eq!(metal_name("Exposed Pad", "XOUT on all packages"), "XOUT");
        assert_eq!(body("38-Lead Plastic QFN (5mm × 7mm)"), Some([5.0, 7.0]));
        assert_eq!(letters("MS8E Package"), Some("MS8E"));
    }
}
