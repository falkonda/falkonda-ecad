//! Drawings of packages by STMicroelectronics. The sizes stand in tables with a caption, such as
//! `Table 62. LQFP48 - Mechanical data`, which go on at the top of the next page.

use crate::ends::Order;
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
    if t.contains("POWERSO20") || t.contains("POWERSO-20") {
        return Some(("HSOP", Form::TwoSides));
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

fn code(family: &str, pins: u32) -> String {
    format!("{family}{pins}")
}

/// The tables with `Order code` and `Package` side by side.
pub fn orders(pages: &[Page]) -> Vec<Order> {
    let mut out: Vec<Order> = Vec::new();
    // `VIPer22A` of `VIPer22A-E`, which only says that it has no lead in it.
    let names = crate::make::named(pages);
    let mut stems: Vec<&str> = names.iter().map(|n| n.strip_suffix("-E").unwrap_or(n)).collect();
    stems.sort_by_key(|s| s.len());
    for (i, page) in pages.iter().enumerate() {
        for t in table::ruled(page, i + 1) {
            let text = |r: usize, c: usize| table::text_of(&t.rows[r][c]);
            let find = |all: &[&str]| {
                (0..t.columns.len() - 1).find(|&c| {
                    let head = text(0, c).to_uppercase();
                    all.iter().any(|w| head.trim_end_matches('S') == *w)
                })
            };
            let orders = find(&["ORDER CODE", "PART NUMBER", "ORDERING CODE", "ORDERABLE PART NUMBER"]);
            let Some((order, package)) = orders.zip(find(&["PACKAGE"])) else { continue };
            for r in 1..t.rows.len() {
                let (order, package) = (text(r, order), text(r, package));
                let upper = order.to_uppercase();
                let stem = stems.iter().find(|s| upper.starts_with(&s.to_uppercase()));
                let known = family(&package).zip(count(&package));
                let (Some(stem), Some(((family, _), pins))) = (stem, known) else { continue };
                if order.contains(' ') || out.iter().any(|o| o.order == order) {
                    continue;
                }
                out.push(Order {
                    order,
                    product: (*stem).to_owned(),
                    code: Some(code(family, pins)),
                    variant: None,
                    is_sold: true,
                });
            }
        }
    }
    out
}

/// All packages with a table of sizes.
pub fn read(pages: &[Page]) -> Vec<Outline> {
    // By the number of the table: its title, its first page and its sizes.
    let mut all: BTreeMap<u32, (String, usize, BTreeMap<String, Size>)> = BTreeMap::new();
    for (i, page) in pages.iter().enumerate() {
        let lines = outline::lines(page);
        // `Table 11.` can stand far from the rest of its line.
        let rest_of = |y: f64, t: &str| -> String {
            let mut same = lines.iter().filter(|l| (l.0 - y).abs() < 2.0 && l.1 != t);
            let rest = same.next().filter(|_| t.trim_end().ends_with('.') && t.len() < 11);
            rest.map_or(t.to_owned(), |l| format!("{t} {}", l.1))
        };
        let captions: Vec<(f64, u32, String)> = lines
            .iter()
            .filter(|(_, t)| !t.contains(". ."))
            .filter_map(|(y, t)| caption(&rest_of(*y, t)).map(|(n, rest)| (*y, n, rest)))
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
        let mut letters = letters;
        // `0.45 0.50 0.55` says how exact a lead stands. The next one is still 0.5 away.
        if let Some(e) = letters.get_mut("e") {
            let is_usual = [0.35, 0.4, 0.5, 0.65, 0.8, 1.0, 1.27, 2.54]
                .iter()
                .any(|u| (e.nominal - u).abs() < 0.001);
            let is_even = (e.max + e.min - 2.0 * e.nominal).abs() < 0.021;
            if is_usual && is_even {
                *e = Size::exact(e.nominal);
            }
        }
        // The metal area of a PowerSO is `D1` long and `E3` across.
        if title.to_uppercase().replace(' ', "").contains("POWERSO")
            && let (Some(long), Some(wide)) =
                (letters.get("D1"), letters.get("E3").or(letters.get("E2")))
        {
            let (long, wide) = (*long, *wide);
            // `H` is where the metal of the frame ends here, not the leads.
            letters.remove("H");
            letters.insert("D2".to_owned(), long);
            letters.insert("E2".to_owned(), wide);
        }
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
            code: code(family, pins),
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
