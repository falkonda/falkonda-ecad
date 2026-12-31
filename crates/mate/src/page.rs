//! The schematic: each plug with its nets, and the supplies that come with them.

use crate::Pair;
use ecad_blocks::draw::{label, width};
use ecad_edit::{EditError, new_id};
use ecad_geom::{MM, Nm, Pt, format_mm, pt};
use ecad_library::Libraries;
use ecad_product::{Member, Net, at_other_end};
use ecad_roles::NetKind;
use ecad_schematic::{BLANK, Design, EditAll, Page, Renumber, Shape};
use ecad_sexpr::{Doc, NodeId};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Half the distance between two pins.
const STEP: Nm = 1_270_000;
/// From a pin to its name.
const STUB: i32 = 2;
/// Papers by their size in millimetres.
const PAPERS: [(&str, [i32; 2]); 4] = [("A4", [297, 210]), ("A3", [420, 297]), ("A2", [594, 420]), ("A1", [841, 594])];

pub struct Drawn {
    pub text: String,
    pub notes: Vec<String>,
}

/// On the grid of the pins.
fn grid(mm: f64) -> Nm {
    (mm / 2.54).round() as Nm * 2 * STEP
}

/// What each net of the other board is called on the new one.
struct Names<'a> {
    member: &'a Member,
    of: BTreeMap<usize, String>,
    supplies: Vec<usize>,
    made_up: usize,
}

impl Names<'_> {
    /// `shared` are the names that several nets have.
    fn take(&mut self, net: usize, plug: &str, number: &str, shared: &[String]) {
        if self.of.contains_key(&net) {
            return;
        }
        let known: &Net = &self.member.nets[net];
        let name = match known.title() {
            // Two nets of different sheets may have one name, but are not one net.
            Some(title) if shared.contains(&title) => known.name.trim_matches('/').replace('/', "_"),
            Some(title) if known.kind == NetKind::Signal => at_other_end(&title),
            Some(title) => title,
            None => {
                self.made_up += 1;
                format!("{plug}_{number}")
            }
        };
        let is_taken = |of: &BTreeMap<usize, String>, n: &str| of.values().any(|o| o == n);
        let name = if is_taken(&self.of, &name) {
            (2..).map(|k| format!("{name}_{k}")).find(|n| !is_taken(&self.of, n)).unwrap_or(name)
        } else {
            name
        };
        if known.kind != NetKind::Signal {
            self.supplies.push(net);
        }
        self.of.insert(net, name);
    }
}

struct Sheet<'a> {
    names: Names<'a>,
    libraries: &'a Libraries,
    places: Vec<Pt>,
    supplies: Pt,
    /// From a pin to the sign of its supply, in steps: past the names of the other pins.
    far: i32,
}

/// Draws all plugs on one page, and says what each is called there.
pub fn draw(member: &Member, board: &str, pairs: &mut [Pair], libraries: &Libraries) -> Result<Drawn, String> {
    let mut names = Names { member, of: BTreeMap::new(), supplies: Vec::new(), made_up: 0 };
    let mut all: Vec<usize> = pairs.iter().flat_map(|p| p.part.pins.iter().filter_map(|p| p.net)).collect();
    all.sort_unstable();
    all.dedup();
    let mut titles: Vec<String> = all.iter().filter_map(|n| member.nets[*n].title()).collect();
    titles.sort();
    let shared: Vec<String> = titles.windows(2).filter(|w| w[0] == w[1]).map(|w| w[0].clone()).collect();
    for p in pairs.iter() {
        for pin in &p.part.pins {
            if let Some(net) = pin.net {
                names.take(net, &p.part.reference, &pin.number, &shared);
            }
        }
    }
    let longest = |is_supply: bool| {
        let all = names.of.iter().filter(|(n, _)| names.supplies.contains(n) == is_supply);
        all.map(|(_, name)| width(name)).max().unwrap_or(0)
    };
    let far = STUB + (longest(false) + STEP - 1) / STEP;
    let longest = far * STEP + longest(true);
    // Names on both sides of the symbol.
    let wide = 2 * longest + 24 * STEP;
    let high = |p: &Pair| {
        let count = p.part.contacts().count() as i32;
        let rows = if p.mate.symbol.contains("_02x") { count / 2 } else { count };
        (2 * rows + 14) * STEP
    };
    let side = longest + 34 * STEP;
    let room = |[w, h]: [i32; 2]| pt((w - 30) * MM, (h - 55) * MM);
    // Column by column, the supplies beside them.
    let fit = |size: Pt| -> Option<(Vec<Pt>, Pt)> {
        let (mut x, mut y) = (20 * MM, 20 * MM);
        let mut places = Vec::new();
        for p in pairs.iter() {
            if y + high(p) > size.y + 20 * MM && y > 20 * MM {
                (x, y) = (x + wide, 20 * MM);
            }
            if y + high(p) > size.y + 20 * MM {
                return None;
            }
            places.push(pt(x + wide / 2, y + high(p) / 2));
            y += high(p);
        }
        let ends = names.supplies.len() as i32 * 12 * STEP;
        (x + wide + side <= size.x + 20 * MM && ends <= size.y).then(|| (places, pt(x + wide + 6 * STEP, 30 * MM)))
    };
    let found = PAPERS.iter().find_map(|(name, size)| Some((*name, fit(room(*size))?)));
    let (paper, (places, supplies)) = found.ok_or("these plugs need more room than a page has. Begin with fewer of them")?;
    let snap = |p: Pt| pt(grid(f64::from(p.x) / f64::from(MM)), grid(f64::from(p.y) / f64::from(MM)));
    let places = places.into_iter().map(snap).collect();
    let mut sheet = Sheet { names, libraries, places, supplies: snap(supplies), far };

    let blank = BLANK.replace("UUID", &new_id()).replace("(paper \"A4\")", &format!("(paper \"{paper}\")"));
    let page = Page::parse(blank).map_err(|e| e.to_string())?;
    // Not next to a design: nothing there has a say in it.
    let mut design = Design::new(&PathBuf::from("new.kicad_sch"), page);
    let mut trouble = None;
    let nodes = design.edit_all("Draw", |all| sheet.draw(all, board, pairs, &mut trouble)).map_err(|e| e.to_string())?;
    if let Some(why) = trouble {
        return Err(why);
    }
    for (p, node) in pairs.iter_mut().zip(nodes) {
        let own = design.parts.iter().find(|q| design.symbol(q).node == node);
        p.reference = own.map(|q| q.reference.clone()).ok_or("a plug got lost while it was drawn")?;
    }
    let mut notes = Vec::new();
    if sheet.names.made_up > 0 {
        notes.push(format!("{} nets have no name on {board}, so they are called after their pins", sheet.names.made_up));
    }
    Ok(Drawn { text: design.pages[0].1.doc.write(Default::default()), notes })
}

impl Sheet<'_> {
    fn library_symbol(&self, id: &str) -> Result<Doc, String> {
        self.libraries.symbol(id).map(|s| s.doc).map_err(|e| e.to_string())
    }

    fn draw(&mut self, all: &mut EditAll, board: &str, pairs: &[Pair], trouble: &mut Option<String>) -> Result<Vec<NodeId>, EditError> {
        let mut nodes = Vec::new();
        for (p, at) in pairs.iter().zip(&self.places) {
            let symbol = match self.library_symbol(&p.mate.symbol) {
                Ok(symbol) => symbol,
                Err(why) => {
                    *trouble = Some(why);
                    return Ok(nodes);
                }
            };
            let mut e = all.page(0);
            let node = e.add_symbol(&symbol, &p.mate.symbol, *at, 1)?;
            e.set_field(node, "Value", &format!("{board}.{}", p.part.reference))?;
            e.set_field(node, "Footprint", &p.mate.footprint)?;
            nodes.push(node);
        }
        for (p, node) in pairs.iter().zip(&nodes) {
            self.join(all, p, *node)?;
        }
        self.feed(all, trouble)?;
        for at in all.refresh().pages[0].1.missing_junctions() {
            let at = format!("(at {} {})", format_mm(at.x), format_mm(at.y));
            all.page(0).add(&format!("(junction {at} (diameter 0) (color 0 0 0 0))"))?;
        }
        all.number_symbols(0, &nodes, Renumber::New)?;
        ecad_scene::place_fields(all, 0, &nodes, false)?;
        Ok(nodes)
    }

    /// A short wire with the name of its net at each pin.
    fn join(&self, all: &mut EditAll, pair: &Pair, node: NodeId) -> Result<(), EditError> {
        let design = all.refresh();
        let Some(part) = design.parts.iter().find(|p| design.symbol(p).node == node) else { return Ok(()) };
        let ends: Vec<(String, Pt, u16)> = design.pins(part).map(|p| (p.pin.number.clone(), p.at, p.pin.angle)).collect();
        let mut e = all.page(0);
        for (number, at, angle) in ends {
            // A pin looks into its symbol.
            let out = match angle {
                0 => pt(-1, 0),
                180 => pt(1, 0),
                90 => pt(0, 1),
                _ => pt(0, -1),
            };
            let net = pair.part.pins.iter().find(|p| p.number == number).and_then(|p| p.net);
            let Some(name) = net.and_then(|n| self.names.of.get(&n)) else {
                e.add(&format!("(no_connect (at {} {}))", format_mm(at.x), format_mm(at.y)))?;
                continue;
            };
            // The sign of a supply holds on all pages, and so do its names.
            let is_supply = net.is_some_and(|n| self.names.supplies.contains(&n));
            let (head, shape) = if is_supply { ("global_label", Some(Shape::Passive)) } else { ("label", None) };
            let long = if is_supply { self.far } else { STUB } * STEP;
            let end = at + pt(out.x * long, out.y * long);
            e.add_wire(&[at, end], false)?;
            e.add(&label(head, name, shape, end, out))?;
        }
        Ok(())
    }

    /// The symbol of each supply, once, and that its power comes from outside.
    fn feed(&self, all: &mut EditAll, trouble: &mut Option<String>) -> Result<(), EditError> {
        let mut signs = Vec::new();
        for (i, net) in self.names.supplies.iter().enumerate() {
            let name = &self.names.of[net];
            let is_ground = self.names.member.nets[*net].kind == NetKind::Ground;
            // A name that the library doesn't have goes on a sign of the same look.
            let usual = if is_ground { "power:GND" } else { "power:VCC" };
            let own = format!("power:{name}");
            let id = if self.libraries.symbol(&own).is_ok() { &own } else { usual };
            let (sign, flag) = match (self.library_symbol(id), self.library_symbol("power:PWR_FLAG")) {
                (Ok(sign), Ok(flag)) => (sign, flag),
                (Err(why), _) | (_, Err(why)) => {
                    *trouble = Some(why);
                    return Ok(());
                }
            };
            let at = self.supplies + pt(0, i as i32 * 12 * STEP);
            let mut e = all.page(0);
            let node = e.add_symbol(&sign, id, at, 1)?;
            e.set_field(node, "Value", name)?;
            signs.push(node);
            let middle = at + pt(8 * STEP, 0);
            signs.push(e.add_symbol(&flag, "power:PWR_FLAG", middle, 1)?);
            e.add_wire(&[at, middle], false)?;
        }
        all.number_symbols(0, &signs, Renumber::New)?;
        Ok(())
    }
}
