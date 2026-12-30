//! What makers build flexible boards of. The sources are in `docs/notes/rigid-flex.md`.

use crate::flex::copper;
use crate::sheets::{cover, sheets};
use ecad_board::{Board, Layer, LayerSet, stack_word};
use ecad_geom::{MM, Nm, format_mm};

/// A film with copper on both sides, from which a board is made that is flexible all over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Film {
    pub copper: Nm,
    pub film: Nm,
}

/// Those of JLCPCB with two layers, from thin to thick. The first bends best.
pub const FILMS: [Film; 3] =
    [Film { copper: 12_000, film: 25_000 }, Film { copper: 18_000, film: 25_000 }, Film { copper: 35_000, film: 25_000 }];

/// Copper and film where a rigid board has flexible areas.
const INSIDE: Film = Film { copper: 18_000, film: 50_000 };
/// Glue that sticks two films with copper together.
const GLUE: Nm = 50_000;
/// Prepreg that does not flow out onto the flexible part, two sheets of it.
const NO_FLOW: Nm = 100_000;
/// The thinnest core that is worth asking for.
const LEAST_CORE: Nm = 100_000;
/// The usual thickness of a stiffener under parts.
pub const STIFF: Nm = 400_000;

impl Film {
    /// The whole board with so many copper layers and the films that cover it.
    pub fn thickness(&self, layers: usize) -> Nm {
        let layers = layers.max(1) as Nm;
        let between = (0..layers - 1).map(|i| self.between(i as usize).1).sum::<Nm>();
        layers * self.copper + between + 2 * cover(self.copper)
    }

    /// Every second sheet is a film with copper on both sides, and the others are glue.
    fn between(&self, i: usize) -> (&'static str, Nm) {
        if i.is_multiple_of(2) { (FILM, self.film) } else { (BOND, GLUE) }
    }

    /// The one that comes nearest to a thickness.
    pub fn nearest(layers: usize, thickness: Nm) -> Film {
        let off = |f: &Film| (f.thickness(layers) - thickness).abs();
        FILMS.into_iter().min_by_key(off).unwrap_or(FILMS[1])
    }
}

/// The words for the list of a board: material, permittivity and loss.
const FILM: &str = "(material \"Polyimide\") (epsilon_r 3.4) (loss_tangent 0.002)";
const BOND: &str = "(material \"Polyimide bondply\") (epsilon_r 3.4) (loss_tangent 0.02)";
const COVERLAY: &str = "(material \"Polyimide coverlay\") (epsilon_r 3.4) (loss_tangent 0.02)";
const PREPREG: &str = "(material \"No-flow prepreg\") (epsilon_r 4) (loss_tangent 0.02)";
const CORE: &str = "(material \"FR-4 core\") (epsilon_r 4.6) (loss_tangent 0.02)";
const MASK: &str = "(material \"Epoxy\") (epsilon_r 3.8) (loss_tangent 0.02)";
const MASK_HEIGHT: Nm = 20_000;

/// One place between two copper layers: its sheets, and whether it is hard before the board is pressed.
type Gap = (Vec<(&'static str, Nm)>, bool);

/// The list for a board: the copper of its layers, what lies between, and what covers both sides.
fn list(board: &Board, copper: &[(Layer, Nm)], gaps: &[Gap], mask: (&str, Nm, Option<&str>)) -> (String, Nm) {
    let doc = &board.doc;
    let mut out = String::from("(stackup");
    let outside = |out: &mut String, l: Layer, kind: &str, rest: &str, usual: Option<&str>| {
        if board.layers.iter().any(|b| b.layer == l) {
            let color = stack_word(doc, Some(l), "color").or(usual.map(str::to_owned));
            let color = color.map_or(String::new(), |c| format!(" (color \"{c}\")"));
            *out += &format!(" (layer \"{}\" (type \"{kind}\"){color}{rest})", l.name());
        }
    };
    let cover = format!(" (thickness {}) {}", format_mm(mask.1), mask.0);
    outside(&mut out, Layer::F_SILK, "Top Silk Screen", "", None);
    outside(&mut out, Layer::F_PASTE, "Top Solder Paste", "", None);
    outside(&mut out, Layer::F_MASK, "Top Solder Mask", &cover, mask.2);
    let mut thickness = 2 * mask.1;
    for (i, &(layer, high)) in copper.iter().enumerate() {
        if let Some((sheets, is_core)) = i.checked_sub(1).and_then(|i| gaps.get(i)) {
            let sheet = |s: &(&str, Nm)| format!("(thickness {}) {}", format_mm(s.1), s.0);
            let all: Vec<String> = sheets.iter().map(sheet).collect();
            let kind = if *is_core { "core" } else { "prepreg" };
            out += &format!(" (layer \"dielectric {i}\" (type \"{kind}\") {})", all.join(" addsublayer "));
            thickness += sheets.iter().map(|s| s.1).sum::<Nm>();
        }
        out += &format!(" (layer \"{}\" (type \"copper\") (thickness {}))", layer.name(), format_mm(high));
        thickness += high;
    }
    outside(&mut out, Layer::B_MASK, "Bottom Solder Mask", &cover, mask.2);
    outside(&mut out, Layer::B_PASTE, "Bottom Solder Paste", "", None);
    outside(&mut out, Layer::B_SILK, "Bottom Silk Screen", "", None);
    let word = |name: &str, usual: &str| stack_word(doc, None, name).unwrap_or_else(|| usual.to_owned());
    out += &format!(" (copper_finish \"{}\") (dielectric_constraints {}))", word("copper_finish", "None"), word("dielectric_constraints", "no"));
    (out, thickness)
}

/// The list for a board that is flexible all over, and how thick it is.
pub(crate) fn all_film(board: &Board, film: Film) -> (String, Nm) {
    let layers = copper(board);
    let gaps: Vec<Gap> = (1..layers.len()).map(|i| (vec![film.between(i - 1)], (i - 1).is_multiple_of(2))).collect();
    let copper: Vec<(Layer, Nm)> = layers.into_iter().map(|l| (l, film.copper)).collect();
    // The film is yellow where nobody asks for another colour.
    list(board, &copper, &gaps, (COVERLAY, cover(film.copper), Some("Yellow")))
}

/// What the layers that end where a board becomes flexible lie on: glue next to the flexible sheet, then cores and
/// glue in turn. `count` places on this side, counted from the flexible sheet, share `room`.
fn rigid_side(count: usize, room: Nm) -> Option<Vec<Gap>> {
    if count == 0 {
        return Some(Vec::new());
    }
    // A single core takes its copper only on the outside. More cores have it on both sides.
    let is_core = |i: usize| i % 2 == 1;
    let cores = (0..count).filter(|i| is_core(*i)).count().max(usize::from(count == 1)) as Nm;
    let glue = (0..count).filter(|i| !is_core(*i)).count() as Nm * NO_FLOW;
    let core = (room - glue) / cores;
    if core < LEAST_CORE {
        return None;
    }
    if count == 1 {
        return Some(vec![(vec![(PREPREG, NO_FLOW), (CORE, core)], false)]);
    }
    Some((0..count).map(|i| if is_core(i) { (vec![(CORE, core)], true) } else { (vec![(PREPREG, NO_FLOW)], false) }).collect())
}

/// Where the layers that go on are among all, if they are next to each other.
fn span(all: &[Layer], kept: LayerSet) -> Option<(usize, usize)> {
    let first = all.iter().position(|l| kept.contains(*l))?;
    let last = all.iter().rposition(|l| kept.contains(*l))?;
    all[first..=last].iter().all(|l| kept.contains(*l)).then_some((first, last))
}

/// The list for a rigid board in which these layers go on through flexible areas. The board stays as thick as it is.
pub(crate) fn part_film(board: &Board, kept: LayerSet) -> Result<(String, Nm), String> {
    let all = copper(board);
    let (first, last) = span(&all, kept).ok_or("The layers that go on have to be next to each other")?;
    let known = sheets(board);
    let high = |i: usize, l: Layer| {
        if (first..=last).contains(&i) {
            return INSIDE.copper;
        }
        known.iter().find(|s| s.layer == Some(l)).map(|s| s.thickness).filter(|t| *t > 0).unwrap_or(35_000)
    };
    let copper: Vec<(Layer, Nm)> = all.iter().enumerate().map(|(i, &l)| (l, high(i, l))).collect();
    let film: Vec<Gap> = (first..last).map(|i| (vec![INSIDE.between(i - first)], (i - first).is_multiple_of(2))).collect();
    let solid = copper.iter().map(|c| c.1).sum::<Nm>() + film.iter().flat_map(|g| &g.0).map(|s| s.1).sum::<Nm>();
    let room = board.thickness - 2 * MASK_HEIGHT - solid;
    let (above, below) = (first, all.len() - 1 - last);
    let share = |count: usize| if above + below == 0 { 0 } else { (i64::from(room) * count as i64 / (above + below) as i64) as Nm };
    let too_thin = || {
        let least = f64::from(thinnest(all.len(), last + 1 - first)) / f64::from(MM);
        format!("The rigid part has to be thicker: about {least:.1} mm or more for {} layers", all.len())
    };
    let mut front = rigid_side(above, share(above)).ok_or_else(too_thin)?;
    let back = rigid_side(below, share(below)).ok_or_else(too_thin)?;
    // They are counted from the flexible sheet, and the list goes from the front to the back.
    front.reverse();
    front.iter_mut().for_each(|g| g.0.reverse());
    let gaps: Vec<Gap> = front.into_iter().chain(film).chain(back).collect();
    let (text, _) = list(board, &copper, &gaps, (MASK, MASK_HEIGHT, None));
    Ok((text, board.thickness))
}

/// How thick the rigid part of a board with so many layers has to be at least, if so many of them are flexible.
pub fn thinnest(layers: usize, flexible: usize) -> Nm {
    let (layers, flexible) = (layers as Nm, flexible as Nm);
    let outside = layers - flexible;
    let film = flexible * INSIDE.copper + (flexible - 1).max(0) * INSIDE.film;
    let least = film + outside * 35_000 + 2 * MASK_HEIGHT + outside * (NO_FLOW + LEAST_CORE);
    // As it is ordered.
    (least + MM / 10 - 1) / (MM / 10) * (MM / 10)
}
