//! Draws a ready block on a page of its own.

use crate::Refusal;
use crate::draw::label;
use ecad_edit::values::quoted;
use ecad_edit::{EditError, new_id};
use ecad_geom::{Pt, format_mm, pt};
use ecad_library::{Libraries, Places};
use ecad_schematic::{Design, EditAll, Page, Renumber, Shape};
use ecad_sexpr::{Doc, NodeId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Steps of 1.27 mm, from the frame at the upper left corner of the page.
pub type At = (i32, i32);

fn place((x, y): At) -> Pt {
    pt((x + 6) * 1_270_000, y * 1_270_000)
}

/// How a part stands. Parts with two pins have pin 1 at the top, and diodes at the left.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Turned {
    No,
    /// By a quarter: a resistor lies with pin 1 at the left.
    Left,
    /// A diode stands with its cathode at the top.
    Right,
}

/// A part, and what the person is told about it.
#[derive(Clone, Debug)]
pub struct Item {
    pub symbol: &'static str,
    pub at: At,
    pub turn: Turned,
    pub value: String,
    pub footprint: &'static str,
    /// What it is for. Empty for signs of the supply.
    pub role: &'static str,
    pub why: String,
}

#[derive(Clone, Debug, Default)]
pub struct Drawing {
    pub items: Vec<Item>,
    pub wires: Vec<Vec<At>>,
    /// Name, shape, place and whether the words go to the right.
    pub ports: Vec<(&'static str, Shape, At, bool)>,
    pub crosses: Vec<At>,
    /// Where the page says that ground has a source. Left out if the design says so already.
    pub ground_flag: Vec<At>,
    /// A part whose output is tied to ground, so that it is the source of it.
    pub at_ground: Option<&'static str>,
    pub words: (String, At),
}

impl Drawing {
    pub fn part(
        &mut self,
        symbol: &'static str,
        at: At,
        value: String,
        footprint: &'static str,
        role: &'static str,
        why: String,
    ) -> &mut Item {
        let turn = Turned::No;
        self.items.push(Item { symbol, at, turn, value, footprint, role, why });
        self.items.last_mut().expect("one was just added")
    }

    fn sign(&mut self, symbol: &'static str, at: At) {
        self.part(symbol, at, String::new(), "", "", String::new());
    }

    pub fn ground(&mut self, at: At) {
        self.sign("power:GND", at);
    }

    /// Ground at the right end of a wire.
    pub fn ground_aside(&mut self, at: At) {
        self.ground(at);
        self.turn_last(Turned::Left);
    }

    pub fn turn_last(&mut self, turn: Turned) {
        self.items.last_mut().expect("something was added").turn = turn;
    }

    /// Says that a net has a source, which the electrical check cannot know by itself.
    pub fn flag(&mut self, at: At) {
        self.sign("power:PWR_FLAG", at);
    }

    pub fn wire(&mut self, points: &[At]) {
        self.wires.push(points.to_vec());
    }

    /// Moves all of it.
    pub fn shift(&mut self, (x, y): At) {
        let places = self.items.iter_mut().map(|i| &mut i.at);
        let places = places.chain(self.wires.iter_mut().flatten());
        let places = places.chain(self.ports.iter_mut().map(|p| &mut p.2));
        let places = places.chain(&mut self.crosses).chain(&mut self.ground_flag);
        places.for_each(|at| *at = (at.0 + x, at.1 + y));
    }

    /// An upright part with two pins from `at` to the ground below it.
    pub fn grounded(
        &mut self,
        symbol: &'static str,
        (x, y): At,
        value: String,
        footprint: &'static str,
        role: &'static str,
        why: String,
    ) {
        self.part(symbol, (x, y + 3), value, footprint, role, why);
        self.wire(&[(x, y + 6), (x, y + 8)]);
        self.ground((x, y + 8));
    }

    /// The page, for a design whose top page is `like`, and which of `items` its parts are, in
    /// the order in which a design has them.
    pub fn page(
        &self,
        like: &Page,
        path: &Path,
        flag: bool,
    ) -> Result<(Page, Vec<usize>), Refusal> {
        let read = |e: String| Refusal::Read(path.to_owned(), e);
        let mut head = format!("(kicad_sch (version {})", like.version);
        for name in ["generator", "generator_version"] {
            let node = like.doc.find(like.doc.root(), name).and_then(|n| like.doc.arg(n, 0));
            if let Some(value) = node {
                head.push_str(&format!("({name} {})", quoted(&like.doc.text(value))));
            }
        }
        head.push_str(&format!("(uuid \"{}\")(paper \"A4\")(lib_symbols))", new_id()));
        let page = Page::parse(head).map_err(|e| read(e.to_string()))?;
        let mut items = self.items.clone();
        let mut wires = self.wires.clone();
        if let (Some(last), true) = (self.ground_flag.last(), flag) {
            wires.push(self.ground_flag.clone());
            let mut more = Drawing::default();
            more.flag(*last);
            items.append(&mut more.items);
        }
        let libraries = Libraries::with(&Places { built_in: true, ..Default::default() });
        let mut symbols: HashMap<&str, Doc> = HashMap::new();
        for item in &items {
            if !symbols.contains_key(item.symbol) {
                let found = libraries.symbol(item.symbol).map_err(|e| read(e.to_string()))?;
                let mut doc = found.doc;
                if self.at_ground == Some(item.symbol) && !flag {
                    // Ground has a source already, and two of them count as an error.
                    let text = doc.write(Default::default()).to_string();
                    let text = text.replace("(pin power_out ", "(pin passive ");
                    doc = Doc::parse(text).map_err(|e| read(e.to_string()))?;
                }
                symbols.insert(item.symbol, doc);
            }
        }
        // Not next to the design: nothing there has a say in it.
        let mut design = Design::new(&PathBuf::from("ready.kicad_sch"), page);
        let nodes = design.edit_all("Draw", |all| self.draw(all, &items, &wires, &symbols))?;
        let real = (0..design.parts.len()).filter(|i| !design.is_virtual(*i));
        let parts = real.filter_map(|i| {
            let node = design.symbol(&design.parts[i]).node;
            nodes.iter().position(|n| *n == node)
        });
        let parts = parts.collect();
        let text = design.pages[0].1.doc.write(Default::default()).to_string();
        Ok((Page::parse(text).map_err(|e| read(e.to_string()))?, parts))
    }

    fn draw(
        &self,
        all: &mut EditAll,
        items: &[Item],
        wires: &[Vec<At>],
        symbols: &HashMap<&str, Doc>,
    ) -> Result<Vec<NodeId>, EditError> {
        let mut e = all.page(0);
        let mut nodes = Vec::new();
        for item in items {
            let at = place(item.at);
            let node = e.add_symbol(&symbols[item.symbol], item.symbol, at, 1)?;
            if item.turn != Turned::No {
                e.rotate(&[node], at, item.turn == Turned::Left)?;
            }
            if !item.value.is_empty() {
                e.set_field(node, "Value", &item.value)?;
            }
            if !item.footprint.is_empty() {
                e.set_field(node, "Footprint", item.footprint)?;
            }
            nodes.push(node);
        }
        for wire in wires {
            let points: Vec<Pt> = wire.iter().map(|p| place(*p)).collect();
            e.add_wire(&points, false)?;
        }
        for (name, shape, at, right) in &self.ports {
            let out = pt(if *right { 1 } else { -1 }, 0);
            e.add(&label("hierarchical_label", name, Some(*shape), place(*at), out))?;
        }
        for at in &self.crosses {
            let at = place(*at);
            e.add(&format!("(no_connect (at {} {}))", format_mm(at.x), format_mm(at.y)))?;
        }
        let at = place(self.words.1);
        e.add(&format!(
            "(text {} (at {} {} 0) (effects (font (size 1.27 1.27)) (justify left top)))",
            quoted(&self.words.0),
            format_mm(at.x),
            format_mm(at.y)
        ))?;
        for at in all.refresh().pages[0].1.missing_junctions() {
            let at = format!("(at {} {})", format_mm(at.x), format_mm(at.y));
            all.page(0).add(&format!("(junction {at} (diameter 0) (color 0 0 0 0))"))?;
        }
        all.number_symbols(0, &nodes, Renumber::New)?;
        let drawn: Vec<NodeId> =
            nodes.iter().zip(items).filter(|(_, i)| !i.role.is_empty()).map(|(n, _)| *n).collect();
        ecad_scene::place_fields(all, 0, &drawn, false)?;
        Ok(nodes)
    }
}
