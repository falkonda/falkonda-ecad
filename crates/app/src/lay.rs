//! Finds places for all parts in the background, and lets one choose between the best layouts. The
//! router tries them meanwhile to find out which is the best one, but no tracks go onto the board
//! until one asks for them. A board that somebody has laid tracks on stays as it is until one of the
//! layouts is picked. If it has an edge, the first layouts keep to that, and then come smaller boards
//! with an edge of their own.

use crate::app::{App, Command};
use crate::auto::{MOVES, time, words_of_search};
use crate::document::{Goal, Target, track_length};
use crate::layers::chosen;
use crate::mini::Mini;
use crate::theme;
use crate::ui::{Area, Side, TextStyle, Ui, id, text};
use ecad_arrange::review::{Review, review};
use ecad_arrange::{
    Form, Options, Proposal, arrange, is_shrunk, old_tracks, place_and_route_from, try_out_with,
};
use ecad_board::{Board, EditError, Layer, NetId, Track};
use ecad_compute::Compute;
use ecad_finish::{
    About, Doubt, Ready, complete, count_open, doubts, marked, ready, trim_print, widen_holes, with_open_edge,
};
use ecad_roles::Drawn;
use ecad_sexpr::NodeId;
use rayon::prelude::*;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const STEP: f32 = 18.0;
/// Height of the drawing of a layout.
const PICTURE: f32 = 96.0;
/// So many remarks about a layout are shown.
const REMARKS: usize = 5;
/// A smaller board with another edge is only offered if it needs at most this much of the area.
const WORTH: f64 = 0.95;

/// How far it is, shared with the search.
#[derive(Default)]
struct Watch {
    /// In thousandths.
    done: AtomicU32,
    stopped: AtomicBool,
}

/// A board with the parts in their places, and a drawing of it.
struct Made {
    board: Board,
    mini: Option<Mini>,
}

struct Layout {
    proposal: Proposal,
    /// Width and height of the board in millimetres.
    size: [f64; 2],
    placed: Made,
    /// Where its pads are, to find those that nobody can tell apart.
    look: Vec<(i64, i64, NetId, bool)>,
    /// Once the router has tried it.
    routed: Option<Routed>,
    /// What is wrong with it, once that is known.
    doubts: Option<Vec<Doubt>>,
    /// What an engineer would say to the places of its parts.
    review: Review,
    /// Millimetres of track and vias that people laid and that have to go for it.
    lost: (f64, usize),
    /// Nothing moves for it.
    is_as_before: bool,
    /// How many parts it puts on the back.
    to_back: usize,
    /// It leaves the edge that the board had.
    has_new_edge: bool,
}

/// The board as it was, if it had tracks already.
struct Own {
    size: [f64; 2],
    mini: Option<Mini>,
    length: f64,
    vias: usize,
    doubts: Option<Vec<Doubt>>,
    review: Option<Review>,
    /// Its parts that stand beside it, such as new ones from the schematic.
    beside: Vec<String>,
    /// It is the one on the screen.
    is_on: bool,
}

/// The parts that stand beside the board, with nothing of them on it.
fn beside(board: &Board) -> Vec<String> {
    let outline = ecad_shape::closed::board_area(board, 10_000);
    if !outline.is_good {
        return Vec::new();
    }
    let is_beside = |f: &&ecad_board::Footprint| {
        !f.pads.is_empty() && !f.pads.iter().any(|p| outline.area.contains(p.position))
    };
    let mut names: Vec<_> = board.footprints.iter().filter(is_beside).map(|f| f.reference().to_owned()).collect();
    names.sort_by(|a, b| ecad_schematic::natural_order(a, b));
    names
}

impl Own {
    /// `None` if nothing on this board would be missed.
    fn of(board: &Board) -> Option<Own> {
        (!board.tracks.is_empty()).then(|| Own {
            size: size_of(board),
            mini: Mini::of_board(board),
            length: length_of(&board.tracks),
            vias: board.vias.len(),
            doubts: None,
            review: None,
            beside: beside(board),
            is_on: true,
        })
    }
}

struct Routed {
    made: Made,
    open: usize,
    wanted: u32,
    /// Millimetres of track.
    length: f64,
    vias: usize,
}

type Answer = Receiver<Result<Found, EditError>>;

/// The layouts, the best one first.
struct Found {
    all: Vec<Layout>,
    /// How many copper layers the board got and why, if that was open.
    layers: Option<String>,
    /// Others may still come that are better.
    goes_on: bool,
    /// They take the place of those with a new edge, and otherwise of those that keep to the old one.
    has_new_edge: bool,
}

struct Running {
    board: Weak<Board>,
    watch: Arc<Watch>,
    result: Answer,
    /// What comes after that.
    trial: Option<Trial>,
    checks: Option<Checks>,
    origin: Origin,
    /// All that is on the board is our work, so nothing is lost if another layout takes its place.
    is_ours: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.watch.stopped.store(true, Ordering::Relaxed);
    }
}

/// There is one search, another one follows it with a new edge, and that one runs.
const KEEPS: u8 = 0;
const FOLLOWS: u8 = 1;
const RUNS: u8 = 2;

/// The search for the tracks of all layouts.
struct Trial {
    watch: Arc<ecad_compute::Watch>,
    /// The best layouts so far, as often as there are better ones, the best one first.
    result: Answer,
    since: Instant,
    /// Whether there is a second search, where the board gets a new edge: [`KEEPS`], [`FOLLOWS`] or [`RUNS`].
    edge: Arc<AtomicU8>,
}

/// What is wrong with the board as it was, and what there is to say to the places of its parts.
type Checks = Receiver<(Vec<Doubt>, Review)>;

impl Drop for Trial {
    fn drop(&mut self) {
        self.watch.stop();
    }
}

struct Choice {
    /// How long the search for the best one took, once it came to its end.
    finished: Option<Duration>,
    /// Shown until the board changes.
    version: usize,
    own: Option<Own>,
    all: Vec<Layout>,
    layers: Option<String>,
    /// The parts that are not where they are wanted.
    unmet: Vec<String>,
    /// Those that are, though others are there.
    on_others: Vec<String>,
    chosen: usize,
    /// Those with parts on the back are not shown.
    front_only: bool,
    /// Somebody chose it, so it stays the chosen one.
    is_picked: bool,
    /// Whether the board has the tracks as well. That is what routing is for, not placing.
    with_tracks: bool,
    trial: Option<Trial>,
    /// Some layouts keep the edge of the board and others may get a new one. Known before the first of those comes,
    /// so that nothing moves when it does.
    has_two_edges: bool,
    checks: Option<Checks>,
    origin: Origin,
    /// It had tracks before it was placed again, so it gets them again.
    then_routes: bool,
}

impl Choice {
    fn proposal(&self) -> &Proposal {
        &self.all[self.chosen].proposal
    }

    /// Whether the board is still as it was.
    fn is_own(&self) -> bool {
        self.own.as_ref().is_some_and(|o| o.is_on)
    }

    /// Whether somebody would want a layout. Not if it is the board as it was, or if it is not finished
    /// while another one is, or if it looks like one that is shown already.
    fn is_offered(&self, i: usize) -> bool {
        let is_chosen = |i: usize| i == self.chosen && !self.is_own();
        let is_twin = |k: usize| {
            let [a, b] = [&self.all[k], &self.all[i]];
            k != i && a.has_new_edge == b.has_new_edge && looks_like(a, b)
        };
        let is_seen = |k: usize| is_chosen(k) || k < i && self.is_wanted(k);
        is_chosen(i) || self.is_wanted(i) && !(0..self.all.len()).any(|k| is_twin(k) && is_seen(k))
    }

    fn is_wanted(&self, i: usize) -> bool {
        let is_open = |l: &Layout| l.routed.as_ref().is_some_and(|r| r.open > 0);
        let is_whole = |l: &Layout| l.routed.as_ref().is_some_and(|r| r.open == 0);
        let own = self.own.as_ref().and_then(|o| o.doubts.as_ref());
        let own_is_whole = own.is_some_and(|d| d.iter().all(|d| d.about != About::Connections));
        let l = &self.all[i];
        let is_two_sided = |l: &Layout| l.to_back > 0;
        !(self.front_only && is_two_sided(l) && !self.all.iter().all(is_two_sided))
            && !(self.own.is_some() && l.is_as_before)
            && !(is_open(l) && (own_is_whole || self.all.iter().any(is_whole)))
    }

    /// What each of the layouts is best at, once the router has tried them.
    fn strengths(&self) -> Vec<Option<&'static str>> {
        let measure = |(i, l): (usize, &Layout)| {
            let r = l.routed.as_ref().filter(|r| r.open == 0)?;
            let is_right = l.doubts.is_some() && !is_wrong(&l.doubts) && l.proposal.no_room.is_empty();
            let [w, h] = l.size;
            (is_right && self.is_offered(i)).then_some(Measure {
                area: w * h,
                length: r.length,
                vias: r.vias,
            })
        };
        let all: Vec<_> = self.all.iter().enumerate().map(measure).collect();
        let first = match (&self.own, &self.trial) {
            (Some(_), _) => "Best new one",
            (None, Some(_)) => "Best so far",
            (None, None) => "Best",
        };
        let is_choice = self.own.is_some() || (0..all.len()).filter(|i| self.is_offered(*i)).count() > 1;
        if !is_choice {
            return vec![None; all.len()];
        }
        strengths(&all, self.own_measure(), first)
    }

    /// The board as it was, if it is finished and right.
    fn own_measure(&self) -> Option<Measure> {
        let own = self.own.as_ref().filter(|o| o.beside.is_empty())?;
        let is_right = own.doubts.as_ref()?.iter().all(|d| d.about != About::Connections) && !is_wrong(&own.doubts);
        let [w, h] = own.size;
        is_right.then_some(Measure { area: w * h, length: own.length, vias: own.vias })
    }

    /// How the first of the others that is better at something compares with the board as it was, in words.
    fn against_own(&self) -> Option<String> {
        let own = self.own_measure()?;
        let review = self.own.as_ref()?.review.as_ref();
        let words = |(l, name): (&Layout, Option<&str>)| {
            let (name, r, [w, h]) = (name?, l.routed.as_ref()?, l.size);
            let new = Measure { area: w * h, length: r.length, vias: r.vias };
            let points = review.map_or(0.0, |r| l.review.points() - r.points());
            Some(compared(name, new, own, points))
        };
        let all: Vec<_> = self.all.iter().zip(self.strengths()).filter_map(words).collect();
        let best = all.iter().find(|w| w.0).or(all.first())?;
        Some(best.1.clone())
    }

    /// Whether some layout has parts on the back.
    fn has_back(&self) -> bool {
        self.all.iter().any(|l| l.to_back > 0)
    }

    /// Whether nothing better was found than the board as it was.
    fn has_no_other(&self) -> bool {
        self.own.is_some() && (0..self.all.len()).all(|i| !self.is_offered(i))
    }

    /// Takes layouts in the place of others of their kind. Gives the number of the chosen one from before
    /// among them all, if it is still there.
    fn renew(&mut self, found: Vec<Layout>, has_new_edge: bool) -> Option<usize> {
        let (mut others, mut chosen, mut before) = (Vec::new(), None, None);
        for (i, l) in std::mem::take(&mut self.all).into_iter().enumerate() {
            let is_chosen = i == self.chosen;
            if l.has_new_edge != has_new_edge {
                chosen = chosen.or(is_chosen.then_some(others.len()));
                others.push(l);
            } else if is_chosen {
                before = Some(l);
            }
        }
        let mut found = found;
        let mut same = None;
        if let Some(before) = before {
            same = found.iter().position(|l| is_same(&l.proposal, &before.proposal));
            if same.is_none() && self.is_picked && !self.is_own() {
                // What somebody picked stays, also if there are better ones by now.
                same = Some(found.len());
                found.push(before);
            }
        }
        // Those that keep to the edge come first.
        let (first, last) = if has_new_edge { (others, found) } else { (found, others) };
        let [same, chosen] = if has_new_edge {
            [same.map(|i| i + first.len()), chosen]
        } else {
            [same, chosen.map(|i| i + first.len())]
        };
        self.all = first.into_iter().chain(last).collect();
        chosen.or(same)
    }

    fn board(&self) -> &Board {
        let l = &self.all[self.chosen];
        l.routed.as_ref().filter(|_| self.with_tracks).map_or(&l.placed.board, |r| &r.made.board)
    }
}

#[derive(Default)]
pub(crate) struct Layouts {
    /// It begins once the copper areas are as they will be. These parts move, or all.
    due: Option<Due>,
    running: Option<Running>,
    /// Whether all parts move.
    is_all: bool,
    /// The tracks were asked for already, and come after that.
    then_routes: bool,
    choice: Option<Choice>,
}

impl Layouts {
    pub(crate) fn is_placing(&self) -> bool {
        self.due.is_some() || self.running.is_some()
    }

    /// Whether the tracks have to wait until the parts have their places. Then they come after that.
    pub(crate) fn route_later(&mut self) -> bool {
        self.then_routes |= self.is_placing();
        self.is_placing()
    }

    /// Whether it works, or waits for a choice, so that nothing else is to be done now.
    pub(crate) fn has_the_word(&self) -> bool {
        self.is_placing() || self.choice.as_ref().is_some_and(|c| !c.with_tracks)
    }

    /// What all parts are being placed from right now, if anything.
    pub(crate) fn origin(&self) -> Option<&Origin> {
        let due = self.due.as_ref().and_then(|d| d.from.as_ref());
        due.or(self.running.as_ref().map(|r| &r.origin)).filter(|_| self.is_all)
    }
}

/// What a board was placed from, to place it again another way. Undo and redo are not needed for that, so
/// that each layout is a step of its own to go back to.
#[derive(Clone)]
pub(crate) struct Origin {
    version: usize,
    /// The board as it was before its parts had places.
    pub base: Arc<Board>,
    /// How many times it was placed. Each time finds other layouts.
    turn: u64,
    /// We laid its tracks as well.
    pub routed: bool,
}

/// The next search.
struct Due {
    only: Option<HashSet<NodeId>>,
    /// `None` for the board as it is.
    from: Option<Origin>,
}

/// The board to begin with.
struct Start {
    ready: Ready,
    /// It has copper areas of its own.
    has_areas: bool,
    /// The board as it was, if this one has lost its edge.
    was: Option<Board>,
}

fn areas(board: &Board) -> impl Iterator<Item = NodeId> {
    board.zones.iter().filter(|z| z.keepout.is_none()).map(|z| z.node)
}

/// The board with its parts in their places. Ground comes with the tracks.
fn made(start: &Start, proposal: &Proposal) -> Result<Made, EditError> {
    let own = &start.ready;
    let mut board = own.board.clone();
    let old = old_tracks(&board, proposal);
    board.edit("Place parts", |e| {
        e.delete(&old)?;
        proposal.apply(e)
    })?;
    let moved: HashSet<NodeId> = proposal.moves.iter().map(|m| m.node).collect();
    widen_holes(&mut board, &moved)?;
    trim_print(&mut board, &moved)?;
    if !start.has_areas {
        let ground: Vec<NodeId> = areas(&board).collect();
        if !ground.is_empty() {
            board.edit("Leave ground out", |e| e.delete(&ground))?;
        }
    }
    let mini = Mini::of_board(&board);
    Ok(Made { board, mini })
}

fn work(own: &Start, options: &Options, watch: &Watch) -> Result<Vec<Layout>, EditError> {
    let goes_on = |part: f64| {
        watch.done.fetch_max((part * 1000.0) as u32, Ordering::Relaxed);
        !watch.stopped.load(Ordering::Relaxed)
    };
    let ready = &own.ready;
    let all = arrange(&ready.board, ready.roles.clone(), options, &goes_on);
    all.into_iter()
        .map(|proposal| layout(own, proposal, None))
        .collect::<Result<_, _>>()
        .map(others)
}

fn layout(own: &Start, proposal: Proposal, routed: Option<Routed>) -> Result<Layout, EditError> {
    let placed = made(own, &proposal)?;
    let was = own.was.as_ref().unwrap_or(&own.ready.board);
    let left: HashSet<NodeId> = placed.board.tracks.iter().map(|t| t.node).collect();
    let gone = was.tracks.iter().filter(|t| !left.contains(&t.node));
    let left_vias: HashSet<NodeId> = placed.board.vias.iter().map(|v| v.node).collect();
    let vias = was.vias.iter().filter(|v| !left_vias.contains(&v.node)).count();
    let lost = (length_of(gone), vias);
    let places = |b: &Board| -> Vec<_> {
        b.footprints.iter().map(|f| (f.node, f.transform, f.side)).collect()
    };
    let is_as_before = proposal.outline.is_none() && places(was) == places(&placed.board);
    let size = size_of(&placed.board);
    let review = review(&placed.board, own.ready.roles.clone());
    let to_back = proposal.to_back(&placed.board);
    Ok(Layout {
        size,
        look: look_of(&placed.board),
        review,
        placed,
        proposal,
        routed,
        doubts: None,
        lost,
        is_as_before,
        to_back,
        has_new_edge: own.was.is_some(),
    })
}

/// Leaves out what is already on the board, unless there is nothing else.
fn others(mut all: Vec<Layout>) -> Vec<Layout> {
    if all.iter().any(|l| !l.is_as_before) {
        all.retain(|l| !l.is_as_before);
    }
    all
}

/// In millimetres. The sum of nothing is a zero with a minus otherwise.
fn length_of<'a>(tracks: impl IntoIterator<Item = &'a Track>) -> f64 {
    0.0 + tracks.into_iter().map(track_length).sum::<f64>() / 1e6
}

/// The pads as they are seen from the corner of the board, in tenths of a millimetre.
fn look_of(board: &Board) -> Vec<(i64, i64, NetId, bool)> {
    let corner = ecad_shape::closed::board_area(board, 10_000).area.bounds().min;
    let step = |nm: i32, from: i32| (i64::from(nm) - i64::from(from) + 50_000).div_euclid(100_000);
    let pads = board.footprints.iter().flat_map(|f| f.pads.iter().map(move |p| (f, p)));
    let mut all: Vec<_> = pads
        .map(|(f, p)| (p.position, p.net, f.side == Layer::B_CU))
        .map(|(at, net, is_back)| (step(at.x, corner.x), step(at.y, corner.y), net, is_back))
        .collect();
    all.sort_unstable();
    all
}

/// Width and height in millimetres.
pub(crate) fn size_of(board: &Board) -> [f64; 2] {
    let (w, h) = ecad_shape::closed::board_area(board, 10_000).area.bounds().size();
    [w as f64 / 1e6, h as f64 / 1e6]
}

/// What is wrong with a board once its copper areas are filled anew.
fn faults(mut board: Board) -> Vec<Doubt> {
    let poured = ecad_fill::refill(board.clone());
    // If that fails, the areas are found to be wrong.
    let _ = board.edit("Fill", |e| poured.store(e));
    doubts(&board, false)
}

/// Lets the router find out which layout is the best one. If `all_move`, others are searched as long as
/// something stays open, and then smaller boards. `better` gets the best ones so far. Gives nothing if
/// that got them all.
fn try_all(
    own: &Start,
    options: &Options,
    all: Vec<Proposal>,
    compute: &Compute,
    watch: &ecad_compute::Watch,
    better: &mut dyn FnMut(Vec<Layout>),
) -> Result<Vec<Layout>, EditError> {
    let (board, roles) = (&own.ready.board, &own.ready.roles);
    let with_ground = |b: &mut Board| own.ready.add_ground(b);
    let finished = |t: &ecad_arrange::Trial| -> Result<Layout, EditError> {
        let r = &t.routed;
        let moved: HashSet<NodeId> = t.proposal.moves.iter().map(|m| m.node).collect();
        let (board, homeless) =
            complete(t.finished()?, board, &moved, own.ready.gets_ground, compute, &watch.quiet_part())?;
        let mut found: Vec<Doubt> = homeless.into_iter().collect();
        found.extend(ecad_finish::left_out(&own.ready.board, &board));
        found.extend(doubts(&board, false));
        let routed = Routed {
            open: count_open(&board),
            wanted: r.wanted,
            length: length_of(&board.tracks),
            vias: board.vias.len(),
            made: Made { mini: Mini::of_board(&board), board },
        };
        Ok(Layout { doubts: Some(found), ..layout(own, t.proposal.clone(), Some(routed))? })
    };
    let all_finished = |all: &[ecad_arrange::Trial]| -> Result<Vec<Layout>, EditError> {
        watch.begin("finishing the best ones");
        let all: Result<Vec<Layout>, EditError> =
            compute.pool.install(|| all.par_iter().map(finished).collect());
        let mut all = all?;
        // The router knows nothing of names that found no room and the like.
        all.sort_by_key(|l| (l.routed.as_ref().map_or(0, |r| r.open), is_wrong(&l.doubts)));
        Ok(others(all))
    };
    if options.only.is_some() {
        return all_finished(&try_out_with(board, all, compute, watch, &with_ground)?);
    }
    let known = |all: &[ecad_arrange::Trial]| {
        all.iter().map(|t| (t.proposal.clone(), t.routed.open.len())).collect::<Vec<_>>()
    };
    let mut last = Vec::new();
    let found = place_and_route_from(
        board,
        roles,
        options,
        all,
        compute,
        watch,
        &with_ground,
        &mut |all| {
            let seen = known(all);
            if let Ok(all) = all_finished(all) {
                better(all);
                last = seen;
            }
        },
    )?;
    let is_known = last.len() == found.len()
        && last.iter().zip(&known(&found)).all(|(a, b)| is_same(&a.0, &b.0) && a.1 == b.1);
    if is_known { Ok(Vec::new()) } else { all_finished(&found) }
}

/// Whether nobody could tell two layouts apart: every pad lies within a hair of the same place.
fn looks_like(a: &Layout, b: &Layout) -> bool {
    let is_near = |p: &(i64, i64, NetId, bool), q: &(i64, i64, NetId, bool)| {
        (p.0 - q.0).abs() <= 3 && (p.1 - q.1).abs() <= 3 && (p.2, p.3) == (q.2, q.3)
    };
    a.look.len() == b.look.len()
        && a.size.iter().zip(&b.size).all(|(a, b)| (a - b).abs() < 0.6)
        && a.look.iter().zip(&b.look).all(|(p, q)| is_near(p, q))
}

/// Whether two proposals put every part to the same place.
fn is_same(a: &Proposal, b: &Proposal) -> bool {
    let places = |p: &Proposal| p.moves.iter().map(|m| (m.node, m.to)).collect::<Vec<_>>();
    a.outline == b.outline && places(a) == places(b)
}

pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// One of the boards to choose from. Says whether it was picked, and where its words go.
fn field(ui: &mut Ui, key: u64, row: Area, is_chosen: bool, mini: &Option<Mini>) -> (bool, Area) {
    let r = ui.sense(key, row);
    if is_chosen || r.hovered {
        ui.fill(row, 0.0, if is_chosen { theme::PRESSED } else { theme::HOVER });
    }
    if is_chosen {
        ui.fill(Area { w: 3.0, ..row }, 0.0, ui.light);
    }
    let mut inner = row.inset(theme::PADDING, 8.0);
    if let Some(mini) = mini {
        mini.draw(ui, inner.cut_left(116.0));
    }
    inner.cut_left(12.0);
    inner.cut_top(4.0);
    (r.clicked && !is_chosen, inner)
}

/// How good the places of the parts are, at the right end of a line.
fn points(ui: &mut Ui, line: Area, review: Option<&Review>) {
    if let Some(r) = review {
        let words = format!("{:.1} of 10", r.points());
        ui.text(line, Side::Right, &words, text(theme::SMALL, theme::TEXT));
    }
}

/// Whether something else than open connections is known to be wrong.
fn is_wrong(doubts: &Option<Vec<Doubt>>) -> bool {
    doubts.iter().flatten().any(|d| !matches!(d.about, About::Connections | About::Question))
}

fn has_question(doubts: &Option<Vec<Doubt>>) -> bool {
    doubts.iter().flatten().any(|d| d.about == About::Question)
}

/// What a finished layout measures: square millimetres, millimetres of track, and vias.
#[derive(Clone, Copy)]
struct Measure {
    area: f64,
    length: f64,
    vias: usize,
}

/// A board called `name` against the one as it was: whether it is better at something, and the words for it. Only
/// what can be seen counts. `points` is how many more it has.
fn compared(name: &str, new: Measure, own: Measure, points: f64) -> (bool, String) {
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    let mut say = |is_good: bool, words: String| if is_good { &mut good } else { &mut bad }.push(words);
    let area = 100.0 * (new.area / own.area - 1.0);
    if area.abs() >= 1.0 {
        say(area < 0.0, format!("{:.0} % {}", area.abs(), if area < 0.0 { "smaller" } else { "larger" }));
    }
    let length = new.length - own.length;
    if length.abs() > 0.01 * own.length {
        say(length < 0.0, format!("{:.0} mm {} track", length.abs(), if length < 0.0 { "less" } else { "more" }));
    }
    if new.vias != own.vias {
        let what = if new.vias.abs_diff(own.vias) == 1 { "via" } else { "vias" };
        let more = if new.vias < own.vias { "fewer" } else { "more" };
        say(new.vias < own.vias, format!("{} {more} {what}", new.vias.abs_diff(own.vias)));
    }
    // They stand on both cards, so they only count here if nothing else tells the two apart.
    if good.is_empty() && bad.is_empty() && points.abs() >= 0.05 {
        let more = if points > 0.0 { "more" } else { "fewer" };
        if points > 0.0 { &mut good } else { &mut bad }.push(format!("{:.1} {more} points", points.abs()));
    }
    let (good, bad) = (good.join(", "), bad.join(", "));
    let words = match (good.is_empty(), bad.is_empty()) {
        (true, true) => "The best new one is as good as yours.".to_owned(),
        (true, false) => format!("Yours is still the best. The new one: {bad}."),
        (false, true) => format!("{name} against yours: {good}."),
        (false, false) => format!("{name} against yours: {good}, but {bad}."),
    };
    (!good.is_empty(), words)
}

/// What each layout is best at, for those that are without mistakes. The first one of them is the best. None is
/// called the best at what the board as it was does as well.
fn strengths(all: &[Option<Measure>], own: Option<Measure>, first: &'static str) -> Vec<Option<&'static str>> {
    let mut out = vec![None; all.len()];
    if let Some(i) = all.iter().position(Option::is_some) {
        out[i] = Some(first);
    }
    // Only what can be seen counts, so nobody has to think about half a millimetre.
    let mut least = |name: &'static str, value: &dyn Fn(Measure) -> f64| {
        let values = || all.iter().enumerate().filter_map(|(i, m)| Some((value((*m)?), i)));
        let own = own.map(value);
        let low = values().map(|v| v.0).fold(f64::INFINITY, f64::min);
        let is_low = |v: f64| 0.99 * v <= low;
        // Of several that are alike the first one has the name, and none if one of them has another.
        let alike: Vec<usize> = values().filter(|v| is_low(v.0)).map(|v| v.1).collect();
        let is_special = own.is_some() || values().any(|v| !is_low(v.0));
        if is_special && own.is_none_or(|v| !is_low(v)) && alike.iter().all(|&i| out[i].is_none()) && !alike.is_empty() {
            out[alike[0]] = Some(name);
        }
    };
    least("Smallest", &|m| m.area);
    least("Short tracks", &|m| m.length);
    least("Fewest vias", &|m| m.vias as f64);
    out
}

/// Words in the room of two lines, also if they need less, so that what is below stays where it is.
fn two_lines(ui: &mut Ui, rest: &mut Area, words: &str, style: TextStyle) {
    let lines = ui.wrapped(words, rest.w, 2, style);
    for i in 0..2 {
        let row = rest.cut_top(STEP);
        if let Some(line) = lines.get(i) {
            ui.text(row, Side::Left, line, style);
        }
    }
}

/// Whether the board is right, apart from open connections, as those are said already.
fn verdict(ui: &mut Ui, mut at: Area, doubts: &Option<Vec<Doubt>>) {
    if doubts.is_none() {
        return;
    }
    let (words, color) = match is_wrong(doubts) {
        true => ("Has mistakes", theme::WARNING),
        false if has_question(doubts) => ("One thing to measure", theme::WARNING),
        false => ("No mistakes", theme::QUIET),
    };
    ui.text(at.cut_top(STEP), Side::Left, words, text(theme::SMALL, color));
}

/// Says at the foot of the panel what is wrong with the chosen layout, and which one is right. That
/// is found out later, so nothing above it moves.
fn wrong_with_it(ui: &mut Ui, choice: &Choice, said: &[String], is_bad: bool, rest: &mut Area) {
    let (quiet, warning) =
        (text(theme::SMALL, theme::QUIET), text(theme::SMALL, theme::WARNING));
    let mut lines = Vec::new();
    let is_right = |l: &&Layout| {
        let is_whole = l.routed.as_ref().is_none_or(|r| r.open == 0);
        is_whole && l.doubts.is_some() && !is_wrong(&l.doubts) && l.proposal.no_room.is_empty()
    };
    if is_bad && let Some(l) = choice.all.iter().find(is_right) {
        let i = choice.all.iter().position(|o| std::ptr::eq(o, l));
        let [w, h] = l.size;
        let words = match i.and_then(|i| choice.strengths()[i]) {
            Some(name) => format!("The one called \u{201c}{name}\u{201d} has no mistakes."),
            None => format!("The one of {w:.0} × {h:.0} mm has no mistakes."),
        };
        lines.extend(ui.wrapped(&words, rest.w, 2, quiet).into_iter().map(|l| (l, quiet)));
    }
    for words in said {
        lines.extend(ui.wrapped(words, rest.w, 3, warning).into_iter().map(|l| (l, warning)));
    }
    if lines.is_empty() {
        return;
    }
    lines.truncate((rest.h * 0.4 / STEP) as usize);
    let mut foot = rest.cut_bottom(lines.len() as f32 * STEP + 10.0);
    ui.fill(foot.cut_top(1.0), 0.0, theme::PANEL_EDGE);
    foot.cut_top(9.0);
    for (line, style) in &lines {
        ui.text(foot.cut_top(STEP), Side::Left, line, *style);
    }
}

impl App {
    /// Begins to place the parts that are selected, or all. What we placed already is placed anew, in
    /// another way than before.
    pub(crate) fn place_all(&mut self) {
        if self.refuses() || self.whole_is_in_the_way() {
            return;
        }
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else { return };
        let part = |t: &Target| match *t {
            Target::Part(p) => Some(doc.board.footprints[p as usize].node),
            _ => None,
        };
        let some: HashSet<NodeId> = doc.selection.iter().filter_map(part).collect();
        let is_all = some.is_empty() || some.len() == doc.board.footprints.len();
        // A search that is not done yet begins again with the same.
        let from = self.layouts.origin().cloned();
        let again = || self.placed().map(|o| Origin { turn: o.turn + 1, ..o.clone() });
        let from = from.or_else(again).filter(|_| is_all);
        self.place_from(Due { only: (!is_all).then_some(some), from }, is_all);
    }

    /// The work on the board that one waits for, if there is any.
    pub fn works_on(&self) -> Option<&'static str> {
        let tries = self.layouts.choice.as_ref().is_some_and(|c| c.trial.is_some());
        [
            (self.is_making_whole(), "making the board"),
            (self.layouts.is_placing(), "placing"),
            (self.auto.is_busy(), "routing"),
            (tries, "trying the layouts"),
        ]
        .into_iter()
        .find_map(|(is, what)| is.then_some(what))
    }

    /// How many layouts there are to choose from, and which one is on the board.
    pub fn layouts_there(&self) -> Option<(usize, usize)> {
        self.layouts.choice.as_ref().map(|c| (c.all.len(), c.chosen))
    }

    /// The middle of a layout in the list, on the screen.
    pub fn place_of_layout(&self, i: usize) -> Option<[f64; 2]> {
        let r = self.ui.place(id(("layout", i)))?;
        Some([r.x + r.w / 2.0, r.y + r.h / 2.0].map(|v| f64::from(v * self.ui.scale)))
    }

    /// What the board was placed from, if nobody changed it since.
    pub(crate) fn placed(&self) -> Option<&Origin> {
        let doc = self.doc.as_ref().filter(|d| !d.is_schematic())?;
        self.placed.last().filter(|o| o.version == doc.versions.now())
    }

    /// The board has changed by our own work since it was placed.
    pub(crate) fn note_placed(&mut self, origin: Origin) {
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else { return };
        let version = doc.versions.now();
        self.placed.retain(|o| o.version < version);
        self.placed.push(Origin { version, ..origin });
    }

    /// Places all parts anew on another board: one with other layers, or another edge.
    pub(crate) fn place_on(&mut self, base: Board, origin: Origin) {
        let routed = origin.routed || self.auto.is_busy();
        self.auto = Default::default();
        let from = Some(Origin { base: Arc::new(base), routed, ..origin });
        self.place_from(Due { only: None, from }, true);
    }

    fn place_from(&mut self, due: Due, is_all: bool) {
        self.cancel_move();
        self.layouts = Layouts { due: Some(due), is_all, ..Layouts::default() };
        self.select(Vec::new());
        self.panels = true;
        self.leave_space();
        self.look_at_layouts();
    }

    pub(crate) fn shows_layouts(&self) -> bool {
        self.layouts.due.is_some()
            || self.layouts.running.is_some()
            || self.layouts.choice.is_some()
    }

    /// Seconds until its progress is to be drawn again.
    pub(crate) fn time_to_lay(&self) -> Option<f64> {
        let is_trying = self.layouts.choice.as_ref().is_some_and(|c| c.trial.is_some());
        (self.layouts.running.is_some() || is_trying).then_some(MOVES)
    }

    pub(crate) fn look_at_layouts(&mut self) {
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else { return };
        // Another change may follow on an undo, with the number of the one that is gone.
        let last = doc.versions.now();
        self.placed.retain(|o| o.version <= last);
        if !doc.filling.is_busy()
            && let Some(Due { only, from }) = self.layouts.due.take()
        {
            let (send, result) = channel();
            let shown = Arc::downgrade(&doc.board);
            let is_ours = from.is_some();
            let new = || Origin { version: 0, base: doc.board.clone(), turn: 0, routed: false };
            let origin = from.unwrap_or_else(new);
            let (board, watch) = (origin.base.clone(), Arc::new(Watch::default()));
            let seed = origin.turn;
            let (send_tried, tried) = channel();
            let routing = Arc::new(ecad_compute::Watch::default());
            let (send_checked, checks) = channel();
            let edge = Arc::new(AtomicU8::new(KEEPS));
            let since = Instant::now();
            let trial = Some(Trial { watch: routing.clone(), result: tried, since, edge: edge.clone() });
            let running = Running {
                board: shown,
                watch: watch.clone(),
                result,
                trial,
                checks: Some(checks),
                origin,
                is_ours,
            };
            let design = self.halves().find_map(|d| d.pages.as_ref()).map(|p| p.design.clone());
            let (compute, wake) = (self.compute.clone(), self.wake.clone());
            let is_new = only.is_none();
            let is_missed = is_new && !is_ours && !board.tracks.is_empty();
            // Its own thread, as the work itself spreads over the pool.
            std::thread::spawn(move || {
                let drawn = design.map_or_else(Drawn::default, |d| Drawn::of(&d));
                // The board is to be free again before anyone looks at the result.
                let own = Board::clone(&board);
                drop(board);
                let was = is_missed.then(|| own.clone());
                let wish = chosen(&own);
                let has_areas = areas(&own).next().is_some();
                let open_edge = is_new.then(|| with_open_edge(&own)).flatten();
                let original = own.clone();
                let own = if is_new { marked(own) } else { own };
                let own = match ready(own, &drawn, is_new, wish) {
                    Ok(ready) => Start { ready, has_areas, was: None },
                    Err(e) => {
                        let _ = send.send(Err(e));
                        return wake();
                    }
                };
                let options = Options { only, seed, offers_back: is_new, ..Options::default() };
                let made = compute.pool.install(|| work(&own, &options, &watch));
                let all = made.iter().flatten().map(|l| l.proposal.clone());
                let all: Vec<Proposal> = all.collect();
                let layers = own.ready.layers.clone();
                let found = |all, goes_on, has_new_edge| Found {
                    all,
                    layers: layers.clone(),
                    goes_on,
                    has_new_edge,
                };
                if send.send(made.map(|all| found(all, true, false))).is_err() {
                    return;
                }
                wake();
                if let Some(was) = was {
                    // Nobody waits for it once the choice is made.
                    let _ = send_checked.send(compute.pool.install(|| {
                        let seen = review(&was, own.ready.roles.clone());
                        (faults(was), seen)
                    }));
                    wake();
                }
                if all.is_empty() || routing.is_stopped() {
                    return;
                }
                let is_whole = |l: &Layout| l.routed.as_ref().is_some_and(|r| r.open == 0)
                    && l.proposal.no_room.is_empty();
                let mut fits = false;
                let mut better = |all: Vec<Layout>| {
                    fits |= all.iter().any(is_whole);
                    if !all.is_empty() && send_tried.send(Ok(found(all, true, false))).is_ok() {
                        wake();
                    }
                };
                edge.store(if open_edge.is_some() { FOLLOWS } else { KEEPS }, Ordering::Relaxed);
                let tried = try_all(&own, &options, all, &compute, &routing, &mut better);
                let (open, is_round) = match (open_edge, tried) {
                    (Some(edge), Ok(all)) if !routing.is_stopped() => {
                        better(all);
                        edge
                    }
                    (_, tried) => {
                        if send_tried.send(tried.map(|all| found(all, false, false))).is_ok() {
                            wake();
                        }
                        return;
                    }
                };
                // Now without the edge that it has. That is only worth a look if it saves board, or if not
                // everything fits on this one.
                let [w, h] = size_of(&original);
                let least = if fits { WORTH * w * h } else { f64::INFINITY };
                let keep = |mut all: Vec<Layout>| {
                    all.retain(|l| is_whole(l) && l.size[0] * l.size[1] < least);
                    all
                };
                edge.store(RUNS, Ordering::Relaxed);
                let form = if is_round { Form::Round } else { Form::Rectangle };
                let wish = Some(crate::layers::count(&original));
                let tried = ready(marked(open), &drawn, true, wish).and_then(|ready| {
                    let own = Start { ready, has_areas: false, was: Some(original) };
                    let options = Options { form, move_connectors: true, ..options };
                    let mut better = |all| {
                        let all = keep(all);
                        if !all.is_empty() && send_tried.send(Ok(found(all, true, true))).is_ok() {
                            wake();
                        }
                    };
                    try_all(&own, &options, Vec::new(), &compute, &routing, &mut better)
                });
                if send_tried.send(tried.map(|all| found(keep(all), false, true))).is_ok() {
                    wake();
                }
            });
            self.layouts.running = Some(running);
            return;
        }
        let Some(running) = &self.layouts.running else {
            let version = doc.versions.now();
            let mut is_back = false;
            if let Some(c) = self.layouts.choice.as_mut().filter(|c| c.version != version) {
                match &mut c.own {
                    // An undo leads back to the board as it was, and the others are still there.
                    Some(own) if !own.is_on && c.version == version + 1 => {
                        (own.is_on, c.is_picked, c.version) = (true, true, version);
                        is_back = true;
                    }
                    _ => self.layouts.choice = None,
                }
            }
            if is_back {
                // It may lie elsewhere, and be larger.
                self.run(Command::Fit);
            }
            self.look_at_doubts();
            return self.look_at_trial();
        };
        if !std::ptr::eq(running.board.as_ptr(), Arc::as_ptr(&doc.board)) {
            self.layouts.running = None;
            let text = "Placing has stopped, as the board was changed";
            return self.tell(text.to_owned(), false);
        }
        if self.has_hands_full() {
            return;
        }
        let made = match running.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("this program has a fault there".to_owned()),
            Ok(made) => made.map_err(|e| e.to_string()),
        };
        let Some(mut running) = self.layouts.running.take() else { return };
        let (trial, checks) = (running.trial.take(), running.checks.take());
        let (origin, is_ours) = (running.origin.clone(), running.is_ours);
        drop(running);
        match made {
            Err(e) => self.tell(format!("The parts could not be placed: {e}"), true),
            Ok(found) if found.all.is_empty() => {
                self.tell("There is nothing that may move".to_owned(), false);
            }
            Ok(Found { all, layers, .. }) => {
                let own = Own::of(&doc.board).filter(|_| self.layouts.is_all && !is_ours);
                let choice = Choice {
                    finished: None,
                    version: doc.versions.now(),
                    own,
                    all,
                    layers,
                    unmet: Vec::new(),
                    on_others: Vec::new(),
                    chosen: 0,
                    is_picked: false,
                    front_only: false,
                    with_tracks: false,
                    trial,
                    has_two_edges: false,
                    checks,
                    then_routes: origin.routed || self.layouts.then_routes,
                    origin,
                };
                // One that lacks parts is nothing to stay with.
                if choice.own.as_ref().is_some_and(|o| o.is_on && o.beside.is_empty()) {
                    self.layouts.choice = Some(choice);
                    return;
                }
                self.take_layout(choice, false);
                self.run(Command::Fit);
            }
        }
    }

    /// Takes what is wrong with the board as it was.
    fn look_at_doubts(&mut self) {
        let Some(choice) = &mut self.layouts.choice else { return };
        let found = choice.checks.as_ref().and_then(|c| c.try_recv().ok());
        if let Some((own, (found, review))) = choice.own.as_mut().zip(found) {
            (own.doubts, own.review) = (Some(found), Some(review));
        }
    }

    /// Takes what the router found for the layouts. The best one comes to the top, and onto the
    /// board if nobody has chosen another.
    fn look_at_trial(&mut self) {
        if self.has_hands_full() {
            return;
        }
        let Some(choice) = &mut self.layouts.choice else { return };
        let Some(trial) = &choice.trial else { return };
        choice.has_two_edges |= trial.edge.load(Ordering::Relaxed) != KEEPS;
        let tried = match trial.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("this program has a fault there".to_owned()),
            Ok(tried) => tried.map_err(|e| e.to_string()),
        };
        let (all, has_new_edge) = match tried {
            Ok(found) if found.goes_on => (found.all, found.has_new_edge),
            Ok(found) => {
                choice.finished = Some(trial.since.elapsed());
                choice.trial = None;
                if found.all.is_empty() {
                    let routes = std::mem::take(&mut choice.then_routes);
                    if routes && !choice.with_tracks && !choice.is_own() {
                        self.run(Command::Route);
                    }
                    return;
                }
                (found.all, found.has_new_edge)
            }
            Err(e) => {
                choice.trial = None;
                return self.tell(format!("The layouts could not be routed: {e}"), true);
            }
        };
        let Some(mut choice) = self.layouts.choice.take() else { return };
        let now = &choice.all[choice.chosen];
        let lacks_room = !now.proposal.no_room.is_empty() || now.routed.as_ref().is_some_and(|r| r.open > 0);
        // On another edge there is room for all.
        let is_way_out = has_new_edge && !now.has_new_edge && lacks_room && !choice.is_picked && !choice.is_own();
        let is_kept = now.has_new_edge != has_new_edge && !is_way_out;
        let same = choice.renew(all, has_new_edge);
        let way_out = is_way_out.then(|| choice.all.iter().position(|l| l.has_new_edge)).flatten();
        let stays = same.filter(|_| choice.is_picked || is_kept);
        choice.chosen = way_out.or(stays).unwrap_or(0);
        // The tracks wait for the best layout.
        let routes = choice.trial.is_none() && std::mem::take(&mut choice.then_routes);
        let routes = routes && !choice.with_tracks && !choice.is_own();
        if choice.is_own() || is_kept || (!choice.with_tracks && Some(choice.chosen) == same) {
            self.layouts.choice = Some(choice);
            if routes {
                self.run(Command::Route);
            }
            return;
        }
        let is_other = Some(choice.chosen) != same;
        self.take_layout(choice, true);
        if is_other {
            self.run(Command::Fit);
        }
        if routes {
            self.run(Command::Route);
        }
    }

    /// Whether the tracks of the layout on the board are known, but not on it. Then they come.
    pub(crate) fn take_known_tracks(&mut self) -> bool {
        let is_known =
            |c: &mut Choice| !c.is_own() && !c.with_tracks && c.all[c.chosen].routed.is_some();
        let Some(mut choice) = self.layouts.choice.take_if(is_known) else {
            // The router is wanted for this one alone now.
            if let Some(choice) = &mut self.layouts.choice {
                choice.trial = None;
            }
            return false;
        };
        // Others that come later would take its place.
        choice.trial = None;
        choice.with_tracks = true;
        self.take_layout(choice, true);
        true
    }

    /// Goes on with one of the layouts, in place of the one before.
    fn take_layout(&mut self, mut choice: Choice, instead: bool) {
        self.drop_tool();
        if instead && !choice.is_own() {
            self.run(Command::Undo);
        }
        if let Some(own) = &mut choice.own {
            own.is_on = false;
        }
        let Some(doc) = &mut self.doc else { return };
        let old = Board::clone(&doc.board);
        doc.take_moved(choice.board().clone().in_place_of(old, "Place parts"), "Place parts");
        choice.version = doc.versions.now();
        let moved: Vec<NodeId> = choice.proposal().moves.iter().map(|m| m.node).collect();
        let unmet = ecad_arrange::wish::misplaced(&doc.board).into_iter();
        let name = |n: NodeId| doc.board.footprints.iter().find(|f| f.node == n);
        let names = unmet.filter(|b| moved.contains(&b.node)).filter_map(|b| name(b.node));
        choice.unmet = names.map(|f| f.reference().to_owned()).collect();
        let names = choice.proposal().on_others.iter().filter_map(|n| name(*n));
        choice.on_others = names.map(|f| f.reference().to_owned()).collect();
        let with_tracks = choice.with_tracks && choice.all[choice.chosen].routed.is_some();
        let origin = Origin { routed: with_tracks || choice.then_routes, ..choice.origin.clone() };
        self.layouts.choice = Some(choice);
        if self.layouts.is_all {
            self.note_placed(origin);
        }
        self.after_change();
        self.notice = None;
    }

    /// Puts away what is said about finished work at the side. Says whether there was something.
    pub(crate) fn close_results(&mut self) -> bool {
        if self.has_selection() || self.on_schematic() {
            return false;
        }
        // Tracks that are still being looked for would be lost.
        let layout = self.layouts.choice.take_if(|c| c.trial.is_none());
        layout.is_some() | self.auto.outcome.take().is_some()
    }

    pub(crate) fn end_layouts(&mut self) {
        self.layouts.choice = None;
    }

    /// Takes another of the layouts, if there are so many.
    pub fn choose_layout(&mut self, i: usize) {
        if let Some(mut choice) = self.layouts.choice.take_if(|c| i < c.all.len()) {
            (choice.chosen, choice.is_picked) = (i, true);
            self.take_layout(choice, true);
            self.run(Command::Fit);
        }
    }

    /// Shows only layouts with all parts on the front, or those with some on the back too.
    pub fn show_front_only(&mut self, front_only: bool) {
        let Some(choice) = &mut self.layouts.choice else { return };
        choice.front_only = front_only;
        if front_only && !choice.is_own() && choice.all[choice.chosen].to_back > 0 {
            let first = (0..choice.all.len()).find(|&i| choice.all[i].to_back == 0 && choice.is_offered(i));
            if let Some(i) = first {
                self.choose_layout(i);
            }
        }
    }

    /// Goes back to the board as it was, with the layouts still there to choose from.
    pub fn keep_own_layout(&mut self) {
        let is_other = |c: &mut Choice| c.own.is_some() && !c.is_own();
        let Some(mut choice) = self.layouts.choice.take_if(is_other) else { return };
        self.drop_tool();
        self.run(Command::Undo);
        let Some(doc) = &self.doc else { return };
        if let Some(own) = &mut choice.own {
            own.is_on = true;
        }
        (choice.is_picked, choice.version) = (true, doc.versions.now());
        self.layouts.choice = Some(choice);
        self.after_change();
        self.run(Command::Fit);
        self.notice = None;
    }

    /// Whether the board is still as it was while there are layouts to choose from, and whether it
    /// is known what is wrong with each of them.
    pub fn layouts_wait(&self) -> Option<(bool, bool)> {
        let c = self.layouts.choice.as_ref()?;
        let is_known = c.own.as_ref().is_none_or(|o| o.doubts.is_some());
        let is_known = is_known && c.trial.is_none();
        Some((c.is_own(), is_known && c.all.iter().all(|l| l.doubts.is_some())))
    }

    /// Whether places are being searched, or better layouts.
    pub fn is_searching_layouts(&self) -> bool {
        let has_trial = |c: &Choice| c.trial.is_some();
        self.layouts.is_placing() || self.layouts.choice.as_ref().is_some_and(has_trial)
    }

    /// Width and height of each layout to choose from.
    pub fn layout_sizes(&self) -> Vec<String> {
        let all = self.layouts.choice.iter().flat_map(|c| &c.all);
        all.map(|l| format!("{:.0} × {:.0} mm", l.size[0], l.size[1])).collect()
    }

    /// Whether the search for a better layout came to its end by itself, for tests.
    pub fn layouts_finished(&self) -> bool {
        self.layouts.choice.as_ref().is_some_and(|c| c.finished.is_some() && c.trial.is_none())
    }

    /// What is said about the search for a better layout, for tests. Nothing if there is none.
    pub fn layouts_search(&self) -> Option<[String; 2]> {
        let trial = self.layouts.choice.as_ref()?.trial.as_ref()?;
        Some(words_of_search(&trial.watch, None))
    }

    /// What is said about each layout, for tests and trials without a screen.
    pub fn layout_words(&self) -> Vec<String> {
        let word = |l: &Layout| {
            let r = l.routed.as_ref();
            let tracks =
                r.map(|r| format!(", {} open, {:.0} mm, {} vias", r.open, r.length, r.vias));
            let wrong = l.doubts.iter().flatten().map(|d| d.text.as_str()).collect::<Vec<_>>();
            let [w, h] = l.size;
            let back = match l.to_back {
                0 => String::new(),
                n => format!(", {n} on the back"),
            };
            format!("{w:.0} × {h:.0} mm{}{back} [{}]", tracks.unwrap_or_default(), wrong.join("; "))
        };
        self.layouts.choice.iter().flat_map(|c| &c.all).map(word).collect()
    }

    pub(crate) fn layouts_panel(&mut self, area: Area) {
        let mut rest = area.inset(theme::PADDING, 10.0);
        let title = text(theme::TITLE, theme::TEXT).semibold();
        let quiet = text(theme::SMALL, theme::QUIET);
        let Some(choice) = &self.layouts.choice else {
            let done = self.layouts.running.as_ref();
            let done = done.map_or(0, |r| r.watch.done.load(Ordering::Relaxed)) as f32 / 1000.0;
            self.ui.text(rest.cut_top(26.0), Side::Left, "Placing the parts", title);
            let words = "Trying thousands of places for each of them";
            // Then they only have to be compared.
            let words = if done < 1.0 { words } else { "Comparing the best ones" };
            self.ui.text(rest.cut_top(22.0), Side::Left, words, quiet);
            rest.cut_top(6.0);
            let line = rest.cut_top(4.0);
            match done < 1.0 {
                true => self.ui.done_line(line, done),
                false => self.ui.moving_line(line, self.now),
            }
            rest.cut_top(14.0);
            if self.ui.side_button("stop placing", rest.cut_top(theme::BUTTON), "Stop") {
                self.layouts = Layouts::default();
            }
            return;
        };
        let mut row = rest.cut_top(theme::BUTTON);
        let done = self.ui.side_button("layout done", row.cut_right(72.0), "Done");
        let head = match (choice.all.len(), choice.proposal().moves.len()) {
            _ if choice.has_no_other() && choice.trial.is_none() => "Yours is the best".to_owned(),
            (2.., _) => "Choose a layout".to_owned(),
            (_, 1) if !self.layouts.is_all => "1 part is placed".to_owned(),
            (_, n) if !self.layouts.is_all => format!("{n} parts are placed"),
            _ => "All parts are placed".to_owned(),
        };
        self.ui.text(row, Side::Left, &head, title);
        let (keys, is_all) = (self.keys_for(Command::Arrange), self.layouts.is_all);
        let mut said = Vec::new();
        for (names, what) in
            [(&choice.unmet, "No room"), (&choice.on_others, "Something is in the way")]
        {
            let names = names.join(", ");
            match is_all {
                _ if names.is_empty() => {}
                true => said.push(format!("{what} where they are wanted: {names}")),
                false => said.push(format!(
                    "{what} for {names} at that place while the others stay. {keys} places all anew."
                )),
            }
        }
        let is_own = choice.is_own();
        let l = &choice.all[choice.chosen];
        let plain;
        let known = match &choice.own {
            Some(own) if is_own => {
                said.clear();
                let is_best = choice.trial.is_none() && choice.has_no_other();
                plain = Some(match is_best {
                    true => "No layout was found that is better than yours".to_owned(),
                    false => "Your board stays until you pick another".to_owned(),
                });
                &own.doubts
            }
            own => {
                let (mm, vias) = l.lost;
                let vias = match vias {
                    0 => String::new(),
                    n => format!(" and {}", count(n, "via", "vias")),
                };
                plain = match (own.is_some() && mm > 0.0, l.has_new_edge) {
                    (true, true) => {
                        Some(format!("Your edge, {mm:.0} mm of track{vias} go for this one"))
                    }
                    (true, false) => {
                        Some(format!("Your {mm:.0} mm of track{vias} go for this one"))
                    }
                    (false, true) => Some("The edge of your board changes for this one".to_owned()),
                    (false, false) => None,
                };
                &l.doubts
            }
        };
        // Without its tracks not all of it is wrong yet.
        let is_whole = is_own || choice.with_tracks;
        let later = known.iter().flatten().filter(|d| is_whole || d.about != About::Connections);
        said.extend(later.map(|d| match is_whole {
            true => d.text.clone(),
            false => format!("Once it has its tracks: {}", d.text),
        }));
        // Right below the head, as what is found later must not push it away from the pointer.
        let (mut switch, mut route) = (false, false);
        if !is_own && !choice.with_tracks {
            rest.cut_top(8.0);
            route = self.ui.main_button("Route: lay the tracks", rest.cut_top(theme::BUTTON));
            rest.cut_top(6.0);
        }
        wrong_with_it(&mut self.ui, choice, &said, is_wrong(known) && !is_own, &mut rest);
        // The layers above say it already, if they are there.
        let words = choice.layers.as_deref().filter(|_| !is_own && self.layers.offer.is_none());
        for words in plain.as_deref().into_iter().chain(words) {
            for line in self.ui.wrapped(words, rest.w, 3, quiet) {
                self.ui.text(rest.cut_top(STEP), Side::Left, &line, quiet);
            }
        }
        if !is_own && l.to_back > 0 {
            let words = format!(
                "{} on the back. Soldering both sides costs about {:.0} dollars more for an order.",
                count(l.to_back, "part is", "parts are"),
                ecad_finish::extra_for_back(),
            );
            for line in self.ui.wrapped(&words, rest.w, 3, quiet) {
                self.ui.text(rest.cut_top(STEP), Side::Left, &line, quiet);
            }
        }
        rest.cut_top(8.0);
        let mut front_only = None;
        // From the beginning, as nothing that is found later may move a button.
        let offers_back = self.layouts.is_all && is_shrunk(choice.board());
        if offers_back {
            let kinds = [("Parts on both sides".to_owned(), false), ("Top only".to_owned(), true)];
            let row = rest.cut_top(32.0);
            front_only = self.ui.one_of("sides", row, &kinds, choice.front_only);
            rest.cut_top(8.0);
        }
        if let Some(trial) = &choice.trial {
            // How many tries it takes shows only at the end, so no part of a whole is shown.
            let edge = trial.edge.load(Ordering::Relaxed);
            let title = match l.routed.is_some() {
                _ if edge == RUNS => "Trying a new edge",
                true => "Looking for a better one",
                false => "Trying which one routes best",
            };
            let then = (edge == FOLLOWS).then_some("After that it tries a new edge");
            let [what, ends] = words_of_search(&trial.watch, then);
            let mut row = rest.cut_top(20.0);
            self.ui.text(row.cut_right(70.0), Side::Right, &time(trial.since.elapsed()), quiet);
            self.ui.text(row, Side::Left, title, text(theme::BODY, theme::TEXT).medium());
            self.ui.moving_line(rest.cut_top(4.0), self.now);
            rest.cut_top(6.0);
            for line in [what, ends] {
                self.ui.text(rest.cut_top(STEP), Side::Left, &line, quiet);
            }
            rest.cut_top(8.0);
            let words = match (l.routed.is_some(), choice.own.is_some()) {
                (false, _) => "Each gets its tracks now, to see which one is best.",
                (true, true) => "Take one whenever you like. The best new one is right below yours.",
                (true, false) => "Take one whenever you like. The best one so far is at the top.",
            };
            two_lines(&mut self.ui, &mut rest, words, quiet);
            rest.cut_top(8.0);
        } else if let Some(took) = choice.finished {
            // It takes as much room as before, so that nothing moves away from the pointer.
            let mut row = rest.cut_top(20.0);
            self.ui.text(row.cut_right(70.0), Side::Right, &time(took), quiet);
            self.ui.text(row, Side::Left, "Finished", text(theme::BODY, theme::TEXT).medium());
            self.ui.done_line(rest.cut_top(4.0), 1.0);
            rest.cut_top(6.0);
            let has_both = choice.all.iter().any(|l| l.has_new_edge) && choice.all.iter().any(|l| !l.has_new_edge);
            let words = match (is_own, choice.has_no_other(), choice.chosen) {
                _ if has_both => "The best one comes first, with your edge and with a new one",
                (_, true, _) => "No try was better than yours",
                (true, ..) => "The best new one is right below yours",
                (false, _, 0) => "The best one is on the board",
                _ if choice.own.is_some() => "The best new one is right below yours. You chose another",
                _ => "The best one is at the top. You chose another",
            };
            two_lines(&mut self.ui, &mut rest, words, quiet);
            rest.cut_top(8.0);
            let words = match choice.has_no_other() {
                true => String::new(),
                false => choice.against_own().unwrap_or("Click another one to take it instead.".to_owned()),
            };
            two_lines(&mut self.ui, &mut rest, &words, quiet);
            rest.cut_top(8.0);
        }
        if choice.trial.is_none() && !is_own && l.routed.is_some() && choice.with_tracks {
            let row = rest.cut_top(24.0);
            switch = self.ui.check("with tracks", row, "With its tracks", choice.with_tracks);
            rest.cut_top(8.0);
        }
        let (mut pick, mut go, mut keep) = (None, None, false);
        let place = Area { x: area.x, w: area.w, ..rest };
        let doc = self.doc.as_ref();
        let own_review = choice.own.as_ref().filter(|o| o.beside.is_empty()).and_then(|o| o.review.as_ref());
        let strengths = choice.strengths();
        self.ui.scrolled("layouts", place, |ui, at| {
            let mut y = at.y;
            let name = text(theme::BODY, theme::TEXT).medium();
            let warning = text(theme::SMALL, theme::WARNING);
            if let Some(own) = &choice.own {
                let row = Area::new(at.x, y, at.w, PICTURE);
                y += PICTURE;
                let (clicked, mut inner) = field(ui, id("own layout"), row, is_own, &own.mini);
                keep = clicked;
                let line = inner.cut_top(20.0);
                ui.text(line, Side::Left, "Yours", name);
                points(ui, line, own_review);
                let [w, h] = own.size;
                let size = format!("{w:.0} × {h:.0} mm");
                ui.text(inner.cut_top(STEP), Side::Left, &size, quiet);
                let words = format!("{:.0} mm, {}", own.length, count(own.vias, "via", "vias"));
                ui.text(inner.cut_top(STEP), Side::Left, &words, quiet);
                match &own.beside[..] {
                    [] => verdict(ui, inner, &own.doubts),
                    all => {
                        let words = match all {
                            [one] => format!("{one} is not on it"),
                            _ => format!("{} parts are not on it", all.len()),
                        };
                        ui.text(inner.cut_top(STEP), Side::Left, &words, warning);
                    }
                }
            }
            let has_both = choice.has_two_edges || choice.all.iter().any(|l| l.has_new_edge);
            let mut said = None;
            for (i, l) in choice.all.iter().enumerate().filter(|(i, _)| choice.is_offered(*i)) {
                if has_both && said != Some(l.has_new_edge) {
                    said = Some(l.has_new_edge);
                    let words = if l.has_new_edge { "A new edge" } else { "Your edge stays" };
                    let head = Area::new(at.x, y + 8.0, at.w, 24.0).inset(theme::PADDING, 0.0);
                    ui.text(head, Side::Left, words, quiet);
                    y += 34.0;
                }
                let height = PICTURE + if l.to_back > 0 { STEP } else { 0.0 };
                let row = Area::new(at.x, y, at.w, height);
                y += height;
                let made = l.routed.as_ref().map_or(&l.placed, |r| &r.made);
                let is_chosen = !is_own && i == choice.chosen;
                let (clicked, mut inner) = field(ui, id(("layout", i)), row, is_chosen, &made.mini);
                if clicked {
                    pick = Some(i);
                }
                let [w, h] = l.size;
                let size = format!("{w:.0} × {h:.0} mm");
                let line = inner.cut_top(20.0);
                let strength = strengths[i];
                ui.text(line, Side::Left, strength.unwrap_or(&size), name);
                points(ui, line, Some(&l.review));
                if let Some(r) = &l.routed {
                    let (words, style) = match r.open {
                        0 if strength.is_some() => (size, quiet),
                        0 if !choice.with_tracks => ("Can be routed fully".to_owned(), quiet),
                        0 => ("All connected".to_owned(), quiet),
                        n if !choice.with_tracks => {
                            (format!("{n} of {} would stay open", r.wanted), warning)
                        }
                        n => (format!("{n} of {} open", r.wanted), warning),
                    };
                    ui.text(inner.cut_top(STEP), Side::Left, &words, style);
                    let words = format!("{:.0} mm, {}", r.length, count(r.vias, "via", "vias"));
                    ui.text(inner.cut_top(STEP), Side::Left, &words, quiet);
                } else {
                    let track = format!("About {:.0} mm of track", l.proposal.report.length);
                    ui.text(inner.cut_top(STEP), Side::Left, &track, quiet);
                }
                if l.to_back > 0 {
                    let words = format!("{} on the back", count(l.to_back, "part", "parts"));
                    ui.text(inner.cut_top(STEP), Side::Left, &words, quiet);
                }
                let bad = l.proposal.no_room.len();
                if bad > 0 {
                    let words = format!("{bad} without room");
                    ui.text(inner.cut_top(STEP), Side::Left, &words, warning);
                } else {
                    verdict(ui, inner, &l.doubts);
                }
            }
            if offers_back && choice.finished.is_some() && !choice.front_only && !choice.has_back() {
                let words = "Parts on the back would not make it clearly smaller.";
                for line in ui.wrapped(words, at.w - 2.0 * theme::PADDING, 3, quiet) {
                    let row = Area::new(at.x, y, at.w, STEP).inset(theme::PADDING, 0.0);
                    ui.text(row, Side::Left, &line, quiet);
                    y += STEP;
                }
            }
            // What an engineer would say who looks over it.
            let review = if is_own { own_review } else { Some(&l.review) };
            let remarks = review.into_iter().flat_map(|r| r.worst()).take(REMARKS);
            for (i, r) in remarks.enumerate() {
                if i == 0 {
                    let points = review.map_or(10.0, |r| r.points());
                    let head_words = format!("Why {points:.1} and not 10");
                    let head = Area::new(at.x, y + 8.0, at.w, 24.0).inset(theme::PADDING, 0.0);
                    ui.text(head, Side::Left, &head_words, quiet);
                    y += 34.0;
                }
                let lines = ui.wrapped(&r.says, at.w - 2.0 * theme::PADDING, 3, quiet);
                let row = Area::new(at.x, y, at.w, lines.len() as f32 * STEP + 8.0);
                y += row.h;
                let seen = ui.sense(id(("remark", i)), row);
                if seen.hovered && !r.parts.is_empty() {
                    ui.fill(row, 0.0, theme::HOVER);
                }
                if seen.clicked && !r.parts.is_empty() {
                    go = doc.map(|d| d.targets_of(&r.parts));
                }
                let mut inner = row.inset(theme::PADDING, 4.0);
                for line in &lines {
                    ui.text(inner.cut_top(STEP), Side::Left, line, quiet);
                }
            }
            if is_own {
                return y - at.y;
            }
            let head = Area::new(at.x, y + 8.0, at.w, 24.0).inset(theme::PADDING, 0.0);
            ui.text(head, Side::Left, "Why each part is where it is", quiet);
            y += 34.0;
            for (i, m) in l.proposal.moves.iter().enumerate().filter(|(_, m)| !m.reason.is_empty())
            {
                let w = at.w - 2.0 * theme::PADDING - 44.0;
                let lines = ui.wrapped(&m.reason, w, 4, quiet);
                let row = Area::new(at.x, y, at.w, lines.len() as f32 * STEP + 8.0);
                y += row.h;
                if row.bottom() < place.y || row.y > place.bottom() {
                    continue;
                }
                let r = ui.sense(id(("reason", i)), row);
                if r.hovered {
                    ui.fill(row, 0.0, theme::HOVER);
                }
                if r.clicked {
                    go = doc.map(|d| d.targets_of(&[m.node]));
                }
                let mut inner = row.inset(theme::PADDING, 4.0);
                let mut name = inner.cut_left(44.0);
                let style = text(theme::BODY, theme::TEXT).medium();
                ui.text(name.cut_top(STEP), Side::Left, &m.reference, style);
                for line in &lines {
                    ui.text(inner.cut_top(STEP), Side::Left, line, quiet);
                }
            }
            y - at.y
        });
        if done {
            self.layouts.choice = None;
        } else if keep {
            self.keep_own_layout();
        } else if let Some(front_only) = front_only {
            self.show_front_only(front_only);
        } else if route {
            self.run(Command::Route);
        } else if switch {
            if let Some(mut choice) = self.layouts.choice.take() {
                choice.with_tracks = !choice.with_tracks;
                self.take_layout(choice, true);
            }
        } else if let Some(i) = pick {
            self.choose_layout(i);
        } else if let Some(targets) = go {
            self.go_to_all(targets.into_iter().map(Goal::Here).collect());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_tracks_are_zero_long() {
        assert_eq!(format!("{:.0} mm", length_of(&[])), "0 mm");
    }

    #[test]
    fn each_layout_is_called_by_what_it_is_best_at() {
        let m = |area, length, vias| Some(Measure { area, length, vias });
        let of = |all: &[Option<Measure>]| strengths(all, None, "Best");
        let all = [None, m(100.0, 380.0, 70), m(100.0, 350.0, 72), m(80.0, 400.0, 71), m(100.0, 390.0, 60)];
        let names = [None, Some("Best"), Some("Short tracks"), Some("Smallest"), Some("Fewest vias")];
        assert_eq!(of(&all), names);
        // Nobody is told of what cannot be seen, or of the same twice.
        assert_eq!(of(&[m(100.0, 350.0, 5), m(100.0, 349.0, 5), m(100.0, 380.0, 5)]), [Some("Best"), None, None]);
        let two = [m(100.0, 300.0, 4), m(100.0, 310.0, 4), m(80.0, 400.0, 9), m(80.0, 410.0, 9)];
        assert_eq!(of(&two), [Some("Best"), None, Some("Smallest"), None]);
        assert_eq!(of(&[m(50.0, 100.0, 2), m(100.0, 200.0, 5)]), [Some("Best"), None]);
        assert_eq!(of(&[None, None]), [None, None]);
    }

    #[test]
    fn no_layout_is_the_best_at_what_yours_does_as_well() {
        let m = |area, length, vias| Some(Measure { area, length, vias });
        let found = |own| strengths(&[m(100.0, 386.0, 59), m(100.0, 388.0, 58), m(90.0, 365.0, 59)], own, "Best new one");
        assert_eq!(found(None), [Some("Best new one"), Some("Fewest vias"), Some("Smallest")]);
        assert_eq!(found(m(100.0, 388.0, 56)), [Some("Best new one"), None, Some("Smallest")]);
        assert_eq!(found(m(80.0, 300.0, 56)), [Some("Best new one"), None, None]);
    }

    #[test]
    fn the_best_new_one_is_compared_with_yours() {
        let m = |area, length, vias| Measure { area, length, vias };
        let own = m(100.0, 388.0, 56);
        let of = |new, points| compared("Smallest", new, own, points);
        assert_eq!(of(m(100.0, 386.0, 56), 0.0), (false, "The best new one is as good as yours.".into()));
        assert_eq!(of(m(100.0, 386.0, 59), 0.0), (false, "Yours is still the best. The new one: 3 more vias.".into()));
        let words = "Smallest against yours: 10 % smaller, 23 mm less track, 1 fewer via.";
        assert_eq!(of(m(90.0, 365.0, 55), 0.1), (true, words.into()));
        assert_eq!(of(m(90.0, 420.0, 56), 0.0), (true, "Smallest against yours: 10 % smaller, but 32 mm more track.".into()));
        assert_eq!(of(own, 0.1), (true, "Smallest against yours: 0.1 more points.".into()));
    }
}
