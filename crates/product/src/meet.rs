//! Which pin meets which when one plug sits in another. That is decided by where the pins are, not by their numbers:
//! the classic mistake is a pin header on both boards, where every pin meets its neighbour in the other row.
//!
//! Two plugs that face each other see each other mirrored. So the pads of one, as seen from its own side, have to
//! lie like those of the other in a mirror.

use crate::member::{Pad, Stands, is_contact};

/// One plug in another.
#[derive(Clone, PartialEq, Debug)]
pub struct Meeting {
    /// Pins that touch, by their numbers.
    pub pairs: Vec<[String; 2]>,
    /// By how much the second is turned against the first, in quarters to the left, both seen from their own side.
    pub quarters: u8,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Fit {
    /// The same numbers touch.
    Same(Meeting),
    /// They do if one of the two is soldered to the other side of its board, which pins through the board allow.
    Behind(Meeting),
    /// Other numbers touch.
    Other(Meeting),
    /// The pads of the two don't lie alike.
    No,
}

impl Fit {
    pub fn meeting(&self) -> Option<&Meeting> {
        match self {
            Fit::Same(m) | Fit::Behind(m) | Fit::Other(m) => Some(m),
            Fit::No => None,
        }
    }
}

/// How far a pin may be beside the other, as a part of the distance between two pins.
const NEAR: f64 = 0.3;

fn contacts(s: &Stands) -> Vec<Pad> {
    let mut out: Vec<Pad> = Vec::new();
    for p in s.pads.iter().filter(|p| is_contact(&p.number)) {
        // Of several pads for one pin the first one.
        if !out.iter().any(|o| o.number == p.number) {
            out.push(p.clone());
        }
    }
    out
}

fn turned([x, y]: [f64; 2], quarters: u8) -> [f64; 2] {
    match quarters % 4 {
        0 => [x, y],
        1 => [-y, x],
        2 => [-x, -y],
        _ => [y, -x],
    }
}

fn ends(all: &[[f64; 2]], axis: usize) -> [f64; 2] {
    all.iter().fold([f64::MAX, f64::MIN], |[a, b], p| [a.min(p[axis]), b.max(p[axis])])
}

/// The places around their middle.
fn centred(all: impl Iterator<Item = [f64; 2]>) -> Vec<[f64; 2]> {
    let all: Vec<_> = all.collect();
    let middle = [0, 1].map(|i| ends(&all, i).iter().sum::<f64>() / 2.0);
    all.iter().map(|p| [p[0] - middle[0], p[1] - middle[1]]).collect()
}

/// How many rows or columns there are along an axis.
fn lines(all: &[[f64; 2]], axis: usize, near: f64) -> usize {
    let mut at: Vec<f64> = all.iter().map(|p| p[axis]).collect();
    at.sort_by(f64::total_cmp);
    at.dedup_by(|a, b| (*a - *b).abs() < near);
    at.len()
}

fn pitch(all: &[[f64; 2]]) -> f64 {
    let mut least = f64::MAX;
    for (i, a) in all.iter().enumerate() {
        for b in &all[..i] {
            let d = (a[0] - b[0]).hypot(a[1] - b[1]);
            if d > 0.05 {
                least = least.min(d);
            }
        }
    }
    least
}

/// All ways in which the pads of `b` lie on those of `a`.
fn ways(a: &[Pad], b: &[Pad], mirrored: bool) -> Vec<Meeting> {
    let at = centred(a.iter().map(|p| p.at));
    let step = pitch(&at);
    let near = NEAR * step.min(5.0);
    let mut out = Vec::new();
    for quarters in 0..4 {
        let mirror = |[x, y]: [f64; 2]| if mirrored { [-x, y] } else { [x, y] };
        let mut other = centred(b.iter().map(|p| mirror(turned(p.at, quarters))));
        for axis in 0..2 {
            let [low, high] = ends(&at, axis);
            let [b_low, b_high] = ends(&other, axis);
            // The two halves of a small plug have their rows of pads a little further apart or closer.
            let is_rows = lines(&at, axis, near) == 2 && lines(&other, axis, near) == 2;
            let k = (high - low) / (b_high - b_low);
            if is_rows && (0.5..2.0).contains(&k) {
                other.iter_mut().for_each(|p| p[axis] *= k);
            }
        }
        let mut free: Vec<usize> = (0..b.len()).collect();
        let mut pairs = Vec::new();
        for (p, pad) in at.iter().zip(a) {
            let away = |i: &usize| (other[*i][0] - p[0]).hypot(other[*i][1] - p[1]);
            let Some(k) = (0..free.len()).min_by(|x, y| away(&free[*x]).total_cmp(&away(&free[*y]))) else { break };
            if away(&free[k]) > near {
                break;
            }
            pairs.push([pad.number.clone(), b[free.swap_remove(k)].number.clone()]);
        }
        if pairs.len() == a.len() {
            out.push(Meeting { pairs, quarters });
        }
    }
    out
}

fn same(m: &Meeting) -> usize {
    m.pairs.iter().filter(|[a, b]| a == b).count()
}

/// How the second plug sits in the first.
pub fn fit(a: &Stands, b: &Stands) -> Fit {
    let is_through = |s: &Stands| s.pads.iter().any(|p| p.is_through);
    let may_change = is_through(a) || is_through(b);
    let (a, b) = (contacts(a), contacts(b));
    if a.len() != b.len() || a.is_empty() {
        return Fit::No;
    }
    let full = a.len();
    // If the numbers don't agree in any way, people still put the ends with pin 1 together.
    let best = |mirrored: bool| ways(&a, &b, mirrored).into_iter().max_by_key(|m| (same(m) == full, 4 - m.quarters));
    match (best(true), may_change.then(|| best(false)).flatten()) {
        (Some(m), _) if same(&m) == full => Fit::Same(m),
        (_, Some(m)) if same(&m) == full => Fit::Behind(m),
        (Some(m), _) => Fit::Other(m),
        (None, _) => Fit::No,
    }
}

/// What touches if somebody plugs it in the wrong way round, if that goes at all.
pub fn wrong_way_round(meeting: &Meeting, a: &Stands, b: &Stands, is_behind: bool) -> Option<Meeting> {
    let (a, b) = (contacts(a), contacts(b));
    ways(&a, &b, !is_behind).into_iter().find(|m| m.quarters % 4 == (meeting.quarters + 2) % 4 && m.pairs != meeting.pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two columns as KiCad's libraries draw them: pin 2 right of pin 1 for pins, left of it for holes.
    fn rows(count: usize, second: f64, is_through: bool) -> Stands {
        let pads = (0..count).map(|i| Pad {
            number: (i + 1).to_string(),
            at: [if i % 2 == 1 { second } else { 0.0 }, -((i / 2) as f64) * 2.54],
            is_through,
        });
        Stands { at: [0.0; 2], degrees: 0.0, is_behind: false, pads: pads.collect() }
    }

    #[test]
    fn a_socket_takes_a_header() {
        let (header, socket) = (rows(10, 2.54, true), rows(10, -2.54, true));
        let Fit::Same(m) = fit(&header, &socket) else { panic!() };
        assert_eq!(m.pairs.len(), 10);
        let wrong = wrong_way_round(&m, &header, &socket, false).unwrap();
        assert!(wrong.pairs.contains(&["1".to_owned(), "10".to_owned()]), "{wrong:?}");
    }

    #[test]
    fn two_headers_swap_the_rows() {
        let header = rows(10, 2.54, false);
        let Fit::Other(m) = fit(&header, &header) else { panic!() };
        assert!(same(&m) == 0 && m.pairs.len() == 10, "{m:?}");
        // Pins through the board can be soldered on its other side.
        let through = rows(10, 2.54, true);
        assert!(matches!(fit(&through, &through), Fit::Behind(_)));
    }

    #[test]
    fn rows_of_small_plugs_may_be_wider() {
        assert!(matches!(fit(&rows(20, 2.8, false), &rows(20, -3.4, false)), Fit::Same(_)));
        assert_eq!(fit(&rows(20, 2.54, false), &rows(18, -2.54, false)), Fit::No);
        let mut other = rows(20, -2.54, false);
        other.pads.iter_mut().for_each(|p| p.at[1] *= 2.0 / 2.54);
        assert_eq!(fit(&rows(20, 2.54, false), &other), Fit::No);
    }
}
