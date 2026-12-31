//! Routes all nets at once: they may cross at first, and each round makes that more expensive
//! where it still happens, until every net has a way of its own.

use crate::grid::{BLOCKED, FREE, Grid, Maps, SQUARE, Span, USE_BITS};
use crate::plane::{Islands, Sheet, join_covered, sheets};
use crate::solid::{Outline, Part, closest};
use crate::joined::{ByNode, Joined};
use crate::own::Own;
use crate::leads::{self, Both, Lead, Leads};
use crate::pairs::{Gate, GateId};
use crate::price::Prices;
use crate::search::{Costs, OwnVia, Planes, Port, Query, SHORT_VIA, SHORT_VIA_IF_FULL, Scratch, Way, Window};
use crate::task::{NOT_NICE, Task};
use crate::tidy::{PlacedVia, Strand};
use crate::world::{Piece, World};
use ecad_board::Layer;
use ecad_compute::Watch;
use ecad_geom::Vec2;
use ecad_sexpr::NodeId;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// A way between two pins or wires of a net.
#[derive(Clone, Debug)]
pub struct Wire {
    pub nodes: Vec<u32>,
    /// For each step, whether the track has the net's least width.
    pub thin: Vec<u8>,
    /// The pins at its start and end, and how it goes on into them. Without one it ends on another
    /// wire.
    pub pins: [Option<(u32, Landing)>; 2],
    pub cost: f32,
    /// How the lines of a pair get to its gates.
    leads: Vec<Both>,
    /// Everything that it is in the way of, once that was asked for.
    spans: OnceLock<Arc<[Span]>>,
}

/// The ways of all nets, and what the pins that they name are on the board, as each task has its own pins.
pub struct Ways {
    routes: Vec<NetRoute>,
    nodes: Vec<Option<NodeId>>,
    no_help: Vec<Vec<(u32, u32)>>,
}

#[derive(Clone, Debug, Default)]
pub struct NetRoute {
    pub wires: Vec<Wire>,
    spans: Vec<Span>,
    /// Connections that were not found.
    pub missing: u32,
    /// For each pin of the net, which others it can be joined with at all. Pins with different
    /// numbers have something between them that does not move. Empty if all are the same.
    pub regions: Vec<u32>,
    /// Pieces of planes without pins that cannot be joined with the others at all.
    stranded: u32,
    /// Points of the grid whose vias are elsewhere by now, and the points that are closest to them.
    moved: ByNode<u32>,
}

impl Wire {
    pub(crate) fn new(nodes: Vec<u32>, thin: Vec<u8>, pins: [Option<(u32, Landing)>; 2], cost: f32) -> Wire {
        Wire { nodes, thin, pins, cost, leads: Vec::new(), spans: OnceLock::new() }
    }
}

impl NetRoute {
    pub(crate) fn found(wires: Vec<Wire>, missing: u32) -> NetRoute {
        NetRoute { wires, missing, ..NetRoute::default() }
    }

    /// Connections that no order of the nets can make.
    pub fn hopeless(&self) -> u32 {
        self.regions.iter().copied().max().unwrap_or(0) + self.stranded
    }
}

/// When [`Router::make_room`] ends before all is connected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GivesUp {
    /// Only if nothing helps.
    Never,
    /// After the first try in vain.
    InVain,
    /// Then, too, and on large boards as soon as something has no way to a pair, which can move.
    ForPairs,
}

/// Where a pin can be entered.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub ports: Vec<Port>,
    /// For each port.
    pub landings: Vec<Landing>,
}

/// The place on a pin where a track ends that comes from a point of the grid.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Landing {
    pub at: Vec2,
    /// Whether there is only room for a thin track.
    pub is_thin: bool,
    /// For pairs, which gate of the pin it is.
    pub gate: u32,
}

pub struct Router<'a> {
    pub task: &'a Task,
    pub maps: Maps,
    pub entries: Vec<Entry>,
    pub routes: Vec<NetRoute>,
    /// For each net, where its planes are.
    sheets: Vec<Vec<Sheet>>,
    pub costs: Costs,
    pub(crate) prices: Prices,
    /// What the history starts with: places that are better left to others.
    bias: Vec<f32>,
    /// How far around a connection to look for ways, in steps.
    margin: usize,
    workers: Vec<Mutex<Worker>>,
    pub watch: &'a Watch,
    /// How many connections there are.
    pub wanted: u32,
    /// Connections of the nets that have been tried once.
    first_ones: u32,
    /// How many points were looked at for each net the last time.
    work: Vec<u64>,
    /// The history when the last plan was done.
    learned: Vec<f32>,
    /// What it cost by then to be in the way of others.
    last_price: f32,
    /// How many were looked at in all, how many of those in rescues, and since the last one that
    /// helped.
    looked: u64,
    in_rescues: u64,
    in_vain: u64,
    /// The same for all routers of a board.
    pub effort: Arc<Effort>,
    round: usize,
    /// Whether the last few rounds were in vain.
    is_stuck: bool,
    /// Whether it looks for the ways of pairs, before the lines are drawn.
    is_planning: bool,
    /// For the log: seconds in which all threads searched.
    searching: f64,
    /// How often something did not fit: its net, layers and place on the grid.
    did_not_fit: HashMap<(u32, u32, ecad_geom::Pt), u32>,
    /// See [`pairs::rivals`](crate::pairs::rivals).
    rivals: HashMap<GateId, Vec<(u32, GateId)>>,
    /// How the lines get to the gates of pairs.
    leads: Leads,
    /// Nets whose tracks are not made shorter than they are on the grid.
    pub stay: HashSet<u32>,
    /// Whether what stays open may take vias that do not go through the board, if there are any.
    pub goes_less_deep: bool,
    /// Whether it only finishes what it has, for which some of the time is kept back.
    pub finishes: bool,
    /// Nets whose tracks could not all be changed when it finished, as others or planes would have lost their way. They get a
    /// turn of their own the next time, or it takes a minute on large boards to find them again.
    pub(crate) awkward: BTreeSet<u32>,
    /// Nets that vias which go less deep did not help, with how much of them was missing. All of it was shut in by
    /// what does not move.
    no_help: Vec<Vec<(u32, u32)>>,
    /// Who had the points before that the lines of pairs closed.
    closed: HashMap<u32, Vec<u32>>,
    pub log: bool,
    started: Instant,
}

/// How many points of the grid were looked at for a board.
#[derive(Default, Debug)]
pub struct Effort {
    /// The most that a router needed without rescues.
    usual: AtomicU64,
    in_rescues: AtomicU64,
    /// Whether all begins anew with another order if something stays open.
    pub is_repeated: AtomicBool,
    /// Whether to stop soon where something finds no way.
    pub is_short: bool,
}

impl Effort {
    pub fn new(is_short: bool) -> Effort {
        Effort { is_short, ..Effort::default() }
    }

    /// For a router that runs beside others.
    pub fn copy(&self) -> Effort {
        let of = |v: &AtomicU64| AtomicU64::new(v.load(Relaxed));
        Effort { usual: of(&self.usual), in_rescues: of(&self.in_rescues), is_repeated: AtomicBool::default(), is_short: self.is_short }
    }

    /// Whether what is still open is not worth more time.
    pub fn is_over(&self) -> bool {
        /// So many times more than usual, but not more than this, which takes some minutes.
        const IN_ALL: (u64, u64) = (40, 1_500_000_000);
        self.is_short || self.in_rescues.load(Relaxed) > IN_ALL.1.min(IN_ALL.0 * self.usual.load(Relaxed))
    }
}

/// A connection that has not been made: two pins of a net, and where they are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Open {
    pub net: u32,
    pub from: Vec2,
    pub to: Vec2,
    /// Whether things that do not move are in the way.
    pub is_impossible: bool,
    /// Whether the net may have no tracks or vias where it would need them.
    pub is_forbidden: bool,
}

/// The room that one thread works with.
#[derive(Default)]
struct Worker {
    scratch: Scratch,
    own: Own,
}

/// What one worker does: a net and the wires to route again.
struct Job {
    net: u32,
    /// What it keeps.
    route: NetRoute,
    window: Window,
}

/// What crossing another net costs, in steps, when only a few still have to find their way between all others.
const LAST_CONFLICT: f32 = 20.0;
const MM: f64 = 1e6;
/// What a thin track costs a supply that gave way. For it, it is always the better one.
const THIN: f32 = 0.99;

impl<'a> Router<'a> {
    pub fn new(task: &'a Task, step: f64, watch: &'a Watch) -> Router<'a> {
        Router::with_maps(task, Maps::new(task, step, None), watch)
    }

    /// Gives the memory of its searches back while another router works. The next search takes it again.
    fn forget_searches(&self) {
        if self.task.is_huge() {
            self.say(|| format!("{} maps of tracks with {} sheets, and {} of vias, {:.2} GB each", self.maps.tracks.len(), self.maps.sheets.len(), self.maps.vias.len(), self.maps.grid.sheet as f64 * 4e-9));
            self.workers.iter().for_each(|w| *w.lock().unwrap() = Worker::default());
        }
    }

    /// A router for nearly the same task as another one, whose ways fit into it.
    pub fn after(old: &Router<'_>, task: &'a Task, watch: &'a Watch) -> Router<'a> {
        old.forget_searches();
        let mut new = Router::with_maps(task, Maps::new(task, old.maps.grid.step, Some(&old.maps)), watch);
        new.log = old.log;
        new.effort = old.effort.clone();
        new.costs.short = old.costs.short;
        let count = new.maps.narrow.len().min(old.maps.narrow.len());
        (0..count).filter(|&n| old.maps.narrow[n] == THIN).for_each(|n| new.maps.narrow[n] = THIN);
        new
    }

    fn with_maps(task: &'a Task, maps: Maps, watch: &'a Watch) -> Router<'a> {
        let step = maps.grid.step;
        let world = World::new(task);
        let leads = leads::find(task, &maps);
        let entries: Vec<Entry> = (0..task.pins.len()).into_par_iter().map(|p| entry(task, &maps, &world, &leads, p)).collect();
        let layers = (0..task.layers.len()).map(|l| {
            // Tracks across one layer and down the next are less in each other's way.
            const OTHER_WAY: f32 = 1.2;
            wished_way(task, l).unwrap_or_else(|| by_way(task.prices[l], OTHER_WAY, l % 2 == 0))
        });
        let costs = Costs { via: (task.via_price * MM / step) as f32, layers: layers.collect(), conflict: 0.5, short: f32::INFINITY, stacks: task.stacks() };
        let threads = rayon::current_num_threads() + 1;
        let mut maps = maps;
        let mut sheets = sheets(task, &maps);
        let sheet = maps.grid.sheet;
        join_covered(task, &maps, &mut sheets, |pin, layer| entries[pin as usize].ports.iter().any(|p| p.node as usize / sheet == layer));
        for (layer, x, y) in sheets.iter().flatten().flat_map(|s| s.bridges(&maps.grid)) {
            let i = maps.history_at(layer, x, y);
            maps.history[i] = 0.7;
        }
        crate::quiet::learn(task, &mut maps);
        Router {
            task,
            sheets,
            bias: maps.history.clone(),
            prices: Prices::new(&maps),
            maps,
            entries,
            routes: vec![NetRoute::default(); task.nets.len()],
            costs,
            margin: 0,
            workers: (0..threads).map(|_| Mutex::default()).collect(),
            watch,
            wanted: 0,
            first_ones: 0,
            work: vec![0; task.nets.len()],
            learned: Vec::new(),
            last_price: LAST_CONFLICT,
            looked: 0,
            in_rescues: 0,
            in_vain: 0,
            effort: Arc::default(),
            round: 0,
            is_stuck: false,
            is_planning: false,
            searching: 0.0,
            did_not_fit: HashMap::new(),
            rivals: crate::pairs::rivals(task),
            leads,
            stay: HashSet::new(),
            goes_less_deep: true,
            finishes: false,
            awkward: BTreeSet::new(),
            no_help: Vec::new(),
            closed: HashMap::new(),
            log: false,
            started: Instant::now(),
        }
    }

    /// Tells what is going on, with the seconds since the start.
    pub fn say(&self, what: impl Fn() -> String) {
        if self.log {
            eprintln!("{:6.2} {} [{:.1} GB]", self.started.elapsed().as_secs_f64(), what(), memory());
        }
    }

    /// The columns and rows of a node.
    fn place(&self, node: u32) -> (usize, usize) {
        let i = node as usize % self.maps.grid.sheet;
        (i % self.maps.grid.columns, i / self.maps.grid.columns)
    }

    fn layer(&self, node: u32) -> usize {
        node as usize / self.maps.grid.sheet
    }

    pub fn run(&mut self) {
        self.ease_vias();
        let nets = self.nets();
        self.wanted = nets.iter().map(|&n| self.connections(n)).sum();
        self.watch.set(0, self.wanted);
        self.route(&nets.iter().map(|&n| (n, Vec::new())).collect::<Vec<_>>());
        self.say(|| format!("{} connections are impossible", self.hopeless()));
        self.negotiate(&nets, 60);
        self.settle_fights(&nets);
        self.give_way();
        self.rescue(&nets);
        self.price_planes();
        self.improve_all(&nets);
    }

    /// Moves tracks of others that cut the ground beside fast signals, where another way is not much longer:
    /// the current of such a signal comes back right there. Crossing it the short way stays cheap.
    fn keep_ground_whole(&mut self, nets: &[u32]) {
        const AROUND: f64 = MM;
        const PRICE: f32 = 3.0;
        let task = self.task;
        // A layer that is a plane is free of tracks anyway, and one whole plane is enough.
        let last = task.layers.len() - 1;
        let beside = |l: usize| [l.checked_sub(1), (l < last).then_some(l + 1)].into_iter().flatten();
        let filled = |l: usize| task.planes.iter().filter(move |p| p.layers >> l & 1 == 1);
        let looks: Vec<Vec<usize>> = (0..=last)
            .map(|l| if beside(l).any(|b| task.prices[b] > 1.0) { Vec::new() } else { beside(l).filter(|&b| filled(b).next().is_some()).collect() })
            .collect();
        let fast: Vec<u32> = nets.iter().copied().filter(|&n| task.nets[n as usize].edge.is_some()).collect();
        if fast.is_empty() || looks.iter().all(Vec::is_empty) || self.is_stopped() {
            return;
        }
        let others: Vec<u32> = nets.iter().copied().filter(|n| !fast.contains(n)).collect();
        let plain = self.bias.clone();
        let reach = (AROUND / self.maps.grid.step).ceil() as i64;
        let (columns, rows) = (self.maps.grid.columns as i64, self.maps.grid.rows as i64);
        for _ in 0..2 {
            // The signals themselves first: rather where there is copper beside them.
            const BARE: f32 = 1.0;
            let mut has_copper: Vec<bool> = vec![false; plain.len()];
            for net in self.nets().into_iter().filter(|&n| self.has_planes(n)) {
                let Some(islands) = self.work(net, |_, own| self.islands(net, Some(own))) else { continue };
                for (l, y, from, to) in islands.runs(&vec![true; islands.sizes.len()], [0, rows as usize]) {
                    (from..to).for_each(|x| has_copper[self.maps.history_at(l, x, y)] = true);
                }
            }
            let mut bare = plain.clone();
            for (l, looks) in looks.iter().enumerate().filter(|l| !beside(l.0).any(|b| task.prices[b] > 1.0)) {
                let block = |i: usize| self.maps.history_at(i, 0, 0);
                for k in 0..block(1) {
                    if !looks.iter().any(|&b| has_copper[block(b) + k]) {
                        bare[block(l) + k] += BARE;
                    }
                }
            }
            self.maps.set_history(&bare);
            self.price_again();
            self.improve(&fast, None);
            self.mend(nets);
            let mut dear = plain.clone();
            for w in fast.iter().flat_map(|&n| &self.routes[n as usize].wires) {
                for &node in &w.nodes {
                    let ((x, y), at) = (self.place(node), self.maps.grid.point(node as usize % self.maps.grid.sheet));
                    for &l in looks[self.layer(node)].iter().filter(|&&l| filled(l).any(|p| p.outline.contains(at))) {
                        for (dx, dy) in (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy))) {
                            let (x, y) = (x as i64 + dx, y as i64 + dy);
                            if dx * dx + dy * dy <= reach * reach && (0..columns).contains(&x) && (0..rows).contains(&y) {
                                let i = self.maps.history_at(l, x as usize, y as usize);
                                dear[i] = dear[i].max(PRICE);
                            }
                        }
                    }
                }
            }
            self.maps.set_history(&dear);
            self.bias = dear;
            self.price_again();
            let before = self.cost();
            self.improve(&others, None);
            self.mend(nets);
            self.say(|| format!("ground kept whole: {before:.0} to {:.0}, {:.0} mm", self.cost(), self.length()));
        }
    }

    fn improve_all(&mut self, nets: &[u32]) {
        /// There has to be so much more time than it took once to do it again.
        const TIMES: u32 = 8;
        // What all tries did not find is not found after this either, but with another order it often is.
        if self.effort.is_repeated.load(Relaxed) && self.missing() > 0 {
            self.say(|| format!("{} are still missing, so it begins anew", self.missing()));
            return;
        }
        self.price_again();
        let mut changed = None;
        for _ in 0..3 {
            if self.is_stopped() {
                return;
            }
            let started = Instant::now();
            let before = self.cost();
            let old: Vec<Vec<Vec<u32>>> = nets.iter().map(|&n| self.nodes_of(n)).collect();
            self.improve(nets, changed.as_ref());
            self.mend(nets);
            self.say(|| format!("improved: {before:.0} to {:.0}, {:.0} mm", self.cost(), self.length()));
            // Open connections come first, and need time later.
            let is_short = self.watch.left().is_some_and(|left| left < TIMES * started.elapsed());
            if self.cost() > before * 0.998 || is_short {
                break;
            }
            let mut places = Places::new(&self.maps.grid);
            for (&net, old) in nets.iter().zip(&old) {
                let new = self.nodes_of(net);
                let was: HashSet<&Vec<u32>> = old.iter().collect();
                let is: HashSet<&Vec<u32>> = new.iter().collect();
                was.symmetric_difference(&is).for_each(|nodes| places.add(nodes));
            }
            changed = Some(places);
        }
        self.keep_ground_whole(nets);
        self.rescue(nets);
    }

    /// Which of these nets could be connected if there were no others.
    pub fn can_connect(&mut self, nets: &[u32]) -> Vec<u32> {
        self.route(&nets.iter().map(|&n| (n, Vec::new())).collect::<Vec<_>>());
        nets.iter().copied().filter(|&n| !self.open(n).iter().any(|o| o.is_impossible)).collect()
    }

    /// Finds ways for the pairs, and for all others only as far as it shows where there is room.
    /// Gives the links that cannot be made even if there were no others. [`Router::go_on_planning`] does the rest.
    pub fn plan(&mut self, links: &[u32]) -> Vec<u32> {
        self.ease_vias();
        self.is_planning = true;
        let nets = self.nets();
        self.wanted = nets.iter().map(|&n| self.connections(n)).sum();
        self.watch.set(0, self.wanted);
        self.route(&nets.iter().map(|&n| (n, Vec::new())).collect::<Vec<_>>());
        links.iter().copied().filter(|&n| self.routes[n as usize].hopeless() > 0).collect()
    }

    /// Moves the ways of a plan until none are in the way of others.
    pub fn go_on_planning(&mut self, links: &[u32]) {
        let nets = self.nets();
        self.negotiate(&nets, 30);
        self.settle_plan(&nets, links);
    }

    /// Like [`Router::plan`], but goes on from the ways that another router found.
    pub fn plan_from(&mut self, old: Router<'_>, links: &[u32]) {
        self.ease_vias();
        self.is_planning = true;
        let kept = self.kept_of(&old, &old.ways());
        if self.maps.grid.is_same(&old.maps.grid) {
            // What was learned about places still holds, and what is left has to find its way between all others.
            // Without a fight nothing was learned.
            if !old.learned.is_empty() {
                self.maps.set_history(&old.learned);
            }
            self.margin = old.margin;
            self.costs.conflict = LAST_CONFLICT;
        } else {
            self.costs.conflict = 2.0;
        }
        // Its maps take gigabytes on large boards.
        drop(old);
        self.route(&kept);
        let nets = self.nets();
        self.negotiate(&nets, 30);
        self.settle_plan(&nets, links);
    }

    fn settle_plan(&mut self, nets: &[u32], links: &[u32]) {
        self.settle_fights(nets);
        self.price_planes();
        self.price_again();
        let open = links.iter().filter(|&&n| self.is_open(n)).count();
        self.say(|| format!("{open} of {} pairs have no way yet, {} others", links.len(), self.missing() as usize - open));
    }

    /// Tries harder to find ways for pairs, and better ones. The lines of the pairs do not move any
    /// more later on, so all others need to have a way by now, too.
    pub fn improve_plan(&mut self, links: &[u32]) {
        if self.missing() > 0 {
            self.give_way();
            let nets = self.nets();
            self.make_room(&nets, links, 0, GivesUp::InVain);
        }
        self.costs.conflict = f32::INFINITY;
        if !self.is_stopped() {
            self.improve(links, None);
        }
    }

    /// Does not let a pair start or end at a gate any more.
    pub fn close_gate(&mut self, net: u32, layer: usize, at: Vec2) {
        self.close_gates(net, |g| g.layer == layer && g.at == at);
    }

    /// The same for several gates.
    pub fn close_gates(&mut self, net: u32, is_closed: impl Fn(&Gate) -> bool) {
        for &p in &self.task.nets[net as usize].pins {
            let gates = &self.task.pins[p as usize].gates;
            let entry = &mut self.entries[p as usize];
            let is_left = |(_, l): &(Port, Landing)| !is_closed(&gates[l.gate as usize]);
            let ports = std::mem::take(&mut entry.ports).into_iter().zip(std::mem::take(&mut entry.landings));
            (entry.ports, entry.landings) = ports.filter(is_left).unzip();
        }
        self.route_again(net);
    }

    /// Whether a pair can still start right in front of these pads.
    pub fn has_exact_gate(&self, net: u32, pads: [Vec2; 2]) -> bool {
        self.task.nets[net as usize].pins.iter().any(|&p| {
            let gates = &self.task.pins[p as usize].gates;
            self.entries[p as usize].landings.iter().map(|l| &gates[l.gate as usize]).any(|g| g.pads == pads && !g.is_open())
        })
    }

    /// Routes a net again that must keep away from a place, on some layers or with its vias there.
    pub fn route_elsewhere(&mut self, net: u32, at: Vec2, layers: Option<u32>) {
        /// How far, in steps.
        const FAR: i32 = 4;
        let step = self.maps.grid.step;
        for y in -FAR..=FAR {
            let end = |x: i32| at + Vec2::new(x as f64 * step, y as f64 * step);
            let drill = if layers.is_some() { 0.0 } else { 1.0 };
            self.avoid(&Piece { net, layers: layers.unwrap_or(u32::MAX), a: end(-FAR), b: end(FAR), half: 0.0, drill });
        }
        self.route_again(net);
    }

    /// Takes everything off that was routed for a net.
    pub fn clear(&mut self, net: u32) {
        while !self.routes[net as usize].wires.is_empty() {
            self.remove(net, 0);
        }
    }

    /// How long the tracks of a net are on the grid.
    pub fn length_of(&self, net: u32) -> f64 {
        let place = |n: u32| self.maps.place(self.layer(n), n as usize % self.maps.grid.sheet);
        self.routes[net as usize].wires.iter().flat_map(|w| w.nodes.windows(2)).map(|s| (place(s[1]) - place(s[0])).length()).sum()
    }

    /// Whether the way of a pair is much longer than it would have to be.
    pub fn has_detour(&self, net: u32) -> bool {
        /// So much longer, in nanometres and as a part.
        const MORE: (f64, f64) = (5.0 * MM, 1.4);
        self.routes[net as usize].wires.iter().any(|w| {
            let points: Vec<Vec2> = w.nodes.iter().map(|&n| self.maps.place(self.layer(n), n as usize % self.maps.grid.sheet)).collect();
            let long: f64 = points.windows(2).map(|p| (p[1] - p[0]).length()).sum();
            let d = points[points.len() - 1] - points[0];
            let (far, near) = (d.x.abs().max(d.y.abs()), d.x.abs().min(d.y.abs()));
            long > MORE.0 + MORE.1 * (far - near + near * std::f64::consts::SQRT_2)
        })
    }

    /// Finds another way for a pair, after nets that it shuts in got theirs.
    pub fn let_out(&mut self, pair: u32, shut_in: &[u32]) {
        self.clear(pair);
        self.costs.conflict = f32::INFINITY;
        for &n in shut_in {
            let route = &mut self.routes[n as usize];
            route.regions.clear();
            route.stranded = 0;
            let wires = route.wires.clone();
            self.route(&[(n, wires)]);
        }
        self.route(&[(pair, Vec::new())]);
    }

    fn route_again(&mut self, net: u32) {
        self.clear(net);
        self.costs.conflict = f32::INFINITY;
        self.route(&[(net, Vec::new())]);
    }

    /// Brings the prices of squares up to date. Before each search, but once for many.
    fn look_at_prices(&mut self) {
        self.prices.update(&mut self.maps, &self.costs);
    }

    /// On boards with such chips there is little room on any layer, so all vias are cheap while nets still look
    /// for it. Later on those that save nothing go again.
    fn ease_vias(&mut self) {
        if self.task.nets.iter().any(|n| n.goes_down.is_on(!self.task.shorts.is_empty())) {
            self.costs.via = self.costs.via.min((crate::balls::PRICE * MM / self.maps.grid.step) as f32);
        }
    }

    fn price_planes(&mut self) {
        self.costs.via = (self.task.via_price * MM / self.maps.grid.step) as f32;
        for (l, costs) in self.costs.layers.iter_mut().enumerate() {
            *costs = wished_way(self.task, l).unwrap_or([self.task.prices[l]; 3]);
        }
    }

    /// Goes on from the ways that another router found for almost the same board.
    pub fn run_from(&mut self, old: Router<'_>) {
        self.start_from(&old);
        drop(old);
        let tries = self.settle();
        self.settle_rest(tries);
        self.improve_ways();
    }

    /// Takes the ways that another router found, and looks for those that are missing. They may still
    /// cross. After that, it is known what is shut in by things that do not move.
    pub fn start_from(&mut self, old: &Router<'_>) {
        self.start_with(old, &old.ways());
    }

    /// The same with ways that were found later, on the grid of the other router.
    pub fn start_with(&mut self, old: &Router<'_>, ways: &Ways) {
        const ROUNDS: usize = 40;
        self.no_help.clone_from(&ways.no_help);
        let kept = self.kept_of(old, ways);
        self.price_planes();
        if self.maps.grid.is_same(&old.maps.grid) {
            self.maps.set_history(&old.learned);
            self.costs.conflict = LAST_CONFLICT;
        }
        self.route(&kept);
        self.say(|| format!("{} missing after the pairs, {} shut in, {:.0} mm", self.missing(), self.hopeless(), self.length()));
        // Where the exact lines of a pair are not quite where the plan had them, a few others have to move, and those may push on.
        self.negotiate(&self.nets(), ROUNDS);
    }

    /// Starts with ways that a router for the same task had found.
    pub fn take_back(&mut self, routes: Vec<NetRoute>) {
        self.wanted = self.nets().iter().map(|&n| self.connections(n)).sum();
        self.price_planes();
        self.costs.conflict = f32::INFINITY;
        self.restore(routes);
    }

    /// Makes room for everything, so that nothing crosses any more, as long as each try helps. Says which
    /// one would be next.
    pub fn settle(&mut self) -> usize {
        let nets = self.nets();
        self.costs.conflict = f32::INFINITY;
        self.settle_fights(&nets);
        self.give_way();
        self.fight_again(&nets);
        let next = self.make_room(&nets, &self.to_pairs(), 0, GivesUp::ForPairs);
        debug_assert!(nets.iter().all(|&n| self.fights(n).iter().all(|&f| f == 0)));
        next
    }

    /// Lets what is left without a way cross others again and all look for other places, where it is known by now which of them many nets
    /// want. On a large board that takes less time than to make room for one net after the other, and more nets take part in it.
    fn fight_again(&mut self, nets: &[u32]) {
        const TRIES: usize = 4;
        const ROUNDS: usize = 30;
        if self.wanted <= crate::laid::LARGE {
            return;
        }
        for _ in 0..TRIES {
            let before = self.missing();
            if before == 0 || self.is_stopped() {
                break;
            }
            let old = self.routes.clone();
            if self.learned.len() == self.maps.history.len() {
                let learned = self.learned.clone();
                self.maps.set_history(&learned);
            }
            // For less, those that are at peace would cross each other again.
            self.costs.conflict = self.last_price;
            let open: Vec<(u32, Vec<Wire>)> = nets.iter().filter(|&&n| self.is_open(n)).map(|&n| (n, self.routes[n as usize].wires.clone())).collect();
            self.route(&open);
            self.negotiate(nets, ROUNDS);
            self.settle_fights(nets);
            self.give_way();
            let now = self.missing();
            self.say(|| format!("fought again: {before} missing to {now}"));
            if now >= before {
                self.restore(old);
                break;
            }
        }
    }

    /// The same, but what has no way right away may take vias that do not go through the board.
    pub fn settle_less_deep(&mut self) {
        self.costs.conflict = f32::INFINITY;
        self.settle_fights(&self.nets());
        self.give_way();
        self.go_less_deep();
    }

    /// Goes on with the other tries.
    pub fn settle_rest(&mut self, next: usize) {
        self.make_room(&self.nets(), &self.to_pairs(), next, GivesUp::Never);
    }

    /// The nets that lead to pairs. They decide whether a pair can stay as it is.
    fn to_pairs(&self) -> Vec<u32> {
        self.nets().into_iter().filter(|&n| self.task.nets[n as usize].part_of.is_some()).collect()
    }

    /// Looks for better ways for all nets.
    pub fn improve_ways(&mut self) {
        let nets = self.nets();
        self.improve_all(&nets);
    }

    /// All ways as they are now, for a router of almost the same board.
    pub fn ways(&self) -> Ways {
        Ways { routes: self.routes.clone(), nodes: self.task.pins.iter().map(|p| p.node).collect(), no_help: self.no_help.clone() }
    }

    /// The wires of another router that can stay.
    fn kept_of(&mut self, old: &Router<'_>, ways: &Ways) -> Vec<(u32, Vec<Wire>)> {
        let nets = self.nets();
        self.wanted = nets.iter().map(|&n| self.connections(n)).sum();
        self.watch.set(0, self.wanted);
        let is_same = self.maps.grid.is_same(&old.maps.grid);
        let pin_of: HashMap<_, u32> = self.task.pins.iter().enumerate().filter_map(|(i, p)| Some((p.node?, i as u32))).collect();
        let mut kept: Vec<(u32, Vec<Wire>)> = nets.iter().map(|&n| (n, Vec::new())).collect();
        for (net, kept) in kept.iter_mut().filter(|_| is_same) {
            // Pairs that are only joined now had no net of their own there.
            let Some(route) = ways.routes.get(*net as usize) else { continue };
            for w in &route.wires {
                let mut w = Wire { spans: OnceLock::new(), ..w.clone() };
                let mut is_known = true;
                for p in w.pins.iter_mut().flatten() {
                    let new = ways.nodes[p.0 as usize].and_then(|n| pin_of.get(&n));
                    // Pads of a pair may have come to another part of their net.
                    is_known &= new.is_some_and(|&n| self.task.pins[n as usize].net == *net);
                    p.0 = new.copied().unwrap_or(p.0);
                }
                if is_known && self.is_free(*net, &w) {
                    kept.push(w);
                }
            }
        }
        kept
    }

    /// Whether nothing that does not move is in the way of a wire.
    fn is_free(&self, net: u32, w: &Wire) -> bool {
        let (wide, neck) = self.maps.of_net[net as usize];
        let sheet = self.maps.grid.sheet;
        let vias = &self.maps.via_of[self.task.nets[net as usize].class];
        let is_open = |cell: u32| cell & BLOCKED == FREE || cell & BLOCKED == net;
        w.nodes.windows(2).zip(&w.thin).all(|(s, &thin)| {
            if s[0] as usize / sheet != s[1] as usize / sheet {
                return is_open(self.maps.of_via(vias[thin as usize] as usize)[s[0] as usize % sheet]);
            }
            let map = if thin > 0 { neck } else { wide } as usize;
            s.iter().all(|&n| is_open(self.maps.cell(map, n as usize)))
        })
    }

    /// What steps cost for a net that some layers are better for than others.
    pub(crate) fn own_costs(&self, net: u32) -> Option<Costs> {
        let dear = &self.task.nets[net as usize].dear;
        /// A step where a fast signal has no plane beside it.
        const ALONE: f32 = 2.0;
        let alone = self.task.nets[net as usize].alone;
        let times = |l: usize| dear.get(l).copied().unwrap_or(if alone >> l & 1 == 1 { ALONE } else { 1.0 });
        let layers = self.costs.layers.iter().enumerate().map(|(l, costs)| costs.map(|c| c * times(l))).collect();
        let goes_down = self.task.nets[net as usize].goes_down.is_on(!self.task.shorts.is_empty());
        let via = if goes_down { self.costs.via.min((crate::balls::PRICE * MM / self.maps.grid.step) as f32) } else { self.costs.via };
        (!dear.is_empty() || alone != 0 || goes_down).then(|| Costs { via, layers, ..self.costs })
    }

    /// Finds what the wires cost with the current costs.
    fn price_again(&mut self) {
        /// A via that no other wire may take any more goes for nearly any way without it. A sum that is infinite could not tell
        /// whether the rest got better.
        const NOT_WANTED: f32 = 100.0;
        for net in self.nets() {
            let own_costs = self.own_costs(net);
            let costs = own_costs.as_ref().unwrap_or(&self.costs);
            let mut wires = std::mem::take(&mut self.routes[net as usize].wires);
            for w in &mut wires {
                let steps = w.nodes.windows(2).zip(&w.thin).map(|(s, &thin)| {
                    let (layer, l) = (self.layer(s[0]), self.layer(s[1]));
                    let ((ax, ay), (bx, by)) = (self.place(s[0]), self.place(s[1]));
                    if layer != l {
                        let in_pad = if thin < 2 && self.maps.is_in_pad(s[0] as usize % self.maps.grid.sheet) { crate::search::VIA_IN_PAD } else { 1.0 };
                        return in_pad * costs.via * costs.of_kind(thin as usize).min(NOT_WANTED) * (1.0 + self.maps.history[self.maps.history_at(self.maps.grid.layers, ax, ay)]);
                    }
                    let long = (ax as f32 - bx as f32).hypot(ay as f32 - by as f32);
                    long * costs.layers[layer][0] * if thin > 0 { self.maps.narrow[net as usize] } else { 1.0 } * (1.0 + self.maps.history[self.maps.history_at(layer, bx, by)])
                });
                w.cost = steps.sum();
            }
            self.routes[net as usize].wires = wires;
        }
    }

    /// Connections that no order of the nets can make.
    pub fn hopeless(&self) -> u32 {
        self.routes.iter().map(|r| r.hopeless()).sum()
    }

    /// Connections that are missing but may still be possible.
    pub fn missing(&self) -> u32 {
        self.routes.iter().map(|r| r.missing - r.hopeless()).sum()
    }

    /// The same for one net.
    pub fn missing_of(&self, net: u32) -> u32 {
        let route = &self.routes[net as usize];
        route.missing - route.hopeless()
    }

    fn is_open(&self, net: u32) -> bool {
        let route = &self.routes[net as usize];
        route.missing > route.hopeless()
    }

    /// Where nets have no way, supplies that need not be wide get thin. What room is left at the end makes them
    /// wide again.
    fn give_way(&mut self) {
        if self.missing() > 0 {
            self.make_thin(&self.wide_ones());
        }
    }

    /// Supplies that are wide only because it is better.
    fn wide_ones(&self) -> Vec<u32> {
        (0..self.task.nets.len() as u32).filter(|&n| self.maps.narrow[n as usize] == NOT_NICE).collect()
    }

    fn make_thin(&mut self, nets: &[u32]) {
        let sheet = self.maps.grid.sheet as u32;
        for &net in nets {
            self.maps.narrow[net as usize] = THIN;
            let mut route = std::mem::take(&mut self.routes[net as usize]);
            for w in &mut route.wires {
                for (s, thin) in w.nodes.windows(2).zip(&mut w.thin) {
                    if s[0] / sheet == s[1] / sheet {
                        *thin = 1;
                    }
                }
                w.spans = OnceLock::new();
            }
            self.maps.count(&route.spans, false);
            route.spans = self.cover(net, &route.wires);
            self.maps.count(&route.spans, true);
            self.routes[net as usize] = route;
        }
    }

    /// Makes room for nets that have no way.
    pub fn rescue(&mut self, nets: &[u32]) {
        if self.is_stopped() {
            return;
        }
        self.fight_again(nets);
        self.make_room(nets, &[], 0, GivesUp::Never);
    }

    /// The same, where `links` count more than others.
    ///
    /// One net after the other takes the way it wants, and those that lay there look for another one.
    /// Places that nets fought for get dearer, so in the end each goes where it is needed the least.
    /// Unlike in [`Router::negotiate`], nothing ever crosses, so it does not go around in circles
    /// where only a few nets are left that all want the same place.
    ///
    /// Begins with a try and says which one comes next.
    pub fn make_room(&mut self, nets: &[u32], links: &[u32], first: usize, until: GivesUp) -> usize {
        /// What it costs to push another net aside, for each try.
        const PRICES: [f32; 4] = [20.0, 60.0, 10.0, 120.0];
        /// So many ways in vain are enough, or this many for all that is missing.
        const IN_VAIN: (usize, usize) = (300, 1000);
        /// The same if it is to stop soon.
        const SOON: usize = 60;
        /// Where so few nets push each other out of the same place for so many ways, there is only room for some of
        /// them, whatever the others do.
        const CORE: (usize, usize) = (6, 30);
        /// If more are missing, others that had to go wait for so long that it never gets better on the way.
        const MANY: usize = 12;
        let lacking = |r: &Self| r.missing() + 3 * links.iter().map(|&n| r.missing_of(n)).sum::<u32>();
        let is_repeated = self.effort.is_repeated.load(Relaxed);
        self.is_stuck = false;
        self.round = 1;
        self.effort.usual.fetch_max(self.looked - self.in_rescues, Relaxed);
        let is_large = self.wanted > crate::laid::LARGE;
        let gives_up = until != GivesUp::Never;
        if lacking(self) as usize > if is_large { 0 } else { MANY } {
            self.make_room_singly(nets, &lacking);
            // The rest takes minutes there, and to move a pair helps more.
            if is_large && until == GivesUp::ForPairs && links.iter().any(|&n| self.missing_of(n) > 0) {
                return first;
            }
        }
        let (mut next, mut is_far_too_full) = (first, false);
        for (i, price) in PRICES.into_iter().enumerate().skip(first) {
            let before = lacking(self);
            // A short try is always worth it.
            if before == 0 || (i > 0 && self.has_tried_enough()) || self.is_stopped() || is_far_too_full {
                break;
            }
            let old = self.routes.clone();
            let mut best = (before, None);
            self.margin = 40 * (i + 1);
            let mut queue: VecDeque<u32> = nets.iter().copied().filter(|&n| self.is_open(n)).collect();
            let mut in_vain = 0;
            let mut last: VecDeque<u32> = VecDeque::new();
            while !queue.is_empty() {
                let some = self.next_of(&mut queue);
                let enough = if self.effort.is_short { SOON } else if self.has_tried_enough() || (i > 0 && is_repeated) || is_large && gives_up { IN_VAIN.0 } else { IN_VAIN.0.max(IN_VAIN.1 / best.0.max(1) as usize) };
                if in_vain > enough || self.is_stopped() {
                    break;
                }
                in_vain += some.len();
                last.extend(&some);
                if last.len() > CORE.1 {
                    last.drain(..last.len() - CORE.1);
                    if gives_up && last.iter().collect::<HashSet<_>>().len() <= CORE.0 {
                        // This shows where it is really too tight, unlike what was open at first.
                        if lacking(self) <= best.0 {
                            best.1 = Some(self.routes.clone());
                        }
                        break;
                    }
                }
                let looked = self.looked;
                self.costs.conflict = price;
                self.route(&some.iter().map(|&n| (n, self.routes[n as usize].wires.clone())).collect::<Vec<_>>());
                // They come last themselves: one only has to go again where it crosses another of them, or the lines between a
                // pair and its pads, which cannot move.
                for other in self.fighting(nets, &some) {
                    if self.clear_fights(other) && !queue.contains(&other) {
                        queue.push_back(other);
                    }
                }
                if queue.is_empty() {
                    self.costs.conflict = f32::INFINITY;
                    self.mend(nets);
                    queue.extend(nets.iter().filter(|&&n| self.is_open(n)));
                }
                let work = self.looked - looked;
                self.in_rescues += work;
                self.in_vain += work;
                self.effort.in_rescues.fetch_add(work, Relaxed);
                let now = lacking(self);
                if now < best.0 {
                    best = (now, Some(self.routes.clone()));
                    (in_vain, self.in_vain) = (0, 0);
                    last.clear();
                }
            }
            self.say(|| format!("made room: {before} missing to {}", best.0));
            let is_better = best.0 < before;
            // What one price does not get at all there, the next one does not either.
            is_far_too_full = !is_better && before as usize > MANY;
            self.restore(best.1.unwrap_or(old));
            self.maps.set_history(&self.bias);
            // Pairs can also start elsewhere, get thinner lines or run apart, so this need not go on for long.
            next = i + 1;
            if links.iter().any(|&n| self.missing_of(n) > 0) || gives_up && !is_better {
                break;
            }
        }
        self.costs.conflict = f32::INFINITY;
        next
    }

    /// Makes room for one net after the other, and takes back what did not help.
    fn make_room_singly(&mut self, nets: &[u32], lacking: &impl Fn(&Self) -> u32) {
        const PRICES: [f32; 2] = [20.0, 60.0];
        /// So many nets may look for another way, and so many may wait for one.
        const STEPS: usize = 25;
        const WAITING: usize = 6;
        let (old, all) = (self.routes.clone(), lacking(self));
        self.margin = 40;
        for price in PRICES {
            let open: Vec<u32> = nets.iter().copied().filter(|&n| self.is_open(n)).collect();
            for net in open {
                let before = lacking(self);
                let mut changed: HashMap<u32, NetRoute> = HashMap::new();
                let mut queue = VecDeque::from([net]);
                let mut steps = 0;
                while steps < STEPS && !queue.is_empty() && !self.is_stopped() {
                    let some = self.next_of(&mut queue);
                    steps += some.len();
                    for &n in &some {
                        changed.entry(n).or_insert_with(|| self.routes[n as usize].clone());
                    }
                    self.costs.conflict = price;
                    self.route(&some.iter().map(|&n| (n, self.routes[n as usize].wires.clone())).collect::<Vec<_>>());
                    for other in self.fighting(nets, &some) {
                        if self.fights(other).iter().any(|&b| b > 0) {
                            changed.entry(other).or_insert_with(|| self.routes[other as usize].clone());
                            self.clear_fights(other);
                            if !queue.contains(&other) {
                                queue.push_back(other);
                            }
                        }
                    }
                    if queue.is_empty() || queue.len() > WAITING {
                        break;
                    }
                }
                if lacking(self) >= before {
                    for (net, route) in changed {
                        let new = std::mem::replace(&mut self.routes[net as usize], route);
                        self.maps.count(&new.spans, false);
                        self.maps.count(&self.routes[net as usize].spans, true);
                    }
                }
            }
            self.costs.conflict = f32::INFINITY;
            self.mend(nets);
            self.say(|| format!("made room one by one: {all} missing to {}", lacking(self)));
        }
        if lacking(self) >= all {
            self.restore(old);
        }
        self.maps.set_history(&self.bias);
    }

    /// The nets that look for a way next. On large boards some go at the same time, as each search takes long there. How many must
    /// not depend on the number of cores.
    fn next_of(&self, queue: &mut VecDeque<u32>) -> Vec<u32> {
        const TOGETHER: usize = 4;
        let most = if self.wanted > crate::laid::LARGE { TOGETHER } else { 1 };
        queue.drain(..most.min(queue.len())).collect()
    }

    /// The nets that are in the way of others, those in `last` at the end.
    fn fighting(&self, nets: &[u32], last: &[u32]) -> Vec<u32> {
        let mut found: Vec<u32> = nets.par_iter().copied().filter(|&n| self.fights(n).iter().any(|&f| f > 0)).collect();
        // `false` comes first, and the order stays otherwise.
        found.sort_by_key(|n| last.iter().position(|l| l == n).map_or(0, |i| i + 1));
        found
    }

    /// Tries what is still open once more, now also with vias that do not go through the board.
    pub fn go_less_deep(&mut self) {
        let all = |r: &Self| r.missing() + r.hopeless();
        let before = all(self);
        if self.task.shorts.is_empty() || !self.goes_less_deep || self.is_full() || self.effort.is_short || before == 0 || self.is_stopped() {
            return;
        }
        let nets = self.nets();
        let old = self.routes.clone();
        let open: Vec<u32> = nets.iter().copied().filter(|&n| old[n as usize].missing > 0).collect();
        let shut_in = (self.missing() == 0).then(|| open.iter().map(|&n| (n, old[n as usize].missing)).collect::<Vec<_>>());
        if shut_in.as_ref().is_some_and(|s| self.no_help.contains(s)) {
            return;
        }
        self.costs.short = SHORT_VIA;
        self.costs.conflict = f32::INFINITY;
        // What nothing could join before may be joined now.
        for &n in &open {
            self.routes[n as usize].regions.clear();
        }
        match self.task.plan.shorts.most {
            None => {
                self.mend(&open);
                self.say(|| format!("with vias that go less deep: {before} missing to {}", all(self)));
                self.in_vain = 0;
                // Searches are slow with them, and what a first try does not find the others hardly do.
                self.make_room(&nets, &self.to_pairs(), 0, GivesUp::InVain);
            }
            Some(most) => {
                for &n in &open {
                    let last = self.routes[n as usize].clone();
                    self.mend(&[n]);
                    if self.short_vias() > most || self.routes[n as usize].missing >= last.missing {
                        self.put_back(n, last);
                    }
                }
            }
        }
        self.costs.short = f32::INFINITY;
        let left = all(self);
        self.say(|| format!("{left} are missing with {} vias that go less deep", self.short_vias()));
        if left >= before {
            self.restore(old);
            self.no_help.extend(shut_in);
        }
    }

    /// Whether the board has too little room for vias that all go through it, so that any net may take others.
    pub fn is_full(&self) -> bool {
        self.costs.short < f32::INFINITY
    }

    /// Lets all nets take vias that do not go through the board if so many wires have no room that a few of them would
    /// not help. Also if they are fewer but hardly get less (`is_slow`). Says whether it did.
    fn fills_up(&mut self, bad: usize, is_slow: bool) -> bool {
        /// So many of all wires. Boards that came to an end without such vias had at most 15 percent after 8 rounds, and
        /// one that did not had 30.
        const MANY: f64 = 0.25;
        /// The board gets dearer, so a few wires on a small one are left for [`Router::go_less_deep`].
        const LEAST: usize = 50;
        let bad = bad + self.hopeless() as usize;
        let may = !self.task.shorts.is_empty() && self.task.plan.shorts.most.is_none() && !self.is_full();
        if !may || bad < LEAST || !is_slow && (bad as f64) < MANY * f64::from(self.wanted) {
            return false;
        }
        self.say(|| format!("{bad} wires have no room, so vias need not go through the whole board any more"));
        self.costs.short = SHORT_VIA_IF_FULL;
        self.ease_vias();
        self.price_again();
        // What nothing could join before may be joined now.
        self.routes.iter_mut().filter(|r| r.missing > 0).for_each(|r| r.regions.clear());
        true
    }

    /// How many vias of a wire do not go through the whole board.
    fn short_vias_of(&self, net: u32, w: &Wire) -> usize {
        if self.task.shorts.is_empty() {
            return 0;
        }
        let holes = |r: &Run| if let Run::Via { kind: k @ 2.., .. } = r { self.task.shorts[*k as usize - 2].holes().len() } else { 0 };
        self.runs(net, w).iter().map(holes).sum()
    }

    fn short_vias(&self) -> usize {
        self.nets().into_iter().map(|n| self.routes[n as usize].wires.iter().map(|w| self.short_vias_of(n, w)).sum::<usize>()).sum()
    }

    /// For nets of the board, how many connections have such vias.
    pub fn by_short_vias(&self) -> BTreeMap<u32, u32> {
        let mut out = BTreeMap::new();
        for n in self.nets() {
            let count = self.routes[n as usize].wires.iter().filter(|w| self.short_vias_of(n, w) > 0).count();
            if count > 0 {
                *out.entry(self.task.on_board(n)).or_default() += count as u32;
            }
        }
        out
    }

    /// Whether more rescues are not worth the time. Counts points that were looked at, since the
    /// result must not depend on how fast the computer is.
    fn has_tried_enough(&self) -> bool {
        /// So many times more than it usually takes, since the last one that helped.
        const IN_VAIN: u64 = 10;
        self.in_vain > IN_VAIN * self.effort.usual.load(Relaxed) || self.effort.is_over()
    }

    /// Takes away wires of a net until none is in conflict. Says whether there were any.
    fn clear_fights(&mut self, net: u32) -> bool {
        let mut had_some = false;
        loop {
            let bad = self.fights(net);
            let Some((wire, _)) = bad.iter().enumerate().filter(|b| *b.1 > 0).max_by_key(|b| *b.1) else { return had_some };
            self.remove(net, wire);
            had_some = true;
        }
    }

    pub fn restore(&mut self, old: Vec<NetRoute>) {
        let new = std::mem::replace(&mut self.routes, old);
        for r in &new {
            self.maps.count(&r.spans, false);
        }
        for r in &self.routes {
            self.maps.count(&r.spans, true);
        }
    }

    /// Whether there is no time for more. Some is kept back for [finishing](Router::finishes).
    pub fn is_stopped(&self) -> bool {
        if self.finishes { self.watch.is_stopped() } else { self.is_late() }
    }

    /// Whether only what has to be done should still be done.
    pub fn is_late(&self) -> bool {
        self.watch.is_late()
    }

    /// Counts the copper of all nets where their ways on the grid are, not where it was moved.
    pub fn back_to_grid(&mut self) {
        for net in self.nets() {
            let spans = self.cover(net, &self.routes[net as usize].wires);
            self.routes[net as usize].moved.clear();
            let old = std::mem::replace(&mut self.routes[net as usize].spans, spans);
            self.maps.count(&old, false);
            self.maps.count(&self.routes[net as usize].spans, true);
        }
    }

    /// Makes a place more expensive for good, as something did not fit there, and closes it if that
    /// happens again and again.
    pub fn avoid(&mut self, p: &Piece) {
        const TOO_OFTEN: u32 = 3;
        let middle = (p.a + p.b).scaled(0.5 / self.maps.grid.step).round();
        let often = self.did_not_fit.entry((p.net, p.layers, middle)).or_default();
        *often += 1;
        let is_closed = *often >= TOO_OFTEN;
        let grid = &self.maps.grid;
        let [x0, y0, x1, y1] = grid.around(&ecad_geom::Rect::of([p.a.round(), p.b.round()]), grid.step);
        let (mut closed, mut places) = (Vec::new(), Vec::new());
        let layers: Vec<usize> = if p.drill > 0.0 { vec![grid.layers] } else { (0..grid.layers).filter(|l| p.layers >> l & 1 == 1).collect() };
        for (x, y) in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))) {
            if (closest(grid.point(y * grid.columns + x), p.a, p.b) - grid.point(y * grid.columns + x)).length() > grid.step {
                continue;
            }
            places.extend(layers.iter().map(|&layer| self.maps.history_at(layer, x, y)));
            if is_closed && p.net != 0 {
                let span = |map: usize| Span { map: map as u16, row: y as u16, from: x as u16, to: x as u16 + 1 };
                if p.drill > 0.0 {
                    let maps = self.maps.via_of[self.task.nets[p.net as usize].class].iter().map(|&v| v as usize);
                    closed.extend(maps.filter(|&v| self.maps.vias[v].layers & p.layers != 0).map(|v| span(self.maps.number_of_via(v))));
                } else {
                    let (wide, neck) = self.maps.of_net[p.net as usize];
                    closed.extend(layers.iter().flat_map(|l| [wide, neck].map(|m| span(self.maps.number_of(m as usize, *l)))));
                }
            }
        }
        for i in places {
            self.bias[i] += 5.0;
            self.maps.learn(i, 5.0);
        }
        self.maps.block(&closed);
    }

    /// Routes nets again and again, until none are in the way of others.
    fn negotiate(&mut self, nets: &[u32], rounds: usize) {
        /// Above this, a search looks at half the board before it crosses another net. What was learned
        /// about places goes on making them dearer. Once few wires are left in conflict, they have to give in.
        const DEAREST: f32 = 20.0;
        /// Dearer than this is never of use: a search would look at all of a large board before it crosses a net.
        const MOST: f32 = 300.0;
        const FEW: f64 = 0.3;
        /// If nets still fight after so many rounds, there is little room, and supplies need no more be wide.
        const WAITS: usize = 8;
        /// A large board where so many rounds later still more than this share of them fights would do so to the end, which takes long.
        const SLOW: (usize, f64) = (4, 0.7);
        /// With more connections than this, a round takes a minute. So it is decided after so many of them already, if this share
        /// of all wires has no room.
        const HUGE: (u32, usize, f64) = (4_000, 4, 0.15);
        /// If this share of all wires has no way at all with vias through the board, other nets need not try for long.
        const NEVER: f64 = 0.1;
        const ANEW: f32 = 3.0;
        // So many rounds without getting better are enough. Pairs are few and matter most.
        let patience = if self.is_planning { 14 } else { 6 };
        let mut best = (usize::MAX, 0);
        let (mut most, mut waited) = (0, 0);
        for round in 1..=rounds {
            self.round = round;
            if round > WAITS {
                self.make_thin(&self.wide_ones());
            }
            let mut again = Vec::new();
            let mut fights = 0;
            for &net in nets {
                let bad = self.fights(net);
                fights += bad.iter().filter(|&&b| b > 0).count();
                let has_planes = self.has_planes(net);
                if bad.iter().any(|&b| b > 0) || self.is_open(net) || has_planes {
                    let route = &self.routes[net as usize];
                    let kept = route.wires.iter().zip(&bad).filter(|(_, b)| **b == 0).map(|(w, _)| w.clone());
                    again.push((net, kept.collect()));
                }
            }
            self.say(|| format!("round {round}: {} nets, {fights} wires in conflict, {} missing, {:.0} mm, {:.0} s of searches", again.len(), self.missing(), self.length(), self.searching));
            self.watch.set(self.wanted.saturating_sub(self.missing() + fights as u32), self.wanted);
            if self.is_stopped() {
                break;
            }
            let bad = fights + self.missing() as usize;
            if bad < best.0 {
                best = (bad, round);
            } else if fights > 0 && round > best.1 + patience {
                break;
            }
            self.is_stuck = round > best.1 + 2;
            if round == WAITS {
                waited = bad;
            }
            let is_slow = round == WAITS + SLOW.0 && self.wanted > crate::laid::LARGE && bad as f64 > SLOW.1 * waited as f64;
            let is_early = round == HUGE.1 && self.wanted > HUGE.0 && bad as f64 > HUGE.2 * f64::from(self.wanted)
                || round == 1 && f64::from(self.hopeless()) > NEVER * f64::from(self.wanted);
            if (round == WAITS || fights == 0 || is_slow || is_early) && self.fills_up(bad, is_slow || is_early) {
                if is_early {
                    // There is a lot of new room to look at before they have to give in.
                    self.costs.conflict = self.costs.conflict.min(ANEW);
                }
                again.extend(nets.iter().filter(|&&n| self.is_open(n)).map(|&n| (n, self.routes[n as usize].wires.clone())));
                again.sort_by_key(|a| a.0);
                again.dedup_by_key(|a| a.0);
                self.route_all(&again, true);
                continue;
            }
            if fights == 0 {
                // What the planes need may have changed since they were connected.
                let before = (self.wire_count(), self.missing());
                self.route(&again);
                if (self.wire_count(), self.missing()) == before {
                    break;
                }
                continue;
            }
            most = most.max(fights);
            if self.costs.conflict < DEAREST || (fights as f64) < FEW * most as f64 {
                self.costs.conflict = (self.costs.conflict * 1.35).min(MOST);
            }
            self.margin += 5;
            self.route_all(&again, true);
        }
        self.last_price = self.costs.conflict;
        if self.log {
            let fighting: Vec<u32> = nets.iter().copied().filter(|&n| self.fights(n).iter().any(|&b| b > 0)).collect();
            fighting.iter().take(60).for_each(|&n| self.say(|| format!("  {}", self.where_it_fights(n))));
            let open: Vec<Open> = nets.iter().flat_map(|&n| self.open(n)).take(60).collect();
            open.iter().for_each(|o| self.say(|| format!("  open: {o:?}")));
        }
    }

    pub fn is_routed(&self, net: u32) -> bool {
        net != 0 && self.task.nets[net as usize].pins.len() > 1
    }

    /// Half the way around a net's pins.
    fn span_of(&self, net: u32) -> i64 {
        let pins = self.task.nets[net as usize].pins.iter().map(|&p| self.task.pins[p as usize].center.round());
        let size = ecad_geom::Rect::of(pins).size();
        size.0 + size.1
    }

    fn wire_count(&self) -> usize {
        self.routes.iter().map(|r| r.wires.len()).sum()
    }

    /// Millimetres of track.
    pub fn length(&self) -> f64 {
        let grid = &self.maps.grid;
        let steps = self.routes.iter().flat_map(|r| &r.wires).flat_map(|w| w.nodes.windows(2));
        let long = steps.map(|w| {
            let ((ax, ay), (bx, by)) = (self.place(w[0]), self.place(w[1]));
            (ax as f64 - bx as f64).hypot(ay as f64 - by as f64)
        });
        long.sum::<f64>() * grid.step / MM
    }

    fn cost(&self) -> f64 {
        self.routes.iter().flat_map(|r| &r.wires).map(|w| w.cost as f64).sum()
    }

    /// At how many points wires cross others, for a net that is not where the maps have it.
    fn crossed(&self, net: u32, wires: &[Wire], others: impl Fn(u32, usize) -> u32, own: &Own) -> u32 {
        let sheet = self.maps.grid.sheet;
        let (wide, neck) = self.maps.of_net[net as usize];
        let vias = |kind: u8| self.maps.of_via(self.maps.via_of[self.task.nets[net as usize].class][kind as usize] as usize);
        let steps = wires.iter().flat_map(|w| w.nodes.windows(2).zip(&w.thin));
        let bad = steps.filter(|(s, thin)| {
            if s[0] as usize / sheet != s[1] as usize / sheet {
                let i = s[0] as usize % sheet;
                return others(vias(**thin)[i], own.of_vias(**thin as usize) + i) > 0;
            }
            let map = if **thin > 0 { neck } else { wide } as usize;
            let layer = s[0] as usize / sheet;
            let (cells, bits) = (self.maps.on(map, layer), own.of_tracks(self.maps.number_of(map, layer)));
            [s[0], s[1]].iter().map(|&n| n as usize % sheet).any(|i| others(cells[i], bits + i) > 0)
        });
        bad.count() as u32 + wires.iter().map(|w| self.gate_fights(net, w)).sum::<u32>()
    }

    /// The gates of a pair where a wire starts and ends.
    fn gate_ids(&self, w: &Wire) -> impl Iterator<Item = GateId> {
        w.pins.into_iter().flatten().filter(|(p, _)| !self.task.pins[*p as usize].gates.is_empty()).map(|(p, end)| (p, end.gate))
    }

    /// How many nets use something where a gate needs the room.
    fn users(&self, gate: GateId) -> u32 {
        let Some(rivals) = self.rivals.get(&gate) else { return 0 };
        rivals.iter().filter(|(net, id)| self.routes[*net as usize].wires.iter().any(|w| self.gate_ids(w).any(|i| i == *id))).count() as u32
    }

    fn gate_fights(&self, net: u32, w: &Wire) -> u32 {
        self.gate_ids(w).map(|id| self.users(id)).sum::<u32>() + self.on_leads(net, w.leads.iter().flat_map(|l| l.lines.iter())).filter(|u| u.0 > 0).count() as u32
    }

    /// For the end of a step of a line on its way to a gate of a net, how many others are in the way, and
    /// where its history is.
    fn on_lead(&self, net: u32, line: u32, node: u32, is_via: bool) -> (u32, usize) {
        let maps = &self.maps;
        let own = &self.routes[net as usize].spans;
        let ((x, y), layer) = (self.place(node), self.layer(node));
        let (cell, map, layer) = if is_via {
            let via = maps.via_of[self.task.nets[line as usize].class][1] as usize;
            (maps.of_via(via)[node as usize % maps.grid.sheet], maps.number_of_via(via), maps.grid.layers)
        } else {
            let track = maps.of_net[line as usize].1 as usize;
            (maps.cell(track, node as usize), maps.number_of(track, layer), layer)
        };
        let all = cell >> USE_BITS;
        let is_own = || {
            let i = own.partition_point(|o| (o.map as usize, o.row as usize, o.from as usize) <= (map, y, x));
            i.checked_sub(1).map(|i| &own[i]).is_some_and(|o| (o.map as usize, o.row as usize) == (map, y) && x < o.to as usize)
        };
        (if all > 0 && is_own() { all - 1 } else { all }, maps.history_at(layer, x, y))
    }

    /// The same for all steps.
    fn on_leads<'b>(&'b self, net: u32, leads: impl Iterator<Item = &'b Lead> + 'b) -> impl Iterator<Item = (u32, usize)> + 'b {
        leads.flat_map(move |l| l.nodes.windows(2).map(move |s| self.on_lead(net, l.net, s[1], self.layer(s[0]) != self.layer(s[1]))))
    }

    /// What others and their history make a step dearer, in steps. Infinite if they cannot give way.
    fn price_on(&self, (others, place): (u32, usize)) -> f32 {
        self.maps.history[place] + if others > 0 { self.costs.conflict * others as f32 } else { 0.0 }
    }

    /// For each gate of a pin, how its lines get there and what that costs more now. The best ones may take
    /// other ways than usual if something is in the way.
    fn ways_to_gates(&self, net: u32, pin: u32) -> Vec<(Option<Both>, f32)> {
        /// So many points are looked at for each.
        const FEW: usize = 3_000;
        /// So many are worth looking for other ways.
        const MOST: usize = 3;
        let gates = &self.task.pins[pin as usize].gates;
        let mut out: Vec<(Option<Both>, f32)> = (0..gates.len()).map(|i| {
            let leads = self.leads.get(&(pin, i as u32));
            let price = leads.map_or(0.0, |l| self.on_leads(net, l.lines.iter()).map(|at| self.price_on(at)).sum());
            (leads.cloned(), price)
        }).collect();
        let is_taken = |b: &Both| self.on_leads(net, b.lines.iter()).any(|at| at.0 > 0);
        let mut dear: Vec<usize> = (0..gates.len()).filter(|&i| out[i].0.as_ref().is_some_and(is_taken)).collect();
        dear.sort_by(|&a, &b| gates[a].cost().total_cmp(&gates[b].cost()));
        for i in dear.into_iter().take(MOST) {
            let price = |line: u32, node: u32, is_via: bool| self.price_on(self.on_lead(net, line, node, is_via));
            let Some(new) = leads::both(self.task, &self.maps, &gates[i], pin, &price, FEW, None) else { continue };
            // What is longer than usual counts as well.
            let more = out[i].0.as_ref().map_or(0.0, |old| new.long - old.long).max(0.0) / self.maps.grid.step;
            let price = self.on_leads(net, new.lines.iter()).map(|at| self.price_on(at)).sum::<f32>() + more as f32;
            if price < out[i].1 {
                out[i] = (Some(new), price);
            }
        }
        out
    }

    /// Where the lines to the gates of a wire are.
    fn cover_leads(&self, w: &Wire, spans: &mut Vec<Span>) {
        for lead in w.leads.iter().flat_map(|l| l.lines.iter()) {
            let class = self.task.nets[lead.net as usize].class;
            for p in self.pieces_of(lead) {
                if p.drill > 0.0 {
                    self.maps.cover_via(self.task, self.maps.via_of[class][1] as usize, class, p.a, spans);
                } else {
                    self.maps.cover_line(self.task, class, p.half, p.layers.trailing_zeros() as usize, p.a, p.b, spans);
                }
            }
        }
    }

    fn pieces_of(&self, lead: &Lead) -> Vec<Piece> {
        let net = lead.net;
        let of = |s: &[u32]| {
            let (class, sheet) = (self.task.nets[net as usize].class, self.maps.grid.sheet);
            let (track, via) = (self.maps.of_net[net as usize].1 as usize, self.maps.via_of[class][1] as usize);
            let (from, to) = (self.layer(s[0]), self.layer(s[1]));
            if from != to {
                let (at, size) = (self.maps.via_place(via, s[0] as usize % sheet), self.maps.vias[via].size);
                return Piece { net, layers: (1 << self.maps.grid.layers) - 1, a: at, b: at, half: size.width / 2.0, drill: size.drill };
            }
            let place = |n: u32| self.maps.place(from, n as usize % sheet);
            Piece { net, layers: 1 << from, a: place(s[0]), b: place(s[1]), half: self.maps.tracks[track].half[from], drill: 0.0 }
        };
        lead.nodes.windows(2).map(of).collect()
    }

    /// The ways of the lines to the gates that wires of pairs start and end at.
    pub fn leads_of(&self, wires: &[Wire]) -> Vec<Piece> {
        wires.iter().flat_map(|w| &w.leads).flat_map(|l| l.lines.iter()).flat_map(|l| self.pieces_of(l)).collect()
    }

    /// For each wire of a net, at how many of its points others are in the way.
    fn fights(&self, net: u32) -> Vec<u32> {
        let sheet = self.maps.grid.sheet;
        let (wide, neck) = self.maps.of_net[net as usize];
        let vias = |kind: u8| self.maps.of_via(self.maps.via_of[self.task.nets[net as usize].class][kind as usize] as usize);
        let of = |w: &Wire| {
            let steps = w.nodes.windows(2).zip(&w.thin);
            let bad = steps.filter(|(s, thin)| {
                if s[0] as usize / sheet != s[1] as usize / sheet {
                    return vias(**thin)[s[0] as usize % sheet] >> USE_BITS > 1;
                }
                let map = if **thin > 0 { neck } else { wide } as usize;
                s.iter().any(|&n| self.maps.cell(map, n as usize) >> USE_BITS > 1)
            });
            bad.count() as u32 + self.gate_fights(net, w)
        };
        self.routes[net as usize].wires.iter().map(of).collect()
    }

    /// For the log: where a net fights, the first place on each layer, and how many places there are.
    fn where_it_fights(&self, net: u32) -> String {
        let sheet = self.maps.grid.sheet;
        let (wide, neck) = self.maps.of_net[net as usize];
        let mut out = format!("net {net}");
        for w in &self.routes[net as usize].wires {
            let mut last = None;
            for (s, &thin) in w.nodes.windows(2).zip(&w.thin) {
                let [a, b] = [s[0], s[1]].map(|n| self.layer(n));
                let is_via = a != b;
                let bad = if is_via {
                    self.maps.of_via(self.maps.via_of[self.task.nets[net as usize].class][thin as usize] as usize)[s[0] as usize % sheet] >> USE_BITS > 1
                } else {
                    s.iter().any(|&n| self.maps.cell(if thin > 0 { neck } else { wide } as usize, n as usize) >> USE_BITS > 1)
                };
                if bad && last != Some((is_via, a)) {
                    let p = self.maps.grid.point(s[0] as usize % sheet);
                    out += &format!(" {}{} ({:.2}, {:.2})", if is_via { format!("via {}-", a + 1) } else { "layer ".to_string() }, b + 1, p.x / MM, p.y / MM);
                }
                last = bad.then_some((is_via, a));
            }
        }
        out
    }

    /// Makes the places of conflicts more expensive for good.
    fn remember_fights(&mut self, net: u32, by: f32) {
        let sheet = self.maps.grid.sheet;
        let (wide, neck) = self.maps.of_net[net as usize];
        let via_maps = &self.maps.via_of[self.task.nets[net as usize].class];
        let mut places = Vec::new();
        for w in &self.routes[net as usize].wires {
            let before = places.len();
            for (s, thin) in w.nodes.windows(2).zip(&w.thin) {
                let (layer, i) = (self.layer(s[1]), s[1] as usize % sheet);
                let (x, y) = self.place(s[1]);
                if self.layer(s[0]) != layer {
                    if self.maps.of_via(via_maps[*thin as usize] as usize)[i] >> USE_BITS > 1 {
                        places.push(self.maps.history_at(self.maps.grid.layers, x, y));
                    }
                } else if self.maps.cell(if *thin > 0 { neck } else { wide } as usize, s[1] as usize) >> USE_BITS > 1 {
                    places.push(self.maps.history_at(layer, x, y));
                }
            }
            if self.is_stuck && places.len() > before {
                // It is not the place that is wrong, but that these nets cross at all.
                places.extend(w.nodes.iter().map(|&n| {
                    let (x, y) = self.place(n);
                    self.maps.history_at(self.layer(n), x, y)
                }));
            }
        }
        places.sort_unstable();
        places.dedup();
        for p in places {
            self.maps.learn(p, by);
        }
        /// How many steps of the grid a gate is worth.
        const GATE: f32 = 10.0;
        let gates: Vec<GateId> = self.routes[net as usize].wires.iter().flat_map(|w| self.gate_ids(w)).filter(|&g| self.users(g) > 0).collect();
        for (p, i) in gates {
            let entry = &mut self.entries[p as usize];
            for (port, _) in entry.ports.iter_mut().zip(&entry.landings).filter(|(_, l)| l.gate == i) {
                port.cost += by * GATE;
            }
        }
        let leads = self.routes[net as usize].wires.iter().flat_map(|w| &w.leads).flat_map(|l| l.lines.iter());
        let mut places: Vec<usize> = self.on_leads(net, leads).filter(|u| u.0 > 0).map(|u| u.1).collect();
        places.sort_unstable();
        places.dedup();
        places.into_iter().for_each(|p| self.maps.learn(p, by));
    }

    /// Routes nets again, but for the wires that they keep.
    fn route(&mut self, nets: &[(u32, Vec<Wire>)]) {
        self.route_all(nets, false);
    }

    /// Whether a net still is in conflict, now that others were routed again. Keeps what is not.
    fn is_needed(&self, job: &mut Job) -> bool {
        let bad = self.fights(job.net);
        let route = &self.routes[job.net as usize];
        job.route.wires = route.wires.iter().zip(&bad).filter(|(_, b)| **b == 0).map(|(w, _)| w.clone()).collect();
        job.route.wires.len() < route.wires.len() || self.is_open(job.net) || self.has_planes(job.net)
    }

    /// The same, or if `lazy`, only what still is in conflict when it is its turn.
    fn route_all(&mut self, nets: &[(u32, Vec<Wire>)], lazy: bool) {
        /// So many nets go at the same time, or more if they are far apart. The choice must not
        /// depend on the number of threads, so that the result does not either.
        const TOGETHER: usize = 16;
        const APART: usize = 64;
        /// Nets that take so many seconds are told.
        const LONG: u64 = 4;
        let mut queue: Vec<Job> = nets.iter().map(|(net, kept)| self.job(*net, kept.clone())).collect();
        // Those that take about as long go together, so that no core has to wait.
        queue.sort_by_key(|j| Reverse(self.work[j.net as usize]));
        while !queue.is_empty() {
            let mut batch: Vec<Job> = Vec::new();
            let mut rest = VecDeque::new();
            // Whether a net still needs it is only looked at once it is its turn: for all of them each time, that would take
            // longer than the searches.
            for mut job in queue {
                let meets = |w: &Window| {
                    let o = &job.window;
                    w.x0 < o.x1 && o.x0 < w.x1 && w.y0 < o.y1 && o.y0 < w.y1
                };
                if batch.len() < APART && !batch.iter().any(|b| meets(&b.window)) {
                    if !lazy || self.is_needed(&mut job) {
                        batch.push(job);
                    }
                } else {
                    rest.push_back(job);
                }
            }
            while batch.len() < TOGETHER && let Some(mut job) = rest.pop_front() {
                if !lazy || self.is_needed(&mut job) {
                    batch.push(job);
                }
            }
            queue = rest.into();
            self.look_at_prices();
            let start = Instant::now();
            let this = &*self;
            let done: Vec<(Job, NetRoute, u32, u64)> = batch.into_par_iter().with_max_len(1).map(|job| this.work(job.net, |scratch, own| {
                let before = scratch.visited + scratch.guide.visited;
                let start = Instant::now();
                let islands = this.islands(job.net, Some(own));
                let route = this.connect(job.net, job.route.clone(), &mut Vec::new(), islands.as_ref(), scratch, own);
                let crossed = this.crossed(job.net, &route.wires, |cell, bit| own.others(cell, bit), own);
                let route = NetRoute { spans: this.cover(job.net, &route.wires), ..route };
                let looked = scratch.visited + scratch.guide.visited - before;
                if start.elapsed().as_secs() >= LONG {
                    this.say(|| format!("net {} took {:.1} s for {} wires, {} million points", job.net, start.elapsed().as_secs_f64(), route.wires.len(), looked / 1_000_000));
                }
                (job, route, crossed, looked)
            })).collect();
            self.searching += start.elapsed().as_secs_f64();
            if self.round == 0 {
                // Those that cross others are not done yet.
                self.first_ones += done.iter().filter(|d| d.2 == 0).map(|d| self.connections(d.0.net)).sum::<u32>();
                self.watch.set(self.first_ones, self.wanted);
            }
            let mut again = Vec::new();
            for (i, (job, route, crossed, work)) in done.into_iter().enumerate() {
                let net = job.net;
                self.work[net as usize] = work;
                self.looked += work;
                self.watch.took(work);
                self.maps.count(&self.routes[net as usize].spans, false);
                self.maps.count(&route.spans, true);
                let old = std::mem::replace(&mut self.routes[net as usize], route);
                // Another one of the batch may have taken the same place. At first that is fine.
                if self.round > 0 && i > 0 && self.fights(net).iter().sum::<u32>() > crossed {
                    self.maps.count(&self.routes[net as usize].spans, false);
                    self.maps.count(&old.spans, true);
                    self.routes[net as usize] = old;
                    again.push(job);
                    continue;
                }
                self.remember_fights(net, if self.is_stuck { 2.0 } else { 0.4 });
            }
            again.append(&mut queue);
            queue = again;
        }
    }

    fn job(&self, net: u32, kept: Vec<Wire>) -> Job {
        let pins = self.task.nets[net as usize].pins.iter().map(|&p| self.task.pins[p as usize].center.round());
        let grid = &self.maps.grid;
        let [x0, y0, x1, y1] = grid.around(&ecad_geom::Rect::of(pins), 2.0 * MM);
        let old = &self.routes[net as usize];
        let route = NetRoute { wires: kept, spans: Vec::new(), missing: old.missing, regions: old.regions.clone(), stranded: old.stranded, moved: ByNode::default() };
        Job { net, route, window: Window { x0, y0, x1, y1 } }
    }

    fn cover(&self, net: u32, wires: &[Wire]) -> Vec<Span> {
        let of = |w: &Wire| w.spans.get_or_init(|| self.cover_wire(net, w).into()).clone();
        let mut spans = wires.iter().map(of).collect::<Vec<_>>().concat();
        Maps::settle(&mut spans);
        spans
    }

    pub(crate) fn cover_wire(&self, net: u32, w: &Wire) -> Vec<Span> {
        let mut spans = Vec::new();
        let class = self.task.nets[net as usize].class;
        let (wide, neck) = self.maps.of_net[net as usize];
        for run in self.runs(net, w) {
            match run {
                Run::Track { layer, thin, points } => {
                    let half = self.maps.tracks[if thin { neck } else { wide } as usize].half[layer];
                    for p in points.windows(2) {
                        self.maps.cover_line(self.task, class, half, layer, p[0], p[1], &mut spans);
                    }
                }
                Run::Via { at, kind } => {
                    let map = self.maps.via_of[class][kind as usize] as usize;
                    self.maps.cover_via(self.task, map, class, at, &mut spans);
                }
            }
        }
        for g in self.gates_of(std::slice::from_ref(w)) {
            for (a, b, half) in g.pieces() {
                self.maps.cover_line(self.task, class, half, g.layer, a, b, &mut spans);
            }
        }
        self.cover_leads(w, &mut spans);
        Maps::settle(&mut spans);
        spans
    }

    /// The gates that wires of pairs start and end at.
    pub fn gates_of(&self, wires: &[Wire]) -> impl Iterator<Item = &Gate> {
        wires.iter().flat_map(|w| self.gate_ids(w)).map(|(p, i)| &self.task.pins[p as usize].gates[i as usize])
    }

    /// The vias and tracks of a wire, as they lie on the board.
    pub fn runs(&self, net: u32, w: &Wire) -> Vec<Run> {
        let sheet = self.maps.grid.sheet;
        let via_maps = &self.maps.via_of[self.task.nets[net as usize].class];
        let mut out: Vec<Run> = Vec::new();
        let place = |n: u32| self.maps.place(n as usize / sheet, n as usize % sheet);
        let mut points = vec![place(w.nodes[0])];
        let mut thin = w.thin.first().is_some_and(|&t| t > 0);
        let flush = |points: Vec<Vec2>, layer: usize, thin: bool, out: &mut Vec<Run>| {
            let points = straightened(points);
            if points.len() > 1 {
                out.push(Run::Track { layer, thin, points });
            }
        };
        if let Some((_, l)) = w.pins[0] {
            let first = w.nodes[0] as usize / sheet;
            flush(vec![l.at, points[0]], first, thin || l.is_thin, &mut out);
        }
        for (s, &t) in w.nodes.windows(2).zip(&w.thin) {
            let (from, to) = (s[0] as usize / sheet, s[1] as usize / sheet);
            if from != to {
                let at = self.maps.via_place(via_maps[t as usize] as usize, s[0] as usize % sheet);
                points.push(at);
                flush(std::mem::take(&mut points), from, thin, &mut out);
                out.push(Run::Via { at, kind: t });
                points = vec![at, place(s[1])];
                continue;
            }
            let t = t > 0;
            if t != thin && points.len() > 1 {
                let last = points[points.len() - 1];
                flush(std::mem::replace(&mut points, vec![last]), from, thin, &mut out);
            }
            thin = t;
            points.push(place(s[1]));
        }
        let layer = w.nodes.last().map_or(0, |&n| n as usize / sheet);
        let last = points[points.len() - 1];
        flush(points, layer, thin, &mut out);
        if let Some((_, l)) = w.pins[1] {
            flush(vec![last, l.at], layer, thin || l.is_thin, &mut out);
        }
        out
    }

    /// The pieces of a net's planes. `own` says where the net is counted in the maps, if it is.
    fn islands(&self, net: u32, own: Option<&Own>) -> Option<Islands> {
        let sheets = &self.sheets[net as usize];
        (!sheets.is_empty()).then(|| Islands::find(&self.maps, net, sheets, own))
    }

    /// Lets a thread work on a net that stays counted in the maps.
    fn work<T>(&self, net: u32, f: impl FnOnce(&mut Scratch, &Own) -> T) -> T {
        let me = rayon::current_thread_index().unwrap_or(self.workers.len() - 1);
        let Worker { scratch, own } = &mut *self.workers[me].lock().unwrap();
        let planes = self.sheets[net as usize].iter().map(|s| s.map);
        own.mark(&self.maps, net, self.task.nets[net as usize].class, planes, &self.routes[net as usize].spans);
        let out = f(scratch, own);
        own.clear();
        out
    }

    /// Joins everything of a net that is not connected yet, as far as there are ways. `lost` has
    /// pairs of pins and pieces of planes that need not be tried, and gets those that did not work.
    fn connect(&self, net: u32, route: NetRoute, lost: &mut Vec<(usize, usize)>, islands: Option<&Islands>, scratch: &mut Scratch, own: &Own) -> NetRoute {
        if !self.task.nets[net as usize].chain.is_empty() {
            return self.connect_chain(net, route, lost, scratch, own);
        }
        let NetRoute { mut wires, mut regions, mut stranded, .. } = route;
        let task = self.task;
        let pins = &task.nets[net as usize].pins;
        let class = task.nets[net as usize].class;
        let own_costs = self.own_costs(net);
        let grid = &self.maps.grid;
        let sheet = grid.sheet;
        self.trim(pins, &mut wires, islands);
        if self.costs.conflict.is_finite() {
            stranded = 0;
        }
        let mut parts = Joined::new(self, pins, islands);
        wires.iter().for_each(|w| parts.add(w));
        let first_island = pins.len();
        let first_wire = first_island + islands.map_or(0, |i| i.sizes.len());
        // Pins that its own vias had shut in, and what is to be joined next because of that.
        let (mut freed, mut urgent): (Vec<usize>, Option<[(usize, Vec2); 2]>) = (Vec::new(), None);
        let missing = loop {
            let part_of: Vec<usize> = (0..parts.count()).map(|i| parts.of(i)).collect();
            let region_of = regions_of(&part_of, &regions);
            let separate = || {
                let kept = (first_island..first_wire).filter(|i| islands.is_some_and(|all| all.kept[i - first_island]));
                let mut separate: Vec<usize> = (0..pins.len()).chain(kept).map(|i| part_of[i]).collect();
                separate.sort_unstable();
                separate.dedup();
                separate.len() as u32 - 1
            };
            if self.is_stopped() {
                break separate();
            }
            let given_up: Vec<(u32, u32)> = lost.iter().map(|&(a, b)| (part_of[a] as u32, part_of[b] as u32)).collect();
            let is_urgent = urgent.is_some();
            let next = match islands {
                _ if urgent.is_some() => urgent.take().map(|[from, to]| (from, to)),
                Some(i) => next_part(&part_of, &region_of, pins.len(), first_island, i, &given_up).map(|(from, to)| {
                    let at = match from.checked_sub(first_island) {
                        None => task.pins[pins[from] as usize].center,
                        Some(island) => i.points(island as u32).next().map_or(Vec2::default(), |(_, x, y)| grid.point(y * grid.columns + x)),
                    };
                    ((from, at), (to, at))
                }),
                None => self.nearest_parts(pins, &wires, &part_of, &region_of, &given_up),
            };
            let Some((from, to)) = next else { break separate() };
            // It looks from the end first, which should be the smaller part.
            let is_start = |i: usize| part_of[i] == part_of[to.0];
            let mut starts = Vec::new();
            let mut ends = Vec::new();
            // For nets with planes, those of the part that it looks for a way for, and whether pieces belong to it.
            let is_own = |i: usize| (islands.is_some() || is_urgent) && part_of[i] == part_of[from.0];
            let (mut own_ends, mut own_islands) = (Vec::new(), Vec::new());
            // For pairs, the gates of both.
            let mut at_gates: [Vec<(u32, Landing, Option<Both>)>; 2] = [Vec::new(), Vec::new()];
            for (i, &p) in pins.iter().enumerate() {
                let ports = &self.entries[p as usize].ports;
                let list = if is_start(i) { &mut starts } else { &mut ends };
                let gates = &task.pins[p as usize].gates;
                if gates.is_empty() {
                    list.extend(ports);
                    own_ends.extend(ports.iter().filter(|_| is_own(i)));
                    continue;
                }
                let leads = self.ways_to_gates(net, p);
                for (k, (g, (leads, price))) in gates.iter().zip(leads).enumerate() {
                    let users = self.users((p, k as u32));
                    let more = if users > 0 { users as f32 * self.costs.conflict * (g.cost() / grid.step) as f32 } else { 0.0 };
                    let more = more + price;
                    if more < f32::INFINITY {
                        let own = ports.iter().zip(&self.entries[p as usize].landings).filter(|(_, l)| l.gate == k as u32);
                        for (q, l) in own.filter(|(q, _)| q.side == g.side()) {
                            list.push(Port { cost: q.cost + more, ..*q });
                            at_gates[!is_start(i) as usize].push((p, *l, leads.clone()));
                        }
                    }
                }
            }
            let mut vias = Vec::new();
            for (i, w) in wires.iter().enumerate() {
                let list = if is_start(first_wire + i) { &mut starts } else { &mut ends };
                let before = list.len();
                list.extend(w.nodes.iter().map(|&node| Port { node, cost: 0.0, side: false, leaves: Port::ANY }));
                for (s, &kind) in w.nodes.windows(2).zip(&w.thin).filter(|(s, _)| s[0] as usize / sheet != s[1] as usize / sheet) {
                    let at = s[0] as usize % sheet;
                    vias.push(OwnVia { at: at as u32, kind });
                    let joins = task.layers_of(kind);
                    list.extend((0..grid.layers).filter(|l| joins >> l & 1 == 1).map(|l| Port { node: (l * sheet + at) as u32, cost: 0.0, side: false, leaves: Port::ANY }));
                }
                if is_own(first_wire + i) {
                    own_ends.extend_from_slice(&list[before..]);
                }
            }
            let (mut start_islands, mut end_islands) = (Vec::new(), Vec::new());
            if let Some(islands) = islands {
                let mut has_pins = vec![false; part_of.len()];
                part_of[..pins.len()].iter().for_each(|&p| has_pins[p] = true);
                // Pieces that no pin is on are of no use. But if all pads are on one side, a way has to
                // go to the plane on another layer first, and that joins the others.
                let is_empty = |i: usize| !islands.kept[i - first_island] && !has_pins[part_of[i]];
                let largest = (first_island..first_wire).filter(|_| pins.len() > 2 || task.nets[net as usize].is_ground).max_by_key(|&i| (islands.sizes[i - first_island], usize::MAX - i));
                for i in first_island..first_wire {
                    let is_wanted = !is_empty(i) || largest == Some(i);
                    start_islands.push(is_start(i));
                    end_islands.push(!is_start(i) && is_wanted);
                    // The one that nothing has joined yet may be what joins both.
                    own_islands.push(end_islands[i - first_island] && (is_own(i) || is_empty(i)));
                }
            }
            vias.sort_unstable_by_key(|v: &OwnVia| v.at);
            let query = Query {
                maps: &self.maps,
                own,
                net,
                class,
                costs: own_costs.as_ref().unwrap_or(&self.costs),
                prices: &self.prices,
                starts: &starts,
                ends: &ends,
                window: Window { x0: 0, y0: 0, x1: 0, y1: 0 },
                vias: &vias,
                hole_gap: task.hole_gap,
                planes: islands.map(|islands| Planes { islands, starts: &start_islands, ends: &end_islands }),
                is_pair: !task.pins[pins[0] as usize].gates.is_empty(),
                barred: task.nets[net as usize].barred,
                no_vias: task.nets[net as usize].no_vias,
                closed: None,
            };
            let own_query = islands.map(|islands| Query { ends: &own_ends, planes: Some(Planes { islands, starts: &start_islands, ends: &own_islands }), ..query });
            // What lost its way so that a pad gets one has to wait until it has it.
            let query = if is_urgent && !query.is_pair { own_query.unwrap_or(Query { ends: &own_ends, ..query }) } else { query };
            let (way, saw_all) = self.look(query, own_query, [from.1, to.1], scratch);
            let give_up = |lost: &mut Vec<(usize, usize)>| {
                // Every part has a pin or a piece of a plane, and they come first.
                lost.push((part_of[from.0], part_of[to.0]));
            };
            let Some(way) = way else {
                if saw_all && self.costs.conflict.is_finite() {
                    // Other nets were no obstacle, but one of its own vias may be so close to a pad that the pad gets none.
                    let sides = [(from.0, to.0), (to.0, from.0)].map(|s| (part_of[s.0], part_of[s.1]));
                    let pins_in = |part: usize| part_of[..pins.len()].iter().enumerate().filter(move |p| *p.1 == part).map(|p| p.0);
                    let shut = sides.into_iter().filter(|s| pins_in(s.0).count() == 1).find_map(|(a, b)| {
                        let other = (0..first_wire).find(|&i| part_of[i] == b)?;
                        pins_in(a).next().filter(|i| !freed.contains(i)).map(|i| (i, other))
                    });
                    if let Some((i, other)) = shut {
                        freed.push(i);
                        let at = task.pins[pins[i] as usize].center;
                        let before = wires.len();
                        wires.retain(|w| !self.has_via_near(net, w, at));
                        if wires.len() < before {
                            parts = Joined::new(self, pins, islands);
                            wires.iter().for_each(|w| parts.add(w));
                            urgent = Some([(i, at), (other, at)]);
                            continue;
                        }
                    }
                    // So it will never work.
                    self.say(|| format!("  round {}: never a way for net {net} from ({:.2}, {:.2}) to ({:.2}, {:.2}), conflict {}, {} starts, {} ends, {} wires", self.round, from.1.x / MM, from.1.y / MM, to.1.x / MM, to.1.y / MM, self.costs.conflict, starts.len(), ends.len(), wires.len()));
                    let own = |part: usize| part_of[..pins.len()].iter().filter(|&&p| p == part).count();
                    let (a, b) = (part_of[from.0], part_of[to.0]);
                    let apart = if own(a) <= own(b) { a } else { b };
                    if own(apart) > 0 {
                        let next = regions.iter().copied().max().unwrap_or(0) + 1;
                        regions.resize(pins.len(), 0);
                        (0..pins.len()).filter(|&i| part_of[i] == apart).for_each(|i| regions[i] = next);
                        continue;
                    }
                    stranded += 1;
                }
                give_up(lost);
                continue;
            };
            let pin_at = |node: u32, at_start: bool| {
                let own = pins.iter().enumerate().filter(|(i, _)| is_start(*i) == at_start);
                own.map(|(_, &p)| p).find_map(|p| {
                    let entry = &self.entries[p as usize];
                    let i = entry.ports.iter().position(|q| q.node == node)?;
                    Some((p, entry.landings[i]))
                })
            };
            let gates = way.ports.map(|ports| [0, 1].map(|k| at_gates[k].get(ports[k])));
            let leads = gates.iter().flatten().flatten().filter_map(|g| g.2.clone()).collect();
            let ends = match gates {
                Some(gates) => gates.map(|g| g.map(|&(p, l, _)| (p, l))),
                None => [pin_at(way.nodes[0], true), pin_at(way.nodes[way.nodes.len() - 1], false)],
            };
            let thin = query.thin_steps(&way.nodes);
            if way.nodes.len() < 2 {
                // Two parts share a point but were not seen as connected. That cannot get better.
                give_up(lost);
                continue;
            }
            wires.push(Wire { thin, pins: ends, nodes: way.nodes, cost: way.cost, leads, spans: OnceLock::new() });
            parts.add(&wires[wires.len() - 1]);
        };
        self.trim(pins, &mut wires, islands);
        stranded = stranded.min(missing - regions.iter().copied().max().unwrap_or(0).min(missing));
        let missing = missing.max(regions.iter().copied().max().unwrap_or(0));
        NetRoute { wires, spans: Vec::new(), missing, regions, stranded, moved: ByNode::default() }
    }

    /// Whether a wire has a via that is too close to a place for another one of the same net to be there.
    fn has_via_near(&self, net: u32, w: &Wire, at: Vec2) -> bool {
        let of = &self.maps.via_of[self.task.nets[net as usize].class];
        let sheet = self.maps.grid.sheet;
        let drill = |k: usize| self.maps.vias[of[k] as usize].size.drill;
        let largest = (0..of.len()).map(drill).fold(0.0, f64::max);
        let changes = w.nodes.windows(2).zip(&w.thin).filter(|(s, _)| s[0] as usize / sheet != s[1] as usize / sheet);
        changes.into_iter().any(|(s, &kind)| {
            let place = self.maps.via_place(of[kind as usize] as usize, s[0] as usize % sheet);
            (place - at).length() < (drill(kind as usize) + largest) / 2.0 + self.task.hole_gap + self.maps.grid.step
        })
    }

    /// Searches a way in more and more of the board around two places. Also tells whether it has seen all
    /// that can be reached.
    ///
    /// `far` is what it asks where there is no cheap way close by, if that is something else: of a net with planes, any
    /// part may be joined first that is near, but further away it is only about the one part that it is the turn of. If
    /// there is no way for that one, others would be found instead, one after the other and always on the whole board.
    pub(crate) fn look(&self, query: Query<'_>, far: Option<Query<'_>>, at: [Vec2; 2], scratch: &mut Scratch) -> (Option<Way>, bool) {
        let grid = &self.maps.grid;
        let apart = (at[0] - at[1]).length();
        let near = ecad_geom::Rect::of([at[0].round(), at[1].round()]);
        let mut way = None;
        let mut saw_all = false;
        // Before it looks at more of the board, it makes sure that neither side is shut in. Other
        // nets that must not be crossed can do that, too, and then the room may be larger.
        // Without such a limit, a look at a whole large board goes on for a minute where there is no way.
        let more = if self.costs.conflict.is_finite() { 3_000_000 } else { 500_000 };
        // The next piece of a plane is mostly right there, however far away its first pin is.
        const RIGHT_THERE: f64 = 5.0 * MM;
        let at_start = ecad_geom::Rect::of([at[0].round()]);
        let first = query.planes.is_some_and(|p| p.ends.contains(&true)).then_some((0.0, 0));
        let before = scratch.visited;
        for (wider, few) in first.into_iter().chain([(1.0, 20_000), (4.0, more), (1e9, 0)]) {
            let query = if wider > 1.0 { far.unwrap_or(query) } else { query };
            let margin = ((3.0 * MM + 0.3 * apart) + self.margin as f64 * grid.step) * wider;
            let [x0, y0, x1, y1] = if wider == 0.0 { grid.around(&at_start, RIGHT_THERE + self.margin as f64 * grid.step) } else { grid.around(&near, margin) };
            let window = Window { x0: x0 / SQUARE * SQUARE, y0: y0 / SQUARE * SQUARE, x1, y1 };
            // Of nets with a thousand pins, only a few are near.
            const MANY: usize = 1_000;
            way = if query.is_pair || query.starts.len() + query.ends.len() < MANY {
                Query { window, ..query }.run(scratch)
            } else {
                let reach = ((self.task.classes[query.class].via.drill + query.hole_gap) / grid.step) as usize + 2;
                let is_in = |node: u32, more: usize| {
                    let i = node as usize % grid.sheet;
                    let (x, y) = (i % grid.columns, i / grid.columns);
                    x + more >= x0 && x < x1 + more && y + more >= y0 && y < y1 + more
                };
                let near = |ports: &[Port]| ports.iter().filter(|p| is_in(p.node, SQUARE)).copied().collect::<Vec<Port>>();
                let (starts, ends) = (near(query.starts), near(query.ends));
                let vias: Vec<OwnVia> = query.vias.iter().copied().filter(|v| is_in(v.at, reach)).collect();
                Query { window, starts: &starts, ends: &ends, vias: &vias, ..query }.run(scratch)
            };
            let is_all = (x0, y0, x1, y1) == (0, 0, grid.columns, grid.rows);
            saw_all = is_all && !scratch.gave_up;
            // Anything dearer than going out of there may be cheaper from outside, above all if it crosses others.
            if wider == 0.0 && way.as_ref().is_none_or(|w| w.cost as f64 * grid.step > RIGHT_THERE) {
                continue;
            }
            if way.is_some() || is_all {
                break;
            }
            let all = Window { x0: 0, y0: 0, x1: grid.columns, y1: grid.rows };
            // If all of the board comes next, that is worth a longer look at both sides.
            let next = grid.around(&near, margin * 4.0);
            let few = if few > 0 && next == [0, 0, grid.columns, grid.rows] { more } else { few };
            if few > 0 && (Query { window: all, ..query }).is_shut_in(scratch, few) {
                saw_all = true;
                break;
            }
        }
        scratch.give_back();
        const LONG: u64 = 10_000_000;
        let looked = scratch.visited - before;
        if looked > LONG {
            self.say(|| format!("net {} looked at {} million points for a way from ({:.2}, {:.2}) to ({:.2}, {:.2}): {}", query.net, looked / 1_000_000, at[0].x / MM, at[0].y / MM, at[1].x / MM, at[1].y / MM, way.is_some()));
        }
        (way, saw_all)
    }

    /// The two parts of a net that are closest to each other: a pin or wire of each, and where.
    #[allow(clippy::type_complexity)]
    fn nearest_parts(&self, pins: &[u32], wires: &[Wire], part_of: &[usize], region_of: &HashMap<usize, u32>, but: &[(u32, u32)]) -> Option<((usize, Vec2), (usize, Vec2))> {
        if part_of.iter().all(|&p| p == part_of[0]) {
            return None;
        }
        let grid = &self.maps.grid;
        let mut points: Vec<(usize, Vec2)> = Vec::new();
        points.extend(pins.iter().enumerate().map(|(i, &p)| (i, self.task.pins[p as usize].center)));
        const EACH: usize = 16;
        for (i, w) in wires.iter().enumerate() {
            points.extend(w.nodes.iter().step_by(EACH).chain(w.nodes.last()).map(|&n| (pins.len() + i, grid.point(n as usize % grid.sheet))));
        }
        let mut best = None;
        let mut least = f64::INFINITY;
        for (i, a) in points.iter().enumerate() {
            for b in &points[..i] {
                let (p, q) = (part_of[a.0] as u32, part_of[b.0] as u32);
                if p == q {
                    continue;
                }
                let far = (a.1 - b.1).length();
                let same_region = region_of.get(&part_of[a.0]) == region_of.get(&part_of[b.0]);
                if far < least && same_region && !but.contains(&(p, q)) && !but.contains(&(q, p)) {
                    least = far;
                    best = Some((*a, *b));
                }
            }
        }
        best
    }

    /// Cuts off ends of wires that lead nowhere, or that run on in a plane that they have reached.
    fn trim(&self, pins: &[u32], wires: &mut Vec<Wire>, islands: Option<&Islands>) {
        if wires.is_empty() {
            return;
        }
        let sheet = self.maps.grid.sheet;
        let island_at = |n: u32| {
            let (x, y) = self.place(n);
            islands.and_then(|i| i.at(n as usize / sheet, x, y))
        };
        // The points of all ends, and whether one of the pins can be entered there.
        let loose = |w: &Wire| w.pins.iter().any(|p| p.is_none());
        let mut of_loose: Vec<u32> = wires.iter().filter(|w| loose(w)).flat_map(|w| w.nodes.iter().copied()).collect();
        if of_loose.is_empty() {
            return;
        }
        of_loose.sort_unstable();
        let ports = pins.iter().flat_map(|&p| &self.entries[p as usize].ports).map(|q| q.node);
        let on_pin: HashSet<u32> = ports.filter(|n| of_loose.binary_search(n).is_ok()).collect();
        let points = |w: &Wire| {
            let mut own: Vec<u32> = w.nodes.clone();
            for s in w.nodes.windows(2).filter(|s| s[0] as usize / sheet != s[1] as usize / sheet) {
                own.extend((0..self.maps.grid.layers).map(|l| (l * sheet + s[0] as usize % sheet) as u32));
            }
            own.sort_unstable();
            own.dedup();
            own
        };
        // How many wires have a point.
        let mut count: ByNode<u32> = ByNode::default();
        for w in wires.iter() {
            points(w).into_iter().for_each(|n| *count.entry(n).or_default() += 1);
        }
        loop {
            let mut changed = false;
            for w in wires.iter_mut().filter(|w| loose(w)) {
                let is_end = |n: u32| count[&n] > 1 || on_pin.contains(&n);
                // How many points to leave out, seen from an end.
                let extra = |nodes: &mut dyn Iterator<Item = u32>| {
                    let mut last = None;
                    let mut skip = 0;
                    for (i, n) in nodes.enumerate() {
                        let island = island_at(n);
                        if last.is_some() && island != last {
                            return i - 1;
                        }
                        if is_end(n) {
                            return i;
                        }
                        last = island;
                        skip = i + 1;
                    }
                    skip
                };
                let mut skip = [0; 2];
                if w.pins[1].is_none() {
                    skip[1] = extra(&mut w.nodes.iter().rev().copied());
                }
                if w.pins[0].is_none() && skip[1] < w.nodes.len() {
                    skip[0] = extra(&mut w.nodes[..w.nodes.len() - skip[1]].iter().copied());
                }
                if skip == [0; 2] {
                    continue;
                }
                points(w).into_iter().for_each(|n| *count.get_mut(&n).unwrap() -= 1);
                let keep = w.nodes.len() - skip[1];
                w.spans = OnceLock::new();
                w.nodes.truncate(keep);
                w.thin.truncate(keep.saturating_sub(1));
                w.nodes.drain(..skip[0]);
                w.thin.drain(..skip[0].min(w.thin.len()));
                if w.nodes.len() < 2 {
                    w.nodes.clear();
                }
                points(w).into_iter().for_each(|n| *count.get_mut(&n).unwrap() += 1);
                changed = true;
            }
            wires.retain(|w| w.nodes.len() > 1);
            if !changed {
                return;
            }
        }
    }

    /// Takes away wires until nothing is in conflict, and looks for ways that are free. For these there is one try for each net,
    /// also if there is no time for more.
    fn settle_fights(&mut self, nets: &[u32]) {
        let mut open = Vec::new();
        // Pairs go before others.
        let is_single = |n: u32| self.task.nets[n as usize].pins.iter().all(|&p| self.task.pins[p as usize].gates.is_empty());
        let mut fighting: Vec<(bool, u32, u32)> = nets.iter().map(|&n| (is_single(n), self.fights(n).iter().sum(), n)).filter(|f| f.1 > 0).collect();
        fighting.sort_unstable();
        for (.., net) in fighting.into_iter().rev() {
            // What is removed only makes room, so once a net is clean it stays so.
            if self.clear_fights(net) {
                open.push(net);
            }
        }
        if self.log && open.len() < 60 {
            open.iter().for_each(|&n| self.say(|| format!("  no free way: net {n}")));
        }
        self.costs.conflict = f32::INFINITY;
        self.learned.clone_from(&self.maps.history);
        // From now on, nets that are routed at the same time may not take the same place either.
        self.round = self.round.max(1);
        self.maps.set_history(&self.bias);
        open.extend(nets.iter().filter(|&&n| self.is_open(n)));
        open.sort_unstable();
        open.dedup();
        self.say(|| format!("{} nets are left without a free way", open.len()));
        let again: Vec<(u32, Vec<Wire>)> = open.iter().map(|&n| (n, self.routes[n as usize].wires.clone())).collect();
        let before = std::mem::replace(&mut self.finishes, true);
        self.route(&again);
        self.finishes = before;
    }

    /// Connects pins again that lost their plane.
    pub fn mend(&mut self, nets: &[u32]) {
        let with_planes = nets.iter().filter(|&&n| self.has_planes(n) || self.is_open(n));
        let again: Vec<(u32, Vec<Wire>)> = with_planes.map(|&n| (n, self.routes[n as usize].wires.clone())).collect();
        self.route(&again);
    }

    pub fn has_planes(&self, net: u32) -> bool {
        !self.sheets[net as usize].is_empty()
    }

    /// The nets that there is something to do for.
    pub fn nets(&self) -> Vec<u32> {
        let mut nets: Vec<u32> = (0..self.task.nets.len() as u32).filter(|&n| self.is_routed(n)).collect();
        nets.sort_by_cached_key(|&n| self.span_of(n));
        nets
    }

    /// Says where the copper of a net really is, once it has been moved off the grid.
    pub fn set_copper(&mut self, net: u32, strands: &[&Strand], vias: &[&PlacedVia]) {
        let mut spans = Vec::new();
        let class = self.task.nets[net as usize].class;
        for s in strands {
            for p in s.points.windows(2) {
                self.maps.cover_line(self.task, class, s.half, s.layer, p[0], p[1], &mut spans);
            }
        }
        for v in vias {
            self.maps.cover_via(self.task, self.maps.via_of[class][v.kind as usize] as usize, class, v.at, &mut spans);
        }
        for g in self.gates_of(&self.routes[net as usize].wires) {
            for (a, b, half) in g.pieces() {
                self.maps.cover_line(self.task, class, half, g.layer, a, b, &mut spans);
            }
        }
        self.routes[net as usize].wires.iter().for_each(|w| self.cover_leads(w, &mut spans));
        Maps::settle(&mut spans);
        let grid = &self.maps.grid;
        // They were not all right at their points before.
        let is_moved = |v: &&&PlacedVia| (v.at - grid.point(v.cell as usize)).length() > 0.8 * grid.step;
        let moved = vias.iter().filter(is_moved).map(|v| {
            (v.cell, grid.nearest(v.at) as u32)
        });
        self.routes[net as usize].moved = moved.filter(|m| m.0 != m.1).collect();
        let old = std::mem::replace(&mut self.routes[net as usize].spans, spans);
        self.maps.count(&old, false);
        self.maps.count(&self.routes[net as usize].spans, true);
    }

    /// The same for a pair, once it has its two lines. Next to vias these need more room in some places
    /// than the wide track had, and less in others.
    pub fn set_lines(&mut self, net: u32, lines: &[Vec<Piece>; 2]) {
        let mut spans = Vec::new();
        for p in lines.iter().flatten() {
            let class = self.task.nets[p.net as usize].class;
            if p.drill > 0.0 {
                let is_small = self.task.classes[class].small_via.is_some_and(|v| (v.width, v.drill) == (2.0 * p.half, p.drill));
                self.maps.cover_via(self.task, self.maps.via_of[class][is_small as usize] as usize, class, p.a, &mut spans);
            } else {
                self.maps.cover_line(self.task, class, p.half, p.layers.trailing_zeros() as usize, p.a, p.b, &mut spans);
            }
        }
        self.routes[net as usize].wires.iter().for_each(|w| self.cover_leads(w, &mut spans));
        Maps::settle(&mut spans);
        let old = std::mem::replace(&mut self.routes[net as usize].spans, spans);
        self.maps.count(&old, false);
        self.maps.count(&self.routes[net as usize].spans, true);
        // They stay there, so nobody needs to try to push them aside.
        let before = self.maps.block(&self.routes[net as usize].spans);
        self.closed.insert(net, before);
    }

    /// Gives a net the ways back that it had before.
    pub fn put_back(&mut self, net: u32, old: NetRoute) {
        self.maps.count(&self.routes[net as usize].spans, false);
        self.maps.count(&old.spans, true);
        self.routes[net as usize] = old;
    }

    /// Lets a pair with lines move again.
    pub fn free_lines(&mut self, net: u32) {
        if let Some(before) = self.closed.remove(&net) {
            self.maps.unblock(&self.routes[net as usize].spans, &before);
        }
    }

    /// The pieces of a net's planes where all copper is now.
    pub fn islands_now(&mut self, net: u32) -> Option<Islands> {
        let spans = self.routes[net as usize].spans.clone();
        self.maps.count(&spans, false);
        let islands = self.islands(net, None);
        self.maps.count(&spans, true);
        islands
    }

    /// The connections of a net that are open where its copper is now.
    pub fn open(&mut self, net: u32) -> Vec<Open> {
        let islands = self.islands_now(net);
        let route = &self.routes[net as usize];
        let pins = &self.task.nets[net as usize].pins;
        let mut parts = Joined::new(self, pins, islands.as_ref());
        parts.moved = Some(&route.moved);
        route.wires.iter().for_each(|w| parts.add(w));
        let part_of: Vec<usize> = (0..pins.len()).map(|i| parts.of(i)).collect();
        let region_of = regions_of(&part_of, &route.regions);
        let mut sizes: BTreeMap<usize, u32> = BTreeMap::new();
        part_of.iter().for_each(|&p| *sizes.entry(p).or_default() += 1);
        let Some(main) = sizes.iter().max_by_key(|s| (*s.1, Reverse(*s.0))).map(|s| *s.0) else { return Vec::new() };
        // Always the nearest pin that does not belong yet, with all that is joined to it.
        let center = |i: usize| self.task.pins[pins[i] as usize].center;
        let mut nearest = vec![(f64::INFINITY, 0); pins.len()];
        let (mut open, mut joining) = (Vec::new(), main);
        let mut has_joined = vec![false; pins.len()];
        loop {
            for i in (0..pins.len()).filter(|&i| part_of[i] == joining) {
                has_joined[i] = true;
                for j in (0..pins.len()).filter(|&j| part_of[j] != joining) {
                    let far = (center(i) - center(j)).length();
                    if far < nearest[j].0 {
                        nearest[j] = (far, i);
                    }
                }
            }
            let next = (0..pins.len()).filter(|&i| !has_joined[i]).min_by(|&a, &b| nearest[a].0.total_cmp(&nearest[b].0));
            let Some(to) = next else { return open };
            let from = nearest[to].1;
            joining = part_of[to];
            let is_impossible = region_of.get(&joining) != region_of.get(&part_of[from]);
            let of = &self.task.nets[net as usize];
            let [a, b] = [from, to].map(|i| self.task.pins[pins[i] as usize].layers());
            let is_shut_off = |i: usize| self.task.is_shut_off(&self.task.pins[pins[i] as usize]);
            let is_forbidden = is_impossible && (a & !of.barred == 0 || b & !of.barred == 0 || of.no_vias && a & b == 0 || is_shut_off(from) || is_shut_off(to));
            open.push(Open { net, from: center(from), to: center(to), is_impossible, is_forbidden });
        }
    }

    /// Learns where the planes of a net really have copper. `real` tells it for a zone and a layer. If that
    /// is nothing new, the net lost its plane when its tracks were drawn, so from now on they stay on the grid.
    pub fn correct(&mut self, net: u32, real: impl Fn(usize, Layer) -> Outline) {
        let spans = self.routes[net as usize].spans.clone();
        self.maps.count(&spans, false);
        let mut count = 0;
        for s in &mut self.sheets[net as usize] {
            let outline = real(self.task.planes[s.plane as usize].zone, self.task.layers[s.layer]);
            count += s.correct(&self.maps, &outline);
        }
        self.maps.count(&spans, true);
        if count == 0 {
            self.stay.insert(net);
        }
        self.say(|| format!("the planes of net {net} have no copper at {count} points where it was expected"));
    }

    /// Takes away a wire, and what leads nowhere without it.
    pub fn remove(&mut self, net: u32, wire: usize) {
        let mut route = std::mem::take(&mut self.routes[net as usize]);
        self.maps.count(&route.spans, false);
        route.wires.remove(wire);
        self.trim(&self.task.nets[net as usize].pins, &mut route.wires, self.islands(net, None).as_ref());
        route.spans = self.cover(net, &route.wires);
        route.missing += 1;
        self.maps.count(&route.spans, true);
        self.routes[net as usize] = route;
    }

    /// The first wire of a net that goes to another layer with a via of a kind, over one of the places of a layer.
    pub fn wire_with_via(&self, net: u32, cell: u32, kind: u8) -> Option<usize> {
        let sheet = self.maps.grid.sheet as u32;
        // One through the whole board may be the usual or the small one.
        let is_kind = |k: u8| k == kind || k < 2 && kind < 2;
        let goes = |w: &Wire| w.nodes.windows(2).zip(&w.thin).any(|(s, &k)| s[0] / sheet != s[1] / sheet && s[0] % sheet == cell && is_kind(k));
        self.routes[net as usize].wires.iter().position(goes)
    }

    /// How many connections a net needs, not counting what is joined already.
    fn connections(&self, net: u32) -> u32 {
        let mut groups: Vec<u32> = self.task.nets[net as usize].pins.iter().map(|&p| self.task.pins[p as usize].group).collect();
        groups.sort_unstable();
        groups.dedup();
        groups.len().saturating_sub(1) as u32
    }

    /// Where the wires of a net go.
    fn nodes_of(&self, net: u32) -> Vec<Vec<u32>> {
        self.routes[net as usize].wires.iter().map(|w| w.nodes.clone()).collect()
    }

    /// Routes each wire once more, now that the others are where they are. If that was done before, only where
    /// something changed since.
    fn improve(&mut self, nets: &[u32], changed: Option<&Places>) {
        /// So many go at the same time. The result must not depend on the number of threads.
        const TOGETHER: usize = 64;
        let mut nets: Vec<u32> = nets.iter().copied().filter(|&n| !self.routes[n as usize].wires.is_empty()).collect();
        for _ in 0..2 {
            let mut again = Vec::new();
            for batch in nets.chunks(TOGETHER) {
                if self.is_stopped() {
                    return;
                }
                self.look_at_prices();
                let this = &*self;
                let better: Vec<Option<NetRoute>> = batch.par_iter().map(|&net| this.improved(net, changed)).collect();
                for (&net, new) in batch.iter().zip(better).filter_map(|(net, new)| Some((net, new?))) {
                    // Nets that went before may have taken the same place.
                    let old = std::mem::replace(&mut self.routes[net as usize], new);
                    self.maps.count(&old.spans, false);
                    self.maps.count(&self.routes[net as usize].spans, true);
                    if self.fights(net).iter().any(|&f| f > 0) {
                        self.maps.count(&self.routes[net as usize].spans, false);
                        self.maps.count(&old.spans, true);
                        self.routes[net as usize] = old;
                        again.push(net);
                    }
                }
            }
            nets = again;
        }
    }

    /// The route of a net with each of its wires routed again, if that is better.
    fn improved(&self, net: u32, changed: Option<&Places>) -> Option<NetRoute> {
        /// A plane of so many wires has hardly anything to gain from those that are little more than a via, and
        /// each takes longer the more there are.
        const MANY: usize = 200;
        self.work(net, |scratch, own| {
            let islands = self.islands(net, Some(own));
            let mut now = self.routes[net as usize].clone();
            let mut is_better = false;
            let mut lost = Vec::new();
            let short = if islands.is_some() && now.wires.len() > MANY { 1.5 * self.costs.via } else { 0.0 };
            for i in (0..now.wires.len()).rev() {
                let Some(wire) = now.wires.get(i) else { continue };
                if wire.cost < short || changed.is_some_and(|c| !c.is_near(&wire.nodes)) {
                    continue;
                }
                let mut kept = now.clone();
                kept.wires.remove(i);
                let new = self.connect(net, kept, &mut lost, islands.as_ref(), scratch, own);
                let sum = |w: &[Wire]| w.iter().map(|w| w.cost).sum::<f32>();
                if new.missing < now.missing || new.missing == now.missing && sum(&new.wires) < sum(&now.wires) - 0.01 {
                    now = new;
                    is_better = true;
                }
            }
            is_better.then(|| NetRoute { spans: self.cover(net, &now.wires), ..now })
        })
    }
}

/// Where something changed, on all layers together.
struct Places {
    sheet: usize,
    columns: usize,
    size: usize,
    /// Squares of the grid, and how many there are in a row.
    squares: Vec<bool>,
    in_row: usize,
}

impl Places {
    fn new(grid: &Grid) -> Places {
        let size = ((0.5 * MM / grid.step).round() as usize).max(1);
        let in_row = grid.columns.div_ceil(size);
        Places { sheet: grid.sheet, columns: grid.columns, size, squares: vec![false; in_row * grid.rows.div_ceil(size)], in_row }
    }

    fn square(&self, node: u32) -> (usize, usize) {
        let i = node as usize % self.sheet;
        (i % self.columns / self.size, i / self.columns / self.size)
    }

    fn add(&mut self, nodes: &[u32]) {
        for &n in nodes {
            let (x, y) = self.square(n);
            self.squares[y * self.in_row + x] = true;
        }
    }

    /// Whether something changed in the rectangle that these are in, or just beside it.
    fn is_near(&self, nodes: &[u32]) -> bool {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for (x, y) in nodes.iter().map(|&n| self.square(n)) {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        if x0 > x1 {
            return false;
        }
        let rows = self.squares.chunks(self.in_row).take(y1 + 2).skip(y0.saturating_sub(1));
        rows.into_iter().any(|row| row[x0.saturating_sub(1)..(x1 + 2).min(self.in_row)].contains(&true))
    }
}

/// The region of each part, if any pins of the net are out of reach of others.
fn regions_of(part_of: &[usize], regions: &[u32]) -> HashMap<usize, u32> {
    regions.iter().enumerate().filter(|r| *r.1 > 0).map(|(i, &r)| (part_of[i], r)).collect()
}

/// Of a net with planes, a part that is not connected with the largest one of its region: a pin or
/// piece of a plane in it, and a pin of the largest part.
fn next_part(part_of: &[usize], region_of: &HashMap<usize, u32>, pins: usize, first_island: usize, islands: &Islands, but: &[(u32, u32)]) -> Option<(usize, usize)> {
    let mut sizes: HashMap<usize, u64> = HashMap::new();
    for &p in &part_of[..pins] {
        *sizes.entry(p).or_default() += 1;
    }
    for (i, &size) in islands.sizes.iter().enumerate() {
        if let Some(s) = sizes.get_mut(&part_of[first_island + i]) {
            *s += size as u64;
        }
    }
    let region = |i: usize| region_of.get(&part_of[i]).copied().unwrap_or(0);
    let last = region_of.values().copied().max().unwrap_or(0);
    let mains = (0..=last).map(|r| (0..pins).filter(|&i| region(i) == r).max_by_key(|&i| (sizes[&part_of[i]], usize::MAX - i)));
    let mains: Vec<Option<usize>> = mains.collect();
    let kept = islands.kept.iter().enumerate().filter(|k| *k.1).map(|(i, _)| first_island + i);
    let open = (0..pins).chain(kept).filter_map(|i| {
        let main = mains[region(i) as usize]?;
        let is_open = part_of[i] != part_of[main] && !but.contains(&(part_of[i] as u32, part_of[main] as u32));
        is_open.then_some((i, main))
    });
    open.min_by_key(|&(i, _)| (sizes.get(&part_of[i]).copied().unwrap_or(u64::MAX), i))
}

/// A piece of a wire.
#[derive(Clone, Debug)]
pub enum Run {
    Track { layer: usize, thin: bool, points: Vec<Vec2> },
    Via { at: Vec2, kind: u8 },
}

/// Leaves out points on straight lines, and points that repeat.
pub fn straightened(points: Vec<Vec2>) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(points.len());
    for p in points {
        if out.last() == Some(&p) {
            continue;
        }
        if let [.., a, b] = out[..] {
            let (d, e) = (b - a, p - b);
            if d.cross(e).abs() <= 1.0 * d.length().max(e.length()) && d.dot(e) > 0.0 {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// Finds where tracks can end on a piece of a track, a via or an area that is already there, and
/// whether that is a bit off its copper.
fn copper_ports(maps: &Maps, neck: &[u32], layer: usize, net: u32, part: &Part, out: &mut Vec<(bool, Port, Landing)>) {
    let grid = &maps.grid;
    let near = 1.5 * grid.step;
    let [x0, y0, x1, y1] = grid.around(&part.bounds(), near);
    for i in (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)) {
        let node = layer * grid.sheet + i;
        let owner = neck[i] & BLOCKED;
        if owner != FREE && owner != net {
            continue;
        }
        let at = maps.place(layer, i);
        let off = part.distance(at, near);
        let to = match part {
            _ if off <= 0.0 => at,
            Part::Bar { a, b, .. } if off < near => closest(at, *a, *b),
            _ => continue,
        };
        out.push((off > 0.0, Port { node: node as u32, cost: 0.0, side: false, leaves: Port::ANY }, Landing { at: to, is_thin: true, gate: 0 }));
    }
}

/// What steps across, down and diagonally on a layer cost if one way is better than the other.
fn by_way(cost: f32, other_way: f32, is_across: bool) -> [f32; 3] {
    let diagonal = cost * (1.0 + other_way) / 2.0;
    if is_across { [cost, cost * other_way, diagonal] } else { [cost * other_way, cost, diagonal] }
}

/// The same for a layer where a person wants most tracks to run in one way.
fn wished_way(task: &Task, layer: usize) -> Option<[f32; 3]> {
    const OTHER_WAY: f32 = 4.0;
    let way = task.plan.ways.get(layer).copied().flatten()?;
    Some(by_way(task.prices[layer], OTHER_WAY, way == crate::wishes::Way::Across))
}

/// Finds the points of the grid where tracks can end on a pin.
fn entry(task: &Task, maps: &Maps, world: &World<'_>, leads: &Leads, pin: usize) -> Entry {
    let p = &task.pins[pin];
    let grid = &maps.grid;
    let net = &task.nets[p.net as usize];
    if net.pins.len() < 2 {
        return Entry::default();
    }
    let (wide_map, neck_map) = maps.of_net[p.net as usize];
    let halves_on = |layer: usize| [wide_map, neck_map].map(|m| maps.tracks[m as usize].half[layer]);
    let neck_on = |layer: usize| maps.on(neck_map as usize, layer);
    if !p.gates.is_empty() {
        let mut out = Entry::default();
        for (k, g) in p.gates.iter().enumerate() {
            let lead = leads.get(&(pin as u32, k as u32));
            if g.is_open() && lead.is_none() {
                continue;
            }
            let cost = g.cost() + lead.map_or(0.0, |l| l.more);
            let [x0, y0, x1, y1] = grid.around(&ecad_geom::Rect::of([g.at.round()]), 2.0 * grid.step);
            for i in (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)) {
                let node = g.layer * grid.sheet + i;
                let at = maps.place(g.layer, i);
                let is_free = neck_on(g.layer)[i] & BLOCKED == FREE && (at - g.at).dot(g.way) > -0.3 * grid.step;
                if is_free && world.fits(&Piece { net: p.net, layers: 1 << g.layer, a: at, b: g.at, half: halves_on(g.layer)[0], drill: 0.0 }) {
                    out.ports.push(Port { node: node as u32, cost: (((at - g.at).length() + cost) / grid.step) as f32, side: g.side(), leaves: Port::along(g.way) });
                    out.landings.push(Landing { at: g.at, is_thin: false, gate: k as u32 });
                }
            }
        }
        return out;
    }
    let mut ports = Vec::new();
    for layer in 0..grid.layers {
        let Some(solid) = p.on(layer) else { continue };
        let neck = neck_on(layer);
        if net.barred >> layer & 1 == 1 {
            // No tracks, but a via in the pad leads to the other layers.
            if p.takes_vias && !net.no_vias {
                let [x0, y0, x1, y1] = grid.around(&solid.bounds, grid.step);
                let points = (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)).filter(|&i| maps.is_in_pad(i));
                for i in points {
                    let at = maps.place(layer, i);
                    if neck[i] & BLOCKED == p.net && solid.distance(at, 1.0) == 0.0 {
                        ports.push((Port { node: (layer * grid.sheet + i) as u32, cost: 0.0, side: false, leaves: Port::ANY }, Landing { at, is_thin: false, gate: 0 }));
                    }
                }
            }
            continue;
        }
        let halves = halves_on(layer);
        // Larger pads can be entered anywhere.
        let is_small = p.is_pad && p.width < 4.0 * halves[0];
        let fits = |a: Vec2, b: Vec2| {
            let piece = |half: f64| Piece { net: p.net, layers: 1 << layer, a, b, half, drill: 0.0 };
            halves.iter().position(|&half| world.fits(&piece(half)))
        };
        let mut near = Vec::new();
        if !p.is_pad {
            for part in &solid.parts {
                copper_ports(maps, neck, layer, p.net, part, &mut near);
            }
            near.sort_by_key(|n| (n.1.node, n.0));
            near.dedup_by_key(|n| n.1.node);
            // The end of a line of a pair can be close to the other line, or to those of another pair.
            near.retain_mut(|(is_outside, port, landing)| !*is_outside || {
                let fit = fits(maps.place(layer, port.node as usize % grid.sheet), landing.at);
                landing.is_thin |= fit == Some(1) && halves[1] < halves[0];
                fit.is_some()
            });
            let inside = near.iter().any(|n| !n.0);
            ports.extend(near.into_iter().filter(|n| !n.0 || !inside).map(|n| (n.1, n.2)));
            continue;
        }
        let mut points = Vec::new();
        for b in &solid.boxes {
            let [x0, y0, x1, y1] = grid.around(b, 2.0 * grid.step);
            points.extend((y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)));
        }
        if solid.boxes.len() > 1 {
            points.sort_unstable();
            points.dedup();
        }
        for i in points {
            let node = layer * grid.sheet + i;
            let owner = neck[i] & BLOCKED;
            if owner != FREE && owner != p.net {
                continue;
            }
            let at = maps.place(layer, i);
            let off = solid.distance(at, 2.0 * grid.step);
            if off > 2.0 * grid.step {
                continue;
            }
            // To the middle if possible, or else a bit into the pad.
            let toward = p.center - at;
            let far = toward.length();
            let into = |by: f64| if far > by { at + toward.scaled(by / far) } else { p.center };
            let mut places = vec![into(off + 0.5 * grid.step), into(off + 1_000.0)];
            if is_small {
                // Not further into long ones: two tracks that come from both ends of neighbours that
                // are very close would be too close to each other in the middle.
                places.insert(0, p.middle.map_or(p.center, |m| m.closest(at)));
            }
            if off <= 0.0 {
                if !is_small {
                    places = vec![into(2.0 * halves[0])];
                }
                places.push(at);
            }
            let landing = places.into_iter().filter(|&q| solid.distance(q, 1.0) <= 0.0).find_map(|q| {
                // Tracks do not get wider than the pad inside of it.
                let is_thin = q != at && fits(at, q)? == 1 || p.width < 2.0 * halves[0];
                let is_thin = is_thin && halves[1] < halves[0];
                Some(Landing { at: q, is_thin, gate: 0 })
            });
            let Some(landing) = landing else { continue };
            near.push((off > 0.0, Port { node: node as u32, cost: (far / grid.step) as f32, side: false, leaves: Port::ANY }, landing));
        }
        let inside = near.iter().any(|n| !n.0);
        ports.extend(near.into_iter().filter(|n| !n.0 || !inside).map(|n| (n.1, n.2)));
    }
    let (ports, landings) = ports.into_iter().unzip();
    Entry { ports, landings }
}

/// How much memory is in use, in gigabytes, where the system says so.
fn memory() -> f64 {
    let pages = std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split(' ').nth(1)?.parse::<f64>().ok());
    pages.unwrap_or(0.0) * 4096e-9
}
