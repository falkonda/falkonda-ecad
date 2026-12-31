//! Takes nodes out of a web without changing what the others see of it.
//!
//! A node with its links is as good as links straight between all its neighbours (a star and its
//! mesh, for three of them the triangle that everybody knows). One node after the other goes that way,
//! those with few neighbours first, until only the ones that somebody asks for are left.

use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// With no more nodes than this, a table is quicker than lists. With up to `LARGE` it is if a third
/// of all is linked.
const SMALL: usize = 1600;
const LARGE: usize = 4000;

/// Links to neighbours, by their numbers.
type Links = Vec<(u32, f64)>;

/// Leaves only the nodes from `first` on. Gives what flows between them: a row for each, with the
/// sum of its links on the diagonal and the links themselves below zero.
pub(crate) fn reduce(count: usize, links: &[(u32, u32, f64)], first: usize) -> Vec<f64> {
    let mut web: Vec<Links> = vec![Vec::new(); count];
    for &(a, b, value) in links.iter().filter(|l| l.0 != l.1) {
        web[a as usize].push((b, value));
        web[b as usize].push((a, value));
    }
    for own in &mut web {
        own.sort_unstable_by_key(|l| l.0);
        own.dedup_by(|next, kept| {
            let is_same = next.0 == kept.0;
            kept.1 += if is_same { next.1 } else { 0.0 };
            is_same
        });
    }
    let mut next: BinaryHeap<Reverse<(u32, u32)>> =
        (0..first as u32).map(|n| Reverse((web[n as usize].len() as u32, n))).collect();
    let mut merged: Links = Vec::new();
    let mut left = count;
    while let Some(Reverse((size, node))) = next.pop() {
        let now = web[node as usize].len() as u32;
        // It got more or fewer neighbours since then.
        if now != size {
            next.push(Reverse((now, node)));
            continue;
        }
        if left <= SMALL || left <= LARGE && 3 * size as usize > left {
            let mut inner: Vec<u32> = next.into_iter().map(|n| n.0.1).collect();
            inner.push(node);
            return dense(&web, &inner, first);
        }
        left -= 1;
        let star = std::mem::take(&mut web[node as usize]);
        let sum: f64 = star.iter().map(|l| l.1).sum();
        for &(one, value) in &star {
            let factor = if sum > 0.0 { value / sum } else { 0.0 };
            merge(&web[one as usize], &star, node, one, factor, &mut merged);
            std::mem::swap(&mut web[one as usize], &mut merged);
        }
    }
    let size = count - first;
    let mut out = vec![0.0; size * size];
    for (i, own) in web[first..].iter().enumerate() {
        for &(other, value) in own {
            out[i * size + other as usize - first] = -value;
            out[i * size + i] += value;
        }
    }
    out
}

/// The same as a full table, for when nearly everything is linked with everything. `inner` are those
/// that still have to go.
fn dense(web: &[Links], inner: &[u32], first: usize) -> Vec<f64> {
    let nodes: Vec<u32> = inner.iter().copied().chain(first as u32..web.len() as u32).collect();
    let mut place = HashMap::with_capacity(nodes.len());
    nodes.iter().enumerate().for_each(|(i, &n)| {
        place.insert(n, i);
    });
    let n = nodes.len();
    // What flows into each node, with the sum of its links on the diagonal.
    let mut table = vec![0.0; n * n];
    for (i, &node) in nodes.iter().enumerate() {
        for (other, value) in &web[node as usize] {
            table[i * n + place[other]] -= value;
            table[i * n + i] += value;
        }
    }
    for out in 0..inner.len() {
        let (above, below) = table.split_at_mut((out + 1) * n);
        let row = &above[out * n + out..];
        // The sum of the links, which is less exact on the diagonal itself.
        let own = -row[1..].iter().sum::<f64>();
        if own <= 0.0 {
            continue;
        }
        // Only the half behind the diagonal is kept.
        below.par_chunks_mut(n).with_min_len(64).enumerate().for_each(|(k, line)| {
            let factor = row[k + 1] / own;
            if factor != 0.0 {
                let from = out + 1 + k;
                line[from..].iter_mut().zip(&row[k + 1..]).for_each(|(a, b)| *a -= factor * b);
            }
        });
    }
    let size = n - inner.len();
    let mut out = vec![0.0; size * size];
    for i in 0..size {
        for j in i + 1..size {
            let value = table[(inner.len() + i) * n + inner.len() + j];
            (out[i * size + j], out[j * size + i]) = (value, value);
            out[i * size + i] -= value;
            out[j * size + j] -= value;
        }
    }
    out
}

/// The links of `one` without that to `node`, and with those that `star` makes between them.
fn merge(own: &Links, star: &Links, node: u32, one: u32, factor: f64, out: &mut Links) {
    out.clear();
    out.reserve(own.len() + star.len());
    let mut a = own.iter().copied().filter(|l| l.0 != node).peekable();
    let mut b = star.iter().filter(|l| l.0 != one).map(|l| (l.0, l.1 * factor)).peekable();
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (Some(x), Some(y)) if x.0 == y.0 => {
                out.push((x.0, x.1 + y.1));
                a.next();
                b.next();
            }
            (Some(x), Some(y)) if x.0 < y.0 => {
                out.push(x);
                a.next();
            }
            (_, Some(y)) => {
                out.push(y);
                b.next();
            }
            (Some(x), None) => {
                out.push(x);
                a.next();
            }
            (None, None) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solve::{Solver, Web};

    /// Four corners of a sheet, against the solver.
    #[test]
    fn corners_of_a_sheet() {
        let side = 40_u32;
        let count = side * side;
        let mut links = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let (i, value) = (y * side + x, 1.0 + f64::from((x * y) % 5));
                links.extend((x + 1 < side).then_some((i, i + 1, value)));
                links.extend((y + 1 < side).then_some((i, i + side, value)));
            }
        }
        let corners = [0, side - 1, count - side, count - 1];
        let mut with = links.clone();
        with.extend(corners.iter().zip(count..).map(|(&c, new)| (c, new, 10.0)));
        let left = reduce(count as usize + 4, &with, count as usize);
        // 1 A into the first corner, out of the last one.
        let mut amps = vec![0.0; count as usize + 4];
        (amps[count as usize], amps[count as usize + 3]) = (1.0, -1.0);
        let mut ground = vec![0.0; count as usize + 4];
        ground[count as usize + 1] = 1.0;
        let volts = Solver::new(Web::new(count as usize + 4, &with, ground)).solve(&amps);
        for i in 0..4 {
            let flows: f64 = (0..4).map(|j| left[i * 4 + j] * volts[count as usize + j]).sum();
            assert!((flows - amps[count as usize + i]).abs() < 1e-6, "{i}: {flows}");
        }
    }
}
