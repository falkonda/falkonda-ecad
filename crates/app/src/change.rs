//! Changes to the open board, taking them back, and saving.

use crate::document::{Document, Target, footprint_of};
use ecad_blocks::Layouts;
use ecad_board::{Board, Edit, EditError, NetId};
use ecad_draft::Follow;
use ecad_geom::{Pt, Rect, pt, round};
use ecad_library::Libraries;
use ecad_repeat::Fresh;
use ecad_scene::Source;
use ecad_schematic::{Component, Variant};
use ecad_sexpr::{Doc, Kind, NodeId, Style};
use ecad_tune::Found;
use ecad_update::{Options, Report};
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What a change is called that makes tracks longer.
pub(crate) const LONGER: &str = "Match lengths";

/// Which state of the board is on screen, and which one is in the file.
#[derive(Default)]
pub(crate) struct Versions {
    now: usize,
    /// `None` if undo and redo no longer lead there.
    saved: Saved,
    pub stamp: Option<Stamp>,
    /// The same for each page of a schematic.
    pub page_stamps: Vec<Option<Stamp>>,
    /// A name for each change up to the present state, and then for those that were taken back.
    marks: Vec<Mark>,
}

/// Names one change, so that it can be found again among others. No two documents have the same.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Mark(u64);

impl Mark {
    fn new() -> Mark {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Mark(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Versions {
    /// A change was made.
    pub fn went_on(&mut self) {
        if matches!(self.saved, Saved::At(v) if v > self.now) {
            self.saved = Saved::Lost;
        }
        // Those from before it was opened have none yet.
        self.marks.resize_with(self.now, Mark::new);
        self.marks.push(Mark::new());
        self.now += 1;
    }

    /// The last change was taken back.
    pub fn went_back(&mut self) {
        self.now = self.now.saturating_sub(1);
    }

    /// The last change.
    pub fn mark(&self) -> Option<Mark> {
        self.marks.get(self.now.checked_sub(1)?).copied()
    }

    fn done(&self) -> &[Mark] {
        &self.marks[..self.now.min(self.marks.len())]
    }

    /// Whether this change is part of the present state.
    pub fn is_in(&self, mark: Mark) -> bool {
        self.done().contains(&mark)
    }

    /// Whether it was taken back and can be made again.
    pub fn may_come_back(&self, mark: Mark) -> bool {
        !self.is_in(mark) && self.marks.contains(&mark)
    }

    /// How many changes there are from this one on, and how many of them are not among `own`.
    pub fn from(&self, mark: Mark, own: &HashSet<Mark>) -> (usize, usize) {
        let done = self.done();
        let at = done.iter().position(|m| *m == mark).unwrap_or(done.len());
        (done.len() - at, done[at..].iter().filter(|m| !own.contains(m)).count())
    }

    /// How many changes came after this one that are not among `own`. All count if it is gone.
    pub fn since(&self, mark: Option<Mark>, own: &HashSet<Mark>) -> usize {
        let done = self.done();
        let at = mark.and_then(|m| done.iter().position(|d| *d == m)).map_or(0, |i| i + 1);
        done[at..].iter().filter(|m| !own.contains(m)).count()
    }

    /// The present state is what the files say.
    pub fn is_in_files(&mut self) {
        self.saved = Saved::At(self.now);
    }

    pub fn now(&self) -> usize {
        self.now
    }

    /// How many changes were made since it was saved, if they are all still known.
    pub fn since_saved(&self) -> Option<usize> {
        match self.saved {
            Saved::At(v) => self.now.checked_sub(v),
            Saved::Lost => None,
        }
    }

    /// More was added to the last change.
    pub fn became_another(&mut self) {
        if matches!(self.saved, Saved::At(v) if v == self.now) {
            self.saved = Saved::Lost;
        }
    }
}

impl Versions {
    /// Of something that has no file yet.
    pub fn unsaved() -> Versions {
        Versions { saved: Saved::Lost, ..Versions::default() }
    }
}

enum Saved {
    At(usize),
    Lost,
}

impl Default for Saved {
    fn default() -> Saved {
        Saved::At(0)
    }
}

/// Tells whether a file is still the one that was read or written.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Stamp {
    changed: Option<SystemTime>,
    size: u64,
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp { changed: m.modified().ok(), size: m.len() })
    }

    /// As a word, for `parse`.
    pub fn write(self) -> String {
        let since = self.changed.and_then(|c| c.duration_since(UNIX_EPOCH).ok());
        format!("{}:{}", since.unwrap_or_default().as_nanos(), self.size)
    }

    pub fn parse(word: &str) -> Option<Stamp> {
        let (nanos, size) = word.split_once(':')?;
        let since = Duration::from_nanos(nanos.parse().ok()?);
        Some(Stamp { changed: Some(UNIX_EPOCH + since), size: size.parse().ok()? })
    }
}

/// Something selected, by a name that outlives a change.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kept {
    Node(NodeId),
    Net(NetId),
}

/// What can be moved, turned and deleted, taken from a selection.
#[derive(Default, Debug)]
pub struct Editable {
    /// Whole parts stand in for their pads.
    pub targets: Vec<Target>,
    pub nodes: Vec<NodeId>,
    /// Left out because they are locked.
    pub locked: usize,
}

impl Document {
    /// Makes one change that can be undone. `f` gives what is selected afterwards, or `None` to
    /// keep the selection.
    pub fn change(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Edit) -> Result<Option<Vec<NodeId>>, EditError>,
    ) -> Result<(), EditError> {
        let kept = self.kept();
        let sizes = Follow::new(&self.board);
        let board = Arc::make_mut(&mut self.board);
        let chosen = board.edit(label, f)?;
        take_along(&sizes, board, label);
        self.versions.went_on();
        self.redraw();
        self.selection =
            self.found(&chosen.map_or(kept, |c| c.into_iter().map(Kept::Node).collect()));
        Ok(())
    }

    /// The same for what follows from the last change, which is then taken back with it.
    pub(crate) fn change_along(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Edit) -> Result<Option<Vec<NodeId>>, EditError>,
    ) -> Result<(), EditError> {
        let kept = self.kept();
        let sizes = Follow::new(&self.board);
        let board = Arc::make_mut(&mut self.board);
        board.edit_along(label, f)?;
        take_along(&sizes, board, label);
        self.versions.became_another();
        self.redraw();
        self.selection = self.found(&kept);
        Ok(())
    }

    /// Brings a board up to date with these components. New circuits are laid out like finished ones. Selects the
    /// new parts that still have to be placed, or else all that was laid out.
    pub(crate) fn update(
        &mut self,
        components: &[Component],
        variants: &[Variant],
        libraries: &Libraries,
        options: &Options,
        layouts: Option<&Layouts>,
    ) -> Result<(Report, Vec<Fresh>), EditError> {
        let sizes = Follow::new(&self.board);
        let board = Arc::make_mut(&mut self.board);
        let report = ecad_update::apply(board, components, variants, libraries, options)?;
        let mut left: HashSet<NodeId> = report.added.iter().copied().collect();
        // Without it the parts wait beside the board, as they always did.
        let lay_out = |l: &Layouts| l.lay_out(board, &left, ecad_repeat::Wish::Best).unwrap_or_default();
        let fresh = layouts.filter(|_| !left.is_empty()).map_or(Vec::new(), lay_out);
        for n in fresh.iter().flat_map(|f| &f.parts) {
            left.remove(n);
        }
        if left.is_empty() {
            left.extend(fresh.iter().flat_map(|f| f.parts.iter().chain(&f.others)));
        }
        // Names that somebody asked for in the schematic. Without them the update is as good.
        let _ = board.edit_along("Update", ecad_arrange::names::obey);
        take_along(&sizes, board, "Update");
        self.versions.went_on();
        self.redraw();
        let new: Vec<Kept> = left.into_iter().map(Kept::Node).collect();
        self.selection = self.found(&new);
        Ok((report, fresh))
    }

    /// Puts shapes that make tracks longer on the board, as a change of its own or as a part of the
    /// last one.
    pub(crate) fn put_shapes(&mut self, found: &Found, along: bool) -> Result<(), EditError> {
        let kept = self.kept();
        let done = found.store(Arc::make_mut(&mut self.board), LONGER, along);
        if along {
            self.versions.became_another();
        } else {
            self.versions.went_on();
        }
        self.redraw();
        self.selection = self.found(&kept);
        done.map(drop)
    }

    /// Takes a board on which things were moved, with the sizes that measure them.
    pub(crate) fn take_moved(&mut self, mut new: Board, label: &str) {
        take_along(&Follow::new(&self.board), &mut new, label);
        self.take_board(new);
    }

    /// Goes on with a copy of the board that has one more change.
    pub(crate) fn take_board(&mut self, new: Board) {
        let kept = self.kept();
        self.board = Arc::new(new);
        self.versions.went_on();
        self.redraw();
        self.selection = self.found(&kept);
    }

    /// Takes the last change back and gives its name.
    pub fn undo(&mut self) -> Option<String> {
        let label = match self.is_schematic() {
            true => self.step_page(true)?,
            false => self.step(Board::undo)?,
        };
        self.versions.went_back();
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let label = match self.is_schematic() {
            true => self.step_page(false)?,
            false => self.step(Board::redo)?,
        };
        self.versions.now += 1;
        Some(label)
    }

    fn step(&mut self, f: impl FnOnce(&mut Board) -> Option<String>) -> Option<String> {
        let kept = self.kept();
        let label = f(Arc::make_mut(&mut self.board))?;
        self.redraw();
        self.selection = self.found(&kept);
        Some(label)
    }

    pub fn is_unsaved(&self) -> bool {
        self.names_changed || !matches!(self.versions.saved, Saved::At(v) if v == self.versions.now)
    }

    pub fn can_undo(&self) -> bool {
        let next = match &self.pages {
            Some(p) => p.design.next_undo(),
            None => self.board.next_undo(),
        };
        next.is_some()
    }

    pub fn can_redo(&self) -> bool {
        let next = match &self.pages {
            Some(p) => p.design.next_redo(),
            None => self.board.next_redo(),
        };
        next.is_some()
    }

    /// Whether another program has written the file since it was read or saved here.
    pub fn changed_elsewhere(&self) -> bool {
        if self.is_schematic() {
            return self.pages_changed_elsewhere();
        }
        let now = Stamp::of(&self.path);
        now.is_some() && self.versions.stamp.is_some() && now != self.versions.stamp
    }

    /// Writes the board or the changed pages. If that fails, the file stays as it was.
    pub fn save(&mut self) -> std::io::Result<()> {
        if self.is_schematic() {
            self.save_pages()?;
            self.versions.saved = Saved::At(self.versions.now);
            return Ok(());
        }
        // A link stays a link: what it leads to is written.
        let path = dunce::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        write(&path, self.board.doc.write(Style::Normal).as_bytes())?;
        // The net classes of fast signals that came with a board made here go to its project, and
        // the finer rules of a smaller one.
        if self.board.beside.settings.is_some() {
            ecad_finish::keep_sizes(&self.board, &path)?;
            ecad_finish::keep(Arc::make_mut(&mut self.board), &path)?;
        }
        self.versions.stamp = Stamp::of(&path);
        self.versions.saved = Saved::At(self.versions.now);
        Ok(())
    }

    pub(crate) fn kept(&self) -> Vec<Kept> {
        let kept = |t: &Target| match *t {
            Target::Net(n) => Kept::Net(n),
            _ => Kept::Node(self.node(*t)),
        };
        self.selection.iter().map(kept).collect()
    }

    /// Those of these things that are still there.
    /// The things with these nodes, to select them.
    pub(crate) fn with_nodes(&self, nodes: &[NodeId]) -> Vec<Target> {
        self.found(&nodes.iter().copied().map(Kept::Node).collect::<Vec<_>>())
    }

    pub(crate) fn found(&self, kept: &[Kept]) -> Vec<Target> {
        let wanted: HashSet<Kept> = kept.iter().copied().collect();
        if wanted.is_empty() {
            return Vec::new();
        }
        let has = |n: NodeId| wanted.contains(&Kept::Node(n));
        let nets = kept.iter().filter_map(|k| match k {
            Kept::Net(n) if !self.net_items(*n).is_empty() => Some(Target::Net(*n)),
            _ => None,
        });
        let parts = (0u32..).zip(&self.board.footprints).filter(|(_, f)| has(f.node));
        let items = (0u32..).zip(&self.scene.items);
        let items = items.filter(|(_, i)| has(node_of(&self.board, i.source)));
        nets.chain(parts.map(|(f, _)| Target::Part(f)))
            .chain(items.map(|(i, _)| Target::Item(i)))
            .collect()
    }

    pub(crate) fn found_nodes(&self, nodes: &[NodeId]) -> Vec<Target> {
        self.found(&nodes.iter().copied().map(Kept::Node).collect::<Vec<_>>())
    }

    pub(crate) fn node(&self, t: Target) -> NodeId {
        if let Some(pages) = &self.pages {
            return match t {
                Target::Item(i) => pages.node(self.item(i).source),
                Target::Part(p) => pages.parts_of(pages.owner(p)).0,
                Target::Net(_) => pages.page().doc.root(),
            };
        }
        match t {
            Target::Item(i) => node_of(&self.board, self.item(i).source),
            Target::Part(f) => self.board.footprints[f as usize].node,
            Target::Net(_) => self.board.doc.root(),
        }
    }

    pub fn is_locked(&self, t: Target) -> bool {
        !self.is_schematic()
            && !matches!(t, Target::Net(_))
            && is_locked(&self.board.doc, self.node(t))
    }

    /// What of these can be edited. Pads count as their part, and nets are left out.
    pub fn editable(&self, targets: &[Target], also_locked: bool) -> Editable {
        if self.is_schematic() {
            return self.editable_on_page(targets, false);
        }
        let mut out = Editable::default();
        let mut seen = HashSet::new();
        for &t in targets {
            let whole = match t {
                Target::Net(_) => continue,
                Target::Item(i) => footprint_of(self.item(i).source).map_or(t, Target::Part),
                Target::Part(_) => t,
            };
            if !seen.insert(whole) {
                continue;
            }
            if !also_locked && self.is_locked(whole) {
                out.locked += 1;
            } else {
                out.targets.push(whole);
                out.nodes.push(self.node(whole));
            }
        }
        out
    }

    /// The tracks and vias of the selected nets that are not locked.
    pub fn routes(&self, targets: &[Target]) -> Vec<NodeId> {
        let nets = targets.iter().filter_map(|t| match t {
            Target::Net(n) => Some(*n),
            _ => None,
        });
        nets.flat_map(|n| self.net_items(n))
            .filter(|&&i| matches!(self.item(i).source, Source::Track(_) | Source::Via(_)))
            .map(|&i| self.node(Target::Item(i)))
            .filter(|&n| !is_locked(&self.board.doc, n))
            .collect()
    }

    /// The point of something that should lie on the grid. For tracks, the end nearer to `near`.
    pub fn anchor(&self, t: Target, near: Pt) -> Pt {
        if let Some(pages) = &self.pages {
            return self.anchor_on_page(pages, t, near);
        }
        let b = &self.board;
        let nearer = |x: Pt, y: Pt| if x.distance(near) <= y.distance(near) { x } else { y };
        match t {
            Target::Part(f) => b.footprints[f as usize].transform.translate,
            Target::Item(i) => match self.item(i).source {
                Source::Track(i) => {
                    let t = &b.tracks[i as usize];
                    nearer(t.start, t.end)
                }
                Source::Via(i) => b.vias[i as usize].position,
                Source::Text(i) => b.texts[i as usize].position,
                Source::Target(i) => b.targets[i as usize].position,
                Source::Barcode(i) => b.barcodes[i as usize].position,
                Source::Shape(i) => match b.shapes[i as usize].geometry {
                    ecad_board::Geometry::Line(x, y) => nearer(x, y),
                    ecad_board::Geometry::Circle { center, .. } => center,
                    ecad_board::Geometry::Rect { a, .. } => a,
                    _ => middle(self.bounds_of(&[t])),
                },
                _ => middle(self.bounds_of(&[t])),
            },
            Target::Net(_) => middle(self.bounds_of(&[t])),
        }
    }
}

/// The nearest multiple of `step`.
pub(crate) fn nearest(v: f64, step: f64) -> i32 {
    round((v / step).round() * step)
}

pub(crate) fn middle(r: Rect) -> Pt {
    let mid = |a: i32, b: i32| ((a as i64 + b as i64) / 2) as i32;
    pt(mid(r.min.x, r.max.x), mid(r.min.y, r.max.y))
}

/// Takes the sizes along that measure what was moved, as a part of the last change.
fn take_along(sizes: &Follow, board: &mut Board, label: &str) {
    // If it can't be done nothing is changed, and the sizes stay where they were.
    let _ = sizes.go(board, label);
    // What lies around a flexible part and how wide a bend is follows from where they are now.
    if ecad_flex::is_unsettled(board) {
        let _ = board.edit_along(label, |e| ecad_flex::settle(e).map(drop));
    }
}

fn is_locked(doc: &Doc, node: NodeId) -> bool {
    doc.args(node).any(|a| match doc.kind(a) {
        Kind::Atom => doc.raw(a) == "locked",
        Kind::List => {
            doc.head(a) == Some("locked") && doc.arg(a, 0).is_none_or(|v| doc.raw(v) != "no")
        }
        Kind::Str => false,
    })
}

fn node_of(b: &Board, s: Source) -> NodeId {
    let part = |f: u32| &b.footprints[f as usize];
    match s {
        Source::Zone(i) => b.zones[i as usize].node,
        Source::Track(i) => b.tracks[i as usize].node,
        Source::Via(i) => b.vias[i as usize].node,
        Source::Shape(i) => b.shapes[i as usize].node,
        Source::Text(i) => b.texts[i as usize].node,
        Source::TextBox(i) => b.text_boxes[i as usize].text.node,
        Source::Table(i) => b.tables[i as usize].node,
        Source::Dimension(i) => b.dimensions[i as usize].node,
        Source::Target(i) => b.targets[i as usize].node,
        Source::Barcode(i) => b.barcodes[i as usize].text.node,
        Source::Pad { footprint, pad } => part(footprint).pads[pad as usize].node,
        Source::FootprintShape { footprint, shape } => part(footprint).shapes[shape as usize].node,
        Source::FootprintText { footprint, text } => part(footprint).texts[text as usize].node,
        Source::FootprintZone { footprint, zone } => part(footprint).zones[zone as usize].node,
        Source::FootprintTextBox { footprint, text_box } => {
            part(footprint).text_boxes[text_box as usize].text.node
        }
        Source::FootprintTable { footprint, table } => part(footprint).tables[table as usize].node,
        Source::FootprintDimension { footprint, dimension } => {
            part(footprint).dimensions[dimension as usize].node
        }
        Source::FootprintBarcode { footprint, barcode } => {
            part(footprint).barcodes[barcode as usize].text.node
        }
        Source::Node(n) => n,
        Source::Pin { .. } | Source::Frame(_) => unreachable!("boards have none"),
    }
}

/// Replaces a file in one step, so that a failure half way leaves the old one.
pub(crate) fn write(path: &Path, text: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.{}.new", std::process::id()));
    let put = || {
        let mut file = std::fs::File::create(&new)?;
        file.write_all(text)?;
        file.sync_all()?;
        if let Ok(m) = std::fs::metadata(path) {
            std::fs::set_permissions(&new, m.permissions())?;
        }
        std::fs::rename(&new, path)
    };
    let done = put();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}
