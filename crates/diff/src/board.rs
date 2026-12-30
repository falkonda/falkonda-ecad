//! Two states of a board.

use crate::gist::{Pairs, gist, id};
use crate::links::{Pin, compare, words};
use crate::{Change, Did, Kind, Place, sorted, turned};
use ecad_board::{Board, Footprint, Layer, NetId, ViaKind, Zone};
use ecad_geom::{MM, Nm, Pt, format_mm};
use ecad_schematic::unescape;
use ecad_sexpr::NodeId;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Less is no move that a person made.
const STILL: f64 = 1_000.0;

fn at(nodes: impl IntoIterator<Item = NodeId>) -> Vec<Place> {
    nodes.into_iter().map(|node| Place { sheet: 0, node }).collect()
}

pub(crate) fn mm(v: f64) -> String {
    let v = v / f64::from(MM);
    if v >= 10.0 { format!("{v:.1} mm") } else { format!("{} mm", format!("{v:.2}").trim_end_matches('0').trim_end_matches('.')) }
}

/// What is different on the board `new`, seen from `old`.
pub fn boards(old: &Board, new: &Board) -> Vec<Change> {
    let mut out = Vec::new();
    let pairs = parts(old, new, &mut out);
    let now = connections(old, new, &pairs, &mut out);
    tracks(old, new, &now, &mut out);
    zones(old, new, &now, &mut out);
    build(old, new, &mut out);
    drawings(old, new, &mut out);
    sorted(out)
}

fn name(f: &Footprint) -> String {
    let name = f.reference();
    if name.is_empty() { f.lib_id.rsplit(':').next().unwrap_or("a part").to_owned() } else { name.to_owned() }
}

fn parts(old: &Board, new: &Board, out: &mut Vec<Change>) -> Vec<(usize, usize)> {
    let (a, b) = (&old.footprints, &new.footprints);
    let mut pairs = Pairs::new(a.len(), b.len());
    let key = |board: &Board, f: &Footprint| id(&board.doc, f.node).map(str::to_owned);
    pairs.by(|i| key(old, &a[i]), |j| key(new, &b[j]));
    // The same part, taken from the schematic again.
    let named = |f: &Footprint| Some(f.reference().to_owned()).filter(|n| !n.is_empty() && !n.ends_with('*'));
    pairs.by(|i| Some((named(&a[i])?, a[i].lib_id.clone())), |j| Some((named(&b[j])?, b[j].lib_id.clone())));
    pairs.by(|i| named(&a[i]), |j| named(&b[j]));
    // Things without a name, such as holes, by their place.
    let place = |f: &Footprint| Some((f.lib_id.clone(), f.transform.translate));
    pairs.by(|i| place(&a[i]), |j| place(&b[j]));
    for &(i, j) in &pairs.both {
        let words = part(old, &a[i], new, &b[j]);
        if !words.is_empty() {
            let change = Change::new(Kind::Parts, Did::Changed, name(&b[j]), words.join(". "));
            out.push(change.at(at([a[i].node]), at([b[j].node])));
        }
    }
    let about = |f: &Footprint| {
        let what = f.lib_id.rsplit(':').next().unwrap_or_default();
        if f.value().is_empty() { what.to_owned() } else { format!("{}, {what}", f.value()) }
    };
    for &i in &pairs.gone {
        out.push(Change::new(Kind::Parts, Did::Removed, name(&a[i]), about(&a[i])).at(at([a[i].node]), vec![]));
    }
    for &j in &pairs.new {
        out.push(Change::new(Kind::Parts, Did::Added, name(&b[j]), about(&b[j])).at(vec![], at([b[j].node])));
    }
    pairs.both
}

fn part(old: &Board, a: &Footprint, new: &Board, b: &Footprint) -> Vec<String> {
    let mut words = Vec::new();
    if a.reference() != b.reference() {
        words.push(format!("Was called {}", a.reference()));
    }
    if a.lib_id != b.lib_id {
        words.push(turned("Footprint", &a.lib_id, &b.lib_id));
    }
    let fields = |f: &Footprint| -> BTreeMap<String, String> {
        let all = f.texts.iter().filter_map(|t| Some((t.field.clone()?, t.text.clone())));
        all.filter(|(n, _)| n != "Reference").collect()
    };
    let (then, now) = (fields(a), fields(b));
    for n in then.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        let of = |all: &BTreeMap<String, String>| all.get(n).cloned().unwrap_or_default();
        let (x, y) = (of(&then), of(&now));
        if x != y {
            words.push(turned(n, &x, &y));
        }
    }
    let far = a.transform.translate.distance(b.transform.translate);
    if a.side != b.side {
        words.push(format!("On the {} now", if b.side == Layer::B_CU { "back" } else { "front" }));
    }
    if far > STILL {
        words.push(format!("Moved by {}", mm(far)));
    }
    let turn = (b.transform.rotate.0 - a.transform.rotate.0).rem_euclid(360.0);
    let is_turned = turn > 0.01 && turn < 359.99;
    if is_turned && a.side == b.side {
        let (by, way) = if turn > 180.0 { (360.0 - turn, " clockwise") } else { (turn, "") };
        let way = if (by - 180.0).abs() < 0.01 { "" } else if way.is_empty() { " counter-clockwise" } else { way };
        words.push(format!("Turned by {}°{way}", (by * 10.0).round() / 10.0));
    }
    if a.locked != b.locked {
        words.push(if b.locked { "Locked now" } else { "Not locked any more" }.to_owned());
    }
    let fitted = |f: &Footprint| !f.has_attribute("dnp");
    if fitted(a) != fitted(b) {
        words.push(if fitted(b) { "Is fitted now" } else { "Is not fitted any more" }.to_owned());
    }
    // Pads count their angle from the board, so this only tells something if the part stands as before.
    if a.lib_id == b.lib_id && a.side == b.side && !is_turned {
        let pads = |board: &Board, f: &Footprint| -> Vec<String> {
            let skip = ["net", "pinfunction", "pintype", "zone_layer_connections"];
            let mut all: Vec<String> = f.pads.iter().map(|p| gist(&board.doc, p.node, &skip)).collect();
            all.sort();
            all
        };
        if pads(old, a) != pads(new, b) {
            words.push("Its pads are different".to_owned());
        }
        let lines = |board: &Board, f: &Footprint| -> Vec<String> {
            let doc = &board.doc;
            let kinds = ["fp_line", "fp_rect", "fp_circle", "fp_arc", "fp_poly", "fp_curve"];
            let all = doc.children(f.node).filter(|&n| doc.head(n).is_some_and(|h| kinds.contains(&h)));
            let mut all: Vec<String> = all.map(|n| gist(doc, n, &[])).collect();
            all.sort();
            all
        };
        if lines(old, a) != lines(new, b) {
            words.push("Its drawing is different".to_owned());
        }
        let printed = |board: &Board, f: &Footprint| {
            let doc = &board.doc;
            let is_name = |p: &NodeId| doc.arg(*p, 0).is_some_and(|a| doc.text(a) == "Reference");
            doc.find_all(f.node, "property").find(is_name).map(|p| {
                let own = |head| doc.find(p, head).map(|n| gist(doc, n, &[]));
                [own("at"), own("layer"), own("hide")]
            })
        };
        if printed(old, a) != printed(new, b) {
            words.push("Its printed name is at another place".to_owned());
        }
    }
    words
}

/// Gives what each old net is called now.
fn connections(old: &Board, new: &Board, pairs: &[(usize, usize)], out: &mut Vec<Change>) -> HashMap<String, String> {
    let net = |b: &Board, n: NetId| if n == NetId::NONE { String::new() } else { b.nets[n.0 as usize].clone() };
    let (mut then, mut now) = (BTreeMap::new(), BTreeMap::new());
    let mut nodes: HashMap<Pin, (NodeId, NodeId)> = HashMap::new();
    for &(i, j) in pairs {
        let (a, b) = (&old.footprints[i], &new.footprints[j]);
        // Several pads with one number are one pin. Things without a name have none.
        for (x, y) in a.pads.iter().filter(|p| !p.number.is_empty()).filter_map(|p| Some((p, b.pads.iter().find(|q| q.number == p.number)?))) {
            let pin = (format!("{}\u{0}{j}", name(b)), x.number.clone());
            then.entry(pin.clone()).or_insert_with(|| net(old, x.net));
            now.entry(pin.clone()).or_insert_with(|| net(new, y.net));
            nodes.entry(pin).or_insert((x.node, y.node));
        }
    }
    let links = compare(&then, &now);
    for (a, b) in &links.renamed {
        let of = |all: &BTreeMap<Pin, String>, net: &String| -> Vec<Pin> {
            all.iter().filter(|(_, n)| *n == net).map(|(p, _)| p.clone()).collect()
        };
        let change = Change::new(Kind::Connections, Did::Changed, unescape(b), format!("Was called {}", unescape(a)));
        out.push(change.at(at(of(&then, a).iter().map(|p| nodes[p].0)), at(of(&now, b).iter().map(|p| nodes[p].1))));
    }
    for (pin, a, b) in &links.moved {
        let part = pin.0.split('\u{0}').next().unwrap_or_default();
        let change = Change::new(Kind::Connections, Did::Changed, format!("{part}.{}", pin.1), words(a.as_deref(), b.as_deref()));
        out.push(change.at(at([nodes[pin].0]), at([nodes[pin].1])));
    }
    // Nets that only tracks and areas have.
    let mut now = links.now;
    for n in &old.nets {
        now.entry(n.clone()).or_insert_with(|| n.clone());
    }
    now
}

/// A track from end to end, joined of the pieces that lie on one line.
#[derive(Clone)]
struct Run {
    ends: [Pt; 2],
    mid: Option<Pt>,
    width: Nm,
    layer: Layer,
    nodes: Vec<NodeId>,
}

type RunKey = (Layer, Nm, Pt, Pt, Option<Pt>);

impl Run {
    fn key(&self) -> RunKey {
        let [a, b] = self.ends;
        (self.layer, self.width, a.min(b), a.max(b), self.mid)
    }
}

/// Pieces that go straight on are one, so that a track that was only cut is the same.
fn join(runs: Vec<Run>) -> Vec<Run> {
    let mut all: Vec<Option<Run>> = runs.into_iter().map(Some).collect();
    let mut ends: BTreeMap<(Layer, Nm, Pt), Vec<usize>> = BTreeMap::new();
    for (i, r) in all.iter().enumerate() {
        let r = r.as_ref().expect("none is joined yet");
        if r.mid.is_none() && r.ends[0] != r.ends[1] {
            r.ends.iter().for_each(|&e| ends.entry((r.layer, r.width, e)).or_default().push(i));
        }
    }
    let keys: Vec<(Layer, Nm, Pt)> = ends.keys().copied().collect();
    for key in keys {
        let here = ends[&key].clone();
        let far = |i: usize| {
            let r = all[i].as_ref()?;
            r.ends.iter().copied().find(|&e| e != key.2)
        };
        let straight = |i: usize, j: usize| {
            let (Some(a), Some(b)) = (far(i), far(j)) else { return false };
            let (u, v) = (a - key.2, b - key.2);
            let cross = i128::from(u.x) * i128::from(v.y) - i128::from(u.y) * i128::from(v.x);
            let dot = i128::from(u.x) * i128::from(v.x) + i128::from(u.y) * i128::from(v.y);
            cross == 0 && dot < 0
        };
        let pair = here.iter().enumerate().find_map(|(n, &i)| here[n + 1..].iter().find(|&&j| i != j && straight(i, j)).map(|&j| (i, j)));
        let Some((i, j)) = pair else { continue };
        let (Some(from), Some(to)) = (far(i), far(j)) else { continue };
        let Some(gone) = all[j].take() else { continue };
        if let Some(r) = &mut all[i] {
            r.ends = [from, to];
            r.nodes.extend(gone.nodes);
        }
        for place in ends.get_mut(&(key.0, key.1, to)).into_iter().flatten().filter(|p| **p == j) {
            *place = i;
        }
    }
    all.into_iter().flatten().collect()
}

type ViaKey = (Pt, Nm, Nm, Layer, Layer);

#[derive(Default)]
struct Laid {
    runs: Vec<Run>,
    vias: Vec<(ViaKey, NodeId, ViaKind)>,
    length: f64,
}

fn laid(board: &Board, name: impl Fn(&str) -> String) -> BTreeMap<String, Laid> {
    let of = |n: NetId| if n == NetId::NONE { String::new() } else { name(&board.nets[n.0 as usize]) };
    let mut out: BTreeMap<String, Laid> = BTreeMap::new();
    for t in &board.tracks {
        let laid = out.entry(of(t.net)).or_default();
        laid.length += t.arc().and_then(|a| a.circle()).map_or_else(|| t.start.distance(t.end), |c| c.radius * c.sweep.abs());
        laid.runs.push(Run { ends: [t.start, t.end], mid: t.mid, width: t.width, layer: t.layer, nodes: vec![t.node] });
    }
    for v in &board.vias {
        let key = (v.position, v.largest_size(), v.drill, v.top, v.bottom);
        out.entry(of(v.net)).or_default().vias.push((key, v.node, v.kind));
    }
    out.values_mut().for_each(|l| l.runs = join(std::mem::take(&mut l.runs)));
    out
}

fn tracks(old: &Board, new: &Board, now: &HashMap<String, String>, out: &mut Vec<Change>) {
    let mut then = laid(old, |n| now.get(n).cloned().unwrap_or_else(|| n.to_owned()));
    let mut today = laid(new, str::to_owned);
    let names: BTreeSet<String> = then.keys().chain(today.keys()).cloned().collect();
    for net in names {
        let (a, b) = (then.remove(&net).unwrap_or_default(), today.remove(&net).unwrap_or_default());
        let had: HashSet<RunKey> = a.runs.iter().map(Run::key).collect();
        let has: HashSet<RunKey> = b.runs.iter().map(Run::key).collect();
        let had_vias: HashSet<ViaKey> = a.vias.iter().map(|v| v.0).collect();
        let has_vias: HashSet<ViaKey> = b.vias.iter().map(|v| v.0).collect();
        let gone: Vec<&Run> = a.runs.iter().filter(|r| !has.contains(&r.key())).collect();
        let fresh: Vec<&Run> = b.runs.iter().filter(|r| !had.contains(&r.key())).collect();
        let vias_gone: Vec<NodeId> = a.vias.iter().filter(|v| !has_vias.contains(&v.0)).map(|v| v.1).collect();
        let vias_new: Vec<NodeId> = b.vias.iter().filter(|v| !had_vias.contains(&v.0)).map(|v| v.1).collect();
        if gone.is_empty() && fresh.is_empty() && vias_gone.is_empty() && vias_new.is_empty() {
            continue;
        }
        let title = if net.is_empty() { "Tracks without a net".to_owned() } else { unescape(&net) };
        let vias = |n: usize| if n == 1 { "1 via".to_owned() } else { format!("{n} vias") };
        let copper = |length: f64, n: usize| match (length > 0.0, n) {
            (true, 0) => format!("{} of track", mm(length)),
            (true, _) => format!("{} of track, {}", mm(length), vias(n)),
            (false, _) => vias(n),
        };
        let (did, words) = if a.runs.is_empty() && a.vias.is_empty() {
            (Did::Added, copper(b.length, b.vias.len()))
        } else if b.runs.is_empty() && b.vias.is_empty() {
            (Did::Removed, format!("Had {}", copper(a.length, a.vias.len())))
        } else {
            (Did::Changed, way(&a, &b, &gone, &fresh))
        };
        let nodes = |runs: &[&Run], vias: Vec<NodeId>| at(runs.iter().flat_map(|r| r.nodes.iter().copied()).chain(vias));
        out.push(Change::new(Kind::Tracks, did, title, words).at(nodes(&gone, vias_gone), nodes(&fresh, vias_new)));
    }
}

/// What is different about the tracks of a net that has some on both sides.
fn way(a: &Laid, b: &Laid, gone: &[&Run], fresh: &[&Run]) -> String {
    // The same way with another width.
    let line = |r: &&Run| (r.key().0, r.key().2, r.key().3, r.mid);
    let same_way = !gone.is_empty() && gone.iter().map(line).collect::<HashSet<_>>() == fresh.iter().map(line).collect();
    let widths = |all: &[&Run]| -> Vec<String> {
        let all: BTreeSet<Nm> = all.iter().map(|r| r.width).collect();
        all.into_iter().map(format_mm).collect()
    };
    let mut words = Vec::new();
    if same_way {
        words.push(format!("Width {} → {} mm", widths(gone).join(", "), widths(fresh).join(", ")));
    } else if (a.length - b.length).abs() > 10_000.0 {
        let what = match (gone.is_empty(), fresh.is_empty()) {
            (_, true) => "Partly taken out",
            (true, _) => "Goes on",
            _ => "Another way",
        };
        words.push(format!("{what}, {} → {}", mm(a.length), mm(b.length)));
    } else if !gone.is_empty() || !fresh.is_empty() {
        words.push(format!("Another way, still {}", mm(b.length)));
    }
    if a.vias.len() != b.vias.len() {
        words.push(format!("{} → {} vias", a.vias.len(), b.vias.len()));
    } else if words.is_empty() {
        words.push("Other vias".to_owned());
    }
    words.join(". ")
}

fn zones(old: &Board, new: &Board, now: &HashMap<String, String>, out: &mut Vec<Change>) {
    let net = |b: &Board, n: NetId| if n == NetId::NONE { String::new() } else { b.nets[n.0 as usize].clone() };
    // Those of teardrops come and go with their tracks.
    let of = |b: &Board| -> Vec<Zone> { b.zones.iter().filter(|z| z.teardrop.is_none()).cloned().collect() };
    let (a, b) = (of(old), of(new));
    let mut pairs = Pairs::new(a.len(), b.len());
    pairs.by(|i| id(&old.doc, a[i].node).map(str::to_owned), |j| id(&new.doc, b[j].node).map(str::to_owned));
    let shape = |z: &Zone| z.outline.iter().map(|c| format!("{c:?}")).collect::<String>();
    pairs.by(|i| Some((shape(&a[i]), a[i].layers.iter().collect::<Vec<_>>())), |j| Some((shape(&b[j]), b[j].layers.iter().collect())));
    let title = |board: &Board, z: &Zone| {
        let on: Vec<String> = z.layers.iter().map(|l| l.name()).collect();
        let what = match (&z.keepout, net(board, z.net)) {
            (Some(_), _) => "Forbidden area".to_owned(),
            (None, n) if n.is_empty() => "Area without a net".to_owned(),
            (None, n) => unescape(&n),
        };
        format!("{what} on {}", if on.len() > 3 { format!("{} layers", on.len()) } else { on.join(", ") })
    };
    for &(i, j) in &pairs.both {
        let (x, y) = (&a[i], &b[j]);
        let mut words = Vec::new();
        let was = net(old, x.net);
        if now.get(&was).unwrap_or(&was) != &net(new, y.net) {
            words.push(turned("Net", &unescape(&was), &unescape(&net(new, y.net))));
        }
        if x.layers != y.layers {
            words.push("On other layers".to_owned());
        }
        if shape(x) != shape(y) {
            words.push("Another outline".to_owned());
        }
        if x.priority != y.priority {
            words.push(format!("Rank {} → {}", x.priority, y.priority));
        }
        if x.clearance != y.clearance {
            words.push(format!("Gap {} → {} mm", format_mm(x.clearance), format_mm(y.clearance)));
        }
        let skip = ["net", "net_name", "layer", "layers", "polygon", "filled_polygon", "fill_segments", "priority"];
        if words.is_empty() && gist(&old.doc, x.node, &skip) != gist(&new.doc, y.node, &skip) {
            words.push("Other settings".to_owned());
        }
        if !words.is_empty() {
            out.push(Change::new(Kind::Copper, Did::Changed, title(new, y), words.join(". ")).at(at([x.node]), at([y.node])));
        }
    }
    for &i in &pairs.gone {
        out.push(Change::new(Kind::Copper, Did::Removed, title(old, &a[i]), "").at(at([a[i].node]), vec![]));
    }
    for &j in &pairs.new {
        out.push(Change::new(Kind::Copper, Did::Added, title(new, &b[j]), "").at(vec![], at([b[j].node])));
    }
}

fn build(old: &Board, new: &Board, out: &mut Vec<Change>) {
    let copper = |b: &Board| b.layers.iter().filter(|l| l.layer.is_copper()).count();
    let mut one = |name: &str, a: String, b: String| {
        if a != b {
            let words = if a.is_empty() || b.is_empty() { turned("", &a, &b).trim().to_owned() } else { format!("{a} → {b}") };
            out.push(Change::new(Kind::Build, Did::Changed, name, words));
        }
    };
    one("Copper layers", copper(old).to_string(), copper(new).to_string());
    one("Thickness", format!("{} mm", format_mm(old.thickness)), format!("{} mm", format_mm(new.thickness)));
    let block = |b: &Board, key: &str| b.title_block.iter().find(|t| t.0 == key).map_or(String::new(), |t| t.1.clone());
    for (key, name) in [("TITLE", "Title"), ("REVISION", "Revision"), ("ISSUE_DATE", "Date"), ("COMPANY", "Company")] {
        one(name, block(old, key), block(new, key));
    }
    let setup = |b: &Board, inside: Option<&str>| {
        let root = b.doc.root();
        let setup = b.doc.find(root, "setup")?;
        let node = match inside {
            Some(name) => b.doc.find(setup, name)?,
            None => setup,
        };
        Some(gist(&b.doc, node, &["stackup", "pcbplotparams"]))
    };
    if setup(old, Some("stackup")) != setup(new, Some("stackup")) {
        out.push(Change::new(Kind::Build, Did::Changed, "Build of the layers", "Other sheets, thicknesses or colours"));
    }
    if setup(old, None) != setup(new, None) {
        out.push(Change::new(Kind::Build, Did::Changed, "Mask, paste and origins", "Other settings of the board"));
    }
}

fn edge(b: &Board) -> Vec<(String, NodeId)> {
    let on_edge = b.shapes.iter().filter(|s| s.layers.contains(Layer::EDGE));
    on_edge.map(|s| (format!("{:?}", s.geometry), s.node)).collect()
}

fn size(b: &Board) -> Option<String> {
    let all = ecad_shape::closed::board_area(b, 10_000).area.bounds();
    let (w, h) = all.size();
    let of = |v: i64| format!("{:.1}", v as f64 / f64::from(MM)).trim_end_matches(".0").to_owned();
    (!all.is_empty() && w > 0).then(|| format!("{} × {} mm", of(w), of(h)))
}

fn drawings(old: &Board, new: &Board, out: &mut Vec<Change>) {
    let (a, b) = (edge(old), edge(new));
    let keys = |all: &[(String, NodeId)]| all.iter().map(|e| e.0.clone()).collect::<HashSet<_>>();
    let (had, has) = (keys(&a), keys(&b));
    if had != has {
        let words = match (size(old), size(new)) {
            (Some(x), Some(y)) if x == y => format!("Another shape, still {x}"),
            (Some(x), Some(y)) => format!("{x} → {y}"),
            (None, Some(y)) => format!("{y}, had none"),
            _ => "Taken off".to_owned(),
        };
        let gone = a.iter().filter(|e| !has.contains(&e.0)).map(|e| e.1);
        let fresh = b.iter().filter(|e| !had.contains(&e.0)).map(|e| e.1);
        out.push(Change::new(Kind::Edge, Did::Changed, "Edge", words).at(at(gone), at(fresh)));
    }
    // Texts each by itself, everything else by layer.
    let (x, y) = (&old.texts, &new.texts);
    let mut pairs = Pairs::new(x.len(), y.len());
    pairs.by(|i| id(&old.doc, x[i].node).map(str::to_owned), |j| id(&new.doc, y[j].node).map(str::to_owned));
    pairs.by(|i| Some((x[i].text.clone(), x[i].layer)), |j| Some((y[j].text.clone(), y[j].layer)));
    let title = |t: &str| format!("“{}”", t.lines().next().unwrap_or_default());
    for &(i, j) in &pairs.both {
        let (s, t) = (&x[i], &y[j]);
        let words = if s.text != t.text {
            format!("Was {}", title(&s.text))
        } else if gist(&old.doc, s.node, &["render_cache"]) != gist(&new.doc, t.node, &["render_cache"]) {
            "At another place or in another size".to_owned()
        } else {
            continue;
        };
        let change = Change::new(Kind::Drawings, Did::Changed, title(&t.text), words).at(at([s.node]), at([t.node]));
        out.push(if s.text == t.text && s.layer == t.layer { change.looks() } else { change });
    }
    for &i in &pairs.gone {
        out.push(Change::new(Kind::Drawings, Did::Removed, title(&x[i].text), x[i].layer.name()).at(at([x[i].node]), vec![]));
    }
    for &j in &pairs.new {
        out.push(Change::new(Kind::Drawings, Did::Added, title(&y[j].text), y[j].layer.name()).at(vec![], at([y[j].node])));
    }
    let others = |b: &Board| -> BTreeMap<String, Vec<(String, NodeId)>> {
        let mut all: BTreeMap<String, Vec<(String, NodeId)>> = BTreeMap::new();
        let mut add = |layer: String, node: NodeId| all.entry(layer).or_default().push((gist(&b.doc, node, &[]), node));
        for s in b.shapes.iter().filter(|s| !s.layers.contains(Layer::EDGE)) {
            let on: Vec<String> = s.layers.iter().map(|l| l.name()).collect();
            add(on.join(", "), s.node);
        }
        b.dimensions.iter().for_each(|d| add(d.text.layer.name(), d.node));
        b.text_boxes.iter().for_each(|t| add(t.text.layer.name(), t.text.node));
        b.tables.iter().for_each(|t| add(t.layer.name(), t.node));
        all
    };
    let (then, now) = (others(old), others(new));
    let none = Vec::new();
    for layer in then.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        let (a, b) = (then.get(layer).unwrap_or(&none), now.get(layer).unwrap_or(&none));
        let (had, has) = (keys(a), keys(b));
        let gone: Vec<NodeId> = a.iter().filter(|e| !has.contains(&e.0)).map(|e| e.1).collect();
        let fresh: Vec<NodeId> = b.iter().filter(|e| !had.contains(&e.0)).map(|e| e.1).collect();
        if gone.is_empty() && fresh.is_empty() {
            continue;
        }
        let words = match (gone.len(), fresh.len()) {
            (0, n) => format!("{n} new"),
            (n, 0) => format!("{n} gone"),
            (g, f) => format!("{f} new, {g} gone"),
        };
        let did = if gone.is_empty() { Did::Added } else if fresh.is_empty() { Did::Removed } else { Did::Changed };
        out.push(Change::new(Kind::Drawings, did, format!("Drawings on {layer}"), words).at(at(gone), at(fresh)));
    }
}
