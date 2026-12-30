//! What a piece of a file says, without what is only there for the program.

use ecad_sexpr::{Doc, NodeId};
use std::collections::HashMap;

/// Its words without ids, and without the lists that `skip` names right below it.
pub(crate) fn gist(doc: &Doc, node: NodeId, skip: &[&str]) -> String {
    let mut out = String::new();
    write(doc, node, skip, &mut out);
    out
}

fn write(doc: &Doc, node: NodeId, skip: &[&str], out: &mut String) {
    let mut children = doc.children(node).peekable();
    if children.peek().is_none() {
        out.push_str(doc.raw(node));
        return;
    }
    out.push('(');
    for c in children {
        if let Some(head) = doc.head(c)
            && (matches!(head, "uuid" | "tstamp" | "tedit") || skip.contains(&head))
        {
            continue;
        }
        write(doc, c, &[], out);
        out.push(' ');
    }
    out.push(')');
}

pub(crate) fn id(doc: &Doc, node: NodeId) -> Option<&str> {
    let id = doc.find(node, "uuid").or_else(|| doc.find(node, "tstamp"))?;
    Some(doc.raw(doc.arg(id, 0)?).trim_matches('"'))
}

/// Things of both sides that belong together, as places in the lists. Those in the front go by the first key that
/// fits, and each thing is used once.
pub(crate) struct Pairs {
    pub both: Vec<(usize, usize)>,
    pub gone: Vec<usize>,
    pub new: Vec<usize>,
}

impl Pairs {
    pub fn new(old: usize, new: usize) -> Pairs {
        Pairs { both: Vec::new(), gone: (0..old).collect(), new: (0..new).collect() }
    }

    /// Joins those that have the same key. Without a key a thing stays alone.
    pub fn by<K: std::hash::Hash + Eq>(&mut self, old: impl Fn(usize) -> Option<K>, new: impl Fn(usize) -> Option<K>) {
        let mut known: HashMap<K, Vec<usize>> = HashMap::new();
        // The first ones are taken first.
        for &i in self.new.iter().rev() {
            if let Some(k) = new(i) {
                known.entry(k).or_default().push(i);
            }
        }
        let mut used = std::collections::HashSet::new();
        let both = &mut self.both;
        self.gone.retain(|&i| {
            let Some(j) = old(i).and_then(|k| known.get_mut(&k)?.pop()) else { return true };
            both.push((i, j));
            used.insert(j);
            false
        });
        self.new.retain(|j| !used.contains(j));
    }
}
