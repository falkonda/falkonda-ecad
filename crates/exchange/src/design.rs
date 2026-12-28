//! What such a file says about a board, gathered from all over it.

use ecad_board::{Board, Footprint, Layer, NetId, Pad, PadKind};
use ecad_fab::gerber::seen::{Flash, Object, Shape, What, drawn};
use ecad_fab::{DrillRun, drill_runs, gerber::stackup::Stackup};
use ecad_geom::{Nm, Pt, Vec2};
use ecad_poly::{PolySet, angle};
use std::collections::{BTreeMap, HashMap, HashSet};

/// How far curves of the board's edge may be off when they are turned into straight lines.
const ERROR: i32 = 2000;

/// To the right and up, in millimetres.
pub type P2 = [f64; 2];

pub fn mm(v: i32) -> f64 {
    f64::from(v) / 1e6
}

pub fn flat(p: Pt) -> P2 {
    [mm(p.x), -mm(p.y)]
}

pub struct Design<'a> {
    pub board: &'a Board,
    pub stack: Stackup,
    /// All layers a board is made from, front first, with their names and what is on them.
    pub layers: Vec<(Layer, String)>,
    pub objects: Vec<Vec<Object>>,
    pub runs: Vec<Run>,
    pub parts: Vec<Part<'a>>,
    pub packages: Vec<Package>,
    pub nets: Nets,
    /// The board's area, y still down. Empty if its edge is not closed.
    pub area: PolySet,
}

pub struct Run {
    pub name: String,
    pub run: DrillRun,
}

/// One part on the board.
pub struct Part<'a> {
    pub footprint: &'a Footprint,
    /// Its name, which no other has.
    pub name: String,
    /// Which of the packages.
    pub package: usize,
    pub at: P2,
    /// Counter-clockwise, before it is mirrored along x if it is on the back.
    pub turn: f64,
}

/// A kind of part as seen from above, not turned.
#[derive(Clone, PartialEq, Debug)]
pub struct Package {
    pub name: String,
    /// The corners of its body, lower left and upper right.
    pub body: [P2; 2],
    pub pins: Vec<Pin>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pin {
    pub number: String,
    pub at: P2,
    /// How its pad is turned, and which shape it has. At the pad's place on the front.
    pub pad: Flash,
    pub is_through: bool,
}

/// Names of nets as the file has them.
pub struct Nets {
    names: HashMap<String, String>,
    /// In the order of the board, with the pads on each: part and number.
    pub list: Vec<(String, Vec<(String, String)>)>,
}

impl Nets {
    pub fn name(&self, net: &str) -> Option<&str> {
        self.names.get(net).map(String::as_str)
    }
}

/// A name that all formats can hold and that nobody has yet.
pub fn unique(wanted: &str, taken: &mut HashSet<String>) -> String {
    let clean: String = wanted.trim().chars().map(|c| if c == ':' || c.is_control() { '_' } else { c }).collect();
    let clean = if clean.is_empty() { "_".to_owned() } else { clean };
    let mut name = clean.clone();
    let mut n = 1;
    while !taken.insert(name.clone()) {
        n += 1;
        name = format!("{clean}_{n}");
    }
    name
}

/// Where a place on the board lies as seen from above the part, not turned, and the turn that
/// brings it back.
fn local(f: &Footprint) -> (impl Fn(Pt) -> P2, f64) {
    let is_back = f.side == Layer::B_CU;
    let own = f.transform.rotate.0;
    let turn = if is_back { 180.0 - own } else { own }.rem_euclid(360.0);
    let zero = f.transform.translate;
    let place = move |p: Pt| {
        let [x, y] = flat(p - zero);
        let x = if is_back { -x } else { x };
        let (sin, cos) = (angle::sin(-turn), angle::cos(-turn));
        // Rounded, so that equal parts are found equal.
        [x * cos - y * sin, x * sin + y * cos].map(|v| (v * 1e4).round() / 1e4 + 0.0)
    };
    (place, turn)
}

/// How large a shape is, near enough to compare.
fn size(shape: &Shape) -> f64 {
    let product = |a: Nm, b: Nm| a as f64 * b as f64;
    match shape {
        Shape::Circle(d) => product(*d, *d) * std::f64::consts::FRAC_PI_4,
        Shape::Diamond(d) => product(*d, *d) / 2.0,
        Shape::Rect(p) | Shape::Oval(p) | Shape::RoundRect(p, _) => product(p.x, p.y),
        Shape::Outline(ring) => twice_area(ring).abs() / 2.0,
    }
}

fn twice_area(ring: &[Pt]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    ring.iter().zip(next).map(|(a, b)| a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64).sum()
}

/// An outline as seen from above its part. It always goes round the same way and starts at the
/// same corner, so that equal parts on the front and on the back are found equal.
fn from_above(ring: &[Pt], is_back: bool) -> Vec<Pt> {
    let mut out: Vec<Pt> = ring.iter().map(|p| if is_back { Pt { x: p.x, y: -p.y } } else { *p }).collect();
    if twice_area(&out) < 0.0 {
        out.reverse();
    }
    let first = (0..out.len()).min_by_key(|i| (out[*i].x, out[*i].y)).unwrap_or(0);
    out.rotate_left(first);
    out
}

/// The shapes at a pad's place on one layer.
type Shapes<'a> = HashMap<Pt, Vec<&'a Flash>>;

fn package(f: &Footprint, shapes: &[Shapes; 2]) -> Package {
    let (place, turn) = local(f);
    let is_back = f.side == Layer::B_CU;
    let own = &shapes[usize::from(is_back)];
    let other = &shapes[usize::from(!is_back)];
    let pin = |p: &Pad| {
        if p.number.is_empty() || p.kind == PadKind::Mechanical {
            return None;
        }
        let at = middle(p, f.side);
        // A pad can be several shapes, and several pads can lie on one another.
        let all = own.get(&at).or_else(|| other.get(&at))?;
        let shape = all.iter().max_by(|a, b| size(&a.shape).total_cmp(&size(&b.shape)))?;
        let shown = if is_back { 180.0 - shape.turn } else { shape.turn };
        let mut pad = (*shape).clone();
        pad.turn = ((shown - turn).rem_euclid(360.0) * 1e4).round() / 1e4 % 360.0;
        pad.at = Pt::default();
        if let Shape::Outline(ring) = &mut pad.shape {
            *ring = from_above(ring, is_back);
        }
        Some(Pin { number: p.number.clone(), at: place(at), pad, is_through: p.drill.is_some() })
    };
    let (fab, yard) = if is_back { (Layer::B_FAB, Layer::B_COURTYARD) } else { (Layer::F_FAB, Layer::F_COURTYARD) };
    let bounds = |points: &mut dyn Iterator<Item = P2>| {
        points.fold([[f64::MAX; 2], [f64::MIN; 2]], |[a, b], p| {
            [[a[0].min(p[0]), a[1].min(p[1])], [b[0].max(p[0]), b[1].max(p[1])]]
        })
    };
    let on = |layer: Layer| {
        let shapes = f.shapes.iter().filter(|s| s.layers.contains(layer));
        bounds(&mut shapes.flat_map(|s| ecad_scene::path(&s.geometry).0).map(&place))
    };
    let is_body = |[a, b]: &[P2; 2]| b[0] - a[0] > 0.1 && b[1] - a[1] > 0.1;
    let pads = || {
        let corners = f.pads.iter().flat_map(|p| {
            let size = p.stack.on(f.side).size.vec().scaled(0.5);
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(x, y)| (p.position.vec() + Vec2::new(x * size.x, y * size.y).rotated(p.angle)).round())
        });
        bounds(&mut corners.map(&place))
    };
    let body = [fab, yard].map(on).into_iter().find(is_body).unwrap_or_else(pads);
    let name = f.lib_id.rsplit(':').next().unwrap_or("").to_owned();
    let mut pins: Vec<Pin> = Vec::new();
    for pin in f.pads.iter().filter_map(pin) {
        match pins.iter_mut().find(|p| p.number == pin.number && p.at == pin.at) {
            Some(same) => same.is_through |= pin.is_through,
            None => pins.push(pin),
        }
    }
    Package { name, body, pins }
}

/// The middle of a pad's copper, which can lie beside its hole.
pub fn middle(p: &Pad, layer: Layer) -> Pt {
    p.position + angle::rotated(p.stack.on(layer).offset, p.angle.normalized().0)
}

/// All flashes on a layer by their place.
pub fn flashes(objects: &[Object]) -> HashMap<Pt, Vec<&Flash>> {
    let mut out: HashMap<Pt, Vec<&Flash>> = HashMap::new();
    for o in objects {
        if let What::Flash(f) = &o.what {
            out.entry(f.at).or_default().push(f);
        }
    }
    out
}

impl<'a> Design<'a> {
    /// The board has to have its nets settled.
    pub fn new(board: &'a Board) -> Design<'a> {
        use Layer as L;
        let mut names = HashSet::new();
        let name = |l: Layer| {
            let def = board.layers.iter().find(|d| d.layer == l);
            def.and_then(|d| d.user_name.clone()).unwrap_or_else(|| l.name())
        };
        let mut copper: Vec<Layer> = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
        copper.sort_by_key(|l| l.copper_depth());
        let has = |l: &Layer| board.layers.iter().any(|d| d.layer == *l);
        let front = [L::F_SILK, L::F_PASTE, L::F_MASK].into_iter().filter(has);
        let back = [L::B_MASK, L::B_PASTE, L::B_SILK].into_iter().filter(has);
        let order: Vec<Layer> = front.chain(copper).chain(back).chain([L::EDGE]).collect();
        let layers: Vec<(Layer, String)> = order.iter().map(|l| (*l, unique(&name(*l), &mut names))).collect();
        let objects = drawn(board, &order);

        let mut runs = Vec::new();
        for run in drill_runs(board).into_iter().filter(|r| !r.tools.is_empty()) {
            let what = if run.is_backdrill { "BACKDRILL" } else { "DRILL" };
            let wanted = format!("{what}_{}_{}", name(run.from), name(run.to));
            runs.push(Run { name: unique(&wanted, &mut names), run });
        }

        let on = |l: Layer| {
            let at = order.iter().position(|o| *o == l);
            at.map_or(HashMap::new(), |i| flashes(&objects[i]))
        };
        let shapes = [on(L::F_CU), on(L::B_CU)];
        let mut packages: Vec<Package> = Vec::new();
        let (mut package_names, mut part_names) = (HashSet::new(), HashSet::new());
        let mut known: HashMap<String, Vec<(usize, Package)>> = HashMap::new();
        let mut parts = Vec::new();
        for f in &board.footprints {
            // Without a name or pads it is a drawing, and that is on the layers.
            if f.reference().is_empty() || f.pads.is_empty() {
                continue;
            }
            let own = package(f, &shapes);
            let alike = known.entry(own.name.clone()).or_default();
            let package = match alike.iter().find(|(_, p)| *p == own) {
                Some((i, _)) => *i,
                None => {
                    let name = unique(&own.name, &mut package_names);
                    packages.push(Package { name, ..own.clone() });
                    alike.push((packages.len() - 1, own));
                    packages.len() - 1
                }
            };
            let shown = ecad_scene::shown(f.reference(), board, Some(f), "");
            let name = unique(&shown, &mut part_names);
            let turn = local(f).1;
            parts.push(Part { footprint: f, name, package, at: flat(f.transform.translate), turn });
        }

        let mut taken = HashSet::new();
        let mut nets = Nets { names: HashMap::new(), list: Vec::new() };
        let mut by_id = HashMap::new();
        for (i, net) in board.nets.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
            if nets.names.contains_key(net) {
                continue;
            }
            let name = unique(&ecad_scene::shown(net, board, None, ""), &mut taken);
            nets.names.insert(net.clone(), name.clone());
            by_id.insert(NetId(i as u32), nets.list.len());
            nets.list.push((name, Vec::new()));
        }
        for p in &parts {
            for pad in p.footprint.pads.iter().filter(|p| !p.number.is_empty()) {
                if let Some(&i) = by_id.get(&pad.net) {
                    let pin = (p.name.clone(), pad.number.clone());
                    if !nets.list[i].1.contains(&pin) {
                        nets.list[i].1.push(pin);
                    }
                }
            }
        }

        let closed = ecad_shape::closed::board_area(board, ERROR);
        let area = if closed.is_good { closed.area } else { PolySet::new() };
        let stack = Stackup::new(board);
        Design { board, stack, layers, objects, runs, parts, packages, nets, area }
    }

    pub fn layer(&self, layer: Layer) -> Option<&str> {
        self.layers.iter().find(|(l, _)| *l == layer).map(|(_, n)| n.as_str())
    }

    /// A field of the title block.
    pub fn title(&self, name: &str) -> String {
        let found = self.board.title_block.iter().find(|(n, _)| n == name);
        found.map_or(String::new(), |(_, v)| ecad_scene::shown(v, self.board, None, "").trim().to_owned())
    }
}

/// Lengths are written to a nanometre, without zeros at the end.
pub fn number(v: f64) -> String {
    let text = format!("{v:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

pub fn length(v: Nm) -> String {
    number(mm(v))
}

/// Degrees from 0 on, never 360.
pub fn degrees(v: f64) -> String {
    let text = number((v.rem_euclid(360.0) * 1e4).round() / 1e4);
    if text == "360" { "0".to_owned() } else { text }
}

/// Names for the sheets between the copper layers, each with its place among the levels.
pub fn dielectrics(d: &Design) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut taken: HashSet<String> = d.layers.iter().map(|(_, n)| n.clone()).collect();
    for (i, level) in d.stack.levels.iter().enumerate().filter(|(_, l)| l.layer.is_none()) {
        for sheet in 0..level.sheets.len() {
            let wanted = format!("DIELECTRIC_{}", out.len() + 1);
            out.push((i, sheet, unique(&wanted, &mut taken)));
        }
    }
    out
}

pub fn is_fitted(d: &Design, i: usize) -> bool {
    !d.parts[i].footprint.has_attribute("dnp")
}

/// What is known about a part: its value and its fields, such as an order number.
pub fn facts(d: &Design, f: &Footprint) -> Vec<(String, String)> {
    let skipped = |n: &str| n == "Reference" || n == "Footprint" || n.starts_with("ki_") || n.starts_with("Sim.");
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for t in &f.texts {
        let Some(name) = t.field.as_deref().filter(|n| !skipped(n)) else { continue };
        let value = ecad_scene::shown(&t.text, d.board, Some(f), "");
        if !["", "~"].contains(&value.trim()) {
            out.entry(name.to_owned()).or_insert_with(|| value.trim().to_owned());
        }
    }
    out.into_iter().collect()
}

/// Parts that are the same, with a name for them.
pub fn lines(d: &Design) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    let mut known: HashMap<(usize, Vec<(String, String)>), usize> = HashMap::new();
    let mut taken = HashSet::new();
    for (i, part) in d.parts.iter().enumerate() {
        let key = (part.package, facts(d, part.footprint));
        let at = *known.entry(key).or_insert_with(|| {
            let value = ecad_scene::shown(part.footprint.value(), d.board, Some(part.footprint), "");
            let wanted = format!("{} {}", value.trim(), d.packages[part.package].name);
            out.push((unique(&wanted, &mut taken), Vec::new()));
            out.len() - 1
        });
        out[at].1.push(i);
    }
    out
}
