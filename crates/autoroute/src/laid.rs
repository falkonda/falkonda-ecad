//! Pairs that have their lines, and how the rest of a board gets around them and to their ends.

use crate::pairs::{Gate, Link, SHORTEST};
use crate::parts::Line;
use crate::route::{NetRoute, Router, Ways};
use crate::split::{self, Lines};
use crate::task::Task;
use crate::tidy::{self, Tidy};
use crate::solid::{closest, point_to_side};
use crate::world::Piece;
use crate::{Copper, NewTrack, Outcome, outcome, solid};
use ecad_board::Board;
use ecad_geom::Vec2;
use ecad_rules::Rules;
use ecad_shape::Places;
use std::collections::{BTreeMap, HashSet};

/// A pair that has its lines.
#[derive(Clone)]
pub struct Laid {
    pub link: Link,
    pub lines: Lines,
    gates: [Gate; 2],
    /// Whether other tracks may join its lines only at their ends, so that they are used as a whole.
    is_whole: bool,
    /// How often it already looked for another place to start.
    tries: usize,
}

/// A connection that has no good way because of the pairs.
pub struct Stuck {
    pub net: u32,
    pub from: Vec2,
    pub to: Vec2,
    /// Or its way is only long.
    pub is_missing: bool,
    /// The places in the list of pairs of those that shut one of its ends in, the worst first.
    pub shut_by: Vec<usize>,
}

/// Ways around laid pairs that nothing crosses, though some are still missing. If it has to stop while pairs
/// move for these, this is better than what a try gives that was cut short.
pub struct Kept {
    pub missing: usize,
    made: Vec<Laid>,
    routes: Vec<NetRoute>,
}

/// The board with the lines of pairs on it.
struct Base {
    paired: Board,
    task: Task,
    lines: Copper,
}

/// How often a pair makes way for others or looks for a better place to start.
const TRIES: usize = 2;
/// If a place to start is bad, others so close to it are too, in nanometres.
const ALIKE: f64 = 1_000_000.0;
/// Boards with more connections are large.
pub const LARGE: u32 = 1_000;
/// Pairs further away from an open connection are not to blame, in nanometres.
pub const NEAR: f64 = 3_000_000.0;

/// Makes lines of all pairs that were routed.
pub fn lay(router: &mut Router<'_>, links: &[Link]) -> Vec<Laid> {
    let nets: Vec<u32> = links.iter().map(|l| l.net).collect();
    if std::env::var_os("SHOWJOIN").is_some() { for l in links {
        let sheet = router.maps.grid.sheet;
        let at = |n: u32| { let p = router.maps.place(n as usize / sheet, n as usize % sheet); (n as usize / sheet, (p.x / 1e4).round() / 100.0, (p.y / 1e4).round() / 100.0) };
        for w in &router.routes[l.net as usize].wires {
            let turns: Vec<_> = w.nodes.windows(2).filter(|s| s[0] as usize / sheet != s[1] as usize / sheet).map(|s| (at(s[0]), at(s[1]).0)).collect();
            eprintln!("  planned {:?}: {:?} {turns:?} {:?}", router.task.pairs[l.pair].nets, w.nodes.first().map(|&n| at(n)), w.nodes.last().map(|&n| at(n)));
        }
        router.show_gates(l.net);
        for g in router.gates_of(&router.routes[l.net as usize].wires) { eprintln!("   gate layer {} at {:?} way {:?} open {} rest {}", g.layer, g.at, g.way, g.is_open(), g.rest); }
    } }
    let mut tidy = tidy::drawn(router, &nets);
    let made = split::split(router, &mut tidy, links);
    router.say(|| format!("{} of {} pairs lie side by side", made.len(), links.len()));
    made.into_iter().filter_map(|(link, lines)| Laid::new(router, link, lines)).collect()
}

impl Laid {
    fn new(router: &Router<'_>, link: Link, lines: Lines) -> Option<Laid> {
        let gates: Vec<Gate> = router.gates_of(&router.routes[link.net as usize].wires).cloned().collect();
        router.say(|| {
            let place = |g: &Gate| format!("{:?} ({:.2}, {:.2}){}", router.task.layers[g.layer], g.at.x / 1e6, g.at.y / 1e6, if g.is_open() { " open" } else { "" });
            format!("pair {:?}: {}", router.task.pairs[link.pair].nets, gates.iter().map(place).collect::<Vec<_>>().join(" to "))
        });
        let gates = gates.try_into().ok()?;
        Some(Laid { link, lines, gates, is_whole: true, tries: 0 })
    }

    /// Whether tracks still have to come to its ends, and may join it only there.
    fn is_shut(&self) -> bool {
        self.is_whole && self.gates.iter().any(|g| g.is_open())
    }

    /// How far its lines are from the ends of a connection, and the piece that is nearest. What shuts one in is at
    /// an end. Pairs somewhere between two ends that are far apart can be passed.
    pub fn nearest(&self, from: Vec2, to: Vec2) -> (f64, Option<Piece>) {
        let far = |p: &Piece| point_to_side(from, p.a, p.b).min(point_to_side(to, p.a, p.b));
        let all = self.lines.iter().flatten().map(|p| (far(p), Some(*p)));
        all.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f64::INFINITY, None))
    }

    /// Its lines, cut where other tracks may not join them any more.
    fn cut(&self, task: &Task) -> [Line; 2] {
        [0, 1].map(|i| {
            let net = task.pairs[self.link.pair].nets[i];
            let class = task.nets[net as usize].class;
            let mut rest = self.lines[i].clone();
            let ends = self.gates.each_ref().map(|g| {
                // A track that ends there keeps clear of what comes after it.
                let clear = task.between[class][class].track + task.classes[class].width[g.layer] / 2.0 + 1_000.0;
                if self.is_shut() && g.is_open() { split::cut_end(&mut rest, g, clear) } else { Vec::new() }
            });
            Line { net, pads: self.gates.each_ref().map(|g| g.pads[i]), ends, rest }
        })
    }
}

/// Where lines only come together for a moment because one of them ends at an open gate close to the other
/// gate, looks for better ways. Says whether there is one.
pub fn make_longer(router: &mut Router<'_>, link: &Link) -> bool {
    const TRIES: usize = 6;
    for _ in 0..TRIES {
        if router.missing_of(link.net) > 0 {
            return false;
        }
        let gates: Vec<&Gate> = router.gates_of(&router.routes[link.net as usize].wires).collect();
        if router.length_of(link.net) >= SHORTEST || !gates.iter().any(|g| g.is_open()) {
            return true;
        }
        let Some(worst) = gates.into_iter().max_by(|a, b| a.rest.total_cmp(&b.rest)) else { return true };
        let (layer, at) = (worst.layer, worst.at);
        router.close_gate(link.net, layer, at);
    }
    false
}

/// The pair that has to change something for a connection. The nearest may not be to blame, so each gets its turn
/// before one is moved again.
fn to_blame(router: &Router<'_>, made: &[Laid], e: &Stuck) -> Option<usize> {
    let far = |m: &Laid| m.nearest(e.from, e.to).0;
    let own = |m: &Laid| router.task.pairs[m.link.pair].nets.contains(&e.net) && m.is_shut() && (e.is_missing || m.tries < TRIES);
    let other = |m: &Laid| e.is_missing && m.tries < TRIES && far(m) < NEAR;
    let nearest = |is_in: &dyn Fn(&Laid) -> bool| (0..made.len()).filter(|&i| is_in(&made[i])).min_by(|&a, &b| made[a].tries.cmp(&made[b].tries).then(far(&made[a]).total_cmp(&far(&made[b]))));
    let shut_by = || e.shut_by.iter().copied().filter(|&i| made[i].tries < TRIES).min_by_key(|&i| made[i].tries);
    nearest(&own).or_else(shut_by).or_else(|| nearest(&other))
}

/// The pairs whose lines are around the pocket that an end of an open connection is in, those with most of its rim first.
fn shut_by(own: &Router<'_>, made: &[Laid], net: u32, ends: [Vec2; 2]) -> Vec<usize> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for pocket in ends.into_iter().filter_map(|at| own.pocket_of(net, at)) {
        out.extend(made.iter().enumerate().map(|(i, m)| (pocket.is_shut_by(m.lines.iter().flatten()), i)).filter(|m| m.0 > 0));
    }
    out.sort_unstable_by(|a, b| b.cmp(a));
    out.into_iter().map(|m| m.1).collect()
}

/// Looks for other ways for pairs that some connections find no good way because of. After a few tries, or
/// if there is none, tracks may join the lines of their own net anywhere. Without any such pair, it says so.
pub fn elsewhere(router: &mut Router<'_>, made: &mut Vec<Laid>, stuck: &[Stuck]) -> bool {
    let mut to_move: BTreeMap<usize, Vec<&Stuck>> = BTreeMap::new();
    for e in stuck {
        if let Some(i) = to_blame(router, made, e) {
            to_move.entry(i).or_default().push(e);
        }
    }
    let mut fixed: HashSet<u32> = made.iter().map(|m| m.link.net).collect();
    let (mut again, mut before, count) = (Vec::new(), Vec::new(), to_move.len());
    for (i, stuck) in to_move {
        let m = &mut made[i];
        let nets = router.task.pairs[m.link.pair].nets;
        let is_own = |e: &&&Stuck| nets.contains(&e.net);
        // A long way to the ends is better than none.
        let stays = m.is_whole && stuck.iter().filter(is_own).all(|e| !e.is_missing);
        m.tries += 1;
        if m.tries > TRIES || router.is_stopped() {
            m.is_whole = stays;
            continue;
        }
        let (net, all) = (m.link.net, router.routes.clone());
        // Tracks that do not get to an end start at its pads. Others are near something of the pair.
        let of_pads = |g: &Gate| stuck.iter().filter(is_own).flat_map(|e| g.pads.map(|p| (p - e.from).length().min((p - e.to).length()))).fold(f64::INFINITY, f64::min);
        let of_gate = |g: &Gate| stuck.iter().map(|e| (e.from - g.at).length().min((e.to - g.at).length())).fold(f64::INFINITY, f64::min);
        let open = m.gates.iter().filter(|g| g.is_open() && of_pads(g) < f64::INFINITY).min_by(|a, b| of_pads(a).total_cmp(&of_pads(b)));
        let gate = open.or_else(|| m.gates.iter().filter(|g| of_gate(g) < NEAR).min_by(|a, b| of_gate(a).total_cmp(&of_gate(b))));
        router.free_lines(net);
        let shut_in: Vec<u32> = stuck.iter().filter(|e| e.shut_by.contains(&i) && !nets.contains(&e.net)).map(|e| e.net).collect();
        match (gate, m.nearest(stuck[0].from, stuck[0].to).1) {
            // Often it only has to turn a bit later.
            _ if m.tries == 1 && !shut_in.is_empty() => router.let_out(net, &shut_in),
            (Some(g), _) => {
                // Others next to it would be no better. The last time, only places in front of the pads are left.
                let is_last = m.tries == TRIES && router.has_exact_gate(net, g.pads);
                let is_alike = |o: &Gate| o.pads == g.pads && o.is_open() && g.is_open() && (is_last || (o.at - g.at).length() < ALIKE);
                router.close_gates(net, |o| is_alike(o) || (o.layer == g.layer && o.at == g.at));
            }
            (None, Some(p)) => {
                let ends = [stuck[0].from, stuck[0].to].map(|e| closest(e, p.a, p.b));
                let far = [(ends[0] - stuck[0].from).length(), (ends[1] - stuck[0].to).length()];
                let at = ends[(far[1] < far[0]) as usize];
                router.route_elsewhere(net, at, Some(p.layers).filter(|_| p.drill == 0.0));
            }
            (None, None) => {}
        }
        fixed.remove(&net);
        if router.missing_of(net) > 0 {
            // Tracks that are not of pairs are only planned here, so they make room.
            let loose: Vec<u32> = router.nets().into_iter().filter(|n| !fixed.contains(n)).collect();
            router.make_room(&loose, &[net], 0, crate::route::GivesUp::InVain);
        }
        let is_good = |router: &mut Router<'_>, l: &Link| router.missing_of(l.net) == 0 && !router.has_detour(l.net) && make_longer(router, l);
        if is_good(router, &m.link) {
            before.push((i, all[net as usize].clone(), stays));
            again.push(m.link.clone());
            continue;
        }
        // Those next to it may hold it where it is, so they look for a place together.
        let is_near = |o: &Laid| stuck.iter().any(|e| o.nearest(e.from, e.to).0 < NEAR);
        let others: Vec<usize> = (0..made.len()).filter(|&k| k != i && fixed.contains(&made[k].link.net) && made[k].tries < TRIES && is_near(&made[k])).collect();
        let links: Vec<Link> = others.iter().chain([&i]).map(|&k| made[k].link.clone()).collect();
        if !others.is_empty() && !router.is_stopped() {
            for l in &links {
                router.free_lines(l.net);
                fixed.remove(&l.net);
            }
            let loose: Vec<u32> = router.nets().into_iter().filter(|n| !fixed.contains(n)).collect();
            let nets: Vec<u32> = links.iter().map(|l| l.net).collect();
            router.make_room(&loose, &nets, 0, crate::route::GivesUp::InVain);
            if links.iter().all(|l| is_good(router, l)) {
                router.say(|| format!("{} pairs move together", links.len()));
                for (&k, l) in others.iter().chain([&i]).zip(links) {
                    before.push((k, all[l.net as usize].clone(), if k == i { stays } else { made[k].is_whole }));
                    again.push(l);
                }
                continue;
            }
        }
        router.restore(all);
        for (&k, l) in others.iter().chain([&i]).zip(&links) {
            router.set_lines(l.net, &made[k].lines);
            fixed.insert(l.net);
        }
        (made[i].is_whole, made[i].tries) = (stays, TRIES);
    }
    router.say(|| format!("{count} pairs are in the way or have no good way to their ends, {} of them go elsewhere", again.len()));
    if again.is_empty() {
        return count > 0;
    }
    let mut tidy = Tidy::new(router);
    for (_, m) in made.iter().enumerate().filter(|(i, _)| before.iter().all(|b| b.0 != *i)) {
        tidy.take_off(|n| n == m.link.net);
        tidy.drop_fans(m.link.net);
        m.lines.iter().flatten().chain(&router.leads_of(&router.routes[m.link.net as usize].wires)).for_each(|p| _ = tidy.world.add(*p));
    }
    let nets: Vec<u32> = again.iter().map(|l| l.net).collect();
    tidy::draw(router, &mut tidy, &nets);
    let mut new = split::split(router, &mut tidy, &again);
    // They go at the end, as the places of the others count until then. Pairs that moved together are in no order.
    let mut gone = Vec::new();
    for (i, old, stays) in before.into_iter().rev() {
        let net = made[i].link.net;
        if let Some(k) = new.iter().position(|n| n.0.net == net) {
            let (link, lines) = new.swap_remove(k);
            let tries = made[i].tries;
            if let Some(m) = Laid::new(router, link, lines) {
                made[i] = Laid { tries, ..m };
                continue;
            }
        }
        // It stays where it was, if there still is room.
        let m = &mut made[i];
        router.clear(net);
        if m.lines.iter().flatten().all(|p| tidy.world.fits(p)) {
            m.lines.iter().flatten().for_each(|p| _ = tidy.world.add(*p));
            router.put_back(net, old);
            router.set_lines(net, &m.lines);
            (m.is_whole, m.tries) = (stays, TRIES);
        } else {
            gone.push(i);
        }
    }
    gone.sort_unstable();
    gone.into_iter().rev().for_each(|i| _ = made.remove(i));
    true
}

/// Routes everything but the pairs around them. If that does not work and pairs may be to blame, it only says
/// what is stuck. `hopeless` is how many connections are so without the pairs. `last` are the ways of the last
/// time, when a few pairs were elsewhere: to begin anew would take as long as the first time.
pub fn around(router: &Router<'_>, made: &[Laid], board: &Board, rules: &Rules, hopeless: usize, best: &mut Option<Kept>, last: &mut Option<Ways>) -> Option<Result<Outcome, Vec<Stuck>>> {
    let base = Base::new(router, made, board, rules)?;
    let task = &base.task;
    let mut own = Router::after(router, task, router.watch);
    own.goes_less_deep = router.goes_less_deep;
    let mut keep = |own: &Router<'_>| {
        let missing = own.missing() as usize;
        if !own.is_stopped() && best.as_ref().is_none_or(|b| missing < b.missing) {
            *best = Some(Kept { missing, made: made.to_vec(), routes: own.routes.clone() });
        }
    };
    let stuck = |own: &mut Router<'_>, is_known: bool| -> Vec<Stuck> {
        let mut out = Vec::new();
        for n in own.nets().into_iter().filter(|_| !router.is_stopped()) {
            let net = task.on_board(n);
            if own.routes[n as usize].missing > 0 && is_known {
                out.extend(own.open(n).into_iter().map(|o| Stuck { net, from: o.from, to: o.to, is_missing: true, shut_by: shut_by(own, made, n, [o.from, o.to]) }));
            } else if task.nets[n as usize].part_of.is_some() && own.has_detour(n) {
                let pads = || task.nets[n as usize].pins.iter().map(|&p| &task.pins[p as usize]).filter(|p| p.is_pad).map(|p| p.center);
                let is_of_gate = |at: &Vec2| made.iter().any(|m| m.is_shut() && m.gates.iter().any(|g| g.is_open() && g.pads.iter().any(|p| (*p - *at).length() < 1.0)));
                out.extend(pads().find(is_of_gate).map(|at| Stuck { net, from: at, to: at, is_missing: false, shut_by: Vec::new() }));
            }
        }
        out.retain(|e| to_blame(router, made, e).is_some());
        for e in &out {
            router.say(|| format!("{} {} from ({:.2}, {:.2}) to ({:.2}, {:.2}){}", if e.is_missing { "no way for" } else { "a long way for" }, e.net, e.from.x / 1e6, e.from.y / 1e6, e.to.x / 1e6, e.to.y / 1e6, if e.shut_by.is_empty() { String::new() } else { format!(", shut in by {:?}", e.shut_by.iter().map(|&i| router.task.pairs[made[i].link.pair].nets).collect::<Vec<_>>()) }));
        }
        out
    };
    match last {
        Some(ways) => own.start_with(router, ways),
        None => own.start_from(router),
    }
    // What lines shut in stays so, however long it looks, and ways do not get shorter.
    let is_shut_in = own.hopeless() as usize > hopeless;
    let shut_in = stuck(&mut own, is_shut_in);
    if !shut_in.is_empty() {
        return Some(Err(shut_in));
    }
    let may_go_less_deep = own.goes_less_deep && !task.shorts.is_empty() && !own.is_full();
    // On a large board each try takes minutes. Where the plan found no way for all, others would not either.
    if may_go_less_deep && own.wanted > LARGE && router.missing() > 0 {
        own.settle_less_deep();
    } else {
        // Moving a pair is faster than all tries to get past it.
        let next = own.settle();
        let left = stuck(&mut own, true);
        if !left.is_empty() && !may_go_less_deep {
            keep(&own);
            *last = Some(own.ways());
            return Some(Err(left));
        }
        own.settle_rest(next);
        own.go_less_deep();
    }
    let left = stuck(&mut own, true);
    if !left.is_empty() {
        keep(&own);
        *last = Some(own.ways());
        return Some(Err(left));
    }
    own.improve_ways();
    *last = Some(own.ways());
    Some(Ok(base.finish(&mut own, made, rules)))
}

/// Finishes what was the best before it had to stop.
pub fn finish(router: &Router<'_>, kept: Kept, board: &Board, rules: &Rules) -> Option<Outcome> {
    let base = Base::new(router, &kept.made, board, rules)?;
    let mut own = Router::after(router, &base.task, router.watch);
    own.goes_less_deep = router.goes_less_deep;
    own.take_back(kept.routes);
    Some(base.finish(&mut own, &kept.made, rules))
}

impl Base {
    fn new(router: &Router<'_>, made: &[Laid], board: &Board, rules: &Rules) -> Option<Base> {
        let (mut lines, mut there, mut cut) = (Copper::default(), Copper::default(), Vec::new());
        for m in made {
            m.lines.iter().flatten().for_each(|p| lines.add(p, router.task));
            let own = m.cut(router.task);
            own.iter().flat_map(|l| l.ends.iter().flatten().chain(&l.rest)).for_each(|p| there.add(p, router.task));
            cut.extend(own);
        }
        let mut paired = board.clone();
        there.add_to(&mut paired).ok()?;
        let mut task = Task { via_price: router.task.via_price, ..Task::planned(&paired, rules, &Places::new(&paired), router.task.plan.clone()) };
        task.take_apart(&cut);
        Some(Base { paired, task, lines })
    }

    fn finish(&self, own: &mut Router<'_>, made: &[Laid], rules: &Rules) -> Outcome {
        let mut lines = self.lines.clone();
        let mut out = outcome(own, &self.paired, rules);
        // Lines join two pads each. From open gates, they still have to get there.
        let open = |m: &Laid| m.gates.iter().filter(|g| g.is_open()).count() as i32;
        let joined: i32 = made.iter().map(|m| 2 * (1 - open(m))).sum();
        out.wanted = (out.wanted as i32 + joined).max(0) as u32;
        let count = join(&self.task, &lines, &mut out.copper);
        if count > 0 {
            own.say(|| format!("{count} tracks only touch a line, and get to its middle now"));
        }
        trim(&self.task, &mut lines, &out);
        lines.tracks.append(&mut out.copper.tracks);
        lines.vias.append(&mut out.copper.vias);
        out.copper = lines;
        out
    }
}

/// Leads tracks that end where they only touch the edge of a line of their net to the middle of it. That is copper
/// anyway, but KiCad takes such tracks for open.
fn join(task: &Task, lines: &Copper, copper: &mut Copper) -> usize {
    let mut more = Vec::new();
    let is_in = |t: &NewTrack, p: Vec2, by: f64| solid::point_to_side(p, t.a.vec(), t.b.vec()) <= t.width as f64 / 2.0 + by;
    for (i, t) in copper.tracks.iter().enumerate() {
        for end in [t.a, t.b] {
            let at = end.vec();
            let on_line = || lines.tracks.iter().filter(|l| l.net == t.net && l.layer == t.layer);
            let Some(line) = on_line().find(|l| is_in(l, at, t.width as f64 / 2.0)) else { continue };
            let is_joined = on_line().any(|l| is_in(l, at, 0.0) || [l.a, l.b].iter().any(|p| (p.vec() - at).length() <= t.width as f64 / 2.0))
                || copper.tracks.iter().enumerate().any(|(k, o)| k != i && o.net == t.net && o.layer == t.layer && is_in(o, at, 0.0))
                || lines.vias.iter().chain(&copper.vias).any(|v| v.net == t.net && (v.at.vec() - at).length() <= v.width as f64 / 2.0);
            let layer = 1u32 << task.layers.iter().position(|l| *l == t.layer).unwrap_or(0);
            let is_in_pad = || task.pins.iter().filter(|p| p.is_pad && task.on_board(p.net) == t.net.0).flat_map(|p| &p.copper).any(|c| c.0 & layer != 0 && c.1.distance(at, 1.0) <= 0.0);
            if !is_joined && !is_in_pad() {
                let to = solid::closest(at, line.a.vec(), line.b.vec()).round();
                more.push(NewTrack { a: end, b: to, ..t.clone() });
            }
        }
    }
    let count = more.len();
    copper.tracks.append(&mut more);
    count
}

/// Cuts the ends of lines off that nothing is at. Other tracks of their nets may have come to them a bit
/// further on.
fn trim(task: &Task, lines: &mut Copper, out: &Outcome) {
    /// Less than this is no end.
    const SLACK: f64 = 2_000.0;
    let mut i = 0;
    while i < lines.tracks.len() {
        let t = lines.tracks[i].clone();
        i += 1;
        if out.open.iter().any(|o| o.net == t.net) {
            continue;
        }
        let layer = 1u32 << task.layers.iter().position(|l| *l == t.layer).unwrap_or(0);
        let half = t.width as f64 / 2.0;
        // Where along it something of its net is, from the first end to the second.
        let (from, to) = (t.a.vec(), t.b.vec());
        let long = (to - from).length();
        let mut joints: Vec<f64> = Vec::new();
        let along = |p: Vec2, reach: f64| {
            let at = solid::closest(p, from, to);
            ((p - at).length() <= reach).then(|| (at - from).length())
        };
        let others = lines.tracks.iter().enumerate().filter(|(k, _)| k + 1 != i).map(|(_, o)| o).chain(&out.copper.tracks);
        for o in others.filter(|o| o.net == t.net && o.layer == t.layer) {
            let (a, b) = (o.a.vec(), o.b.vec());
            joints.extend([a, b].into_iter().filter_map(|p| along(p, half)));
            for (at, end) in [(0.0, from), (long, to)] {
                if solid::point_to_side(end, a, b) <= o.width as f64 / 2.0 {
                    joints.push(at);
                }
            }
        }
        let vias = lines.vias.iter().chain(&out.copper.vias).filter(|v| v.net == t.net);
        joints.extend(vias.filter_map(|v| along(v.at.vec(), v.width as f64 / 2.0)));
        for (_, solid) in task.pins.iter().filter(|p| p.is_pad && task.on_board(p.net) == t.net.0).flat_map(|p| &p.copper).filter(|c| c.0 & layer != 0) {
            const STEPS: usize = 20;
            let inside = (0..=STEPS).map(|k| long * k as f64 / STEPS as f64).filter(|&at| solid.distance(from + (to - from).scaled(at / long.max(1.0)), 1.0) <= 0.0);
            joints.extend(inside);
        }
        let first = joints.iter().copied().fold(f64::INFINITY, f64::min);
        let last = joints.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if first <= SLACK && last >= long - SLACK {
            continue;
        }
        let place = |at: f64| (from + (to - from).scaled(at / long)).round();
        if last - first <= SLACK {
            lines.tracks.remove(i - 1);
        } else {
            let t = &mut lines.tracks[i - 1];
            (t.a, t.b) = (if first <= SLACK { t.a } else { place(first) }, if last >= long - SLACK { t.b } else { place(last) });
        }
        // Now another one may have a loose end.
        i = 0;
    }
}
