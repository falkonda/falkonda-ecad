//! What would break when the board is bent, or can't be made. The sources of the numbers are in
//! `docs/notes/rigid-flex.md`.

use crate::change::{Plan, across, is_tail, is_unsettled, set_bend, stiffen_all, unsupported};
use crate::flex::{Area, Bend, Flex, NOTHING, copper, cut, less, size, strip};
use crate::fold::{Fold, Stuck};
use crate::limits::{FROM_BEND, FROM_EDGE_HOLES, STIFFENER_FROM_BEND};
use crate::names::Way;
use crate::stacks::part_film;
use ecad_board::{Board, Layer, LayerSet, NetId, PadKind, Pour, Track};
pub use ecad_finding::Severity;
use ecad_geom::{MM, Nm, Pt, Vec2, format_mm};
use ecad_poly::{Corners, PolySet, Segment};
use ecad_sexpr::NodeId;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Kind {
    /// The board says something that is out of date.
    Unsettled,
    Layers,
    Stack,
    CutOff,
    Rigid,
    NotAcross,
    Ring,
    Overlap,
    Radius,
    TooStiff,
    HoleAtBend,
    HoleAtEdge,
    Slant,
    Stacked,
    Solid,
    Bare,
    Stiffener,
    Corner,
}

impl Kind {
    /// What is wrong, as the head of a list.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Unsettled => "Flexible part is out of date",
            Kind::Layers => "Flexible part without layers",
            Kind::Stack => "Rigid material where the board bends",
            Kind::CutOff => "Copper where its layer ends",
            Kind::Rigid => "Bend in a rigid part",
            Kind::NotAcross => "Bend does not go all the way across",
            Kind::Ring => "Bends that do not fit together",
            Kind::Overlap => "Bends overlap",
            Kind::Radius => "Bend is too sharp",
            Kind::TooStiff => "Too many layers to bend often",
            Kind::HoleAtBend => "Hole near a bend",
            Kind::HoleAtEdge => "Hole near a flexible part",
            Kind::Slant => "Track at a slant over a bend",
            Kind::Stacked => "Tracks above each other in a bend",
            Kind::Solid => "Solid copper in a bend that moves",
            Kind::Bare => "Part without a stiffener",
            Kind::Stiffener => "Stiffener in the wrong place",
            Kind::Corner => "Sharp inside corner in film",
        }
    }

    /// Short, for lists that programs read.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Unsettled => "flex_out_of_date",
            Kind::Layers => "flex_layers",
            Kind::Stack => "flex_material",
            Kind::CutOff => "copper_where_layers_end",
            Kind::Rigid => "bend_in_rigid_part",
            Kind::NotAcross => "bend_not_across",
            Kind::Ring => "bends_do_not_close",
            Kind::Overlap => "bends_overlap",
            Kind::Radius => "bend_too_sharp",
            Kind::TooStiff => "bend_too_stiff",
            Kind::HoleAtBend => "hole_near_bend",
            Kind::HoleAtEdge => "hole_near_flexible_part",
            Kind::Slant => "tracks_slant_over_bend",
            Kind::Stacked => "tracks_stacked_in_bend",
            Kind::Solid => "solid_copper_in_bend",
            Kind::Bare => "part_without_stiffener",
            Kind::Stiffener => "stiffener_in_the_way",
            Kind::Corner => "sharp_inside_corner",
        }
    }
}

/// What puts a fault right.
#[derive(Clone, PartialEq, Debug)]
pub enum Repair {
    Settle,
    /// Film between the layers of an area, by its place in [`Flex::areas`].
    Film(usize),
    /// A radius that is good, for a bend by its place in [`Flex::bends`].
    Radius(usize),
    /// A line that reaches from edge to edge.
    Across(usize),
    /// Stiffeners under these footprints.
    Stiffen(Vec<usize>),
}

impl Repair {
    /// One of the titles.
    pub fn named(title: &str) -> Option<&'static str> {
        let all = [Repair::Settle, Repair::Film(0), Repair::Radius(0), Repair::Across(0), Repair::Stiffen(Vec::new())];
        all.iter().map(Repair::title).find(|t| *t == title)
    }

    /// What a button says.
    pub fn title(&self) -> &'static str {
        match self {
            Repair::Settle => "Bring up to date",
            Repair::Film(_) => "Use film there",
            Repair::Radius(_) => "Bend it wider",
            Repair::Across(_) => "Make it reach across",
            Repair::Stiffen(_) => "Add stiffeners",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Fault {
    pub kind: Kind,
    pub severity: Severity,
    pub text: String,
    pub at: Pt,
    pub nodes: Vec<NodeId>,
    pub repair: Option<Repair>,
    /// The design rule check finds it too, as a rule area forbids it.
    pub is_forbidden: bool,
}

fn fault(kind: Kind, severity: Severity, text: String, at: Pt, nodes: Vec<NodeId>) -> Fault {
    Fault { kind, severity, text, at, nodes, repair: None, is_forbidden: false }
}

impl Fault {
    fn with(self, repair: Repair) -> Fault {
        Fault { repair: Some(repair), ..self }
    }
}

/// How the change is made that puts something right.
pub fn repair(board: &Board, repair: &Repair) -> Result<Plan, String> {
    let flex = Flex::of(board);
    let gone = "It is not there any more".to_owned();
    match repair {
        Repair::Settle => Ok(Plan { label: "Bring up to date", ..Plan::default() }),
        Repair::Film(area) => {
            let kept: LayerSet = flex.areas.get(*area).ok_or(gone)?.kept.iter().copied().collect();
            Ok(Plan { label: "Film between layers", stack: Some(part_film(board, kept)?), ..Plan::default() })
        }
        Repair::Radius(bend) => {
            let b = flex.bends.get(*bend).ok_or(gone)?;
            Ok(set_bend(&flex, b, Way { radius: None, ..b.way }))
        }
        Repair::Across(bend) => {
            let b = flex.bends.get(*bend).ok_or(gone)?;
            let middle = middle(b);
            let line = across(&flex, middle, Some(b.line[1].vec() - b.line[0].vec()), &b.way);
            let line = line.or_else(|| across(&flex, middle, None, &b.way));
            let line = line.ok_or("A rigid part is in the way there. Draw the bend again")?;
            Ok(set_bend(&flex, &Bend { line, ..b.clone() }, b.way))
        }
        Repair::Stiffen(parts) => stiffen_all(board, parts),
    }
}

fn middle(b: &Bend) -> Pt {
    (b.line[0].vec() + b.line[1].vec()).scaled(0.5).round()
}

fn mm(v: Nm) -> String {
    format_mm((v + 5_000) / 10_000 * 10_000)
}

/// "R1, R2 and 5 more".
fn listed(names: &[String]) -> String {
    const MOST: usize = 4;
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [some @ .., last] if names.len() <= MOST => format!("{} and {last}", some.join(", ")),
        _ => format!("{} and {} more", names[..MOST - 1].join(", "), names.len() - MOST + 1),
    }
}

fn is_or_are(n: usize) -> &'static str {
    if n == 1 { "is" } else { "are" }
}

/// All that is wrong, by kind and then in the order of the numbers.
pub fn check(board: &Board) -> Vec<Fault> {
    let flex = Flex::of(board);
    if flex.is_none() {
        return Vec::new();
    }
    if flex.board.is_empty() {
        let text = "The board has no closed outline yet, so nobody can tell how it bends";
        let drawn = flex.areas.iter().find(|a| !a.drawn.is_empty());
        let at = drawn.map_or(Pt::default(), |a| center(&a.drawn));
        return vec![fault(Kind::Layers, Severity::Warning, text.to_owned(), at, Vec::new())];
    }
    let mut out = Vec::new();
    if is_unsettled(board) {
        let at = flex.board.bounds().min;
        let text = "The free strips around the flexible parts or the widths of the bends don't fit any more to what was drawn";
        out.push(fault(Kind::Unsettled, Severity::Warning, text.to_owned(), at, Vec::new()).with(Repair::Settle));
    }
    let copper = copper(board);
    for (i, a) in flex.areas.iter().enumerate() {
        out.extend(area(&flex, i, a, &copper));
        out.extend(cut_off(board, a, &copper));
        holes_at_edge(board, &flex, a, &mut out);
    }
    for (i, b) in flex.bends.iter().enumerate() {
        out.extend(bend(&flex, i, b));
        let Some(area) = b.area.map(|a| &flex.areas[a]) else { continue };
        holes_at_bend(board, b, &mut out);
        out.extend(slant(board, b, area));
        if b.way.moves {
            out.extend(stacked(board, b, area));
            out.extend(solid(board, b, area));
        }
    }
    out.extend(folds(&flex));
    out.extend(bare(board, &flex));
    stiffeners(board, &flex, &mut out);
    out.extend(corners(&flex));
    out.sort_by_key(|f| f.kind);
    out
}

fn center(a: &PolySet) -> Pt {
    let r = a.bounds();
    (r.min.vec() + r.max.vec()).scaled(0.5).round()
}

fn area(flex: &Flex, i: usize, a: &Area, copper: &[Layer]) -> Option<Fault> {
    let name = a.name();
    let nodes: Vec<NodeId> = a.node.into_iter().collect();
    let say = |kind, severity, text| Some(fault(kind, severity, text, center(&a.drawn), nodes.clone()));
    if a.area.is_empty() {
        return say(Kind::Layers, Severity::Warning, format!("{name} lies beside the board"));
    }
    let place = |l: &Layer| copper.iter().position(|c| c == l);
    let (Some(first), Some(last)) = (a.kept.first().and_then(place), a.kept.last().and_then(place)) else {
        return say(Kind::Layers, Severity::Error, format!("No copper layer goes on through {name}"));
    };
    if last - first + 1 != a.kept.len() {
        let text = format!("The layers that go on through {name} are not next to each other. A factory can't make that");
        return say(Kind::Layers, Severity::Error, text);
    }
    if a.layup.as_ref().is_none_or(|l| l.is_film) {
        return None;
    }
    let from = |l: Layer| flex.sheets.iter().position(|s| s.layer == Some(l));
    let between = &flex.sheets[from(copper[first])?..=from(copper[last])?];
    let hard = between.iter().find(|s| s.layer.is_none() && !s.is_film())?;
    let what = if hard.material.is_empty() { "nothing that bends" } else { &hard.material };
    let text = format!("Between the layers that go on through {name} lies {what}, by the list of materials. It has to be film");
    say(Kind::Stack, Severity::Error, text).map(|f| f.with(Repair::Film(i)))
}

/// Tracks, vias and parts on layers that are not there where the board is flexible.
fn cut_off(board: &Board, a: &Area, copper: &[Layer]) -> Option<Fault> {
    let ends: LayerSet = copper.iter().copied().filter(|l| !a.kept.contains(l)).collect();
    let bounds = a.area.bounds();
    let is_in = |t: &&Track| {
        ends.contains(t.layer) && ecad_geom::Rect::of([t.start, t.end]).grown(t.width).touches(&bounds) && {
            let points = t.arc().map_or_else(|| vec![t.start, t.end], |a| a.points(5_000.0));
            points.windows(2).any(|w| size(&cut(&PolySet::from(strip([w[0], w[1]], t.width)), &a.area)) > NOTHING)
        }
    };
    let on = |l: LayerSet| !(l & ends).is_empty();
    let tracks: Vec<&Track> = board.tracks.iter().filter(is_in).collect();
    let vias: Vec<_> = board.vias.iter().filter(|v| on(v.layers()) && a.area.contains(v.position)).collect();
    let is_part = |f: &&ecad_board::Footprint| f.pads.iter().any(|p| on(p.layers) && a.area.contains(p.position));
    let parts: Vec<_> = board.footprints.iter().filter(is_part).collect();
    let at = tracks.first().map(|t| t.start).or(vias.first().map(|v| v.position)).or(parts.first().map(|f| f.transform.translate))?;
    let count = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{n} {one}s")),
    };
    let names: Vec<String> = parts.iter().map(|f| f.reference().to_owned()).collect();
    let what: Vec<String> =
        [count(tracks.len(), "track"), count(vias.len(), "via"), (!names.is_empty()).then(|| listed(&names))].into_iter().flatten().collect();
    let sum = tracks.len() + vias.len() + parts.len();
    let name = if a.node.is_none() { "the flexible part".to_owned() } else { a.name() };
    let text = format!("{} {} on layers that end where {name} begins", listed(&what), is_or_are(sum));
    let nodes = tracks.iter().map(|t| t.node).chain(vias.iter().map(|v| v.node)).chain(parts.iter().map(|f| f.node)).collect();
    Some(Fault { is_forbidden: true, ..fault(Kind::CutOff, Severity::Error, text, at, nodes) })
}

fn bend(flex: &Flex, i: usize, b: &Bend) -> Vec<Fault> {
    let name = b.name();
    let mut out = Vec::new();
    let say = |kind, severity, text| fault(kind, severity, text, middle(b), vec![b.node]);
    let Some(area) = b.area.map(|a| &flex.areas[a]) else {
        return vec![say(Kind::Rigid, Severity::Error, format!("{name} is where the board can't bend"))];
    };
    let shape = PolySet::from(b.strip());
    // Only what is left between the ends of the line: beyond it there is no board.
    let hard = less(&cut(&shape, &flex.board), &area.area);
    if size(&hard) > NOTHING {
        let far = [-1.0, 1.0].map(|side| reach(&hard, b, side)).into_iter().fold(0.0, f64::max);
        let text = format!(
            "{name} takes {} mm of the board across its line and reaches {} mm into what is not flexible",
            mm(b.width),
            mm(ecad_geom::round(far))
        );
        out.push(say(Kind::Rigid, Severity::Error, text));
    }
    if let Some(l) = area.limits(b.way.moves) {
        let layers = area.kept.len();
        let of = if layers == 1 { "1 copper layer".to_owned() } else { format!("{layers} copper layers") };
        let thick = area.layup.as_ref().map_or(0, |l| l.thickness);
        let sheet = format!("{of} and {} mm in all", format_mm(thick / 1_000 * 1_000));
        let how = if b.way.moves { " that moves again and again" } else { "" };
        if b.radius < l.least {
            let text = format!("{name} is too sharp: its radius is {} mm. With {sheet} the copper cracks below {} mm, and {} mm or more is good for a bend{how}", mm(b.radius), mm(l.least), mm(l.round()));
            out.push(say(Kind::Radius, Severity::Error, text).with(Repair::Radius(i)));
        } else if b.radius < l.good {
            let text = format!("{name} has a radius of {} mm. With {sheet} a bend{how} should have {} mm or more", mm(b.radius), mm(l.round()));
            out.push(say(Kind::Radius, Severity::Warning, text).with(Repair::Radius(i)));
        }
        if l.is_too_stiff {
            let text = format!("{name} moves again and again, but has {layers} copper layers. Such a part should have one or two");
            out.push(say(Kind::TooStiff, Severity::Warning, text));
        }
    }
    for other in &flex.bends[i + 1..] {
        if size(&cut(&cut(&shape, &PolySet::from(other.strip())), &flex.board)) > NOTHING {
            let mut f = say(Kind::Overlap, Severity::Error, format!("{name} and {} overlap", other.name()));
            f.nodes.push(other.node);
            out.push(f);
        }
    }
    out
}

/// How far a shape inside of a bend reaches in from one of its long sides.
fn reach(shape: &PolySet, b: &Bend, side: f64) -> f64 {
    let across = b.ways()[1];
    let half = f64::from(b.width) / 2.0;
    let from_side = |p: &Pt| half - side * (p.vec() - b.line[0].vec()).dot(across);
    let points = || shape.rings().flatten().map(from_side);
    let (near, far) = points().fold((f64::INFINITY, 0.0_f64), |(n, f), d| (n.min(d), f.max(d)));
    // What touches only the other side is told from there.
    if near < 1_000.0 { far } else { 0.0 }
}

fn folds(flex: &Flex) -> Vec<Fault> {
    let fold = Fold::new(flex, Pt::default());
    let mut out: Vec<Fault> = Vec::new();
    for s in &fold.stuck {
        let (i, kind) = match s {
            Stuck::NotAcross(i) => (*i, Kind::NotAcross),
            Stuck::Ring(i) => (*i, Kind::Ring),
        };
        let b = &flex.bends[i];
        if b.area.is_none() || out.iter().any(|f| f.kind == kind && f.nodes.contains(&b.node)) {
            continue;
        }
        let (name, at, nodes) = (b.name(), middle(b), vec![b.node]);
        out.push(match kind {
            Kind::NotAcross => {
                let text = format!("{name} doesn't go all the way across, so the board holds together beside it and can't bend there");
                fault(kind, Severity::Error, text, at, nodes).with(Repair::Across(i))
            }
            _ => {
                let text = format!("The board has a hole with bends on more than one side, and they lead to different places. {name} is one of them");
                fault(kind, Severity::Error, text, at, nodes)
            }
        });
    }
    out
}

/// A hole in the board: where, how wide, whose, and what to call it.
struct Hole {
    at: Pt,
    radius: Nm,
    node: NodeId,
    name: String,
    is_via: bool,
}

fn holes(board: &Board) -> Vec<Hole> {
    let net = |n: NetId| board.nets.get(n.0 as usize).map_or("", |n| n.as_str());
    let vias = board.vias.iter().filter(|v| v.drill > 0).map(|v| Hole {
        at: v.position,
        radius: v.drill / 2,
        node: v.node,
        name: match net(v.net) {
            "" => "a via".to_owned(),
            n => format!("a via of {n}"),
        },
        is_via: true,
    });
    let pads = board.footprints.iter().flat_map(|f| f.pads.iter().map(move |p| (f, p))).filter_map(|(f, p)| {
        let size = p.drill?.size;
        let name = if p.kind == PadKind::Mechanical { format!("a hole of {}", f.reference()) } else { format!("pad {} of {}", p.number, f.reference()) };
        Some(Hole { at: p.position, radius: size.x.max(size.y) / 2, node: p.node, name, is_via: false })
    });
    vias.chain(pads).collect()
}

/// Tells of all holes that are nearer than they may be, the vias apart from the rest.
fn near(found: Vec<Hole>, kind: Kind, text: &str, is_forbidden: impl Fn(&Hole) -> bool, out: &mut Vec<Fault>) {
    for (is_via, forbidden) in [(true, true), (true, false), (false, true), (false, false)] {
        let some: Vec<&Hole> = found.iter().filter(|h| h.is_via == is_via && is_forbidden(h) == forbidden).collect();
        let Some(first) = some.first() else { continue };
        let what = match some.len() {
            1 => first.name.clone(),
            n if is_via => format!("{n} vias"),
            _ => listed(&some.iter().map(|h| h.name.clone()).collect::<Vec<_>>()),
        };
        let mut what = what.chars();
        let what = what.next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + what.as_str());
        let text = format!("{what} {} {text}", is_or_are(some.len()));
        let nodes = some.iter().map(|h| h.node).collect();
        out.push(Fault { is_forbidden: forbidden, ..fault(kind, Severity::Warning, text, first.at, nodes) });
    }
}

fn is_near(shape: &PolySet, at: Pt, far: Nm) -> bool {
    shape.contains(at) || shape.distance_sq(&Segment { a: at, b: at }) < i64::from(far).pow(2)
}

fn holes_at_bend(board: &Board, b: &Bend, out: &mut Vec<Fault>) {
    let shape = PolySet::from(b.strip());
    let found = holes(board).into_iter().filter(|h| is_near(&shape, h.at, FROM_BEND + h.radius)).collect();
    let text = format!("less than {} mm from {}, where holes crack", mm(FROM_BEND), b.name());
    near(found, Kind::HoleAtBend, &text, |h| shape.contains(h.at), out);
}

/// The line where an area goes over into the rigid board, a little thicker than a line.
fn edge_of(flex: &Flex, a: &Area) -> PolySet {
    let mut grown = a.area.clone();
    grown.inflate(10_000, Corners::AllowAcute, 5_000);
    cut(&grown, &flex.rigid())
}

fn holes_at_edge(board: &Board, flex: &Flex, a: &Area, out: &mut Vec<Fault>) {
    if a.node.is_none() || a.area.is_empty() {
        return;
    }
    let line = edge_of(flex, a);
    if line.is_empty() {
        return;
    }
    let found = holes(board).into_iter().filter(|h| is_near(&line, h.at, FROM_EDGE_HOLES + h.radius)).collect();
    let text = format!("less than {} mm from where {} begins, where the plating of holes cracks", mm(FROM_EDGE_HOLES), a.name());
    near(found, Kind::HoleAtEdge, &text, |h| h.is_via, out);
}

/// The straight pieces of the tracks on some layers that are inside of a bend: along and across it from the start of
/// its line, with the track.
fn over<'a>(board: &'a Board, b: &Bend, kept: &[Layer]) -> Vec<([Vec2; 2], &'a Track)> {
    let [along, across] = b.ways();
    let (long, half) = (b.line[0].distance(b.line[1]), f64::from(b.width) / 2.0);
    let own = |p: Pt| {
        let far = p.vec() - b.line[0].vec();
        Vec2::new(far.dot(along), far.dot(across))
    };
    let mut out = Vec::new();
    for t in board.tracks.iter().filter(|t| kept.contains(&t.layer)) {
        let points = t.arc().map_or_else(|| vec![t.start, t.end], |a| a.points(5_000.0));
        for w in points.windows(2) {
            if let Some(inside) = clipped([own(w[0]), own(w[1])], [0.0, long], [-half, half]) {
                out.push((inside, t));
            }
        }
    }
    out
}

/// What of a line is inside of a box.
fn clipped([a, b]: [Vec2; 2], x: [f64; 2], y: [f64; 2]) -> Option<[Vec2; 2]> {
    let (mut from, mut to) = (0.0_f64, 1.0_f64);
    let way = b - a;
    for (at, step, [low, high]) in [(a.x, way.x, x), (a.y, way.y, y)] {
        if step.abs() < 1e-9 {
            if at < low || at > high {
                return None;
            }
            continue;
        }
        let (p, q) = ((low - at) / step, (high - at) / step);
        from = from.max(p.min(q));
        to = to.min(p.max(q));
    }
    (from < to).then(|| [a + way.scaled(from), a + way.scaled(to)])
}

/// Tracks last longest when they go straight over a bend.
fn slant(board: &Board, b: &Bend, area: &Area) -> Option<Fault> {
    /// Less than this is not worth a word, in degrees.
    const LOOSE: f64 = 10.0;
    let is_slant = |[p, q]: &[Vec2; 2]| {
        let way = *q - *p;
        way.length() > 1e5 && way.x.abs().atan2(way.y.abs()).to_degrees() > LOOSE
    };
    let all = over(board, b, &area.kept);
    let found: Vec<&Track> = all.iter().filter(|(line, _)| is_slant(line)).map(|(_, t)| *t).collect();
    let first = found.first()?;
    let mut nets: Vec<NetId> = found.iter().map(|t| t.net).collect();
    nets.sort_unstable();
    nets.dedup();
    let names: Vec<String> = nets.iter().filter_map(|n| board.nets.get(n.0 as usize).filter(|n| !n.is_empty()).cloned()).collect();
    let whose = if names.is_empty() { String::new() } else { format!(" of {}", listed(&names)) };
    let text = format!("Tracks{whose} go over {} at a slant or turn in it. They last longer if they go straight across", b.name());
    let mut nodes: Vec<NodeId> = found.iter().map(|t| t.node).collect();
    nodes.dedup();
    let at = (first.start.vec() + first.end.vec()).scaled(0.5).round();
    Some(fault(Kind::Slant, Severity::Warning, text, at, nodes))
}

/// Tracks right above each other make a sheet stiff like a beam, and the outer one tears.
fn stacked(board: &Board, b: &Bend, area: &Area) -> Option<Fault> {
    /// Tracks may cover each other by so much in all, in millimetres.
    const LOOSE: f64 = 0.05;
    let all = over(board, b, &area.kept);
    let on = |layer: Layer| {
        let mut out = PolySet::new();
        for ([p, q], t) in all.iter().filter(|(_, t)| t.layer == layer) {
            // As it lies in the bend: that is enough to compare them.
            out.push(strip([p.round(), q.round()], t.width));
        }
        out.simplify();
        out
    };
    let layers: Vec<(Layer, PolySet)> = area.kept.iter().map(|l| (*l, on(*l))).collect();
    let wide = f64::from(b.width) * 1e-6;
    let is_over = |a: &PolySet, b: &PolySet| size(&cut(a, b)) > LOOSE * wide;
    let pairs = (0..layers.len()).flat_map(|i| (i + 1..layers.len()).map(move |j| (i, j)));
    let (i, j) = pairs.into_iter().find(|&(i, j)| is_over(&layers[i].1, &layers[j].1))?;
    let text = format!(
        "Tracks on {} and {} lie right above each other in {}, which moves. Beside each other they last longer",
        layers[i].0.name(),
        layers[j].0.name(),
        b.name()
    );
    let nodes = all.iter().filter(|(_, t)| t.layer == layers[i].0 || t.layer == layers[j].0).map(|(_, t)| t.node).collect();
    Some(fault(Kind::Stacked, Severity::Warning, text, middle(b), nodes))
}

fn solid(board: &Board, b: &Bend, area: &Area) -> Option<Fault> {
    let shape = cut(&PolySet::from(b.strip()), &area.area);
    let whole = size(&shape);
    let covers = |z: &ecad_board::Zone| {
        let mut all = PolySet::new();
        if z.fills.is_empty() {
            z.outline.iter().take(1).for_each(|o| all.push(o.flat(5_000.0)));
        } else {
            z.fills.iter().filter(|f| area.kept.contains(&f.layer)).for_each(|f| all.push(f.outline.flat(5_000.0)));
            all.simplify();
        }
        // A narrow supply track is no plane.
        size(&cut(&all, &shape)) > whole / 4.0
    };
    let is_plane = |z: &&ecad_board::Zone| {
        z.keepout.is_none() && z.teardrop.is_none() && z.pour == Pour::Solid && z.layers.iter().any(|l| area.kept.contains(&l))
    };
    let found: Vec<&ecad_board::Zone> = board.zones.iter().filter(is_plane).filter(|z| covers(z)).collect();
    let first = found.first()?;
    let net = board.nets.get(first.net.0 as usize).filter(|n| !n.is_empty());
    let whose = net.map_or(String::new(), |n| format!(" of {n}"));
    let text = format!("The copper area{whose} is solid over {}, which moves. Crossed lines of copper bend better and don't crack", b.name());
    Some(fault(Kind::Solid, Severity::Warning, text, middle(b), found.iter().map(|z| z.node).collect()))
}

/// Parts on film without a stiffener: their joints crack.
fn bare(board: &Board, flex: &Flex) -> Option<Fault> {
    let outside: Vec<&Area> = flex.areas.iter().filter(|a| a.kept.iter().any(|l| l.is_outer_copper())).collect();
    if outside.is_empty() {
        return None;
    }
    let mut soft = PolySet::new();
    outside.iter().for_each(|a| soft.append(a.area.clone()));
    soft.simplify();
    let is_bare = |(_, f): &(usize, &ecad_board::Footprint)| {
        f.pads.iter().filter(|p| p.kind != PadKind::Mechanical).count() > 1 && unsupported(flex, f, &soft) > 0.1
    };
    let found: Vec<(usize, &ecad_board::Footprint)> = board.footprints.iter().enumerate().filter(is_bare).collect();
    let first = found.first()?;
    let names: Vec<String> = found.iter().map(|(_, f)| f.reference().to_owned()).collect();
    let text = if found.iter().all(|(_, f)| is_tail(f)) {
        format!("{} {} pushed into a socket and needs a stiffener behind, so that it is thick enough", listed(&names), is_or_are(names.len()))
    } else {
        format!("{} {} on film without a stiffener. The joints crack when it bends", listed(&names), is_or_are(names.len()))
    };
    let nodes = found.iter().map(|(_, f)| f.node).collect();
    let all = found.iter().map(|(i, _)| *i).collect();
    Some(fault(Kind::Bare, Severity::Warning, text, first.1.transform.translate, nodes).with(Repair::Stiffen(all)))
}

fn stiffeners(board: &Board, flex: &Flex, out: &mut Vec<Fault>) {
    let soft = flex.soft();
    for s in &flex.stiffeners {
        let name = s.name();
        let mut say = |severity, text, more: Vec<NodeId>| {
            let nodes = [s.node].into_iter().chain(more).collect();
            out.push(fault(Kind::Stiffener, severity, text, center(&s.drawn), nodes));
        };
        if s.area.is_empty() {
            say(Severity::Warning, format!("{name} lies beside the board"), Vec::new());
            continue;
        }
        if size(&cut(&s.area, &soft)) < NOTHING {
            say(Severity::Warning, format!("{name} is on the rigid part, where it does nothing"), Vec::new());
        }
        let is_covered = |p: &ecad_board::Pad| {
            p.drill.is_none() && p.layers.contains(s.side) && s.area.contains(p.position)
        };
        let covered: Vec<&ecad_board::Footprint> = board.footprints.iter().filter(|f| f.pads.iter().any(is_covered)).collect();
        if !covered.is_empty() {
            let names: Vec<String> = covered.iter().map(|f| f.reference().to_owned()).collect();
            let side = if s.side == Layer::B_CU { "back" } else { "front" };
            let text = format!("{name} covers pads of {} on the {side}", listed(&names));
            say(Severity::Error, text, covered.iter().map(|f| f.node).collect());
        }
        for b in &flex.bends {
            let on = cut(&s.area, &PolySet::from(b.strip()));
            if size(&on) > NOTHING {
                say(Severity::Error, format!("{name} lies on {}, which can't bend with it", b.name()), vec![b.node]);
                continue;
            }
            let mut near = PolySet::from(b.strip());
            near.inflate(STIFFENER_FROM_BEND - 5_000, Corners::AllowAcute, 5_000);
            if size(&cut(&s.area, &near)) > NOTHING {
                let text = format!("{name} is less than {} mm from {}, so the board bends sharply at its edge", mm(STIFFENER_FROM_BEND), b.name());
                say(Severity::Warning, text, vec![b.node]);
            }
        }
    }
}

/// Film tears where its outline has a sharp corner on the inside.
fn corners(flex: &Flex) -> Option<Fault> {
    /// A turn of less than this belongs to a round corner, in degrees.
    const ROUND: f64 = 30.0;
    /// So far from rigid parts and stiffeners nothing holds the film together.
    const HELD: Nm = MM / 4;
    let mut held = flex.rigid();
    flex.stiffeners.iter().for_each(|s| held.append(s.area.clone()));
    let mut found: Vec<Pt> = Vec::new();
    for p in &flex.board.polygons {
        for (i, ring) in p.rings().enumerate() {
            // Seen along the ring, the board is on one side of it, and around a hole on the other.
            let side = if (ecad_poly::ring_area(ring) > 0.0) == (i == 0) { 1.0 } else { -1.0 };
            for k in 0..ring.len() {
                let at = ring[k];
                let (from, to) = (ring[(k + ring.len() - 1) % ring.len()], ring[(k + 1) % ring.len()]);
                let (a, b) = ((at - from).vec(), (to - at).vec());
                let turn = side * a.cross(b).atan2(a.dot(b)).to_degrees();
                if turn < -ROUND && !is_near(&held, at, HELD) {
                    found.push(at);
                }
            }
        }
    }
    let first = *found.first()?;
    let (has, them) = if found.len() == 1 { ("has a sharp corner on the inside", "it") } else { ("has sharp corners on the inside", "them") };
    let text = format!("The film {has} of its outline, where it tears. Round {them} with 1.5 mm or more");
    Some(fault(Kind::Corner, Severity::Warning, text, first, Vec::new()))
}
