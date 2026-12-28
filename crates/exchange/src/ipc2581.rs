//! IPC-2581, revision C: one XML file for the board house and for assembly.

use crate::design::{Design, P2, Package, Run, flat, flashes, middle, mm};
use crate::xml::Xml;
use ecad_board::{Layer, PadKind};
use ecad_fab::gerber::seen::{Flash, Object, Path, Purpose, Shape, What};
use ecad_fab::gerber::stackup::Level;
use ecad_fab::{DrillTool, Job};
use ecad_geom::{Nm, Pt};
use ecad_poly::{PolySet, Polygon, Ring};
use std::collections::{BTreeMap, HashMap, HashSet};

const STEP: &str = "board";
const BOM: &str = "parts";
const STACK: &str = "stackup";

/// Lengths are written to a nanometre, without zeros at the end.
fn number(v: f64) -> String {
    let text = format!("{v:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

fn length(v: Nm) -> String {
    number(mm(v))
}

/// Degrees from 0 on, never 360.
fn degrees(v: f64) -> String {
    let text = number((v.rem_euclid(360.0) * 1e4).round() / 1e4);
    if text == "360" { "0".to_owned() } else { text }
}

/// Shapes that are used again and again, each once and with a name.
#[derive(Default)]
struct Shapes {
    names: HashMap<String, String>,
    /// Their descriptions in the order of first use.
    list: Vec<(String, Xml)>,
}

impl Shapes {
    fn name(&mut self, shape: &Shape) -> String {
        let mut x = Xml::default();
        let size = |p: &Pt| [length(p.x), length(p.y)];
        match shape {
            Shape::Circle(d) => x.leaf("Circle", &[("diameter", &length(*d))]),
            Shape::Oval(p) => {
                let [w, h] = size(p);
                x.leaf("Oval", &[("width", &w), ("height", &h)]);
            }
            Shape::RoundRect(p, r) if *r > 0 => {
                let ([w, h], r) = (size(p), length((*r).min(p.x / 2).min(p.y / 2)));
                let corners = ["upperRight", "upperLeft", "lowerLeft", "lowerRight"].map(|c| (c, "true"));
                let sizes = [("width", w.as_str()), ("height", &h), ("radius", &r)];
                x.leaf("RectRound", &[&sizes[..], &corners[..]].concat());
            }
            Shape::Rect(p) | Shape::RoundRect(p, _) => {
                let [w, h] = size(p);
                x.leaf("RectCenter", &[("width", &w), ("height", &h)]);
            }
            Shape::Diamond(d) => {
                let r = d / 2;
                let corners = [(r, 0), (0, r), (-r, 0), (0, -r)].map(|(x, y)| Pt { x, y });
                contour(&mut x, &Polygon::new(corners.to_vec()));
            }
            Shape::Outline(corners) => contour(&mut x, &Polygon::new(corners.clone())),
        }
        let next = self.names.len() + 1;
        let name = self.names.entry(x.text().to_owned()).or_insert_with(|| format!("SHAPE_{next}"));
        if self.list.len() < next && *name == format!("SHAPE_{next}") {
            self.list.push((name.clone(), x));
        }
        name.clone()
    }
}

fn ring(x: &mut Xml, name: &'static str, ring: &Ring) {
    let Some(first) = ring.first() else { return };
    x.open(name, &[]);
    let [a, b] = flat(*first).map(number);
    x.leaf("PolyBegin", &[("x", &a), ("y", &b)]);
    for p in ring.iter().skip(1).chain([first]) {
        let [a, b] = flat(*p).map(number);
        x.leaf("PolyStepSegment", &[("x", &a), ("y", &b)]);
    }
    x.close();
}

fn contour(x: &mut Xml, p: &Polygon) {
    x.open("Contour", &[]);
    ring(x, "Polygon", &p.outline);
    p.holes.iter().for_each(|h| ring(x, "Cutout", h));
    x.close();
}

fn steps(x: &mut Xml, path: &Path) {
    let [a, b] = flat(path.start).map(number);
    x.leaf("PolyBegin", &[("x", &a), ("y", &b)]);
    for s in &path.steps {
        let [a, b] = flat(s.to).map(number);
        match s.arc {
            None => x.leaf("PolyStepSegment", &[("x", &a), ("y", &b)]),
            Some((center, clockwise)) => {
                let [p, q] = flat(center).map(number);
                let way = clockwise.to_string();
                let ends = [("x", &*a), ("y", &b), ("centerX", &p), ("centerY", &q), ("clockwise", &way)];
                x.leaf("PolyStepCurve", &ends);
            }
        }
    }
}

fn place(x: &mut Xml, p: P2) {
    let [a, b] = p.map(number);
    x.leaf("Location", &[("x", &a), ("y", &b)]);
}

fn turned(x: &mut Xml, turn: f64) {
    let turn = degrees(turn);
    if turn != "0" {
        x.leaf("Xform", &[("rotation", &turn)]);
    }
}

fn shape(x: &mut Xml, shapes: &mut Shapes, f: &Flash) {
    x.leaf("StandardPrimitiveRef", &[("id", &shapes.name(&f.shape))]);
}

/// The file for a board. Its nets have to be settled, as for all other factory files.
pub fn ipc2581(job: &Job) -> ecad_fab::File {
    let design = Design::new(job.board);
    // Written first, as the head lists what they use.
    let mut shapes = Shapes::default();
    let mut step = Xml::default();
    write_step(&mut step, &design, &mut shapes);

    let mut x = Xml::file();
    x.open(
        "IPC-2581",
        &[
            ("revision", "C"),
            ("xmlns", "http://webstds.ipc.org/2581"),
            ("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"),
        ],
    );
    let dielectrics = dielectrics(&design);
    content(&mut x, &design, &dielectrics, shapes);
    heads(&mut x, job, &design);
    let has_parts = bom(&mut x, &design);
    debug_assert_eq!(has_parts, !design.parts.is_empty());
    x.open("Ecad", &[("name", "design")]);
    specs(&mut x, &design, &dielectrics);
    x.open("CadData", &[]);
    layers(&mut x, &design, &dielectrics);
    x.add(&step);
    x.close();
    x.close();
    x.close();
    ecad_fab::File { name: format!("{}-ipc2581.xml", job.name), text: x.finish() }
}

/// Names for the sheets between the copper layers, each with its place among the levels.
fn dielectrics(d: &Design) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut taken: HashSet<String> = d.layers.iter().map(|(_, n)| n.clone()).collect();
    for (i, level) in d.stack.levels.iter().enumerate().filter(|(_, l)| l.layer.is_none()) {
        for sheet in 0..level.sheets.len() {
            let wanted = format!("DIELECTRIC_{}", out.len() + 1);
            out.push((i, sheet, crate::design::unique(&wanted, &mut taken)));
        }
    }
    out
}

fn content(x: &mut Xml, d: &Design, between: &[(usize, usize, String)], shapes: Shapes) {
    x.open("Content", &[("roleRef", "owner")]);
    x.leaf("FunctionMode", &[("mode", "USERDEF")]);
    x.leaf("StepRef", &[("name", STEP)]);
    let own = d.layers.iter().map(|(_, n)| n).chain(d.runs.iter().map(|r| &r.name));
    for name in own.chain(between.iter().map(|b| &b.2)) {
        x.leaf("LayerRef", &[("name", name)]);
    }
    if !d.parts.is_empty() {
        x.leaf("BomRef", &[("name", BOM)]);
    }
    x.open("DictionaryStandard", &[("units", "MILLIMETER")]);
    for (name, shape) in &shapes.list {
        x.open("EntryStandard", &[("id", name)]);
        x.add(shape);
        x.close();
    }
    x.close();
    x.close();
}

fn heads(x: &mut Xml, job: &Job, d: &Design) {
    let company = d.title("COMPANY");
    let company = if company.is_empty() { "UNKNOWN" } else { &company };
    x.open("LogisticHeader", &[]);
    x.leaf("Role", &[("id", "owner"), ("roleFunction", "OWNER")]);
    x.leaf("Enterprise", &[("id", "owner"), ("name", company), ("code", "UNKNOWN")]);
    x.leaf("Person", &[("name", "UNKNOWN"), ("enterpriseRef", "owner"), ("roleRef", "owner")]);
    x.close();
    let (time, program, version) = (&*job.stamp.time, &*job.stamp.program, &*job.stamp.version);
    let record = [("number", "1"), ("origination", time), ("software", program), ("lastChange", time)];
    x.open("HistoryRecord", &record);
    x.open("FileRevision", &[("fileRevisionId", "1"), ("comment", "")]);
    x.open("SoftwarePackage", &[("name", program), ("vendor", program), ("revision", version)]);
    x.leaf("Certification", &[("certificationStatus", "SELFTEST")]);
    x.close();
    x.close();
    x.close();
}

/// Every part, those that are the same in one line. `false` if there is none.
fn bom(x: &mut Xml, d: &Design) -> bool {
    if d.parts.is_empty() {
        return false;
    }
    let revision = d.title("REVISION");
    let board = d.title("TITLE");
    x.open("Bom", &[("name", BOM)]);
    let board = if board.is_empty() { STEP } else { &board };
    let revision = if revision.is_empty() { "1" } else { &revision };
    x.open("BomHeader", &[("assembly", board), ("revision", revision)]);
    x.leaf("StepRef", &[("name", STEP)]);
    x.close();
    for (number, parts) in &lines(d) {
        let fitted = parts.iter().filter(|i| is_fitted(d, **i)).count().to_string();
        let one = &d.parts[parts[0]];
        let f = one.footprint;
        let is_drawn = f.pads.iter().all(|p| p.kind == PadKind::Mechanical);
        let category = if is_drawn { "MECHANICAL" } else { "ELECTRICAL" };
        let pins = d.packages[one.package].pins.len().to_string();
        x.open(
            "BomItem",
            &[("OEMDesignNumberRef", number), ("quantity", &fitted), ("pinCount", &pins), ("category", category)],
        );
        for part in parts.iter().map(|i| &d.parts[*i]) {
            let layer = d.layer(part.footprint.side).unwrap_or_default();
            let is_fitted = (!part.footprint.has_attribute("dnp")).to_string();
            let package = &d.packages[part.package].name;
            let about = [("name", &*part.name), ("packageRef", package), ("populate", &is_fitted), ("layerRef", layer)];
            x.leaf("RefDes", &about);
        }
        x.open("Characteristics", &[("category", category)]);
        for (name, value) in facts(d, one.footprint) {
            x.leaf(
                "Textual",
                &[
                    ("definitionSource", "FALKONDA"),
                    ("textualCharacteristicName", &name),
                    ("textualCharacteristicValue", &value),
                ],
            );
        }
        x.close();
        x.close();
    }
    x.close();
    true
}

fn is_fitted(d: &Design, i: usize) -> bool {
    !d.parts[i].footprint.has_attribute("dnp")
}

/// What is known about a part: its value and its fields, such as an order number.
fn facts(d: &Design, f: &ecad_board::Footprint) -> Vec<(String, String)> {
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
fn lines(d: &Design) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    let mut known: HashMap<(usize, Vec<(String, String)>), usize> = HashMap::new();
    let mut taken = HashSet::new();
    for (i, part) in d.parts.iter().enumerate() {
        let key = (part.package, facts(d, part.footprint));
        let at = *known.entry(key).or_insert_with(|| {
            let value = ecad_scene::shown(part.footprint.value(), d.board, Some(part.footprint), "");
            let wanted = format!("{} {}", value.trim(), d.packages[part.package].name);
            out.push((crate::design::unique(&wanted, &mut taken), Vec::new()));
            out.len() - 1
        });
        out[at].1.push(i);
    }
    out
}

/// What a level is made of, by the name that the stackup refers to.
fn spec_name(layer: &str) -> String {
    format!("SPEC_{layer}")
}

fn specs(x: &mut Xml, d: &Design, between: &[(usize, usize, String)]) {
    let property = |x: &mut Xml, value: f64, unit: Option<&str>| match unit {
        Some(unit) => x.leaf("Property", &[("value", &number(value)), ("unit", unit)]),
        None => x.leaf("Property", &[("value", &number(value))]),
    };
    let material = |x: &mut Xml, level: &Level, sheet: usize| {
        let sheet = &level.sheets[sheet];
        let mut text = |what: &str, text: Option<String>| {
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                x.open("General", &[("type", "MATERIAL"), ("comment", what)]);
                x.leaf("Property", &[("text", &text)]);
                x.close();
            }
        };
        text("material", level.material(sheet));
        text("color", Some(sheet.color.clone()).filter(|c| c != "Not specified"));
        let is_copper = level.layer.is_some_and(Layer::is_copper);
        let is_insulating = !is_copper && sheet.permittivity > 1.0;
        if is_insulating {
            x.open("Dielectric", &[("type", "DIELECTRIC_CONSTANT")]);
            property(x, sheet.permittivity, None);
            x.close();
            x.open("Dielectric", &[("type", "LOSS_TANGENT")]);
            property(x, sheet.loss, None);
            x.close();
        }
    };
    x.open("CadHeader", &[("units", "MILLIMETER")]);
    for level in &d.stack.levels {
        if let Some(name) = level.layer.and_then(|l| d.layer(l)) {
            x.open("Spec", &[("name", &spec_name(name))]);
            material(x, level, 0);
            x.close();
        }
    }
    for (level, sheet, name) in between {
        x.open("Spec", &[("name", &spec_name(name))]);
        material(x, &d.stack.levels[*level], *sheet);
        x.close();
    }
    if !["", "None"].contains(&d.stack.finish.as_str()) {
        x.open("Spec", &[("name", "SURFACE_FINISH")]);
        let finish = finish(&d.stack.finish);
        x.leaf("SurfaceFinish", &[("type", finish), ("comment", &d.stack.finish)]);
        x.close();
    }
    if d.stack.controlled_impedance {
        x.open("Spec", &[("name", "IMPEDANCE")]);
        x.open("General", &[("type", "INSTRUCTION"), ("comment", "impedance")]);
        x.leaf("Property", &[("text", "Keep the thickness and material of all insulation")]);
        x.close();
        x.close();
    }
    x.close();
}

/// The standard's letters for a finish.
fn finish(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let has = |w: &str| name.contains(w);
    match () {
        () if has("enepig") => "ENEPIG-N",
        () if has("enig") => "ENIG-N",
        () if has("osp") || has("preservative") => "OSP",
        () if has("silver") => "IAg",
        () if has("immersion tin") => "ISn",
        () if has("lead free") || has("lead-free") || has("lf hal") || has("lead free hal") => "b1",
        () if has("hal") || has("hasl") => "S",
        _ => "OTHER",
    }
}

fn layers(x: &mut Xml, d: &Design, between: &[(usize, usize, String)]) {
    let has_spec = |l: Layer| d.stack.levels.iter().any(|s| s.layer == Some(l));
    for (layer, name) in &d.layers {
        let is_plane = d.board.layers.iter().any(|l| l.layer == *layer && l.kind == "power");
        let (function, side) = match *layer {
            Layer::F_SILK | Layer::B_SILK => ("SILKSCREEN", None),
            Layer::F_PASTE | Layer::B_PASTE => ("SOLDERPASTE", None),
            Layer::F_MASK | Layer::B_MASK => ("SOLDERMASK", None),
            Layer::EDGE => ("BOARD_OUTLINE", Some("ALL")),
            l if l.is_outer_copper() => ("CONDUCTOR", None),
            _ if is_plane => ("PLANE", Some("INTERNAL")),
            _ => ("CONDUCTOR", Some("INTERNAL")),
        };
        let side = side.unwrap_or(if layer.is_back() { "BOTTOM" } else { "TOP" });
        let about = [("name", &**name), ("layerFunction", function), ("side", side), ("polarity", "POSITIVE")];
        if has_spec(*layer) {
            x.open("Layer", &about);
            x.leaf("SpecRef", &[("id", &spec_name(name))]);
            x.close();
        } else {
            x.leaf("Layer", &about);
        }
    }
    for (level, _, name) in between {
        let is_prepreg = d.stack.levels[*level].kind.eq_ignore_ascii_case("prepreg");
        let function = if is_prepreg { "DIELPREG" } else { "DIELCORE" };
        let about = [("name", &**name), ("layerFunction", function), ("side", "INTERNAL"), ("polarity", "POSITIVE")];
        x.open("Layer", &about);
        x.leaf("SpecRef", &[("id", &spec_name(name))]);
        x.close();
    }
    for r in &d.runs {
        let (from, to) = (d.layer(r.run.from), d.layer(r.run.to));
        let ends = [r.run.from, r.run.to];
        let side = match () {
            () if ends.iter().all(|l| l.is_outer_copper()) => "ALL",
            () if ends.contains(&Layer::F_CU) => "TOP",
            () if ends.contains(&Layer::B_CU) => "BOTTOM",
            () => "INTERNAL",
        };
        x.open("Layer", &[("name", &r.name), ("layerFunction", "DRILL"), ("side", side), ("polarity", "POSITIVE")]);
        x.leaf("Span", &[("fromLayer", from.unwrap_or_default()), ("toLayer", to.unwrap_or_default())]);
        x.close();
    }

    // From the front to the back, with the insulation in between.
    let mut sheets: Vec<(&str, Nm)> = Vec::new();
    for (i, level) in d.stack.levels.iter().enumerate() {
        match level.layer {
            Some(Layer::F_PASTE | Layer::B_PASTE) => {}
            Some(l) => sheets.extend(d.layer(l).map(|n| (n, level.sheets.iter().map(|s| s.thickness).sum()))),
            None => {
                let own = between.iter().filter(|b| b.0 == i);
                sheets.extend(own.map(|b| (&*b.2, level.sheets[b.1].thickness)));
            }
        }
    }
    let total = length(sheets.iter().map(|s| s.1).sum());
    let none = [("tolPlus", "0"), ("tolMinus", "0")];
    let is_set = ecad_board::has_chosen_stack(&d.board.doc);
    let status = if is_set { "SPECIFIED" } else { "PROPOSED" };
    let about = [("name", STACK), ("overallThickness", &total), none[0], none[1]];
    let more = [("whereMeasured", "MASK"), ("stackupStatus", status)];
    x.open("Stackup", &[&about[..], &more[..]].concat());
    if !["", "None"].contains(&d.stack.finish.as_str()) {
        x.leaf("SpecRef", &[("id", "SURFACE_FINISH")]);
    }
    if d.stack.controlled_impedance {
        x.leaf("SpecRef", &[("id", "IMPEDANCE")]);
    }
    x.open("StackupGroup", &[("name", "all_layers"), ("thickness", &total), none[0], none[1]]);
    for (i, (name, thick)) in sheets.iter().enumerate() {
        let (thick, at) = (length(*thick), (i + 1).to_string());
        let about = [("layerOrGroupRef", *name), ("thickness", &thick), none[0], none[1], ("sequence", &at)];
        x.open("StackupLayer", &about);
        x.leaf("SpecRef", &[("id", &spec_name(name))]);
        x.close();
    }
    x.close();
    x.close();
}

/// A hole with the copper around it on each layer.
struct Stack {
    name: String,
    text: Xml,
}

/// All kinds of holes with their copper, and for each hole which it is: by its place and tool.
struct Stacks {
    list: Vec<Stack>,
    of: HashMap<(usize, Pt, Nm), usize>,
}

fn plating(tool: &DrillTool) -> &'static str {
    match (tool.plated, tool.usage) {
        (true, "Vias") => "VIA",
        (true, _) => "PLATED",
        (false, _) => "NONPLATED",
    }
}

fn stacks(d: &Design, shapes: &mut Shapes) -> Stacks {
    let copper: Vec<_> = d.layers.iter().zip(&d.objects).filter(|((l, _), _)| l.is_copper()).collect();
    let copper: Vec<_> = copper.into_iter().map(|((l, name), o)| (*l, name, flashes(o))).collect();
    // A pad's copper can lie beside its hole.
    let mut beside: HashMap<Pt, Vec<(Layer, Pt)>> = HashMap::new();
    for p in d.board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.drill.is_some()) {
        let all = copper.iter().map(|(l, ..)| (*l, middle(p, *l))).collect();
        beside.insert(p.position, all);
    }
    let mut out = Stacks { list: Vec::new(), of: HashMap::new() };
    let mut known: HashMap<String, usize> = HashMap::new();
    for (i, r) in d.runs.iter().enumerate().filter(|(_, r)| !r.run.is_backdrill) {
        for tool in &r.run.tools {
            for (a, _) in tool.holes.iter().filter(|(a, b)| a == b) {
                let mut x = Xml::default();
                let name = format!("HOLE_{}", length(tool.diameter));
                x.leaf(
                    "PadstackHoleDef",
                    &[
                        ("name", &name),
                        ("diameter", &length(tool.diameter)),
                        ("platingStatus", plating(tool)),
                        ("plusTol", "0"),
                        ("minusTol", "0"),
                        ("x", "0"),
                        ("y", "0"),
                    ],
                );
                for (layer, name, on) in &copper {
                    let at = beside.get(a).and_then(|b| b.iter().find(|(l, _)| l == layer)).map_or(*a, |b| b.1);
                    let Some(flash) = on.get(&at).and_then(|f| f.first()) else { continue };
                    x.open("PadstackPadDef", &[("layerRef", name), ("padUse", "REGULAR")]);
                    turned(&mut x, flash.turn);
                    place(&mut x, flat(at - *a));
                    shape(&mut x, shapes, flash);
                    x.close();
                }
                let at = *known.entry(x.text().to_owned()).or_insert_with(|| {
                    out.list.push(Stack { name: format!("PADSTACK_{}", out.list.len() + 1), text: x });
                    out.list.len() - 1
                });
                out.of.insert((i, *a, tool.diameter), at);
            }
        }
    }
    out
}

fn write_step(x: &mut Xml, d: &Design, shapes: &mut Shapes) {
    x.open("Step", &[("name", STEP), ("type", "BOARD"), ("stackupRef", STACK)]);
    let stacks = stacks(d, shapes);
    for s in &stacks.list {
        x.open("PadStackDef", &[("name", &s.name)]);
        x.add(&s.text);
        x.close();
    }
    x.leaf("Datum", &[("x", "0"), ("y", "0")]);
    // There can only be one. Boards of several pieces have all their edges on their own layer.
    let largest = d.area.polygons.iter().max_by(|a, b| a.area().total_cmp(&b.area()));
    if let Some(p) = largest {
        x.open("Profile", &[]);
        ring(x, "Polygon", &p.outline);
        p.holes.iter().for_each(|h| ring(x, "Cutout", h));
        x.close();
    }
    d.packages.iter().for_each(|p| package(x, p, shapes));
    components(x, d);
    for (name, pins) in &d.nets.list {
        // A net has to have a pin there. Without one, its copper still names it.
        if pins.is_empty() {
            continue;
        }
        x.open("LogicalNet", &[("name", name)]);
        for (part, pin) in pins {
            x.leaf("PinRef", &[("componentRef", part), ("pin", pin)]);
        }
        x.close();
    }
    touched(x, d, shapes);
    for ((_, name), objects) in d.layers.iter().zip(&d.objects) {
        features(x, d, name, objects, shapes);
    }
    for (i, run) in d.runs.iter().enumerate() {
        holes(x, d, i, run, &stacks, shapes);
    }
    x.close();
}

fn package(x: &mut Xml, p: &Package, shapes: &mut Shapes) {
    let first = p.pins.iter().find(|p| ["1", "A1"].contains(&&*p.number));
    let head = [("name", &*p.name), ("type", "OTHER")];
    let orientation = [("pinOneOrientation", "OTHER")];
    match first {
        Some(pin) => x.open("Package", &[&head[..], &[("pinOne", &*pin.number)], &orientation[..]].concat()),
        None => x.open("Package", &[&head[..], &orientation[..]].concat()),
    }
    let [a, b] = p.body.map(|p| p.map(number));
    x.open("Outline", &[]);
    x.open("Polygon", &[]);
    x.leaf("PolyBegin", &[("x", &a[0]), ("y", &a[1])]);
    for (px, py) in [(&b[0], &a[1]), (&b[0], &b[1]), (&a[0], &b[1]), (&a[0], &a[1])] {
        x.leaf("PolyStepSegment", &[("x", px), ("y", py)]);
    }
    x.close();
    pen(x, 0);
    x.close();
    x.leaf("PickupPoint", &[("x", "0"), ("y", "0")]);
    for pin in &p.pins {
        let kind = if pin.is_through { "THRU" } else { "SURFACE" };
        x.open("Pin", &[("number", &pin.number), ("type", kind), ("electricalType", "ELECTRICAL")]);
        turned(x, pin.pad.turn);
        place(x, pin.at);
        shape(x, shapes, &pin.pad);
        x.close();
    }
    x.close();
}

fn components(x: &mut Xml, d: &Design) {
    let lines = lines(d);
    let mut number_of = vec![""; d.parts.len()];
    for (name, parts) in &lines {
        parts.iter().for_each(|i| number_of[*i] = name);
    }
    for (part, number) in d.parts.iter().zip(number_of) {
        let f = part.footprint;
        let is_through = f.pads.iter().any(|p| p.kind == PadKind::ThroughHole);
        let mount = match () {
            () if f.has_attribute("smd") => "SMT",
            () if f.has_attribute("through_hole") || is_through => "THMT",
            () if f.pads.iter().any(|p| p.kind == PadKind::Smd) => "SMT",
            () => "OTHER",
        };
        x.open(
            "Component",
            &[
                ("refDes", &part.name),
                ("packageRef", &d.packages[part.package].name),
                ("part", number),
                ("layerRef", d.layer(f.side).unwrap_or_default()),
                ("mountType", mount),
            ],
        );
        // Turned first and then mirrored, as the test files of the standard have it.
        let turn = degrees(part.turn);
        match (f.side == Layer::B_CU, turn == "0") {
            (true, _) => x.leaf("Xform", &[("rotation", &turn), ("mirror", "true")]),
            (false, false) => x.leaf("Xform", &[("rotation", &turn)]),
            (false, true) => {}
        }
        place(x, part.at);
        x.close();
    }
}

/// Where a tester can touch each net: pads and vias on the outside.
fn touched(x: &mut Xml, d: &Design, shapes: &mut Shapes) {
    let on = |layer: Layer| {
        let at = d.layers.iter().position(|(l, _)| *l == layer);
        at.map(|i| (&d.layers[i].1, &d.objects[i]))
    };
    let mut points: BTreeMap<&str, Vec<(&str, &Flash, bool, bool)>> = BTreeMap::new();
    for (copper, mask) in [(Layer::F_CU, Layer::F_MASK), (Layer::B_CU, Layer::B_MASK)] {
        let Some((name, objects)) = on(copper) else { continue };
        let open = on(mask).map(|(_, o)| flashes(o));
        for o in objects {
            let (What::Flash(f), Some(net)) = (&o.what, d.nets.name(&o.net)) else { continue };
            let is_open = open.as_ref().is_none_or(|m| m.contains_key(&f.at));
            points.entry(net).or_default().push((name, f, is_open, o.purpose == Purpose::Via));
        }
    }
    if points.is_empty() {
        return;
    }
    x.open("PhyNetGroup", &[("name", "all_nets")]);
    for (net, points) in points {
        x.open("PhyNet", &[("name", net)]);
        for (layer, f, is_open, is_via) in points {
            let [a, b] = flat(f.at).map(number);
            x.open(
                "PhyNetPoint",
                &[
                    ("x", &a),
                    ("y", &b),
                    ("layerRef", layer),
                    ("netNode", "END"),
                    ("exposure", if is_open { "EXPOSED" } else { "COVERED" }),
                    ("via", if is_via { "true" } else { "false" }),
                ],
            );
            turned(x, f.turn);
            shape(x, shapes, f);
            x.close();
        }
        x.close();
    }
    x.close();
}

fn pen(x: &mut Xml, width: Nm) {
    x.leaf("LineDesc", &[("lineEnd", "ROUND"), ("lineWidth", &length(width))]);
}

/// Filled areas without the lines that join holes to the edge.
fn whole(path: &Path) -> PolySet {
    let mut set = PolySet::new();
    set.push(std::iter::once(path.start).chain(path.steps.iter().map(|s| s.to)).collect());
    set.unfracture();
    set
}

/// Everything on a layer, what belongs together in one set.
fn features(x: &mut Xml, d: &Design, layer: &str, objects: &[Object], shapes: &mut Shapes) {
    if objects.is_empty() {
        return;
    }
    x.open("LayerFeature", &[("layerRef", layer)]);
    let parts: HashSet<&str> = d.parts.iter().map(|p| p.name.as_str()).collect();
    let same = |a: &Object, b: &Object| a.net == b.net && a.purpose == b.purpose;
    for set in objects.chunk_by(same) {
        let mut about = Vec::new();
        if let Some(net) = d.nets.name(&set[0].net) {
            about.push(("net", net));
        }
        match set[0].purpose {
            Purpose::Pad => about.push(("padUsage", "TERMINATION")),
            Purpose::Via => about.push(("padUsage", "VIA")),
            Purpose::Fiducial => about.push(("padUsage", "FIDUCIAL")),
            Purpose::Conductor | Purpose::Other => {}
        }
        x.open("Set", &about);
        for o in set {
            match &o.what {
                What::Flash(f) => {
                    x.open("Pad", &[]);
                    turned(x, f.turn);
                    place(x, flat(f.at));
                    shape(x, shapes, f);
                    if let Some((part, pin)) = &o.pad
                        && !pin.is_empty()
                        && parts.contains(part.as_str())
                    {
                        x.leaf("PinRef", &[("componentRef", part), ("pin", pin)]);
                    }
                    x.close();
                }
                What::Line(width, path) if !path.steps.is_empty() => {
                    x.open("Features", &[]);
                    x.open("Polyline", &[]);
                    steps(x, path);
                    pen(x, *width);
                    x.close();
                    x.close();
                }
                What::Area(path) if path.steps.iter().any(|s| s.arc.is_some()) => {
                    x.open("Features", &[]);
                    x.open("Contour", &[]);
                    x.open("Polygon", &[]);
                    steps(x, path);
                    x.close();
                    x.close();
                    x.close();
                }
                What::Area(path) => {
                    for p in whole(path).polygons.iter().filter(|p| p.outline.len() > 2) {
                        x.open("Features", &[]);
                        contour(x, p);
                        x.close();
                    }
                }
                What::Line(..) => {}
            }
        }
        x.close();
    }
    x.close();
}

fn holes(x: &mut Xml, d: &Design, index: usize, r: &Run, stacks: &Stacks, shapes: &mut Shapes) {
    let nets: HashMap<Pt, &str> = {
        let vias = d.board.vias.iter().map(|v| (v.position, v.net));
        let pads = d.board.footprints.iter().flat_map(|f| &f.pads).map(|p| (p.position, p.net));
        let name = |n: ecad_board::NetId| d.board.nets.get(n.0 as usize).and_then(|n| d.nets.name(n));
        pads.chain(vias).filter_map(|(at, net)| Some((at, name(net)?))).collect()
    };
    x.open("LayerFeature", &[("layerRef", &r.name)]);
    let mut count = 0;
    for tool in &r.run.tools {
        for (a, b) in &tool.holes {
            count += 1;
            let name = format!("H{count}");
            let middle = Pt { x: a.x / 2 + b.x / 2, y: a.y / 2 + b.y / 2 };
            let mut about = Vec::new();
            if let Some(net) = nets.get(&middle).or_else(|| nets.get(a)).filter(|_| tool.plated) {
                about.push(("net", *net));
            }
            if let Some(i) = stacks.of.get(&(index, *a, tool.diameter)).filter(|_| a == b) {
                about.push(("geometry", stacks.list[*i].name.as_str()));
            }
            x.open("Set", &about);
            let status = [("platingStatus", plating(tool)), ("plusTol", "0"), ("minusTol", "0")];
            if a == b {
                let [px, py] = flat(*a).map(number);
                let size = length(tool.diameter);
                let first = [("name", &*name), ("diameter", &size)];
                x.leaf("Hole", &[&first[..], &status[..], &[("x", &px), ("y", &py)]].concat());
            } else {
                let way = b.vec() - a.vec();
                let long = ecad_geom::round(way.length()) + tool.diameter;
                x.open("SlotCavity", &[&[("name", &*name)][..], &status[..]].concat());
                let [p, q] = [flat(*a), flat(*b)];
                place(x, [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0]);
                turned(x, (-way.y).atan2(way.x).to_degrees());
                let slot = Shape::Oval(Pt { x: long, y: tool.diameter });
                x.leaf("StandardPrimitiveRef", &[("id", &shapes.name(&slot))]);
                x.close();
            }
            x.close();
        }
    }
    x.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        assert_eq!([0.25, 3.0, -0.0000001, 0.000001].map(number), ["0.25", "3", "0", "0.000001"]);
        assert_eq!([-90.0, 359.99999, 45.5].map(degrees), ["270", "0", "45.5"]);
    }
}
