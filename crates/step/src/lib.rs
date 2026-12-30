//! A board with its parts as a STEP file, which every mechanical program reads.
//!
//! The board is an exact solid: flat faces, and true cylinders where its edge or a hole is round.
//! Models of parts that are STEP files themselves are taken over surface by surface. All others are
//! made of flat faces. Each kind of part is there once and stands in as many places as it is used.

mod bend;
mod file;
mod plate;
mod shell;

use crate::file::{File, Id, Product};
use ecad_board::Board;
use ecad_solid::{Exact, Solid};
use ecad_space::{Folded, Look, Part, Place, Shelf, Source, Space};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};

/// What goes into the file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Options {
    pub parts: bool,
    /// Also the holes of vias. They are many and small, and nothing mechanical goes through them.
    pub vias: bool,
    /// Also parts that are marked as not fitted.
    pub left_out: bool,
    /// How far a board that bends is folded: 0 for flat, 1 for as its bends say.
    pub fold: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options { parts: true, vias: false, left_out: false, fold: 1.0 }
    }
}

/// The file, and what one should know about it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Written {
    pub text: String,
    /// Parts that are in it.
    pub parts: usize,
    /// How many of those have the exact surfaces of their model.
    pub exact: usize,
    /// Parts for which there is no model, and no body could be made.
    pub missing: Vec<String>,
    /// Parts with a body whose height is an estimate.
    pub guessed: Vec<String>,
    /// False if the edge of the board is not closed, and a box stands in for it.
    pub has_outline: bool,
    /// Whether zero is the origin that the board sets for the factory, and not its middle.
    pub from_origin: bool,
    /// How many bends are folded.
    pub bends: usize,
}

impl Written {
    /// For people, a line each.
    pub fn says(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.has_outline {
            out.push("The board's edge is not closed, so a box stands in for it".to_owned());
        }
        for (names, what) in [(&self.missing, "Without a body"), (&self.guessed, "Height is an estimate")] {
            if !names.is_empty() {
                out.push(format!("{what}: {}", some(names)));
            }
        }
        if self.bends > 0 {
            let s = if self.bends == 1 { "bend" } else { "bends" };
            out.push(format!("Folded at {} {s}. The largest rigid part lies flat, and zero is measured on it", self.bends));
        }
        out.push(match self.from_origin {
            true => "Zero is the board's drill origin, half way through the board".to_owned(),
            false => "Zero is the middle of the board, half way through it".to_owned(),
        });
        out
    }
}

/// The first few names, and how many more there are.
fn some(names: &[String]) -> String {
    const MOST: usize = 8;
    match names.len().saturating_sub(MOST) {
        0 => names.join(", "),
        more => format!("{} and {more} more", names[..MOST].join(", ")),
    }
}

/// How something stands in the file: a product, and what it is measured from.
#[derive(Clone, Copy)]
struct Shown {
    product: Product,
    zero: Id,
}

/// Writes the board. `shelf` has to be done with fetching the models of `space`. `date` is the time
/// as `2026-12-28T10:00:00`.
pub fn write(board: &Board, space: &Space, shelf: &Shelf, name: &str, date: &str, o: Options) -> Written {
    let doc = &board.doc;
    let own_origin = doc.find(doc.root(), "setup").and_then(|s| doc.find(s, "aux_axis_origin"));
    let own_origin = own_origin.and_then(|n| {
        let mm = |i| ecad_geom::parse_mm(doc.raw(doc.arg(n, i)?));
        Some(ecad_geom::pt(mm(0)?, mm(1)?))
    });
    let mut out = Written { has_outline: true, from_origin: own_origin.is_some(), ..Written::default() };
    let shift = own_origin.map_or([0.0; 2], |p| space.at(p)).map(|v| -v);
    let shift = Place::shift([shift[0], shift[1], 0.0]);

    let mut f = File::new();
    let zero = f.axes([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    one(&mut f, zero, board, space, shelf, shift, name, o, &mut out);
    out.text = f.finish(name, date);
    out
}

/// A board among others.
pub struct Member<'a> {
    pub name: &'a str,
    pub board: &'a Board,
    pub space: &'a Space,
    pub shelf: &'a Shelf,
    /// Only turned and shifted.
    pub place: Place,
}

/// Writes several boards as one, each as a group of its own. `loose` are bodies with names that belong to no board,
/// such as cables.
pub fn write_all(members: &[Member], loose: &[(String, Solid)], name: &str, date: &str, o: Options) -> Written {
    let mut out = Written { has_outline: true, ..Written::default() };
    let mut f = File::new();
    let zero = f.axes([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let mut inner: Vec<(&str, Product, Id)> = Vec::new();
    for m in members {
        let mut own = Written { has_outline: true, ..Written::default() };
        let product = one(&mut f, zero, m.board, m.space, m.shelf, Place::default(), m.name, o, &mut own);
        let place = axes(&mut f, &m.place);
        inner.push((m.name, product, place));
        out.parts += own.parts;
        out.exact += own.exact;
        out.has_outline &= own.has_outline;
        let named = |all: Vec<String>| all.into_iter().map(|p| format!("{p} of {}", m.name));
        out.missing.extend(named(own.missing));
        out.guessed.extend(named(own.guessed));
    }
    for (name, solid) in loose {
        if let Some(shown) = meshed(&mut f, solid, None, name, zero) {
            let place = f.axes([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
            inner.push((name, shown.product, place));
        }
    }
    let places: Vec<Id> = std::iter::once(zero).chain(inner.iter().map(|i| i.2)).collect();
    let whole = f.product(name, "SHAPE_REPRESENTATION", &places);
    for (name, product, place) in inner {
        f.put(name, product, whole, [zero, place]);
    }
    out.text = f.finish(name, date);
    out
}

fn axes(f: &mut File, place: &Place) -> Id {
    let [x, _, z] = place.axes.map(|a| a.map(f64::from));
    f.axes(place.origin.map(f64::from), file::unit(z), file::unit(x))
}

/// Puts in one board with its parts, moved by `shift`.
#[allow(clippy::too_many_arguments)]
fn one(f: &mut File, zero: Id, board: &Board, space: &Space, shelf: &Shelf, shift: Place, name: &str, o: Options, out: &mut Written) -> Product {
    let doc = &board.doc;
    out.has_outline &= space.body.has_outline;
    let how = |_: usize| o.fold;
    let folded = Folded::new(board, space);
    let plates = match &folded {
        Some(folded) => {
            out.bends = if o.fold > 0.0 { folded.flex.bends.len() } else { 0 };
            bent(f, zero, board, space, folded, o)
        }
        None => {
            let look = &space.look;
            let solids = plate::solids(f, board, space, o.vias);
            vec![painted(f, zero, "Board", solids, look, Place::default())]
        }
    };

    // Where everything stands is said in the shapes of the whole.
    let moved = folded.as_ref().map(|f| f.parts(&space.parts, &how));
    let wanted = |p: &&Part| o.parts && (o.left_out || !p.is_left_out);
    let parts: Vec<&Part> = moved.as_ref().unwrap_or(&space.parts).iter().filter(wanted).collect();
    let mut places: Vec<Id> = plates.iter().map(|p| axes(f, &shift.after(&p.2))).collect();
    places.extend(parts.iter().map(|p| {
        let place = if is_rigid(&p.place) { p.place } else { Place::default() };
        axes(f, &shift.after(&place))
    }));
    let whole = f.product(name, "SHAPE_REPRESENTATION", &[&[zero], places.as_slice()].concat());
    for ((name, plate, _), place) in plates.iter().zip(&places) {
        f.put(name, *plate, whole, [zero, *place]);
    }
    let places = &places[plates.len()..];

    let sources: BTreeSet<String> = parts.iter().filter_map(|p| path(p.source.as_ref()?)).collect();
    let sources: Vec<String> = sources.into_iter().collect();
    // Files on the disk are read beside each other.
    let read = |name: &String| Some((name.clone(), Exact::read(&std::fs::read(name).ok()?)?));
    let mut files: HashMap<String, Exact> = sources.par_iter().filter_map(read).collect();
    let mut known: HashMap<(Source, Option<usize>), Vec<Shown>> = HashMap::new();
    let mut names: BTreeSet<(usize, bool)> = BTreeSet::new();
    for (i, p) in parts.iter().enumerate() {
        let footprint = &board.footprints[p.footprint as usize];
        let own = |what: &str| Some(what.trim()).filter(|w| !w.is_empty()).map(str::to_owned);
        let reference = own(footprint.reference()).unwrap_or_else(|| "part".to_owned());
        let Some(source) = &p.source else {
            out.missing.push(reference);
            continue;
        };
        // A model that is stretched has other surfaces, so it stands for itself.
        let stretched = (!is_rigid(&p.place)).then_some(i);
        let key = (source.clone(), stretched);
        if !known.contains_key(&key) {
            let exact = match source {
                _ if stretched.is_some() => None,
                Source::File(_) => path(source).and_then(|p| files.remove(&p)),
                Source::Embedded(name, sum) => {
                    ecad_project::embedded_model(doc, name, sum).and_then(|b| Exact::read(&b))
                }
                _ => None,
            };
            let mesh = shelf.get(source).flatten();
            let shown = match (exact, mesh) {
                (Some(exact), _) => taken(f, &exact),
                (None, Some(solid)) => {
                    let place = stretched.map(|_| &p.place);
                    meshed(f, solid, place, &title(source, board), zero).into_iter().collect()
                }
                (None, None) => Vec::new(),
            };
            known.insert(key.clone(), shown);
        }
        let shown = &known[&key];
        if shown.is_empty() {
            out.missing.push(reference);
            continue;
        }
        let is_exact = shown[0].zero != zero;
        let value = footprint.field("Value").and_then(own);
        let label = value.map_or(reference.clone(), |v| format!("{reference} {v}"));
        for s in shown {
            f.put(&label, s.product, whole, [s.zero, places[i]]);
        }
        if p.is_guess {
            out.guessed.push(reference);
        }
        names.insert((p.footprint as usize, is_exact));
    }
    for list in [&mut out.missing, &mut out.guessed] {
        list.sort_by_key(|n| (n.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned(), n.len(), n.clone()));
        list.dedup();
    }
    let all: BTreeSet<usize> = names.iter().map(|n| n.0).collect();
    out.parts = all.len();
    out.exact = all.iter().filter(|i| !names.contains(&(**i, false))).count();
    whole
}

/// A bend that turns by less, in radians, is none.
const FLAT: f64 = 1e-3;

/// A product of the board itself, and where it is.
type Bare = (String, Product, Place);

fn painted(f: &mut File, zero: Id, name: &str, solids: Vec<Id>, look: &Look, place: Place) -> Bare {
    let [r, g, b, _] = if look.has_mask[0] { look.mask[0] } else { look.body };
    solids.iter().for_each(|p| f.paint(*p, [r, g, b], 1.0));
    let items = [vec![zero], solids].concat();
    (name.to_owned(), f.product(name, "ADVANCED_BREP_SHAPE_REPRESENTATION", &items), place)
}

/// The parts of a board that is folded: what is flat, the bends and the stiffeners.
fn bent(f: &mut File, zero: Id, board: &Board, space: &Space, folded: &Folded, o: Options) -> Vec<Bare> {
    let how = |_: usize| o.fold;
    let pieces = folded.fold.stand(&how);
    let mut out = Vec::new();
    let mut plates = folded.plates.clone();
    // Bends that are plain strips are round, and flat ones one plate. All others are made of the flat slats.
    let mut round = vec![false; folded.fold.strips.len()];
    for (i, s) in folded.fold.strips.iter().enumerate() {
        if (s.angle * o.fold).abs() < FLAT {
            plates.retain(|p| p.strip() != Some(i));
            plates.extend(folded.unbent(board, space, i));
            continue;
        }
        let bend = &folded.flex.bends[s.bend];
        let area = bend.area.and_then(|a| folded.flex.areas[a].layup.as_ref());
        let (Some(layup), Some((from, _))) = (area, s.from) else { continue };
        let thickness = f64::from(layup.thickness) * 1e-6;
        let Some(c) = bend::curved(f, s, &pieces[from], thickness, o.fold, folded.fold.origin) else { continue };
        let Some(slat) = folded.plates.iter().find(|p| p.strip() == Some(i)) else { continue };
        round[i] = true;
        let m = &c.place;
        let place = Place { axes: m.axes.map(|a| a.map(|v| v as f32)), origin: m.shift.map(|v| v as f32) };
        out.push(painted(f, zero, &bend.name(), vec![c.item], &slat.space.look, place));
    }
    for (p, stand) in plates.iter().zip(folded.stand_of(&plates, &how)) {
        if p.strip().is_some_and(|i| round[i]) {
            continue;
        }
        let name = match (p.stiffener, p.strip()) {
            (Some(i), _) => folded.flex.stiffeners[i].name(),
            (None, Some(i)) => folded.flex.bends[folded.fold.strips[i].bend].name(),
            (None, None) if p.is_rigid => "Board".to_owned(),
            (None, None) => "Flexible part".to_owned(),
        };
        let solids = plate::solids(f, board, &p.space, o.vias);
        if !solids.is_empty() {
            out.push(painted(f, zero, &name, solids, &p.space.look, stand.place));
        }
    }
    out
}

fn path(source: &Source) -> Option<String> {
    if let Source::File(p) = source { p.to_str().map(str::to_owned) } else { None }
}

/// Only moved and turned, neither stretched nor mirrored.
fn is_rigid(p: &Place) -> bool {
    let [x, y, z] = p.axes.map(|a| a.map(f64::from));
    let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
    near(file::dot(x, x), 1.0)
        && near(file::dot(y, y), 1.0)
        && near(file::dot(x, y), 0.0)
        && file::cross(x, y).iter().zip(z).all(|(a, b)| near(*a, b))
}

/// What a kind of part is called.
fn title(source: &Source, board: &Board) -> String {
    let plain = |name: &str| {
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        name.split_once('.').map_or(name, |(n, _)| n).to_owned()
    };
    match source {
        Source::File(p) => plain(&p.to_string_lossy()),
        Source::Embedded(name, _) => plain(name),
        Source::BuiltIn(i) => {
            let name = ecad_models::built_in().names().nth(*i).unwrap_or("part");
            name.rsplit('/').next().unwrap_or(name).to_owned()
        }
        Source::Made(i, _) => {
            let id = &board.footprints[*i as usize].lib_id;
            id.rsplit(':').next().unwrap_or(id).to_owned()
        }
    }
}

/// Puts in the records of a model file.
fn taken(f: &mut File, exact: &Exact) -> Vec<Shown> {
    let first = f.take(exact);
    // Its own, as the file may measure in inches.
    let zero = f.axes([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let tops = exact.tops.iter();
    tops.map(|(p, s)| Shown { product: Product { definition: first + p, shapes: first + s }, zero }).collect()
}

fn meshed(f: &mut File, solid: &Solid, place: Option<&Place>, name: &str, zero: Id) -> Option<Shown> {
    let (solids, is_closed) = shell::write(f, solid, place);
    if solids.is_empty() {
        return None;
    }
    let kind = if is_closed { "ADVANCED_BREP_SHAPE_REPRESENTATION" } else { "SHAPE_REPRESENTATION" };
    let items: Vec<Id> = std::iter::once(zero).chain(solids).collect();
    Some(Shown { product: f.product(name, kind, &items), zero })
}
