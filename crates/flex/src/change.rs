//! Changes what a board says about its flexible parts.

use crate::flex::{Area, Bend, ERROR, Flex, NOTHING, Stiffener, copper, cut, less, size, strip};
use crate::limits::{FROM_EDGE_COPPER, FROM_EDGE_HOLES};
use crate::names::{Free, Material, Meaning, Way, write};
use crate::stacks::{Film, STIFF, all_film, part_film};
use ecad_board::{Board, Edit, EditError, Footprint, Geometry, Keepout, Layer, LayerSet, PadKind};
use ecad_draft::KeepOut;
use ecad_edit::values::quoted;
use ecad_geom::{Angle, MM, Nm, Pt, Rect, Vec2, format_mm, pt};
use ecad_poly::{Corners, PolySet, Ring, Segment, edges};
use ecad_sexpr::NodeId;

/// A line for a bend goes on so far beyond the board.
const BEYOND: Nm = MM / 2;
/// A stiffener reaches so far around a part.
const AROUND_PART: Nm = MM;
/// How thick the end of a flexible board has to be that is pushed into a socket.
const IN_SOCKET: Nm = 300_000;

/// A change that is known to work, for [`Board::edit`].
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// For the list of what can be taken back.
    pub label: &'static str,
    /// The list of materials and how thick the board is with it, if that changes.
    pub stack: Option<(String, Nm)>,
    pub(crate) steps: Vec<Step>,
}

#[derive(Clone, Debug)]
pub(crate) enum Step {
    Remove(NodeId),
    Add(KeepOut),
    Name(NodeId, String),
    Shape(NodeId, Ring),
    Layers(NodeId, Vec<Layer>),
}

impl Step {
    fn apply(&self, e: &mut Edit) -> Result<Option<NodeId>, EditError> {
        match self {
            Step::Remove(node) => e.delete(&[*node])?,
            Step::Add(area) => {
                let text = area.text(|l| e.layer_name(l));
                return e.add(&text).map(Some);
            }
            Step::Layers(node, layers) => e.set_layers(*node, layers)?,
            Step::Name(node, name) => e.change(*node, |doc| {
                match doc.find(*node, "name").and_then(|n| doc.arg(n, 0)) {
                    Some(old) => doc.set_str(old, name),
                    None => {
                        let new = doc.new_from_text(&format!("(name {})", quoted(name)))?;
                        doc.append(*node, new);
                    }
                }
                Ok::<_, EditError>(())
            })??,
            Step::Shape(node, ring) => e.change(*node, |doc| {
                let points: Vec<String> = ring.iter().map(|p| format!("(xy {} {})", format_mm(p.x), format_mm(p.y))).collect();
                let new = doc.new_from_text(&format!("(polygon (pts {}))", points.join(" ")))?;
                doc.remove_where(*node, |doc, n| doc.head(n) == Some("polygon"));
                doc.append(*node, new);
                Ok::<_, EditError>(())
            })??,
        }
        Ok(None)
    }
}

impl Plan {
    /// Does it, and brings what follows from it up to date. Gives what was added.
    pub fn apply(&self, e: &mut Edit) -> Result<Vec<NodeId>, EditError> {
        if let Some((text, thickness)) = &self.stack {
            e.set_stackup(text, *thickness)?;
        }
        let mut added = Vec::new();
        for s in &self.steps {
            added.extend(s.apply(e)?);
        }
        settle(e)?;
        Ok(added)
    }
}

/// An area that forbids nothing only says something.
const NOTHING_FORBIDDEN: Keepout = Keepout { tracks: false, vias: false, pads: false, copper: false, footprints: false };
const ALL_FORBIDDEN: Keepout = Keepout { tracks: true, vias: true, pads: true, copper: true, footprints: true };
/// Only tracks and copper go over a bend.
const ON_BEND: Keepout = Keepout { tracks: false, copper: false, ..ALL_FORBIDDEN };

impl Free {
    fn from_rigid(self) -> Nm {
        match self {
            Free::Vias => FROM_EDGE_HOLES,
            Free::Copper => FROM_EDGE_COPPER,
        }
    }

    fn forbids(self) -> Keepout {
        match self {
            Free::Vias => Keepout { vias: true, ..NOTHING_FORBIDDEN },
            Free::Copper => Keepout { tracks: true, copper: true, ..NOTHING_FORBIDDEN },
        }
    }
}

/// What lies around the place where an area goes over into the rigid board, on both sides of it.
fn band(flex: &Flex, area: &Area, far: Nm) -> PolySet {
    let grown = |a: &PolySet| {
        let mut out = a.clone();
        out.inflate(far, Corners::ChamferAcute, ERROR);
        out
    };
    let rigid = flex.rigid();
    if area.area.is_empty() || rigid.is_empty() {
        return PolySet::new();
    }
    let mut out = cut(&cut(&grown(&area.area), &grown(&rigid)), &flex.board);
    out.polygons.retain(|p| size(&PolySet::from(p.clone())) > NOTHING);
    // Around an area in the middle of the board it is a ring, and the file knows only outlines.
    out.fracture();
    out
}

/// The rings of the areas that have to be there now, with their layers.
fn edges_for(flex: &Flex, layers: &[Layer]) -> Vec<(u32, Free, LayerSet, PolySet)> {
    let mut out = Vec::new();
    for a in flex.areas.iter().filter(|a| a.node.is_some()) {
        let ends: LayerSet = layers.iter().copied().filter(|l| !a.kept.contains(l)).collect();
        for free in Free::ALL {
            let on = if free == Free::Vias { layers.iter().copied().collect() } else { ends };
            if !on.is_empty() {
                out.push((a.number, free, on, band(flex, a, free.from_rigid())));
            }
        }
    }
    out
}

/// Whether two shapes are the same but for rounding.
fn is_same(a: &PolySet, b: &PolySet) -> bool {
    let mut both = a.clone();
    both.xor(b);
    size(&both) < NOTHING.max(size(a) * 1e-5)
}

fn is_strip(drawn: &Ring, wanted: &Ring) -> bool {
    drawn.len() == wanted.len() && wanted.iter().all(|w| drawn.iter().any(|d| (*d - *w).vec().length() < 2_000.0))
}

/// What does not go together any more with the rest, as somebody moved an area or changed its name.
fn due(board: &Board) -> Vec<Step> {
    let flex = Flex::of(board);
    let mut out = Vec::new();
    if flex.is_none() {
        return out;
    }
    // Copies come with the same number.
    let mut twice = |items: Vec<(NodeId, u32, Meaning)>| {
        let mut used: Vec<u32> = Vec::new();
        for (node, number, meaning) in items {
            let next = if used.contains(&number) { Flex::free_number(used.iter().copied()) } else { number };
            if next != number {
                out.push(Step::Name(node, write(next, &meaning)));
            }
            used.push(next);
        }
    };
    twice(flex.areas.iter().filter_map(|a| Some((a.node?, a.number, Meaning::Area))).collect());
    twice(flex.bends.iter().map(|b| (b.node, b.number, Meaning::Bend(b.way))).collect());
    twice(flex.stiffeners.iter().map(|s| (s.node, s.number, Meaning::Stiffener(s.material, s.thickness))).collect());
    if !out.is_empty() {
        // The rest goes by the numbers, so it waits until those are right.
        return out;
    }
    for b in &flex.bends {
        let wanted = b.strip();
        if !is_strip(&b.drawn, &wanted) {
            out.push(Step::Shape(b.node, wanted));
        }
    }
    let layers = copper(board);
    let wanted = edges_for(&flex, &layers);
    for (number, free, on, shape) in &wanted {
        let own = || flex.edges.iter().filter(|e| (e.number, e.free) == (*number, *free));
        let mut drawn = PolySet::new();
        own().for_each(|e| drawn.append(e.drawn.clone()));
        if own().all(|e| e.layers == *on) && is_same(&drawn, shape) && own().count() == shape.polygons.len() {
            continue;
        }
        out.extend(own().map(|e| Step::Remove(e.node)));
        for p in &shape.polygons {
            out.push(Step::Add(KeepOut {
                corners: p.outline.clone(),
                layers: on.iter().collect(),
                no: free.forbids(),
                name: write(*number, &Meaning::Edge(*free)),
            }));
        }
    }
    let is_wanted = |e: &crate::flex::Edge| wanted.iter().any(|w| (w.0, w.1) == (e.number, e.free));
    out.extend(flex.edges.iter().filter(|e| !is_wanted(e)).map(|e| Step::Remove(e.node)));
    out
}

/// Whether [`settle`] has something to do.
pub fn is_unsettled(board: &Board) -> bool {
    !due(board).is_empty()
}

/// Brings up to date what follows from the rest: the width of each bend, what stays free around flexible areas, and
/// numbers that are there twice. Tells whether it changed anything.
pub fn settle(e: &mut Edit) -> Result<bool, EditError> {
    let mut has_changed = false;
    // Numbers first, then what goes by them.
    for _ in 0..2 {
        let steps = due(e.refresh());
        for s in &steps {
            s.apply(e)?;
            has_changed = true;
        }
    }
    Ok(has_changed)
}

fn corners_say_area(corners: &[Pt]) -> Result<Ring, String> {
    let mut ring = match corners {
        &[a, b] => vec![a, pt(b.x, a.y), b, pt(a.x, b.y)],
        _ => corners.to_vec(),
    };
    ring.dedup();
    if ring.len() < 3 || size(&PolySet::from(ring.clone())) < 0.01 {
        return Err("Name two corners across from each other, or all of them".to_owned());
    }
    Ok(ring)
}

/// The layers that usually go on where a board becomes flexible: the two in the middle.
pub fn usual_layers(board: &Board) -> Vec<Layer> {
    let all = copper(board);
    let middle = all.len() / 2;
    all[middle.saturating_sub(1)..(middle + 1).min(all.len())].to_vec()
}

/// Makes an area flexible: only these copper layers go on through it. The insulation between them becomes film if it
/// is none.
pub fn add_area(board: &Board, corners: &[Pt], kept: &[Layer]) -> Result<Plan, String> {
    let ring = corners_say_area(corners)?;
    let flex = Flex::of(board);
    let all = copper(board);
    if all.len() < 3 && !flex.is_whole {
        return Err("A board with two layers is flexible all over or not at all. Make all of it flexible and put stiffeners \
                    where it has to be rigid, or give it four layers"
            .to_owned());
    }
    let on: LayerSet = kept.iter().copied().collect();
    if on.is_empty() {
        return Err("At least one copper layer has to go on".to_owned());
    }
    let shape = PolySet::from(ring.clone());
    let outline = ecad_shape::closed::board_area(board, ERROR);
    if !outline.is_good {
        return Err("The board needs a closed outline first".to_owned());
    }
    if size(&cut(&shape, &outline.area)) < NOTHING {
        return Err("Nothing of the board is there".to_owned());
    }
    if let Some(other) = flex.areas.iter().find(|a| a.node.is_some() && size(&cut(&a.area, &shape)) > NOTHING) {
        return Err(format!("{} is there already", other.name()));
    }
    let ends: Vec<Layer> = all.iter().copied().filter(|l| !on.contains(*l)).collect();
    let is_film = flex.is_whole || crate::Layup::new(&flex.sheets, board.thickness, kept).is_some_and(|l| l.is_film);
    let stack = if is_film || on.len() == 1 && all.len() == 1 { None } else { Some(part_film(board, on)?) };
    let number = Flex::free_number(flex.areas.iter().map(|a| a.number));
    let (layers, no) = if ends.is_empty() { (all, NOTHING_FORBIDDEN) } else { (ends, ALL_FORBIDDEN) };
    let area = KeepOut { corners: ring, layers, no, name: write(number, &Meaning::Area) };
    Ok(Plan { label: "Flexible area", stack, steps: vec![Step::Add(area)] })
}

/// Lets other copper layers go on through a flexible area.
pub fn set_area(board: &Board, flex: &Flex, area: &Area, kept: &[Layer]) -> Result<Plan, String> {
    let node = area.node.ok_or("The whole board is flexible, with all its layers")?;
    let on: LayerSet = kept.iter().copied().collect();
    if on.is_empty() {
        return Err("At least one copper layer has to go on".to_owned());
    }
    let ends: Vec<Layer> = copper(board).into_iter().filter(|l| !on.contains(*l)).collect();
    if ends.is_empty() {
        return Err("At least one copper layer has to end there, or the board stays as thick as it is".to_owned());
    }
    let is_film = flex.is_whole || crate::Layup::new(&flex.sheets, board.thickness, kept).is_some_and(|l| l.is_film);
    let stack = if is_film || on.len() == 1 { None } else { Some(part_film(board, on)?) };
    Ok(Plan { label: "Layers of a flexible part", stack, steps: vec![Step::Layers(node, ends)] })
}

/// Makes the whole board flexible.
pub fn make_whole(board: &Board, film: Film) -> Plan {
    Plan { label: "Flexible board", stack: Some(all_film(board, film)), steps: Vec::new() }
}

/// Where a line from a point meets the end of an area, and whether the board ends there too.
fn hit(flex: &Flex, area: &PolySet, from: Vec2, way: Vec2) -> Option<(f64, bool)> {
    let mut best = f64::INFINITY;
    for Segment { a, b } in area.rings().flat_map(|r| edges(r)) {
        let (side, to) = (b.vec() - a.vec(), a.vec() - from);
        let turn = way.cross(side);
        if turn.abs() < 1e-9 {
            continue;
        }
        let (far, on) = (to.cross(side) / turn, to.cross(way) / turn);
        if far > 0.0 && (-1e-9..=1.0 + 1e-9).contains(&on) {
            best = best.min(far);
        }
    }
    let beyond = (from + way.scaled(best + 20_000.0)).round();
    best.is_finite().then(|| (best, !flex.board.contains(beyond)))
}

/// The line through a point from one edge of the board to the other, if no rigid part comes before.
fn chord(flex: &Flex, area: &PolySet, at: Vec2, way: Vec2) -> Option<[Vec2; 2]> {
    let (ahead, is_end) = hit(flex, area, at, way)?;
    let (back, is_start) = hit(flex, area, at, way.scaled(-1.0))?;
    (is_end && is_start).then(|| [at - way.scaled(back), at + way.scaled(ahead)])
}

/// Makes a line longer until the strip around it ends beside the board.
fn beyond(flex: &Flex, line: [Vec2; 2], width: Nm) -> [Pt; 2] {
    let way = line[1] - line[0];
    let way = way.scaled(1.0 / way.length().max(1.0));
    let end = |at: Vec2, way: Vec2| {
        let is_on_board = |far: f64| {
            let line = [far, far + 20_000.0].map(|f| (at + way.scaled(f)).round());
            size(&cut(&PolySet::from(strip(line, width)), &flex.board)) > NOTHING / 10.0
        };
        // An edge at a slant needs more than the half width, but not without end.
        let step = f64::from(MM / 4);
        let steps = (f64::from(width) * 2.0 / step) as usize + 1;
        let far = (0..=steps).map(|i| i as f64 * step).find(|f| !is_on_board(*f)).unwrap_or(0.0);
        (at + way.scaled(far + f64::from(BEYOND))).round()
    };
    [end(line[0], way.scaled(-1.0)), end(line[1], way)]
}

/// The way over the flexible part at a point: straight across where it is narrowest, or along `way` if that is given.
/// Gives the line for a bend, which goes on a little beyond the board. `None` if a rigid part is in the way.
pub fn across(flex: &Flex, at: Pt, way: Option<Vec2>, bend: &Way) -> Option<[Pt; 2]> {
    let i = flex.areas.iter().position(|a| a.area.contains(at))?;
    let area = &flex.areas[i].area;
    let line = match way {
        Some(w) => chord(flex, area, at.vec(), w.scaled(1.0 / w.length().max(1.0)))?,
        None => {
            let along = |degrees: f64| chord(flex, area, at.vec(), Vec2::new(1.0, 0.0).rotated(Angle(degrees)));
            let long = |l: &[Vec2; 2]| (l[1] - l[0]).length();
            // Straight ways win over others that are hardly shorter.
            let straight = |d: i32| if d % 90 == 0 { 0.97 } else if d % 45 == 0 { 0.985 } else { 1.0 };
            let all = (0..180).filter_map(|d| Some((d, along(f64::from(d))?)));
            all.min_by(|a, b| (long(&a.1) * straight(a.0)).total_cmp(&(long(&b.1) * straight(b.0))))?.1
        }
    };
    Some(beyond(flex, line, flex.sizes(Some(i), bend).1))
}

/// Adds a bend along a line, which has to go over the whole flexible part, see [`across`].
pub fn add_bend(board: &Board, line: [Pt; 2], way: Way) -> Result<Plan, String> {
    let flex = Flex::of(board);
    let layers = copper(board);
    if flex.areas.is_empty() {
        return Err("Nothing of this board is flexible yet".to_owned());
    }
    if line[0].distance(line[1]) < 1e5 {
        return Err("A bend needs a line across the flexible part".to_owned());
    }
    let Some(area) = flex.area_of(&strip(line, MM / 10)) else {
        return Err("The board is not flexible there".to_owned());
    };
    let (radius, width) = flex.sizes(Some(area), &way);
    let number = Flex::free_number(flex.bends.iter().map(|b| b.number));
    // The radius is written down, so that it stays when the layers change.
    let name = write(number, &Meaning::Bend(Way { radius: Some(radius), ..way }));
    let area = KeepOut { corners: strip(line, width), layers, no: ON_BEND, name };
    Ok(Plan { label: "Bend", stack: None, steps: vec![Step::Add(area)] })
}

/// Changes how a bend is made. Its line stays.
pub fn set_bend(flex: &Flex, bend: &Bend, way: Way) -> Plan {
    let (radius, width) = flex.sizes(bend.area, &way);
    let name = write(bend.number, &Meaning::Bend(Way { radius: Some(radius), ..way }));
    let steps = vec![Step::Name(bend.node, name), Step::Shape(bend.node, strip(bend.line, width))];
    Plan { label: "Change a bend", stack: None, steps }
}

/// Adds a stiffener on a side, `F.Cu` or `B.Cu`.
pub fn add_stiffener(board: &Board, corners: &[Pt], side: Layer, material: Material, thickness: Nm) -> Result<Plan, String> {
    let corners = corners_say_area(corners)?;
    if thickness <= 0 {
        return Err("A stiffener has to be thicker than nothing".to_owned());
    }
    let flex = Flex::of(board);
    let number = Flex::free_number(flex.stiffeners.iter().map(|s| s.number));
    let name = write(number, &Meaning::Stiffener(material, thickness));
    let area = KeepOut { corners, layers: vec![side], no: NOTHING_FORBIDDEN, name };
    Ok(Plan { label: "Stiffener", stack: None, steps: vec![Step::Add(area)] })
}

/// Changes what a stiffener is made of, and the side that it is on.
pub fn set_stiffener(s: &Stiffener, side: Layer, material: Material, thickness: Nm) -> Plan {
    let mut steps = vec![Step::Name(s.node, write(s.number, &Meaning::Stiffener(material, thickness)))];
    if side != s.side {
        steps.push(Step::Layers(s.node, vec![side]));
    }
    Plan { label: "Change a stiffener", stack: None, steps }
}

/// Points that a drawing lies between.
fn ends(g: &Geometry) -> Vec<Pt> {
    let corners = |r: Rect| vec![r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)];
    match g {
        Geometry::Line(a, b) => vec![*a, *b],
        Geometry::Rect { a, b, angle, .. } => {
            let d = *b - *a;
            let far = [(0, 0), (d.x, 0), (d.x, d.y), (0, d.y)];
            far.map(|(x, y)| (a.vec() + pt(x, y).vec().rotated(*angle)).round()).to_vec()
        }
        Geometry::Circle { center, radius } => corners(Rect::of([*center]).grown(*radius)),
        Geometry::Arc(a) => corners(a.bounds()),
        Geometry::Polygon(c) => c.flat(f64::from(ERROR)),
        Geometry::Bezier(p) => p.to_vec(),
        Geometry::Ellipse { center, major, minor, .. } => corners(Rect::of([*center]).grown(*major.max(minor))),
    }
}

/// The corners of a part with some room around it, turned as the part is.
fn around(f: &Footprint, room: Nm) -> Option<Ring> {
    let turn = f.transform.rotate;
    let flat = |p: Pt| (p - f.transform.translate).vec().rotated(Angle(-turn.0)).round();
    let (side, body) = if f.side == Layer::B_CU { (Layer::B_COURTYARD, Layer::B_FAB) } else { (Layer::F_COURTYARD, Layer::F_FAB) };
    let yard = ecad_shape::closed::courtyard(f, side).area;
    let mut all = Rect::of(yard.rings().flatten().map(|p| flat(*p)));
    if all.is_empty() {
        let drawn = f.shapes.iter().filter(|s| s.layers.contains(body)).flat_map(|s| ends(&s.geometry));
        drawn.for_each(|p| all.add(flat(p)));
    }
    for p in &f.pads {
        let size = p.stack.on(f.side).size;
        let half = Vec2::new(f64::from(size.x) / 2.0, f64::from(size.y) / 2.0);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let corner = Vec2::new(half.x * x, half.y * y).rotated(p.angle);
            all.add(flat((p.position.vec() + corner).round()));
        }
    }
    if all.is_empty() {
        return None;
    }
    let r = all.grown(room);
    let corners = [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)];
    Some(corners.map(|p| (p.vec().rotated(turn) + f.transform.translate.vec()).round()).to_vec())
}

/// Whether a footprint is the end of the board itself, which is pushed into a socket.
pub(crate) fn is_tail(f: &Footprint) -> bool {
    f.pads.len() > 1 && f.pads.iter().all(|p| p.kind == PadKind::Connector)
}

/// Puts a stiffener under a part: behind it, or on its own side if its pins go through the board, as they are soldered
/// on the other one.
pub fn stiffen(board: &Board, footprint: usize) -> Result<Plan, String> {
    let f = board.footprints.get(footprint).ok_or("There is no such part")?;
    let corners = around(f, AROUND_PART).ok_or(format!("{} has no pads", f.reference()))?;
    let has_pins = f.pads.iter().any(|p| p.kind == PadKind::ThroughHole);
    let other = if f.side == Layer::F_CU { Layer::B_CU } else { Layer::F_CU };
    let side = if has_pins { f.side } else { other };
    let (mut material, mut thickness) = (Material::Fr4, STIFF);
    if is_tail(f) {
        let flex = Flex::of(board);
        let own = flex.areas.iter().find(|a| a.area.contains(f.transform.translate)).or(flex.areas.first());
        let own = own.and_then(|a| a.layup.as_ref()).map_or(0, |l| l.thickness);
        material = Material::Polyimide;
        let off = |t: &&Nm| (own + **t - IN_SOCKET).abs();
        thickness = *material.sizes().iter().min_by_key(off).unwrap_or(&STIFF);
    }
    add_stiffener(board, &corners, side, material, thickness)
}

/// Takes out areas, bends and stiffeners.
pub fn remove(nodes: &[NodeId]) -> Plan {
    Plan { label: "Take out", stack: None, steps: nodes.iter().map(|n| Step::Remove(*n)).collect() }
}

/// What is not yet stiff under a part, for [`crate::check`].
pub(crate) fn unsupported(flex: &Flex, f: &Footprint, soft: &PolySet) -> f64 {
    let Some(ring) = around(f, 0) else { return 0.0 };
    let all = cut(&PolySet::from(ring), soft);
    let mut stiff = PolySet::new();
    flex.stiffeners.iter().for_each(|s| stiff.append(s.area.clone()));
    stiff.simplify();
    let whole = size(&all);
    if whole < NOTHING { 0.0 } else { size(&less(&all, &stiff)) / whole }
}

/// Puts stiffeners under several parts. Those that touch become one.
pub(crate) fn stiffen_all(board: &Board, footprints: &[usize]) -> Result<Plan, String> {
    let mut groups: Vec<((Layer, Material, Nm), PolySet)> = Vec::new();
    for &f in footprints {
        for s in stiffen(board, f)?.steps {
            let Step::Add(area) = s else { continue };
            let Some((_, Meaning::Stiffener(material, thickness))) = crate::names::read(&area.name) else { continue };
            let key = (area.layers[0], material, thickness);
            match groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.1.push(area.corners),
                None => groups.push((key, PolySet::from(area.corners))),
            }
        }
    }
    let mut plan = Plan { label: "Stiffeners", ..Plan::default() };
    let mut number = Flex::free_number(Flex::of(board).stiffeners.iter().map(|s| s.number));
    for ((side, material, thickness), mut shape) in groups {
        shape.simplify();
        for p in shape.polygons {
            let name = write(number, &Meaning::Stiffener(material, thickness));
            plan.steps.push(Step::Add(KeepOut { corners: p.outline, layers: vec![side], no: NOTHING_FORBIDDEN, name }));
            number += 1;
        }
    }
    Ok(plan)
}
