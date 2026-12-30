//! Routes finished layouts, as only that shows which one is really the best. The estimate that the
//! search goes by cannot tell layouts apart that are a few vias from each other.

use crate::{Form, Options, Proposal, arrange};
use crate::held::before_new_tracks;
use ecad_autoroute::wishes::Wishes;
use ecad_autoroute::{Outcome, route_as_wished, route_soon};
use ecad_board::{Board, EditError};
use ecad_compute::{Compute, Race, Watch};
use ecad_congest::Weights;
use ecad_roles::Roles;
use ecad_rules::Rules;
use ecad_sexpr::NodeId;
use ecad_shape::Places;
use ecad_tune::{Ask, tune};
use rayon::prelude::*;
use std::collections::HashSet;

/// A layout and the tracks that the router found for it.
#[derive(Clone, Debug)]
pub struct Trial {
    pub proposal: Proposal,
    pub routed: Outcome,
    /// The board with the parts in their places, without the tracks.
    placed: Board,
    /// Tracks were there before that others drew, so that nothing gets another length.
    has_tracks: bool,
    /// How many connections are not as long as the rules want them, also after shapes were laid for them.
    uneven: usize,
    /// How many names of parts and words at connectors, buttons and lamps have no good place on a new board, see
    /// [`printed`].
    astray: f64,
    /// Points out of 10 for the places, see [`crate::review`].
    points: f64,
    /// How much the router had to look at.
    steps: u64,
}

impl Trial {
    /// What is left to people: open connections and parts without room.
    pub fn left(&self) -> usize {
        self.proposal.no_room.len() + self.routed.open.len()
    }

    /// Whether all is connected and has the lengths that the rules ask for.
    pub fn is_good(&self) -> bool {
        self.left() == 0 && self.uneven == 0
    }

    /// Everything else that tells good layouts from bad ones, in millimetres of track: tracks, vias,
    /// fast signals and parts that should be near each other.
    fn cost(&self) -> f64 {
        let (r, copper) = (&self.proposal.report, &self.routed.copper);
        let tracks = copper.length() + Weights::default().via * copper.vias.len() as f64;
        tracks + r.extra + r.pulls
    }

    /// The same together with the area of a new board: people pay for that and not for tracks, so these may
    /// grow twice as much as the area shrinks.
    fn worth(&self) -> f64 {
        let habits = 1.0 + POINT * (10.0 - self.points);
        match area(&self.proposal) {
            0.0 => self.cost() * habits,
            area => self.cost().sqrt() * with_names(area, self.astray) * habits,
        }
    }

    /// How many parts it puts on the back, which are soldered in a second run.
    pub fn to_back(&self) -> usize {
        self.proposal.to_back(&self.placed)
    }

    /// The board with the parts in their places.
    pub fn placed(&self) -> &Board {
        &self.placed
    }

    /// The board with the parts in their places and the tracks between them. Areas of copper are to
    /// be filled again after this.
    pub fn finished(&self) -> Result<Board, EditError> {
        Ok(with_lengths(&self.placed, &self.routed, self.has_tracks)?.0)
    }
}

/// How much larger a new board may be for a name that people find at its part, and that in square millimetres on a small board:
/// with less, one row fewer always won against a name, which has no room without that row.
const NAMES: f64 = 0.02;
const NAME: f64 = 16.0;

/// The area that a new board counts with, in square millimetres, if so many of its names are not at their parts.
pub(crate) fn with_names(area: f64, astray: f64) -> f64 {
    area + astray * (NAMES * area).max(NAME)
}

/// How much longer all tracks may be, or how much larger a new board, for a point out of 10.
const POINT: f64 = 0.1;

/// A board with its tracks, and how many of them are not as long as they should be. If the router laid all
/// of them, those get the lengths that the rules ask for.
fn with_lengths(placed: &Board, routed: &Outcome, has_tracks: bool) -> Result<(Board, usize), EditError> {
    let mut board = placed.clone();
    routed.copper.add_to(&mut board)?;
    if has_tracks || !routed.open.is_empty() {
        return Ok((board, 0));
    }
    let done = tune(&mut board, &Ask::Rules, &ecad_tune::Options::default())?;
    Ok((board, done.all.iter().filter(|t| !t.is_good()).count()))
}

/// So often new layouts are searched while the best one leaves something open.
const ROUNDS: u64 = 4;
/// So few open connections are often bad luck and no sign that the board is too small.
const LAST: usize = 2;
/// And so many times another layout of the same size is searched where only lengths are missing.
const STAYS: usize = 2;
/// And so often a smaller board is tried.
const SMALLER_ROUNDS: u64 = 8;
/// With more parts than this, a layout and its tracks take minutes. Chance evens out over so many
/// parts, so that one layout is about as good as the best of several.
const MANY: usize = 400;

/// Boards of up to so many parts are made smaller while everything still gets connected.
const SHRINKS: usize = 200;
/// Each time by this, as long as it is worth it: people pay for the area and not for tracks, so these and
/// vias may grow twice as much as the area shrinks.
const SMALLER: f64 = 0.86;
/// How large the next try is, compared with the best board so far, after so many tries in vain. Large
/// steps come first. Whether a try works out depends much on chance.
const MISSES: [f64; 4] = [0.75, SMALLER, SMALLER, 0.93];

/// When one layout has all connections, the others may take so many times more steps of the router than it.
/// Layouts that are hard to route are seldom the best, and they hold up everything after them.
const SLOWER: u64 = 2;
/// The same for smaller boards, compared with the best one so far. They are harder to route.
const HARDER: u64 = 4;

/// A board with parts on both sides costs more to solder, so it has to be this small compared with one that has
/// them on the front.
const WITH_BACK: f64 = 0.85;
/// The first one that is tried.
const FIRST_WITH_BACK: f64 = 0.75;

/// Whether the search tries smaller boards for these parts. With more of them that takes too long.
pub fn is_shrunk(board: &Board) -> bool {
    board.footprints.len() <= SHRINKS
}

/// The area of a new board, and nothing for one that is given.
fn area(p: &Proposal) -> f64 {
    p.outline.map_or(0.0, |o| o.area())
}

/// Places and routes a board: searches layouts as [`arrange`] does, routes them, and searches others
/// as long as none of them gets all connections. Gives the best ones with their tracks. If `watch` is
/// stopped, this gives what is good so far, which is nothing while the first layouts are searched.
pub fn place_and_route(
    board: &Board, roles: &Roles, options: &Options, compute: &Compute, watch: &Watch,
) -> Result<Vec<Trial>, EditError> {
    place_and_route_with(board, roles, options, compute, watch, &|_| Ok(()))
}

/// Something that is done to a board between placing and routing, such as adding areas on ground.
pub type Prepare<'a> = &'a (dyn Fn(&mut Board) -> Result<(), EditError> + Sync);

/// The same, but each board is changed with `prepare` once its parts are placed.
pub fn place_and_route_with(
    board: &Board, roles: &Roles, options: &Options, compute: &Compute, watch: &Watch, prepare: Prepare,
) -> Result<Vec<Trial>, EditError> {
    place_and_route_from(board, roles, options, Vec::new(), compute, watch, prepare, &mut |_| ())
}

/// The same, but it begins with layouts that [`arrange`] has found already, if there are any. `better` sees
/// the best ones whenever there are others than before and the search goes on.
#[allow(clippy::too_many_arguments)]
pub fn place_and_route_from(
    board: &Board, roles: &Roles, options: &Options, first: Vec<Proposal>, compute: &Compute, watch: &Watch, prepare: Prepare,
    better: &mut dyn FnMut(&[Trial]),
) -> Result<Vec<Trial>, EditError> {
    search_on(board, roles, options, first, compute, watch, prepare, better, 0)
}

/// The same, after so many tries of a search before.
#[allow(clippy::too_many_arguments)]
fn search_on(
    board: &Board, roles: &Roles, options: &Options, mut first: Vec<Proposal>, compute: &Compute, watch: &Watch, prepare: Prepare,
    better: &mut dyn FnMut(&[Trial]), before: u32,
) -> Result<Vec<Trial>, EditError> {
    let most = options.count.max(1);
    let count = board.footprints.len();
    let mut all: Vec<Trial> = Vec::new();
    let mut room = options.room;
    // The area of a smaller board to try, and how often that went wrong since the last success.
    let (mut less, mut misses, mut failed) = (None, 0, Vec::new());
    let mut spills = options.spills;
    // How many layouts of this size came after the first.
    let mut stays = 0;
    // Layouts where a part has no room, for when nothing else is there at the end.
    let mut crowded = Vec::new();
    // Which proportions are tried. What fits depends on the parts, such as one long connector.
    let mut shape = 0;
    let aspects = [options.aspect, ASPECTS[2], ASPECTS[1]];
    let rounds = if count > MANY { 1 } else { ROUNDS + SMALLER_ROUNDS };
    // One with parts on both sides may follow.
    let follows = options.offers_back && !options.both_sides && is_shrunk(board);
    let most_tries = before + rounds as u32 * (1 + follows as u32);
    let mut tried = before;
    for round in 0..rounds {
        tried += 1;
        watch.begin_try(tried, most_tries);
        let count = if count > MANY { 1 } else { options.count };
        let options = Options { seed: options.seed.wrapping_add(round), count, room, area: less.or(options.area), spills, aspect: aspects[shape % aspects.len()], ..options.clone() };
        watch.begin(if less.is_some() { "trying a smaller board" } else { "placing the parts" });
        let search = || arrange(board, roles.clone(), &options, &|_| !watch.is_stopped());
        let mut layouts = if first.is_empty() { compute.pool.install(search) } else { std::mem::take(&mut first) };
        if layouts.is_empty() {
            break;
        }
        let made = layouts.iter().map(area).fold(f64::INFINITY, f64::min);
        let is_new = layouts.iter().all(|l| l.outline.is_some());
        let is_complete = |all: &[Trial]| all.first().is_some_and(Trial::is_good);
        // Tracks take the most time, and are no use where a part has no room. The last try before giving up shows what there is.
        if is_new && (is_complete(&all) || round + 1 < rounds.min(ROUNDS)) {
            let (free, full): (Vec<_>, Vec<_>) = layouts.into_iter().partition(|l| l.no_room.is_empty());
            layouts = free;
            if all.is_empty() && layouts.is_empty() {
                crowded = full;
            }
        }
        let mut is_other = true;
        if is_complete(&all) {
            // This is a try with a smaller board. Routing it takes the most time, so the estimate has
            // to be good first.
            let expected = |p: &Proposal| (p.report.wires + p.report.pulls).sqrt() * area(p);
            let least = |all: &mut dyn Iterator<Item = f64>| all.fold(f64::INFINITY, f64::min);
            let (old, new) = (least(&mut all.iter().filter(|t| t.is_good()).map(|t| expected(&t.proposal))), least(&mut layouts.iter().map(expected)));
            // Something else than the parts may decide how large it is.
            let is_smaller = layouts.iter().any(|l| area(l) <= 0.97 * area(&all[0].proposal));
            let mut found = match is_smaller && new <= old {
                true => try_soon(board, Some(roles), layouts, Some(Race::new(HARDER.saturating_mul(all[0].steps))), compute, watch, prepare)?,
                false => Vec::new(),
            };
            if is_complete(&found) && found[0].worth() <= all[0].worth() {
                found.retain(Trial::is_good);
                all = found;
                misses = misses.min(1);
            } else {
                is_other = false;
                misses += 1;
                shape += 1;
                failed.extend(less);
            }
        } else {
            all.extend(try_soon(board, Some(roles), layouts, Some(Race::new(u64::MAX)), compute, watch, prepare)?);
            best_first(&mut all);
        }
        if watch.is_stopped() {
            break;
        }
        match is_complete(&all) {
            // A board that is to stay cool keeps its room.
            true if is_new && options.warmth <= 1.0 && is_shrunk(board) => {
                let next = |part: &f64| area(&all[0].proposal) * part;
                // What was too small twice need not be tried again.
                let is_open = |m: &usize| failed.iter().filter(|&&f| f >= next(&MISSES[*m])).count() < 2;
                let Some(m) = (misses..MISSES.len()).find(is_open) else { break };
                (less, misses) = (Some(next(&MISSES[m])), m);
            }
            true => break,
            false if round + 1 >= ROUNDS => break,
            // Another layout may do for the last connections before a larger board, and more so for lengths: a pair that
            // went two ways does so on a larger board too.
            false if all.first().is_some_and(|t| stays < if t.left() == 0 { STAYS } else { 1 } && t.left() <= LAST) => stays += 1,
            false => {
                // Once a larger one works, sizes that failed before are not tried so often again.
                failed.push(made);
                room += 0.3;
                stays = 0;
                spills = true;
            }
        }
        if is_other && !all.is_empty() {
            better(&all[..all.len().min(most)]);
        }
    }
    if all.is_empty() && !crowded.is_empty() {
        all = try_soon(board, Some(roles), crowded, None, compute, watch, prepare)?;
    }
    take_time(&mut all, compute, watch)?;
    all.truncate(most);
    let is_small = all.first().is_some_and(|t| t.is_good() && t.proposal.outline.is_some() && t.to_back() == 0);
    if follows && is_small && !watch.is_stopped() {
        let front = area(&all[0].proposal);
        let options = Options { both_sides: true, offers_back: false, area: Some(FIRST_WITH_BACK * front), ..options.clone() };
        // One is enough to choose from.
        let best = |found: &[Trial]| found.iter().find(|t| t.is_good() && t.to_back() > 0 && area(&t.proposal) <= WITH_BACK * front).cloned();
        let with = |found: &[Trial]| all.iter().cloned().chain(best(found)).collect::<Vec<Trial>>();
        let mut shown = |found: &[Trial]| if best(found).is_some() { better(&with(found)) };
        let found = search_on(board, roles, &options, Vec::new(), compute, watch, prepare, &mut shown, tried)?;
        all = with(&found);
    }
    Ok(all)
}

/// Boards are not tried closer to the smallest one than this.
const CLOSE: f64 = 1.06;
/// Widths compared with heights that are tried for boards that have to be small.
const ASPECTS: [f64; 3] = [1.4, 1.0, 2.2];
/// The search is repeated so often that each one may take less time.
const EFFORT: f64 = 0.5;
/// So much larger the next board is if the first one is too small, and so often that is tried.
const LARGER: f64 = 1.3;
const FIRST_TRIES: usize = 6;

/// The smallest new board on which everything gets a place and all connections. The first one is
/// [`Options::room`] times as large as the parts. Then boards are made smaller until one fails, and those
/// between are tried. With `below`, only boards smaller than so many square millimetres count, and there
/// is nothing if the first of them fails.
pub fn smallest(
    board: &Board, roles: &Roles, options: &Options, below: Option<f64>, compute: &Compute, watch: &Watch, prepare: Prepare,
) -> Result<Option<Trial>, EditError> {
    let mut best: Option<Trial> = None;
    // The largest area that was not enough, and the one to try next.
    let (mut short, mut next) = (0.0, below.map(|b| 0.96 * b));
    // What was tried last and came out too large, as sides are rounded up.
    let mut rounded = f64::INFINITY;
    const ROUNDS: u64 = 12;
    for round in 0..ROUNDS {
        watch.begin_try(round as u32 + 1, ROUNDS as u32);
        watch.begin("looking for the smallest board");
        let aspects: &[f64] = if options.form == Form::Round { &ASPECTS[..1] } else { &ASPECTS };
        let one = |(i, &aspect): (usize, &f64)| {
            let seed = options.seed.wrapping_add(round * 16 + i as u64);
            let effort = options.effort * EFFORT;
            let options = Options { area: next, aspect, seed, effort, tight: true, count: 1, ..options.clone() };
            arrange(board, roles.clone(), &options, &|_| !watch.is_stopped())
        };
        let layouts = || aspects.par_iter().enumerate().flat_map_iter(one).collect::<Vec<Proposal>>();
        let mut layouts = compute.pool.install(layouts);
        if watch.is_stopped() || layouts.is_empty() {
            break;
        }
        // Holes and connectors may ask for more board than was wanted.
        let tried = layouts.iter().map(area).fold(f64::INFINITY, f64::min);
        let most = best.as_ref().map(|b| 0.99 * area(&b.proposal)).or(below).unwrap_or(f64::INFINITY);
        let is_only_large = tried > most && layouts.iter().any(|l| l.no_room.is_empty() && l.outline.is_some());
        if is_only_large && tried < 0.999 * rounded && let Some(area) = next {
            (rounded, next) = (tried, Some(area * most / tried * 0.97));
            continue;
        }
        rounded = f64::INFINITY;
        // Without room for the parts, tracks tell nothing.
        layouts.retain(|l| l.no_room.is_empty() && l.outline.is_some() && area(l) <= most);
        let mut found = match layouts.is_empty() {
            true => Vec::new(),
            false => try_soon(board, Some(roles), layouts, Some(Race::new(best.as_ref().map_or(u64::MAX, |b| HARDER.saturating_mul(b.steps)))), compute, watch, prepare)?,
        };
        found.retain(Trial::is_good);
        found.sort_by(|a, b| area(&a.proposal).total_cmp(&area(&b.proposal)));
        match found.into_iter().next() {
            Some(t) => best = Some(t),
            None if below.is_some() && best.is_none() => break,
            None => short = next.unwrap_or(tried).max(short),
        }
        next = match best.as_ref().map(|b| area(&b.proposal)) {
            None if round as usize >= FIRST_TRIES => break,
            None => Some(short * LARGER),
            Some(enough) if enough < short * CLOSE => break,
            Some(enough) => Some((enough * SMALLER * SMALLER).max((enough * short).sqrt())),
        };
    }
    Ok(best)
}

/// Routes some layouts for a board at once and gives them back with their tracks, the best one first.
/// If `watch` is stopped, they are compared by what is routed so far.
pub fn try_out(board: &Board, layouts: Vec<Proposal>, compute: &Compute, watch: &Watch) -> Result<Vec<Trial>, EditError> {
    try_out_with(board, layouts, compute, watch, &|_| Ok(()))
}

/// The same, but each board is changed with `prepare` once its parts are placed.
pub fn try_out_with(
    board: &Board, layouts: Vec<Proposal>, compute: &Compute, watch: &Watch, prepare: Prepare,
) -> Result<Vec<Trial>, EditError> {
    let mut all = try_soon(board, None, layouts, None, compute, watch, prepare)?;
    take_time(&mut all, compute, watch)?;
    Ok(all)
}

/// `roles` are those that the layouts were made with, as a schematic says more than the board alone.
/// With a race, layouts that are much harder to route than another one are left out.
fn try_soon(
    board: &Board, roles: Option<&Roles>, layouts: Vec<Proposal>, race: Option<Race>, compute: &Compute, watch: &Watch, prepare: Prepare,
) -> Result<Vec<Trial>, EditError> {
    watch.begin("laying tracks");
    let one = |proposal: Proposal| {
        let mut placed = board.clone();
        let old = before_new_tracks(&placed, &proposal);
        placed.edit("Place parts", |e| {
            e.delete(&old)?;
            proposal.apply(e)
        })?;
        let carried: HashSet<NodeId> = proposal.wholes.values().flatten().copied().collect();
        let has_tracks = placed.tracks.iter().any(|t| !carried.contains(&t.node));
        prepare(&mut placed)?;
        let rules = Rules::load(&placed, &Places::new(&placed));
        let own = race.as_ref().map_or_else(|| watch.part(), |r| r.part(watch));
        let routed = route_soon(&placed, &rules, &only_ways(&placed), compute, &own);
        let uneven = with_lengths(&placed, &routed, has_tracks)?.1;
        let roles = roles.cloned().unwrap_or_else(|| Roles::of(&placed));
        let astray = if area(&proposal) > 0.0 { printed(board, &placed, &roles)? } else { 0.0 };
        let points = crate::review::review(&placed, roles).points();
        let trial = Trial { proposal, routed, placed, has_tracks, uneven, astray, points, steps: own.steps() };
        if let Some(race) = race.as_ref().filter(|_| trial.is_good()) {
            race.others_may(SLOWER.saturating_mul(trial.steps));
        }
        Ok(trial)
    };
    let all: Result<Vec<Trial>, EditError> = compute.pool.install(|| layouts.into_par_iter().map(one).collect());
    let mut all = all?;
    // They may have come to an end or not, by chance.
    if let Some(race) = race && all.iter().any(|t| t.is_good() && !race.is_too_slow(t.steps)) {
        all.retain(|t| !race.is_too_slow(t.steps));
    }
    best_first(&mut all);
    Ok(all)
}

/// How much of what is printed on a new board has no good place once the words are there, which push some names
/// away. A part without its name or word counts as one.
fn printed(before: &Board, placed: &Board, roles: &Roles) -> Result<f64, EditError> {
    let mut board = placed.clone();
    let words = crate::signs::signs(&board, roles);
    let mut lost = 0;
    board.edit("Print words", |e| {
        lost = crate::signs::print(e, roles, &words)?.lost;
        Ok(())
    })?;
    // A plus at the wrong pin is worse than none.
    let wrong = crate::signs::strays(&board, roles).iter().filter(|s| s.is_sign).count();
    Ok(crate::labels::astray(before, &board) + (lost + 5 * wrong) as f64)
}

/// Vias between ground areas tell nothing about a layout. They come at the end.
fn only_ways(placed: &Board) -> Wishes {
    Wishes { no_ground_vias: true, ..Wishes::of(placed).0 }
}

/// Gives the best layouts all the time that routing takes, if none is complete. Boards with wide gaps
/// were only looked at for a short time before, as most layouts have no way for some of their nets.
fn take_time(all: &mut [Trial], compute: &Compute, watch: &Watch) -> Result<(), EditError> {
    /// So many of them.
    const MORE: usize = 2;
    if all.first().is_none_or(|t| t.routed.open.is_empty()) || watch.is_stopped() {
        return Ok(());
    }
    let again = |t: &mut Trial| -> Result<(), EditError> {
        let rules = Rules::load(&t.placed, &Places::new(&t.placed));
        t.routed = route_as_wished(&t.placed, &rules, &only_ways(&t.placed), compute, &watch.part());
        t.uneven = with_lengths(&t.placed, &t.routed, t.has_tracks)?.1;
        Ok(())
    };
    let short = all.iter_mut().filter(|t| t.routed.is_cut_short).take(MORE);
    let short: Vec<&mut Trial> = short.collect();
    compute.pool.install(|| short.into_par_iter().try_for_each(again))?;
    best_first(all);
    Ok(())
}

fn best_first(all: &mut [Trial]) {
    all.sort_by(|a, b| a.left().cmp(&b.left()).then(a.uneven.cmp(&b.uneven)).then(a.worth().total_cmp(&b.worth())));
}
