//! Which plugs of two boards seem to belong together: those with as many pins and of one kind, where most of what
//! meets has the same name.

use crate::family::{Half, family, half};
use crate::file::{By, Cable, End, Link, Product};
use crate::meet::Fit;
use crate::member::{Member, Net, Part};
use crate::names::{Job, job, plain};
use crate::whole::{Seen, Whole};
use crate::wires::{by_name, is_same_supply, may_be_same_supply};
use ecad_roles::NetKind;
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub struct Suggestion {
    pub link: Link,
    /// So many pins agree, of so many whose names say something on both boards.
    pub agree: usize,
    pub named: usize,
    /// Nothing else comes near, so it can be joined without a question.
    pub is_sure: bool,
    score: f64,
}

/// Fewer pins than this are too little to be sure.
const SURE: usize = 4;

/// How the two could be joined, if at all.
fn way(whole: &Whole, ends: [End; 2], [a, b]: [&Part; 2]) -> Option<(Link, Seen)> {
    let count = a.contacts().count();
    if count < 2 || count != b.contacts().count() {
        return None;
    }
    let plugged = |ends: [End; 2]| {
        let [x, y] = ends;
        let link = Link::new(x, y, By::Plugged);
        let seen = whole.see(&link);
        (link, seen)
    };
    let cable = |[x, y]: [End; 2]| {
        let link = Link::new(x, y, By::Cable(Cable::default()));
        let seen = whole.see(&link);
        (link, seen)
    };
    match [family(a), family(b)] {
        [Some(x), Some(y)] if x.name != y.name => None,
        // A plug for a computer goes to a computer.
        [Some(x), _] | [_, Some(x)] if x.name == "USB" => None,
        [Some(x), Some(_)] if x.stacks => {
            let halves = [half(a), half(b)];
            let is_pair = halves[0] != halves[1] || halves[0] == Half::Either;
            let (link, seen) = plugged(ends.clone());
            let fits = !matches!(seen.fit, Some(Fit::No));
            if is_pair && fits {
                return Some((link, seen));
            }
            // Pins on both boards take a cable with sockets, but only where rows of pins do so.
            (x.name == "pin header").then(|| cable(ends))
        }
        [Some(_), Some(_)] => Some(cable(ends)),
        // Own footprints: only the names count.
        _ => {
            let (link, seen) = plugged(ends.clone());
            let touches = matches!(seen.fit, Some(Fit::Same(_)));
            Some(if touches { (link, seen) } else { cable(ends) })
        }
    }
}

/// How well two nets go together, and whether both say what they are.
fn rate(a: &Net, b: &Net) -> (f64, bool) {
    use NetKind::{Ground, Signal, Supply};
    match (a.kind, b.kind) {
        (Ground, Ground) => (1.0, true),
        (Supply, Supply) if is_same_supply(a, b) => (1.0, true),
        (Supply, Supply) => (if may_be_same_supply(a, b) { 0.5 } else { -2.0 }, true),
        (Ground, Supply) | (Supply, Ground) => (-3.0, true),
        (Signal, Signal) => {
            let (Some(x), Some(y)) = (a.own_name(), b.own_name()) else { return (0.0, false) };
            let jobs = [job(&x), job(&y)];
            let is_same = plain(&x) == plain(&y) || matches!(jobs, [Some(Job::Tx), Some(Job::Rx)] | [Some(Job::Rx), Some(Job::Tx)]) || jobs[0].is_some() && jobs[0] == jobs[1];
            (if is_same { 2.0 } else { -0.5 }, true)
        }
        _ => (-1.0, a.own_name().is_some() && b.own_name().is_some()),
    }
}

/// How well all wires between two plugs go together.
struct Rated {
    score: f64,
    agree: usize,
    named: usize,
    /// Signals that agree, and all that agree for sure.
    signals: usize,
    plain: usize,
}

fn rated(whole: &Whole, seen: &Seen) -> Rated {
    let mut out = Rated { score: 0.0, agree: 0, named: 0, signals: 0, plain: 0 };
    for wire in &seen.wires {
        let [Some(x), Some(y)] = whole.nets_of(seen, wire).map(|n| n.and_then(|n| whole.net(n))) else { continue };
        let (one, is_known) = rate(x, y);
        out.score += one;
        out.named += usize::from(is_known);
        out.agree += usize::from(is_known && one > 0.0);
        out.signals += usize::from(one >= 2.0);
        out.plain += usize::from(one >= 1.0);
    }
    out
}

/// Of the same plugs, a cable that crosses its wires so that more pins meet their like. `None` if that makes nothing better.
fn crossed(whole: &Whole, link: &Link, seen: &Seen, straight: &Rated) -> Option<(Link, Rated)> {
    if link.cable().is_none() || straight.agree == seen.wires.len() {
        return None;
    }
    let mut link = link.clone();
    link.pins = Some(by_name(whole, seen)?);
    let r = rated(whole, &whole.see(&link));
    (r.agree > straight.agree && r.score > straight.score).then_some((link, r))
}

/// All free plugs of the other boards for one of them, those that fit best first.
pub fn partners(whole: &Whole, end: &End) -> Vec<Suggestion> {
    let Some((own, part)) = whole.plug(end).ok().and_then(|p| Some((p.0, whole.part(p)?))) else { return Vec::new() };
    let mut out: Vec<Suggestion> = Vec::new();
    for b in (0..whole.members.len()).filter(|b| *b != own) {
        for other in whole.member(b).into_iter().flat_map(Member::plugs).filter(|p| !whole.is_joined(b, &p.reference)) {
            let ends = [end.clone(), End::new(whole.name(b), &other.reference)];
            let known = way(whole, ends.clone(), [part, other]);
            let is_made_for_it = known.is_some();
            let (link, seen) = known.unwrap_or_else(|| {
                let [x, y] = ends;
                let link = Link::new(x, y, By::Cable(Cable::default()));
                let seen = whole.see(&link);
                (link, seen)
            });
            let r = rated(whole, &seen);
            let (link, r) = crossed(whole, &link, &seen, &r).unwrap_or((link, r));
            // Plugs of one kind with as many pins go together, in whatever order their pins are: a cable can cross them.
            let is_like = is_made_for_it && family(part).is_some() && family(part).map(|f| f.name) == family(other).map(|f| f.name);
            let score = r.score.max(-1.0) + if is_like { 20.0 } else if is_made_for_it { 5.0 } else { 0.0 };
            out.push(Suggestion { link, agree: r.agree, named: r.named, is_sure: false, score });
        }
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

/// The best first. No plug is in two of them.
pub fn suggest(whole: &Whole) -> Vec<Suggestion> {
    let free = |board: usize| {
        let parts = whole.member(board).map(|m| &m.parts[..]).unwrap_or_default();
        parts.iter().filter(move |p| p.sort == crate::member::Sort::Plug && !whole.is_joined(board, &p.reference))
    };
    let mut all: Vec<Suggestion> = Vec::new();
    for a in 0..whole.members.len() {
        for b in a + 1..whole.members.len() {
            for (p, q) in free(a).flat_map(|p| free(b).map(move |q| (p, q))) {
                let ends = [End::new(whole.name(a), &p.reference), End::new(whole.name(b), &q.reference)];
                let Some((link, seen)) = way(whole, ends, [p, q]) else { continue };
                let straight = rated(whole, &seen);
                // Only where every pin finds its like, as names such as SDA are on many plugs.
                let other = family(p).is_some().then(|| crossed(whole, &link, &seen, &straight)).flatten();
                let other = other.filter(|(_, r)| r.signals > 0 && r.agree >= SURE && r.agree == seen.wires.len());
                let is_crossed = other.is_some();
                let (link, Rated { score, agree, named, signals, plain }) = other.unwrap_or((link, straight));
                // One without a crossing is taken first.
                let score = if is_crossed { 0.5 * score } else { score };
                // Ground on ground alone says nothing.
                let is_enough = signals > 0 || plain >= 2 && seen.wires.len() <= 4;
                if agree >= 2 && 2 * agree > named && is_enough && score > 0.0 {
                    let is_sure = !is_crossed && agree >= SURE && signals > 0 && 5 * agree >= 4 * named;
                    all.push(Suggestion { link, agree, named, is_sure, score });
                }
            }
        }
    }
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut out: Vec<Suggestion> = Vec::new();
    for s in &all {
        if out.iter().any(|o| s.link.ends.iter().any(|e| o.link.has(e))) {
            continue;
        }
        let rival = all.iter().filter(|o| o.link != s.link && s.link.ends.iter().any(|e| o.link.has(e)));
        let is_alone = rival.fold(true, |all, o| all && o.score < 0.7 * s.score);
        out.push(Suggestion { is_sure: s.is_sure && is_alone, ..s.clone() });
    }
    out
}

/// Joins all plugs of which it is sure. Gives what it joined.
pub fn join_sure(product: &mut Product, members: &[Option<Arc<Member>>]) -> Vec<Link> {
    let sure: Vec<Link> = suggest(&Whole::new(product, members.to_vec())).into_iter().filter(|s| s.is_sure).map(|s| s.link).collect();
    for link in &sure {
        product.join(link.clone());
    }
    sure
}

/// The way in which two plugs go together: one in the other where they are made for it, or else a cable.
pub fn how(whole: &Whole, ends: [End; 2]) -> By {
    let parts = [0, 1].map(|i| whole.plug(&ends[i]).ok().and_then(|p| whole.part(p)));
    let [Some(a), Some(b)] = parts else { return By::Cable(Cable::default()) };
    way(whole, ends, [a, b]).map_or(By::Cable(Cable::default()), |w| w.0.by)
}
