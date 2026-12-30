//! What flows through the wires between two plugs, how thick they have to be for it, and which pins belong together
//! by the names of their nets.

use crate::family::{WIRES, carries, family, ohms};
use crate::member::{Net, Part};
use crate::names::{Job, is_bare, job, plain};
use crate::whole::{Seen, Whole};
use ecad_roles::NetKind;
use std::collections::BTreeMap;

/// The supply of a link that needs the most of its wires.
#[derive(Clone, Debug, Default)]
pub struct Used {
    /// The most that flows, as far as the boards tell.
    pub amps: f64,
    pub volts: Option<f64>,
    /// How many wires it has.
    pub supply_wires: usize,
    /// What flows back, of all supplies, and through how many wires.
    pub back: f64,
    pub ground_wires: usize,
    /// How much one pin of the weaker plug carries, and how many pins share the current.
    pub plug_amps: Option<f64>,
    pub pins: usize,
    /// The copper that fits into the contacts, from and to.
    pub range: [f64; 2],
    /// The copper of one wire: what somebody chose, or else what is enough.
    pub wire: Option<f64>,
}

/// So much of its voltage may a supply lose where the wire is chosen by itself.
const LOST: f64 = 0.03;
/// Thinner wires are taken only where no thicker one fits: they break easily.
const USUAL: f64 = 0.14;

impl Used {
    /// The volts lost on the way there and back.
    pub fn lost(&self, length_mm: f64, mm2: f64) -> f64 {
        let one = ohms(length_mm, mm2);
        let back = if self.ground_wires > 0 { self.back / self.ground_wires as f64 } else { 0.0 };
        one * (self.amps / self.supply_wires.max(1) as f64 + back)
    }

    pub fn fits(&self, mm2: f64) -> bool {
        mm2 >= 0.95 * self.range[0] && mm2 <= 1.05 * self.range[1]
    }

    /// Whether so much copper is enough.
    pub fn suits(&self, length_mm: f64, mm2: f64) -> bool {
        self.amps / self.supply_wires.max(1) as f64 <= carries(mm2) && self.volts.is_none_or(|v| self.lost(length_mm, mm2) <= LOST * v.abs())
    }
}

/// What the wires of a link have to carry.
pub fn used(whole: &Whole, link: usize) -> Option<Used> {
    let (what, seen) = (whole.product.links.get(link)?, whole.links.get(link)?);
    let ends = seen.ends?;
    let parts = [whole.part(ends[0])?, whole.part(ends[1])?];
    let families = parts.map(family);
    // By the net of the first board: amperes, volts, wires.
    let mut supplies: BTreeMap<(usize, usize), (Option<f64>, Option<f64>, usize)> = BTreeMap::new();
    let mut ground_wires = 0;
    for wire in &seen.wires {
        let [Some(a), Some(b)] = whole.nets_of(seen, wire) else { continue };
        let (Some(x), Some(y)) = (whole.net(a), whole.net(b)) else { continue };
        match (x.kind, y.kind) {
            (NetKind::Ground, NetKind::Ground) => ground_wires += 1,
            (NetKind::Supply, NetKind::Supply) => {
                // Neither gives more than it can, nor takes more than it needs.
                let amps = [x.amps, y.amps].into_iter().flatten().reduce(f64::min);
                supplies.entry(a).or_insert((amps, x.volts.or(y.volts), 0)).2 += 1;
            }
            _ => {}
        }
    }
    let mut out = Used { ground_wires, back: supplies.values().filter_map(|s| s.0).sum(), supply_wires: 1, pins: 1, ..Used::default() };
    let share = |s: &(Option<f64>, Option<f64>, usize)| s.0.unwrap_or(0.0) / s.2 as f64;
    if let Some(&(amps, volts, wires)) = supplies.values().max_by(|a, b| share(a).total_cmp(&share(b))) {
        (out.amps, out.volts, out.supply_wires) = (amps.unwrap_or(0.0), volts, wires);
        out.pins = wires;
    }
    out.plug_amps = families.iter().flatten().map(|f| f.amps).reduce(f64::min);
    out.range = families.iter().flatten().fold([0.0, f64::INFINITY], |r, f| [r[0].max(f.wires[0]), r[1].min(f.wires[1])]);
    if let Some(cable) = what.cable() {
        let fitting: Vec<f64> = WIRES.iter().map(|w| w.0).filter(|w| out.fits(*w)).collect();
        let usual = fitting.iter().copied().filter(|w| *w >= USUAL);
        let enough = usual.clone().find(|w| out.suits(cable.length_mm, *w));
        out.wire = cable.wire_mm2.or(enough).or(fitting.last().copied());
    }
    Some(out)
}

/// Joins the pins of two plugs by what their nets are called, if that is another way than now. Those that nothing is
/// known of stay with their number.
pub fn by_name(whole: &Whole, seen: &Seen) -> Option<Vec<[String; 2]>> {
    let ends = seen.ends?;
    let [a, b] = [whole.part(ends[0])?, whole.part(ends[1])?];
    let [m, n] = [whole.member(ends[0].0)?, whole.member(ends[1].0)?];
    let known = |part: &Part, net: Option<&Net>| net.filter(|n| n.kind != NetKind::Signal || n.own_name().is_some()).filter(|n| n.pins.len() > 1 || n.own_name().is_some()).cloned().map(|n| (part.reference.clone(), n));
    let left: Vec<(&str, Option<Net>)> = a.contacts().map(|(_, p)| (&*p.number, known(a, m.net_of(p)).map(|k| k.1))).collect();
    let mut right: Vec<(&str, Option<Net>)> = b.contacts().map(|(_, p)| (&*p.number, known(b, n.net_of(p)).map(|k| k.1))).collect();
    let mut found: Vec<Option<String>> = vec![None; left.len()];
    let mut take = |right: &mut Vec<(&str, Option<Net>)>, i: usize, fits: &dyn Fn(&Option<Net>) -> bool| {
        let at = right.iter().position(|(n, net)| *n == left[i].0 && fits(net)).or_else(|| right.iter().position(|(_, net)| fits(net)));
        if let Some(at) = at {
            found[i] = Some(right.remove(at).0.to_owned());
        }
        at.is_some()
    };
    let is_signal = |n: &Option<Net>| n.as_ref().filter(|n| n.kind == NetKind::Signal).and_then(Net::own_name);
    let mut open: Vec<usize> = Vec::new();
    for (i, (_, net)) in left.iter().enumerate() {
        let is_done = match net.as_ref().map(|n| n.kind) {
            Some(NetKind::Ground) => take(&mut right, i, &|o| o.as_ref().is_some_and(|o| o.kind == NetKind::Ground)),
            Some(NetKind::Supply) => [is_same_supply, may_be_same_supply].iter().any(|same| {
                take(&mut right, i, &|o| o.as_ref().is_some_and(|o| o.kind == NetKind::Supply && net.as_ref().is_some_and(|n| same(n, o))))
            }),
            _ => is_signal(net).is_some_and(|name| {
                let mine = job(&name);
                let crossed = match mine {
                    Some(Job::Tx) if is_bare(&name) => Some(Job::Rx),
                    Some(Job::Rx) if is_bare(&name) => Some(Job::Tx),
                    _ => None,
                };
                crossed.is_some_and(|j| take(&mut right, i, &|o| is_signal(o).is_some_and(|o| is_bare(&o) && job(&o) == Some(j))))
                    || take(&mut right, i, &|o| is_signal(o).is_some_and(|o| plain(&o) == plain(&name)))
                    || mine.is_some_and(|j| {
                        // `GPS_TX` of one board is the `RX` of the other.
                        let other = match j {
                            Job::Tx => Job::Rx,
                            Job::Rx => Job::Tx,
                            j => j,
                        };
                        take(&mut right, i, &|o| is_signal(o).is_some_and(|o| job(&o) == Some(other)))
                    })
            }),
        };
        if !is_done {
            open.push(i);
        }
    }
    // What is left on both sides stays as it is, as long as nothing says that it must not.
    for i in open {
        let kind = left[i].1.as_ref().map(|n| n.kind);
        let number = left[i].0;
        let may = |o: &Option<Net>| match (kind, o.as_ref().map(|o| o.kind)) {
            (Some(NetKind::Signal) | None, Some(NetKind::Signal) | None) => true,
            (a, b) => a.is_none() || b.is_none(),
        };
        if right.iter().any(|(n, o)| *n == number && may(o)) {
            take(&mut right, i, &|o| may(o));
        }
    }
    let mut pairs: Vec<[String; 2]> = left.iter().zip(found).filter_map(|((n, _), f)| Some([(*n).to_owned(), f?])).collect();
    pairs.sort_by(|a, b| ecad_schematic::natural_order(&a[0], &b[0]));
    let now: Vec<[String; 2]> = seen.wires.iter().map(|w| w.numbers.clone()).collect();
    (pairs != now && !pairs.is_empty()).then_some(pairs)
}

/// By their voltages if both have one, or else by their names.
pub(crate) fn is_same_supply(a: &Net, b: &Net) -> bool {
    match (a.volts, b.volts) {
        (Some(u), Some(v)) => (u - v).abs() <= 0.06 * u.abs().max(v.abs()),
        _ => a.own_name().is_some_and(|a| b.own_name().is_some_and(|b| plain(&a) == plain(&b))),
    }
}

/// Nothing says that they are different: `VDD` may be 3.3 V.
pub(crate) fn may_be_same_supply(a: &Net, b: &Net) -> bool {
    is_same_supply(a, b) || a.volts.is_none() || b.volts.is_none()
}
