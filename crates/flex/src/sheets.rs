//! What a board is made of, sheet by sheet, and what of it is left where the board is flexible.

use ecad_board::{Board, Layer};
use ecad_geom::{Nm, parse_mm};

/// A sheet of copper, insulation or mask.
#[derive(Clone, PartialEq, Debug)]
pub struct Sheet {
    /// `None` for what lies between copper layers.
    pub layer: Option<Layer>,
    /// As the board calls it. Empty if it says nothing.
    pub material: String,
    pub thickness: Nm,
}

impl Sheet {
    /// Whether it can be bent. Only what a board says itself counts.
    pub fn is_film(&self) -> bool {
        let name = self.material.to_lowercase();
        ["polyimide", "kapton", "coverlay", "pyralux", "bondply", "liquid crystal"].iter().any(|m| name.contains(m))
    }
}

/// The sheets from the front to the back, with the masks.
pub(crate) fn sheets(board: &Board) -> Vec<Sheet> {
    let doc = &board.doc;
    let list = doc.find(doc.root(), "setup").and_then(|n| doc.find(n, "stackup"));
    let mut out: Vec<Sheet> = Vec::new();
    for n in list.into_iter().flat_map(|l| doc.find_all(l, "layer")) {
        let Some(name) = doc.arg(n, 0) else { continue };
        let layer = Layer::from_name(&doc.text(name));
        if layer.is_some_and(|l| !l.is_copper() && !matches!(l, Layer::F_MASK | Layer::B_MASK)) {
            continue;
        }
        if layer.is_some() && out.iter().any(|s| s.layer == layer) {
            // Old versions wrote some stacks twice.
            break;
        }
        // One place can hold several sheets on top of each other.
        let thick = doc.find_all(n, "thickness").filter_map(|t| parse_mm(doc.raw(doc.arg(t, 0)?)));
        let names: Vec<_> = doc.find_all(n, "material").filter_map(|m| Some(doc.text(doc.arg(m, 0)?))).collect();
        out.push(Sheet { layer, material: names.join(" + "), thickness: thick.sum() });
    }
    let has = |l: Layer| out.iter().any(|s| s.layer == Some(l));
    if board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).all(has) && !out.is_empty() {
        return out;
    }
    // It says nothing, or what it says is out of date.
    let between = |l: &ecad_shape::Level| Sheet { layer: l.layer, material: String::new(), thickness: l.thickness };
    ecad_shape::Stack::new(board).levels.iter().map(between).collect()
}

/// Whether the insulation of the whole board can be bent.
pub(crate) fn is_all_film(sheets: &[Sheet]) -> bool {
    let mut between = sheets.iter().filter(|s| s.layer.is_none()).peekable();
    between.peek().is_some() && between.all(Sheet::is_film)
}

/// What is left of a board where it is flexible.
#[derive(Clone, PartialEq, Debug)]
pub struct Layup {
    /// With the film that covers it.
    pub thickness: Nm,
    /// That film, with its glue, on the front and on the back.
    pub covers: [Nm; 2],
    /// Its own front and back, in millimetres above the middle of the rigid board.
    pub top: f64,
    pub bottom: f64,
    /// What lies between its copper layers can be bent. Without that a factory can't make it.
    pub is_film: bool,
}

/// Film of 12.5 µm on 15 µm of glue covers copper of up to 18 µm, and 25 µm on 25 µm thicker copper:
/// jlcpcb.com/capabilities/flex-pcb-capabilities, December 2026.
pub(crate) fn cover(copper: Nm) -> Nm {
    if copper <= 18_000 { 27_500 } else { 50_000 }
}

impl Layup {
    /// What there is between the first and the last of the layers that go on, which are in order.
    pub(crate) fn new(sheets: &[Sheet], thickness: Nm, kept: &[Layer]) -> Option<Layup> {
        let mm = |v: Nm| f64::from(v) * 1e-6;
        let place = |l: &Layer| sheets.iter().position(|s| s.layer == Some(*l));
        let (first, last) = (place(kept.first()?)?, place(kept.last()?)?);
        let counts = |s: &&Sheet| s.layer.is_none_or(Layer::is_copper);
        // As the picture in space has it: the masks count for the thickness, but not for the heights.
        let whole: i64 = sheets.iter().filter(counts).map(|s| i64::from(s.thickness)).sum();
        let above = |i: usize| -> i64 { sheets[..i].iter().filter(counts).map(|s| i64::from(s.thickness)).sum() };
        let height = |depth: i64| (0.5 - depth as f64 / whole.max(1) as f64) * mm(thickness);
        let mask = |l: Layer| sheets.iter().find(|s| s.layer == Some(l) && s.is_film()).map(|s| s.thickness);
        let covers = [(first, Layer::F_CU, Layer::F_MASK), (last, Layer::B_CU, Layer::B_MASK)].map(|(i, end, own)| {
            let of_board = if sheets[i].layer == Some(end) { mask(own) } else { None };
            of_board.unwrap_or(cover(sheets[i].thickness))
        });
        let inside = &sheets[first..=last];
        let solid: Nm = inside.iter().map(|s| s.thickness).sum();
        let mut top = height(above(first));
        let mut bottom = height(above(last + 1));
        // On the outside the film takes the place of the mask, so the heights of the board hold it already.
        if sheets[first].layer != Some(Layer::F_CU) {
            top += mm(covers[0]);
        }
        if sheets[last].layer != Some(Layer::B_CU) {
            bottom -= mm(covers[1]);
        }
        Some(Layup {
            thickness: solid + covers[0] + covers[1],
            covers,
            top,
            bottom,
            is_film: inside.iter().filter(|s| s.layer.is_none()).all(Sheet::is_film),
        })
    }

    /// The height that keeps its length when the board is bent.
    pub fn middle(&self) -> f64 {
        (self.top + self.bottom) / 2.0
    }
}
