//! Routes whole boards by itself.
//!
//! All nets are planned at once on a fine grid. They may cross at first, and each round makes that
//! more expensive, until every net has a way of its own. Then the tracks are pulled tight, with the
//! exact distances that the design rules ask for. What could not be connected is said, with its
//! place, and nothing is left too close to anything else.
//!
//! There is nothing to set up: widths, distances, vias and planes come from the board and its rules.
//!
//! ```no_run
//! # let mut board = ecad_board::Board::open("board.kicad_pcb".as_ref()).unwrap();
//! let rules = ecad_rules::Rules::load(&board, &ecad_shape::Places::new(&board));
//! let compute = ecad_compute::Compute::new(Default::default());
//! let found = ecad_autoroute::route(&board, &rules, &compute, &Default::default());
//! found.copper.add_to(&mut board).unwrap();
//! println!("{} of {} connections are open", found.open.len(), found.wanted);
//! ```

mod areas;
pub mod balls;
pub mod grid;
pub mod bridge;
pub mod chain;
pub mod current;
mod cut;
mod ends;
pub mod cuts;
pub mod exits;
pub mod guide;
pub mod joined;
pub mod layers;
pub mod own;
mod laid;
pub mod leads;
pub mod pairs;
mod parts;
pub mod short;
mod shut;
pub mod plane;
mod pocket;
pub mod price;
pub mod quiet;
pub mod polish;
mod real;
pub mod route;
pub mod search;
pub mod shadow;
pub mod solid;
pub mod split;
pub mod stitch;
pub mod task;
pub mod tidy;
pub mod widen;
pub mod wishes;
pub mod world;

use ecad_board::{Board, Edit, EditError, Layer, NetId, ViaKind};
use ecad_compute::{Compute, Watch};
use ecad_geom::{Nm, Pt, Vec2, format_mm};
use ecad_rules::Rules;
use ecad_sexpr::NodeId;
use ecad_shape::Places;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use crate::pairs::Link;
use crate::route::{Effort, Router};
use crate::task::{Task, ViaSize};
use crate::wishes::{Before, Wishes};

/// What came out of routing a board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Keeps all the rules, also if the work was stopped early.
    pub copper: Copper,
    pub open: Vec<Open>,
    /// How many connections there were to make.
    pub wanted: u32,
    /// What a person should know about the wishes, such as names that do not exist.
    pub notes: Vec<String>,
    /// Whether [`route_soon`] stopped looking for ways that may be there.
    pub is_cut_short: bool,
    /// How many of the vias join the ground areas of several layers. They are the last ones.
    pub ground_vias: usize,
    /// Where vias end inside the board because something had no way otherwise.
    pub short_vias: Vec<short::Gain>,
}

impl Outcome {
    /// Less is better. Vias that end inside the board make it dearer.
    fn rank(&self) -> (usize, usize) {
        (self.open.len(), self.short_vias.iter().map(|g| g.vias).sum())
    }

    /// Whether no other try can be better. What only had a way by a via that ends inside the board may have another
    /// one with other prices, unless it was one of those that are `hopeless` with plain vias.
    fn is_done(&self, hopeless: usize) -> bool {
        self.open.len() + self.short_vias.iter().map(|g| g.connections as usize).sum::<usize>() <= hopeless
    }
}

/// A connection that could not be made: the two places that are closest to each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Open {
    pub net: NetId,
    pub from: Pt,
    pub to: Pt,
    pub why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Parts, holes, edges or tracks that were there before leave no room.
    NoRoom,
    /// There is no way that keeps a gap this wide to some other net, which the rules ask for. It is
    /// never made smaller.
    Apart(Nm),
    /// A rule or a wish allows no tracks or vias where they would have to be.
    Forbidden,
    /// No way was found next to the other nets.
    Crowded,
}

impl Open {
    /// Whether it cannot be made whatever happens to the other nets.
    pub fn is_impossible(&self) -> bool {
        self.why != Why::Crowded
    }
}

/// Makes the connections that a board still needs. Tracks that are there already stay as they are,
/// so take them off with [`strip`] to route a board from the start.
///
/// `watch` counts connections. If it is stopped, this gives what is good so far. Wishes that the board's
/// project holds are kept.
pub fn route(board: &Board, rules: &Rules, compute: &Compute, watch: &Watch) -> Outcome {
    let (wishes, wrong) = Wishes::of(board);
    let mut out = route_as_wished(board, rules, &wishes, compute, watch);
    out.notes.splice(0..0, wrong);
    out
}

/// The same with these wishes only. To see what they cost, compare with what comes out
/// [without them](Wishes::without_shapes).
pub fn route_as_wished(board: &Board, rules: &Rules, wishes: &Wishes, compute: &Compute, watch: &Watch) -> Outcome {
    route_plans(board, rules, wishes, compute, watch, false)
}

/// The same, but it soon stops looking for the last connections on boards with gaps through all layers,
/// where a net often has no way at all and each try takes long. Good for a first look at several layouts.
pub fn route_soon(board: &Board, rules: &Rules, wishes: &Wishes, compute: &Compute, watch: &Watch) -> Outcome {
    route_plans(board, rules, wishes, compute, watch, true)
}

fn route_plans(board: &Board, rules: &Rules, wishes: &Wishes, compute: &Compute, watch: &Watch, is_short: bool) -> Outcome {
    compute.pool.install(|| {
        let (plans, notes) = wishes.plans(board, rules);
        let mut out = Outcome { notes, ..Outcome::default() };
        let whole = board;
        let mut board = Cow::Borrowed(board);
        let count = plans.len();
        for (i, plan) in plans.into_iter().enumerate() {
            let plan = Arc::new(plan);
            let mut task = Task::planned(&board, rules, &Places::new(&board), plan.clone());
            if task.layers.is_empty() || task.pins.is_empty() {
                break;
            }
            if i == 0 && let Some((with, again, first)) = with_first_ways(&board, &task, rules) {
                board = Cow::Owned(with);
                task = again;
                out.copper = first;
            }
            let is_short = is_short && task.nets.iter().zip(0..).any(|(n, i)| n.pins.len() > 1 && task.widest_gap(i) >= task.plan.through());
            let found = route_with(task, &board, rules, watch, false, is_short);
            out.is_cut_short |= found.is_cut_short;
            out.wanted += found.wanted;
            if i + 1 < count {
                // What is still open is tried again with all others.
                out.wanted -= found.open.len() as u32;
                if found.copper.add_to(board.to_mut()).is_err() {
                    break;
                }
            }
            out.copper.tracks.extend(found.copper.tracks);
            out.copper.vias.extend(found.copper.vias);
            out.short_vias.extend(found.short_vias);
            out.open = found.open;
            if i + 1 == count && out.wanted > 0 {
                stitch::add_ground_vias(whole, rules, &plan, watch, &mut out);
            }
        }
        out
    })
}

/// A board and its task with the [first vias](stitch::first_ways_down) of pads that need several, and these.
pub fn with_first_ways(board: &Board, task: &Task, rules: &Rules) -> Option<(Board, Task, Copper)> {
    let first = stitch::first_ways_down(board, task, rules);
    let mut with = board.clone();
    if first.vias.is_empty() || first.add_to(&mut with).is_err() {
        return None;
    }
    let task = Task::planned(&with, rules, &Places::new(&with), task.plan.clone());
    Some((with, task, first))
}

/// Vias between the ground areas of all layers of a board that is routed already, unless its project
/// says that nobody wants them. [`route`] lays them by itself if it has anything to connect.
pub fn ground_vias(board: &Board, rules: &Rules, compute: &Compute, watch: &Watch) -> Copper {
    compute.pool.install(|| {
        let plan = Wishes::of(board).0.plans(board, rules).0.pop().unwrap_or_default();
        let mut out = Outcome::default();
        stitch::add_ground_vias(board, rules, &Arc::new(plan), watch, &mut out);
        out.copper
    })
}

/// Does a task that was made of a board. `log` tells on the way what is going on.
pub fn route_task(task: Task, board: &Board, rules: &Rules, watch: &Watch, log: bool) -> Outcome {
    route_with(task, board, rules, watch, log, false)
}

fn route_with(task: Task, board: &Board, rules: &Rules, watch: &Watch, log: bool, is_short: bool) -> Outcome {
    const COUNT: usize = task::VIA_PRICES.len();
    const FEW: usize = 5;
    let trial = Trial { task: &task, board, rules, log };
    let effort = Arc::new(Effort::new(is_short));
    // On full boards much depends on what goes first. Another price leads to another order.
    let is_last = effort.is_over();
    let (mut best, mut is_done) = trial.run(0, is_last, watch, &effort);
    // Where this many have no room, no order connects all, and the last price has to do.
    let crowded = best.open.iter().filter(|o| !o.is_impossible()).count();
    let is_far_too_full = crowded > FEW.max(best.wanted as usize / 12);
    let mut take = |found: Vec<(Outcome, bool)>| {
        for (out, _) in &found {
            if out.rank() < best.rank() {
                best = out.clone();
            }
        }
        found.iter().any(|f| f.1)
    };
    if !is_done && !is_last {
        if !effort.is_over() && !is_far_too_full {
            is_done = take(trial.run_some(1..COUNT - 1, watch, &effort));
        }
        if !is_done {
            is_done = take(vec![trial.run(COUNT - 1, true, watch, &effort)]);
        }
    }
    best.is_cut_short = is_short && !is_done;
    find_reasons(&task, &mut best.open, watch);
    cut::at_areas(&task, board, rules, &mut best.copper);
    best
}

/// A board that is routed with one price for vias after the other.
#[derive(Clone, Copy)]
struct Trial<'a> {
    task: &'a Task,
    board: &'a Board,
    rules: &'a Rules,
    log: bool,
}

impl Trial<'_> {
    /// Takes one of the prices, and says whether all is connected that can be.
    fn run(self, i: usize, is_last: bool, watch: &Watch, effort: &Arc<Effort>) -> (Outcome, bool) {
        let Trial { task, board, rules, log } = self;
        let via_price = task::VIA_PRICES[i];
        // A wished price is changed by as much.
        let via_price = task.plan.via_price.map_or(via_price, |p| p * via_price / task::VIA_PRICES[0]);
        let mut task = Task { via_price, ..task.clone() };
        if i > 0 {
            task.make_tight();
        }
        effort.is_repeated.store(!is_last, Relaxed);
        let (out, hopeless) = with_pairs(task, board, rules, watch, log, effort, is_last).unwrap_or_else(|task| {
            let mut router = Router::new(&task, task.grid_step(), watch);
            (router.log, router.effort) = (log, effort.clone());
            router.run();
            let hopeless = router.hopeless() as usize;
            (outcome(&mut router, board, rules), hopeless)
        });
        // On a large board other prices take many minutes, and seldom save all vias that end inside it.
        let is_enough = out.wanted > laid::LARGE && out.open.len() <= hopeless;
        let is_done = out.is_done(hopeless) || is_enough || watch.is_late();
        (out, is_done)
    }

    /// Takes several prices, each on a core of its own, and gives what came out up to the first one that connects
    /// all. That is the same as one after the other. A single router has little use for more cores.
    fn run_some(self, which: Range<usize>, watch: &Watch, effort: &Arc<Effort>) -> Vec<(Outcome, bool)> {
        let one = |i: usize, watch: &Watch| self.run(i, false, watch, &Arc::new(effort.copy()));
        let cores = if watch.is_in_race() { 1 } else { rayon::current_num_threads().min(which.len()) };
        if cores == 1 || self.task.is_huge() {
            let mut out = Vec::new();
            for i in which {
                out.push(one(i, watch));
                if out.last().is_some_and(|o| o.1) {
                    break;
                }
            }
            return out;
        }
        let watches: Vec<Watch> = which.clone().map(|_| watch.quiet_part()).collect();
        let found: Vec<OnceLock<(Outcome, bool)>> = which.clone().map(|_| OnceLock::new()).collect();
        let next = AtomicUsize::new(0);
        let work = || {
            // Cores that wait for each other's work would take a whole router in between.
            let Ok(own) = rayon::ThreadPoolBuilder::new().num_threads(1).build() else { return };
            while let Some(k) = Some(next.fetch_add(1, Relaxed)).filter(|&k| k < watches.len()) {
                if watches[k].is_stopped() {
                    continue;
                }
                let out = own.install(|| one(which.start + k, &watches[k]));
                if out.1 {
                    watches[k + 1..].iter().for_each(Watch::stop);
                }
                let _ = found[k].set(out);
            }
        };
        std::thread::scope(|s| (0..cores).for_each(|_| drop(s.spawn(work))));
        let mut out = Vec::new();
        for (found, own) in found.into_iter().zip(&watches) {
            let Some(found) = found.into_inner() else { break };
            watch.took(own.steps());
            out.push(found);
            if out.last().is_some_and(|o| o.1) {
                break;
            }
        }
        out
    }
}

/// Finds out which connections cannot be made only because of rules for areas or wide gaps.
fn find_reasons(task: &Task, open: &mut [Open], watch: &Watch) {
    let is_ruled = |o: &Open| o.why == Why::NoRoom && task.has_rules_for_areas(o.net.0);
    let ruled: BTreeSet<u32> = open.iter().filter(|o| is_ruled(o)).map(|o| o.net.0).collect();
    if !ruled.is_empty() && !watch.is_late() {
        let free = task.without_rules_for_areas();
        let found = Router::new(&free, free.grid_step(), watch).can_connect(&ruled.into_iter().collect::<Vec<_>>());
        open.iter_mut().filter(|o| is_ruled(o) && found.contains(&o.net.0)).for_each(|o| o.why = Why::Forbidden);
    }
    let is_near = |o: &Open| o.why == Why::NoRoom && task.widest_gap(o.net.0) >= task.plan.through();
    let nets: BTreeSet<u32> = open.iter().filter(|o| is_near(o)).map(|o| o.net.0).collect();
    if nets.is_empty() || watch.is_late() {
        return;
    }
    let loose = task.without_wide_gaps();
    let mut router = Router::new(&loose, loose.grid_step(), watch);
    let nets: Vec<u32> = nets.into_iter().collect();
    let found: BTreeSet<u32> = router.can_connect(&nets).into_iter().collect();
    for o in open.iter_mut().filter(|o| is_near(o) && found.contains(&o.net.0)) {
        o.why = Why::Apart(task.widest_gap(o.net.0) as Nm / 1_000 * 1_000);
    }
}

/// Routes pairs side by side along with all others, and then the rest again around their lines.
/// Also says how many connections cannot be made whatever it does. If `gives_up`, also fast pairs
/// that are in the way are routed like other nets. Gives the task back if there are none.
fn with_pairs(mut task: Task, board: &Board, rules: &Rules, watch: &Watch, log: bool, effort: &Arc<Effort>, gives_up: bool) -> Result<(Outcome, usize), Box<Task>> {
    /// So many times pairs may go elsewhere without fewer open connections. On a large board one such time takes minutes.
    const IN_VAIN: usize = 6;
    if task.pairs.is_empty() {
        return Err(Box::new(task));
    }
    let mut links = task.join_pairs();
    let (via_price, plan) = (task.via_price, task.plan.clone());
    let again = || Task { via_price, ..Task::planned(board, rules, &Places::new(board), plan.clone()) };
    let (mut slim, whole, mut apart) = (again(), again(), again());
    // Thinner lines may fit where these do not. Where pads leave no room to begin with, that is known before anything is planned.
    let has_link = |links: &[Link], p: usize| links.iter().any(|l| l.pair == p);
    let thin: Vec<usize> = (0..task.pairs.len()).filter(|&p| !has_link(&links, p) && slim.pairs[p].slim()).collect();
    if !thin.is_empty() {
        thin.iter().for_each(|&p| _ = apart.pairs[p].slim());
        task = std::mem::replace(&mut slim, again());
        thin.iter().for_each(|&p| _ = slim.pairs[p].slim());
        links = task.join_pairs();
    }
    if links.is_empty() {
        return Err(Box::new(whole));
    }
    // The same grid for all, so that ways can stay.
    let mut router = Router::new(&task, whole.grid_step(), watch);
    (router.log, router.effort) = (log, effort.clone());
    let nets = |links: &[Link]| links.iter().map(|l| l.net).collect::<Vec<u32>>();
    // Where there is no place for both lines side by side, each is planned by itself, or nobody knows that they
    // need room, too.
    let without = router.plan(&nets(&links));
    // A pair with another link that works stays one.
    let pairs = |is_without: bool| links.iter().filter(|l| without.contains(&l.net) == is_without).map(|l| l.pair).collect::<BTreeSet<usize>>();
    let lost: Vec<usize> = pairs(true).difference(&pairs(false)).copied().collect();
    if !lost.is_empty() {
        router.say(|| format!("{} of {} pairs have no way at all", lost.len(), router.task.pairs.len()));
        for p in lost {
            (apart.pairs[p].is_apart, slim.pairs[p].is_apart) = (true, true);
        }
        links = apart.join_pairs();
        if links.is_empty() {
            return Err(Box::new(whole));
        }
        router = Router::after(&router, &apart, watch);
        router.plan(&nets(&links));
    }
    if !thin.is_empty() {
        router.say(|| format!("{} pairs have thinner lines from the start", thin.len()));
    }
    router.go_on_planning(&nets(&links));
    // Some may have more room with thinner lines.
    let lost: BTreeSet<usize> = links.iter().filter(|l| router.missing_of(l.net) > 0).map(|l| l.pair).collect();
    let lost = lost.into_iter().filter(|&p| slim.pairs[p].slim()).count();
    if lost > 0 {
        router.say(|| format!("{lost} pairs need thinner lines"));
        links = slim.join_pairs();
        let mut second = Router::after(&router, &slim, watch);
        second.plan_from(router, &nets(&links));
        router = second;
    }
    if router.is_stopped() {
        // What was planned for the other nets is better than nothing.
        let mut plain = Router::after(&router, &whole, watch);
        plain.run_from(router);
        return Ok((outcome(&mut plain, board, rules), 0));
    }
    router.improve_plan(&nets(&links));
    // What cannot be connected even if nothing else is in the way.
    let hopeless = router.hopeless() as usize;
    // Pairs that only should lie together are not worth a long way around.
    let (near, far) = links.into_iter().partition::<Vec<Link>, _>(|l| router.task.pairs[l.pair].is_fast || !router.has_detour(l.net));
    links = near;
    if !far.is_empty() {
        router.say(|| format!("{} pairs would have to go a long way around", far.len()));
        far.iter().for_each(|l| router.clear(l.net));
    }
    links.retain(|l| {
        let is_worth_it = laid::make_longer(&mut router, l);
        if !is_worth_it {
            router.say(|| format!("pair {:?} would lie together for a moment only", router.task.pairs[l.pair].nets));
            router.clear(l.net);
        }
        is_worth_it
    });
    router.goes_less_deep = false;
    let mut made = laid::lay(&mut router, &links);
    let mut best: Option<Outcome> = None;
    let mut better = |out: Outcome| {
        if best.as_ref().is_none_or(|b| out.rank() < b.rank()) {
            best = Some(out);
        }
    };
    let (mut kept, mut last): (Option<laid::Kept>, _) = (None, None);
    // Vias that end inside the board only come once other places for the pairs do not help any more.
    let mut in_vain = (usize::MAX, 0);
    while !made.is_empty() {
        let missing = kept.as_ref().map_or(usize::MAX, |k| k.missing);
        in_vain = if missing < in_vain.0 { (missing, 0) } else { (in_vain.0, in_vain.1 + 1) };
        router.goes_less_deep |= in_vain.1 >= if router.wanted > laid::LARGE { 1 } else { IN_VAIN };
        let Some(out) = laid::around(&router, &made, board, rules, hopeless, &mut kept, &mut last) else { break };
        let out = match out {
            Ok(out) => out,
            Err(stuck) if laid::elsewhere(&mut router, &mut made, &stuck) => continue,
            Err(_) => break,
        };
        let open = out.open.clone();
        better(out);
        if watch.is_late()
            && let Some(kept) = kept.take_if(|k| k.missing < open.len())
        {
            router.say(|| format!("{} were missing before, which is better", kept.missing));
            laid::finish(&router, kept, board, rules).into_iter().for_each(&mut better);
        }
        if open.len() <= hopeless || watch.is_late() {
            return Ok((best.unwrap(), hopeless));
        }
        for o in &open {
            router.say(|| format!("open: net {} {} from {:?} to {:?} {:?}", o.net.0, board.nets[o.net.0 as usize], o.from, o.to, o.why));
        }
        let stuck: Vec<laid::Stuck> = open.iter().map(|o| laid::Stuck { net: o.net.0, from: o.from.vec(), to: o.to.vec(), is_missing: true, shut_by: Vec::new() }).collect();
        if laid::elsewhere(&mut router, &mut made, &stuck) {
            continue;
        }
        if !router.goes_less_deep && !task.shorts.is_empty() && !router.is_full() && !watch.is_late() {
            router.goes_less_deep = true;
            continue;
        }
        // Without the pairs that are closest, there may be room. Slow ones are never worth an open
        // connection.
        let before = made.len();
        for o in &open {
            let gives_way = |i: &usize| gives_up || !router.task.pairs[made[*i].link.pair].is_fast;
            let near = (0..made.len()).filter(gives_way).map(|i| (made[i].nearest(o.from.vec(), o.to.vec()).0, i)).min_by(|a, b| a.partial_cmp(b).unwrap());
            if let Some((_, i)) = near.filter(|n| n.0 < laid::NEAR) {
                made.remove(i);
            }
        }
        if made.len() == before {
            if gives_up {
                break;
            }
            return Ok((best.unwrap(), hopeless));
        }
        router.say(|| format!("{} are open, {} pairs less", open.len(), before - made.len()));
    }
    let mut plain = Router::after(&router, &whole, watch);
    plain.run_from(router);
    better(outcome(&mut plain, board, rules));
    Ok((best.unwrap(), hopeless))
}

fn outcome(router: &mut Router<'_>, board: &Board, rules: &Rules) -> Outcome {
    router.go_less_deep();
    let (tidy, gaps) = tidy::finish(router, |router, tidy| real::look(router, tidy, board, rules));
    let mut open = Vec::new();
    let mut by_net: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    router.nets().into_iter().for_each(|n| by_net.entry(router.task.on_board(n)).or_default().push(n));
    for (net, parts) in by_net {
        let of_router = parts.into_iter().flat_map(|n| router.open(n));
        let of_router = of_router.map(|o| {
            let why = if o.is_forbidden { Why::Forbidden } else if o.is_impossible { Why::NoRoom } else { Why::Crowded };
            Open { net: NetId(net), from: o.from.round(), to: o.to.round(), why }
        });
        let of_router: Vec<Open> = of_router.collect();
        // The router knows why something is open, but only has an estimate of the planes.
        let real = gaps.as_ref().filter(|_| !router.task.plan.is_for_parts()).map(|gaps| {
            let own = gaps.iter().filter(|g| g.net == NetId(net));
            own.map(|g| Open { net: g.net, from: g.ends[0].at, to: g.ends[1].at, why: Why::Crowded }).collect::<Vec<_>>()
        });
        open.extend(real.filter(|r| r.len() != of_router.len()).unwrap_or(of_router));
    }
    let copper = copper(&tidy, router.task);
    let mut short_vias: BTreeMap<NetId, usize> = BTreeMap::new();
    copper.vias.iter().filter(|v| v.short.is_some()).for_each(|v| *short_vias.entry(v.net).or_default() += 1);
    let by_short = if router.is_full() { BTreeMap::new() } else { router.by_short_vias() };
    let gain = |(net, vias): (NetId, usize)| short::Gain { net, vias, connections: by_short.get(&net.0).copied().unwrap_or(0) };
    let short_vias = short_vias.into_iter().map(gain).collect();
    Outcome { copper, open, wanted: router.wanted, short_vias, ..Outcome::default() }
}

/// Tracks and vias to add to a board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Copper {
    pub tracks: Vec<NewTrack>,
    pub vias: Vec<NewVia>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewTrack {
    pub a: Pt,
    pub b: Pt,
    pub width: Nm,
    pub layer: Layer,
    pub net: NetId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewVia {
    pub at: Pt,
    pub width: Nm,
    pub drill: Nm,
    pub net: NetId,
    /// The small pad that it stands in. Then its hole has to be filled and capped, or it takes the solder.
    pub in_pad: Option<NodeId>,
    /// The first and last layer that it joins, unless it goes through the whole board.
    pub short: Option<(Layer, Layer, ViaKind)>,
}

/// Takes all tracks and vias off a board that are not locked. What they tell about widths and vias
/// between areas belongs into [`Wishes::before`].
pub fn strip(board: &mut Board) -> Result<Before, EditError> {
    let nodes = loose_copper(board);
    let before = Before::of(board, &nodes.iter().copied().collect());
    board.edit("Remove tracks", |e| e.delete(&nodes))?;
    Ok(before)
}

/// The name of the areas that `ecad_finish` lays around the pads and tracks of supplies. They go with the tracks.
pub const SUPPLY_AREA: &str = "supply area";

/// The tracks and vias of a board that are not locked, and the areas that were laid around them.
pub fn loose_copper(board: &Board) -> Vec<NodeId> {
    let tracks = board.tracks.iter().filter(|t| !t.locked).map(|t| t.node);
    let vias = board.vias.iter().filter(|v| !v.locked).map(|v| v.node);
    let areas = board.zones.iter().filter(|z| z.name == SUPPLY_AREA && z.keepout.is_none()).map(|z| z.node);
    tracks.chain(vias).chain(areas).collect()
}

/// Older files cannot say that a hole is filled.
pub(crate) const KNOWS_FILLED: u32 = 20250228;

impl Copper {
    pub fn add_to(&self, board: &mut Board) -> Result<(), EditError> {
        let names = board.nets.clone();
        board.edit("Route", |e| self.store(e, &names))
    }

    /// Adds the copper as a part of a larger change. `names` are the nets of the board that was
    /// routed.
    pub fn store(&self, e: &mut Edit, names: &[String]) -> Result<(), EditError> {
        for t in &self.tracks {
            let at = |p: Pt| format!("{} {}", format_mm(p.x), format_mm(p.y));
            let (width, layer) = (format_mm(t.width), t.layer.name());
            let text = format!("(segment (start {}) (end {}) (width {width}) (layer \"{layer}\"))", at(t.a), at(t.b));
            let node = e.add(&text)?;
            e.set_net(node, &names[t.net.0 as usize])?;
        }
        // Laser holes on top of each other, and those in pads, are filled with copper.
        let mut lasers: HashMap<Pt, usize> = HashMap::new();
        let is_laser = |v: &NewVia| matches!(v.short, Some((_, _, ViaKind::Micro)));
        self.vias.iter().filter(|v| is_laser(v)).for_each(|v| *lasers.entry(v.at).or_default() += 1);
        let pads = e.board().footprints.iter().flat_map(|f| &f.pads);
        for p in pads.take(if lasers.is_empty() { 0 } else { usize::MAX }) {
            let size = p.stack.on(Layer::F_CU).size;
            let half = size.x.min(size.y) as f64 / 2.0;
            lasers.iter_mut().filter(|l| l.0.distance(p.position) <= half).for_each(|l| *l.1 += 1);
        }
        for v in &self.vias {
            let (x, y, size, drill) = (format_mm(v.at.x), format_mm(v.at.y), format_mm(v.width), format_mm(v.drill));
            const KNOWS_BURIED: u32 = 20251101;
            let is_filled = is_laser(v) && lasers[&v.at] > 1;
            let filled = match e.board().version >= KNOWS_FILLED {
                true if v.in_pad.is_some() => " (capping yes) (filling yes)",
                true if is_filled => " (filling yes)",
                _ => "",
            };
            let (top, bottom, kind) = v.short.unwrap_or((Layer::F_CU, Layer::B_CU, ViaKind::Through));
            let kind = match kind {
                ViaKind::Through => "",
                ViaKind::Micro => " micro",
                ViaKind::Buried if e.board().version >= KNOWS_BURIED => " buried",
                ViaKind::Blind | ViaKind::Buried => " blind",
            };
            let (top, bottom) = (top.name(), bottom.name());
            let text = format!("(via{kind} (at {x} {y}) (size {size}) (drill {drill}) (layers \"{top}\" \"{bottom}\"){filled})");
            let node = e.add(&text)?;
            e.set_net(node, &names[v.net.0 as usize])?;
        }
        Ok(())
    }

    fn add(&mut self, p: &world::Piece, task: &Task) {
        let (a, b, width) = (p.a.round(), p.b.round(), (2.0 * p.half).round() as Nm);
        if p.drill > 0.0 {
            self.vias.push(NewVia { at: a, width, drill: p.drill.round() as Nm, net: NetId(task.on_board(p.net)), in_pad: pad_around(task, p.net, p.a, 2.0 * p.half, p.drill), short: None });
        } else if a != b {
            self.tracks.push(NewTrack { a, b, width, layer: task.layers[p.layers.trailing_zeros() as usize], net: NetId(task.on_board(p.net)) });
        }
    }

    /// The nets that it is for.
    pub fn nets(&self) -> std::collections::HashSet<NetId> {
        self.tracks.iter().map(|t| t.net).chain(self.vias.iter().map(|v| v.net)).collect()
    }

    /// Millimetres of track.
    pub fn length(&self) -> f64 {
        self.tracks.iter().map(|t| t.a.distance(t.b)).sum::<f64>() / 1e6
    }
}

/// The small pad that a via stands in.
fn pad_around(task: &Task, net: u32, at: Vec2, width: f64, drill: f64) -> Option<NodeId> {
    let pins = task.nets[net as usize].pins.iter().map(|&p| &task.pins[p as usize]);
    pins.filter(|p| p.has_inside(at, ViaSize { width, drill })).find_map(|p| p.node)
}

/// The copper of a routed board.
pub(crate) fn copper(tidy: &tidy::Tidy<'_>, task: &task::Task) -> Copper {
    let mut out = Copper::default();
    for s in &tidy.strands {
        for p in s.points.windows(2) {
            let (a, b) = (p[0].round(), p[1].round());
            if a != b {
                let width = (2.0 * s.half).round() as Nm;
                out.tracks.push(NewTrack { a, b, width, layer: task.layers[s.layer], net: NetId(task.on_board(s.net)) });
            }
        }
    }
    for v in &tidy.vias {
        let short = (v.kind as usize).checked_sub(2).map(|k| &task.shorts[k]);
        let in_pad = if short.is_none() { pad_around(task, v.net, v.at, 2.0 * v.half, v.drill) } else { None };
        let via = |short| NewVia { at: v.at.round(), width: (2.0 * v.half).round() as Nm, drill: v.drill.round() as Nm, net: NetId(task.on_board(v.net)), in_pad, short };
        match short {
            Some(s) => out.vias.extend(s.holes().into_iter().map(|(a, b)| via(Some((task.layers[a], task.layers[b], s.kind))))),
            None => out.vias.push(via(None)),
        }
    }
    out
}
