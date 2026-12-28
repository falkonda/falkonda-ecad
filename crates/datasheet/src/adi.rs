//! Drawings of packages by Analog Devices. Several stand on one page, each above its caption
//! `Figure 9. 8-Lead Mini Small Outline Package [MSOP]` with its code `(RM-8)` below, and the
//! limits of a size stand on top of each other.

use crate::ends::Order;
use crate::labels;
use crate::outline::{Outline, family, lines};
use crate::page::Page;
use ecad_package::Form;
use std::collections::BTreeMap;

pub fn is_mine(pages: &[Page]) -> bool {
    let has = |p: &Page, t: &str| p.words.iter().any(|w| w.text.contains(t));
    pages.iter().any(|p| has(p, "analog.com") || has(p, "Analog"))
}

/// `RM-8`, `CP-16-22`
fn is_code(word: &str) -> bool {
    let mut parts = word.split('-');
    let letters = parts.next().unwrap_or_default();
    let numbers: Vec<&str> = parts.collect();
    (1..4).contains(&letters.len())
        && letters.bytes().all(|b| b.is_ascii_uppercase())
        && (1..3).contains(&numbers.len())
        && numbers.iter().all(|n| (1..4).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The family and the pins in a caption.
fn meant(caption: &str) -> Option<(&'static str, Form, u32)> {
    let (_, rest) = caption.split_once(". ")?;
    let (count, _) = rest.split_once("-Lead")?;
    let (_, name) = rest.split_once('[')?;
    let name = name.split([']', '_']).next()?;
    let pins = count.trim().parse().ok()?;
    let (family, form) = match name {
        "LFCSP" if pins > 11 => ("QFN", Form::NoLeadFour),
        "LFCSP" => ("DFN", Form::NoLeadTwo),
        name => family(name)?,
    };
    Some((family, form, pins))
}

pub fn read(page: &Page, number: usize) -> Vec<Outline> {
    let all = lines(page);
    if !all.iter().any(|l| l.1.trim() == "OUTLINE DIMENSIONS") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut top = 0.0;
    for (i, (y, text)) in all.iter().enumerate() {
        if !text.starts_with("Figure ") {
            continue;
        }
        let below = all[i + 1..].iter().take(4);
        let code = below
            .filter_map(|l| l.1.trim().strip_prefix('(')?.strip_suffix(')'))
            .find(|c| is_code(c));
        let from = std::mem::replace(&mut top, y + 34.0);
        let (Some((family, form, pins)), Some(code)) = (meant(text), code) else { continue };
        let mut own = page.clone();
        own.words.retain(|w| (from..*y - 4.0).contains(&w.middle().y));
        let Some((sizes, doubts)) = labels::read_stacked(&own, family, form, pins) else {
            continue;
        };
        out.push(Outline {
            family: family.to_owned(),
            title: text.clone(),
            code: code.to_owned(),
            pins,
            form,
            letters: BTreeMap::new(),
            sizes,
            doubts,
            page: number,
        });
    }
    out
}

/// The rows of the ordering guide: `AD8221ARZ … 8-Lead SOIC_N R-8`.
pub fn orders(pages: &[Page]) -> Vec<Order> {
    let names = crate::make::named(pages);
    let mut out: Vec<Order> = Vec::new();
    for page in pages.iter().filter(|p| lines(p).iter().any(|l| l.1.trim() == "ORDERING GUIDE")) {
        for first in page.words.iter().filter(|w| w.turns == 0) {
            let name = names.iter().filter(|n| first.text.starts_with(n.as_str()));
            let Some(name) = name.max_by_key(|n| n.len()) else { continue };
            let mut row = page.words.iter().filter(|w| {
                w.turns == 0 && (w.base - first.base).abs() < 2.0 && w.from > first.to
            });
            let Some(code) = row.find(|w| is_code(&w.text)) else { continue };
            if !out.iter().any(|o| o.order == first.text) {
                out.push(Order {
                    order: first.text.clone(),
                    product: name.clone(),
                    code: Some(code.text.clone()),
                    variant: None,
                    is_sold: true,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_and_codes() {
        let of = |t: &str| meant(t).map(|m| (m.0, m.2));
        assert_eq!(of("Figure 9. 8-Lead Mini Small Outline Package [MSOP]"), Some(("MSOP", 8)));
        assert_eq!(of("Figure 2. 8-Lead Standard Package [SOIC_N]"), Some(("SOIC", 8)));
        assert_eq!(of("Figure 3. 16-Lead Lead Frame Package [LFCSP]"), Some(("QFN", 16)));
        assert!(is_code("RM-8") && is_code("CP-16-22"));
        assert!(!is_code("-40") && !is_code("SOIC_N") && !is_code("AD-8221"));
    }
}
