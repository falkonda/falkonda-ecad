//! What a program can see about a part without its data sheet.

use crate::{Collection, ENDINGS, field};
use ecad_library::Libraries;
use ecad_parts::{FOLDER_VARIABLE, is_local};
use ecad_schematic::{LibSymbol, Pairing, PinKind, read_lib_symbol, stacked_numbers};
use ecad_sexpr::{Doc, NodeId};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// Larger 3D files make every board with the part heavy.
const LARGEST: u64 = 5 << 20;
/// Wires go from point to point of this grid, in nanometres.
const GRID: i32 = 1_270_000;

/// Something about a part that a person should know.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Finding {
    /// From the folder of the collection.
    pub file: String,
    pub text: String,
    /// The part can't go in like this. Others are only to look at.
    pub is_bad: bool,
}

struct Findings {
    file: String,
    all: Vec<Finding>,
}

impl Findings {
    fn add(&mut self, is_bad: bool, text: impl Into<String>) {
        self.all.push(Finding { file: self.file.clone(), text: text.into(), is_bad });
    }

    fn bad(&mut self, text: impl Into<String>) {
        self.add(true, text);
    }

    fn look(&mut self, text: impl Into<String>) {
        self.add(false, text);
    }
}

fn letters(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect()
}

/// A few of a longer list.
fn some(all: &[String]) -> String {
    match all.len() {
        n if n > 8 => format!("{} and {} more", all[..8].join(", "), n - 8),
        _ => all.join(", "),
    }
}

fn is_page(text: &str) -> bool {
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
    rest.is_some_and(|r| r.split('/').next().is_some_and(|host| host.contains('.')) && !r.contains(char::is_whitespace))
}

impl Collection {
    /// Looks at every part. `known` are the libraries that everybody has, for the footprints that
    /// parts take from there.
    pub fn check(&self, known: &Libraries) -> std::io::Result<Vec<Finding>> {
        let mut out = Findings { file: String::new(), all: Vec::new() };
        let mut names: HashMap<String, String> = HashMap::new();
        for library in &known.symbols {
            for (name, _) in library.symbol_infos().unwrap_or_default() {
                names.entry(letters(&name)).or_insert_with(|| format!("{}:{name}", library.name));
            }
        }
        let mut models = BTreeSet::new();
        let (mut used, mut footprints, mut own) = (BTreeSet::new(), HashMap::new(), HashMap::new());
        let mut touching = HashMap::new();
        let libraries = self.libraries()?;
        for library in &libraries {
            out.file.clone_from(library);
            if Collection::library_of(library).as_ref() != Some(library) {
                out.bad("the name of a library has only letters, digits, - and _");
            }
            if known.symbols.iter().chain(&known.footprints).any(|l| l.name.eq_ignore_ascii_case(library)) {
                out.bad("Falkonda has a library of this name already, so nobody would see this one");
            }
        }
        for ending in ENDINGS.iter().rev() {
            for library in &libraries {
                let folder = self.folder.join(format!("{library}.{ending}"));
                let Ok(all) = folder.read_dir() else { continue };
                let mut all = all.map(|f| Ok(f?.path())).collect::<std::io::Result<Vec<_>>>()?;
                all.sort();
                for path in all {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    out.file = format!("{library}.{ending}/{name}");
                    let (stem, kind) = name.rsplit_once('.').unwrap_or((&name, ""));
                    match (*ending, kind) {
                        ("3dshapes", "step" | "stp" | "wrl") => {
                            if path.metadata()?.len() > LARGEST {
                                out.bad("this 3D file has more than 5 MB. Leave out what nobody sees");
                            }
                            models.insert(out.file.clone());
                        }
                        ("pretty", "kicad_mod") => {
                            if let Some(doc) = read(&path, &mut out) {
                                let pairs = footprint(&doc, stem, &models, &mut used, &mut out);
                                touching.insert(format!("{library}:{stem}"), pairs);
                                footprints.insert(format!("{library}:{stem}"), doc);
                            }
                        }
                        ("kicad_symdir", "kicad_sym") => {
                            let Some(doc) = read(&path, &mut out) else { continue };
                            let Some(symbol) = symbol(&doc, stem, &mut out) else { continue };
                            let key = letters(&symbol.name);
                            if let Some(other) = own.insert(key.clone(), out.file.clone()) {
                                out.bad(format!("{other} has the same name"));
                            } else if let Some(other) = names.get(&key) {
                                out.look(format!("Falkonda has {other} already. Is this one better?"));
                            }
                            pads(&doc, &symbol, &footprints, known, &mut out);
                            shorts(&doc, &symbol, &touching, &mut out);
                        }
                        _ => out.bad("this file belongs to no part"),
                    }
                }
            }
        }
        for model in models.difference(&used) {
            out.file.clone_from(model);
            out.look("no footprint uses this 3D file");
        }
        out.all.sort_by(|a, b| (!a.is_bad, &a.file).cmp(&(!b.is_bad, &b.file)));
        Ok(out.all)
    }
}

fn read(path: &Path, out: &mut Findings) -> Option<Doc> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            out.bad(format!("this file can't be read: {e}"));
            return None;
        }
    };
    match Doc::parse(text) {
        Ok(doc) => {
            local(&doc, out);
            Some(doc)
        }
        Err(e) => {
            out.bad(format!("this file can't be read: {e}"));
            None
        }
    }
}

/// Paths of somebody's computer lead nowhere, and often have the name of a person.
fn local(doc: &Doc, out: &mut Findings) {
    let mut open = vec![doc.root()];
    while let Some(list) = open.pop() {
        // Names of pins can look like paths: `/RESET/P40`.
        if matches!(doc.head(list), Some("pin" | "pad")) {
            continue;
        }
        for child in doc.children(list) {
            if doc.head(child).is_some() {
                open.push(child);
            } else if doc.kind(child) != ecad_sexpr::Kind::List && is_local(&doc.text(child)) {
                return out.bad(format!("{} names a file of somebody's computer", doc.head(list).unwrap_or("this")));
            }
        }
    }
}

fn symbol(doc: &Doc, stem: &str, out: &mut Findings) -> Option<LibSymbol> {
    let all: Vec<NodeId> = doc.find_all(doc.root(), "symbol").collect();
    let (&[node], Some((symbol, _))) = (&all[..], read_lib_symbol(doc)) else {
        out.bad("a file has one symbol");
        return None;
    };
    if letters(&symbol.name) != letters(stem) {
        out.bad(format!("the symbol is called {}, but its file {stem}", symbol.name));
    }
    if doc.find(node, "extends").is_some() {
        out.bad("this symbol is only a variation of another one. Each part has to be complete");
    }
    let says = |name: &str| field(doc, node, name).filter(|t| !matches!(&**t, "" | "~"));
    let reference = says("Reference").unwrap_or_default();
    if reference.is_empty() || !reference.chars().all(|c| c.is_ascii_uppercase()) {
        out.bad("Reference has to be letters such as U, Q or J");
    }
    if says("Value").is_none_or(|v| letters(&v) != letters(&symbol.name)) {
        out.bad("Value has to be the name of the part");
    }
    if says("Description").is_none_or(|d| d.chars().count() < 8) {
        out.bad("Description has to say what the part is, or nobody finds it");
    }
    if says("Datasheet").is_none_or(|d| !is_page(&d)) {
        out.bad("Datasheet has to be the address of its data sheet, at the maker if possible");
    }
    if says("Manufacturer").is_none() {
        out.bad("Manufacturer is missing");
    }
    if symbol.pins.is_empty() {
        out.bad("this symbol has no pins");
        return Some(symbol);
    }
    let mut seen: HashMap<(String, u32), &str> = HashMap::new();
    let (mut twice, mut off) = (BTreeSet::new(), Vec::new());
    for pin in &symbol.pins {
        for number in stacked_numbers(&pin.number) {
            if number.trim().is_empty() {
                out.bad(format!("the pin {} has no number", pin.name));
            }
            if seen.insert((number.clone(), pin.body), &pin.name).is_some() && !symbol.same_number_joined {
                twice.insert(number);
            }
        }
        if pin.at.x % GRID != 0 || pin.at.y % GRID != 0 {
            off.push(pin.number.clone());
        }
    }
    if !twice.is_empty() {
        let twice: Vec<String> = twice.into_iter().collect();
        out.bad(format!("there is more than one pin with the number {}", some(&twice)));
    }
    if !off.is_empty() {
        out.bad(format!("wires can't meet the pins {}: they are off the grid of 1.27 mm", some(&off)));
    }
    let mut places: HashMap<(i32, i32, u32, u32), &ecad_schematic::LibPin> = HashMap::new();
    for pin in symbol.pins.iter().filter(|p| p.kind != PinKind::NoConnect) {
        let at = (pin.at.x, pin.at.y, pin.unit, pin.body);
        if let Some(other) = places.insert(at, pin)
            && other.name != pin.name
        {
            out.bad(format!("the pins {} and {} lie on each other, so a wire would join them", other.name, pin.name));
        }
    }
    let unsure: Vec<String> =
        symbol.pins.iter().filter(|p| p.kind == PinKind::Unspecified).map(|p| p.number.clone()).collect();
    if !unsure.is_empty() {
        out.look(format!("nobody said what kind of pin {} is, so mistakes there aren't found", some(&unsure)));
    }
    if reference == "U" && !symbol.pins.iter().any(|p| p.kind == PinKind::PowerIn) {
        out.look("no pin takes a supply. Is that right for a chip?");
    }
    Some(symbol)
}

/// Whether the pins of a symbol and the pads of its footprint go together.
fn pads(doc: &Doc, symbol: &LibSymbol, own: &HashMap<String, Doc>, known: &Libraries, out: &mut Findings) {
    let Some(node) = doc.find(doc.root(), "symbol") else { return };
    let Some(id) = field(doc, node, "Footprint").filter(|f| !f.is_empty()) else {
        return out.bad("Footprint is missing");
    };
    let pairing = match (own.get(&id), known.footprint(&id)) {
        (Some(footprint), _) => Pairing::new(doc, footprint),
        (None, Ok(footprint)) => Pairing::new(doc, &footprint.doc),
        (None, Err(_)) => return out.bad(format!("there is no footprint {id}")),
    };
    if !pairing.pins.is_empty() {
        out.bad(format!("{id} has no pad for the pins {}", some(&pairing.pins)));
    }
    // A pin that is connected to nothing inside still tells what its pad is.
    let is_open = |n: &&String| !symbol.pins.iter().any(|p| p.number == **n && p.kind == PinKind::NoConnect);
    let lone: Vec<String> = pairing.pads.iter().filter(is_open).cloned().collect();
    if !lone.is_empty() {
        out.look(format!("no pin has the pads {} of {id}", some(&lone)));
    }
}

/// Pads may touch if their pins are one signal, as the two rows of a USB-C plug or the drain of a
/// transistor. Otherwise it is a short.
fn shorts(doc: &Doc, symbol: &LibSymbol, touching: &HashMap<String, Vec<[String; 2]>>, out: &mut Findings) {
    let id = doc.find(doc.root(), "symbol").and_then(|n| field(doc, n, "Footprint"));
    let Some(pairs) = id.as_ref().and_then(|id| touching.get(id)) else { return };
    let mut names: HashMap<String, &str> = HashMap::new();
    for pin in &symbol.pins {
        names.extend(stacked_numbers(&pin.number).into_iter().map(|n| (n, &*pin.name)));
    }
    let is_short = |[a, b]: &&[String; 2]| names.get(a).zip(names.get(b)).is_some_and(|(a, b)| a != b);
    let all: Vec<String> = pairs.iter().filter(is_short).map(|[a, b]| format!("{a} and {b}")).collect();
    if !all.is_empty() {
        out.bad(format!("these pads touch each other, but their pins are not the same signal: {}", some(&all)));
    }
}

/// A pad as it lies on the board, in millimetres.
struct Pad {
    number: String,
    at: [f64; 2],
    half: [f64; 2],
    layers: Vec<String>,
}

fn numbers(doc: &Doc, node: NodeId) -> Vec<f64> {
    (0..3).map_while(|i| doc.text(doc.arg(node, i)?).parse().ok()).collect()
}

fn footprint(
    doc: &Doc,
    stem: &str,
    models: &BTreeSet<String>,
    used: &mut BTreeSet<String>,
    out: &mut Findings,
) -> Vec<[String; 2]> {
    let root = doc.root();
    if doc.head(root) != Some("footprint") {
        out.bad("this is not a footprint of KiCad 6 or newer");
        return Vec::new();
    }
    if doc.arg(root, 0).is_none_or(|a| doc.text(a) != stem) {
        out.bad(format!("the footprint has another name than its file {stem}"));
    }
    let mut pads: Vec<Pad> = Vec::new();
    for pad in doc.find_all(root, "pad") {
        let text = |i| doc.arg(pad, i).map(|a| doc.text(a).into_owned()).unwrap_or_default();
        let list = |name: &str| doc.find(pad, name).map(|n| numbers(doc, n)).unwrap_or_default();
        let (at, size, drill) = (list("at"), list("size"), list("drill"));
        let (&[x, y, ..], &[w, h, ..]) = (&at[..], &size[..]) else {
            out.bad(format!("the pad {} has no place or size", text(0)));
            continue;
        };
        if let Some(&hole) = drill.first()
            && text(1) == "thru_hole"
            && hole >= w.min(h)
        {
            out.bad(format!("the hole of the pad {} is as large as the pad, so no copper is left", text(0)));
        }
        let layers = doc.find(pad, "layers").into_iter().flat_map(|l| (0..).map_while(move |i| doc.arg(l, i)));
        let layers = layers.map(|a| doc.text(a).into_owned()).collect();
        // Turned by other angles, or of a free shape, it is taken as smaller than it is.
        let turned = at.get(2).copied().unwrap_or(0.0).rem_euclid(180.0);
        let half = match turned {
            0.0 => [w / 2.0, h / 2.0],
            90.0 => [h / 2.0, w / 2.0],
            _ => [w.min(h) / 2.0 * 0.7; 2],
        };
        pads.push(Pad { number: text(0), at: [x, y], half, layers });
    }
    if pads.is_empty() {
        out.bad("this footprint has no pads");
    }
    let copper = |p: &Pad, side: &str| p.layers.iter().any(|l| l == side || l == "*.Cu");
    let mut shorts = BTreeSet::new();
    for (i, a) in pads.iter().enumerate() {
        for b in &pads[i + 1..] {
            let is_apart = (0..2).any(|k| (a.at[k] - b.at[k]).abs() >= a.half[k] + b.half[k] - 1e-6);
            let is_same_side = ["F.Cu", "B.Cu"].iter().any(|s| copper(a, s) && copper(b, s));
            if !is_apart && is_same_side && a.number != b.number && !a.number.is_empty() && !b.number.is_empty() {
                shorts.insert([a.number.clone(), b.number.clone()]);
            }
        }
    }
    if !shorts.is_empty() {
        let shorts: Vec<String> = shorts.iter().map(|[a, b]| format!("{a} and {b}")).collect();
        out.look(format!("these pads touch each other: {}. Is that meant?", some(&shorts)));
    }
    let has = |ending: &str| {
        doc.children(root).any(|c| {
            let layer = doc.find(c, "layer").and_then(|l| doc.arg(l, 0));
            layer.is_some_and(|l| doc.text(l).ends_with(ending))
        })
    };
    if !has(".CrtYd") {
        out.bad("the courtyard is missing, which keeps other parts away");
    }
    if !has(".SilkS") {
        out.look("nothing is printed around the part");
    }
    if doc.find(root, "attr").is_none() {
        out.look("nothing says if this part is soldered on the surface or through holes");
    }
    let mut any = false;
    for name in doc.find_all(root, "model").filter_map(|m| doc.arg(m, 0)) {
        any = true;
        let path = doc.text(name).into_owned();
        if let Some(own) = path.strip_prefix(FOLDER_VARIABLE).map(|p| p.trim_start_matches('/')) {
            if models.contains(own) {
                used.insert(own.to_owned());
            } else {
                out.bad(format!("the 3D file {own} is missing"));
            }
        } else if !path.starts_with("${KICAD") && !path.starts_with("kicad-embed://") {
            out.bad(format!("a 3D file has to be named like {FOLDER_VARIABLE}/Maker.3dshapes/part.step"));
        }
    }
    if !any {
        out.look("this part has no 3D file. Falkonda makes a plain body for it");
    }
    shorts.into_iter().collect()
}
