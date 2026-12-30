//! Boards, schematics and libraries, which are lists in lists.

use crate::{Clash, Merged, Winner};
use ecad_sexpr::{Doc, Kind, NodeId, Style};
use std::collections::{HashMap, HashSet};

/// Things that make no sense with one end from here and the other from there.
const WHOLE: [&str; 9] =
    ["segment", "arc", "via", "wire", "bus", "bus_entry", "pts", "polyline", "filled_polygon"];
/// Who wrote the file and when: nobody cares which of the two stays.
const NO_MATTER: [&str; 4] = ["generator", "generator_version", "tedit", "date"];

struct Work {
    base: Doc,
    /// Becomes the result.
    mine: Doc,
    theirs: Doc,
    winner: Winner,
    clashes: Vec<Clash>,
}

pub(crate) fn merge(base: Option<Doc>, mine: Doc, mut theirs: Doc, winner: Winner) -> Result<Merged, String> {
    let head = |d: &Doc| d.head(d.root()).unwrap_or_default().to_owned();
    if head(&mine) != head(&theirs) {
        return Err("these are two kinds of files".to_owned());
    }
    let is_new = base.is_none();
    let mut base = match base {
        Some(base) => base,
        None => Doc::parse(format!("({})", head(&mine))).map_err(|e| e.to_string())?,
    };
    let has_numbers = |d: &Doc| net_numbers(d).next().is_some();
    if has_numbers(&mine) != has_numbers(&theirs) || !is_new && has_numbers(&base) != has_numbers(&mine) {
        return Err("they are from different versions of the format. Open and save each with the same version first".to_owned());
    }
    if has_numbers(&mine) {
        let mut numbers: HashMap<String, u32> = net_numbers(&mine).map(|(n, name)| (name, n)).collect();
        let mut free = numbers.values().max().map_or(0, |n| n + 1);
        for doc in [&mut theirs, &mut base] {
            renumber(doc, &mut numbers, &mut free);
        }
    }
    let before = [names(&mine), names(&theirs)];
    let mut w = Work { base, mine, theirs, winner, clashes: Vec::new() };
    let (b, m, t) = (w.base.root(), w.mine.root(), w.theirs.root());
    w.list(b, m, t, "");
    let mut twice: Vec<String> = Vec::new();
    for (name, n) in names(&w.mine) {
        if n > 1 && before.iter().all(|b| b.get(&name).is_none_or(|b| *b < n)) {
            twice.push(name.0);
        }
    }
    twice.sort();
    twice.dedup();
    Ok(Merged { text: w.mine.write(Style::Normal), clashes: w.clashes, is_mixed: true, twice })
}

/// The numbers that nets had before KiCad 10, with their names.
fn net_numbers(doc: &Doc) -> impl Iterator<Item = (u32, String)> + '_ {
    doc.find_all(doc.root(), "net").filter_map(|n| {
        let number = doc.raw(doc.arg(n, 0)?).parse().ok()?;
        Some((number, doc.text(doc.arg(n, 1)?).into_owned()))
    })
}

/// Gives the nets of a board the numbers that they have in another one.
fn renumber(doc: &mut Doc, numbers: &mut HashMap<String, u32>, free: &mut u32) {
    let own: HashMap<u32, String> = net_numbers(doc).collect();
    let mut stack = vec![doc.root()];
    let mut turn = Vec::new();
    while let Some(n) = stack.pop() {
        if doc.head(n) == Some("net")
            && let Some(arg) = doc.arg(n, 0)
            && doc.kind(arg) == Kind::Atom
            && let Some(name) = doc.raw(arg).parse().ok().and_then(|k: u32| own.get(&k))
        {
            let to = *numbers.entry(name.clone()).or_insert_with(|| {
                *free += 1;
                *free - 1
            });
            turn.push((arg, to));
        }
        stack.extend(doc.children(n).filter(|c| doc.kind(*c) == Kind::List));
    }
    for (arg, to) in turn {
        doc.set_atom(arg, &to.to_string());
    }
}

/// How often each name of a part and its unit is there.
fn names(doc: &Doc) -> HashMap<(String, String), usize> {
    let mut out = HashMap::new();
    for n in doc.children(doc.root()).filter(|&n| matches!(doc.head(n), Some("symbol" | "footprint"))) {
        let unit = doc.find(n, "unit").and_then(|u| doc.arg(u, 0)).map_or(String::new(), |u| doc.raw(u).to_owned());
        match reference(doc, n) {
            Some(r) if !r.starts_with('#') && !r.ends_with(['?', '*']) => *out.entry((r, unit)).or_default() += 1,
            _ => {}
        }
    }
    out
}

fn property(doc: &Doc, node: NodeId, name: &str) -> Option<String> {
    let of = |p: &NodeId| doc.arg(*p, 0).is_some_and(|a| doc.text(a) == name);
    let p = doc.find_all(node, "property").find(of)?;
    Some(doc.text(doc.arg(p, 1)?).into_owned())
}

fn reference(doc: &Doc, node: NodeId) -> Option<String> {
    let of = |n: &NodeId| doc.arg(*n, 0).is_some_and(|a| doc.text(a) == "reference");
    // Boards of KiCad 7 and older have a text in the place of the field.
    let old = || Some(doc.text(doc.arg(doc.find_all(node, "fp_text").find(of)?, 1)?).into_owned());
    property(doc, node, "Reference").or_else(old).filter(|r| !r.is_empty())
}

fn same(a: &Doc, x: NodeId, b: &Doc, y: NodeId) -> bool {
    if a.kind(x) != b.kind(y) {
        return false;
    }
    if a.kind(x) != Kind::List {
        return a.raw(x) == b.raw(y);
    }
    let (mut p, mut q) = (a.children(x), b.children(y));
    loop {
        match (p.next(), q.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if same(a, x, b, y) => {}
            _ => return false,
        }
    }
}

/// The lists in a list, with what each is known by, and its other words.
fn parts(doc: &Doc, node: NodeId) -> (Vec<NodeId>, Vec<(String, NodeId)>) {
    let mut words = Vec::new();
    let mut lists = Vec::new();
    let mut count: HashMap<String, usize> = HashMap::new();
    for c in doc.children(node) {
        if doc.kind(c) != Kind::List {
            words.push(c);
            continue;
        }
        let mut key = key(doc, c);
        let n = count.entry(key.clone()).or_default();
        if *n > 0 {
            key = format!("{key}#{n}");
        }
        *n += 1;
        lists.push((key, c));
    }
    (words, lists)
}

fn key(doc: &Doc, node: NodeId) -> String {
    let head = doc.head(node).unwrap_or_default();
    let id = doc.find(node, "uuid").or_else(|| doc.find(node, "tstamp")).and_then(|u| doc.arg(u, 0));
    if let Some(id) = id {
        return format!("{head} {}", doc.text(id));
    }
    let first = doc.arg(node, 0).filter(|a| doc.kind(*a) != Kind::List);
    // These say in their first word which one they are.
    let is_named = matches!(
        head,
        "property" | "pad" | "symbol" | "path" | "project" | "model" | "pin" | "layer" | "net" | "variant" | "bus_alias" | "field"
    );
    match first {
        // `(layer "F.Cu")` says where a thing is. With more in it, it is a layer itself.
        Some(_) if head == "layer" && doc.children(node).count() == 2 => head.to_owned(),
        Some(_) if head == "net" && doc.children(node).count() == 2 => head.to_owned(),
        Some(a) if is_named => format!("{head} {}", doc.text(a)),
        // The layers of a board: `(0 "F.Cu" signal)`.
        _ => head.to_owned(),
    }
}

/// What a person would call it.
fn title(doc: &Doc, node: NodeId, above: &str) -> String {
    let head = doc.head(node).unwrap_or_default();
    let arg = |n: NodeId| doc.arg(n, 0).map(|a| doc.text(a).into_owned());
    let own = match head {
        "footprint" | "symbol" => reference(doc, node).or_else(|| arg(node)).unwrap_or_else(|| "a part".to_owned()),
        "property" => arg(node).unwrap_or_default(),
        "pad" => format!("pad {}", arg(node).unwrap_or_default()),
        "sheet" => property(doc, node, "Sheetname").map_or("a sheet".to_owned(), |s| format!("sheet {s}")),
        "at" => "place".to_owned(),
        "segment" | "arc" | "via" => {
            let net = doc.find(node, "net").and_then(|n| doc.children(n).last()).map(|n| doc.text(n).into_owned());
            let what = if head == "via" { "a via" } else { "a track" };
            net.map_or(what.to_owned(), |n| format!("{what} of {n}"))
        }
        "wire" => "a wire".to_owned(),
        "zone" => {
            let name = doc.find(node, "name").and_then(arg).or_else(|| doc.children(doc.find(node, "net")?).last().map(|n| doc.text(n).into_owned()));
            name.map_or("a copper area".to_owned(), |n| format!("copper area {n}"))
        }
        "label" | "global_label" | "hierarchical_label" => format!("label {}", arg(node).unwrap_or_default()),
        "fp_text" if arg(node).as_deref() == Some("reference") => "Reference".to_owned(),
        "fp_text" if arg(node).as_deref() == Some("value") => "Value".to_owned(),
        "gr_text" | "fp_text" | "text" => format!("text “{}”", arg(node).unwrap_or_default()),
        "pts" => "shape".to_owned(),
        _ => head.replace('_', " "),
    };
    if above.is_empty() { own } else { format!("{above}: {own}") }
}

/// The words of a short list, or none.
fn shown(doc: &Doc, node: NodeId) -> Option<String> {
    let all: Vec<NodeId> = doc.args(node).filter(|c| doc.kind(*c) != Kind::List).collect();
    let is_property = doc.head(node) == Some("property");
    let words: Vec<_> = all.iter().skip(usize::from(is_property)).map(|c| doc.text(*c)).collect();
    let words = words.join(" ");
    (!words.is_empty() && words.chars().count() <= 60).then_some(words)
}

impl Work {
    fn clash(&mut self, what: String, mine: Option<NodeId>, theirs: Option<NodeId>) {
        let say = |doc: &Doc, n: Option<NodeId>| match n {
            None => "taken out".to_owned(),
            Some(n) => shown(doc, n).unwrap_or_else(|| "changed".to_owned()),
        };
        let mut words = (say(&self.mine, mine), say(&self.theirs, theirs));
        if words.0 == words.1 {
            words = ("changed".to_owned(), "changed otherwise".to_owned());
        }
        self.clashes.push(Clash { what, mine: words.0, theirs: words.1 });
    }

    /// Whether theirs is to take the place of mine where both have changed something.
    fn takes_theirs(&self) -> bool {
        self.winner == Winner::Theirs
    }

    /// Puts the lists of `t` in the place of those in `m`, which keeps its own place.
    fn replace(&mut self, m: NodeId, t: NodeId) {
        self.mine.remove_where(m, |_, _| true);
        let all: Vec<NodeId> = self.theirs.children(t).collect();
        let mut last = None;
        for c in all {
            let c = self.mine.import(&self.theirs, c);
            match last {
                Some(before) => self.mine.insert_after(before, c),
                None => self.mine.append(m, c),
            }
            last = Some(c);
        }
    }

    /// Merges what is in a list that all three have.
    fn list(&mut self, b: NodeId, m: NodeId, t: NodeId, above: &str) {
        let (base_words, base) = parts(&self.base, b);
        let (my_words, mine) = parts(&self.mine, m);
        let (their_words, theirs) = parts(&self.theirs, t);
        self.words(&base_words, &my_words, &their_words, (m, t), above);

        let of: HashMap<&str, NodeId> = base.iter().map(|(k, n)| (k.as_str(), *n)).collect();
        let my: HashMap<&str, NodeId> = mine.iter().map(|(k, n)| (k.as_str(), *n)).collect();
        let their: HashMap<&str, NodeId> = theirs.iter().map(|(k, n)| (k.as_str(), *n)).collect();
        let mut out = HashSet::new();
        for (key, x) in &mine {
            match (of.get(key.as_str()), their.get(key.as_str())) {
                (_, Some(&y)) if same(&self.mine, *x, &self.theirs, y) => {}
                (Some(&o), Some(&y)) => self.both(o, *x, y, above),
                // Both made it. There is nothing that says what it was.
                (None, Some(&y)) => {
                    let what = title(&self.mine, *x, above);
                    self.settle(*x, y, what);
                }
                (Some(&o), None) if same(&self.base, o, &self.mine, *x) => {
                    out.insert(*x);
                }
                (Some(_), None) => {
                    if self.mine.head(*x) == Some("filled_polygon") {
                        continue;
                    }
                    self.clash(title(&self.mine, *x, above), Some(*x), None);
                    if self.takes_theirs() {
                        out.insert(*x);
                    }
                }
                (None, None) => {}
            }
        }
        // New ones go behind the one that they came after.
        let mut last = None;
        for (key, y) in &theirs {
            if let Some(&x) = my.get(key.as_str()) {
                last = Some(x);
                continue;
            }
            if let Some(&o) = of.get(key.as_str()) {
                // I took it out.
                if same(&self.base, o, &self.theirs, *y) || self.theirs.head(*y) == Some("filled_polygon") {
                    continue;
                }
                self.clash(title(&self.theirs, *y, above), None, Some(*y));
                if !self.takes_theirs() {
                    continue;
                }
            }
            let new = self.mine.import(&self.theirs, *y);
            match last {
                Some(before) => self.mine.insert_after(before, new),
                None => self.mine.append(m, new),
            }
            last = Some(new);
        }
        if !out.is_empty() {
            self.mine.remove_where(m, |_, n| out.contains(&n));
        }
    }

    /// The words of a list that are no lists themselves, one by one if there are equally many.
    fn words(&mut self, base: &[NodeId], mine: &[NodeId], theirs: &[NodeId], at: (NodeId, NodeId), above: &str) {
        let text = |doc: &Doc, all: &[NodeId]| -> Vec<(Kind, String)> { all.iter().map(|&n| (doc.kind(n), doc.raw(n).to_owned())).collect() };
        let (b, m, t) = (text(&self.base, base), text(&self.mine, mine), text(&self.theirs, theirs));
        if m == t || b == t {
            return;
        }
        if m.len() != t.len() || b.len() != m.len() && b != m {
            self.clash(above.to_owned(), Some(at.0), Some(at.1));
            return;
        }
        for i in 0..m.len() {
            if m[i] == t[i] || b.get(i) == Some(&t[i]) {
                continue;
            }
            if b.get(i) != Some(&m[i]) {
                let what = if above.is_empty() { "the file".to_owned() } else { above.to_owned() };
                self.clashes.push(Clash {
                    what,
                    mine: self.mine.text(mine[i]).into_owned(),
                    theirs: self.theirs.text(theirs[i]).into_owned(),
                });
                if !self.takes_theirs() {
                    continue;
                }
            }
            let value = self.theirs.text(theirs[i]).into_owned();
            if t[i].0 == Kind::Atom {
                self.mine.set_atom(mine[i], &t[i].1);
            } else {
                self.mine.set_str(mine[i], &value);
            }
        }
    }

    /// Something that all three have, and that is not the same in mine and theirs.
    fn both(&mut self, o: NodeId, x: NodeId, y: NodeId, above: &str) {
        if same(&self.base, o, &self.theirs, y) {
            return;
        }
        if same(&self.base, o, &self.mine, x) {
            return self.replace(x, y);
        }
        let head = self.mine.head(x).unwrap_or_default().to_owned();
        if head == "version" {
            let number = |doc: &Doc, n| doc.arg(n, 0).and_then(|a| doc.raw(a).parse::<u64>().ok());
            if number(&self.theirs, y) > number(&self.mine, x) {
                self.replace(x, y);
            }
            return;
        }
        // Filled anew anyway once all is together.
        if NO_MATTER.contains(&head.as_str()) || head == "filled_polygon" {
            return;
        }
        if head == "members" {
            return self.members(o, x, y);
        }
        let is_plain = |doc: &Doc, n| doc.children(n).all(|c| doc.kind(c) != Kind::List);
        let is_whole = WHOLE.contains(&head.as_str())
            || head.starts_with("gr_") && !head.starts_with("gr_text")
            || head.starts_with("fp_") && !head.starts_with("fp_text")
            || is_plain(&self.mine, x) && is_plain(&self.theirs, y);
        let what = title(&self.mine, x, above);
        if is_whole { self.settle(x, y, what) } else { self.list(o, x, y, &what) }
    }

    /// Both have it in another way, and it cannot be taken apart.
    fn settle(&mut self, x: NodeId, y: NodeId, what: String) {
        self.clash(what, Some(x), Some(y));
        if self.takes_theirs() {
            self.replace(x, y);
        }
    }

    /// What belongs to a group: all that either has, without what either took out.
    fn members(&mut self, o: NodeId, x: NodeId, y: NodeId) {
        let ids = |doc: &Doc, n: NodeId| -> Vec<String> { doc.args(n).map(|a| doc.text(a).into_owned()).collect() };
        let (b, m, t) = (ids(&self.base, o), ids(&self.mine, x), ids(&self.theirs, y));
        self.mine.remove_where(x, |doc, n| {
            let id = doc.text(n);
            b.iter().any(|i| *i == id) && !t.iter().any(|i| *i == id)
        });
        for id in t.iter().filter(|i| !b.contains(i) && !m.contains(i)) {
            let new = self.mine.new_str(id);
            self.mine.append(x, new);
        }
    }
}
