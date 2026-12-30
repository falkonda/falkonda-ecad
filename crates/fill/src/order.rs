//! Which zone is filled when: each as soon as those are done that it keeps clear of.

use crate::site::Site;
use crate::solid::Draft;
use crate::{Key, Slots};
use ecad_board::LayerSet;
use ecad_connect::Joins;
use rayon::Scope;
use rayon::prelude::*;
use std::collections::{BinaryHeap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// The zones that wait, and those that can be filled now.
struct Queue<F> {
    fill: F,
    /// How many others each one still waits for, and which wait for it.
    left: Vec<AtomicUsize>,
    then: Vec<Vec<usize>>,
    /// How large each one is with all that come after it, one after the other.
    weight: Vec<u64>,
    ready: Mutex<BinaryHeap<(u64, usize)>>,
}

impl<F: Fn(usize) + Sync> Queue<F> {
    fn start<'s>(&'s self, scope: &Scope<'s>, i: usize) {
        self.ready.lock().unwrap_or_else(PoisonError::into_inner).push((self.weight[i], i));
        // Takes the heaviest one that is ready then, which need not be this one.
        scope.spawn(move |scope| {
            let next = self.ready.lock().unwrap_or_else(PoisonError::into_inner).pop();
            let Some((_, i)) = next else { return };
            (self.fill)(i);
            for &k in &self.then[i] {
                if self.left[k].fetch_sub(1, Ordering::AcqRel) == 1 {
                    self.start(scope, k);
                }
            }
        });
    }
}

impl<'a> Site<'a> {
    /// Fills zones into their slots. Gives what is needed to fill them again.
    pub fn pour_all(&self, order: &[Key], joins: &Joins, slots: &Slots) -> HashMap<Key, Draft> {
        let places: HashMap<Key, usize> = order.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        let needs = |&(zone, layer): &Key| {
            let plot = &self.plots[zone];
            let near = self.neighbours(plot, layer).filter(|(_, other)| {
                other.goes_before(plot) && !other.is_same_net(plot) && self.may_interact(plot, other)
            });
            near.filter_map(|(i, _)| places.get(&(i, layer)).copied()).collect::<Vec<_>>()
        };
        let needs: Vec<Vec<usize>> = order.par_iter().map(needs).collect();
        let mut then = vec![Vec::new(); order.len()];
        for (i, before) in needs.iter().enumerate() {
            before.iter().for_each(|&k| then[k].push(i));
        }

        // Later ones first, so that the weight of all that follow is known.
        let mut last_first: Vec<usize> = (0..order.len()).collect();
        last_first.sort_by(|&a, &b| {
            let (a, b) = (&self.plots[order[a].0], &self.plots[order[b].0]);
            a.goes_before(b).cmp(&b.goes_before(a))
        });
        let mut weight = vec![0; order.len()];
        for i in last_first {
            let size = self.plots[order[i].0].bounds;
            let size = size.max - size.min;
            let after = then[i].iter().map(|&k| weight[k]).max().unwrap_or(0);
            weight[i] = after + (size.x as u64 / 1000) * (size.y as u64 / 1000);
        }

        let drafts = Mutex::new(HashMap::new());
        let fill = |i: usize| {
            let key = order[i];
            let plot = &self.plots[key.0];
            let copper = if (plot.layers & LayerSet::ALL_COPPER).is_empty() {
                self.pour_flat(plot, key.1)
            } else {
                let (copper, draft) = self.pour(plot, key.1, joins, slots);
                drafts.lock().unwrap_or_else(PoisonError::into_inner).insert(key, draft);
                copper
            };
            // Each is filled once, so its slot is empty.
            let _ = slots[&key].set(copper);
        };
        let left = needs.iter().map(|n| AtomicUsize::new(n.len())).collect();
        let queue = Queue { fill, left, then, weight, ready: Mutex::default() };
        rayon::scope(|scope| {
            for i in (0..order.len()).filter(|&i| needs[i].is_empty()) {
                queue.start(scope, i);
            }
        });
        drop(queue);
        drafts.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}
