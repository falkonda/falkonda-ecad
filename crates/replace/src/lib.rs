//! Finds words in a schematic, on all its sheets, and on a board, and puts others in their place.

use ecad_board::{Board, EditError};
use ecad_schematic::{Design, DrawingKind, LabelKind, Nets, Power, unescape};
use ecad_sexpr::NodeId;
use ecad_sexpr::markup::escape_net_name;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What a change is called.
pub const NAME: &str = "Find and replace";

/// What the words are.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Kind {
    /// Labels, supplies and pins of sheets, which name nets.
    Net,
    Value,
    /// Such as `R12`.
    Name,
    /// Footprints, datasheets, numbers of the maker and so on.
    Field,
    /// What is only there to be read.
    Text,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Net, Kind::Value, Kind::Name, Kind::Field, Kind::Text];

    /// The word for it in a command.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Net => "nets",
            Kind::Value => "values",
            Kind::Name => "names",
            Kind::Field => "fields",
            Kind::Text => "texts",
        }
    }
}

/// What is looked for.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Wish {
    pub what: String,
    pub with: String,
    /// Capital letters count.
    pub case: bool,
    /// Only where nothing else stands beside it.
    pub whole: bool,
}

/// Where something was found.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Spot {
    Page { page: usize, node: NodeId },
    /// The name of a part, by its place among all.
    Part(usize),
    Board(NodeId),
}

/// Why it is better not replaced, or can't be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// There is such a net already, and both would be one.
    Joins,
    /// Another part has this name.
    Taken,
    /// Nothing would be left of it.
    Empty,
}

impl Trouble {
    /// Whether it can be done anyway.
    pub fn is_allowed(self) -> bool {
        self != Trouble::Empty
    }

    pub fn words(self) -> &'static str {
        match self {
            Trouble::Joins => "there is such a net already, and the two would be joined",
            Trouble::Taken => "another part has this name",
            Trouble::Empty => "nothing would be left of it",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Hit {
    pub spot: Spot,
    pub kind: Kind,
    /// What it belongs to: the name of a part and of its field, or what it is.
    pub of: String,
    /// The first sheet it is on. None for a board.
    pub sheet: Option<usize>,
    pub before: String,
    pub after: String,
    pub trouble: Option<Trouble>,
}

impl Wish {
    /// The words with all of it replaced, or `None` if it is not in there.
    pub fn replaced(&self, words: &str) -> Option<String> {
        if self.what.is_empty() {
            return None;
        }
        let same = |a: char, b: char| a == b || (!self.case && a.to_lowercase().eq(b.to_lowercase()));
        let what: Vec<char> = self.what.chars().collect();
        let chars: Vec<char> = words.chars().collect();
        if self.whole {
            let is_it = chars.len() == what.len() && chars.iter().zip(&what).all(|(a, b)| same(*a, *b));
            return is_it.then(|| self.with.clone());
        }
        let (mut out, mut i, mut found) = (String::new(), 0, false);
        while i < chars.len() {
            let here = &chars[i..];
            if here.len() >= what.len() && here.iter().zip(&what).all(|(a, b)| same(*a, *b)) {
                out += &self.with;
                i += what.len();
                found = true;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        found.then_some(out)
    }

    fn hit(&self, spot: Spot, kind: Kind, of: String, sheet: Option<usize>, before: String) -> Option<Hit> {
        let after = self.replaced(&before)?;
        // Only the words themselves count, such as with other capital letters.
        let trouble = (after.trim().is_empty() && !matches!(kind, Kind::Value | Kind::Field)).then_some(Trouble::Empty);
        Some(Hit { spot, kind, of, sheet, before, after, trouble })
    }
}

/// Where a name of a net holds: on one page, or everywhere.
type Reach = Option<usize>;

/// All places in a schematic, sheet by sheet.
pub fn in_design(design: &Design, wish: &Wish) -> Vec<Hit> {
    let mut out: Vec<Hit> = Vec::new();
    let mut reach: HashMap<NodeId, Reach> = HashMap::new();
    let mut names: HashSet<(Reach, String)> = HashSet::new();
    let mut seen = HashSet::new();
    for (s, sheet) in design.sheets.iter().enumerate() {
        // The same page can be there several times. Only the names of parts differ then.
        let is_first = seen.insert(sheet.page);
        for p in sheet.parts.clone() {
            let part = &design.parts[p];
            if !design.is_virtual(p) {
                out.extend(wish.hit(Spot::Part(p), Kind::Name, "part".to_owned(), Some(s), part.reference.clone()));
            }
        }
        if !is_first {
            continue;
        }
        let (page, number) = (design.page(s), sheet.page);
        let spot = |node| Spot::Page { page: number, node };
        for (i, symbol) in page.symbols.iter().enumerate() {
            let power = page.lib(symbol).map_or(Power::No, |l| l.power);
            let name = &design.parts[sheet.parts.start + i].reference;
            for f in &symbol.fields {
                let words = unescape(&f.value);
                match (f.name.as_str(), power) {
                    ("Reference", _) => {}
                    ("Value", Power::No) => out.extend(wish.hit(spot(f.node), Kind::Value, name.clone(), Some(s), words)),
                    ("Value", _) => {
                        let to = if power == Power::Local { Some(number) } else { None };
                        names.insert((to, words.clone()));
                        reach.insert(f.node, to);
                        out.extend(wish.hit(spot(f.node), Kind::Net, "supply".to_owned(), Some(s), words));
                    }
                    (_, Power::No) => {
                        let of = format!("{name} {}", f.name);
                        out.extend(wish.hit(spot(f.node), Kind::Field, of, Some(s), words));
                    }
                    _ => {}
                }
            }
        }
        for l in &page.labels {
            let words = unescape(&l.text);
            let to = if l.kind == LabelKind::Global { None } else { Some(number) };
            names.insert((to, words.clone()));
            reach.insert(l.node, to);
            out.extend(wish.hit(spot(l.node), Kind::Net, "label".to_owned(), Some(s), words));
        }
        for d in &page.directives {
            let fields = d.fields.iter();
            out.extend(fields.filter_map(|f| {
                wish.hit(spot(f.node), Kind::Field, format!("flag {}", f.name), Some(s), unescape(&f.value))
            }));
        }
        for symbol in &page.sheets {
            let own = symbol.fields.iter().find(|f| matches!(&*f.name, "Sheetname" | "Sheet name"));
            out.extend(own.and_then(|f| {
                wish.hit(spot(f.node), Kind::Text, "name of a sheet".to_owned(), Some(s), unescape(&f.value))
            }));
            for pin in &symbol.pins {
                let of = format!("pin of sheet {}", symbol.name);
                // It goes with the label on the sheet below, which is what can join nets.
                out.extend(wish.hit(spot(pin.node), Kind::Net, of, Some(s), unescape(&pin.name)));
            }
        }
        for d in &page.drawings {
            let words = match &d.kind {
                DrawingKind::Note(n) => &n.text,
                DrawingKind::Box(b) => &b.text,
                _ => continue,
            };
            out.extend(wish.hit(spot(d.node), Kind::Text, "text".to_owned(), Some(s), unescape(words)));
        }
    }
    // A name that goes away can be taken.
    for h in out.iter().filter(|h| h.kind == Kind::Net) {
        if let Spot::Page { node, .. } = h.spot
            && let Some(to) = reach.get(&node)
        {
            names.remove(&(*to, h.before.clone()));
        }
    }
    let replaced: HashSet<usize> = out.iter().filter_map(|h| if let Spot::Part(p) = h.spot { Some(p) } else { None }).collect();
    let taken: HashSet<&str> =
        (0..design.parts.len()).filter(|p| !replaced.contains(p)).map(|p| &*design.parts[p].reference).collect();
    // Different parts that would get one name. The units of a part share theirs.
    let mut given: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for h in out.iter().filter(|h| h.kind == Kind::Name) {
        given.entry(&h.after).or_default().insert(&h.before);
    }
    let twice: HashSet<String> = given.iter().filter(|g| g.1.len() > 1).map(|g| (*g.0).to_owned()).collect();
    let mut joined: HashMap<(Reach, String), BTreeSet<String>> = HashMap::new();
    for h in out.iter().filter(|h| h.kind == Kind::Net) {
        if let Spot::Page { node, .. } = h.spot
            && let Some(to) = reach.get(&node)
        {
            joined.entry((*to, h.after.clone())).or_default().insert(h.before.clone());
        }
    }
    for h in &mut out {
        if h.trouble.is_some() || h.after == h.before {
            continue;
        }
        h.trouble = match (h.kind, h.spot) {
            (Kind::Name, _) if !h.after.ends_with('?') && (taken.contains(&*h.after) || twice.contains(&h.after)) => {
                Some(Trouble::Taken)
            }
            (Kind::Net, Spot::Page { node, .. }) => reach.get(&node).and_then(|to| {
                let key = (*to, h.after.clone());
                let joins = names.contains(&key) || joined.get(&key).is_some_and(|b| b.len() > 1);
                joins.then_some(Trouble::Joins)
            }),
            _ => None,
        };
    }
    out.retain(|h| h.after != h.before);
    out
}

/// All places on a board. Of its parts only `with_parts`, as what they are called comes from the schematic.
pub fn in_board(board: &Board, wish: &Wish, with_parts: bool) -> Vec<Hit> {
    let mut out = Vec::new();
    if with_parts {
        for f in &board.footprints {
            let name = f.reference();
            for t in &f.texts {
                let (kind, of) = match t.field.as_deref() {
                    Some("Reference") => (Kind::Name, "part".to_owned()),
                    Some("Value") => (Kind::Value, name.to_owned()),
                    Some(field) => (Kind::Field, format!("{name} {field}")),
                    None => continue,
                };
                out.extend(wish.hit(Spot::Board(t.node), kind, of, None, t.text.clone()));
            }
        }
        let gone: HashSet<String> = out.iter().filter(|h| h.kind == Kind::Name).map(|h| h.before.clone()).collect();
        let taken: HashSet<&str> = board.footprints.iter().map(|f| f.reference()).filter(|r| !gone.contains(*r)).collect();
        for h in out.iter_mut().filter(|h| h.kind == Kind::Name && h.trouble.is_none()) {
            h.trouble = taken.contains(&*h.after).then_some(Trouble::Taken);
        }
    }
    let texts = board.texts.iter().map(|t| ("text", t));
    let texts = texts.chain(board.text_boxes.iter().map(|t| ("text", &t.text)));
    let texts = texts.chain(board.barcodes.iter().map(|b| ("barcode", &b.text)));
    out.extend(texts.filter_map(|(of, t)| wish.hit(Spot::Board(t.node), Kind::Text, of.to_owned(), None, t.text.clone())));
    out.retain(|h| h.after != h.before);
    out
}

/// Puts the new words into a schematic, as one change.
pub fn change_design<'a>(design: &mut Design, hits: impl IntoIterator<Item = &'a Hit>) -> Result<(), EditError> {
    let hits: Vec<&Hit> = hits.into_iter().filter(|h| h.trouble.is_none_or(Trouble::is_allowed)).collect();
    design.edit_all(NAME, |all| {
        for h in hits {
            match h.spot {
                Spot::Part(p) => all.name(p, h.after.trim())?,
                Spot::Page { page, node } => {
                    let words = if h.kind == Kind::Net { escape_net_name(&h.after) } else { h.after.clone() };
                    all.page(page).set_text(node, &words)?;
                }
                Spot::Board(_) => {}
            }
        }
        Ok(())
    })
}

/// The same for a board.
pub fn board_texts<'a>(hits: impl IntoIterator<Item = &'a Hit>) -> Vec<(NodeId, String)> {
    let hits = hits.into_iter().filter(|h| h.trouble.is_none_or(Trouble::is_allowed));
    hits.filter_map(|h| if let Spot::Board(node) = h.spot { Some((node, h.after.clone())) } else { None }).collect()
}

/// Names of nets in the rules that fitted a net before and fit none now, each with its class.
pub fn lost_rules(before: &Design, after: &Design) -> Vec<(String, String)> {
    let names = |d: &Design| Nets::new(d).all.into_iter().map(|n| n.name).collect::<Vec<_>>();
    let (old, new) = (names(before), names(after));
    let all = before.project.classes.patterns.iter();
    let lost = all.filter(|p| old.iter().any(|n| p.fits(n)) && !new.iter().any(|n| p.fits(n)));
    lost.map(|p| (p.text.clone(), p.class.clone())).collect()
}
