//! What a workshop needs to make the cables of a product: which wire goes from where to where, and what to order.

use crate::family::family;
use crate::whole::Whole;
use crate::wires::used;

/// One wire of a cable.
#[derive(Clone, PartialEq, Debug)]
pub struct Strand {
    pub pins: [String; 2],
    /// What the net is called on either board, empty where the pin is open.
    pub nets: [String; 2],
}

#[derive(Clone, PartialEq, Debug)]
pub struct Made {
    /// `W1`, as the cables of a product are counted.
    pub name: String,
    pub link: usize,
    pub length_mm: f64,
    pub wire_mm2: Option<f64>,
    pub strands: Vec<Strand>,
    /// For either end what the plug is, and housing and contact if they are known.
    pub ends: [(String, Option<[String; 2]>); 2],
}

/// All cables of a product in the order of its links.
pub fn cables(whole: &Whole) -> Vec<Made> {
    let links = whole.product.links.iter().enumerate().filter_map(|(i, l)| Some((i, l.cable()?)));
    links
        .enumerate()
        .filter_map(|(n, (i, cable))| {
            let seen = &whole.links[i];
            let parts = seen.ends?.map(|e| whole.part(e));
            let strands: Vec<Strand> = seen
                .wires
                .iter()
                .filter(|w| w.pins.iter().all(Option::is_some))
                .map(|w| (w, whole.nets_of(seen, w)))
                // A wire that is open at both ends is not made.
                .filter(|(_, nets)| nets.iter().any(Option::is_some))
                .map(|(w, nets)| Strand { pins: w.numbers.clone(), nets: nets.map(|n| n.map(|n| whole.title(n)).unwrap_or_default()) })
                .collect();
            let end = |k: usize| {
                let part = parts[k];
                let kind = part.and_then(family);
                let name = kind.map(|f| f.name.to_owned()).or(part.map(|p| p.value.clone())).unwrap_or_default();
                let order = part.and_then(|p| kind?.parts(p.contacts().count()));
                (name, order)
            };
            Some(Made { name: format!("W{}", n + 1), link: i, length_mm: cable.length_mm, wire_mm2: used(whole, i).and_then(|u| u.wire), strands, ends: [end(0), end(1)] })
        })
        .collect()
}

/// A thing to order for the cables.
#[derive(Clone, PartialEq, Debug)]
pub struct Order {
    pub what: String,
    pub number: String,
    pub count: usize,
    pub unit: &'static str,
}

/// The same things together. Wire is in metres, rounded up, with a tenth more for cutting.
pub fn orders(all: &[Made]) -> Vec<Order> {
    let mut out: Vec<Order> = Vec::new();
    let mut add = |what: &str, number: &str, count: usize| match out.iter_mut().find(|o| o.what == what && o.number == number) {
        Some(o) => o.count += count,
        None => out.push(Order { what: what.to_owned(), number: number.to_owned(), count, unit: "pcs" }),
    };
    let mut wire: Vec<(f64, f64)> = Vec::new();
    for c in all {
        for (name, order) in &c.ends {
            match order {
                Some([housing, contact]) => {
                    add(&format!("{name} housing"), housing, 1);
                    add(&format!("{name} contact"), contact, c.strands.len());
                }
                None => add(&format!("plug for {name}"), "", 1),
            }
        }
        if let Some(w) = c.wire_mm2 {
            let length = c.length_mm * c.strands.len() as f64;
            match wire.iter_mut().find(|o| o.0 == w) {
                Some(o) => o.1 += length,
                None => wire.push((w, length)),
            }
        }
    }
    for (w, mm) in wire {
        out.push(Order { what: format!("wire {}", crate::family::wire_name(w)), number: String::new(), count: (mm * 1.1 / 1000.0).ceil() as usize, unit: "m" });
    }
    out
}

fn cell(text: &str) -> String {
    let is_plain = !text.contains(['"', ',', '\n', ';']);
    if is_plain { text.to_owned() } else { format!("\"{}\"", text.replace('"', "\"\"")) }
}

pub(crate) fn row(cells: &[String]) -> String {
    let mut out = cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",");
    out.push('\n');
    out
}

/// One line for each wire.
pub fn wires_csv(whole: &Whole, all: &[Made]) -> String {
    let mut out = "Cable,From,Pin,Net,To,Pin,Net,Wire mm2,Length mm\n".to_owned();
    for c in all {
        let ends = &whole.product.links[c.link].ends;
        for s in &c.strands {
            let wire = c.wire_mm2.map(|w| w.to_string()).unwrap_or_default();
            out += &row(&[
                c.name.clone(),
                ends[0].to_string(),
                s.pins[0].clone(),
                s.nets[0].clone(),
                ends[1].to_string(),
                s.pins[1].clone(),
                s.nets[1].clone(),
                wire,
                c.length_mm.to_string(),
            ]);
        }
    }
    out
}

pub fn orders_csv(all: &[Made]) -> String {
    let mut out = "What,Number,Count,Unit\n".to_owned();
    for o in orders(all) {
        out += &row(&[o.what, o.number, o.count.to_string(), o.unit.to_owned()]);
    }
    out
}
