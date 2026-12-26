//! The sheets of JSCJ (Jiangsu Changjing) about transistors, diodes and regulators. Each is about
//! one package: its name stands in the heading of the first page, `SOT-23 Plastic-Encapsulate
//! MOSFET`, and again over a page with a drawing and a table of letters. The letters mean mostly
//! what they mean at SG Micro.

use crate::outline::{self, Outline};
use crate::page::Page;
use crate::sgmicro::{self, Named, Sizes};
use crate::table;
use ecad_package::{Form, Size};
use std::collections::BTreeMap;

pub fn is_mine(page: &Page) -> bool {
    page.words.iter().any(|w| w.text.contains("jscj-elec.com"))
}

/// The package in the heading of the first page, as it is written there.
pub fn package(first: &Page) -> Option<String> {
    let lines = outline::lines(first);
    let name = lines.iter().take(8).find_map(|(_, t)| {
        let at = t.find("Plastic")?;
        t[..at].split_whitespace().next_back()
    })?;
    let name = name.replace('\u{fffd}', "").replace(['x', 'X'], "×").replace("--", "-");
    Some(name.trim_matches('-').to_owned())
}

/// The bodies of small packages, across and along the row. A heading can name the wrong one.
const SMALL: [(&str, [f64; 2]); 13] = [
    ("SOT-23", [1.3, 2.9]),
    ("SOT-23-3L", [1.6, 2.9]),
    ("SOT-23-5L", [1.6, 2.9]),
    ("SOT-23-6L", [1.6, 2.9]),
    ("SOT-323", [1.25, 2.1]),
    ("SOT-353", [1.25, 2.1]),
    ("SOT-363", [1.25, 2.1]),
    ("SOT-523", [0.8, 1.6]),
    ("SOT-553", [1.2, 1.6]),
    ("SOT-563", [1.2, 1.6]),
    ("SOT-723", [0.8, 1.2]),
    ("SOT-89-3L", [2.45, 4.5]),
    ("SOT-223", [3.5, 6.5]),
];

/// Families by the first letters of the names here, how many pins they have if the name doesn't
/// say so, and the sizes of the body that a name like `DFN1006` tells.
fn named(name: &str) -> Option<Named> {
    let plain = |family, form, pins| Some(Named { family, form, pins, body: None });
    let two = Form::TwoSides;
    let usual = match name {
        "SOT-23" | "SOT-23-3L" => plain("SOT-23", two, 3),
        "SOT-323" => plain("SOT-323", two, 3),
        "SOT-523" => plain("SOT-523", two, 3),
        "SOT-723" => plain("SOT-723", two, 3),
        "SOT-353" => plain("SOT-353", two, 5),
        "SOT-363" => plain("SOT-363", two, 6),
        "SOT-553" => plain("SOT-553", two, 5),
        "SOT-563" => plain("SOT-563", two, 6),
        "SOT-143" => plain("SOT-143", two, 4),
        "SOT-223" => plain("SOT-223", Form::Tab, 3),
        _ => None,
    };
    if usual.is_some() {
        return usual;
    }
    // `-6L`, `-8L-B`
    let count = name.split('-').skip(1).find_map(|p| p.strip_suffix('L')?.parse().ok());
    let starts = |all: &[&str]| all.iter().any(|s| name.starts_with(s));
    let of_body = |text: &str| -> Option<[f64; 2]> {
        let text = text.split('-').next()?;
        if let Some((a, b)) = text.split_once('×') {
            return Some([a.parse().ok()?, b.parse().ok()?]);
        }
        let n: u32 = text.parse().ok().filter(|_| text.len() == 4)?;
        Some([f64::from(n / 100) / 10.0, f64::from(n % 100) / 10.0])
    };
    if let Some(rest) = name.strip_prefix("PDFNWB") {
        let body = of_body(rest);
        return Some(Named { family: "PDFN", form: Form::Joined, pins: count?, body });
    }
    if let Some(rest) = name.strip_prefix("DFNWB").or_else(|| name.strip_prefix("DFN")) {
        let body = of_body(rest);
        return Some(Named { family: "DFN", form: Form::NoLeadTwo, pins: count?, body });
    }
    // `SOP8`, `SOP-8`
    for family in ["TSSOP", "MSOP", "SOP"] {
        if let Some(rest) = name.strip_prefix(family) {
            let pins = rest.trim_matches(['-', 'L']).parse().ok()?;
            return plain(family, two, pins);
        }
    }
    match name {
        _ if starts(&["SOT-23-", "SOT-25", "SOT-26"]) => plain("SOT-23", two, count?),
        _ if starts(&["SOT-89-"]) => plain("SOT-89", Form::Tab, count?),
        // The lead in the middle is cut short and has the net of the tab.
        _ if starts(&["TO-252-2L"]) => plain("TO-252", Form::Tab, 3),
        _ if starts(&["TO-263-2L"]) => plain("TO-263", Form::Tab, 3),
        _ => None,
    }
}

/// The package on this page of a sheet about `name`.
pub fn read(page: &Page, number: usize, name: &str) -> Option<Outline> {
    let own = named(name)?;
    let mut tables = table::ruled(page, number);
    tables.extend(table::loose(page, number));
    let mut l = tables.iter().find_map(outline::letters)?;
    // Here `E` goes over the leads. Everywhere it is the larger one.
    if own.family == "SOT-223"
        && let (Some(e), Some(e1)) = (l.get("E").copied(), l.get("E1").copied())
        && e.nominal > e1.nominal
    {
        l.insert("E".to_owned(), e1);
        l.insert("E1".to_owned(), e);
    }
    // Some have one lead that is wider than the others: `b`, `b1` or `b1`, `b2`. The pads are for
    // both.
    let small = matches!(own.family, "SOT-523" | "SOT-723");
    if small && let Some(b1) = l.get("b1").copied() {
        let other = l.get("b").or(l.get("b2")).copied()?;
        let (min, max) = (b1.min.min(other.min), b1.max.max(other.max));
        l.insert("b".to_owned(), Size::between(min, max));
    }
    // Flat leads without a length: what stands out of the body.
    if own.family == "SOT-723"
        && let (Some(e), Some(e1)) = (l.get("E"), l.get("E1"))
        && !l.contains_key("L")
    {
        let out = 0.5 * (e.nominal - e1.nominal).abs();
        l.insert("L".to_owned(), Size::exact((out * 1e3).round() / 1e3));
    }
    let (sizes, mut doubts) = match own.family {
        "PDFN" => joined(&own, &l)?,
        "TO-263" => to263(&l)?,
        _ => sgmicro::meaning(&own, &[], &l)?,
    };
    if let (Some(named), Some(read)) = (own.body, sizes.get("body")) {
        // They count by tenths, and the leads are part of it or not.
        let fits = |a: f64, s: &Size| s.min - 0.11 <= a && a <= s.max + 0.31;
        let same = |[a, b]: [f64; 2]| fits(a, &read[0]) && fits(b, &read[1]);
        if !same(named) && !same([named[1], named[0]]) {
            doubts.push(format!("the body is not that in the name {name}"));
        }
    }
    let usual = SMALL.iter().find(|s| s.0 == name);
    if let (Some((_, usual)), Some(read)) = (usual, sizes.get("body"))
        && usual.iter().zip(read).any(|(a, s)| (a - s.nominal).abs() > 0.16)
    {
        doubts.push(format!("the drawing is not that of a {name}"));
    }
    Some(Outline {
        family: own.family.to_owned(),
        code: name.to_owned(),
        title: name.to_owned(),
        pins: own.pins,
        form: own.form,
        letters: l,
        sizes,
        doubts,
        page: number,
    })
}

/// Transistors on a metal plate that is one with a row of contacts.
fn joined(own: &Named, l: &BTreeMap<String, Size>) -> Option<(Sizes, Vec<String>)> {
    let get = |k: &str| l.get(k).copied();
    // The larger of each pair goes over the contacts.
    let larger = |a: &str, b: &str| {
        let (a, b) = (get(a)?, get(b)?);
        Some(if a.nominal > b.nominal { a } else { b })
    };
    let sizes: Sizes = [
        ("body", vec![larger("E", "E1")?, larger("D", "D1")?]),
        ("lead", vec![get("L")?]),
        ("width", vec![get("b")?]),
        ("pitch", vec![Size::exact(get("e")?.nominal)]),
        ("pad", vec![get("E2")?, get("D2")?]),
        ("height", vec![get("A")?]),
        ("joined", vec![Size::exact(f64::from(own.pins / 2 + 1))]),
    ]
    .into_iter()
    .collect();
    let (wide, step) = (get("D2")?.nominal, get("e")?.nominal);
    // Two transistors have two plates.
    let is_odd = wide < step * f64::from(own.pins / 2 - 1);
    Some((sizes, if is_odd { vec!["the metal is narrower than the row".into()] } else { vec![] }))
}

/// `D1` begins at the end of the tab, and `H` goes over everything.
fn to263(l: &BTreeMap<String, Size>) -> Option<(Sizes, Vec<String>)> {
    let get = |k: &str| l.get(k).copied();
    let sizes = [
        ("body", vec![get("D")?, get("E")?]),
        ("span", vec![get("H")?]),
        ("out", vec![get("L1")?]),
        ("tab", vec![get("D1")?, get("E1")?]),
        ("lead", vec![get("L")?]),
        ("width", vec![get("b")?]),
        ("pitch", vec![Size::exact(get("e")?.nominal)]),
        ("height", vec![get("A")?]),
        ("gap", vec![get("A1")?]),
        ("thick", vec![get("c")?]),
        ("without", vec![Size::exact(2.0)]),
    ];
    Some((sizes.into_iter().collect(), Vec::new()))
}
