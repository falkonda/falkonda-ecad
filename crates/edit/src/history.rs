use ecad_sexpr::{Changes, Doc, NodeId};
use std::collections::HashSet;

/// The changes made to a file, so that they can be taken back exactly.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Change>,
    redo: Vec<Change>,
}

/// The name of a change and the items it touched.
pub type Step<'a> = (String, &'a HashSet<NodeId>);

#[derive(Clone, Debug)]
struct Change {
    label: String,
    nodes: Changes,
    items: HashSet<NodeId>,
    /// Things beside the file that changed with it, by numbers that only their owner knows.
    beside: Vec<usize>,
}

impl History {
    /// Adds a change that was just made. `items` are the items it touched.
    pub fn push(&mut self, label: String, nodes: Changes, items: HashSet<NodeId>) {
        self.undo.push(Change { label, nodes, items, beside: Vec::new() });
        self.redo.clear();
    }

    /// Adds a change of something beside the file, which its owner knows by `number`.
    pub fn push_beside(&mut self, label: String, number: usize) {
        self.push(label, Changes::default(), HashSet::new());
        self.undo.last_mut().expect("just added").beside.push(number);
    }

    /// What changed beside the file with the change that is taken back next, in the order to go through.
    pub fn beside_undo(&self) -> Vec<usize> {
        self.undo.last().map_or(Vec::new(), |c| c.beside.iter().rev().copied().collect())
    }

    /// The same for the change that is made again next.
    pub fn beside_redo(&self) -> Vec<usize> {
        self.redo.last().map_or(Vec::new(), |c| c.beside.clone())
    }

    /// Makes a change that was just made a part of the one before it, so that both are taken back
    /// together. If there is none, or if something was undone since, it stands for itself.
    pub fn extend(&mut self, label: String, nodes: Changes, items: HashSet<NodeId>) {
        match self.undo.last_mut().filter(|_| self.redo.is_empty()) {
            Some(last) => {
                last.nodes.then(nodes);
                last.items.extend(items);
            }
            None => self.push(label, nodes, items),
        }
    }

    /// Makes one change with this name out of the last `count` ones.
    pub fn join(&mut self, count: usize, label: &str) {
        let from = self.undo.len().saturating_sub(count);
        let mut last = self.undo.split_off(from).into_iter();
        let Some(mut all) = last.next() else { return };
        for change in last {
            all.nodes.then(change.nodes);
            all.items.extend(change.items);
            all.beside.extend(change.beside);
        }
        all.label = label.to_owned();
        self.undo.push(all);
    }

    /// Takes the last change back. Gives its name and the items it touched.
    pub fn undo(&mut self, doc: &mut Doc) -> Option<Step<'_>> {
        step(&mut self.undo, &mut self.redo, doc)
    }

    /// Makes the last undone change again. Gives its name and the items it touched.
    pub fn redo(&mut self, doc: &mut Doc) -> Option<Step<'_>> {
        step(&mut self.redo, &mut self.undo, doc)
    }

    /// How many changes can be taken back.
    pub fn len(&self) -> usize {
        self.undo.len()
    }

    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }

    /// Nothing that was undone can be made again.
    pub fn forget_undone(&mut self) {
        self.redo.clear();
    }

    /// The names of the changes that can be taken back, the last one first.
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().rev().map(|c| c.label.as_str())
    }

    pub fn next_undo(&self) -> Option<&str> {
        self.undo.last().map(|c| c.label.as_str())
    }

    pub fn next_redo(&self) -> Option<&str> {
        self.redo.last().map(|c| c.label.as_str())
    }
}

fn step<'a>(from: &mut Vec<Change>, to: &'a mut Vec<Change>, doc: &mut Doc) -> Option<Step<'a>> {
    let mut change = from.pop()?;
    doc.exchange(&mut change.nodes);
    to.push(change);
    let change = to.last()?;
    Some((change.label.clone(), &change.items))
}
