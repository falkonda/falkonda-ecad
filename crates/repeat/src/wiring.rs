//! What a board says about its circuits: which sheet a part is drawn on, what it looks like, and what it is
//! wired to.

use ecad_board::{Board, NetId};
use ecad_roles::Roles;
use std::collections::{BTreeMap, HashMap};

pub struct Wiring<'a> {
    pub board: &'a Board,
    pub roles: &'a Roles,
    /// The way from the first page to the symbol of each part, as ids of sheets and at last of the symbol.
    pub paths: Vec<Vec<&'a str>>,
    /// The same number means the same footprint with the same pads.
    pub looks: Vec<String>,
    /// The letters and the number of each reference.
    pub names: Vec<(&'a str, u64)>,
}

/// The number that a name such as `R17` ends with.
pub(crate) fn numbered(name: &str) -> (&str, u64) {
    let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
    (letters, name[letters.len()..].parse().unwrap_or(0))
}

impl<'a> Wiring<'a> {
    pub fn new(board: &'a Board, roles: &'a Roles) -> Wiring<'a> {
        let path = |f: &ecad_board::Footprint| -> Option<Vec<&'a str>> {
            let node = board.doc.find(f.node, "path")?;
            let text = board.doc.raw(board.doc.arg(node, 0)?).trim_matches('"');
            Some(text.split('/').filter(|s| !s.is_empty()).collect())
        };
        let look = |f: &ecad_board::Footprint| {
            let mut numbers: Vec<&str> = f.pads.iter().map(|p| p.number.as_str()).collect();
            numbers.sort_unstable();
            format!("{} {}", f.lib_id.rsplit(':').next().unwrap_or(""), numbers.join(","))
        };
        Wiring {
            board,
            roles,
            paths: board.footprints.iter().map(|f| path(f).unwrap_or_default()).collect(),
            looks: board.footprints.iter().map(look).collect(),
            names: board.footprints.iter().map(|f| numbered(f.reference())).collect(),
        }
    }

    /// The net of the pad with this number, and with this place among those of the same number.
    pub(crate) fn net_of(&self, part: usize, number: &str, nth: usize) -> Option<NetId> {
        let mut same = self.roles.parts[part].pads.iter().filter(|p| p.number == number);
        same.clone().nth(nth).or_else(|| same.next()).map(|p| p.net)
    }

    /// The nets on which there is nothing but these parts.
    pub(crate) fn inner(&self, parts: &[usize]) -> Vec<bool> {
        let mut is_own = vec![false; self.board.footprints.len()];
        parts.iter().for_each(|&p| is_own[p] = true);
        let is_inner = |net: &ecad_roles::Net| net.pads.len() > 1 && net.pads.iter().all(|r| is_own[r.part as usize]);
        self.roles.nets.iter().map(is_inner).collect()
    }

    /// What people call the sheet that a part is on, at this depth.
    pub(crate) fn sheet_name(&self, part: usize, depth: usize) -> Option<String> {
        let doc = &self.board.doc;
        let node = doc.find(self.board.footprints[part].node, "sheetname")?;
        let text = doc.text(doc.arg(node, 0)?);
        text.split('/').filter(|s| !s.is_empty()).nth(depth.checked_sub(1)?).map(str::to_owned)
    }

    /// Sheets that the schematic uses several times, each time with its parts in the same order.
    pub fn sheets(&self) -> Vec<Vec<Circuit>> {
        // Each use of a sheet, with the ways from there to its symbols.
        let mut uses: BTreeMap<&[&str], BTreeMap<&[&str], usize>> = BTreeMap::new();
        for (i, path) in self.paths.iter().enumerate() {
            for depth in 1..path.len() {
                uses.entry(&path[..depth]).or_default().insert(&path[depth..], i);
            }
        }
        let mut first: HashMap<&[&str], usize> = HashMap::new();
        let mut groups: Vec<Vec<&[&str]>> = Vec::new();
        for (sheet, inside) in &uses {
            let known = inside.keys().find_map(|way| first.get(way).copied());
            let group = known.unwrap_or_else(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[group].push(sheet);
            inside.keys().for_each(|way| _ = first.entry(way).or_insert(group));
        }
        let circuit = |sheet: &[&str], order: &[&[&str]]| {
            let inside = &uses[sheet];
            let parts: Vec<Option<usize>> = order.iter().map(|way| inside.get(way).copied()).collect();
            let name = inside.values().find_map(|&p| self.sheet_name(p, sheet.len()));
            let name = name.unwrap_or_else(|| self.main(&parts.iter().flatten().copied().collect::<Vec<_>>()));
            Circuit { name, parts, is_sheet: true }
        };
        let mut out: Vec<Vec<Circuit>> = Vec::new();
        for group in groups.into_iter().filter(|g| g.len() > 1) {
            let mut order: Vec<&[&str]> = group.iter().flat_map(|s| uses[s].keys().copied()).collect();
            order.sort_unstable();
            order.dedup();
            let mut all: Vec<Circuit> = group.into_iter().map(|s| circuit(s, &order)).collect();
            all.sort_by(|a, b| by_number(&a.name, &b.name).then(a.parts.cmp(&b.parts)));
            out.push(all);
        }
        out
    }

    /// The part that people name a circuit by: the one with the most pads.
    pub(crate) fn main(&self, parts: &[usize]) -> String {
        let main = parts.iter().max_by_key(|&&p| (self.board.footprints[p].pads.len(), std::cmp::Reverse(p)));
        main.map_or(String::new(), |&p| self.board.footprints[p].reference().to_owned())
    }
}

/// Names in the order that people count: `ch2` before `ch10`.
pub(crate) fn by_number(a: &str, b: &str) -> std::cmp::Ordering {
    let (a1, b1) = (numbered(a), numbered(b));
    (a1.0, a1.1, a).cmp(&(b1.0, b1.1, b))
}

/// A circuit that is there several times.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Circuit {
    /// Of its sheet, or of its largest part.
    pub name: String,
    /// The places of its parts in the board's list. In another one of its kind, the same place in this list
    /// holds the part that does the same. `None` where that one is missing.
    pub parts: Vec<Option<usize>>,
    /// It is a sheet of the schematic, and not only wired the same way.
    pub is_sheet: bool,
}

impl Circuit {
    pub fn all(&self) -> impl Iterator<Item = usize> {
        self.parts.iter().flatten().copied()
    }
}
