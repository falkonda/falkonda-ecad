//! The parts of a schematic as a table: one line for each part, or for all that are alike, and a column for each field.

mod csv;

pub use csv::{read_csv, split, write_csv};

use ecad_edit::values::set_value;
use ecad_schematic::{Design, EditError, Symbol, natural_order, unescape};
use ecad_sexpr::NodeId;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What a change is called.
pub const NAME: &str = "Change parts in the table";
/// The column that tells whether a part is put on the board, with `yes` or `no`.
pub const FITTED: &str = "Fitted";
/// The first columns, also if no part has anything there.
const FIRST: [&str; 3] = ["Value", "Footprint", FITTED];

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The parts, such as `R1`, in order.
    pub names: Vec<String>,
    /// One for each column. `None` where the parts differ.
    pub cells: Vec<Option<String>>,
}

/// A new text for one field of some parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub names: Vec<String>,
    pub column: String,
    pub text: String,
}

/// `R1 to R4, R7`: names next to each other are drawn together.
pub fn short(names: &[String]) -> String {
    let split = |n: &str| {
        let letters = n.trim_end_matches(|c: char| c.is_ascii_digit());
        n[letters.len()..].parse::<u32>().ok().map(|k| (letters.to_owned(), k))
    };
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < names.len() {
        let mut end = i;
        while let (Some(a), Some(b)) = (split(&names[end]), names.get(end + 1).and_then(|n| split(n)))
            && a.0 == b.0
            && a.1.checked_add(1) == Some(b.1)
        {
            end += 1;
        }
        if end - i >= 2 {
            out.push(format!("{} to {}", names[i], names[end]));
        } else {
            out.extend(names[i..=end].iter().cloned());
        }
        i = end + 1;
    }
    out.join(", ")
}

fn text(symbol: &Symbol, column: &str) -> String {
    if column == FITTED {
        return if symbol.dnp { "no" } else { "yes" }.to_owned();
    }
    symbol.fields.iter().find(|f| f.name == column).map_or(String::new(), |f| unescape(&f.value))
}

/// The numbered parts of a design by name. Units of a part share its name.
fn parts(design: &Design) -> BTreeMap<String, Vec<usize>> {
    let mut all: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for p in design.real_parts() {
        let name = &design.parts[p].reference;
        if !name.ends_with('?') {
            all.entry(name.clone()).or_default().push(p);
        }
    }
    all
}

/// How many parts are not in the table, as they have no number yet and cannot be told apart.
pub fn without_number(design: &Design) -> usize {
    design.real_parts().into_iter().filter(|&p| design.parts[p].reference.ends_with('?')).count()
}

/// The parts of each line. `together` puts those with the same letters, value and footprint on one.
pub fn groups(design: &Design, together: bool) -> Vec<Vec<String>> {
    let mut all: Vec<_> = parts(design).into_iter().collect();
    all.sort_by(|a, b| natural_order(&a.0, &b.0));
    if !together {
        return all.into_iter().map(|(name, _)| vec![name]).collect();
    }
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut known = HashMap::new();
    for (name, all) in all {
        let own = design.symbol(&design.parts[all[0]]);
        let letters = name.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned();
        let at = *known.entry((letters, text(own, "Value"), text(own, "Footprint"))).or_insert(out.len());
        if at == out.len() {
            out.push(Vec::new());
        }
        out[at].push(name);
    }
    out
}

/// The table with a line for each of these groups.
pub fn table(design: &Design, groups: &[Vec<String>]) -> Table {
    let parts = parts(design);
    let symbol = |p: &usize| design.symbol(&design.parts[*p]);
    // Whether anything stands there, as those that are empty everywhere come last.
    let mut more: BTreeMap<&str, bool> = BTreeMap::new();
    for f in parts.values().flatten().flat_map(|p| &symbol(p).fields) {
        if !FIRST.contains(&&*f.name) && f.name != "Reference" && !f.name.starts_with("ki_") {
            *more.entry(&f.name).or_default() |= !f.value.trim().is_empty();
        }
    }
    let mut more: Vec<(&str, bool)> = more.into_iter().collect();
    more.sort_by_key(|m| !m.1);
    let more = more.into_iter().map(|m| m.0);
    let columns: Vec<String> = FIRST.into_iter().chain(more).map(str::to_owned).collect();
    let row = |names: &Vec<String>| {
        let all: Vec<&Symbol> = names.iter().filter_map(|n| parts.get(n)).flatten().map(symbol).collect();
        let one = |c: &String| {
            let mut texts = all.iter().map(|s| text(s, c));
            let first = texts.next()?;
            texts.all(|t| t == first).then_some(first)
        };
        Row { names: names.clone(), cells: columns.iter().map(one).collect() }
    };
    Table { rows: groups.iter().map(row).collect(), columns }
}

/// What a list of changes comes to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// Those that are really new.
    pub changes: Vec<Change>,
    /// Parts that are not there.
    pub unknown: Vec<String>,
    /// Parts of a sheet that is used several times are the same symbol, and cannot get different texts.
    pub clash: Vec<String>,
}

pub fn check(design: &Design, changes: &[Change]) -> Checked {
    let parts = parts(design);
    let (mut unknown, mut clash) = (BTreeSet::new(), BTreeSet::new());
    let mut asked: HashMap<(usize, NodeId, &str), &str> = HashMap::new();
    let mut out = Vec::new();
    for c in changes {
        let mut names = Vec::new();
        for n in &c.names {
            let Some(all) = parts.get(n) else {
                unknown.insert(n.clone());
                continue;
            };
            for &p in all {
                let part = &design.parts[p];
                let key = (design.sheets[part.sheet].page, design.symbol(part).node, c.column.as_str());
                if *asked.entry(key).or_insert(&c.text) != c.text {
                    clash.insert(n.clone());
                }
            }
            if all.iter().any(|&p| text(design.symbol(&design.parts[p]), &c.column) != c.text) {
                names.push(n.clone());
            }
        }
        if !names.is_empty() {
            out.push(Change { names, ..c.clone() });
        }
    }
    Checked { changes: out, unknown: unknown.into_iter().collect(), clash: clash.into_iter().collect() }
}

/// Whether this text can stand in this column.
pub fn fits(column: &str, text: &str) -> Result<(), String> {
    match (column, text) {
        (FITTED, "yes" | "no") => Ok(()),
        (FITTED, other) => Err(format!("{FITTED} is yes or no, not “{other}”")),
        ("Value", "") => Err("A part needs a value".to_owned()),
        _ => Ok(()),
    }
}

/// Makes these changes on all sheets, as one step to undo. Gives the pages that are different.
pub fn apply(design: &mut Design, changes: &[Change]) -> Result<Vec<usize>, EditError> {
    let parts = parts(design);
    let mut todo: Vec<(usize, NodeId, &Change)> = Vec::new();
    for c in changes {
        for &p in c.names.iter().filter_map(|n| parts.get(n)).flatten() {
            let part = &design.parts[p];
            todo.push((design.sheets[part.sheet].page, design.symbol(part).node, c));
        }
    }
    let mut seen = HashSet::new();
    // A page that is used twice has each symbol once.
    todo.retain(|(page, node, c)| seen.insert((*page, *node, &*c.column)));
    design.edit_all(NAME, |all| {
        for (page, node, c) in &todo {
            let mut e = all.page(*page);
            if c.column == FITTED {
                let word = if c.text == "no" { "yes" } else { "no" };
                e.change(*node, |doc| set_value(doc, *node, "dnp", word))??;
                continue;
            }
            let known = e.page().symbols.iter().find(|s| s.node == *node);
            let known = known.and_then(|s| s.fields.iter().find(|f| f.name == c.column)).map(|f| f.node);
            match known {
                // A field of one's own goes away with its text. Those that every symbol has stay empty.
                Some(field) if c.text.is_empty() && e.delete(&[field]).is_ok() => {}
                None if c.text.is_empty() => {}
                _ => e.set_field(*node, &c.column, &c.text)?,
            }
        }
        Ok(())
    })?;
    let mut pages: Vec<usize> = todo.iter().map(|t| t.0).collect();
    pages.sort_unstable();
    pages.dedup();
    Ok(pages)
}
