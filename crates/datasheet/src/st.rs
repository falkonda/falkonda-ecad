//! Drawings of packages by STMicroelectronics. The sizes stand in tables with a caption, such as
//! `Table 62. LQFP48 - Mechanical data`, which go on at the top of the next page.

use crate::outline::{self, Outline};
use crate::page::Page;
use crate::table;
use ecad_package::{Form, Size};
use std::collections::BTreeMap;

pub fn is_mine(pages: &[Page]) -> bool {
    let all = pages.iter().flat_map(|p| &p.words);
    all.filter(|w| w.text.contains("www.st.com") || w.text == "STMicroelectronics").count() > 1
}

/// `62` and the rest of `Table 62. LQFP48 - Mechanical data (continued)`.
fn caption(line: &str) -> Option<(u32, String)> {
    let (number, rest) = line.trim().strip_prefix("Table ")?.split_once('.')?;
    let rest = rest.replace("(continued)", "").replace('\u{2013}', "-");
    Some((number.parse().ok()?, rest.trim().to_owned()))
}

/// `SO-8`, and the names that only this maker has.
fn family(title: &str) -> Option<(&'static str, Form)> {
    let t = title.to_uppercase();
    if t.contains("QFPN") {
        return Some(("QFN", Form::NoLeadFour));
    }
    let is_so = t.split(|c: char| c.is_whitespace() || "(),".contains(c)).any(|w| {
        w.strip_prefix("SO").is_some_and(|n| {
            let n = n.trim_start_matches('-').trim_end_matches('N');
            !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
        })
    });
    if is_so { Some(("SOIC", Form::TwoSides)) } else { outline::family(title) }
}

/// How many pins a title tells: `LQFP48`, `SO-8`, `VFQFPN - 36 pin`.
fn count(title: &str) -> Option<u32> {
    let t = title.replace(['(', ')', ',', '/'], " ");
    let words: Vec<&str> = t.split_whitespace().collect();
    let beside = words.windows(2).find_map(|w| {
        let is_pin = ["pin", "pins", "ball", "balls", "leads", "lead"].contains(&w[1]);
        w[0].trim_start_matches('-').parse().ok().filter(|_| is_pin)
    });
    beside.or_else(|| {
        words.iter().find_map(|w| {
            let w = w.trim_end_matches(['N', 'L']);
            let digits = w.trim_start_matches(|c: char| !c.is_ascii_digit());
            let is_name = digits.len() < w.len() && w.starts_with(|c: char| c.is_alphabetic());
            digits.parse().ok().filter(|n| is_name && *n > 2)
        })
    })
}

/// All packages with a table of sizes.
pub fn read(pages: &[Page]) -> Vec<Outline> {
    // By the number of the table: its title, its first page and its sizes.
    let mut all: BTreeMap<u32, (String, usize, BTreeMap<String, Size>)> = BTreeMap::new();
    for (i, page) in pages.iter().enumerate() {
        let lines = outline::lines(page);
        let captions: Vec<(f64, u32, String)> = lines
            .iter()
            .filter(|(_, t)| !t.contains(". ."))
            .filter_map(|(y, t)| caption(t).map(|(n, rest)| (*y, n, rest)))
            .collect();
        if captions.is_empty() {
            continue;
        }
        for t in table::ruled(page, i + 1) {
            let above = captions.iter().filter(|c| c.0 < t.area.y0 + 4.0);
            let Some((_, n, title)) = above.max_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
            let is_known = all.contains_key(n);
            if !is_known && family(title).is_none() {
                continue;
            }
            let Some(sizes) = outline::some_letters(&t) else { continue };
            let entry =
                all.entry(*n).or_insert_with(|| (title.clone(), i + 1, BTreeMap::default()));
            for (name, size) in sizes {
                entry.2.entry(name).or_insert(size);
            }
        }
    }
    let mut out = Vec::new();
    for (title, page, letters) in all.into_values() {
        let Some((family, form)) = family(&title) else { continue };
        let listed = letters.get("N").map(|n| n.nominal as u32);
        let Some(pins) = count(&title).or(listed) else { continue };
        let Some((sizes, mut doubts)) = outline::meaning(family, form, pins, &letters) else {
            continue;
        };
        if listed.is_some_and(|n| n != pins) {
            doubts.push(format!("the title says {pins} pins and the table {}", listed.unwrap_or(0)));
        }
        // `7 x 7 mm` in the title says the body once more.
        out.push(Outline {
            family: family.to_owned(),
            title,
            code: String::new(),
            pins,
            form,
            letters,
            sizes,
            doubts,
            page,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_name_the_package() {
        let (n, title) = caption("Table 62. LQFP48 \u{2013} Mechanical data (continued)").unwrap();
        assert_eq!((n, title.as_str()), (62, "LQFP48 - Mechanical data"));
        let of = |t: &str| (family(t).map(|f| f.0), count(t));
        assert_eq!(of("LQFP48 - Mechanical data"), (Some("LQFP"), Some(48)));
        assert_eq!(of("UFQFPN48 - Mechanical data"), (Some("QFN"), Some(48)));
        assert_eq!(of("VFQFPN - 36 pin, 6x6 mm, 0.5 mm pitch"), (Some("QFN"), Some(36)));
        assert_eq!(of("QFN-24 EP (4x4) package mechanical data"), (Some("QFN"), Some(24)));
        assert_eq!(of("Power SO-8 (exposed pad) mechanical data"), (Some("SOIC"), Some(8)));
        assert_eq!(of("DIP-8 mechanical data"), (Some("DIP"), Some(8)));
    }
}
